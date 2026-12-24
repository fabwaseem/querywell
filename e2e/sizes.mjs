// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

// Looks for clipped, overflowing or hidden controls at four window sizes, and for faint text in both themes, with long names and a
// large schema. Pictures go to .fixtures/sizes. Usage: node e2e/sizes.mjs
import { mkdirSync, readFileSync, rmSync } from "node:fs";
import { resolve } from "node:path";
import { launch, root, serve, stopServing } from "./app.mjs";

const out = resolve(root, ".fixtures/sizes");
rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
process.on("uncaughtException", async (e) => {
  console.log(String(e).split("\n")[0]);
  await app.page.screenshot({ path: resolve(out, "failed.png") }).catch(() => {});
  app.child.kill();
  stopServing();
  process.exit(1);
});
await serve();
const app = await launch();
const { page } = app;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;

const faults = () =>
  page.evaluate(() => {
    const found = [];
    const top = [...document.querySelectorAll('[role="dialog"]')].at(-1) ?? document.body;
    const name = (e) => (e.getAttribute("aria-label") ?? e.textContent ?? "").trim().slice(0, 50);
    for (const e of top.querySelectorAll("button, input, select, label, h1, h2, h3, p, [role=tab], span")) {
      const r = e.getBoundingClientRect();
      if (!r.width || !r.height || e.closest(".sr-only, .cm-editor, .datagrid, [role=tree], .touch-none"))
        continue;
      const s = getComputedStyle(e);
      if (s.visibility !== "visible" || s.writingMode.startsWith("vertical")) continue;
      const scrolls = (p) => {
        for (; p && p !== document.body; p = p.parentElement)
          if (/auto|scroll/.test(getComputedStyle(p).overflowX + getComputedStyle(p).overflowY)) return true;
        return false;
      };
      if ((r.right > innerWidth + 1 || r.bottom > innerHeight + 1) && !scrolls(e))
        found.push(`outside the window: ${name(e)}`);
      const cut = e.scrollWidth > e.clientWidth + 1 && e.clientWidth > 0 && s.overflowX !== "visible";
      if (cut && s.textOverflow !== "ellipsis" && !/INPUT|SELECT/.test(e.tagName))
        found.push(`cut off: ${name(e)}`);
      if (/BUTTON/.test(e.tagName) && e.scrollWidth > e.clientWidth + 1 && s.overflowX === "visible")
        found.push(`spills out: ${name(e)}`);
    }
    if (document.documentElement.scrollWidth > innerWidth) found.push("the page scrolls sideways");
    return [...new Set(found)];
  });
/** Text below 4.5 to 1 against what is behind it. */
const contrast = () =>
  page.evaluate(() => {
    const cv = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
    const px = (c) => {
      cv.clearRect(0, 0, 1, 1);
      cv.fillStyle = c;
      cv.fillRect(0, 0, 1, 1);
      const d = cv.getImageData(0, 0, 1, 1).data;
      return [d[0], d[1], d[2], d[3] / 255];
    };
    const over = (a, b) => [0, 1, 2].map((i) => a[i] * a[3] + b[i] * (1 - a[3])).concat(1);
    const lum = ([r, g, b]) => {
      const f = (v) => {
        v /= 255;
        return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
      };
      return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
    };
    const bad = {};
    const w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    while (w.nextNode()) {
      const n = w.currentNode;
      if (!n.textContent.trim()) continue;
      const e = n.parentElement;
      const r = e.getBoundingClientRect();
      if (!r.width || !r.height || r.bottom < 0 || r.top > innerHeight) continue;
      const cs = getComputedStyle(e);
      if (cs.visibility !== "visible") continue;
      if (e.closest(":disabled,[data-disabled],.sr-only")) continue;
      let layers = [],
        o = 1;
      for (let p = e; p; p = p.parentElement) {
        const s = getComputedStyle(p);
        o *= +s.opacity;
        const b = px(s.backgroundColor);
        if (b[3] > 0) {
          layers.push(b);
          if (b[3] === 1) break;
        }
      }
      let bg = [255, 255, 255, 1];
      for (const l of layers.reverse()) bg = over(l, bg);
      const fg = over(
        px(cs.color).map((v, i) => (i === 3 ? v * o : v)),
        bg,
      );
      const [a, b] = [lum(fg), lum(bg)].sort((x, y) => y - x);
      const c = (a + 0.05) / (b + 0.05);
      if (c < 4.5)
        bad[`${(e.className || e.tagName).toString().slice(0, 60)} | ${n.textContent.trim().slice(0, 25)}`] =
          c.toFixed(2);
    }
    return bad;
  });
async function look(name) {
  for (const [w, h] of [
    // 1440 x 900 at 150% scaling.
    [960, 600],
    [1024, 700],
    [1440, 900],
    [2560, 1440],
  ]) {
    await page.setViewportSize({ width: w, height: h });
    await wait(200);
    await page.screenshot({ path: resolve(out, `${name}-${w}.png`) });
    for (const f of await faults()) {
      bad++;
      console.log(`${name} at ${w}: ${f}`);
    }
  }
  for (const colorScheme of ["dark", "light"]) {
    await page.emulateMedia({ colorScheme });
    await wait(500);
    // Taking a picture makes the page draw, so no colour is read half way through a fade.
    await page.screenshot({ path: resolve(out, `${name}-${colorScheme}.png`) });
    for (const [where, ratio] of Object.entries(await contrast())) {
      bad++;
      console.log(`${name}, ${colorScheme}: contrast ${ratio} on ${where}`);
    }
  }
}
const button = (n) => page.getByRole("button", { name: n });
const dialog = () => page.getByRole("dialog").last();
async function run(sql) {
  await page.locator(".cm-content").first().click();
  await page.keyboard.press("Control+a");
  await page.keyboard.insertText(sql);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+Shift+Enter");
  await wait(250);
}

await look("welcome");
await page.keyboard.press("Control+Shift+n");
await dialog().waitFor();
const password = readFileSync(resolve(root, ".fixtures/mysql/password.txt"), "utf8").trim();
await dialog()
  .getByLabel(/Paste a connection URL/)
  .fill(`mysql://tester:${password}@127.0.0.1:54342/big`);
await dialog()
  .getByLabel("Name")
  .fill("Warehouse analytics replica, Frankfurt, read by finance and operations");
await dialog().getByText("Connect through an SSH tunnel").click();
await look("connection");
await dialog().getByText("Connect through an SSH tunnel").click();
await dialog().getByRole("button", { name: "Save and connect" }).click();
await dialog().waitFor({ state: "detached" });
await wait(800);
if (!(await page.locator(".cm-content").count())) await page.keyboard.press("Control+t");
await page.locator(".cm-content").waitFor();
const long = "customer_lifetime_value_in_reporting_currency_after_refunds";
await run(
  `CREATE TABLE IF NOT EXISTS a_table_with_a_very_long_name_for_quarterly_revenue_recognition (id int PRIMARY KEY, ${long} decimal(30,6), note text); REPLACE INTO a_table_with_a_very_long_name_for_quarterly_revenue_recognition VALUES (1, 123456789012345678901234.123456, REPEAT('long text ', 80));`,
);
await run(
  `WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 900) SELECT i, i * 1.000001 AS ${long}, REPEAT('text ', i % 30) AS description, NOW(6) AS at, ${Array.from({ length: 22 }, (_, i) => `i * ${i} AS measure_${i}`).join(", ")} FROM n;`,
);
await page.locator('[data-row="0"][data-col="0"]').waitFor();
await look("query");
await button("Filter rows").click();
await page.keyboard.press("Control+i");
await page.locator('[data-row="3"][data-col="2"]').click();
await look("filter-value");
await page.keyboard.press("Control+i");
await page.getByLabel("Filter the schema").fill("a_table");
await page.getByLabel("Filter the schema").press("Enter");
await wait(900);
await page.locator('[data-row="0"][data-col="1"]').dblclick();
await page.locator(".datagrid input, .datagrid textarea").fill("99999999999999999999.5");
await page.keyboard.press("Enter");
await look("table");
await page.keyboard.press("Control+s");
await dialog().waitFor();
await look("review");
await page.keyboard.press("Escape");
await page.keyboard.press("Control+1");
await page.locator(".cm-content").waitFor();
await run(
  `CREATE TABLE IF NOT EXISTS child_of_long (id int PRIMARY KEY, parent int, note text, FOREIGN KEY (parent) REFERENCES a_table_with_a_very_long_name_for_quarterly_revenue_recognition (id) ON DELETE CASCADE); REPLACE INTO child_of_long SELECT id, 1, REPEAT('linked ', 40) FROM (WITH RECURSIVE n(id) AS (SELECT 1 UNION ALL SELECT id + 1 FROM n WHERE id < 400) SELECT id FROM n) q;`,
);
await wait(1500);
await button("Refresh the schema").click();
await wait(1200);
const only = async (sql) => {
  await run(sql);
  await dialog().waitFor();
};
await only("DELETE FROM a_table_with_a_very_long_name_for_quarterly_revenue_recognition;");
await look("preview");
await dialog()
  .getByRole("button", { name: /^Delete/ })
  .click();
await dialog().waitFor({ state: "detached" });
await wait(600);
await page.locator("[role=tab]").filter({ hasText: "Changes" }).click();
await look("changes");
await page
  .getByRole("button", { name: /^Undo deleted/ })
  .first()
  .click();
await dialog().getByRole("textbox", { name: "SQL" }).waitFor();
await look("undo");
await dialog()
  .getByRole("button", { name: /^Put back/ })
  .click();
await dialog().waitFor({ state: "detached" });
await only(
  "UPDATE child_of_long SET note = 'x' WHERE id IN (SELECT id FROM (SELECT id FROM child_of_long LIMIT 3) q);",
);
await look("preview-unseen");
await page.keyboard.press("Escape");
await page.locator("[role=tab]").filter({ hasText: "Schema" }).click();
await page.keyboard.press("Control+2");
await wait(400);
await page.locator("[role=radiogroup] label").filter({ hasText: "Structure" }).click();
await look("structure");
await button("Relationship diagram").click();
await wait(1500);
await look("diagram");
for (const [key, name] of [
  ["Control+k", "palette"],
  ["F1", "shortcuts"],
  ["Control+,", "settings"],
]) {
  await page.keyboard.press(key);
  await dialog().waitFor();
  await look(name);
  await page.keyboard.press("Escape");
  await wait(200);
}
// Windows contrast themes: only pictures, for a person to judge.
for (const colorScheme of ["dark", "light"]) {
  await page.emulateMedia({ colorScheme, forcedColors: "active" });
  await page.setViewportSize({ width: 1440, height: 900 });
  await wait(400);
  await page.screenshot({ path: resolve(out, `contrast-${colorScheme}.png`) });
  await page.keyboard.press("Control+,");
  await dialog().waitFor();
  await page.screenshot({ path: resolve(out, `contrast-settings-${colorScheme}.png`) });
  await page.keyboard.press("Escape");
}
console.log(bad ? `${bad} faults` : "Nothing is clipped or out of reach");
if (app.problems.length) console.log("console:", app.problems);
// Deleting the connection also takes its password out of Windows Credential Manager.
await page.evaluate(async () => {
  const call = window.__TAURI_INTERNALS__.invoke;
  for (const c of await call("connections")) await call("delete_connection", { id: c.id });
});
app.child.kill();
stopServing();
process.exit(0);
