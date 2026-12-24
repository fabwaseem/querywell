// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { describe, expect, it } from "vitest";
import { arrange } from "@/features/diagram/layout";
import { score } from "@/features/dialogs/match";
import { nearest } from "@/features/editor/fix";
import { errorRange } from "@/features/editor/setup";
import { rowsOf } from "@/features/explain/rows";
import { flatten } from "@/features/schema/flatten";
import { prettyJson } from "@/features/table/json";
import { drop, listChanges } from "@/features/table/review";
import type { Catalog, PlanNode, Table } from "./ipc";

const col = (name: string, pk = 0) => ({
  name,
  typeName: "int",
  nullable: false,
  default: null,
  pk,
  generated: false,
  identity: null,
});
const table = (name: string, ...columns: ReturnType<typeof col>[]): Table =>
  ({ name, kind: "table", rows: null, columns }) as unknown as Table;
const catalog = {
  defaultSchema: "public",
  schemas: [
    {
      name: "public",
      tables: [table("orders", col("id", 1), col("customer_id")), table("customers", col("id", 1))],
    },
    { name: "audit", tables: [table("log", col("id", 1))] },
  ],
  foreignKeys: [
    {
      name: "fk",
      schema: "public",
      table: "orders",
      columns: ["customer_id"],
      refSchema: "public",
      refTable: "customers",
      refColumns: ["id"],
    },
  ],
} as unknown as Catalog;

describe("JSON display", () => {
  it("indents without touching a number", () => {
    expect(prettyJson('{"n":12345678901234567890.10,"a":[1,{}],"s":"a,\\"{"}')).toBe(
      '{\n  "n": 12345678901234567890.10,\n  "a": [\n    1,\n    {}\n  ],\n  "s": "a,\\"{"\n}',
    );
  });
});

describe("palette", () => {
  it("prefers starts, then words, then scattered letters", () => {
    const [a, b, c] = [score("orders", "ord"), score("old orders", "ord"), score("overdue", "ord")];
    expect(a).toBeGreaterThan(b ?? 0);
    expect(b).toBeGreaterThan(c ?? 0);
    expect(score("orders", "xyz")).toBeNull();
  });
});

describe("error mark", () => {
  it("covers the word, and always something", () => {
    expect(errorRange("SELECT wrong FROM t", 7)).toEqual({ from: 7, to: 12 });
    expect(errorRange("SELECT", 6)).toEqual({ from: 5, to: 6 });
  });
});

describe("schema tree", () => {
  it("opens the default schema and searches columns everywhere", () => {
    expect(flatten(catalog, new Set(), "").map((n) => n.id)).toEqual([
      "s:public",
      "t:public.orders",
      "t:public.customers",
      "s:audit",
    ]);
    expect(flatten(catalog, new Set(), "customer_id").map((n) => n.id)).toEqual([
      "s:public",
      "t:public.orders",
    ]);
  });
});

describe("diagram", () => {
  it("places tables apart and keeps neighbours of a match", () => {
    const d = arrange(catalog, { schema: "public", filter: "orders", keysOnly: false });
    expect(d.boxes.map((b) => b.table.name).sort()).toEqual(["customers", "orders"]);
    expect(d.links).toHaveLength(1);
    // Tables without links share rows instead of one endless column.
    const many = {
      ...catalog,
      foreignKeys: [],
      schemas: [{ name: "s", tables: Array.from({ length: 60 }, (_, i) => table(`t${i}`, col("id"))) }],
    };
    const loose = arrange(many, { schema: "s", filter: "", keysOnly: false });
    expect(loose.width / loose.height).toBeGreaterThan(1);
    expect(loose.width / loose.height).toBeLessThan(3);
    const [a, b] = d.boxes;
    expect(a && b && (a.x + a.w <= b.x || b.x + b.w <= a.x)).toBe(true);
  });
});

it("guesses the name a mistyped word meant", () => {
  const names = ["customers", "customer_id", "name", "email", "id"];
  expect(nearest("custmoers", names)).toEqual(["customers"]);
  expect(nearest("wrong_name", names)).toEqual(["name"]);
  expect(nearest("payments", names)).toEqual([]);
  expect(nearest("customers", names)).toEqual([]);
});

describe("change review", () => {
  it("lists changes in the order they run, with old and new values, and takes one out", () => {
    const columns = ["id", "name"].map((name) => ({ name, typeName: "text", kind: "text" as const }));
    const c = {
      updated: { 0: { 1: { type: "text" as const, text: "new" } } },
      inserted: [{ id: 1, values: { 1: { type: "default" as const } } }],
      deleted: { 2: true as const },
      nextId: 2,
    };
    const rows = new Map([
      [0, ["1", "old"]],
      [2, ["3", null]],
    ]);
    const list = listChanges(c, columns, ["id"], rows, 10);
    expect(list.map((x) => [x.kind, x.key])).toEqual([
      ["delete", "id = 3"],
      ["update", "id = 1"],
      ["insert", ""],
    ]);
    expect(list[1]?.diffs).toEqual([{ column: "name", before: "old", after: "new", byDefault: false }]);
    const [first] = list;
    expect(first && drop(c, first).deleted).toEqual({});
    expect(listChanges(c, columns, ["id"], rows, 2)).toHaveLength(2);
  });
});

describe("plan tree", () => {
  it("lists steps depth first and knows the last branch", () => {
    const n = (kind: string, children: PlanNode[] = []) => ({ kind, children }) as unknown as PlanNode;
    const rows = rowsOf(n("a", [n("b", [n("c")]), n("d")]));
    expect(rows.map((r) => [r.node.kind, r.depth, r.last])).toEqual([
      ["a", 0, true],
      ["b", 1, false],
      ["c", 2, true],
      ["d", 1, true],
    ]);
  });
});
