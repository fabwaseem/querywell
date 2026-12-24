// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

/** Number of single-letter changes between two words, where a swap of neighbours counts as one. */
function distance(a: string, b: string): number {
  let older: number[] = [];
  let last = Array.from({ length: b.length + 1 }, (_, i) => i);
  for (let i = 1; i <= a.length; i++) {
    const row = [i];
    for (let j = 1; j <= b.length; j++) {
      const same = a[i - 1] === b[j - 1];
      let n = Math.min((last[j] ?? 0) + 1, (row[j - 1] ?? 0) + 1, (last[j - 1] ?? 0) + (same ? 0 : 1));
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1])
        n = Math.min(n, (older[j - 2] ?? 0) + 1);
      row.push(n);
    }
    older = last;
    last = row;
  }
  return last[b.length] ?? 0;
}

/** Names from the schema that a mistyped word probably meant, best first. */
export function nearest(word: string, names: Iterable<string>): string[] {
  const w = word.toLowerCase();
  const hits = new Map<string, number>();
  for (const name of names) {
    const n = name.toLowerCase();
    if (n === w) return [];
    if (w.length < 3) continue;
    const limit = Math.max(1, Math.floor(w.length / 3));
    if (Math.abs(n.length - w.length) <= limit) {
      const d = distance(w, n);
      if (d <= limit) hits.set(name, d);
    }
    // The right name with an extra or missing part, such as name for customer_name.
    if (!hits.has(name) && n.length > 3 && w.split("_").includes(n)) hits.set(name, limit + 1);
  }
  return [...hits]
    .sort((a, b) => a[1] - b[1] || a[0].localeCompare(b[0]))
    .slice(0, 3)
    .map(([n]) => n);
}
