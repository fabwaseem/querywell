// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import {
  IconBan,
  IconCopy,
  IconFileExport,
  IconFilter,
  IconLayoutSidebarRightExpand,
  IconMessage2,
  IconRoute,
} from "@tabler/icons-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { Button, cx, ErrorNotice, IconButton, type Item, Spinner } from "@/components/ui";
import { copyRows, openUndo, setView, showSettings } from "@/lib/actions";
import { count, duration, oneLine, plural } from "@/lib/format";
import { type Column, type Format, ipc } from "@/lib/ipc";
import {
  type FilterRule,
  patchRun,
  type Result,
  type SortRule,
  setPrefs,
  show,
  type Tab,
  useRun,
  useStore,
} from "@/lib/store";
import { ErrorFix } from "../editor/ErrorFix";
import { Plan } from "../explain/Plan";
import { Inspector } from "../table/Inspector";
import { FilterBar, newRule } from "./FilterBar";
import { Grid, type GridHandle } from "./Grid";
import { bounds, type Range } from "./geometry";
import { useSelection } from "./selection";

const formats: [Format, string][] = [
  ["csv", "CSV"],
  ["json", "JSON"],
  ["sql", "SQL INSERT"],
  ["markdown", "Markdown"],
];
const span = (a: number, b: number) => Array.from({ length: b - a + 1 }, (_, i) => a + i);

/** What every result grid offers on right-click. */
export function gridMenu(
  r: Result,
  range: Range,
  columns: Column[],
  o: { onFilter: (f: FilterRule) => void; onSort: (s: SortRule | null) => void; extra?: Item[] },
): Item[] {
  const b = bounds(range);
  const rows: [number, number] = [b.top, Math.min(b.bottom, r.visible - 1)];
  const cols = span(b.left, b.right);
  const { row, col } = range.focus;
  const column = columns[col];
  const cell = r.cache.row(row)?.[col];
  const whole = cell != null && typeof cell === "object" && cell.n > cell.v.length;
  const text = cell == null ? null : typeof cell === "string" ? cell : cell.v;
  const label =
    text === null ? "NULL" : text === "" ? "empty text" : text.length > 24 ? `${text.slice(0, 24)}…` : text;
  return [
    {
      label: "Copy",
      keys: "Ctrl+C",
      icon: <IconCopy size={14} />,
      onSelect: () => void copyRows(r, rows, cols, "tsv", false),
    },
    { label: "Copy with headers", onSelect: () => void copyRows(r, rows, cols, "tsv", true) },
    {
      label: "Copy as",
      items: formats.map(([f, l]) => ({ label: l, onSelect: () => void copyRows(r, rows, cols, f, true) })),
    },
    null,
    ...(o.extra ?? []),
    null,
    {
      label: "Filter",
      icon: <IconFilter size={14} />,
      disabled: row >= r.visible || whole,
      items: [
        {
          label: `Only ${label}`,
          onSelect: () =>
            o.onFilter(newRule(col, text === null ? "isNull" : text === "" ? "isEmpty" : "eq", text ?? "")),
        },
        {
          label: `Not ${label}`,
          disabled: text === "",
          onSelect: () => o.onFilter(newRule(col, text === null ? "notNull" : "ne", text ?? "")),
        },
      ],
    },
    {
      label: "Sort",
      items: [
        {
          label: `${column?.name ?? "Column"}, ascending`,
          onSelect: () => o.onSort({ column: col, descending: false }),
        },
        {
          label: `${column?.name ?? "Column"}, descending`,
          onSelect: () => o.onSort({ column: col, descending: true }),
        },
        { label: "Original order", disabled: !r.sort, onSelect: () => o.onSort(null) },
      ],
    },
  ];
}

/** Keeps the shared selection in step with the grid on screen. */
export function useGridSelection(result: string | undefined) {
  useEffect(() => {
    useSelection.setState({ result: result ?? null, range: null });
    return () => useSelection.setState({ result: null, range: null });
  }, [result]);
  return useCallback((range: Range) => useSelection.setState({ range }), []);
}

export function Results({ tab, onLoadAll }: { tab: Tab; onLoadAll: () => void }) {
  const run = useRun(tab.id);
  const result = typeof run.active === "number" ? run.results[run.active] : undefined;
  const failed = run.error && run.error.kind !== "cancelled";
  const pick = (active: typeof run.active) => patchRun(tab.id, { active });
  const [filtering, setFiltering] = useState(false);
  useEffect(() => {
    const filter = () => setFiltering(true);
    document.addEventListener("querywell:filter", filter);
    return () => document.removeEventListener("querywell:filter", filter);
  }, []);
  const inspector = useStore((s) => s.prefs.inspectorOpen);
  const tabs = "flex h-full items-center gap-1.5 border-r px-3 text-12 whitespace-nowrap";
  const look = (on: boolean) =>
    on ? "bg-sheet text-ink shadow-[inset_0_-2px_var(--focus)]" : "text-muted hover:text-ink";
  return (
    <section aria-label="Results" className="flex min-h-0 flex-1 flex-col">
      <div className="flex h-8 shrink-0 items-center border-b">
        <div
          role="tablist"
          aria-label="Results"
          className="flex h-full min-w-0 overflow-x-auto [scrollbar-width:none]"
        >
          {run.results.map((r, i) => (
            <button
              key={r.id}
              type="button"
              role="tab"
              aria-selected={run.active === i}
              title={r.sql.slice(0, 600)}
              className={cx(tabs, look(run.active === i))}
              onClick={() => pick(i)}
            >
              {r.state === null && <Spinner size={12} />}
              Result {run.results.length > 1 ? i + 1 : ""}
              <span className="font-mono text-11 text-faint">{count(r.rows)}</span>
              {(r.state === "cancelled" || r.state === "failed") && (
                <span className="text-warn">partial</span>
              )}
            </button>
          ))}
          {run.plan && (
            <button
              type="button"
              role="tab"
              aria-selected={run.active === "plan"}
              className={cx(tabs, look(run.active === "plan"))}
              onClick={() => pick("plan")}
            >
              <IconRoute size={14} /> Plan
            </button>
          )}
          <button
            type="button"
            role="tab"
            aria-selected={run.active === "messages"}
            className={cx(tabs, look(run.active === "messages"), failed && "text-danger!")}
            onClick={() => pick("messages")}
          >
            <IconMessage2 size={14} /> {failed ? "Error" : "Messages"}
            {run.messages.length > 0 && (
              <span className="font-mono text-11 text-faint">{run.messages.length}</span>
            )}
          </button>
        </div>
        <span className="flex-1" />
        {result && (
          <div className="flex shrink-0 items-center gap-0.5 px-1">
            {result.state === "limited" && (
              <span className="flex items-center gap-1 text-12 text-muted">
                Stopped at {plural(result.rows, "row")}
                <button type="button" className="btn btn-plain underline" onClick={onLoadAll}>
                  Load all
                </button>
              </span>
            )}
            <IconButton
              label="Filter rows"
              aria-pressed={filtering || result.filters.length > 0}
              disabled={result.state === null}
              onClick={() => setFiltering(!filtering)}
            >
              <IconFilter size={15} />
            </IconButton>
            <IconButton
              label="Export this result"
              disabled={result.state === null}
              onClick={() => show({ type: "export", connection: tab.connection, result })}
            >
              <IconFileExport size={15} />
            </IconButton>
            <IconButton
              label="Value panel"
              keys="Ctrl+I"
              aria-pressed={inspector}
              onClick={() => setPrefs({ inspectorOpen: !inspector })}
            >
              <IconLayoutSidebarRightExpand size={15} />
            </IconButton>
          </div>
        )}
      </div>
      {result ? (
        <ResultGrid
          key={result.id}
          tab={tab}
          result={result}
          filtering={filtering}
          onFiltering={setFiltering}
        />
      ) : run.active === "plan" && run.plan ? (
        <Plan plan={run.plan} />
      ) : (
        <Messages tab={tab} />
      )}
    </section>
  );
}

function ResultGrid({
  tab,
  result,
  filtering,
  onFiltering,
}: {
  tab: Tab;
  result: Result;
  filtering: boolean;
  onFiltering: (on: boolean) => void;
}) {
  const grid = useRef<GridHandle>(null);
  const onSelect = useGridSelection(result.id);
  const apply = (filters: FilterRule[], sort: SortRule | null) => void setView(tab.id, result, filters, sort);
  const sort = (s: SortRule | null) => {
    if (result.state === null) return void showSettings.busy();
    apply(result.filters, s);
  };
  return (
    <div className="flex min-h-0 flex-1">
      <div className="flex min-w-0 flex-1 flex-col">
        {(filtering || result.filters.length > 0) && (
          <FilterBar
            columns={result.columns}
            filters={result.filters}
            onApply={(f) => apply(f, result.sort)}
            onClose={() => onFiltering(false)}
          />
        )}
        <div className="relative min-h-0 flex-1">
          <Grid
            ref={grid}
            id={result.id}
            label="Query result"
            columns={result.columns}
            cache={result.cache}
            rows={result.visible}
            sort={result.sort}
            onSort={sort}
            onSelect={onSelect}
            onCopy={(r) => {
              const b = bounds(r);
              void copyRows(result, [b.top, b.bottom], span(b.left, b.right), "tsv", false);
            }}
            onInspect={() => setPrefs({ inspectorOpen: true })}
            loadFull={async (row, col) => (await ipc.cell(result.id, row, col)).text}
            menu={(r) =>
              gridMenu(result, r, result.columns, {
                onFilter: (f) => apply([...result.filters, f], result.sort),
                onSort: sort,
              })
            }
          />
          {result.visible === 0 && (
            <div className="pointer-events-none absolute inset-0 grid place-items-center text-muted">
              {result.state === null
                ? "Waiting for the first rows"
                : result.rows
                  ? "No row matches the filter."
                  : "The query returned no rows."}
            </div>
          )}
        </div>
      </div>
      <Inspector result={result} />
    </div>
  );
}

function Messages({ tab }: { tab: Tab }) {
  const run = useRun(tab.id);
  const cancelled = run.error?.kind === "cancelled";
  return (
    <div className="min-h-0 flex-1 overflow-auto bg-sheet p-3">
      {run.running && !run.messages.length && (
        <p className="flex items-center gap-2 text-muted">
          <Spinner /> Running
        </p>
      )}
      {run.error && !cancelled && (
        <div className="mb-3 max-w-[760px]">
          <ErrorNotice
            error={run.error}
            action={
              run.error.kind === "readOnly" || run.error.kind === "connect" ? (
                <Button onClick={() => showSettings.connection(tab.connection)}>Connection settings</Button>
              ) : run.error.position !== undefined ? (
                <ErrorFix error={run.error} connection={tab.connection} />
              ) : undefined
            }
          />
        </div>
      )}
      {cancelled && (
        <p className="mb-3 flex items-center gap-2 text-muted">
          <IconBan size={15} /> You cancelled this after {duration(run.elapsedMs ?? 0)}. Rows that had arrived
          are kept.
        </p>
      )}
      <ol className="flex flex-col gap-1">
        {run.messages.map((m, i) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: messages only ever append
          <li key={i} className="flex items-baseline gap-3 text-12">
            <span className="w-16 shrink-0 text-right font-mono text-faint">{duration(m.elapsedMs)}</span>
            <span className="w-40 shrink-0">
              {m.affected === null ? `${m.verb} done` : `${m.verb}, ${plural(m.affected, "row")}`}
            </span>
            <span className="selectable truncate font-mono text-muted">{oneLine(m.sql).slice(0, 300)}</span>
            {m.change !== null && (
              <button
                type="button"
                className="shrink-0 font-semibold underline"
                onClick={() => void openUndo(m.change ?? 0)}
              >
                Undo
              </button>
            )}
          </li>
        ))}
      </ol>
      {!run.running && !run.error && !run.messages.length && (
        <p className="text-muted">Statements that return no rows report here.</p>
      )}
    </div>
  );
}
