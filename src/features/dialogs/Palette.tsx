// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import {
  IconColumns3,
  IconCommand,
  IconDatabase,
  IconEye,
  IconFileCode,
  IconTable,
} from "@tabler/icons-react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { type ReactNode, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { cx, Dialog } from "@/components/ui";
import {
  closeTab,
  connect,
  disconnect,
  newQuery,
  openDiagram,
  openSample,
  openSqlite,
  openTable,
  refreshCatalog,
  report,
} from "@/lib/actions";
import { engineName } from "@/lib/format";
import { useCatalog, useSaved } from "@/lib/queries";
import { dismiss, focusSaved, get, setPrefs, show, useStore } from "@/lib/store";
import { keys } from "@/lib/system";
import { score } from "./match";

interface Entry {
  id: string;
  label: string;
  note?: string;
  icon: ReactNode;
  keys?: string;
  go: () => void;
}

export function Palette() {
  const active = useStore((s) => s.active);
  const profiles = useStore((s) => s.profiles);
  const { data: catalog } = useCatalog(active);
  const { data: saved } = useSaved();
  const [text, setText] = useState("");
  const query = useDeferredValue(text.trim().toLowerCase());
  const [at, setAt] = useState(0);
  const box = useRef<HTMLDivElement>(null);

  const entries = useMemo(() => {
    const out: Entry[] = [];
    const cmd = (label: string, go: () => void, keys?: string) =>
      out.push({ id: `c:${label}`, label, icon: <IconCommand size={14} />, keys, go });
    if (active) {
      for (const s of catalog?.schemas ?? [])
        for (const t of s.tables)
          out.push({
            id: `t:${s.name}.${t.name}`,
            label: t.name,
            note: (catalog?.schemas.length ?? 0) > 1 ? s.name : t.kind === "table" ? "" : "view",
            icon: t.kind === "table" ? <IconTable size={14} /> : <IconEye size={14} />,
            go: () => openTable(active, s.name, t.name),
          });
      for (const q of saved ?? [])
        if (q.kind === "query")
          out.push({
            id: `q:${q.id}`,
            label: q.name,
            note: "saved query",
            icon: <IconFileCode size={14} />,
            go: () => void (focusSaved(q.id) || newQuery(active, q.body, q.name, q.id)),
          });
      cmd("New query", () => newQuery(), "Ctrl+T");
      cmd("Relationship diagram", () => openDiagram(active));
      cmd("Refresh the schema", () => void refreshCatalog(active).catch(report));
      if (!profiles.find((p) => p.id === active)?.readOnly)
        cmd("Import a file…", () => show({ type: "import", connection: active }));
      const all =
        catalog?.schemas.flatMap((s) =>
          s.tables.filter((t) => t.kind === "table").map((t) => [s.name, t.name] as [string, string]),
        ) ?? [];
      if (all.length)
        cmd("Export tables…", () =>
          show({ type: "export", connection: active, tables: [all[0] as [string, string]] }),
        );
      const front = get().front[active];
      if (front) cmd("Close tab", () => closeTab(front), "Ctrl+W");
      cmd("Disconnect", () => disconnect(active));
      cmd("Show history", () => setPrefs({ sidebarOpen: true, sidebarView: "history" }));
      cmd("Undo a saved change", () => setPrefs({ sidebarOpen: true, sidebarView: "changes" }));
      cmd("Show saved queries", () => setPrefs({ sidebarOpen: true, sidebarView: "saved" }));
      cmd("Show or hide the sidebar", () => setPrefs({ sidebarOpen: !get().prefs.sidebarOpen }), "Ctrl+B");
      cmd(
        "Show or hide the value panel",
        () => setPrefs({ inspectorOpen: !get().prefs.inspectorOpen }),
        "Ctrl+I",
      );
    }
    for (const p of profiles)
      if (p.id !== active)
        out.push({
          id: `p:${p.id}`,
          label: p.name,
          note: engineName[p.engine],
          icon: <IconDatabase size={14} />,
          go: () => void connect(p.id),
        });
    cmd("New connection…", () => show({ type: "connection", profile: null }), "Ctrl+Shift+N");
    cmd("Open a SQLite file…", () => void openSqlite());
    if (!profiles.some((p) => p.sample)) cmd("Try the sample database", () => void openSample());
    cmd("Use the light theme", () => setPrefs({ theme: "light" }));
    cmd("Use the dark theme", () => setPrefs({ theme: "dark" }));
    cmd("Settings", () => show({ type: "settings", section: "appearance" }), "Ctrl+,");
    cmd("Keyboard shortcuts", () => show({ type: "shortcuts" }), "F1");
    return out;
  }, [active, profiles, catalog, saved]);

  const found = useMemo(() => {
    // Before typing, commands come first: tables are already listed in the sidebar.
    if (!query) return [...entries.filter((e) => e.id[0] !== "t"), ...entries.filter((e) => e.id[0] === "t")];
    const hits = entries.flatMap((e) => {
      const n = score(e.label, query) ?? (e.note ? score(`${e.note}.${e.label}`, query) : null);
      return n === null ? [] : [{ e, n }];
    });
    // Columns only show up when asked for, below everything else.
    if (active && query.length > 1)
      for (const s of catalog?.schemas ?? [])
        for (const t of s.tables)
          for (const c of t.columns)
            if (hits.length < 400 && c.name.toLowerCase().includes(query))
              hits.push({
                n: 10,
                e: {
                  id: `x:${s.name}.${t.name}.${c.name}`,
                  label: c.name,
                  note: `in ${t.name}`,
                  icon: <IconColumns3 size={14} />,
                  go: () => openTable(active, s.name, t.name, "structure"),
                },
              });
    return hits.sort((a, b) => b.n - a.n).map((h) => h.e);
  }, [entries, query, catalog, active]);

  const rows = useVirtualizer({
    count: found.length,
    getScrollElement: () => box.current,
    estimateSize: () => 28,
    overscan: 10,
    initialRect: { width: 600, height: 364 },
  });
  const pick = (e: Entry | undefined) => {
    if (!e) return;
    dismiss();
    e.go();
  };
  // The list follows typing a moment later, so a quick Enter waits for the one that matches.
  const late = text.trim().toLowerCase() !== query;
  const waiting = useRef(false);
  useEffect(() => {
    if (late || !waiting.current) return;
    waiting.current = false;
    pick(found[0]);
  });
  const go = (i: number) => {
    const n = Math.max(0, Math.min(found.length - 1, i));
    setAt(n);
    rows.scrollToIndex(n);
  };
  return (
    <Dialog title="Find a table or command" width={600} height={420} plain>
      <input
        data-autofocus
        role="combobox"
        aria-expanded
        aria-controls="palette"
        aria-activedescendant={found[at] ? `palette-${at}` : undefined}
        aria-label="Find a table or command"
        placeholder="Find a table, column, saved query or command"
        className="h-11 shrink-0 border-b bg-transparent px-4 text-15 outline-none!"
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          setAt(0);
          box.current?.scrollTo(0, 0);
        }}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown") go(at + 1);
          else if (e.key === "ArrowUp") go(at - 1);
          else if (e.key === "PageDown") go(at + 12);
          else if (e.key === "PageUp") go(at - 12);
          else if (e.key === "Enter" && late) waiting.current = true;
          else if (e.key === "Enter") pick(found[at]);
          else return;
          e.preventDefault();
        }}
      />
      <div
        ref={box}
        id="palette"
        role="listbox"
        aria-label="Matches"
        className="min-h-0 flex-1 overflow-auto p-1"
      >
        {!found.length && <p className="p-3 text-muted">Nothing matches.</p>}
        <div style={{ height: rows.getTotalSize(), position: "relative" }}>
          {rows.getVirtualItems().map((v) => {
            const e = found[v.index];
            if (!e) return null;
            return (
              // biome-ignore lint/a11y/useKeyWithClickEvents: the input handles keys
              // biome-ignore lint/a11y/useFocusableInteractive: focus stays in the input
              <div
                key={e.id}
                id={`palette-${v.index}`}
                role="option"
                aria-selected={v.index === at}
                className={cx(
                  "absolute inset-x-0 flex h-7 items-center gap-2 px-3",
                  v.index === at && "bg-[var(--select)]",
                )}
                style={{ top: v.start }}
                onMouseMove={() => v.index !== at && setAt(v.index)}
                onClick={() => pick(e)}
              >
                <span className="text-faint">{e.icon}</span>
                <span className="truncate">{e.label}</span>
                {e.note && <span className="truncate text-12 text-faint">{e.note}</span>}
                {e.keys && <span className="kbd">{keys(e.keys)}</span>}
              </div>
            );
          })}
        </div>
      </div>
    </Dialog>
  );
}
