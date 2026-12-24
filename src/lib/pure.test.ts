// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { describe, expect, it } from "vitest";
import { RowCache } from "@/features/grid/cache";
import { bounds, move, reveal, rowAt, scrollFor, scrollHeight } from "@/features/grid/geometry";
import {
  addRow,
  clean,
  countChanges,
  none,
  redo,
  setCells,
  stage,
  toEdits,
  toggleDelete,
  undo,
} from "@/features/table/edits";
import { duration, estimate, ident, oneLine } from "./format";
import { parseUrl } from "./url";

describe("connection URLs", () => {
  it("reads every part", () => {
    const r = parseUrl("postgresql://ann%40x:p%3Ass@db.example.com:6432/shop?sslmode=verify-full");
    expect(r).toMatchObject({
      engine: "postgres",
      password: "p:ss",
      target: { user: "ann@x", host: "db.example.com", port: 6432, database: "shop", tls: "verify" },
    });
  });
  it("fills in defaults and rejects other text", () => {
    expect(parseUrl("mariadb://root@[::1]/x")?.target).toMatchObject({
      host: "::1",
      port: 3306,
      user: "root",
    });
    expect(parseUrl("https://example.com")).toBeNull();
    expect(parseUrl("postgres://a:%zz@h/d")).toBeNull();
    expect(parseUrl("SELECT 1")).toBeNull();
  });
});

describe("grid geometry", () => {
  it("is exact for small grids and reaches both ends of huge ones", () => {
    expect(rowAt(240, 1000, 480)).toBe(10);
    const rows = 5_000_000;
    expect(scrollHeight(rows)).toBe(16_000_000);
    expect(rowAt(0, rows, 480)).toBe(0);
    expect(rowAt(16_000_000 - 480, rows, 480)).toBeCloseTo(rows - 20, 3);
    expect(rowAt(scrollFor(1_234_567, rows, 480), rows, 480)).toBeCloseTo(1_234_567, 3);
  });
  it("scrolls only when the row is out of view", () => {
    expect(reveal(5, 0, 1000, 480)).toBeNull();
    expect(reveal(20, 0, 1000, 480)).toBe(24);
    expect(reveal(3, 240, 1000, 480)).toBe(72);
  });
  it("keeps the cursor inside", () => {
    expect(move({ row: 0, col: 0 }, "ArrowUp", false, 5, 3, 10)).toEqual({ row: 0, col: 0 });
    expect(move({ row: 1, col: 1 }, "End", true, 5, 3, 10)).toEqual({ row: 4, col: 2 });
    expect(move({ row: 1, col: 1 }, "x", false, 5, 3, 10)).toBeNull();
    expect(bounds({ anchor: { row: 4, col: 0 }, focus: { row: 1, col: 2 } })).toEqual({
      top: 1,
      bottom: 4,
      left: 0,
      right: 2,
    });
  });
});

describe("row cache", () => {
  it("fetches what is missing, grows partial blocks and ignores stale answers", async () => {
    const calls: number[] = [];
    let length = 50;
    const c = new RowCache(async (start, n) => {
      calls.push(start);
      return Array.from({ length: Math.max(0, Math.min(n, length - start)) }, (_, i) => [String(start + i)]);
    });
    c.need(0, 40, 50);
    await Promise.resolve();
    await Promise.resolve();
    expect(c.row(49)).toEqual(["49"]);
    c.need(0, 40, 50);
    expect(calls).toEqual([0]);
    length = 500;
    c.need(0, 250, 500);
    c.reset();
    await new Promise((r) => setTimeout(r));
    expect(c.row(0)).toBeUndefined();
  });
});

describe("staged edits", () => {
  const t = (text: string) => ({ type: "text", text }) as const;
  it("updates, inserts, deletes, and undoes each step", () => {
    let s = stage(clean, setCells(none, 10, [{ row: 2, col: 1, value: t("a") }]));
    s = stage(s, addRow(s.now));
    s = stage(s, setCells(s.now, 10, [{ row: 10, col: 0, value: t("new") }]));
    s = stage(s, toggleDelete(s.now, 10, 2, 3));
    expect(countChanges(s.now)).toBe(3);
    expect(toEdits(s.now)).toEqual([
      { type: "delete", row: 2 },
      { type: "delete", row: 3 },
      { type: "insert", values: [{ column: 0, value: t("new") }] },
    ]);
    s = undo(s);
    expect(toEdits(s.now)[0]).toEqual({ type: "update", row: 2, values: [{ column: 1, value: t("a") }] });
    s = redo(s);
    expect(countChanges(s.now)).toBe(3);
    s = stage(s, toggleDelete(s.now, 10, 2, 3));
    expect(countChanges(s.now)).toBe(2);
    expect(s.future).toEqual([]);
  });
  it("drops an update when every cell is reset", () => {
    const c = setCells(none, 5, [{ row: 0, col: 0, value: t("a") }]);
    expect(countChanges(setCells(c, 5, [{ row: 0, col: 0, value: null }]))).toBe(0);
  });
});

it("formats for people", () => {
  expect([duration(12), duration(2345), duration(125_000)]).toEqual(["12 ms", "2.35 s", "2 min 5 s"]);
  expect([estimate("950"), estimate("12400"), estimate("3400000"), estimate("-1")]).toEqual([
    "950",
    "12k",
    "3.4M",
    "",
  ]);
  expect(oneLine("SELECT 1 -- note\n  FROM t")).toBe("SELECT 1 FROM t");
  expect([
    ident("a_b", "postgres"),
    ident("Ab", "postgres"),
    ident("order", "mysql"),
    ident("a]b", "mssql"),
  ]).toEqual(["a_b", '"Ab"', "`order`", "[a]]b]"]);
});
