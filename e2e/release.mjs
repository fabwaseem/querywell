// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

// Smoke test of the release build, which has the strict content security policy that development lacks.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { rmSync } from "node:fs";
import { resolve } from "node:path";
import { chromium } from "@playwright/test";

const root = resolve(import.meta.dirname, "..");
const dir = resolve(root, ".fixtures/release");
rmSync(dir, { recursive: true, force: true });
const child = spawn(
  resolve(process.env.CARGO_TARGET_DIR ?? resolve(root, "src-tauri/target"), "release/querywell.exe"),
  {
    stdio: "ignore",
    env: {
      ...process.env,
      QUERYWELL_DATA_DIR: resolve(dir, "data"),
      WEBVIEW2_USER_DATA_FOLDER: resolve(dir, "webview"),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9334",
    },
  },
);
try {
  let page;
  for (let i = 0; !page && i < 100; i++) {
    await new Promise((r) => setTimeout(r, 200));
    const browser = await chromium.connectOverCDP("http://127.0.0.1:9334").catch(() => null);
    page = browser
      ?.contexts()[0]
      ?.pages()
      .find((p) => p.url().includes("tauri.localhost"));
  }
  assert.ok(page, "the app did not open");
  page.setDefaultTimeout(8000);
  const problems = [];
  page.on("console", (m) => m.type() === "error" && problems.push(m.text()));
  page.on("pageerror", (e) => problems.push(String(e)));
  await page.reload();
  await page.getByRole("button", { name: "Try the sample database" }).click();
  await page.locator(".cm-content").waitFor();
  await page.keyboard.press("Control+Enter");
  await page.locator('[data-row="0"][data-col="0"]').waitFor();
  await page.keyboard.press("Control+Shift+F");
  await page.getByRole("button", { name: "Relationship diagram" }).click();
  await page.getByRole("button", { name: /^orders\b/ }).waitFor();
  await page.screenshot({ path: resolve(dir, "release.png") });
  // The main job, on almost as many rows as an undo can hold.
  const time = async (go) => {
    const start = Date.now();
    await go();
    return Date.now() - start;
  };
  const dialog = page.getByRole("dialog");
  const pane = page.getByRole("tab", { name: "Top customers" });
  await pane.click();
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+a");
  await page.keyboard.insertText("UPDATE order_items SET quantity = quantity + 1 WHERE order_id <= 2400;");
  await page.keyboard.press("Escape");
  const go = dialog.getByRole("button", { name: /^Update/ });
  const shown = await time(async () => {
    await page.keyboard.press("Control+Enter");
    await go.waitFor();
  });
  const rows = await go.innerText();
  const saved = await time(async () => {
    await go.click();
    await page.getByText(/^Updated .* rows in order_items/).waitFor();
  });
  await page.getByRole("button", { name: "Undo", exact: true }).last().click();
  const back = dialog.getByRole("button", { name: /^Put back \d/ });
  await back.waitFor();
  const undone = await time(async () => {
    await back.click();
    await dialog.waitFor({ state: "detached", timeout: 60_000 });
  });
  await page.getByText(/^Put back .* rows in order_items/).waitFor();
  console.log(`${rows}: shown in ${shown} ms, saved in ${saved} ms, undone in ${undone} ms`);
  const fonts = await page.evaluate(() =>
    [...document.fonts].filter((f) => f.status === "loaded").map((f) => f.family),
  );
  assert.ok(
    fonts.some((f) => /IBM Plex Sans/.test(f)) && fonts.some((f) => /Commit/.test(f)),
    `fonts loaded: ${fonts}`,
  );
  assert.deepEqual(problems, []);
  console.log("Release build works under the strict policy");
} finally {
  child.kill();
}
process.exit(0);
