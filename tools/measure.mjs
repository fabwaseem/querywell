// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

// Measures the release build with its own empty data folder: time from process start to the first
// painted content, and private memory after 6 idle seconds. Usage: node tools/measure.mjs
import { execFileSync, spawn } from "node:child_process";
import { rmSync } from "node:fs";
import { resolve } from "node:path";
import { chromium } from "@playwright/test";

const root = resolve(import.meta.dirname, "..");
const dir = resolve(root, ".fixtures/measure");
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
rmSync(dir, { recursive: true, force: true });
const memory = `$all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId; $ids = @(PID)
do { $n = $ids.Count; $ids += @($all | Where-Object { $_.ParentProcessId -in $ids -and $_.ProcessId -notin $ids } | ForEach-Object ProcessId) } while ($ids.Count -gt $n)
'{0:N0} MB in {1} processes' -f ((Get-Process -Id $ids | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB), $ids.Count`;

for (let run = 1; run <= 4; run++) {
  const started = Date.now();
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
  await wait(6000);
  let page;
  for (let i = 0; !page && i < 60; i++) {
    const browser = await chromium.connectOverCDP("http://127.0.0.1:9334").catch(() => null);
    page = browser
      ?.contexts()[0]
      ?.pages()
      .find((p) => p.url().includes("tauri.localhost"));
    if (!page) await wait(500);
  }
  const painted = await page.evaluate(() => {
    const paint = performance.getEntriesByName("first-contentful-paint")[0];
    return paint ? performance.timeOrigin + paint.startTime : 0;
  });
  const mb = execFileSync("pwsh", ["-NoProfile", "-Command", memory.replace("PID", String(child.pid))], {
    encoding: "utf8",
  });
  console.log(
    `run ${run}: first content after ${painted ? Math.round(painted - started) : "?"} ms, ${mb.trim()}`,
  );
  child.kill();
  await wait(1200);
}
process.exit(0);
