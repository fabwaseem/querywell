// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import type { Catalog, Table, TableColumn } from "@/lib/ipc";

export type Node =
  | { type: "schema"; id: string; schema: string; count: number }
  | { type: "table"; id: string; schema: string; table: Table }
  | { type: "column"; id: string; schema: string; table: Table; column: TableColumn; ref?: string };

export function flatten(c: Catalog, open: Set<string>, filter: string): Node[] {
  const words = filter.toLowerCase().split(/\s+/).filter(Boolean);
  const hit = (s: string) => words.every((w) => s.toLowerCase().includes(w));
  const refs = new Map<string, string>();
  for (const f of c.foreignKeys)
    for (const [i, col] of f.columns.entries())
      refs.set(`${f.schema}.${f.table}.${col}`, `${f.refTable}.${f.refColumns[i]}`);
  const many = c.schemas.length > 1;
  const out: Node[] = [];
  for (const s of c.schemas) {
    const tables = words.length
      ? s.tables.filter((t) => hit(`${s.name}.${t.name}`) || t.columns.some((x) => hit(x.name)))
      : s.tables;
    if (words.length && !tables.length) continue;
    const id = `s:${s.name}`;
    // The default schema starts open; the rest start closed, and `open` holds what was toggled.
    const expanded = !many || words.length > 0 || open.has(id) !== (s.name === c.defaultSchema);
    if (many) out.push({ type: "schema", id, schema: s.name, count: tables.length });
    if (!expanded) continue;
    for (const t of tables) {
      const tid = `t:${s.name}.${t.name}`;
      out.push({ type: "table", id: tid, schema: s.name, table: t });
      if (!open.has(tid)) continue;
      for (const col of t.columns)
        out.push({
          type: "column",
          id: `${tid}.${col.name}`,
          schema: s.name,
          table: t,
          column: col,
          ref: refs.get(`${s.name}.${t.name}.${col.name}`),
        });
    }
  }
  return out;
}
