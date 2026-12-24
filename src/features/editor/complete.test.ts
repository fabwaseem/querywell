// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { describe, expect, it } from "vitest";
import type { Catalog, Dialect } from "@/lib/ipc";
import { suggest } from "./complete";

const table = (name: string, ...columns: string[]) => ({
  name,
  kind: "table" as const,
  rows: null,
  columns: columns.map((c, i) => ({
    name: c,
    typeName: "int",
    nullable: i > 0,
    default: null,
    pk: i === 0 ? 1 : 0,
    generated: false,
    identity: null,
  })),
});
const catalog: Catalog = {
  defaultSchema: "public",
  schemas: [
    {
      name: "public",
      tables: [
        table("customers", "id", "name", "city"),
        table("orders", "id", "customer_id", "total"),
        table("Order Items", "id", "order_id", "Unit Price"),
      ],
    },
    { name: "audit", tables: [table("log", "id", "message")] },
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
};
/** Suggestions at the `|`, best first. */
function at(sql: string, dialect: Dialect = "postgres") {
  const pos = sql.indexOf("|");
  const s = suggest(sql.replace("|", ""), pos, catalog, dialect, true);
  const typed = sql.slice(s?.from ?? pos, pos).toLowerCase();
  return (s?.options ?? [])
    .filter((o) => o.label.toLowerCase().startsWith(typed))
    .sort((a, b) => (b.boost ?? 0) - (a.boost ?? 0))
    .map((o) => (typeof o.apply === "string" ? o.apply : o.label));
}

describe("completion", () => {
  it("offers columns before the FROM that names their table", () => {
    expect(at("SELECT | FROM customers").slice(0, 3)).toEqual(["id", "name", "city"]);
    expect(at("SELECT na| FROM customers")[0]).toBe("name");
  });
  it("follows aliases, and qualifies names that two tables share", () => {
    expect(at("SELECT c.| FROM customers c")).toEqual(["id", "name", "city"]);
    expect(at("SELECT * FROM customers AS c, orders o WHERE o.|")).toEqual(["id", "customer_id", "total"]);
    const both = at("SELECT | FROM customers c JOIN orders o ON true");
    expect(both).toContain("c.id");
    expect(both).toContain("o.id");
    expect(both).toContain("total");
    expect(both).not.toContain("id");
  });
  it("writes joins from foreign keys, in both directions", () => {
    expect(at("SELECT * FROM customers c JOIN |")[0]).toBe("orders ON orders.customer_id = c.id");
    expect(at("SELECT * FROM orders JOIN |")[0]).toBe("customers ON customers.id = orders.customer_id");
    expect(at("SELECT * FROM customers c JOIN orders o ON |")[0]).toBe("o.customer_id = c.id");
  });
  it("offers only tables after FROM, and clauses after a table", () => {
    const t = at("SELECT * FROM |");
    expect(t).toContain("customers");
    expect(t).toContain("audit.log");
    expect(t).toContain('"Order Items"');
    expect(t).not.toContain("name");
    expect(at("SELECT * FROM customers |")[0]).toBe("WHERE");
    expect(at("SELECT * FROM audit.|")).toEqual(["log"]);
    expect(at("SELECT audit.log.| FROM audit.log")).toEqual(["id", "message"]);
  });
  it("sees through WITH and subqueries, and keeps their scopes apart", () => {
    expect(
      at("WITH big AS (SELECT id, total * 2 AS twice FROM orders) SELECT | FROM big").slice(0, 2),
    ).toEqual(["id", "twice"]);
    expect(at("WITH big (a, b) AS (SELECT 1, 2) SELECT * FROM b|")).toEqual(["big"]);
    expect(at("SELECT s.| FROM (SELECT c.* FROM customers c) s")).toEqual(["id", "name", "city"]);
    expect(
      at("SELECT * FROM customers c WHERE EXISTS (SELECT 1 FROM orders o WHERE o.customer_id = c.|)"),
    ).toEqual(["id", "name", "city"]);
    expect(at("SELECT t| FROM customers WHERE id IN (SELECT total FROM orders)")).not.toContain("total");
  });
  it("lists the columns an INSERT still needs", () => {
    expect(at("INSERT INTO orders (|")[0]).toBe("id, customer_id, total");
    expect(at("INSERT INTO orders (id, |) VALUES (1)")).toEqual(["customer_id", "total"]);
    expect(at("UPDATE customers SET |")[0]).toBe("id");
  });
  it("quotes names the way each engine wants", () => {
    expect(at('SELECT | FROM "Order Items"')).toContain('"Unit Price"');
    expect(at("SELECT | FROM `Order Items`", "mysql")).toContain("`Unit Price`");
    expect(at("SELECT | FROM [Order Items]", "mssql")).toContain("[Unit Price]");
  });
  it("stays quiet in strings, comments and numbers, and reads only its own statement", () => {
    expect(at("SELECT 'cust| FROM customers")).toEqual([]);
    expect(at("SELECT 1 -- na|")).toEqual([]);
    expect(at("SELECT 12| FROM customers")).toEqual([]);
    expect(at("SELECT * FROM orders; SELECT | FROM customers")).not.toContain("total");
    expect(at("SELECT ';'; SELECT n| FROM customers")[0]).toBe("name");
  });
});
