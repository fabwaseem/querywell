// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

// Checks that every hand-written source file names its licence and copyright holder.
// Usage: node tools/headers.mjs
import { readdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const skip = new Set(["node_modules", "target", "dist", "release", "gen"]);
const wanted = ["SPDX-License-Identifier: AGPL-3.0-only", "Copyright (C) 2026 Waseem Anjum"];
const missing = [];
const walk = (dir) => {
  for (const f of readdirSync(join(root, dir), { withFileTypes: true })) {
    const path = join(dir, f.name);
    if (f.isDirectory()) {
      if (!f.name.startsWith(".") && !skip.has(f.name)) walk(path);
    } else if (/\.(rs|tsx?|mjs|css|ps1)$/.test(f.name)) {
      const top = readFileSync(join(root, path), "utf8").slice(0, 300);
      if (!wanted.every((w) => top.includes(w))) missing.push(path);
    }
  }
};
walk(".");
if (missing.length) {
  console.error(`Without a licence header:\n${missing.join("\n")}`);
  process.exit(1);
}
console.log("Every source file has its licence header");
