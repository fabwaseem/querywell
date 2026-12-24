// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconFileCode, IconPlus, IconTemplate } from "@tabler/icons-react";
import { useState } from "react";
import { Button, ContextMenu, DropMenu, type Item } from "@/components/ui";
import { client, newQuery, report } from "@/lib/actions";
import { oneLine } from "@/lib/format";
import { ipc, type Saved } from "@/lib/ipc";
import { useSaved } from "@/lib/queries";
import { focusSaved, get, show, toast } from "@/lib/store";
import { keys } from "@/lib/system";
import { insertSnippet } from "../editor/registry";

const blank = (kind: Saved["kind"]): Saved => ({
  id: "",
  name: "",
  body: "",
  kind,
  trigger: "",
  updatedAt: 0,
});

export function SavedList() {
  const { data = [] } = useSaved();
  const [filter, setFilter] = useState("");
  const f = filter.toLowerCase();
  const found = data.filter((s) => `${s.name} ${s.trigger} ${s.body}`.toLowerCase().includes(f));
  const use = (s: Saved) => {
    if (s.kind === "snippet") return insertSnippet(s.body);
    if (!focusSaved(s.id)) newQuery(get().active, s.body, s.name, s.id);
  };
  const remove = async (s: Saved) => {
    try {
      await ipc.deleteSaved(s.id);
      await client.invalidateQueries({ queryKey: ["saved"] });
      toast(`Deleted ${s.name}`, {
        action: {
          label: "Undo",
          go: () =>
            void ipc.putSaved(s).then(() => client.invalidateQueries({ queryKey: ["saved"] }), report),
        },
      });
    } catch (e) {
      report(e);
    }
  };
  const group = (kind: Saved["kind"], title: string) => {
    const items = found.filter((s) => s.kind === kind);
    if (!items.length) return null;
    return (
      <section className="py-1">
        <h2 className="px-3 py-1 text-12 font-medium text-faint">{title}</h2>
        {items.map((s) => (
          <ContextMenu
            key={s.id}
            items={(): Item[] => [
              { label: s.kind === "query" ? "Open" : "Insert into query", onSelect: () => use(s) },
              { label: "Edit…", onSelect: () => show({ type: "save", item: s }) },
              null,
              { label: "Delete", danger: true, onSelect: () => void remove(s) },
            ]}
          >
            <button
              type="button"
              className="block w-full px-3 py-1 text-left hover:bg-hover"
              onClick={() => use(s)}
            >
              <span className="flex items-center gap-1.5">
                {s.kind === "query" ? (
                  <IconFileCode size={14} className="text-faint" />
                ) : (
                  <IconTemplate size={14} className="text-faint" />
                )}
                <span className="truncate">{s.name}</span>
                {s.trigger && <span className="kbd">{s.trigger}</span>}
              </span>
              <span className="block truncate pl-5 font-mono text-11 text-faint">{oneLine(s.body)}</span>
            </button>
          </ContextMenu>
        ))}
      </section>
    );
  };
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex shrink-0 gap-1 border-b p-1.5">
        <input
          aria-label="Filter saved queries"
          placeholder="Filter saved"
          className="field"
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
        />
        <DropMenu
          align="end"
          trigger={
            <Button variant="plain" className="btn-icon" aria-label="New">
              <IconPlus size={15} />
            </Button>
          }
          items={[
            { label: "New saved query…", onSelect: () => show({ type: "save", item: blank("query") }) },
            { label: "New snippet…", onSelect: () => show({ type: "save", item: blank("snippet") }) },
          ]}
        />
      </div>
      <div className="min-h-0 flex-1 overflow-auto">
        {group("query", "Queries")}
        {group("snippet", "Snippets")}
        {!found.length && (
          <p className="p-3 text-muted">
            {data.length
              ? "Nothing matches."
              : `Save a query with ${keys("Ctrl+S")} to keep it here. Snippets are short pieces of SQL you insert by typing their trigger.`}
          </p>
        )}
      </div>
    </div>
  );
}
