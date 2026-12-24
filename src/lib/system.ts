// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

const agent = navigator.userAgent;
export const isMac = agent.includes("Macintosh");
export const isWindows = agent.includes("Windows");

/** Where passwords are kept, in the middle of a sentence. */
export const vault = isWindows
  ? "Windows Credential Manager"
  : isMac
    ? "the macOS Keychain"
    : "your system keyring";

/** A shortcut as this system writes it. Empty when its keyboards have no such key. */
export function keys(text: string) {
  if (!isMac) return text;
  if (text.includes("Insert")) return "";
  // macOS keeps Command+Tab and Command+Space for itself, and these two editor keys use Control.
  const control = /Ctrl\+(Tab|Space|Alt)/;
  return text
    .split(", ")
    .map((k) =>
      k
        .replace("Ctrl+", control.test(k) ? "⌃" : "⌘")
        .replace("Shift+", "⇧")
        .replace("Alt+", "⌥"),
    )
    .join(", ");
}
