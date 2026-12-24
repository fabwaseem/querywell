// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { useEffect } from "react";
import { countChanges } from "@/features/table/edits";
import { cancelRun, closeTab, focusTab, newQuery, stepTab } from "@/lib/actions";
import { get, runOf, set, setPrefs, show } from "@/lib/store";

export const zooms = [90, 100, 110, 125, 150];
function step(by: 1 | -1) {
  const { zoom } = get().prefs;
  const next = by > 0 ? zooms.find((z) => z > zoom) : zooms.findLast((z) => z < zoom);
  if (next) setPrefs({ zoom: next });
}

/** Shown in the shortcuts sheet. Editor and grid keys are handled where they belong. */
export const sheet: [string, [string, string][]][] = [
  [
    "Anywhere",
    [
      ["Find a table or command", "Ctrl+K"],
      ["New query", "Ctrl+T"],
      ["New connection", "Ctrl+Shift+N"],
      ["Close tab", "Ctrl+W"],
      ["Next or previous tab", "Ctrl+Tab"],
      ["Go to tab 1 to 9", "Ctrl+1…9"],
      ["Switch connection", "Alt+1…9"],
      ["Show or hide the sidebar", "Ctrl+B"],
      ["Find in the schema", "Ctrl+P"],
      ["Show or hide the value panel", "Ctrl+I"],
      ["Refresh the table", "F5"],
      ["Larger, smaller, or normal size", "Ctrl+Plus, −, 0"],
      ["Settings", "Ctrl+,"],
      ["This list", "F1"],
    ],
  ],
  [
    "Editor",
    [
      ["Run the statement, or the selection", "Ctrl+Enter"],
      ["Run everything", "Ctrl+Shift+Enter"],
      ["Cancel", "Esc"],
      ["Format", "Ctrl+Shift+F"],
      ["Explain (PostgreSQL)", "Ctrl+E"],
      ["Save query", "Ctrl+S"],
      ["Complete", "Ctrl+Space"],
      ["Select the next match", "Ctrl+D"],
      ["Add a cursor", "Alt+Click"],
      ["Add a cursor above or below", "Ctrl+Alt+↑ ↓"],
      ["Comment lines", "Ctrl+/"],
      ["Find and replace", "Ctrl+F"],
    ],
  ],
  [
    "Rows",
    [
      ["Move, or extend the selection", "Arrows, Shift"],
      ["First or last row", "Ctrl+↑ ↓"],
      ["Select rows or columns", "Shift+Space, Ctrl+Space"],
      ["Copy", "Ctrl+C"],
      ["Show the whole value", "Space"],
      ["Edit the cell", "Enter or type"],
      ["Filter", "Ctrl+F"],
      ["Set to NULL", "Ctrl+Backspace"],
      ["Delete rows", "Ctrl+Delete"],
      ["Add a row", "Ctrl+Insert"],
      ["Undo or redo a staged change", "Ctrl+Z, Ctrl+Y"],
      ["Review and save changes", "Ctrl+S"],
    ],
  ],
];

export function useShortcuts() {
  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      const s = get();
      const ctrl = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();
      // Size keys work everywhere, dialogs included.
      const size =
        ctrl && !e.altKey && (key === "=" || key === "+" ? 1 : key === "-" || key === "_" ? -1 : 0);
      if (size || (ctrl && !e.altKey && !e.shiftKey && key === "0")) {
        if (size) step(size);
        else setPrefs({ zoom: 100 });
        e.preventDefault();
        return;
      }
      if (s.dialogs.length) return;
      const mine = s.tabs.filter((t) => t.connection === s.active);
      const front = mine.find((t) => t.id === (s.active ? s.front[s.active] : ""));
      const digit = /^Digit([1-9])$/.exec(e.code)?.[1];
      let used = true;
      if (key === "escape" && front && s.runs[front.id]?.running) cancelRun(front.id);
      else if (ctrl && key === "k") show({ type: "palette" });
      else if (ctrl && key === "t") newQuery();
      else if (ctrl && e.shiftKey && key === "n") show({ type: "connection", profile: null });
      else if (ctrl && key === "w") front && closeTab(front.id);
      else if (ctrl && key === "tab") stepTab(e.shiftKey ? -1 : 1);
      else if (ctrl && !e.shiftKey && !e.altKey && digit) {
        const t = mine[Number(digit) - 1];
        if (t) focusTab(t);
      } else if (e.altKey && !ctrl && digit) {
        const o = s.open[Number(digit) - 1];
        if (o) set({ active: o.id });
      } else if (ctrl && key === "b") setPrefs({ sidebarOpen: !s.prefs.sidebarOpen });
      else if (ctrl && key === "i") setPrefs({ inspectorOpen: !s.prefs.inspectorOpen });
      else if (ctrl && key === "p") {
        setPrefs({ sidebarOpen: true, sidebarView: "schema" });
        setTimeout(() => document.querySelector<HTMLElement>("[data-schema-filter]")?.focus());
      } else if (ctrl && key === ",") show({ type: "settings", section: "appearance" });
      else if (ctrl && key === "s" && front?.kind === "table") {
        // Leaving the field first stages what is being typed.
        (document.activeElement as HTMLElement | null)?.blur();
        if (countChanges(runOf(front.id).staged.now)) show({ type: "review", tab: front.id });
      } else if (key === "f1") show({ type: "shortcuts" });
      else if (key === "f5" || (ctrl && key === "r")) {
        if (front?.kind === "table") document.dispatchEvent(new CustomEvent("querywell:refresh"));
      } else if (
        ctrl &&
        (key === "f" || key === "g" || key === "j") &&
        !(e.target as HTMLElement).closest(".cm-editor")
      ) {
        // Also keeps the browser's own find bar away.
        if (key === "f") document.dispatchEvent(new CustomEvent("querywell:filter"));
      } else used = false;
      if (used) {
        e.preventDefault();
        e.stopPropagation();
      }
    };
    // The page has its own menus, so the browser's one only appears in text fields.
    const menu = (e: MouseEvent) => {
      if (!(e.target as HTMLElement).closest("input, textarea, .selectable, .cm-content")) e.preventDefault();
    };
    window.addEventListener("keydown", on, true);
    window.addEventListener("contextmenu", menu);
    return () => {
      window.removeEventListener("keydown", on, true);
      window.removeEventListener("contextmenu", menu);
    };
  }, []);
}
