// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import type { Assign, Edit, NewValue } from "@/lib/ipc";

/** Staged changes to one loaded table. Existing rows are keyed by position in the result. */
export interface Changes {
  updated: Record<number, Record<number, NewValue>>;
  inserted: { id: number; values: Record<number, NewValue> }[];
  deleted: Record<number, true>;
  nextId: number;
}
export const none: Changes = { updated: {}, inserted: [], deleted: {}, nextId: 1 };

export interface Staged {
  now: Changes;
  past: Changes[];
  future: Changes[];
}
export const clean: Staged = { now: none, past: [], future: [] };

export const countChanges = (c: Changes) =>
  Object.keys(c.updated).filter((r) => !c.deleted[Number(r)]).length +
  c.inserted.length +
  Object.keys(c.deleted).length;

export function stage(s: Staged, now: Changes): Staged {
  return now === s.now ? s : { now, past: [...s.past.slice(-99), s.now], future: [] };
}
export function undo(s: Staged): Staged {
  const prev = s.past.at(-1);
  return prev ? { now: prev, past: s.past.slice(0, -1), future: [s.now, ...s.future] } : s;
}
export function redo(s: Staged): Staged {
  const [next, ...future] = s.future;
  return next ? { now: next, past: [...s.past, s.now], future } : s;
}

/** Sets cells. `loaded` is the number of rows that came from the server; later rows are new. */
export function setCells(
  c: Changes,
  loaded: number,
  cells: { row: number; col: number; value: NewValue | null }[],
): Changes {
  const updated = { ...c.updated };
  const inserted = [...c.inserted];
  for (const { row, col, value } of cells) {
    if (row >= loaded) {
      const at = inserted[row - loaded];
      if (!at) continue;
      const values = { ...at.values };
      if (value) values[col] = value;
      else delete values[col];
      inserted[row - loaded] = { ...at, values };
    } else if (!c.deleted[row]) {
      const values = { ...updated[row] };
      if (value) values[col] = value;
      else delete values[col];
      if (Object.keys(values).length) updated[row] = values;
      else delete updated[row];
    }
  }
  return { ...c, updated, inserted };
}

export function addRow(c: Changes, values: Record<number, NewValue> = {}): Changes {
  return { ...c, inserted: [...c.inserted, { id: c.nextId, values }], nextId: c.nextId + 1 };
}

/** Marks loaded rows for deletion, or brings them back if all were marked. New rows just go. */
export function toggleDelete(c: Changes, loaded: number, from: number, to: number): Changes {
  const deleted = { ...c.deleted };
  const rows: number[] = [];
  for (let r = from; r <= Math.min(to, loaded - 1); r++) rows.push(r);
  const restore = rows.length > 0 && rows.every((r) => deleted[r]);
  for (const r of rows) {
    if (restore) delete deleted[r];
    else deleted[r] = true;
  }
  const inserted = c.inserted.filter((_, i) => loaded + i < from || loaded + i > to);
  return { ...c, deleted, inserted };
}

const assigns = (v: Record<number, NewValue>): Assign[] =>
  Object.entries(v).map(([column, value]) => ({ column: Number(column), value }));

export function toEdits(c: Changes): Edit[] {
  return [
    ...Object.keys(c.deleted).map((r): Edit => ({ type: "delete", row: Number(r) })),
    ...Object.entries(c.updated)
      .filter(([r]) => !c.deleted[Number(r)])
      .map(([r, v]): Edit => ({ type: "update", row: Number(r), values: assigns(v) })),
    ...c.inserted.map((i): Edit => ({ type: "insert", values: assigns(i.values) })),
  ];
}
