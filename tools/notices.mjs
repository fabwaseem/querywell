// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

// Writes THIRD-PARTY.txt: the licence of every package that ends up in the app, with its text.
// Stops on a licence that may not be combined with AGPL-3.0. Usage: node tools/notices.mjs
import { execSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const run = (cmd, cwd = root) =>
  JSON.parse(
    execSync(cmd, { cwd, encoding: "utf8", maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "ignore"] }),
  );

const all = [];
const meta = run(
  "cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc",
  join(root, "src-tauri"),
);
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
const reached = new Set();
const queue = [meta.resolve.root];
while (queue.length) {
  const id = queue.pop();
  if (reached.has(id)) continue;
  reached.add(id);
  // Build and test packages are not part of the program.
  for (const d of nodes.get(id).deps) if (d.dep_kinds.some((k) => k.kind === null)) queue.push(d.pkg);
}
for (const p of meta.packages)
  if (reached.has(p.id) && p.id !== meta.resolve.root)
    all.push({
      name: p.name,
      version: p.version,
      licence: p.license ?? "",
      url: p.repository ?? "",
      dir: dirname(p.manifest_path),
      authors: p.authors,
    });

const npm = (dir) => {
  const p = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
  const author = typeof p.author === "string" ? p.author : p.author?.name;
  const url = typeof p.repository === "string" ? p.repository : p.repository?.url;
  all.push({
    name: p.name,
    version: p.version,
    licence: p.license ?? "",
    url: url ?? "",
    dir,
    authors: author ? [author] : [],
  });
};
for (const group of Object.values(run("pnpm licenses list --prod --json")))
  for (const p of group) for (const dir of p.paths) npm(dir);
// Its base styles are copied into the app's style sheet.
npm(join(root, "node_modules/tailwindcss"));

const allowed = new Set(
  "MIT,MIT-0,Apache-2.0,Apache-2.0 WITH LLVM-exception,BSD-2-Clause,BSD-3-Clause,ISC,0BSD,Zlib,Unicode-3.0,Unlicense,CC0-1.0,BSL-1.0,OFL-1.1,MPL-2.0,CDLA-Permissive-2.0,bzip2-1.0.6,Python-2.0".split(
    ",",
  ),
);
const fits = (s) =>
  s
    .replaceAll("/", " OR ")
    .replace(/[()]/g, " ")
    .split(/\s+AND\s+/)
    .every((part) => part.split(/\s+OR\s+/).some((l) => allowed.has(l.trim())));

all.sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
const seen = new Set();
const texts = new Map();
const bad = [];
const bare = [];
for (const p of all) {
  const id = `${p.name} ${p.version}`;
  if (seen.has(id)) continue;
  seen.add(id);
  if (!fits(p.licence)) bad.push(`${id}: ${p.licence || "no licence named"}`);
  const files = existsSync(p.dir)
    ? readdirSync(p.dir, { withFileTypes: true }).filter(
        (f) => f.isFile() && /^(licen[cs]e|copying|notice|copyright|unlicense)/i.test(f.name),
      )
    : [];
  if (!files.length) bare.push(p);
  for (const f of files) {
    const text = readFileSync(join(p.dir, f.name), "utf8").replaceAll("\r\n", "\n").trim();
    texts.set(text, [...(texts.get(text) ?? []), id]);
  }
}
texts.set(readFileSync(join(root, "tools/licences/webview2-loader.txt"), "utf8").trim(), [
  "Microsoft Edge WebView2 loader",
]);
const rule = "=".repeat(78);
const line = (p) => `${p.name} ${p.version}  ${p.licence}  ${p.url.replace(/^git\+/, "")}`;
const out = [
  "Querywell contains the open-source software listed here. Thank you to everyone who made it.",
  "Each package stays under its own licence. The source of each one is at the address beside it.",
  "",
  "SQLite is included too. Its authors have placed it in the public domain: https://sqlite.org/copyright.html",
  "The Rust standard library is included under MIT or Apache-2.0: https://github.com/rust-lang/rust",
  "",
  ...[...new Map(all.map((p) => [line(p), 1])).keys()],
  "",
  "These packages name a licence but ship no text of it. The same licences are printed further down;",
  "for these packages, the copyright belongs to the people named here.",
  ...bare.map((p) =>
    `${p.name} ${p.version}  ${p.licence}  ${p.authors.join(", ").replace(/\s*<[^>]*>?/g, "")}`.trim(),
  ),
];
for (const [text, ids] of texts) out.push("", rule, ids.join(", "), rule, "", text);
if (bad.length) {
  console.error(`Not allowed, or unknown:\n${bad.join("\n")}`);
  process.exit(1);
}
writeFileSync(join(root, "THIRD-PARTY.txt"), `${out.join("\n")}\n`);
console.log(`${seen.size} packages, ${texts.size} licence texts, ${bare.length} without a text`);
