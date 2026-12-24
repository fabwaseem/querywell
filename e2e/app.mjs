// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

// Starts the debug build with its own empty data folder and drives it over the debugging port.
// Nothing here touches the PC's mouse, keyboard or clipboard, or the app's normal data.
import { spawn } from "node:child_process";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { chromium } from "@playwright/test";

export const root = resolve(import.meta.dirname, "..");
export const dir = resolve(root, ".fixtures/e2e");
/** Drives the shipped build. Tests that pick a file are left out, because it would open a real dialog. */
export const release = process.argv.includes("--release");
const [VITE, CDP] = [1434, 9334];
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const up = (url) =>
  fetch(url).then(
    () => true,
    () => false,
  );

let vite;
export async function serve() {
  if (await up(`http://localhost:${VITE}`)) return;
  vite = spawn(process.execPath, ["node_modules/vite/bin/vite.js"], { cwd: root, stdio: "ignore" });
  while (!(await up(`http://localhost:${VITE}`))) await wait(200);
}
export const stopServing = () => vite?.kill();

export async function launch({ fresh = true, folder = "data" } = {}) {
  if (await up(`http://127.0.0.1:${CDP}/json/version`))
    throw new Error("Querywell is already running with port 9334. Close it first.");
  if (fresh) rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  const started = performance.now();
  const child = spawn(
    resolve(
      process.env.CARGO_TARGET_DIR ?? resolve(root, "src-tauri/target"),
      `${release ? "release" : "debug"}/querywell.exe`,
    ),
    {
      env: {
        ...process.env,
        QUERYWELL_DATA_DIR: resolve(dir, folder),
        QUERYWELL_TEST_PICK: resolve(dir, "pick.txt"),
        WEBVIEW2_USER_DATA_FOLDER: resolve(dir, "webview"),
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${CDP}`,
      },
      stdio: "ignore",
    },
  );
  let browser;
  let page;
  for (let i = 0; !page; i++) {
    if (i > 150) throw new Error("The app did not open.");
    await wait(200);
    browser ??= await chromium.connectOverCDP(`http://127.0.0.1:${CDP}`).catch(() => undefined);
    page = browser
      ?.contexts()[0]
      ?.pages()
      .find((p) => p.url().includes(release ? "tauri.localhost" : `:${VITE}`));
  }
  page.setDefaultTimeout(8000);
  const problems = [];
  page.on("console", (m) => m.type() === "error" && problems.push(m.text()));
  page.on("pageerror", (e) => problems.push(String(e)));
  await page.getByRole("button", { name: "Settings" }).first().waitFor({ timeout: 60_000 });
  // Copies land here instead of on the PC's clipboard.
  const stub = () =>
    Object.defineProperty(navigator.clipboard, "writeText", {
      configurable: true,
      value: async (t) => {
        window.__copied = t;
      },
    });
  await page.evaluate(stub);
  return {
    child,
    page,
    problems,
    openedIn: Math.round(performance.now() - started),
    async close() {
      const gone = new Promise((r) => child.once("exit", r));
      await page.getByRole("button", { name: "Close", exact: true }).first().click();
      await Promise.race([gone, wait(8000)]);
      if (child.exitCode === null) {
        child.kill();
        throw new Error("The window did not close by itself.");
      }
      await browser.close().catch(() => {});
      await wait(500);
    },
  };
}
/** The next file the app asks for. Only debug builds read this. */
export const pick = (path) => writeFileSync(resolve(dir, "pick.txt"), path);
