// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

/** Higher is better, and null is no match. Letters must appear in order. */
export function score(text: string, query: string): number | null {
  const t = text.toLowerCase();
  const at = t.indexOf(query);
  if (at === 0) return 100 - t.length / 100;
  if (at > 0) return (/[\s_.]/.test(t[at - 1] ?? "") ? 80 : 60) - t.length / 100;
  let i = 0;
  let gaps = 0;
  for (const c of query) {
    const n = t.indexOf(c, i);
    if (n < 0) return null;
    gaps += n - i;
    i = n + 1;
  }
  return 30 - gaps;
}
