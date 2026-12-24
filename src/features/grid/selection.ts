// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { create } from "zustand";
import { bounds, type Range } from "./geometry";

/** The selection of the grid on screen, shared with the inspector and the status bar. */
export const useSelection = create<{ result: string | null; range: Range | null }>(() => ({
  result: null,
  range: null,
}));

export function useSelectionText() {
  const range = useSelection((s) => s.range);
  if (!range) return "";
  const b = bounds(range);
  const [r, c] = [b.bottom - b.top + 1, b.right - b.left + 1];
  return r * c > 1 ? `${r.toLocaleString("en-US")} × ${c} selected` : "";
}
