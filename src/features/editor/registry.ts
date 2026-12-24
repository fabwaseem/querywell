// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { snippet } from "@codemirror/autocomplete";
import type { EditorState } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { client, newQuery, onTabClosed, report, titleFor } from "@/lib/actions";
import { ipc } from "@/lib/ipc";
import { get, patchTab, show, type Tab, toast } from "@/lib/store";

/** Editor states by tab, so undo history and cursors survive switching tabs. */
export const states = new Map<string, { state: EditorState; scroll: number }>();
onTabClosed((id) => states.delete(id));

let view: EditorView | null = null;
export const setView = (v: EditorView | null) => {
  view = v;
};
export const currentView = () => view;

export function insertText(text: string) {
  if (!view) return void newQuery(get().active, text);
  view.dispatch(view.state.replaceSelection(text), { scrollIntoView: true });
  view.focus();
}
export function insertSnippet(body: string) {
  if (!view) return void newQuery(get().active, body.replace(/[$#]\{(?:\d+:)?([^}]*)\}/g, "$1"));
  const { from, to } = view.state.selection.main;
  snippet(body)(view, null, from, to);
  view.focus();
}

/** Saves a linked query at once, or asks for a name the first time. */
export function saveTab(tab: Tab) {
  const body = states.get(tab.id)?.state.doc.toString() ?? tab.text ?? "";
  if (!tab.savedId) {
    const name = /^Query \d+$/.test(tab.title) && body.trim() ? titleFor(body) : tab.title;
    show({
      type: "save",
      tab: tab.id,
      item: { id: "", name, body, kind: "query", trigger: "", updatedAt: 0 },
    });
    return;
  }
  ipc
    .putSaved({ id: tab.savedId, name: tab.title, body, kind: "query", trigger: "", updatedAt: 0 })
    .then(() => {
      patchTab(tab.id, { text: body });
      client.invalidateQueries({ queryKey: ["saved"] });
      toast(`Saved ${tab.title}`);
    })
    .catch(report);
}
