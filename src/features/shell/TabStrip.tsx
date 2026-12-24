// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconFileCode, IconPlus, IconSitemap, IconTable, IconX } from "@tabler/icons-react";
import { useEffect, useRef } from "react";
import { ContextMenu, cx, IconButton, Spinner } from "@/components/ui";
import { closeTab, focusTab, newQuery, openTable } from "@/lib/actions";
import { set, show, type Tab, useStore } from "@/lib/store";
import { saveTab } from "../editor/registry";
import { countChanges } from "../table/edits";

export function TabStrip() {
  const active = useStore((s) => s.active);
  const tabs = useStore((s) => s.tabs);
  const front = useStore((s) => (s.active ? s.front[s.active] : undefined));
  const mine = tabs.filter((t) => t.connection === active);
  return (
    <div className="flex h-8 shrink-0 items-stretch border-b bg-ground">
      <div role="tablist" aria-label="Tabs" className="flex min-w-0 overflow-x-auto [scrollbar-width:none]">
        {mine.map((t) => (
          <TabButton key={t.id} tab={t} on={t.id === front} all={mine} />
        ))}
      </div>
      <IconButton label="New query" keys="Ctrl+T" className="m-0.5" onClick={() => newQuery()}>
        <IconPlus size={15} />
      </IconButton>
    </div>
  );
}

const icons = { query: IconFileCode, table: IconTable, diagram: IconSitemap };

function TabButton({ tab, on, all }: { tab: Tab; on: boolean; all: Tab[] }) {
  const running = useStore((s) => s.runs[tab.id]?.running ?? false);
  const dirty = useStore((s) =>
    countChanges(s.runs[tab.id]?.staged.now ?? { updated: {}, inserted: [], deleted: {}, nextId: 0 }),
  );
  const Icon = icons[tab.kind];
  const el = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (on) el.current?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [on]);
  const move = (by: number) =>
    set((s) => {
      const list = [...s.tabs];
      const i = list.findIndex((t) => t.id === tab.id);
      const other = all[all.findIndex((t) => t.id === tab.id) + by];
      if (!other) return {};
      const j = list.findIndex((t) => t.id === other.id);
      const [a, b] = [list[i], list[j]];
      if (a && b) [list[i], list[j]] = [b, a];
      return { tabs: list };
    });
  return (
    <ContextMenu
      items={() => [
        tab.kind === "query" && { label: "Save query…", keys: "Ctrl+S", onSelect: () => saveTab(tab) },
        tab.kind === "table" && {
          label: "Structure",
          onSelect: () => openTable(tab.connection, tab.schema ?? "", tab.table ?? "", "structure"),
        },
        { label: "Move left", disabled: all[0]?.id === tab.id, onSelect: () => move(-1) },
        { label: "Move right", disabled: all.at(-1)?.id === tab.id, onSelect: () => move(1) },
        null,
        { label: "Close", keys: "Ctrl+W", onSelect: () => closeTab(tab.id) },
        {
          label: "Close others",
          disabled: all.length < 2,
          onSelect: () => {
            for (const t of all) if (t.id !== tab.id) closeTab(t.id);
          },
        },
      ]}
    >
      <div
        ref={el}
        className={cx(
          "group relative flex h-full max-w-56 min-w-24 items-center border-r pr-1",
          on ? "bg-surface text-ink" : "text-muted hover:bg-surface hover:text-ink",
        )}
      >
        {on && <span aria-hidden className="absolute inset-x-0 top-0 h-[2px] bg-conn" />}
        <button
          type="button"
          role="tab"
          aria-selected={on}
          title={tab.schema ? `${tab.schema}.${tab.table}` : tab.title}
          className="flex h-full min-w-0 flex-1 items-center gap-1.5 pl-2.5"
          onMouseDown={(e) => {
            if (e.button === 0) focusTab(tab);
            if (e.button === 1) {
              e.preventDefault();
              closeTab(tab.id);
            }
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter" || e.key === " ") focusTab(tab);
            else if (e.key === "Delete") closeTab(tab.id);
          }}
          onDoubleClick={() =>
            tab.kind === "query" &&
            show({
              type: "save",
              tab: tab.id,
              item: {
                id: tab.savedId ?? "",
                name: tab.title,
                body: tab.text ?? "",
                kind: "query",
                trigger: "",
                updatedAt: 0,
              },
            })
          }
        >
          {running ? <Spinner /> : <Icon size={14} className="shrink-0 text-faint" />}
          <span className="truncate">{tab.title}</span>
          {dirty > 0 && (
            <span className="shrink-0 text-11 text-warn" title={`${dirty} staged`}>
              ● {dirty}
            </span>
          )}
        </button>
        <button
          type="button"
          // For the mouse only. Delete on the tab and Ctrl+W do the same.
          aria-hidden
          title="Close"
          tabIndex={-1}
          className={cx(
            "grid size-5 place-items-center text-faint hover:bg-line hover:text-ink",
            !on && "opacity-0 group-hover:opacity-100",
          )}
          onClick={() => closeTab(tab.id)}
        >
          <IconX size={13} />
        </button>
      </div>
    </ContextMenu>
  );
}
