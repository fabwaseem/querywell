// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

// End-to-end checks of the real app. Usage: node e2e/run.mjs [part of a test name] [--shots]
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync } from "node:fs";
import { createServer } from "node:http";
import { connect, createServer as createNet } from "node:net";
import { resolve } from "node:path";
import { dir, launch, pick, release, root, serve, stopServing } from "./app.mjs";

const shots = process.argv.includes("--shots");
const only = process.argv.slice(2).find((a) => !a.startsWith("--"));
const tests = [];
const test = (name, go) => tests.push([name, go]);
let app;
let page;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const file = (n) => resolve(dir, n);
const SHOTS = resolve(root, ".fixtures/shots");

const axe = readFileSync(resolve(root, "node_modules/axe-core/axe.min.js"), "utf8");
const barriers = new Map();
/** Automated WCAG 2.2 A and AA checks of what is on screen, in one theme. */
async function check(name) {
  if (!(await page.evaluate(() => "axe" in window))) await page.evaluate(axe);
  const found = await page.evaluate(async () => {
    const tags = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];
    const r = await window.axe.run(
      // Focus stays in the editor while its list of completions is open, and the arrow keys move in it.
      { exclude: [".cm-tooltip-autocomplete ul"] },
      { runOnly: tags },
    );
    return r.violations.map((v) => [
      v.id,
      v.nodes.length,
      v.nodes[0].html.slice(0, 160),
      v.nodes[0].failureSummary,
    ]);
  });
  for (const [id, n, html, why] of found) barriers.set(`${id}: ${html}`, `${name}, ${n} places. ${why}`);
}

/** One picture in each theme, and an accessibility check of both. */
async function shot(name) {
  if (!shots) return;
  mkdirSync(SHOTS, { recursive: true });
  for (const colorScheme of ["dark", "light"]) {
    await page.emulateMedia({ colorScheme });
    await wait(350);
    await page.screenshot({ path: resolve(SHOTS, `${name}-${colorScheme}.png`) });
    await check(`${name} in ${colorScheme}`);
  }
}
const button = (name, o = {}) => page.getByRole("button", { name, ...o });
const cell = (r, c) => page.locator(`[data-row="${r}"][data-col="${c}"]`);
// Segmented controls hide their radio inputs, so tests click the label as people do.
const choice = (text) => page.locator("[role=radiogroup] label").filter({ hasText: text });
const dialog = () => page.getByRole("dialog").last();
const status = () => page.locator("footer").last().innerText();
const settled = async () => {
  await button("Cancel").waitFor({ state: "detached", timeout: 60_000 });
};
async function write(sql) {
  await page.locator(".cm-content").first().click();
  await page.keyboard.press("Control+a");
  await page.keyboard.insertText(sql);
  await page.keyboard.press("Escape");
}
async function sql(text) {
  await write(text);
  await page.keyboard.press("Control+Shift+Enter");
  await wait(120);
  await settled();
}
async function openTable(name) {
  await page.getByLabel("Filter the schema").fill(name);
  await page.getByRole("treeitem").filter({ hasText: name }).first().waitFor();
  await page.getByLabel("Filter the schema").press("Enter");
  await page.getByLabel(`Rows of ${name}`).waitFor();
  await page.getByLabel("Filter the schema").fill("");
}
async function newQuery() {
  await page.keyboard.press("Control+t");
  await page.locator(".cm-content").waitFor();
}
test("first run reaches data in one click", async () => {
  await shot("welcome-empty");
  await button("Try the sample database").click();
  await page.locator(".cm-content").waitFor();
  await page.keyboard.press("Control+Enter");
  await cell(0, 0).waitFor();
  await settled();
  assert.match(await status(), /\d+ rows in/);
  await shot("query");
});

test("values are exact", async () => {
  await sql(
    "SELECT 9223372036854775807 AS big, 0.1 AS tenth, 1e308 AS huge, NULL AS none, '' AS empty, x'00ff10' AS bytes, '007' AS padded;",
  );
  assert.equal(await cell(0, 0).innerText(), "9223372036854775807");
  assert.equal(await cell(0, 1).innerText(), "0.1");
  assert.equal(await cell(0, 6).innerText(), "007");
  await cell(0, 0).click();
  await page.keyboard.press("Control+c");
  await page.waitForFunction(() => window.__copied === "9223372036854775807");
});

test("several results, and an error that points at the problem", async () => {
  await sql("SELECT 1 AS a; SELECT 2 AS b;\nSELECT wrong_name FROM customers;");
  assert.equal(await page.getByRole("tab", { name: /^Result \d/ }).count(), 2);
  await page.getByText("wrong_name").last().waitFor();
  await page.locator(".cm-sql-error").waitFor();
  await shot("error");
});

test("a million rows stream, scroll, sort and filter", async () => {
  await button("Settings").first().click();
  await page.getByRole("tab", { name: "Queries" }).click();
  await dialog().getByText("No limit").click();
  await page.keyboard.press("Escape");
  const start = Date.now();
  await write(
    "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000000) SELECT i, i * 9007199254740993 AS product, 'row ' || i AS label FROM n;",
  );
  await page.keyboard.press("Control+Shift+Enter");
  await cell(0, 0).waitFor();
  const first = Date.now() - start;
  await shot("streaming");
  await settled();
  assert.match(await status(), /1,000,000 rows/);
  console.log(`    first rows ${first} ms, all rows ${Date.now() - start} ms`);
  await cell(0, 0).click();
  await page.keyboard.press("Control+End");
  await cell(999_999, 0).getByText("1000000").waitFor();
  await page.keyboard.press("Control+Home");
  await cell(0, 0).waitFor();
  const frames = await page.evaluate(async () => {
    const el = document.querySelector(".datagrid");
    const times = [];
    let last = performance.now();
    for (let i = 0; i < 90; i++) {
      el.scrollTop += 400;
      await new Promise(requestAnimationFrame);
      const now = performance.now();
      times.push(now - last);
      last = now;
    }
    el.scrollTop = 0;
    return times.sort((a, b) => a - b);
  });
  console.log(`    scroll frame time: median ${frames[45].toFixed(1)} ms, 95% ${frames[85].toFixed(1)} ms`);
  await page.getByRole("columnheader").first().click();
  await page.getByRole("columnheader").first().click();
  await page.waitForFunction(
    () => document.querySelector('[data-row="0"][data-col="0"]')?.textContent === "1000000",
    null,
    { timeout: 60_000 },
  );
  await button("Filter rows").click();
  await page.getByLabel("Value", { exact: true }).fill("99999");
  await page.getByLabel("Value", { exact: true }).press("Enter");
  await page.locator("footer").last().getByText("19 rows of 1,000,000").waitFor({ timeout: 30_000 });
});

test("cancel stops a long query and keeps its rows", async () => {
  await write("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT i FROM n;");
  await page.keyboard.press("Control+Shift+Enter");
  await cell(0, 0).waitFor();
  const start = Date.now();
  await button("Cancel").click();
  await settled();
  const took = Date.now() - start;
  assert.ok(took < 1500, `cancel took ${took} ms`);
  console.log(`    cancelled in ${took} ms`);
  await page.getByText("partial").waitFor();
});

test("an error offers the name that was meant", async () => {
  await sql("SELECT nmae FROM customers LIMIT 3;");
  await button("Change to name").click();
  assert.match(await page.locator(".cm-content").innerText(), /SELECT name FROM customers/);
  await page.keyboard.press("Control+Enter");
  await cell(2, 0).waitFor();
});

test("asks before a DELETE without WHERE, and undoes nothing silently", async () => {
  await write("DELETE FROM payments;");
  await page.keyboard.press("Control+Enter");
  await dialog().getByText("removes every row").waitFor();
  await shot("warning");
  await dialog().getByRole("button", { name: "Cancel" }).click();
  await sql("SELECT count(*) > 0 AS still_there FROM payments;");
  assert.equal(await cell(0, 0).innerText(), "1");
});

test("a new user can see the point in two clicks", async () => {
  await page.getByRole("tab", { name: "Changes" }).click();
  await button("Try a change on the sample").click();
  await page.locator(".cm-content").getByText("BETWEEN").waitFor();
  await page.keyboard.press("Control+Enter");
  await dialog().getByText("This updates 41 rows").waitFor();
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+w");
  await page.getByRole("tab", { name: "Schema" }).click();
});

test("a wrong UPDATE is seen first, then taken back", async () => {
  const total = "SELECT status, count(*) AS n FROM orders GROUP BY status ORDER BY status;";
  const read = async () => {
    await sql(total);
    const rows = [];
    for (let r = 0; await cell(r, 0).count(); r++)
      rows.push([await cell(r, 0).innerText(), await cell(r, 1).innerText()]);
    return JSON.stringify(rows);
  };
  const before = await read();
  await write("UPDATE orders SET status = 'refunded' WHERE id BETWEEN 100 AND 140;");
  await page.keyboard.press("Control+Enter");
  await dialog().getByText("This updates 41 rows").waitFor();
  await dialog().getByText("You can undo this afterwards").waitFor();
  // The mistake shows in the summary: cancelled orders would turn into refunds too.
  assert.match(await dialog().innerText(), /\d×\s*cancelled\s+refunded/);
  assert.equal(await dialog().locator("tbody tr").count(), 41);
  await shot("preview");
  await dialog().getByRole("button", { name: "Cancel" }).click();
  assert.equal(await read(), before, "looking changes nothing");
  await write("UPDATE orders SET status = 'refunded' WHERE id BETWEEN 100 AND 140;");
  await page.keyboard.press("Control+Enter");
  await dialog().getByRole("button", { name: "Update 41 rows" }).click();
  await page.getByText("Updated 41 rows in orders").waitFor();
  await page.getByRole("button", { name: "Undo", exact: true }).last().click();
  await dialog()
    .getByRole("button", { name: /^Put back/ })
    .click();
  await page.getByText(/Put back \d+ rows in orders/).waitFor();
  assert.equal(await read(), before, "everything is as it was");
});

test("the main job works with the keyboard alone", async () => {
  // Presses a key until the wanted control has the focus, and checks that the focus can be seen.
  const reach = async (key, role, name) => {
    const seen = [];
    for (let i = 0; i < 60; i++) {
      await page.keyboard.press(key);
      const now = await page.evaluate(() => {
        const e = document.activeElement;
        const s = getComputedStyle(e);
        return {
          role: e.getAttribute("role") ?? e.tagName.toLowerCase(),
          name: (e.getAttribute("aria-label") ?? e.textContent ?? "").trim(),
          ring: (s.outlineStyle !== "none" && s.outlineWidth !== "0px") || s.boxShadow !== "none",
        };
      });
      seen.push(`${now.role}:${now.name.slice(0, 20)}`);
      if (now.role === role && name.test(now.name)) {
        assert.ok(now.ring, `${now.name} shows no focus`);
        return;
      }
    }
    assert.fail(`${name} was not reached: ${seen.join(", ")}`);
  };
  await write("UPDATE orders SET status = 'refunded' WHERE id = 100;");
  await page.keyboard.press("Control+Enter");
  await dialog().getByText("This updates 1 row").waitFor();
  await reach("Tab", "button", /^Update 1 row$/);
  await page.keyboard.press("Enter");
  await dialog().waitFor({ state: "detached" });
  await page.getByText("Updated 1 row in orders").waitFor();
  assert.ok(
    await page.evaluate(() => !!document.activeElement.closest(".cm-editor")),
    "focus is back in the editor",
  );
  await page.keyboard.press("Escape");
  await reach("Shift+Tab", "tab", /^(Schema|Saved|History|Changes)$/);
  await reach("ArrowRight", "tab", /^Changes$/);
  await page.keyboard.press("Enter");
  await reach("Tab", "button", /^Undo/);
  await page.keyboard.press("Enter");
  await dialog().getByText("Undo a saved change").waitFor();
  assert.equal(await page.getByText("Updated 1 row in orders").count(), 0, "no message covers the dialog");
  await dialog()
    .getByRole("button", { name: /^Put back \d/ })
    .waitFor();
  await reach("Tab", "button", /^Put back/);
  await page.keyboard.press("Enter");
  await dialog().waitFor({ state: "detached" });
  await page.getByText(/Put back 1 row in orders/).waitFor();
  await page.getByRole("tab", { name: "Schema" }).click();
});

test("a delete that spreads is shown and put back with its linked rows", async () => {
  const count = async () => {
    await sql("SELECT count(*), sum(quantity) FROM order_items;");
    return `${await cell(0, 0).innerText()} ${await cell(0, 1).innerText()}`;
  };
  const before = await count();
  await write(
    "DELETE FROM orders WHERE id IN (SELECT id FROM orders o WHERE NOT EXISTS (SELECT 1 FROM payments p WHERE p.order_id = o.id) LIMIT 3);",
  );
  await page.keyboard.press("Control+Enter");
  await dialog().getByText("This deletes 3 rows").waitFor();
  await dialog()
    .getByText(/Also deletes \d+ rows? in order_items/)
    .waitFor();
  await shot("preview-linked");
  await dialog().getByRole("button", { name: "Delete 3 rows" }).click();
  await page.getByText("Deleted 3 rows in orders").waitFor();
  assert.notEqual(await count(), before);
  await page.locator("[role=radiogroup] label, [role=tab]").filter({ hasText: "Changes" }).first().click();
  await shot("changes");
  await page.getByRole("button", { name: "Undo deleted orders" }).first().click();
  await dialog().getByRole("textbox", { name: "SQL" }).getByText("INSERT INTO").first().waitFor();
  await shot("undo");
  pick(file("undo-orders.sql"));
  await dialog().getByRole("button", { name: "Save as a script" }).click();
  await page.getByText("Saved the undo script").waitFor();
  const script = readFileSync(file("undo-orders.sql"), "utf8");
  assert.match(script, /^-- Takes back a change to orders on Harbour Supply/);
  assert.match(script, /-- DELETE FROM orders WHERE[\s\S]*INSERT INTO "main"."order_items"[\s\S]*COMMIT;\n$/);
  await dialog()
    .getByRole("button", { name: /^Put back/ })
    .click();
  await page.getByText(/Put back \d+ rows in orders/).waitFor();
  assert.equal(await count(), before);
  await page.locator("[role=radiogroup] label, [role=tab]").filter({ hasText: "Schema" }).first().click();
});

test("a change that cannot be shown first says so", async () => {
  await write("UPDATE orders SET status = 'x' WHERE id IN (SELECT id FROM orders LIMIT 1);");
  await page.keyboard.press("Control+Enter");
  await dialog().getByText("The rows cannot be shown first").waitFor();
  await dialog().getByText("could pick others the next time").waitFor();
  await shot("preview-unseen");
  await dialog().getByRole("button", { name: "Cancel" }).click();
});

test("edits are staged, shown as SQL, and saved together", async () => {
  await openTable("customers");
  await settled();
  const name = await cell(0, 1).innerText();
  await cell(0, 1).dblclick();
  await page.locator(".datagrid input, .datagrid textarea").fill("O'Brien & Sons");
  await page.keyboard.press("Enter");
  await cell(1, 2).click();
  await page.keyboard.press("Control+Backspace");
  await cell(3, 0).click();
  await page.keyboard.press("Control+Delete");
  await button("Review 3 changes").waitFor();
  await page.keyboard.press("Control+z");
  await button("Review 2 changes").waitFor();
  await page.keyboard.press("Control+y");
  await button("Review 3 changes").waitFor();
  await page.keyboard.press("Control+z");
  await shot("editing");
  await cell(4, 0).click();
  await page.keyboard.press("Control+Insert");
  await cell(640, 1).dblclick();
  await page.locator(".datagrid input, .datagrid textarea").fill("Unsaved");
  await page.keyboard.press("Enter");
  await cell(640, 1).getByText("Unsaved").waitFor();
  await page.keyboard.press("Control+z");
  await page.keyboard.press("Control+z");
  await page.keyboard.press("Control+f");
  await page.locator(".datagrid").evaluate((el) => {
    el.scrollTop = 0;
  });
  await cell(0, 6).click();
  await page.keyboard.press("Space");
  await page.getByRole("complementary", { name: "Value" }).getByText("notes").waitFor();
  await shot("value-panel");
  // Row numbers stay in view while the columns scroll sideways.
  const number = await page.locator('.grid-number[data-row="0"]').boundingBox();
  const sheet = await page.locator(".datagrid").boundingBox();
  assert.ok(Math.abs(number.x - sheet.x) < 2, `row numbers sit at ${number.x}, the grid at ${sheet.x}`);
  await cell(2, 6).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Copy as" }).hover();
  await page.getByRole("menuitem", { name: "Markdown" }).waitFor();
  await shot("context-menu");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+i");
  await page.getByRole("button", { name: "Remove filter" }).click();
  // A change can be taken out during the review, and the SQL follows.
  await cell(3, 6).dblclick();
  await page.locator(".datagrid input, .datagrid textarea").fill("Not this one");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Control+s");
  await dialog().getByRole("textbox", { name: "SQL" }).getByText("Not this one").waitFor();
  await dialog().getByRole("button", { name: "Take this change out" }).last().click();
  await dialog()
    .getByRole("textbox", { name: "SQL" })
    .getByText("Not this one")
    .waitFor({ state: "detached" });
  await dialog().getByText("UPDATE").first().waitFor();
  assert.match(await dialog().innerText(), /'O''Brien & Sons'/);
  await shot("review");
  await dialog().getByRole("button", { name: /^Save/ }).click();
  await page.getByText(/Saved 2 changes/).waitFor();
  await page.waitForFunction(
    () => document.querySelector('[data-row="0"][data-col="1"]')?.textContent === "O'Brien & Sons",
  );
  assert.notEqual(name, "O'Brien & Sons");
});

test("structure, keys and DDL", async () => {
  await choice("Structure").click();
  await page.getByText("CREATE TABLE").waitFor();
  await page.getByRole("heading", { name: "Indexes" }).waitFor();
  await shot("structure");
});

test("as many tabs as you like", async () => {
  for (let i = 0; i < 4; i++) await page.keyboard.press("Control+t");
  await page
    .getByRole("tab", { name: /^Query/ })
    .nth(3)
    .waitFor();
  for (let i = 0; i < 3; i++) await page.keyboard.press("Control+w");
  await page.locator(".cm-content").waitFor();
});

test("format, complete, save and snippets", async () => {
  await write("select id,name from customers where id=1");
  await page.keyboard.press("Control+Shift+F");
  await page.waitForFunction(() => document.querySelector(".cm-content")?.textContent.includes("SELECT"));
  // The editor knows the query: columns by alias, and joins from foreign keys.
  const list = page.locator(".cm-tooltip-autocomplete");
  await write("SELECT  FROM customers c JOIN orders o ON o.customer_id = c.id WHERE c.");
  await page.keyboard.press("Control+End");
  await page.keyboard.press("Control+Space");
  await list.getByText("credit_limit").waitFor();
  await page.keyboard.press("Escape");
  await write("SELECT * FROM customers c JOIN ");
  await page.keyboard.press("Control+Space");
  await list.getByText("orders ON orders.customer_id = c.id").waitFor();
  await wait(60);
  await wait(100);
  await shot("completion-join");
  await page.keyboard.press("Tab");
  await wait(150);
  assert.match(await page.locator(".cm-content").innerText(), /JOIN orders ON orders.customer_id = c.id/);
  await write("SELECT * FROM cust");
  await page.keyboard.press("Control+Space");
  await page.locator(".cm-tooltip-autocomplete").getByText("customers").waitFor();
  await wait(60);
  await shot("completion");
  await page.keyboard.press("Tab");
  await wait(150);
  assert.match(await page.locator(".cm-content").innerText(), /FROM customers/);
  await page.keyboard.press("Control+s");
  await dialog().getByLabel("Name").fill("All customers");
  await dialog().getByRole("button", { name: "Save" }).click();
  await page.getByRole("tab", { name: "Saved" }).click();
  await page.getByRole("complementary", { name: "Sidebar" }).getByText("All customers").waitFor();
  await page.getByRole("tab", { name: "History" }).click();
  await page.getByText("wrong_name").first().waitFor();
  await shot("history");
  await page.getByRole("tab", { name: "Schema" }).click();
});

test("several cursors, running a selection, snippets and copying", async () => {
  const text = () => page.locator(".cm-content").innerText();
  await write("SELECT nam, nam FROM customers");
  await page.keyboard.press("Home");
  for (let i = 0; i < 7; i++) await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Control+d");
  await page.keyboard.press("Control+d");
  await page.keyboard.type("id");
  await page.keyboard.press("Escape");
  assert.match(await text(), /SELECT id, id FROM customers/);
  await write("SELECT 'not this'; SELECT 'only this'");
  await page.keyboard.press("End");
  await page.keyboard.press("Escape");
  for (let i = 0; i < "SELECT 'only this'".length; i++) await page.keyboard.press("Shift+ArrowLeft");
  await page.keyboard.press("Control+Enter");
  await cell(0, 0).getByText("only this").waitFor();
  assert.equal(await page.getByText("not this", { exact: true }).count(), 0);
  await write("");
  await page.keyboard.type("dup");
  await page.locator(".cm-tooltip-autocomplete").getByText("dup").first().waitFor();
  await wait(100);
  await page.keyboard.press("Tab");
  await page.waitForFunction(() => /count\(\*\)/.test(document.querySelector(".cm-content").textContent));
  await sql("SELECT 12345678901234567890.10 AS n, 'a|b' AS t, NULL AS z");
  const copied = {};
  for (const format of ["CSV", "JSON", "SQL", "Markdown"]) {
    await cell(0, 0).click();
    await page.keyboard.press("Control+a");
    await cell(0, 0).click({ button: "right" });
    await page.getByRole("menuitem", { name: "Copy as" }).hover();
    await page
      .getByRole("menuitem", { name: new RegExp(`^${format}`) })
      .first()
      .click();
    await wait(200);
    copied[format] = await page.evaluate(() => window.__copied);
  }
  assert.match(copied.CSV, /^n,t,z\r?\n/);
  assert.equal(JSON.parse(copied.JSON)[0].z, null);
  assert.match(copied.SQL, /INSERT INTO/);
  assert.match(copied.Markdown, /a\\\|b/);
});

test("exports and imports without losing a digit", async () => {
  await sql(
    "CREATE TABLE exact (id INTEGER PRIMARY KEY, big INTEGER, words TEXT, maybe TEXT); INSERT INTO exact VALUES (1, 9223372036854775807, 'comma, \"quote\" and\nline', NULL), (2, -9007199254740993, '', 'x');",
  );
  await openTable("exact");
  for (const [format, name] of [
    ["CSV", "exact.csv"],
    ["JSON", "exact.json"],
    ["SQL", "exact.sql"],
  ]) {
    await button("Export", { exact: true }).click();
    await choice("The whole table").click();
    await choice(format).click();
    if (format === "CSV") await shot("export");
    pick(file(name));
    await dialog().getByRole("button", { name: "Choose where to save…" }).click();
    await page.getByRole("dialog").waitFor({ state: "detached" });
    assert.ok(readFileSync(file(name), "utf8").includes("9223372036854775807"), name);
  }
  pick(file("exact.csv"));
  await button("Import a file").click();
  await dialog().getByLabel("Table", { exact: true }).fill("copied");
  await shot("import");
  await dialog().getByRole("button", { name: "Import", exact: true }).click();
  await page.getByLabel("Rows of copied").waitFor();
  await newQuery();
  await sql(
    "SELECT count(*) FROM exact e JOIN copied c ON e.id = c.id AND e.big = c.big AND e.words = c.words AND e.maybe IS c.maybe;",
  );
  assert.equal(await cell(0, 0).innerText(), "2");
  await write("DROP TABLE exact; DROP TABLE copied;");
  await page.keyboard.press("Control+Shift+Enter");
  await dialog().getByRole("button", { name: "Run 2 statements" }).click();
  await settled();
});

test("palette, shortcuts, settings and value panel", async () => {
  await page.keyboard.press("Control+k");
  await page.getByRole("combobox").fill("ord");
  await page.getByRole("option").first().waitFor();
  await shot("palette");
  await page.keyboard.press("Escape");
  await page.keyboard.press("F1");
  await dialog().getByText("Keyboard shortcuts").waitFor();
  await shot("shortcuts");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+,");
  await shot("settings");
  await dialog().getByRole("tab", { name: "Your data" }).click();
  pick(file("mine.json"));
  await dialog().getByRole("button", { name: "Export everything…" }).click();
  await page.getByText("Exported your data").waitFor();
  const mine = JSON.parse(readFileSync(file("mine.json"), "utf8"));
  assert.ok(JSON.stringify(mine).includes("All customers"));
  await page.keyboard.press("Escape");
});

test("everything can be made larger", async () => {
  const width = () => page.evaluate(() => innerWidth);
  const normal = await width();
  await page.keyboard.press("Control+Equal");
  await page.waitForFunction((w) => innerWidth < w, normal);
  await page.keyboard.press("Control+0");
  await page.waitForFunction((w) => innerWidth === w, normal);
});

test("the diagram draws every relation", async () => {
  await button("Relationship diagram").click();
  await page.getByRole("button", { name: /^orders\b/ }).click();
  await shot("diagram");
});

test("PostgreSQL: connect from a URL, over TLS", async () => {
  const password = readFileSync(resolve(root, ".fixtures/pg-password.txt"), "utf8").trim();
  await button("Connections").click();
  await button("New connection").click();
  await dialog()
    .getByLabel(/Paste a connection URL/)
    .fill(`postgres://tester:${password}@localhost:54341/postgres?sslmode=require`);
  await dialog().getByLabel("Name").fill("Orders production");
  await dialog().getByLabel("Environment").selectOption("production");
  await dialog().getByRole("button", { name: "Test connection" }).click();
  await dialog()
    .getByText(/Connected to PostgreSQL/)
    .waitFor({ timeout: 20_000 });
  await shot("connection");
  await dialog().getByRole("button", { name: "Save and connect" }).click();
  await page
    .locator("footer")
    .getByText(/PostgreSQL 18/)
    .waitFor({ timeout: 20_000 });
  assert.ok(!readFileSync(file("data/querywell.db")).includes(password), "the password reached the disk");
});

test("PostgreSQL: production asks for the name before any write", async () => {
  if (!(await page.locator(".cm-content").count())) await newQuery();
  await write(
    "DROP TABLE IF EXISTS e2e_events; CREATE TABLE e2e_events (id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, kind text NOT NULL, amount numeric(30,10), at timestamptz DEFAULT now(), payload jsonb); INSERT INTO e2e_events (kind, amount, payload) SELECT (ARRAY['paid','refund','hold'])[1 + n % 3], n * 1.0000000001, jsonb_build_object('n', n) FROM generate_series(1, 20000) n; ANALYZE e2e_events;",
  );
  await page.keyboard.press("Control+Shift+Enter");
  const go = dialog().getByRole("button", { name: /^Run/ });
  await go.waitFor();
  assert.ok(await go.isDisabled());
  await shot("production");
  await dialog().getByRole("textbox").fill("Orders production");
  await go.click();
  await settled();
  await page.getByText(/INSERT, 20,000 rows/).waitFor();
});

test("PostgreSQL: a change on production needs the name, and can be undone", async () => {
  await write("UPDATE e2e_events SET amount = 0 WHERE kind = 'refund' AND id <= 60;");
  await page.keyboard.press("Control+Enter");
  const go = dialog().getByRole("button", { name: "Update 20 rows" });
  await go.waitFor();
  assert.ok(await go.isDisabled());
  await shot("preview-production");
  await dialog().getByLabel("Type Orders production to confirm").fill("Orders production");
  await go.click();
  await page.getByText("Updated 20 rows in e2e_events").waitFor();
  await page.getByRole("button", { name: "Undo", exact: true }).last().click();
  await dialog().getByLabel("Type Orders production to confirm").fill("Orders production");
  await dialog().getByRole("button", { name: "Put back 20 rows" }).click();
  await page.getByText("Put back 20 rows in e2e_events").waitFor();
  await sql("SELECT count(*) FROM e2e_events WHERE amount = 0;");
  assert.equal(await cell(0, 0).innerText(), "0");
});

test("PostgreSQL: thousands of rows are tried, saved and taken back quickly", async () => {
  const time = async (go) => {
    const start = Date.now();
    await go();
    return Date.now() - start;
  };
  const hash = async () => {
    await sql("SELECT md5(string_agg(e::text, '|' ORDER BY id)) FROM e2e_events e;");
    return cell(0, 0).innerText();
  };
  const before = await hash();
  await write("UPDATE e2e_events SET kind = 'late', amount = amount + 1 WHERE kind = 'hold';");
  const go = dialog().getByRole("button", { name: /^Update/ });
  const shown = await time(async () => {
    await page.keyboard.press("Control+Enter");
    await go.waitFor();
  });
  assert.match(await dialog().innerText(), /6,66\d×/);
  await dialog().getByLabel("Type Orders production to confirm").fill("Orders production");
  const saved = await time(async () => {
    await go.click();
    await page.getByText(/Updated 6,66\d rows/).waitFor();
  });
  const back = dialog().getByRole("button", { name: /^Put back 6,66/ });
  const planned = await time(async () => {
    await page.getByRole("button", { name: "Undo", exact: true }).last().click();
    await back.waitFor();
  });
  await dialog().getByLabel("Type Orders production to confirm").fill("Orders production");
  const undone = await time(async () => {
    await back.click();
    await dialog().waitFor({ state: "detached", timeout: 60_000 });
  });
  console.log(
    `    6,667 rows: shown ${shown} ms, saved ${saved} ms, undo ready ${planned} ms, undone ${undone} ms`,
  );
  assert.equal(await hash(), before, "every value of every row is as it was");
});

test("PostgreSQL: rows, plan and transactions", async () => {
  await sql(
    "SELECT kind, count(*), sum(amount) FROM e2e_events WHERE amount > 100 GROUP BY kind ORDER BY 2 DESC;",
  );
  assert.match(await cell(0, 2).innerText(), /^\d+\.\d{10}$/);
  await shot("postgres");
  await button("Explain").click();
  await page.getByRole("menuitem", { name: /measure/ }).click();
  await page.getByLabel("Query plan").waitFor();
  await shot("plan");
  await sql("BEGIN;");
  await button("Roll back").waitFor();
  await button("Roll back").click();
  await button("Roll back").waitFor({ state: "detached" });
});

for (const [folder, name, port] of [
  ["mysql", "MySQL", 54342],
  ["mariadb", "MariaDB", 54343],
])
  test(`${name}: connect, browse, edit and cancel`, async () => {
    const password = readFileSync(resolve(root, `.fixtures/${folder}/password.txt`), "utf8").trim();
    await page.keyboard.press("Control+Shift+n");
    await dialog().waitFor();
    await dialog()
      .getByLabel(/Paste a connection URL/)
      .fill(`mysql://tester:${password}@127.0.0.1:${port}/shop`);
    await dialog().getByLabel("Name", { exact: true }).fill(name);
    await dialog().getByRole("button", { name: "Test connection" }).click();
    await dialog()
      .getByText(new RegExp(`${name} \\d`))
      .waitFor();
    await dialog().getByRole("button", { name: "Save and connect" }).click();
    await dialog().waitFor({ state: "detached" });
    await newQuery();
    await write(
      "DROP TABLE IF EXISTS e2e; CREATE TABLE e2e (id bigint unsigned PRIMARY KEY, amount decimal(30,10)); INSERT INTO e2e VALUES (18446744073709551615, 12345678901234567890.0123456789);",
    );
    await page.keyboard.press("Control+Shift+Enter");
    await dialog().getByRole("button", { name: /^Run/ }).click();
    await dialog().waitFor({ state: "detached" });
    await settled();
    await sql("SELECT * FROM e2e;");
    assert.equal(await cell(0, 0).innerText(), "18446744073709551615");
    assert.equal(await cell(0, 1).innerText(), "12345678901234567890.0123456789");
    await button("Refresh the schema").click();
    await openTable("e2e");
    await cell(0, 1).dblclick();
    await page.locator(".datagrid input, .datagrid textarea").fill("0.1000000001");
    await page.keyboard.press("Enter");
    await page.keyboard.press("Control+s");
    await dialog().getByRole("list", { name: "Changes" }).getByText("0.1000000001").waitFor();
    if (folder === "mysql") await shot("mysql-review");
    await dialog().getByRole("button", { name: /^Save/ }).click();
    await dialog().waitFor({ state: "detached" });
    await cell(0, 1).getByText("0.1000000001").waitFor();
    await newQuery();
    await write("SELECT SLEEP(30);");
    await page.keyboard.press("Control+Enter");
    await wait(400);
    const start = Date.now();
    await button("Cancel").click();
    await settled();
    assert.ok(Date.now() - start < 1500, `cancel took ${Date.now() - start} ms`);
    console.log(`    cancelled in ${Date.now() - start} ms`);
  });

test("read-only refuses writes", async () => {
  await page
    .getByRole("navigation", { name: "Open connections" })
    .getByRole("button", { name: /Orders production/ })
    .click({ button: "right" });
  await page.getByRole("menuitem", { name: "Edit connection…" }).click();
  await dialog().getByLabel("Read-only").check();
  await dialog().getByRole("button", { name: "Save and connect" }).click();
  await page.locator("footer").getByText("Read-only").waitFor({ timeout: 20_000 });
  if (!(await page.locator(".cm-content").count())) await newQuery();
  await sql("UPDATE e2e_events SET kind = 'x' WHERE id = 1;");
  await page
    .getByRole("alert")
    .getByText(/read-only/i)
    .first()
    .waitFor();
  await shot("read-only");
});

test("the assistant sends names only and never runs anything", async () => {
  let seen = "";
  const server = createServer((q, r) => {
    let body = "";
    q.on("data", (c) => (body += c));
    q.on("end", () => {
      seen = body;
      r.setHeader("content-type", "application/json");
      r.end(
        JSON.stringify({
          choices: [
            {
              finish_reason: "stop",
              message: { role: "assistant", content: "```sql\nSELECT count(*) FROM e2e_events;\n```" },
            },
          ],
        }),
      );
    });
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  try {
    await button("Ask for SQL").click();
    await dialog().getByRole("button", { name: "Set up the assistant" }).click();
    await choice(/compatible/).click();
    await dialog().getByLabel("Address").fill(`http://127.0.0.1:${server.address().port}/v1`);
    await dialog().getByLabel("Model").fill("test-model");
    await shot("assistant-settings");
    await dialog().getByRole("button", { name: "Save", exact: true }).click();
    await page.getByText("Assistant settings saved").waitFor();
    await page.keyboard.press("Escape");
    await write("");
    await button("Ask for SQL").click();
    await dialog().getByLabel("What do you want to know?").fill("How many events are there?");
    await dialog().getByText("See what is sent").click();
    await dialog().getByText("e2e_events").first().waitFor();
    await shot("assistant");
    await dialog().getByRole("button", { name: "Write SQL" }).click();
    await page.waitForFunction(() =>
      document.querySelector(".cm-content")?.textContent.includes("count(*) FROM e2e_events"),
    );
    assert.ok(
      seen.includes("e2e_events") && !seen.includes("refund"),
      "the request must hold names and no rows",
    );
  } finally {
    server.close();
  }
});

test("tabs, drafts and connections come back after a restart", async () => {
  await write("SELECT 'draft kept';");
  await wait(900);
  await app.close();
  app = await launch({ fresh: false });
  page = app.page;
  await page.locator(".cm-content").getByText("draft kept").waitFor({ timeout: 20_000 });
  await button("Connections").click();
  await shot("connections");
  await page
    .getByRole("main")
    .getByRole("button", { name: /Harbour Supply/ })
    .click();
  await page
    .getByRole("tab", { name: /All customers|Top customers/ })
    .first()
    .waitFor();
  await page.keyboard.press("Control+k");
  await page.getByRole("combobox").fill("orders production");
  await page.keyboard.press("Enter");
  await page.locator(".cm-content").getByText("draft kept").waitFor({ timeout: 20_000 });
});

test("a server that is gone is explained, and can be retried", async () => {
  await button("Connections").click();
  await button("New connection").click();
  await dialog().getByLabel("Host", { exact: true }).fill("localhost");
  await dialog().getByLabel("Port", { exact: true }).fill("54349");
  await dialog().getByRole("button", { name: "Test connection" }).click();
  await dialog().getByRole("alert").waitFor({ timeout: 25_000 });
  await shot("connection-error");
  await page.keyboard.press("Escape");
});

test("waiting for a server can be cancelled at once", async () => {
  // A port that accepts the connection and then never answers, like a stuck server.
  const silent = createNet((s) => s.on("error", () => {})).listen(0, "127.0.0.1");
  await new Promise((r) => silent.once("listening", r));
  await button("Connections").click();
  await page.keyboard.press("Control+Shift+n");
  await dialog()
    .getByLabel(/Paste a connection URL/)
    .fill(`postgres://nobody:x@127.0.0.1:${silent.address().port}/none`);
  await dialog().getByLabel("Name").fill("Silent");
  await dialog().getByRole("button", { name: "Test connection" }).click();
  await dialog().getByRole("button", { name: "Cancel the test" }).click({ timeout: 1000 });
  await dialog().getByRole("button", { name: "Test connection" }).waitFor({ timeout: 1000 });
  await dialog().getByRole("button", { name: "Save and connect" }).click();
  await page.getByRole("main").getByRole("button", { name: "Cancel" }).click({ timeout: 3000 });
  await page.getByText("Connecting", { exact: true }).waitFor({ state: "detached", timeout: 1000 });
  silent.close();
});

test("cleaning up removes the saved password", async () => {
  // Deleting the connection also deletes its entry in Windows Credential Manager.
  await page
    .evaluate(() => window.__TAURI_INTERNALS__.invoke("connections"))
    .then(async (list) => {
      for (const c of list)
        await page.evaluate((id) => window.__TAURI_INTERNALS__.invoke("delete_connection", { id }), c.id);
    });
  const left = execFileSync("cmdkey", ["/list"], { encoding: "utf8" });
  assert.ok(!/Querywell \(custom/.test(left), "a test credential is still in the vault");
});

const listening = (port) =>
  new Promise((done) => {
    const s = connect(port, "127.0.0.1", () => done(s.destroy() && true));
    s.on("error", () => done(false));
  });

await serve();
let failed = 0;
try {
  app = await launch();
  page = app.page;
  console.log(`Opened in ${app.openedIn} ms`);
  for (const [name, go] of tests) {
    if (only && !name.includes(only)) continue;
    const port = { MySQL: 54342, MariaDB: 54343 }[name.split(":")[0]];
    if (port && !(await listening(port))) {
      console.log(`skip ${name}, because no server is on port ${port}`);
      continue;
    }
    if (release && /\bpick\(/.test(String(go))) {
      console.log(`skip ${name}`);
      continue;
    }
    const start = Date.now();
    try {
      await go();
      console.log(`ok   ${name} (${Date.now() - start} ms)`);
    } catch (e) {
      failed++;
      console.log(
        `FAIL ${name}\n     ${String(e.message ?? e)
          .split("\n")
          .slice(0, 6)
          .join("\n     ")}`,
      );
      await page.screenshot({ path: file(`failed-${failed}.png`) }).catch(() => {});
      for (
        let i = 0;
        i < 4 &&
        (await page
          .getByRole("dialog")
          .count()
          .catch(() => 0));
        i++
      )
        await page.keyboard.press("Escape");
    }
  }
  if (barriers.size) {
    failed++;
    for (const [what, where] of barriers) console.log(`FAIL accessibility: ${what}\n     ${where}`);
  }
  const real = app.problems.filter((p) => !/Download the React DevTools/.test(p));
  if (real.length) {
    failed++;
    console.log(`FAIL console errors:\n     ${[...new Set(real)].slice(0, 6).join("\n     ")}`);
  }
  await app.close();
} catch (e) {
  failed++;
  console.log(`FAIL ${e.message}`);
} finally {
  if (app?.child.exitCode === null) app.child.kill();
  stopServing();
  // A failed run may leave its test password behind. This name is only used with a custom data folder.
  execFileSync("pwsh", ["-NoProfile", "-File", resolve(root, "tools/forget-test-credentials.ps1")]);
}
console.log(failed ? `${failed} failed` : "All end-to-end checks passed");
process.exit(failed ? 1 : 0);
