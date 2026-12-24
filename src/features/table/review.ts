// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import type { Column, NewValue, WireCell } from "@/lib/ipc";
import { cellText } from "../grid/geometry";
import type { Changes } from "./edits";

export interface Change {
  id: string;
  kind: "update" | "insert" | "delete";
  /** Row position in the result, or in the list of new rows. */
  at: number;
  key: string;
  diffs: {
    column: string;
    before: string | null;
    after: string | null;
    /** The database fills this in. */
    byDefault: boolean;
  }[];
}

const text = (v: NewValue) => (v.type === "text" ? v.text : null);

/** Staged edits as before and after, in the order their SQL runs. */
export function listChanges(
  c: Changes,
  columns: Column[],
  keys: string[],
  rows: Map<number, WireCell[]>,
  limit: number,
): Change[] {
  const old = (row: number, col: number) => {
    const v = rows.get(row)?.[col];
    return v == null ? null : cellText(v);
  };
  const label = (row: number) =>
    keys
      .map((k) => {
        const i = columns.findIndex((x) => x.name === k);
        return `${k} = ${old(row, i) ?? "NULL"}`;
      })
      .join(", ");
  const all: Change[] = [];
  for (const r of Object.keys(c.deleted).map(Number)) {
    if (all.length >= limit) return all;
    // Enough of the row to recognise it.
    const diffs = columns
      .map((x, i) => ({ column: x.name, before: old(r, i), after: null, byDefault: false }))
      .filter((d) => !keys.includes(d.column) && d.before !== null)
      .slice(0, 3);
    all.push({ id: `d${r}`, kind: "delete", at: r, key: label(r), diffs });
  }
  for (const [r, values] of Object.entries(c.updated)) {
    if (all.length >= limit) return all;
    if (c.deleted[Number(r)]) continue;
    const diffs = Object.entries(values).map(([i, v]) => ({
      column: columns[Number(i)]?.name ?? "",
      before: old(Number(r), Number(i)),
      after: text(v),
      byDefault: v.type === "default",
    }));
    all.push({ id: `u${r}`, kind: "update", at: Number(r), key: label(Number(r)), diffs });
  }
  c.inserted.forEach((row, at) => {
    if (all.length >= limit) return;
    const diffs = Object.entries(row.values).map(([i, v]) => ({
      column: columns[Number(i)]?.name ?? "",
      before: null,
      after: text(v),
      byDefault: v.type === "default",
    }));
    all.push({ id: `i${row.id}`, kind: "insert", at, key: "", diffs });
  });
  return all;
}

/** Takes one change out of the set. */
export function drop(c: Changes, x: Change): Changes {
  if (x.kind === "insert") return { ...c, inserted: c.inserted.filter((_, i) => i !== x.at) };
  const [updated, deleted] = [{ ...c.updated }, { ...c.deleted }];
  if (x.kind === "delete") delete deleted[x.at];
  else delete updated[x.at];
  return { ...c, updated, deleted };
}
