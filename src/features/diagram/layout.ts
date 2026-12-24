// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { graphlib, layout } from "@dagrejs/dagre";
import type { Catalog, ForeignKey, Table } from "@/lib/ipc";

export interface Box {
  id: string;
  schema: string;
  table: Table;
  columns: Table["columns"];
  more: number;
  x: number;
  y: number;
  w: number;
  h: number;
}
export interface Link {
  id: string;
  fk: ForeignKey;
  from: string;
  to: string;
  path: string;
}
export const HEADER = 26;
export const LINE = 19;
export const MAX_TABLES = 120;
const id = (schema: string, table: string) => `${schema}.${table}`;

const GAP = 26;
/** Puts tables that nothing refers to in even rows below the rest, about as wide as a window. */
function shelve(loose: Box[], placed: Box[]) {
  const area = loose.reduce((n, b) => n + (b.w + GAP) * (b.h + GAP), 0);
  const wide = Math.max(
    Math.sqrt(area * 1.7),
    ...placed.map((b) => b.x + b.w),
    ...loose.map((b) => b.w + 24),
  );
  // Columns are as wide as the usual table; a wider one takes two or more.
  const widths = loose.map((b) => b.w).sort((a, b) => a - b);
  const column = (widths[Math.floor(widths.length * 0.8)] ?? 0) + GAP;
  let y = placed.length ? Math.max(...placed.map((b) => b.y + b.h)) + 44 : 24;
  let x = 24;
  let tallest = 0;
  for (const b of loose) {
    if (x > 24 && x + b.w > wide) {
      x = 24;
      y += tallest + GAP;
      tallest = 0;
    }
    b.x = x;
    b.y = y;
    x += Math.ceil((b.w + GAP) / column) * column;
    tallest = Math.max(tallest, b.h);
  }
}

/** Places tables left to right, from the ones that refer to the ones referred to. */
export function arrange(c: Catalog, o: { schema?: string; filter: string; keysOnly: boolean }) {
  const words = o.filter.toLowerCase().split(/\s+/).filter(Boolean);
  const keyed = new Set<string>();
  for (const f of c.foreignKeys) {
    for (const x of f.columns) keyed.add(`${id(f.schema, f.table)}.${x}`);
    for (const x of f.refColumns) keyed.add(`${id(f.refSchema, f.refTable)}.${x}`);
  }
  let picked = c.schemas
    .filter((s) => !o.schema || s.name === o.schema)
    .flatMap((s) => s.tables.filter((t) => t.kind === "table").map((t) => ({ schema: s.name, table: t })));
  if (words.length) {
    // A match also brings the tables it is joined to.
    const hits = new Set(
      picked
        .filter((p) => words.every((w) => id(p.schema, p.table.name).toLowerCase().includes(w)))
        .map((p) => id(p.schema, p.table.name)),
    );
    const near = new Set(hits);
    for (const f of c.foreignKeys) {
      const [a, b] = [id(f.schema, f.table), id(f.refSchema, f.refTable)];
      if (hits.has(a)) near.add(b);
      if (hits.has(b)) near.add(a);
    }
    picked = picked.filter((p) => near.has(id(p.schema, p.table.name)));
  }
  const total = picked.length;
  picked = picked.slice(0, MAX_TABLES);

  const g = new graphlib.Graph({ multigraph: true });
  g.setGraph({ rankdir: "RL", nodesep: 26, ranksep: 70, marginx: 24, marginy: 24 });
  g.setDefaultEdgeLabel(() => ({}));
  const boxes = new Map<string, Box>();
  for (const { schema, table } of picked) {
    const key = id(schema, table.name);
    const all = o.keysOnly
      ? table.columns.filter((x) => x.pk || keyed.has(`${key}.${x.name}`))
      : table.columns;
    const columns = all.slice(0, 24);
    const chars = Math.max(
      table.name.length + 2,
      ...columns.map((x) => x.name.length + Math.min(16, x.typeName.length) + 4),
    );
    const box = {
      id: key,
      schema,
      table,
      columns,
      more: all.length - columns.length,
      x: 0,
      y: 0,
      w: Math.min(300, Math.max(130, chars * 7 + 20)),
      h: 0,
    };
    box.h = HEADER + columns.length * LINE + (box.more ? LINE : 0) + 4;
    boxes.set(key, box);
  }
  const fks = c.foreignKeys.filter(
    (f) => boxes.has(id(f.schema, f.table)) && boxes.has(id(f.refSchema, f.refTable)),
  );
  const linked = new Set(fks.flatMap((f) => [id(f.schema, f.table), id(f.refSchema, f.refTable)]));
  for (const b of boxes.values()) if (linked.has(b.id)) g.setNode(b.id, { width: b.w, height: b.h });
  fks.forEach((f, i) => {
    const [a, b] = [id(f.schema, f.table), id(f.refSchema, f.refTable)];
    if (a !== b) g.setEdge(a, b, {}, String(i));
  });
  if (linked.size) layout(g);
  for (const b of boxes.values()) {
    if (!linked.has(b.id)) continue;
    const n = g.node(b.id);
    b.x = Math.round(n.x - b.w / 2);
    b.y = Math.round(n.y - b.h / 2);
  }
  shelve(
    [...boxes.values()].filter((b) => !linked.has(b.id)),
    [...boxes.values()].filter((b) => linked.has(b.id)),
  );
  const port = (b: Box, column: string | undefined) => {
    const i = b.columns.findIndex((x) => x.name === column);
    return b.y + (i < 0 ? HEADER / 2 : HEADER + i * LINE + LINE / 2 + 1);
  };
  const links = fks.map((fk, i): Link => {
    const a = boxes.get(id(fk.schema, fk.table)) as Box;
    const b = boxes.get(id(fk.refSchema, fk.refTable)) as Box;
    const [y1, y2] = [port(a, fk.columns[0]), port(b, fk.refColumns[0])];
    // Leaves and enters on the facing sides; tables that overlap sideways loop round the right.
    let path: string;
    if (a !== b && a.x > b.x + b.w) {
      const [x1, x2] = [a.x, b.x + b.w];
      const m = Math.round((x1 + x2) / 2);
      path = `M${x1} ${y1}H${m}V${y2}H${x2}`;
    } else if (a !== b && b.x > a.x + a.w) {
      const [x1, x2] = [a.x + a.w, b.x];
      const m = Math.round((x1 + x2) / 2);
      path = `M${x1} ${y1}H${m}V${y2}H${x2}`;
    } else {
      const [x1, x2] = [a.x + a.w, b.x + b.w];
      path = `M${x1} ${y1}H${Math.max(x1, x2) + 20}V${y2}H${x2}`;
    }
    return { id: `${i}`, fk, from: a.id, to: b.id, path };
  });
  const list = [...boxes.values()];
  return {
    boxes: list,
    links,
    total,
    width: Math.max(0, ...list.map((b) => b.x + b.w)) + 48,
    height: Math.max(0, ...list.map((b) => b.y + b.h)) + 24,
  };
}
