// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { Tooltip } from "@base-ui/react/tooltip";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect } from "react";
import { ErrorNotice, Splitter } from "@/components/ui";
import { boot, connColor, flush } from "@/lib/actions";
import { ipc } from "@/lib/ipc";
import { get, setPrefs, show, useFront, useProfile, useStore } from "@/lib/store";
import { keys } from "@/lib/system";
import { Welcome } from "../connections/Welcome";
import { DiagramTab } from "../diagram/DiagramTab";
import { Dialogs } from "../dialogs";
import { QueryTab } from "../editor/QueryTab";
import { countChanges } from "../table/edits";
import { TableTab } from "../table/TableTab";
import { Sidebar } from "./Sidebar";
import { Spine } from "./Spine";
import { StatusBar } from "./StatusBar";
import { useShortcuts } from "./shortcuts";
import { TabStrip } from "./TabStrip";
import { TitleBar } from "./TitleBar";
import { Toasts } from "./Toasts";

let started = false;

export function App() {
  const ready = useStore((s) => s.boot !== null);
  const bootError = useStore((s) => s.bootError);
  const theme = useStore((s) =>
    s.prefs.theme === "system" ? (s.systemDark ? "dark" : "light") : s.prefs.theme,
  );
  const editorSize = useStore((s) => s.prefs.editorSize);
  const zoom = useStore((s) => s.prefs.zoom);
  const active = useStore((s) => s.active);
  const profile = useProfile(active);
  useShortcuts();

  useEffect(() => {
    if (started) return;
    started = true;
    void boot().then(() => getCurrentWindow().show());
    const mq = matchMedia("(prefers-color-scheme: dark)");
    mq.addEventListener("change", () => useStore.setState({ systemDark: mq.matches }));
    void getCurrentWindow().onCloseRequested((e) => {
      flush();
      const runs = Object.values(get().runs);
      const edits = runs.reduce((n, r) => n + (r ? countChanges(r.staged.now) : 0), 0);
      if (!edits && !runs.some((r) => r?.inTransaction)) return;
      e.preventDefault();
      show({
        type: "confirm",
        title: "Close Querywell?",
        body: edits
          ? "Staged changes have not been saved and will be lost."
          : "An open transaction will be rolled back.",
        action: "Discard and close",
        danger: true,
        go: () => void getCurrentWindow().destroy(),
      });
    });
  }, []);
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    document.documentElement.style.setProperty("--editor-size", `${editorSize}px`);
  }, [theme, editorSize]);
  useEffect(() => {
    void ipc.setZoom(zoom).catch(() => {});
  }, [zoom]);

  return (
    <Tooltip.Provider delay={450} closeDelay={0}>
      <div className="flex h-full" style={connColor(profile)}>
        <Spine />
        <div className="flex min-w-0 flex-1 flex-col">
          <TitleBar />
          {bootError ? (
            <div className="grid flex-1 place-items-center bg-surface p-8">
              <div className="w-[480px]">
                <ErrorNotice error={bootError} />
              </div>
            </div>
          ) : !ready ? (
            <div className="flex-1 bg-surface" />
          ) : active ? (
            <Workbench />
          ) : (
            <Welcome />
          )}
        </div>
      </div>
      <Toasts />
      <Dialogs />
    </Tooltip.Provider>
  );
}

function Workbench() {
  const open = useStore((s) => s.prefs.sidebarOpen);
  const width = useStore((s) => s.prefs.sidebar);
  const tab = useFront();
  return (
    <>
      <div className="flex min-h-0 flex-1 bg-surface">
        {open && (
          <>
            <Sidebar style={{ width }} />
            <Splitter
              axis="x"
              label="Sidebar width"
              onMove={(d) => setPrefs({ sidebar: Math.min(560, Math.max(180, get().prefs.sidebar + d)) })}
            />
          </>
        )}
        <main className="flex min-w-0 flex-1 flex-col">
          <TabStrip />
          {!tab ? (
            <NoTab />
          ) : tab.kind === "query" ? (
            <QueryTab key={tab.id} tab={tab} />
          ) : tab.kind === "table" ? (
            <TableTab key={tab.id} tab={tab} />
          ) : (
            <DiagramTab key={tab.id} tab={tab} />
          )}
        </main>
      </div>
      <StatusBar />
    </>
  );
}

function NoTab() {
  return (
    <div className="grid flex-1 place-items-center border-t bg-sheet text-muted">
      <dl className="grid grid-cols-[auto_auto] items-center gap-x-6 gap-y-2">
        {(
          [
            ["New query", "Ctrl+T"],
            ["Find a table or command", "Ctrl+K"],
            ["All shortcuts", "F1"],
          ] as const
        ).map(([l, k]) => (
          <div key={k} className="contents">
            <dt>{l}</dt>
            <dd className="font-mono text-12 text-faint">{keys(k)}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}
