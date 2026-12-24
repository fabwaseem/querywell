// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconDatabase, IconLock, IconSettings } from "@tabler/icons-react";
import { ContextMenu, cx, Tip } from "@/components/ui";
import { connColor, disconnect, newQuery, openDiagram, refreshCatalog, report } from "@/lib/actions";
import { engineName } from "@/lib/format";
import { set, show, useStore } from "@/lib/store";

/** The signature element: one coloured segment for each open connection. */
export function Spine() {
  const open = useStore((s) => s.open);
  const active = useStore((s) => s.active);
  const profiles = useStore((s) => s.profiles);
  return (
    <nav aria-label="Open connections" className="flex w-[30px] shrink-0 flex-col bg-ground">
      <div
        data-tauri-drag-region={open.length ? undefined : true}
        className="flex min-h-0 flex-1 flex-col gap-px overflow-hidden"
      >
        {open.map((o) => {
          const p = profiles.find((x) => x.id === o.id);
          if (!p) return null;
          const on = o.id === active;
          const prod = p.environment === "production";
          return (
            <ContextMenu
              key={o.id}
              className={cx("min-h-16", on ? "flex-[3]" : "flex-1")}
              items={() => [
                { label: "New query", onSelect: () => newQuery(o.id) },
                { label: "Relationship diagram", onSelect: () => openDiagram(o.id) },
                { label: "Refresh schema", onSelect: () => void refreshCatalog(o.id).catch(report) },
                null,
                { label: "Edit connection…", onSelect: () => show({ type: "connection", profile: p }) },
                { label: "Disconnect", onSelect: () => disconnect(o.id) },
              ]}
            >
              <Tip
                label={`${p.name}, ${engineName[p.engine]} ${prod ? ", production" : ""}${p.readOnly ? ", read-only" : ""}`}
              >
                <button
                  type="button"
                  aria-current={on}
                  style={connColor(p)}
                  onClick={() => set({ active: o.id })}
                  className={cx(
                    "relative flex h-full w-full flex-row-reverse items-center justify-end gap-2 overflow-hidden px-3 text-12 transition-[background-color,color] duration-180 [writing-mode:vertical-rl]",
                    on
                      ? "bg-conn font-bold text-[var(--on-conn)]"
                      : "bg-surface text-muted hover:bg-hover hover:text-ink",
                    on && prod && "hatch",
                  )}
                >
                  {!on && (
                    <span
                      aria-hidden
                      className={cx("absolute top-0 bottom-0 left-0 w-[4px] bg-conn", prod && "hatch")}
                    />
                  )}
                  <span className="min-h-0 flex-1 truncate text-right [transform:rotate(180deg)]">
                    {p.name}
                  </span>{" "}
                  {prod && (
                    <span
                      className={cx(
                        "shrink-0 text-11 font-bold tracking-wider [transform:rotate(180deg)]",
                        !on && "text-conn",
                      )}
                    >
                      PROD
                    </span>
                  )}
                  {p.readOnly && (
                    <>
                      {" "}
                      <IconLock size={13} role="img" aria-label="read-only" className="shrink-0" />
                    </>
                  )}
                </button>
              </Tip>
            </ContextMenu>
          );
        })}
      </div>
      <Tip label="Connections">
        <button
          type="button"
          aria-label="Connections"
          className="grid h-8 place-items-center text-muted hover:bg-hover hover:text-ink"
          onClick={() => set({ active: null })}
        >
          <IconDatabase size={16} />
        </button>
      </Tip>
      <Tip label="Settings" keys="Ctrl+,">
        <button
          type="button"
          aria-label="Settings"
          className="grid h-8 place-items-center text-muted hover:bg-hover hover:text-ink"
          onClick={() => show({ type: "settings", section: "appearance" })}
        >
          <IconSettings size={16} />
        </button>
      </Tip>
    </nav>
  );
}
