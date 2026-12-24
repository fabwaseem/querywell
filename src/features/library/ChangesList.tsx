// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconArrowBackUp, IconTrash } from "@tabler/icons-react";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Button, ContextMenu, cx, IconButton } from "@/components/ui";
import { client, copyText, report, trySampleChange } from "@/lib/actions";
import { plural, when } from "@/lib/format";
import { ipc, type SavedChange } from "@/lib/ipc";
import { show, useStore } from "@/lib/store";

const verbs = { UPDATE: "Updated", DELETE: "Deleted", EDIT: "Edited", UNDO: "Put back" };

/** Saved changes that can still be taken back, for the connection in front. */
export function ChangesList({ connection }: { connection: string }) {
  const [search, setSearch] = useState("");
  const { data, isPending } = useQuery({ queryKey: ["changes"], queryFn: ipc.changes });
  const boot = useStore((s) => s.boot);
  const sample = useStore((s) => s.profiles.some((p) => p.id === connection && p.sample));
  const term = search.trim().toLowerCase();
  const mine = (data ?? []).filter((c) => c.connectionId === connection);
  const items = mine.filter((c) => !term || `${c.table} ${c.sql}`.toLowerCase().includes(term));
  const forget = async (id: number | null) => {
    try {
      await ipc.forgetChanges(id);
      await client.invalidateQueries({ queryKey: ["changes"] });
    } catch (e) {
      report(e);
    }
  };
  const undo = (change: SavedChange) => show({ type: "undo", change });
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex shrink-0 gap-1 border-b p-1.5">
        <input
          aria-label="Search changes"
          placeholder="Search by table or value"
          className="field"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        <IconButton
          label="Forget all changes"
          disabled={!data?.length}
          onClick={() =>
            show({
              type: "confirm",
              title: "Forget all saved changes?",
              body: "The old rows kept on this computer are deleted, on every connection. The databases are not touched, and these changes can no longer be undone.",
              action: "Forget them",
              danger: true,
              go: () => void forget(null),
            })
          }
        >
          <IconTrash size={15} />
        </IconButton>
      </div>
      <div className="min-h-0 flex-1 overflow-auto">
        {!items.length && !isPending && (
          <p className="p-3 text-muted">
            {term
              ? "Nothing matches."
              : boot?.undoDays === 0
                ? "Keeping old rows is turned off. You can turn it on in Settings, Your data."
                : "Rows you change appear here, so you can put them back."}
          </p>
        )}
        {!mine.length && !isPending && !term && sample && (
          <Button className="mx-3" onClick={() => void trySampleChange()}>
            Try a change on the sample
          </Button>
        )}
        <ul>
          {items.map((c) => (
            <li key={c.id} className="relative border-b">
              <ContextMenu
                items={() => [
                  { label: "Undo", disabled: c.undoneAt !== null, onSelect: () => undo(c) },
                  { label: "Copy the SQL", onSelect: () => void copyText(c.sql) },
                  null,
                  { label: "Forget this change", danger: true, onSelect: () => void forget(c.id) },
                ]}
              >
                <div className="flex items-center gap-2 py-1.5 pr-1.5 pl-3" title={c.sql.slice(0, 1000)}>
                  <div className={cx("min-w-0 flex-1", c.undoneAt !== null && "text-muted")}>
                    <div className="truncate">
                      {verbs[c.verb]} {plural(c.rows, "row")}
                      {c.linked > 0 && ` and ${c.linked} linked`}
                    </div>
                    <div className="flex gap-2 text-11 text-faint">
                      <span className="shrink-0">{when(c.ranAt)}</span>
                      <span className="truncate font-mono">{c.table}</span>
                    </div>
                  </div>
                  {c.undoneAt === null ? (
                    <Button
                      aria-label={`Undo ${verbs[c.verb].toLowerCase()} ${c.table}`}
                      onClick={() => undo(c)}
                    >
                      <IconArrowBackUp size={14} /> Undo
                    </Button>
                  ) : (
                    <span className="px-2 text-12 text-faint">Undone</span>
                  )}
                </div>
              </ContextMenu>
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}
