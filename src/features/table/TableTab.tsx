// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import {
  IconArrowBackUp,
  IconFileExport,
  IconFilter,
  IconLayoutSidebarRightExpand,
  IconLock,
  IconPlus,
  IconRefresh,
  IconRowRemove,
} from "@tabler/icons-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { Button, ErrorNotice, IconButton, Segments, Spinner } from "@/components/ui";
import { copyRows, loadTable } from "@/lib/actions";
import { plural } from "@/lib/format";
import { ipc, type NewValue } from "@/lib/ipc";
import {
  type FilterRule,
  patchRun,
  patchTab,
  runOf,
  type SortRule,
  setPrefs,
  show,
  type Tab,
  toast,
  useRun,
  useStore,
} from "@/lib/store";
import { keys } from "@/lib/system";
import { FilterBar } from "../grid/FilterBar";
import { Grid, type GridHandle } from "../grid/Grid";
import { bounds } from "../grid/geometry";
import { gridMenu, useGridSelection } from "../grid/Results";
import { useSelection } from "../grid/selection";
import { addRow, countChanges, none, redo, setCells, stage, toggleDelete, undo } from "./edits";
import { Inspector } from "./Inspector";
import { Structure } from "./Structure";

export function TableTab({ tab }: { tab: Tab }) {
  const pane = tab.pane ?? "data";
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {pane === "data" ? <Data tab={tab} /> : <StructurePane tab={tab} />}
    </div>
  );
}

const Panes = ({ tab }: { tab: Tab }) => (
  <Segments
    label="View"
    value={tab.pane ?? "data"}
    options={[
      { value: "data", label: "Data" },
      { value: "structure", label: "Structure" },
    ]}
    onChange={(pane) => patchTab(tab.id, { pane })}
  />
);

function StructurePane({ tab }: { tab: Tab }) {
  return (
    <>
      <div className="flex h-9 shrink-0 items-center gap-2 border-b px-1.5">
        <Panes tab={tab} />
      </div>
      <Structure tab={tab} />
    </>
  );
}

function Data({ tab }: { tab: Tab }) {
  const run = useRun(tab.id);
  const result = run.results[0];
  const [filtering, setFiltering] = useState(false);
  const inspector = useStore((s) => s.prefs.inspectorOpen);
  const grid = useRef<GridHandle>(null);
  const onSelect = useGridSelection(result?.id);
  const staged = run.staged;
  const changes = staged.now;
  const n = countChanges(changes);
  const editable = !!run.browsed && !run.browsed.locked && !run.running;

  /** Anything that reloads the rows first asks about staged edits. */
  const reload = useCallback(
    (o: Parameters<typeof loadTable>[1] = {}) => {
      if (!countChanges(runOf(tab.id).staged.now)) return void loadTable(tab, o);
      show({
        type: "confirm",
        title: "Discard staged changes?",
        body: "Loading the table again drops the changes you have not saved.",
        action: "Discard and reload",
        danger: true,
        go: () => void loadTable(tab, o),
        other: { label: "Review changes", go: () => show({ type: "review", tab: tab.id }) },
      });
    },
    [tab],
  );

  // biome-ignore lint/correctness/useExhaustiveDependencies: loads once when the tab first shows
  useEffect(() => {
    const r = runOf(tab.id);
    if (!r.results.length && !r.running) void loadTable(tab);
  }, [tab.id]);
  useEffect(() => {
    const on = () => reload();
    const filter = () => setFiltering(true);
    document.addEventListener("querywell:refresh", on);
    document.addEventListener("querywell:filter", filter);
    return () => {
      document.removeEventListener("querywell:refresh", on);
      document.removeEventListener("querywell:filter", filter);
    };
  }, [reload]);

  const edit = useCallback(
    (cells: { row: number; col: number; value: NewValue | null }[]) => {
      const loaded = runOf(tab.id).results[0]?.visible ?? 0;
      patchRun(tab.id, (r) => ({ staged: stage(r.staged, setCells(r.staged.now, loaded, cells)) }));
    },
    [tab.id],
  );
  const insert = () => {
    if (!result || !editable) return;
    patchRun(tab.id, (r) => ({ staged: stage(r.staged, addRow(r.staged.now)) }));
    const row = result.visible + changes.inserted.length;
    requestAnimationFrame(() => grid.current?.select({ row, col: 0 }));
  };
  const removeRows = (from: number, to: number) => {
    if (result && editable)
      patchRun(tab.id, (r) => ({
        staged: stage(r.staged, toggleDelete(r.staged.now, result.visible, from, to)),
      }));
  };
  const discard = () => {
    patchRun(tab.id, (r) => ({ staged: stage(r.staged, none) }));
    toast(`Discarded ${plural(n, "change")}`, {
      action: { label: "Undo", go: () => patchRun(tab.id, (r) => ({ staged: undo(r.staged) })) },
    });
  };
  const selection = () => {
    const r = useSelection.getState().range;
    return r ? bounds(r) : null;
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if ((e.target as HTMLElement).closest("input, textarea")) return;
    const ctrl = e.ctrlKey || e.metaKey;
    const key = e.key.toLowerCase();
    if (ctrl && key === "z" && !e.shiftKey) patchRun(tab.id, (r) => ({ staged: undo(r.staged) }));
    else if (ctrl && (key === "y" || (key === "z" && e.shiftKey)))
      patchRun(tab.id, (r) => ({ staged: redo(r.staged) }));
    else if (ctrl && key === "insert") insert();
    else return;
    e.preventDefault();
  };

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: catches keys from the grid inside
    <div className="flex min-h-0 flex-1 flex-col" onKeyDown={onKeyDown}>
      <div role="toolbar" aria-label="Table" className="flex h-9 shrink-0 items-center gap-1 border-b px-1.5">
        <Panes tab={tab} />
        <span className="mx-1 h-4 w-px bg-line" />
        <IconButton label="Refresh" keys="F5" onClick={() => reload()}>
          {run.running ? <Spinner size={15} /> : <IconRefresh size={15} />}
        </IconButton>
        <IconButton
          label="Filter"
          aria-pressed={filtering || !!result?.filters.length}
          disabled={!result}
          onClick={() => setFiltering(!filtering)}
        >
          <IconFilter size={15} />
        </IconButton>
        <IconButton
          label="Export"
          onClick={() =>
            show({
              type: "export",
              connection: tab.connection,
              tables: [[tab.schema ?? "", tab.table ?? ""]],
              result,
            })
          }
        >
          <IconFileExport size={15} />
        </IconButton>
        {run.browsed?.locked ? (
          <span
            className="flex min-w-0 items-center gap-1.5 px-2 text-12 text-muted"
            title={run.browsed.locked}
          >
            <IconLock size={13} className="shrink-0" /> <span className="truncate">{run.browsed.locked}</span>
          </span>
        ) : (
          <>
            <span className="mx-1 h-4 w-px bg-line" />
            <IconButton label="Add a row" keys="Ctrl+Insert" disabled={!editable} onClick={insert}>
              <IconPlus size={15} />
            </IconButton>
            <IconButton
              label="Delete the selected rows"
              keys="Ctrl+Delete"
              disabled={!editable}
              onClick={() => {
                const b = selection();
                if (b) removeRows(b.top, b.bottom);
              }}
            >
              <IconRowRemove size={15} />
            </IconButton>
          </>
        )}
        <span className="flex-1" />
        {n > 0 && (
          <>
            <IconButton
              label="Undo"
              keys="Ctrl+Z"
              disabled={!staged.past.length}
              onClick={() => patchRun(tab.id, (r) => ({ staged: undo(r.staged) }))}
            >
              <IconArrowBackUp size={15} />
            </IconButton>
            <Button variant="plain" onClick={discard}>
              Discard
            </Button>
            <Button
              variant="primary"
              title={keys("Ctrl+S")}
              onClick={() => show({ type: "review", tab: tab.id })}
            >
              Review {plural(n, "change")}
            </Button>
          </>
        )}
        {result?.state === "limited" && n === 0 && (
          <span className="flex items-center gap-1 text-12 text-muted">
            First {plural(result.rows, "row")}
            <button type="button" className="btn btn-plain underline" onClick={() => reload({ limit: 0 })}>
              Load all
            </button>
          </span>
        )}
        <IconButton
          label="Value panel"
          keys="Ctrl+I"
          aria-pressed={inspector}
          onClick={() => setPrefs({ inspectorOpen: !inspector })}
        >
          <IconLayoutSidebarRightExpand size={15} />
        </IconButton>
      </div>
      {result && (filtering || result.filters.length > 0) && (
        <FilterBar
          columns={result.columns}
          filters={result.filters}
          onApply={(filters) => reload({ filters })}
          onClose={() => setFiltering(false)}
        />
      )}
      {run.error && (
        <div className="p-2">
          <ErrorNotice
            error={run.error}
            action={
              <>
                <Button onClick={() => void loadTable(tab)}>Try again</Button>
                {!!result?.filters.length && (
                  <Button onClick={() => void loadTable(tab, { filters: [], sort: null })}>
                    Clear filters
                  </Button>
                )}
              </>
            }
          />
        </div>
      )}
      <div className="flex min-h-0 flex-1 bg-sheet">
        {result ? (
          <>
            <div className="relative min-w-0 flex-1">
              <Grid
                key={result.id}
                ref={grid}
                id={result.id}
                label={`Rows of ${tab.table}`}
                columns={result.columns}
                cache={result.cache}
                rows={result.visible}
                sort={result.sort}
                keys={run.browsed?.key}
                changes={changes}
                editable={editable}
                onSort={(sort) => reload({ sort })}
                onSelect={onSelect}
                onEdit={edit}
                onDeleteRows={removeRows}
                onCopy={(r) => {
                  const b = bounds(r);
                  const cols = Array.from({ length: b.right - b.left + 1 }, (_, i) => b.left + i);
                  if (b.top < result.visible)
                    void copyRows(
                      result,
                      [b.top, Math.min(b.bottom, result.visible - 1)],
                      cols,
                      "tsv",
                      false,
                    );
                }}
                onInspect={() => setPrefs({ inspectorOpen: true })}
                loadFull={async (row, col) => (await ipc.cell(result.id, row, col)).text}
                menu={(r) => {
                  const b = bounds(r);
                  const cells = (value: NewValue | null) => {
                    const out = [];
                    for (let row = b.top; row <= b.bottom; row++)
                      for (let col = b.left; col <= b.right; col++) out.push({ row, col, value });
                    edit(out);
                  };
                  const gone = changes.deleted[b.top];
                  return gridMenu(result, r, result.columns, {
                    onFilter: (f: FilterRule) => reload({ filters: [...result.filters, f] }),
                    onSort: (s: SortRule | null) => reload({ sort: s }),
                    extra: editable
                      ? [
                          {
                            label: "Set to NULL",
                            keys: "Ctrl+Backspace",
                            onSelect: () => cells({ type: "null" }),
                          },
                          { label: "Set to default", onSelect: () => cells({ type: "default" }) },
                          { label: "Reset", onSelect: () => cells(null) },
                          null,
                          { label: "Add a row", keys: "Ctrl+Insert", onSelect: insert },
                          {
                            label: gone
                              ? "Keep these rows"
                              : b.top === b.bottom
                                ? "Delete row"
                                : "Delete rows",
                            keys: "Ctrl+Delete",
                            danger: !gone,
                            onSelect: () => removeRows(b.top, b.bottom),
                          },
                        ]
                      : [],
                  });
                }}
              />
              {result.visible === 0 && !changes.inserted.length && (
                <div className="pointer-events-none absolute inset-0 grid place-items-center text-muted">
                  {run.running
                    ? "Waiting for the first rows"
                    : result.filters.length
                      ? "No row matches the filter."
                      : editable
                        ? null
                        : "This table is empty."}
                  {editable && !run.running && !result.filters.length && (
                    <div className="pointer-events-auto grid justify-items-center gap-3">
                      This table is empty.
                      <div className="flex gap-2">
                        <Button title={keys("Ctrl+Insert")} onClick={insert}>
                          Add a row
                        </Button>
                        <Button
                          onClick={() =>
                            show({
                              type: "import",
                              connection: tab.connection,
                              target: [tab.schema ?? "", tab.table ?? ""],
                            })
                          }
                        >
                          Import a file
                        </Button>
                      </div>
                    </div>
                  )}
                </div>
              )}
            </div>
            <Inspector
              result={result}
              changes={changes}
              onEdit={editable ? (row, col, value) => edit([{ row, col, value }]) : undefined}
            />
          </>
        ) : (
          !run.error && (
            <div className="grid flex-1 place-items-center text-muted">
              <span className="flex items-center gap-2">
                <Spinner /> Loading {tab.table}
              </span>
            </div>
          )
        )}
      </div>
    </div>
  );
}
