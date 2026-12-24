// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconArrowDown, IconArrowUp, IconKey } from "@tabler/icons-react";
import {
  forwardRef,
  memo,
  useCallback,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { ContextMenu, type Item } from "@/components/ui";
import type { Column, NewValue, WireCell } from "@/lib/ipc";
import type { SortRule } from "@/lib/store";
import type { Changes } from "../table/edits";
import type { RowCache } from "./cache";
import {
  bounds,
  cellText,
  guessWidths,
  HEAD,
  move,
  type Pos,
  type Range,
  ROW,
  reveal,
  rowAt,
  scrollHeight,
} from "./geometry";

export interface GridHandle {
  focus: () => void;
  select: (p: Pos) => void;
}
interface Props {
  id: string;
  label: string;
  columns: Column[];
  cache: RowCache;
  /** Rows that came from the server. Staged new rows follow them. */
  rows: number;
  sort: SortRule | null;
  keys?: string[];
  changes?: Changes;
  editable?: boolean;
  onSort?: (s: SortRule | null) => void;
  onSelect: (r: Range) => void;
  onEdit?: (cells: { row: number; col: number; value: NewValue | null }[]) => void;
  onDeleteRows?: (from: number, to: number) => void;
  onCopy: (r: Range) => void;
  onInspect: () => void;
  /** Full text for a value that was cut for display. */
  loadFull: (row: number, col: number) => Promise<string>;
  menu: (r: Range) => Item[];
}

const widthMemory = new Map<string, number[]>();

export const Grid = forwardRef<GridHandle, Props>(function Grid(p, ref) {
  const { columns, cache, rows, changes, editable } = p;
  useSyncExternalStore(cache.subscribe, cache.snapshot);
  const box = useRef<HTMLDivElement>(null);
  const [view, setView] = useState({ w: 800, h: 400 });
  const [scroll, setScroll] = useState({ top: 0, left: 0 });
  const [range, setRange] = useState<Range>({ anchor: { row: 0, col: 0 }, focus: { row: 0, col: 0 } });
  const [editing, setEditing] = useState<{ at: Pos; text: string; fresh: boolean } | null>(null);
  const [widths, setWidths] = useState<number[]>(() => widthMemory.get(p.id) ?? guessWidths(columns, []));
  const measured = useRef(widthMemory.has(p.id));

  const total = rows + (changes?.inserted.length ?? 0);
  const gutter = Math.max(44, String(Math.max(total, 1)).length * 7 + 20);
  const lefts = useMemo(() => {
    let x = 0;
    return widths.map((w) => {
      const at = x;
      x += w;
      return at;
    });
  }, [widths]);
  const contentWidth = (lefts.at(-1) ?? 0) + (widths.at(-1) ?? 0);
  const viewH = Math.max(ROW, view.h - HEAD);

  // Column widths settle once, from the first rows that arrive.
  if (!measured.current && cache.row(0)) {
    measured.current = true;
    const sample: WireCell[][] = [];
    for (let i = 0; i < 100; i++) {
      const r = cache.row(i);
      if (r) sample.push(r);
    }
    const w = guessWidths(columns, sample);
    widthMemory.set(p.id, w);
    setWidths(w);
  }

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const o = new ResizeObserver(() => setView({ w: el.clientWidth, h: el.clientHeight }));
    o.observe(el);
    return () => o.disconnect();
  }, []);

  const exact = rowAt(scroll.top, total, viewH);
  const first = Math.max(0, Math.floor(exact) - 4);
  const last = Math.min(total - 1, Math.ceil(exact + viewH / ROW) + 4);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the version brings back dropped rows
  useEffect(() => {
    if (rows > 0) cache.need(first - 20, last + 40, rows);
  }, [cache, first, last, rows, cache.version]);

  let colFrom = lefts.findIndex((x, i) => x + (widths[i] ?? 0) > scroll.left);
  if (colFrom < 0) colFrom = 0;
  let colTo = colFrom;
  while (colTo < columns.length - 1 && (lefts[colTo + 1] ?? 0) < scroll.left + view.w - gutter) colTo++;

  const { onSelect } = p;
  const select = useCallback(
    (next: Range, scrollTo = true) => {
      setRange(next);
      onSelect(next);
      const el = box.current;
      if (!el || !scrollTo) return;
      const top = reveal(next.focus.row, el.scrollTop, total, viewH);
      if (top !== null) el.scrollTop = Math.max(0, top);
      const x = lefts[next.focus.col] ?? 0;
      const w = widths[next.focus.col] ?? 0;
      const room = view.w - gutter;
      if (x < el.scrollLeft) el.scrollLeft = x;
      else if (x + w > el.scrollLeft + room) el.scrollLeft = Math.min(x, x + w - room);
    },
    [onSelect, total, viewH, lefts, widths, view.w, gutter],
  );
  // When the value panel opens, the grid narrows. Keep the active cell in sight.
  const lastWidth = useRef(view.w);
  // biome-ignore lint/correctness/useExhaustiveDependencies: only a change of width matters
  useEffect(() => {
    const el = box.current;
    const narrower = view.w < lastWidth.current;
    lastWidth.current = view.w;
    if (!el || !narrower) return;
    const x = lefts[range.focus.col] ?? 0;
    const end = x + (widths[range.focus.col] ?? 0);
    const room = view.w - gutter;
    if (x >= el.scrollLeft && end > el.scrollLeft + room) el.scrollLeft = Math.min(x, end - room);
  }, [view.w]);
  useImperativeHandle(ref, () => ({
    focus: () => box.current?.focus(),
    select: (pos) => {
      select({ anchor: pos, focus: pos });
      box.current?.focus();
    },
  }));

  const valueAt = (row: number, col: number): { cell: WireCell | undefined; staged?: NewValue } => {
    if (row >= rows) {
      const v = changes?.inserted[row - rows]?.values[col];
      return { cell: undefined, staged: v ?? { type: "default" } };
    }
    return { cell: cache.row(row)?.[col], staged: changes?.updated[row]?.[col] };
  };

  const startEdit = async (at: Pos, typed?: string) => {
    if (!editable || changes?.deleted[at.row]) return;
    if (typed !== undefined) return setEditing({ at, text: typed, fresh: true });
    const { cell, staged } = valueAt(at.row, at.col);
    if (staged) return setEditing({ at, text: staged.type === "text" ? staged.text : "", fresh: false });
    if (cell && typeof cell === "object" && cell.n > cell.v.length) {
      try {
        setEditing({ at, text: await p.loadFull(at.row, at.col), fresh: false });
      } catch {
        // The loader reports its own failure.
      }
      return;
    }
    setEditing({ at, text: cellText(cell), fresh: false });
  };
  const commit = (text: string, step: "down" | "right" | "left" | null) => {
    if (!editing) return;
    const { row, col } = editing.at;
    const { cell, staged } = valueAt(row, col);
    const before = staged
      ? staged.type === "text"
        ? staged.text
        : null
      : cell == null
        ? null
        : cellText(cell);
    // Opening a NULL cell and leaving it empty is not an edit.
    if (text !== before && !(before === null && text === "" && !editing.fresh)) {
      const back = !staged ? null : cell != null && typeof cell === "string" && cell === text;
      p.onEdit?.([{ row, col, value: back ? null : { type: "text", text } }]);
    }
    setEditing(null);
    box.current?.focus();
    if (step) {
      const key = { down: "ArrowDown", right: "ArrowRight", left: "ArrowLeft" }[step];
      const next = move(editing.at, key, false, total, columns.length, 1) ?? editing.at;
      select({ anchor: next, focus: next });
    }
  };

  const eachSelected = (value: NewValue | null) => {
    const b = bounds(range);
    const cells = [];
    for (let row = b.top; row <= b.bottom; row++)
      for (let col = b.left; col <= b.right; col++) cells.push({ row, col, value });
    p.onEdit?.(cells);
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (editing || !total) return;
    const ctrl = e.ctrlKey || e.metaKey;
    const next = e.altKey
      ? null
      : move(range.focus, e.key, ctrl, total, columns.length, Math.floor(viewH / ROW) - 1);
    if (next) {
      e.preventDefault();
      select({ anchor: e.shiftKey ? range.anchor : next, focus: next });
      return;
    }
    const key = e.key.toLowerCase();
    const end = { row: total - 1, col: columns.length - 1 };
    let used = true;
    if (ctrl && key === "a") select({ anchor: { row: 0, col: 0 }, focus: end }, false);
    else if (ctrl && key === "c") p.onCopy(range);
    else if (key === " " && e.shiftKey)
      select(
        { anchor: { row: range.anchor.row, col: 0 }, focus: { row: range.focus.row, col: end.col } },
        false,
      );
    else if (key === " " && ctrl)
      select(
        { anchor: { row: 0, col: range.anchor.col }, focus: { row: end.row, col: range.focus.col } },
        false,
      );
    else if (key === " " && !e.altKey) p.onInspect();
    else if (key === "tab") {
      const to = move(range.focus, e.shiftKey ? "ArrowLeft" : "ArrowRight", false, total, columns.length, 1);
      if (!to || to.col === range.focus.col) return;
      select({ anchor: to, focus: to });
    } else if (key === "enter" || key === "f2") {
      if (editable) void startEdit(range.focus);
      else p.onInspect();
    } else if (editable && ctrl && key === "backspace") eachSelected({ type: "null" });
    else if (editable && ctrl && key === "delete") {
      const b = bounds(range);
      p.onDeleteRows?.(b.top, b.bottom);
    } else if (editable && !ctrl && !e.altKey && e.key.length === 1) void startEdit(range.focus, e.key);
    else used = false;
    if (used) e.preventDefault();
  };

  const hit = (e: React.MouseEvent): Pos | null => {
    const el = (e.target as HTMLElement).closest<HTMLElement>("[data-row]");
    if (!el) return null;
    return { row: Number(el.dataset.row), col: Number(el.dataset.col ?? -1) };
  };
  const drag = useRef(false);
  const onMouseDown = (e: React.MouseEvent) => {
    if ((e.target as HTMLElement).closest("input")) return;
    const at = hit(e);
    if (!at) return;
    const b = bounds(range);
    const inside =
      at.row >= b.top && at.row <= b.bottom && (at.col < 0 || (at.col >= b.left && at.col <= b.right));
    if (e.button === 2 && inside) return;
    const right = columns.length - 1;
    const wholeRow = at.col < 0;
    const focus = wholeRow ? { row: at.row, col: right } : at;
    const start = wholeRow ? { row: at.row, col: 0 } : at;
    select(
      { anchor: e.shiftKey ? { row: range.anchor.row, col: wholeRow ? 0 : range.anchor.col } : start, focus },
      !wholeRow,
    );
    if (e.button !== 0) return;
    drag.current = true;
    window.addEventListener("mouseup", () => (drag.current = false), { once: true });
  };
  const onMouseOver = (e: React.MouseEvent) => {
    if (!drag.current) return;
    const at = hit(e);
    if (at)
      select({ anchor: range.anchor, focus: { row: at.row, col: at.col < 0 ? columns.length - 1 : at.col } });
  };

  const sel = bounds(range);
  const list = [];
  for (let i = first; i <= last; i++) {
    const isNew = i >= rows;
    const inRange = i >= sel.top && i <= sel.bottom;
    list.push(
      <Row
        key={isNew ? `new-${changes?.inserted[i - rows]?.id}` : i}
        id={p.id}
        index={i}
        y={(i - first) * ROW}
        data={isNew ? undefined : cache.row(i)}
        columns={columns}
        widths={widths}
        lefts={lefts}
        from={colFrom}
        to={colTo}
        gutter={gutter}
        selFrom={inRange ? sel.left : -1}
        selTo={inRange ? sel.right : -1}
        active={i === range.focus.row ? range.focus.col : -1}
        staged={isNew ? changes?.inserted[i - rows]?.values : changes?.updated[i]}
        state={isNew ? "new" : changes?.deleted[i] ? "deleted" : undefined}
      />,
    );
  }
  // The block of rows is placed so its first row lands where the exact scroll position says.
  const y = scroll.top + (first - exact) * ROW;

  const resize = (e: React.PointerEvent, i: number) => {
    e.stopPropagation();
    e.preventDefault();
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    const from = e.clientX;
    const start = widths[i] ?? 100;
    const go = (m: PointerEvent) =>
      setWidths((w) => {
        const next = w.map((x, n) => (n === i ? Math.max(40, start + m.clientX - from) : x));
        widthMemory.set(p.id, next);
        return next;
      });
    el.addEventListener("pointermove", go);
    el.addEventListener("lostpointercapture", () => el.removeEventListener("pointermove", go), {
      once: true,
    });
  };
  const fitColumn = (i: number) => {
    const sample: WireCell[][] = [];
    for (let r = first; r <= last; r++) {
      const d = cache.row(r);
      if (d) sample.push(d);
    }
    const w = guessWidths(columns, sample)[i] ?? 100;
    setWidths((old) => old.map((x, n) => (n === i ? w : x)));
  };

  return (
    <ContextMenu items={() => p.menu(range)} className="h-full min-h-0">
      <div
        ref={box}
        role="grid"
        aria-label={p.label}
        aria-rowcount={total + 1}
        aria-colcount={columns.length}
        aria-multiselectable
        aria-activedescendant={total ? `${p.id}-${range.focus.row}-${range.focus.col}` : undefined}
        tabIndex={0}
        className="datagrid h-full"
        onScroll={(e) => setScroll({ top: e.currentTarget.scrollTop, left: e.currentTarget.scrollLeft })}
        onKeyDown={onKeyDown}
        onMouseDown={onMouseDown}
        onMouseOver={onMouseOver}
        onDoubleClick={(e) => {
          const at = hit(e);
          if (!at || at.col < 0) return;
          if (editable) void startEdit(at);
          else p.onInspect();
        }}
      >
        <div
          style={{ height: scrollHeight(total) + HEAD, width: contentWidth + gutter, position: "relative" }}
        >
          <div role="row" aria-rowindex={1} className="grid-head" style={{ width: contentWidth + gutter }}>
            <div className="grid-corner" style={{ width: gutter }} />
            {columns.slice(colFrom, colTo + 1).map((c, n) => {
              const i = colFrom + n;
              const on = p.sort?.column === i;
              return (
                <div
                  key={i}
                  role="columnheader"
                  tabIndex={-1}
                  aria-sort={on ? (p.sort?.descending ? "descending" : "ascending") : "none"}
                  aria-colindex={i + 1}
                  className="grid-title"
                  data-on={on}
                  style={{ left: gutter + (lefts[i] ?? 0), width: widths[i] }}
                  title={`${c.name}\n${c.typeName}`}
                  onClick={() =>
                    p.onSort?.(
                      !on
                        ? { column: i, descending: false }
                        : p.sort?.descending
                          ? null
                          : { column: i, descending: true },
                    )
                  }
                  onKeyDown={() => {}}
                >
                  {p.keys?.includes(c.name) && (
                    <IconKey size={12} className="shrink-0 text-faint" aria-label="Key" />
                  )}
                  <span className="truncate">{c.name}</span>
                  <span className="max-w-[45%] shrink-0 truncate text-11 text-faint">{c.typeName}</span>
                  {on &&
                    (p.sort?.descending ? (
                      <IconArrowDown size={12} className="ml-auto shrink-0" />
                    ) : (
                      <IconArrowUp size={12} className="ml-auto shrink-0" />
                    ))}
                  <span
                    aria-hidden
                    className="grid-resize"
                    onPointerDown={(e) => resize(e, i)}
                    onClick={(e) => e.stopPropagation()}
                    onDoubleClick={(e) => {
                      e.stopPropagation();
                      fitColumn(i);
                    }}
                  />
                </div>
              );
            })}
          </div>
          <div
            style={{
              position: "absolute",
              top: HEAD,
              left: 0,
              // The row numbers are sticky inside this box, so it must be as wide as the rows.
              width: contentWidth + gutter,
              transform: `translateY(${y}px)`,
            }}
          >
            {list}
            {editing && (
              <CellInput
                key={`${editing.at.row}-${editing.at.col}`}
                text={editing.text}
                label={`${columns[editing.at.col]?.name}, row ${editing.at.row + 1}`}
                style={{
                  top: (editing.at.row - first) * ROW,
                  left: gutter + (lefts[editing.at.col] ?? 0),
                  width: widths[editing.at.col],
                }}
                selectAll={!editing.fresh}
                onCommit={commit}
                onCancel={() => {
                  setEditing(null);
                  box.current?.focus();
                }}
                onNull={() => {
                  p.onEdit?.([{ ...editing.at, value: { type: "null" } }]);
                  setEditing(null);
                  box.current?.focus();
                }}
              />
            )}
          </div>
        </div>
      </div>
    </ContextMenu>
  );
});

function CellInput(p: {
  text: string;
  label: string;
  style: React.CSSProperties;
  selectAll: boolean;
  onCommit: (text: string, step: "down" | "right" | "left" | null) => void;
  onCancel: () => void;
  onNull: () => void;
}) {
  const [text, setText] = useState(p.text);
  const input = useRef<HTMLInputElement>(null);
  const done = useRef(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: only when it opens
  useLayoutEffect(() => {
    input.current?.focus();
    if (p.selectAll) input.current?.select();
  }, []);
  const end = (f: () => void) => {
    done.current = true;
    f();
  };
  return (
    <input
      ref={input}
      aria-label={p.label}
      className="grid-input"
      spellCheck={false}
      style={p.style}
      value={text}
      onChange={(e) => setText(e.target.value)}
      onBlur={() => !done.current && p.onCommit(text, null)}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") end(() => p.onCommit(text, "down"));
        else if (e.key === "Tab") end(() => p.onCommit(text, e.shiftKey ? "left" : "right"));
        else if (e.key === "Escape") end(p.onCancel);
        else if (e.key === "Backspace" && (e.ctrlKey || e.metaKey)) end(p.onNull);
        else return;
        e.preventDefault();
      }}
    />
  );
}

interface RowProps {
  id: string;
  index: number;
  y: number;
  data: WireCell[] | undefined;
  columns: Column[];
  widths: number[];
  lefts: number[];
  from: number;
  to: number;
  gutter: number;
  selFrom: number;
  selTo: number;
  active: number;
  staged: Record<number, NewValue> | undefined;
  state: "new" | "deleted" | undefined;
}

const Row = memo(function Row(p: RowProps) {
  const cells = [];
  for (let c = p.from; c <= p.to; c++) {
    const col = p.columns[c];
    if (!col) break;
    const staged = p.staged?.[c] ?? (p.state === "new" ? ({ type: "default" } as const) : undefined);
    const cell = p.data?.[c];
    let kind: string = col.kind;
    let text: string;
    if (staged) {
      if (staged.type === "text") text = staged.text;
      else {
        text = staged.type === "null" ? "NULL" : "default";
        kind = "null";
      }
    } else if (cell === undefined) text = "";
    else if (cell === null) {
      text = "NULL";
      kind = "null";
    } else if (typeof cell === "string") text = cell;
    else {
      kind = cell.k;
      text = cell.v;
    }
    const on = c >= p.selFrom && c <= p.selTo;
    cells.push(
      <div
        key={c}
        id={`${p.id}-${p.index}-${c}`}
        role="gridcell"
        aria-colindex={c + 1}
        aria-selected={on}
        className="grid-cell"
        data-row={p.index}
        data-col={c}
        data-kind={kind}
        data-on={on || undefined}
        data-active={c === p.active || undefined}
        data-edit={staged && p.state !== "new" ? "changed" : undefined}
        style={{ left: p.gutter + (p.lefts[c] ?? 0), width: p.widths[c] }}
      >
        {text.length > 300
          ? text.slice(0, 300).replace(/\s*\n\s*/g, " ↵ ")
          : text.includes("\n")
            ? text.replace(/\r?\n/g, " ↵ ")
            : text}
      </div>,
    );
  }
  return (
    <div
      role="row"
      aria-rowindex={p.index + 2}
      className="grid-row"
      data-edit={p.state}
      style={{ transform: `translateY(${p.y}px)`, width: "100%" }}
    >
      <div className="grid-number" data-row={p.index} data-on={p.selFrom >= 0} style={{ width: p.gutter }}>
        {p.state === "new" ? "new" : p.index + 1}
      </div>
      {cells}
    </div>
  );
});
