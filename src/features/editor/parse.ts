// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import type { Catalog, Dialect, Table, TableColumn } from "@/lib/ipc";

/** A light reading of the statement being typed. It must cope with SQL that is not finished. */
export interface Token {
  kind: "word" | "quoted" | "text" | "comment" | "number" | "mark";
  /** Keywords in upper case, names without quotes, other marks as written. */
  value: string;
  from: number;
  to: number;
  /** False when a string, comment or quoted name runs to the end of the text. */
  closed: boolean;
}

const CLOSE: Record<string, string> = { '"': '"', "`": "`", "[": "]", "'": "'" };

export function tokenize(sql: string, dialect: Dialect): Token[] {
  const out: Token[] = [];
  let i = 0;
  const push = (kind: Token["kind"], value: string, to: number, closed = true) => {
    out.push({ kind, value, from: i, to, closed });
    i = to;
  };
  while (i < sql.length) {
    const c = sql[i] as string;
    const two = sql.slice(i, i + 2);
    if (/\s/.test(c)) i++;
    else if (two === "--" || (c === "#" && dialect === "mysql")) {
      const end = sql.indexOf("\n", i);
      push("comment", "", end < 0 ? sql.length : end, end >= 0);
    } else if (two === "/*") {
      const end = sql.indexOf("*/", i + 2);
      push("comment", "", end < 0 ? sql.length : end + 2, end >= 0);
    } else if (c === "$" && dialect === "postgres" && /^\$\w*\$/.test(sql.slice(i, i + 64))) {
      const tag = /^\$\w*\$/.exec(sql.slice(i, i + 64))?.[0] ?? "$$";
      const end = sql.indexOf(tag, i + tag.length);
      push("text", "", end < 0 ? sql.length : end + tag.length, end >= 0);
    } else if (c === "'" || c === '"' || c === "`" || (c === "[" && dialect === "mssql")) {
      const close = CLOSE[c] as string;
      let j = i + 1;
      let value = "";
      let closed = false;
      while (j < sql.length) {
        if (sql[j] === "\\" && dialect === "mysql" && c === "'") j += 2;
        else if (sql[j] !== close) value += sql[j++];
        else if (sql[j + 1] === close) {
          value += close;
          j += 2;
        } else {
          closed = true;
          j++;
          break;
        }
      }
      push(c === "'" ? "text" : "quoted", value, Math.min(j, sql.length), closed);
    } else if (/[\p{L}_@#]/u.test(c)) {
      const word = /^[\p{L}\p{N}_$@#]+/u.exec(sql.slice(i))?.[0] ?? c;
      push("word", word, i + word.length);
    } else if (/\d/.test(c)) {
      const n = /^[\d.]+(?:e[+-]?\d+)?/i.exec(sql.slice(i))?.[0] ?? c;
      push("number", n, i + n.length);
    } else push("mark", c, i + 1);
  }
  return out;
}

export interface Relation {
  /** What the query calls it: the alias, or the table name. */
  name: string;
  aliased: boolean;
  schema: string | null;
  table: Table | null;
  columns: TableColumn[];
  from: number;
}
export interface Scope {
  /** The word being typed starts here. */
  from: number;
  /** The names before a dot, such as `c` in `c.na`. */
  path: string[];
  clause: Clause;
  /** The words just before the cursor, nearest first, in upper case. */
  before: string[];
  relations: Relation[];
  ctes: Relation[];
  /** Names already listed in `INSERT INTO t (a, b`. */
  listed: string[];
  target: Relation | null;
}
export type Clause =
  | "start"
  | "select"
  | "table"
  | "afterTable"
  | "on"
  | "where"
  | "group"
  | "order"
  | "set"
  | "insertColumns"
  | "values"
  | "other";

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
const isName = (t: Token | undefined) => t !== undefined && (t.kind === "word" || t.kind === "quoted");
const isMark = (t: Token | undefined, v: string) => t?.kind === "mark" && t.value === v;
const word = (t: Token | undefined) => (t?.kind === "word" ? t.value.toUpperCase() : "");

/** Words that can follow a table name and so are never its alias. */
const NOT_ALIAS = new Set(
  "ON USING WHERE JOIN INNER LEFT RIGHT FULL CROSS NATURAL OUTER GROUP ORDER HAVING LIMIT OFFSET FETCH UNION EXCEPT INTERSECT SET VALUES SELECT RETURNING WINDOW FOR AS DEFAULT WITH LATERAL OUTPUT WHEN USE FORCE IGNORE TABLESAMPLE".split(
    " ",
  ),
);
const plain = (name: string): TableColumn => ({
  name,
  typeName: "",
  nullable: true,
  default: null,
  pk: 0,
  generated: false,
  identity: null,
});

export function findTable(catalog: Catalog | undefined, path: string[]) {
  const name = path.at(-1) ?? "";
  const schema = path.at(-2);
  const order = [...(catalog?.schemas ?? [])].sort(
    (a, b) => Number(b.name === catalog?.defaultSchema) - Number(a.name === catalog?.defaultSchema),
  );
  for (const s of order) {
    if (schema !== undefined && !same(s.name, schema)) continue;
    const table = s.tables.find((t) => same(t.name, name));
    if (table) return { schema: s.name, table };
  }
  return null;
}

/** Index of the bracket that closes the one at `open`, or the end. */
function closing(ts: Token[], open: number) {
  let depth = 0;
  for (let i = open; i < ts.length; i++) {
    if (isMark(ts[i], "(")) depth++;
    else if (isMark(ts[i], ")") && --depth === 0) return i;
  }
  return ts.length;
}

/** The columns a SELECT gives back, as far as they can be known without running it. */
function outputs(ts: Token[], catalog: Catalog | undefined, ctes: Relation[]): TableColumn[] {
  const start = ts.findIndex((t) => word(t) === "SELECT");
  if (start < 0) return [];
  const inner = relationsOf(ts, catalog, ctes);
  const out: TableColumn[] = [];
  let item: Token[] = [];
  let depth = 0;
  const finish = () => {
    const last = item.at(-1);
    if (isMark(last, "*")) {
      const owner = isMark(item.at(-2), ".") ? item.at(-3)?.value : undefined;
      for (const r of inner) if (owner === undefined || same(r.name, owner)) out.push(...r.columns);
    } else if (last && isName(last)) {
      const known = inner.flatMap((r) => r.columns).find((c) => same(c.name, last.value));
      const direct = item.length === 1 || isMark(item.at(-2), ".");
      out.push(direct && known ? known : plain(last.value));
    }
    item = [];
  };
  for (const t of ts.slice(start + 1)) {
    if (isMark(t, "(")) depth++;
    if (isMark(t, ")")) depth--;
    if (depth === 0 && /^(FROM|UNION|EXCEPT|INTERSECT|WHERE|ORDER|LIMIT)$/.test(word(t))) break;
    if (depth === 0 && isMark(t, ",")) finish();
    else if (!(item.length === 0 && /^(DISTINCT|ALL)$/.test(word(t)))) item.push(t);
  }
  finish();
  return out;
}

/** Tables named at this level of brackets, after FROM, JOIN, UPDATE or INTO. */
function relationsOf(ts: Token[], catalog: Catalog | undefined, ctes: Relation[]): Relation[] {
  const out: Relation[] = [];
  let listing = false;
  let i = 0;
  while (i < ts.length) {
    const t = ts[i] as Token;
    const w = word(t);
    if (isMark(t, "(")) {
      i = closing(ts, i) + 1;
      continue;
    }
    const opens =
      /^(FROM|JOIN|INTO|UPDATE|USING)$/.test(w) && !(w === "UPDATE" && /^(FOR|DO|ON)$/.test(word(ts[i - 1])));
    if (w && !opens && NOT_ALIAS.has(w) && w !== "AS" && w !== "LATERAL") listing = false;
    if (!opens && !(listing && isMark(t, ","))) {
      i++;
      continue;
    }
    listing = w === "FROM" || (listing && !w);
    i++;
    while (/^(LATERAL|ONLY|IGNORE)$/.test(word(ts[i]))) i++;
    let found: Omit<Relation, "name" | "aliased"> & { name: string };
    const first = ts[i];
    if (isMark(first, "(")) {
      const end = closing(ts, i);
      const columns = outputs(ts.slice(i + 1, end), catalog, ctes);
      found = { name: "", schema: null, table: null, columns, from: first?.from ?? 0 };
      i = end + 1;
    } else if (first && isName(first) && !NOT_ALIAS.has(word(first))) {
      const path = [first.value];
      i++;
      while (isMark(ts[i], ".") && isName(ts[i + 1])) {
        path.push((ts[i + 1] as Token).value);
        i += 2;
      }
      const cte = path.length === 1 ? ctes.find((c) => same(c.name, path[0] as string)) : undefined;
      const hit = cte ? null : findTable(catalog, path);
      found = {
        name: path.at(-1) as string,
        schema: hit?.schema ?? null,
        table: hit?.table ?? null,
        columns: cte?.columns ?? hit?.table.columns ?? [],
        from: first.from,
      };
      // A table function, such as generate_series(1, 3).
      if (isMark(ts[i], "(") && w !== "INTO") i = closing(ts, i) + 1;
    } else continue;
    let aliased = false;
    if (word(ts[i]) === "AS") i++;
    const alias = ts[i];
    if (alias && isName(alias) && !(alias.kind === "word" && NOT_ALIAS.has(word(alias)))) {
      found.name = alias.value;
      aliased = true;
      i++;
    }
    if (found.name) out.push({ ...found, aliased });
  }
  return out;
}

function readCtes(
  ts: Token[],
  catalog: Catalog | undefined,
): { ctes: Relation[]; bodies: [number, number][] } {
  const ctes: Relation[] = [];
  const bodies: [number, number][] = [];
  if (word(ts[0]) !== "WITH") return { ctes, bodies };
  let i = word(ts[1]) === "RECURSIVE" ? 2 : 1;
  while (isName(ts[i])) {
    const name = ts[i] as Token;
    i++;
    let columns: TableColumn[] = [];
    if (isMark(ts[i], "(")) {
      const end = closing(ts, i);
      columns = ts
        .slice(i, end)
        .filter(isName)
        .map((t) => plain(t.value));
      i = end + 1;
    }
    if (word(ts[i]) !== "AS") break;
    i++;
    while (/^(NOT|MATERIALIZED)$/.test(word(ts[i]))) i++;
    if (!isMark(ts[i], "(")) break;
    const end = closing(ts, i);
    if (!columns.length) columns = outputs(ts.slice(i + 1, end), catalog, ctes);
    ctes.push({ name: name.value, aliased: false, schema: null, table: null, columns, from: name.from });
    bodies.push([i, end]);
    i = end + 1;
    if (!isMark(ts[i], ",")) break;
    i++;
  }
  return { ctes, bodies };
}

const CLAUSES: Record<string, Clause> = {
  SELECT: "select",
  RETURNING: "select",
  FROM: "table",
  JOIN: "table",
  INTO: "table",
  UPDATE: "table",
  TABLE: "table",
  USING: "table",
  ON: "on",
  WHERE: "where",
  HAVING: "where",
  WHEN: "where",
  GROUP: "group",
  ORDER: "order",
  PARTITION: "group",
  SET: "set",
  VALUES: "values",
  LIMIT: "other",
  OFFSET: "other",
};

/** Reads what surrounds the cursor. Null inside a string or a comment. */
export function scopeAt(
  text: string,
  pos: number,
  catalog: Catalog | undefined,
  dialect: Dialect,
): Scope | null {
  const all = tokenize(text, dialect);
  const inside = all.find((t) => t.from < pos && (pos < t.to || (pos === t.to && !t.closed)));
  if (inside && (inside.kind === "text" || inside.kind === "comment" || inside.kind === "number"))
    return null;
  // The statement around the cursor.
  const code = all.filter((t) => t.kind !== "comment");
  const semi = (t: Token) => isMark(t, ";");
  const start = code.findLastIndex((t) => semi(t) && t.to <= pos) + 1;
  const stop = code.findIndex((t) => semi(t) && t.from >= pos);
  const ts = code.slice(start, stop < 0 ? undefined : stop);

  const typing = ts.find((t) => isName(t) && t.from < pos && pos <= t.to);
  if (!typing && ts.some((t) => t.kind === "number" && t.to === pos)) return null;
  const from = typing?.from ?? pos;
  let at = ts.findIndex((t) => t.from >= from);
  if (at < 0) at = ts.length;
  let k = at - 1;
  const path: string[] = [];
  while (isMark(ts[k], ".") && isName(ts[k - 1])) {
    path.unshift((ts[k - 1] as Token).value);
    k -= 2;
  }
  // The unfinished word must not pass for a table or an alias.
  const known = typing ? ts.filter((t) => t !== typing) : ts;
  const { ctes, bodies } = readCtes(known, catalog);

  // Walk outwards: every enclosing pair of brackets that holds a query adds its tables.
  const open: number[] = [];
  for (let i = 0; i < Math.min(at, known.length); i++) {
    if (isMark(known[i], "(")) open.push(i);
    else if (isMark(known[i], ")")) open.pop();
  }
  const relations: Relation[] = [];
  let level = open.length;
  while (level >= 0) {
    const o = level === 0 ? -1 : (open[level - 1] as number);
    const query = o < 0 || /^(SELECT|WITH)$/.test(word(known[o + 1]));
    if (query) {
      const end = o < 0 ? known.length : closing(known, o);
      const outer = relationsOf(known.slice(o + 1, end), catalog, ctes);
      relations.push(...outer.filter((r) => !relations.some((x) => same(x.name, r.name))));
      if (bodies.some(([b]) => b === o)) break;
    }
    level--;
  }

  // The nearest clause word at this level decides what fits here.
  let clause: Clause = "start";
  let depth = 0;
  let listed: string[] = [];
  let target: Relation | null = null;
  const before: string[] = [];
  for (let i = k; i >= 0 && before.length < 4; i--) before.push(word(ts[i]) || (ts[i] as Token).value);
  for (let i = k; i >= 0; i--) {
    const t = ts[i] as Token;
    if (isMark(t, ")")) depth++;
    else if (isMark(t, "(")) {
      if (depth > 0) depth--;
      else {
        // INSERT INTO name (…
        let j = i - 1;
        while (isName(ts[j]) || isMark(ts[j], ".")) {
          if (word(ts[j]) === "INTO") break;
          j--;
        }
        if (word(ts[j]) === "INTO" && j < i - 1) {
          clause = "insertColumns";
          const end = closing(ts, i);
          listed = ts
            .slice(i, end)
            .filter((x) => isName(x) && x !== typing)
            .map((x) => x.value);
          target = relations.at(-1) ?? null;
          break;
        }
      }
    } else if (depth === 0 && t.kind === "word") {
      const c = CLAUSES[t.value.toUpperCase()];
      if (!c) continue;
      clause = c;
      if (c === "table") {
        // Past the table's name, what follows is a join or the next clause.
        const rest = ts.slice(i + 1, k + 1);
        const last = rest.at(-1);
        const named = rest.length > 0 && !isMark(last, ",") && !path.length;
        if (named) clause = "afterTable";
      }
      break;
    } else if (depth === 0 && clause === "start" && i === 0) clause = "other";
  }
  if (clause === "start" && k >= 0 && !isMark(ts[k], "(")) clause = "other";
  return { from, path, clause, before, relations, ctes, listed, target };
}
