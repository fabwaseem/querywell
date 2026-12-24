// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import type { Column, WireCell } from "@/lib/ipc";

export const ROW = 24;
export const HEAD = 30;
/** Chromium stops laying out boxes near 33 million pixels, so taller grids are scaled. */
const MAX_HEIGHT = 16_000_000;

export interface Pos {
  row: number;
  col: number;
}
export interface Range {
  anchor: Pos;
  focus: Pos;
}

export function scrollHeight(rows: number) {
  return Math.min(rows * ROW, MAX_HEIGHT);
}

/** The first visible row, with the fraction of it that is scrolled away. */
export function rowAt(scrollTop: number, rows: number, view: number) {
  const full = rows * ROW;
  if (full <= MAX_HEIGHT) return scrollTop / ROW;
  const share = Math.min(1, scrollTop / (MAX_HEIGHT - view));
  return (share * (full - view)) / ROW;
}

export function scrollFor(row: number, rows: number, view: number) {
  const full = rows * ROW;
  if (full <= MAX_HEIGHT) return row * ROW;
  return ((row * ROW) / (full - view)) * (MAX_HEIGHT - view);
}

/** Scroll position that brings a row into view, or null when it already is. */
export function reveal(row: number, scrollTop: number, rows: number, view: number) {
  const first = rowAt(scrollTop, rows, view);
  const fit = view / ROW;
  if (row < first) return scrollFor(row, rows, view);
  if (row + 1 > first + fit) return scrollFor(row + 1 - fit, rows, view);
  return null;
}

export function bounds(r: Range) {
  return {
    top: Math.min(r.anchor.row, r.focus.row),
    bottom: Math.max(r.anchor.row, r.focus.row),
    left: Math.min(r.anchor.col, r.focus.col),
    right: Math.max(r.anchor.col, r.focus.col),
  };
}

export const cellText = (c: WireCell | undefined) => (c == null ? "" : typeof c === "string" ? c : c.v);

/** Starting widths from the header and a sample of rows. Commit Mono is 7.5 px a character. */
export function guessWidths(columns: Column[], rows: WireCell[][]) {
  return columns.map((c, i) => {
    let chars = 4;
    for (const r of rows) chars = Math.max(chars, cellText(r[i]).slice(0, 60).length);
    const head = c.name.length * 6.6 + c.typeName.length * 5.6 + 44;
    return Math.round(Math.min(340, Math.max(64, head, chars * 7.55 + 20)));
  });
}

export function move(
  p: Pos,
  key: string,
  ctrl: boolean,
  rows: number,
  cols: number,
  page: number,
): Pos | null {
  const last = { row: Math.max(0, rows - 1), col: Math.max(0, cols - 1) };
  const to = (row: number, col: number) => ({
    row: Math.min(last.row, Math.max(0, row)),
    col: Math.min(last.col, Math.max(0, col)),
  });
  switch (key) {
    case "ArrowUp":
      return to(ctrl ? 0 : p.row - 1, p.col);
    case "ArrowDown":
      return to(ctrl ? last.row : p.row + 1, p.col);
    case "ArrowLeft":
      return to(p.row, ctrl ? 0 : p.col - 1);
    case "ArrowRight":
      return to(p.row, ctrl ? last.col : p.col + 1);
    case "PageUp":
      return to(p.row - page, p.col);
    case "PageDown":
      return to(p.row + page, p.col);
    case "Home":
      return to(ctrl ? 0 : p.row, 0);
    case "End":
      return to(ctrl ? last.row : p.row, last.col);
    default:
      return null;
  }
}
