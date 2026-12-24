// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { QueryClient } from "@tanstack/react-query";
import { RowCache } from "@/features/grid/cache";
import { clean, countChanges } from "@/features/table/edits";
import { oneLine, plural } from "./format";
import {
  type AppError,
  type Browse,
  type Dialect,
  type Environment,
  type Format,
  ipc,
  type Preview,
  type Profile,
  type RunEvent,
  toError,
} from "./ipc";
import {
  defaultPrefs,
  dismiss,
  type FilterRule,
  get,
  idle,
  type Prefs,
  patchResult,
  patchRun,
  patchTab,
  profileOf,
  type Result,
  runOf,
  type SortRule,
  set,
  show,
  type Tab,
  toast,
  useStore,
} from "./store";
import { keys } from "./system";

export const client = new QueryClient({
  defaultOptions: {
    queries: { retry: false, refetchOnWindowFocus: false, staleTime: Number.POSITIVE_INFINITY },
  },
});

/** Asks the server to stop. The button answers at once, before the server does. */
export function cancelRun(tab: string) {
  if (get().runs[tab]?.stopping) return;
  patchRun(tab, { stopping: true });
  ipc.cancelRun(tab).catch((e) => {
    patchRun(tab, { stopping: false });
    report(e);
  });
}

export function report(e: unknown) {
  const err = toError(e);
  if (err.kind === "cancelled") return;
  toast(err.message, { tone: "danger", detail: err.hint ?? err.detail });
}

// ---- start and save ----------------------------------------------------------------

interface Workspace {
  tabs: Tab[];
  front: Record<string, string | undefined>;
  active: string | null;
}

export async function boot() {
  try {
    const b = await ipc.bootstrap();
    const read = <T>(s: string | null, fallback: T): T => {
      try {
        return s ? { ...fallback, ...JSON.parse(s) } : fallback;
      } catch {
        return fallback;
      }
    };
    const w = read<Workspace>(b.workspace, { tabs: [], front: {}, active: null });
    const known = new Set(b.connections.map((p) => p.id));
    set({
      boot: b,
      profiles: b.connections,
      prefs: read<Prefs>(b.ui, defaultPrefs),
      tabs: w.tabs.filter((t) => known.has(t.connection)),
      front: w.front,
    });
    watch();
    // Only the connection in front reconnects by itself. The rest wait for a click.
    if (w.active && known.has(w.active)) void connect(w.active);
  } catch (e) {
    set({ bootError: toError(e) });
  }
}

function watch() {
  let ui = JSON.stringify(get().prefs);
  let work = "";
  let timer = 0;
  const write = () => {
    const s = get();
    const u = JSON.stringify(s.prefs);
    const w = JSON.stringify({ tabs: s.tabs, front: s.front, active: s.active });
    if (u !== ui) {
      ui = u;
      ipc.setSetting("ui", u).catch(report);
    }
    if (w !== work) {
      work = w;
      ipc.setSetting("workspace", w).catch(report);
    }
  };
  flush = write;
  let last = get();
  useStore.subscribe((s) => {
    if (s.prefs === last.prefs && s.tabs === last.tabs && s.front === last.front && s.active === last.active)
      return;
    last = s;
    clearTimeout(timer);
    timer = window.setTimeout(write, 500);
  });
}
export let flush = () => {};

// ---- connections -------------------------------------------------------------------

let attempt = 0;
/** Stops waiting for a server. If it still answers later, the session is closed again. */
export function cancelConnect() {
  attempt++;
  set({ connecting: null });
}

export async function connect(id: string) {
  if (get().open.some((o) => o.id === id)) {
    set({ active: id });
    return;
  }
  if (get().connecting) return;
  set({ connecting: id, connectError: null });
  const mine = ++attempt;
  try {
    const r = await ipc.connect(id);
    if (mine !== attempt) {
      if (r.type === "ready" && get().connecting !== id && !get().open.some((o) => o.id === id))
        ipc.disconnect(id).catch(() => {});
      return;
    }
    if (r.type === "hostKey") {
      show({ type: "hostKey", host: r.key, retry: () => void connect(id) });
      return;
    }
    set((s) => ({ open: [...s.open.filter((o) => o.id !== id), { id, server: r.server }], active: id }));
    const tabs = get().tabs.filter((t) => t.connection === id);
    if (!tabs.length) newQuery(id);
    else if (!tabs.some((t) => t.id === get().front[id])) focusTab(tabs[0] as Tab);
  } catch (e) {
    if (mine !== attempt) return;
    const error = toError(e);
    set({ connectError: { id, error } });
  } finally {
    if (mine === attempt) set({ connecting: null });
  }
}

export function disconnect(id: string) {
  const name = profileOf(id)?.name ?? "";
  guard(
    get().tabs.filter((t) => t.connection === id),
    `Close ${name}?`,
    () => {
      ipc.disconnect(id).catch(report);
      client.removeQueries({ queryKey: [id] });
      set((s) => {
        const runs = { ...s.runs };
        for (const t of s.tabs) if (t.connection === id) delete runs[t.id];
        const open = s.open.filter((o) => o.id !== id);
        return { open, runs, active: s.active === id ? (open.at(-1)?.id ?? null) : s.active };
      });
    },
  );
}

export async function refreshProfiles() {
  set({ profiles: await ipc.connections() });
}

export async function openSample() {
  try {
    const p = await ipc.createSample();
    await refreshProfiles();
    const first = !get().tabs.some((t) => t.connection === p.id);
    if (first) {
      const id = crypto.randomUUID();
      set((s) => ({
        tabs: [
          ...s.tabs,
          { id, connection: p.id, kind: "query", title: "Top customers", text: SAMPLE_QUERY },
        ],
        front: { ...s.front, [p.id]: id },
      }));
    }
    await connect(p.id);
  } catch (e) {
    report(e);
  }
}
const SAMPLE_QUERY = `-- Sample data. Press ${keys("Ctrl+Enter")} to run the statement under the cursor.
SELECT
  c.name AS customer,
  r.name AS region,
  count(DISTINCT o.id) AS orders,
  round(sum(i.quantity * i.unit_price), 2) AS revenue,
  max(o.placed_at) AS last_order
FROM
  customers c
  JOIN regions r ON r.id = c.region_id
  JOIN orders o ON o.customer_id = c.id
  JOIN order_items i ON i.order_id = o.id
WHERE
  o.status <> 'cancelled'
GROUP BY
  c.id
ORDER BY
  revenue DESC;
`;

/** Opens a SQLite file straight away, saving it as a connection. */
export async function openSqlite() {
  try {
    const path = await ipc.pickOpen("sqlite");
    if (!path) return;
    const known = get().profiles.find((p) => p.engine === "sqlite" && p.target.path === path);
    if (known) return void connect(known.id);
    const { emptyTarget } = await import("./url");
    const p = await ipc.saveConnection(
      {
        id: "",
        name: path.split(/[\\/]/).pop() ?? path,
        engine: "sqlite",
        color: nextColor(),
        environment: "development",
        readOnly: false,
        target: { ...emptyTarget("sqlite"), path },
        sample: false,
      },
      {},
    );
    await refreshProfiles();
    await connect(p.id);
  } catch (e) {
    report(e);
  }
}

export const colors = ["blue", "teal", "green", "amber", "orange", "red", "violet", "graphite"] as const;
export function nextColor() {
  const used = get().profiles.map((p) => p.color);
  return colors.find((c) => !used.includes(c)) ?? "blue";
}
export const environments: Record<Environment, string> = {
  development: "Development",
  staging: "Staging",
  production: "Production",
};

// ---- tabs --------------------------------------------------------------------------

export function focusTab(t: Tab) {
  set((s) => ({ active: t.connection, front: { ...s.front, [t.connection]: t.id } }));
}

function add(t: Omit<Tab, "id">) {
  const tab = { ...t, id: crypto.randomUUID() };
  set((s) => ({ tabs: [...s.tabs, tab] }));
  focusTab(tab);
  return tab;
}

export function newQuery(connection = get().active, text = "", title?: string, savedId?: string) {
  if (!connection) return;
  const used = get()
    .tabs.filter((t) => t.connection === connection)
    .map((t) => t.title);
  let n = 1;
  while (used.includes(`Query ${n}`)) n++;
  return add({ connection, kind: "query", title: title ?? `Query ${n}`, text, savedId });
}

const SAMPLE_CHANGE = `-- Orders 100 to 140 should be marked as refunded. Press ${keys("Ctrl+Enter")}.
-- You see what would change before anything is saved. One of the counts should make you stop.
UPDATE orders
SET status = 'refunded'
WHERE id BETWEEN 100 AND 140;
`;
/** Shows on the sample what happens before a change counts, and after it. */
export async function trySampleChange() {
  await openSample();
  const sample = get().profiles.find((p) => p.sample);
  if (!sample || get().active !== sample.id) return;
  const old = get().tabs.find((t) => t.connection === sample.id && t.title === "A change to try");
  if (old) focusTab(old);
  else newQuery(sample.id, SAMPLE_CHANGE, "A change to try");
}

export function openTable(connection: string, schema: string, table: string, pane: Tab["pane"] = "data") {
  const old = get().tabs.find(
    (t) => t.connection === connection && t.kind === "table" && t.schema === schema && t.table === table,
  );
  if (old) {
    if (pane === "structure" || old.pane !== pane) patchTab(old.id, { pane });
    return focusTab(old);
  }
  add({ connection, kind: "table", title: table, schema, table, pane });
}

export function openDiagram(connection: string, schema?: string) {
  const old = get().tabs.find((t) => t.connection === connection && t.kind === "diagram");
  if (old) {
    patchTab(old.id, { schema });
    focusTab(old);
  } else add({ connection, kind: "diagram", title: "Relationships", schema });
}

const unsaved = (id: string) => countChanges(runOf(id).staged.now);

/** Asks before staged edits or an open transaction would be lost. */
export function guard(tabs: Tab[], title: string, go: () => void) {
  const edits = tabs.reduce((n, t) => n + unsaved(t.id), 0);
  const open = tabs.some((t) => runOf(t.id).inTransaction);
  if (!edits && !open) return go();
  const what = [
    edits
      ? `${plural(edits, "staged change")} ${edits === 1 ? "has" : "have"} not been saved and will be lost.`
      : "",
    open ? "An open transaction will be rolled back." : "",
  ];
  show({
    type: "confirm",
    title,
    body: what.filter(Boolean).join(" "),
    action: "Discard and close",
    danger: true,
    go,
  });
}

export function closeTab(id: string) {
  const tab = get().tabs.find((t) => t.id === id);
  if (!tab) return;
  guard([tab], `Close ${tab.title}?`, () => {
    ipc.closeTab(id).catch(report);
    for (const f of closers) f(id);
    set((s) => {
      const mine = s.tabs.filter((t) => t.connection === tab.connection);
      const at = mine.findIndex((t) => t.id === id);
      const next = mine[at + 1] ?? mine[at - 1];
      const runs = { ...s.runs };
      delete runs[id];
      return {
        tabs: s.tabs.filter((t) => t.id !== id),
        runs,
        front: s.front[tab.connection] === id ? { ...s.front, [tab.connection]: next?.id } : s.front,
      };
    });
    if (tab.kind === "query" && tab.text?.trim()) {
      toast(`Closed ${tab.title}`, {
        action: { label: "Reopen", go: () => void add({ ...tab }) },
      });
    }
  });
}
const closers = new Set<(id: string) => void>();
export const onTabClosed = (f: (id: string) => void) => void closers.add(f);

export function stepTab(by: number) {
  const { active, tabs, front } = get();
  const mine = tabs.filter((t) => t.connection === active);
  const at = mine.findIndex((t) => t.id === front[active ?? ""]);
  const next = mine[(at + by + mine.length) % mine.length];
  if (next) focusTab(next);
}

// ---- running -----------------------------------------------------------------------

function listen(tab: string) {
  return (e: RunEvent) => {
    switch (e.type) {
      case "resultStart": {
        const cache = new RowCache(
          (s, n) => ipc.rows(e.resultId, s, n),
          (err) => {
            if (toError(err).kind !== "stale") report(err);
          },
        );
        const r: Result = {
          id: e.resultId,
          columns: e.columns,
          sql: e.sql,
          rows: 0,
          visible: 0,
          state: null,
          elapsedMs: 0,
          cache,
          filters: [],
          sort: null,
        };
        patchRun(tab, (run) => ({
          results: [...run.results, r],
          active: run.results.length ? run.active : 0,
        }));
        break;
      }
      case "progress":
        patchResult(tab, e.resultId, { rows: e.rows, visible: e.rows });
        break;
      case "resultEnd":
        patchResult(tab, e.resultId, {
          rows: e.rows,
          visible: e.rows,
          state: e.state,
          elapsedMs: e.elapsedMs,
        });
        break;
      case "statement":
        patchRun(tab, (run) => ({ messages: [...run.messages, e] }));
    }
  };
}

const ddl = /^\s*(create|drop|alter|rename|truncate|comment)\b/im;

export interface RunRequest {
  tab: Tab;
  text: string;
  offset: number;
  rowLimit?: number;
}

/** Offers the way back for a change that was just saved. */
export function changed(text: string, id: number | null) {
  client.invalidateQueries({ queryKey: ["changes"] });
  toast(text, {
    brief: true,
    action: id === null ? undefined : { label: "Undo", go: () => void openUndo(id) },
  });
}

export async function openUndo(id: number) {
  try {
    const all = await client.fetchQuery({ queryKey: ["changes"], queryFn: ipc.changes });
    const change = all.find((c) => c.id === id);
    if (change) show({ type: "undo", change });
    else toast("The rows for this change are no longer kept.");
  } catch (e) {
    report(e);
  }
}

/** Reads open tabs of a table again, unless they hold staged edits. */
export function reloadTable(connection: string, schema: string, table: string) {
  for (const t of get().tabs) {
    const mine = t.connection === connection && t.schema === schema && t.table === table;
    if (mine && t.kind === "table" && runOf(t.id).results.length && !unsaved(t.id)) void loadTable(t);
  }
}

/** Tries an UPDATE or DELETE and rolls it back. Null when it cannot be shown first. */
async function tryFirst(tab: Tab, text: string) {
  const profile = profileOf(tab.connection);
  const when = get().prefs.preview;
  if (when === "never" || (when === "production" && profile?.environment !== "production")) return null;
  // The service reads the statement properly; this only spares it plain queries.
  if (!/\b(update|delete)\b/i.test(text)) return null;
  const startedAt = Date.now();
  patchRun(tab.id, { running: true, stopping: false, startedAt, error: null });
  try {
    return await ipc.previewRun(tab.connection, tab.id, text);
  } finally {
    patchRun(tab.id, { running: false });
  }
}

export async function runSql(q: RunRequest, confirmed = false, preview?: Preview): Promise<AppError | null> {
  const { tab, text, offset } = q;
  const profile = profileOf(tab.connection);
  if (!profile || runOf(tab.id).running) return null;
  if (!text.trim()) return null;
  if (!confirmed) {
    try {
      const warnings = await ipc.warnings(tab.connection, text);
      const found = profile.readOnly ? null : await tryFirst(tab, text);
      if (found) {
        const go = () => void runSql(q, true, found.blind ? undefined : found);
        show({ type: "previewRun", connection: profile, sql: text, preview: found, warnings, go });
        return null;
      }
      if (warnings.length && !profile.readOnly) {
        show({ type: "confirmRun", connection: profile, warnings, go: () => void runSql(q, true) });
        return null;
      }
    } catch (e) {
      // Nothing was kept, so this is an ordinary failed statement.
      const error = toError(e);
      if (error.position !== undefined) error.position += offset;
      patchRun(tab.id, (r) => ({
        ...idle,
        inTransaction: r.inTransaction,
        startedAt: r.startedAt,
        error,
        elapsedMs: Date.now() - r.startedAt,
        active: "messages",
      }));
      return error;
    }
  }
  patchRun(tab.id, (r) => ({
    ...idle,
    running: true,
    stopping: false,
    startedAt: Date.now(),
    inTransaction: r.inTransaction,
  }));
  try {
    const s = await ipc.run(
      tab.connection,
      tab.id,
      text,
      { confirmed: true, offset, rowLimit: q.rowLimit ?? get().prefs.rowLimit, preview: preview?.id },
      listen(tab.id),
    );
    patchRun(tab.id, (r) => ({
      running: false,
      elapsedMs: s.elapsedMs,
      inTransaction: s.inTransaction ?? false,
      active: r.results.length ? r.active : "messages",
    }));
    const saved = runOf(tab.id).messages.filter((m) => m.change !== null);
    if (preview) {
      const n = saved[0]?.affected ?? preview.total;
      changed(
        `${preview.delete ? "Deleted" : "Updated"} ${plural(n, "row")} in ${preview.table}`,
        saved[0]?.change ?? null,
      );
    } else if (saved.length) client.invalidateQueries({ queryKey: ["changes"] });
  } catch (e) {
    const error = toError(e);
    patchRun(tab.id, (r) => ({
      running: false,
      error,
      elapsedMs: Date.now() - r.startedAt,
      active: "messages",
    }));
  }
  client.invalidateQueries({ queryKey: ["history"] });
  if (ddl.test(text)) refreshCatalog(tab.connection).catch(() => {});
  return runOf(tab.id).error;
}

export async function refreshCatalog(connection: string) {
  const c = await ipc.catalog(connection, true);
  client.setQueryData([connection, "catalog"], c);
  client.invalidateQueries({ queryKey: [connection, "detail"] });
}

export async function explainSql(tab: Tab, text: string, analyze: boolean) {
  if (!text.trim() || runOf(tab.id).running) return;
  patchRun(tab.id, (r) => ({
    ...idle,
    running: true,
    stopping: false,
    startedAt: Date.now(),
    inTransaction: r.inTransaction,
  }));
  try {
    const plan = await ipc.explain(tab.connection, text, analyze);
    patchRun(tab.id, (r) => ({ running: false, plan, active: "plan", elapsedMs: Date.now() - r.startedAt }));
  } catch (e) {
    patchRun(tab.id, { running: false, error: toError(e), active: "messages" });
  }
}

/** Reads a table with its filters and order applied by the server. */
export async function loadTable(
  tab: Tab,
  o: { filters?: FilterRule[]; sort?: SortRule | null; limit?: number } = {},
) {
  if (!tab.schema || !tab.table) return;
  const run = runOf(tab.id);
  if (run.running) await ipc.cancelRun(tab.id);
  const old = run.results[0];
  const filters = o.filters ?? old?.filters ?? [];
  const sort = o.sort === undefined ? (old?.sort ?? null) : o.sort;
  const cols = old?.columns ?? [];
  const query: Browse = {
    schema: tab.schema,
    table: tab.table,
    filters: filters.flatMap((f) => {
      const c = cols[f.column];
      return c ? [{ column: c.name, kind: c.kind, op: f.op, value: f.value }] : [];
    }),
    sort: sort && cols[sort.column] ? [cols[sort.column]?.name ?? "", sort.descending] : null,
  };
  const token = Date.now() + Math.random();
  patchRun(tab.id, { running: true, stopping: false, startedAt: token, error: null, staged: clean });
  const on = listen(tab.id);
  let fresh = false;
  try {
    const browsed = await ipc.browse(tab.connection, tab.id, query, o.limit ?? get().prefs.rowLimit, (e) => {
      // The old rows stay on screen until the first new ones arrive.
      if (e.type === "resultStart" && !fresh) {
        fresh = true;
        patchRun(tab.id, { results: [] });
        on(e);
        patchResult(tab.id, e.resultId, { filters, sort });
      } else on(e);
    });
    patchRun(tab.id, { running: false, browsed, elapsedMs: browsed.elapsedMs });
  } catch (e) {
    if (runOf(tab.id).startedAt !== token) return;
    const error = toError(e);
    patchRun(tab.id, { running: false, error: error.kind === "cancelled" ? null : error });
  }
}

/** Filters or sorts rows that are already here. */
export async function setView(tab: string, r: Result, filters: FilterRule[], sort: SortRule | null) {
  patchResult(tab, r.id, { filters, sort });
  try {
    const visible = await ipc.setView(
      r.id,
      filters.map(({ column, op, value }) => ({ column, op, value })),
      sort,
    );
    patchResult(tab, r.id, { visible });
    r.cache.reset();
  } catch (e) {
    report(e);
  }
}

// ---- helpers -----------------------------------------------------------------------

export async function copyText(text: string, what = "Copied") {
  try {
    await navigator.clipboard.writeText(text);
    toast(what);
  } catch (e) {
    toast("Querywell could not use the clipboard.", { tone: "danger", detail: String(e) });
  }
}

export async function copyRows(
  r: Result,
  rows: [number, number],
  cols: number[],
  format: Format,
  header: boolean,
) {
  try {
    const text = await ipc.formatRows(r.id, [rows], cols, format, header);
    await copyText(text, `Copied ${plural(rows[1] - rows[0] + 1, "row")}`);
  } catch (e) {
    report(e);
  }
}

export const titleFor = (sql: string) => oneLine(sql).slice(0, 40) || "Query";
export const dialectOf = (id: string): Dialect => profileOf(id)?.engine ?? "sqlite";
export function connColor(p: Profile | undefined) {
  return { "--conn": `var(--c-${p?.color ?? "graphite"})` } as React.CSSProperties;
}
export { dismiss };
export const showSettings = {
  connection: (id: string) => show({ type: "connection", profile: profileOf(id) ?? null }),
  busy: () => toast("Rows are still arriving. Sort once the query has finished."),
};
