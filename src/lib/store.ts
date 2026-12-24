// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { create } from "zustand";
import type { RowCache } from "@/features/grid/cache";
import { clean, type Staged } from "@/features/table/edits";
import type {
  AppError,
  Bootstrap,
  Browsed,
  Column,
  Dialect,
  EndState,
  HostKey,
  Op,
  Plan,
  Preview,
  Profile,
  Saved,
  SavedChange,
  TableRef,
  Warning,
} from "./ipc";

export type Theme = "system" | "light" | "dark";
export interface Prefs {
  theme: Theme;
  /** Size of the whole window, in percent. */
  zoom: number;
  editorSize: number;
  /** Zero loads everything. */
  rowLimit: number;
  sidebar: number;
  sidebarOpen: boolean;
  sidebarView: "schema" | "saved" | "history" | "changes";
  inspector: number;
  inspectorOpen: boolean;
  /** Share of the query tab given to the editor. */
  split: number;
  keywordCase: "upper" | "lower" | "preserve";
  /** When an UPDATE or DELETE shows its rows before it runs. */
  preview: "always" | "production" | "never";
}
export const defaultPrefs: Prefs = {
  theme: "system",
  zoom: 100,
  editorSize: 13,
  rowLimit: 100_000,
  sidebar: 264,
  sidebarOpen: true,
  sidebarView: "schema",
  inspector: 300,
  inspectorOpen: false,
  split: 0.42,
  keywordCase: "upper",
  preview: "always",
};

export interface Tab {
  id: string;
  connection: string;
  kind: "query" | "table" | "diagram";
  title: string;
  text?: string;
  savedId?: string;
  schema?: string;
  table?: string;
  pane?: "data" | "structure";
}

export interface FilterRule {
  id: number;
  column: number;
  op: Op;
  value: string;
}
export interface SortRule {
  column: number;
  descending: boolean;
}
export interface Result {
  id: string;
  columns: Column[];
  sql: string;
  /** Rows received so far. */
  rows: number;
  /** Rows shown after a local filter. */
  visible: number;
  state: EndState | null;
  elapsedMs: number;
  cache: RowCache;
  filters: FilterRule[];
  sort: SortRule | null;
}
export interface Message {
  verb: string;
  affected: number | null;
  elapsedMs: number;
  sql: string;
  change: number | null;
}
export interface Run {
  running: boolean;
  startedAt: number;
  results: Result[];
  messages: Message[];
  error: AppError | null;
  /** A result position, or one of the two extra panes. */
  active: number | "messages" | "plan";
  elapsedMs: number | null;
  /** Cancel was pressed and the server has not stopped yet. */
  stopping: boolean;
  inTransaction: boolean;
  plan: Plan | null;
  browsed: Browsed | null;
  staged: Staged;
}
export const idle: Run = {
  running: false,
  startedAt: 0,
  results: [],
  messages: [],
  error: null,
  active: 0,
  elapsedMs: null,
  stopping: false,
  inTransaction: false,
  plan: null,
  browsed: null,
  staged: clean,
};

export interface Open {
  id: string;
  server: string;
}
export interface Toast {
  id: number;
  text: string;
  tone: "info" | "danger";
  detail?: string;
  action?: { label: string; go: () => void };
  /** The action can also be reached elsewhere, so a dialog may clear it away. */
  brief?: boolean;
}
export type SettingsSection = "appearance" | "queries" | "assistant" | "data" | "about";
export type Dialog =
  | { type: "connection"; profile: Profile | null; engine?: Dialect }
  | { type: "hostKey"; host: HostKey; retry: () => void }
  | { type: "confirmRun"; connection: Profile; warnings: Warning[]; go: () => void }
  | {
      type: "confirm";
      title: string;
      body: string;
      action: string;
      danger?: boolean;
      go: () => void;
      other?: { label: string; go: () => void };
    }
  | {
      type: "previewRun";
      connection: Profile;
      sql: string;
      preview: Preview;
      warnings: Warning[];
      go: () => void;
    }
  | { type: "undo"; change: SavedChange }
  | { type: "review"; tab: string }
  | { type: "export"; connection: string; result?: Result; tables?: TableRef[] }
  | { type: "import"; connection: string; target?: TableRef }
  | { type: "save"; tab?: string; item: Saved }
  | { type: "assistant"; tab: string }
  | { type: "settings"; section: SettingsSection }
  | { type: "shortcuts" }
  | { type: "palette" };

interface State {
  boot: Bootstrap | null;
  bootError: AppError | null;
  profiles: Profile[];
  open: Open[];
  connecting: string | null;
  connectError: { id: string; error: AppError } | null;
  active: string | null;
  tabs: Tab[];
  /** The front tab of each connection. */
  front: Record<string, string | undefined>;
  runs: Record<string, Run | undefined>;
  prefs: Prefs;
  dialogs: Dialog[];
  toasts: Toast[];
  systemDark: boolean;
}

export const useStore = create<State>(() => ({
  boot: null,
  bootError: null,
  profiles: [],
  open: [],
  connecting: null,
  connectError: null,
  active: null,
  tabs: [],
  front: {},
  runs: {},
  prefs: defaultPrefs,
  dialogs: [],
  toasts: [],
  systemDark: matchMedia("(prefers-color-scheme: dark)").matches,
}));

export const get = useStore.getState;
export const set = useStore.setState;

export const profileOf = (id: string | null | undefined) => get().profiles.find((p) => p.id === id);
export const runOf = (tab: string) => get().runs[tab] ?? idle;
export function patchRun(tab: string, p: Partial<Run> | ((r: Run) => Partial<Run>)) {
  set((s) => {
    const now = s.runs[tab] ?? idle;
    return { runs: { ...s.runs, [tab]: { ...now, ...(typeof p === "function" ? p(now) : p) } } };
  });
}
export function patchResult(tab: string, id: string, p: Partial<Result>) {
  patchRun(tab, (r) => ({ results: r.results.map((x) => (x.id === id ? { ...x, ...p } : x)) }));
}
export const patchTab = (id: string, p: Partial<Tab>) =>
  set((s) => ({ tabs: s.tabs.map((t) => (t.id === id ? { ...t, ...p } : t)) }));
export const setPrefs = (p: Partial<Prefs>) => set((s) => ({ prefs: { ...s.prefs, ...p } }));

/** Opening a dialog clears plain notices, so they never cover its buttons. */
export const show = (d: Dialog) =>
  set((s) => ({
    dialogs: [...s.dialogs, d],
    toasts: s.toasts.filter((t) => (t.action && !t.brief) || t.tone === "danger"),
  }));
export const dismiss = () => set((s) => ({ dialogs: s.dialogs.slice(0, -1) }));

let toastId = 0;
export function toast(text: string, o: Partial<Omit<Toast, "id" | "text">> = {}) {
  const id = ++toastId;
  set((s) => ({ toasts: [...s.toasts.slice(-3), { id, text, tone: "info", ...o }] }));
  setTimeout(() => dropToast(id), o.tone === "danger" || o.action ? 9000 : 4000);
}
export const dropToast = (id: number) => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) }));

export const useTab = (id: string) => useStore((s) => s.tabs.find((t) => t.id === id));
export const useRun = (id: string) => useStore((s) => s.runs[id] ?? idle);
export const useFront = () =>
  useStore((s) => s.tabs.find((t) => t.id === (s.active ? s.front[s.active] : undefined)));
export const useProfile = (id: string | null | undefined) =>
  useStore((s) => s.profiles.find((p) => p.id === id));

/** Brings the tab of a saved query forward, if it is open. */
export function focusSaved(id: string) {
  const { tabs, active } = get();
  const t = tabs.find((x) => x.savedId === id && x.connection === active);
  if (t) set((s) => ({ front: { ...s.front, [t.connection]: t.id } }));
  return t !== undefined;
}
