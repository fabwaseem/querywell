// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import type { CSSProperties } from "react";
import { cx } from "@/components/ui";
import { setPrefs, useStore } from "@/lib/store";
import { ChangesList } from "../library/ChangesList";
import { HistoryList } from "../library/HistoryList";
import { SavedList } from "../library/SavedList";
import { SchemaTree } from "../schema/SchemaTree";

const views = [
  ["schema", "Schema"],
  ["saved", "Saved"],
  ["history", "History"],
  ["changes", "Changes"],
] as const;

export function Sidebar({ style }: { style: CSSProperties }) {
  const view = useStore((s) => s.prefs.sidebarView);
  const active = useStore((s) => s.active);
  return (
    <aside className="flex min-w-0 shrink-0 flex-col" style={style} aria-label="Sidebar">
      <div role="tablist" aria-label="Sidebar views" className="flex h-8 shrink-0 border-b bg-ground">
        {views.map(([v, label]) => (
          <button
            key={v}
            type="button"
            role="tab"
            aria-selected={view === v}
            onClick={() => setPrefs({ sidebarView: v })}
            className={cx(
              "relative flex-1",
              view === v ? "bg-surface font-semibold text-ink" : "text-muted hover:text-ink",
            )}
          >
            {label}
          </button>
        ))}
      </div>
      {active &&
        (view === "schema" ? (
          <SchemaTree key={active} connection={active} />
        ) : view === "saved" ? (
          <SavedList />
        ) : view === "changes" ? (
          <ChangesList connection={active} />
        ) : (
          <HistoryList />
        ))}
    </aside>
  );
}
