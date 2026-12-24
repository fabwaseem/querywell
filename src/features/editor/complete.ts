// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { type Completion, type CompletionSource, snippetCompletion } from "@codemirror/autocomplete";
import type { Catalog, Dialect, Table, TableColumn } from "@/lib/ipc";
import { functionsFor } from "./functions";
import { useful } from "./keywords";
import { type Clause, findTable, type Relation, type Scope, scopeAt } from "./parse";

/** Words that need quotes when they are used as names. */
const RESERVED = new Set(
  "all and any as asc between by case check column constraint create cross current_date current_time current_user default delete desc distinct drop else end except exists false for foreign from full grant group having in index inner insert intersect into is join key left like limit natural not null offset on or order outer primary references right select set table then to true union unique update user using values when where with".split(
    " ",
  ),
);

export function ident(name: string, dialect: Dialect) {
  const simple = dialect === "postgres" ? /^[a-z_][a-z0-9_]*$/ : /^[A-Za-z_][A-Za-z0-9_]*$/;
  if (simple.test(name) && !RESERVED.has(name.toLowerCase())) return name;
  if (dialect === "mysql") return `\`${name.replaceAll("`", "``")}\``;
  if (dialect === "mssql") return `[${name.replaceAll("]", "]]")}]`;
  return `"${name.replaceAll('"', '""')}"`;
}

const NEXT: Partial<Record<Clause, string[]>> = {
  start: ["SELECT", "INSERT INTO", "UPDATE", "DELETE FROM", "WITH", "CREATE TABLE", "ALTER TABLE", "EXPLAIN"],
  select: ["FROM", "DISTINCT", "AS", "CASE", "WHEN", "THEN", "ELSE", "END", "OVER", "PARTITION BY", "NULL"],
  table: ["LATERAL"],
  afterTable: [
    "WHERE",
    "JOIN",
    "LEFT JOIN",
    "INNER JOIN",
    "CROSS JOIN",
    "ON",
    "GROUP BY",
    "ORDER BY",
    "LIMIT",
    "SET",
    "VALUES",
    "AS",
    "UNION ALL",
  ],
  on: ["AND", "OR", "WHERE", "JOIN", "LEFT JOIN", "GROUP BY", "ORDER BY"],
  where: [
    "AND",
    "OR",
    "NOT",
    "IS NULL",
    "IS NOT NULL",
    "IN",
    "LIKE",
    "BETWEEN",
    "EXISTS",
    "GROUP BY",
    "ORDER BY",
    "LIMIT",
  ],
  group: ["HAVING", "ORDER BY", "LIMIT"],
  order: ["ASC", "DESC", "NULLS LAST", "NULLS FIRST", "LIMIT", "OFFSET"],
  set: ["WHERE", "NULL", "DEFAULT", "FROM"],
  values: ["NULL", "DEFAULT", "RETURNING"],
};

export interface Key {
  schema: string;
  table: string;
  columns: string[];
  refSchema: string;
  refTable: string;
  refColumns: string[];
}

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

function describe(c: TableColumn, r: Relation, keys: Key[]) {
  const facts = [c.typeName || "computed"];
  if (c.pk) facts.push("primary key");
  if (r.table && !c.nullable && !c.pk) facts.push("not null");
  const key = keys.find(
    (k) => r.table && same(k.table, r.table.name) && k.schema === r.schema && k.columns.includes(c.name),
  );
  if (key) facts.push(`→ ${key.refTable}.${key.refColumns[key.columns.indexOf(c.name)]}`);
  return facts.join(", ");
}

function columns(relations: Relation[], dialect: Dialect, keys: Key[], boost: number): Completion[] {
  const times = new Map<string, number>();
  for (const r of relations)
    for (const c of r.columns) times.set(c.name.toLowerCase(), (times.get(c.name.toLowerCase()) ?? 0) + 1);
  return relations.flatMap((r) =>
    r.columns.map((c, i) => {
      const clash = (times.get(c.name.toLowerCase()) ?? 0) > 1;
      const name = ident(c.name, dialect);
      return {
        label: clash ? `${r.name}.${c.name}` : c.name,
        apply: clash ? `${ident(r.name, dialect)}.${name}` : name,
        type: "property",
        detail: relations.length > 1 && !clash ? `${describe(c, r, keys)}, ${r.name}` : describe(c, r, keys),
        // Keep the table's own order, which people know, over the alphabet.
        boost: boost - Math.min(i, 40) / 10,
      };
    }),
  );
}

function tables(catalog: Catalog | undefined, dialect: Dialect, schema?: string): Completion[] {
  return (catalog?.schemas ?? [])
    .filter((s) => schema === undefined || same(s.name, schema))
    .flatMap((s) => {
      const home = s.name === catalog?.defaultSchema || schema !== undefined;
      return s.tables.map((t: Table) => ({
        label: home ? t.name : `${s.name}.${t.name}`,
        apply: home ? ident(t.name, dialect) : `${ident(s.name, dialect)}.${ident(t.name, dialect)}`,
        type: t.kind === "table" ? "class" : "interface",
        detail: t.kind === "table" ? `table, ${t.columns.length} columns` : "view",
        boost: home ? 20 : 5,
      }));
    });
}

const condition = (a: string, left: string[], b: string, right: string[], dialect: Dialect) =>
  left
    .map(
      (c, i) =>
        `${ident(a, dialect)}.${ident(c, dialect)} = ${ident(b, dialect)}.${ident(right[i] ?? "", dialect)}`,
    )
    .join(" AND ");

/** After JOIN: the tables that a foreign key links to this query, with the condition written out. */
function joins(s: Scope, catalog: Catalog | undefined, dialect: Dialect, on: string): Completion[] {
  const out: Completion[] = [];
  const taken = (n: string) => s.relations.some((r) => same(r.name, n));
  const add = (r: Relation, schema: string, table: string, theirs: string[], ours: string[]) => {
    if (taken(table)) return;
    const name =
      schema === catalog?.defaultSchema
        ? ident(table, dialect)
        : `${ident(schema, dialect)}.${ident(table, dialect)}`;
    const text = `${name} ${on} ${condition(table, theirs, r.name, ours, dialect)}`;
    out.push({ label: text, apply: text, type: "keyword-join", detail: "foreign key", boost: 60 });
  };
  for (const r of s.relations) {
    if (!r.table) continue;
    for (const k of catalog?.foreignKeys ?? []) {
      if (k.schema === r.schema && k.table === r.table.name)
        add(r, k.refSchema, k.refTable, k.refColumns, k.columns);
      if (k.refSchema === r.schema && k.refTable === r.table.name)
        add(r, k.schema, k.table, k.columns, k.refColumns);
    }
  }
  return out;
}

/** After ON: the conditions that foreign keys give for the newest table. */
function conditions(s: Scope, pos: number, catalog: Catalog | undefined, dialect: Dialect): Completion[] {
  const near = s.relations.filter((r) => r.from < pos).sort((a, b) => b.from - a.from);
  const [newest, ...others] = near;
  if (!newest?.table) return [];
  const out: Completion[] = [];
  const add = (text: string) =>
    out.push({ label: text, apply: text, type: "keyword-join", detail: "foreign key", boost: 70 });
  for (const o of others) {
    for (const k of catalog?.foreignKeys ?? []) {
      const is = (r: Relation, schema: string, table: string) =>
        r.schema === schema && r.table?.name === table;
      if (is(newest, k.schema, k.table) && is(o, k.refSchema, k.refTable))
        add(condition(newest.name, k.columns, o.name, k.refColumns, dialect));
      if (is(o, k.schema, k.table) && is(newest, k.refSchema, k.refTable))
        add(condition(newest.name, k.refColumns, o.name, k.columns, dialect));
    }
  }
  return out;
}

export interface Suggestions {
  from: number;
  options: Completion[];
}

export function suggest(
  text: string,
  pos: number,
  catalog: Catalog | undefined,
  dialect: Dialect,
  upper: boolean,
): Suggestions | null {
  const s = scopeAt(text, pos, catalog, dialect);
  if (!s) return null;
  const keys: Key[] = catalog?.foreignKeys ?? [];
  const cased = (w: string) => (upper ? w : w.toLowerCase());

  if (s.path.length) {
    const last = s.path.at(-1) as string;
    const relation =
      s.path.length === 1 ? s.relations.find((r) => r.columns.length > 0 && same(r.name, last)) : undefined;
    if (relation) return { from: s.from, options: columns([relation], dialect, keys, 50) };
    const inSchema = s.path.length === 1 ? tables(catalog, dialect, last) : [];
    if (inSchema.length) return { from: s.from, options: inSchema };
    const hit = findTable(catalog, s.path);
    if (!hit) return null;
    const r = { name: last, aliased: false, ...hit, columns: hit.table.columns, from: 0 };
    return { from: s.from, options: columns([r], dialect, keys, 50) };
  }

  const options: Completion[] = [];
  const next = NEXT[s.clause] ?? [];
  options.push(
    ...next.map((w, i) => ({
      label: cased(w),
      type: "keyword",
      boost: (s.clause === "afterTable" || s.clause === "start" ? 40 : 8) - i / 10,
    })),
  );
  const names = () => {
    options.push(...columns(s.relations, dialect, keys, 45));
    options.push(
      ...s.relations.map((r) => ({
        label: r.name,
        apply: ident(r.name, dialect),
        type: "class",
        detail: r.aliased && r.table ? r.table.name : "in this query",
        boost: 15,
      })),
    );
    options.push(
      ...functionsFor(dialect).map(([name, args]) => {
        const label = cased(name);
        const body = args === null ? label : `${label}(${args ? `\${${args}}` : ""})`;
        return snippetCompletion(body, {
          label,
          type: "function",
          detail: args === null ? "" : `(${args})`,
          boost: 0,
        });
      }),
    );
  };

  if (s.clause === "table") {
    if (s.before[0] === "JOIN") options.push(...joins(s, catalog, dialect, cased("ON")));
    options.push(
      ...s.ctes.map((c) => ({
        label: c.name,
        apply: ident(c.name, dialect),
        type: "interface",
        detail: "from WITH",
        boost: 30,
      })),
      ...tables(catalog, dialect),
    );
    options.push(
      ...(catalog?.schemas ?? []).map((x) => ({
        label: x.name,
        apply: ident(x.name, dialect),
        type: "namespace",
        detail: "schema",
        boost: 2,
      })),
    );
  } else if (s.clause === "insertColumns") {
    const open = (s.target?.columns ?? []).filter((c) => !s.listed.some((l) => same(l, c.name)));
    if (s.target) options.push(...columns([{ ...s.target, columns: open }], dialect, keys, 45));
    const all = open.filter((c) => !c.generated).map((c) => ident(c.name, dialect));
    if (!s.listed.length && all.length > 1)
      options.push({
        label: "all columns",
        apply: all.join(", "),
        type: "property",
        detail: `${all.length}`,
        boost: 60,
      });
  } else if (s.clause !== "start" && s.clause !== "afterTable") {
    if (s.before[0] === "ON") options.push(...conditions(s, s.from, catalog, dialect));
    names();
    // A SELECT list is often typed before its FROM, so tables still help.
    if (!s.relations.length) options.push(...tables(catalog, dialect).map((t) => ({ ...t, boost: -5 })));
  }
  return { from: s.from, options };
}

/** Everything the editor suggests from the schema. Other keywords join once two letters are typed. */
export function schemaSource(
  catalog: Catalog | undefined,
  dialect: Dialect,
  upper: boolean,
  keywords: CompletionSource,
): CompletionSource {
  return async (ctx) => {
    const word = ctx.matchBefore(/[\p{L}\p{N}_$]+/u);
    const before = ctx.state.sliceDoc(Math.max(0, ctx.pos - 1), ctx.pos);
    // Open by itself after a letter, a dot, or a space that follows FROM, JOIN, ON and the like.
    const lead = /\b(?:from|join|into|update|on|where|and|or|by|set|select)\s$/i.test(
      ctx.state.sliceDoc(Math.max(0, ctx.pos - 12), ctx.pos),
    );
    if (!ctx.explicit && !word && before !== "." && !lead) return null;
    const s = suggest(ctx.state.doc.toString(), ctx.pos, catalog, dialect, upper);
    if (!s) return null;
    const typed = ctx.pos - s.from;
    if (typed >= 2 && before !== "." && ctx.state.sliceDoc(s.from - 1, s.from) !== ".") {
      const have = new Set(s.options.map((o) => o.label.toLowerCase()));
      const more = await keywords(ctx);
      for (const o of more?.options ?? [])
        if (useful.has(o.label.toLowerCase()) && !have.has(o.label.toLowerCase()))
          s.options.push({ ...o, boost: -20 });
    }
    if (!s.options.length) return null;
    return {
      from: s.from,
      options: s.options,
      validFor: typed >= 2 ? /^[\p{L}\p{N}_$]*$/u : /^[\p{L}\p{N}_$]?$/u,
    };
  };
}
