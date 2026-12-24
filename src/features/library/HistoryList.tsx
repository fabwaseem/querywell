// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconTrash } from "@tabler/icons-react";
import { useInfiniteQuery } from "@tanstack/react-query";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useDeferredValue, useEffect, useRef, useState } from "react";
import { ContextMenu, cx, IconButton } from "@/components/ui";
import { client, copyText, newQuery, report, titleFor } from "@/lib/actions";
import { duration, oneLine, plural, when } from "@/lib/format";
import { ipc } from "@/lib/ipc";
import { get, show } from "@/lib/store";
import { insertText } from "../editor/registry";

const stopped = (error: string) => error.startsWith("You cancelled");

export function HistoryList() {
  const [search, setSearch] = useState("");
  const term = useDeferredValue(search);
  const q = useInfiniteQuery({
    queryKey: ["history", term],
    queryFn: ({ pageParam }) => ipc.history(term, pageParam),
    initialPageParam: null as number | null,
    getNextPageParam: (last) => (last.length === 100 ? (last.at(-1)?.id ?? null) : null),
    placeholderData: (old) => old,
  });
  const items = q.data?.pages.flat() ?? [];
  const box = useRef<HTMLDivElement>(null);
  const rows = useVirtualizer({
    count: items.length,
    getScrollElement: () => box.current,
    estimateSize: () => 42,
    overscan: 8,
  });
  const lastSeen = rows.getVirtualItems().at(-1)?.index ?? 0;
  const { hasNextPage, isFetching, fetchNextPage } = q;
  useEffect(() => {
    if (hasNextPage && !isFetching && lastSeen > items.length - 20) void fetchNextPage();
  }, [hasNextPage, isFetching, fetchNextPage, lastSeen, items.length]);
  const clear = async (id: number | null) => {
    try {
      await ipc.clearHistory(id);
      await client.invalidateQueries({ queryKey: ["history"] });
    } catch (e) {
      report(e);
    }
  };
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex shrink-0 gap-1 border-b p-1.5">
        <input
          aria-label="Search history"
          placeholder="Search history"
          className="field"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        <IconButton
          label="Clear history"
          disabled={!items.length}
          onClick={() =>
            show({
              type: "confirm",
              title: "Clear the whole history?",
              body: "Every statement you ran, on every connection, is removed from this computer. Saved queries stay.",
              action: "Clear history",
              danger: true,
              go: () => void clear(null),
            })
          }
        >
          <IconTrash size={15} />
        </IconButton>
      </div>
      <div ref={box} className="min-h-0 flex-1 overflow-auto">
        {!items.length && !q.isPending && (
          <p className="p-3 text-muted">{search ? "Nothing matches." : "Statements you run appear here."}</p>
        )}
        <div style={{ height: rows.getTotalSize(), position: "relative" }}>
          {rows.getVirtualItems().map((v) => {
            const h = items[v.index];
            if (!h) return null;
            const text = oneLine(h.sql);
            return (
              <ContextMenu
                key={h.id}
                className="absolute inset-x-0"
                style={{ top: v.start, height: 42 }}
                items={() => [
                  {
                    label: "Open in a new query",
                    onSelect: () => newQuery(get().active, h.sql, titleFor(h.sql)),
                  },
                  { label: "Insert into query", onSelect: () => insertText(h.sql) },
                  { label: "Copy", onSelect: () => void copyText(h.sql) },
                  null,
                  { label: "Remove from history", danger: true, onSelect: () => void clear(h.id) },
                ]}
              >
                <button
                  type="button"
                  title={h.error ? `${h.error}\n\n${h.sql.slice(0, 800)}` : h.sql.slice(0, 1000)}
                  className="block h-full w-full border-b px-3 text-left hover:bg-hover"
                  onClick={() => newQuery(get().active, h.sql, titleFor(h.sql))}
                >
                  <span className="block truncate font-mono text-12">{text}</span>
                  <span className="flex gap-2 text-11 text-faint">
                    <span>{when(h.ranAt)}</span>
                    <span className="truncate">{h.connectionName}</span>
                    <span className={cx("ml-auto shrink-0", h.error && !stopped(h.error) && "text-danger")}>
                      {h.error
                        ? stopped(h.error)
                          ? "Cancelled"
                          : "Failed"
                        : `${h.rows === null ? "" : `${plural(h.rows, "row")}, `}${duration(h.durationMs)}`}
                    </span>
                  </span>
                </button>
              </ContextMenu>
            );
          })}
        </div>
      </div>
    </div>
  );
}
