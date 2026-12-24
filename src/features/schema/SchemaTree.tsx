// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import {
  IconChevronDown,
  IconChevronRight,
  IconDatabaseImport,
  IconEye,
  IconKey,
  IconRefresh,
  IconSitemap,
  IconTable,
} from "@tabler/icons-react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useMemo, useRef, useState } from "react";
import { ContextMenu, cx, ErrorNotice, IconButton, type Item, Spinner } from "@/components/ui";
import { copyText, dialectOf, newQuery, openDiagram, openTable, refreshCatalog, report } from "@/lib/actions";
import { estimate, ident } from "@/lib/format";
import { toError } from "@/lib/ipc";
import { useCatalog } from "@/lib/queries";
import { profileOf, show } from "@/lib/store";
import { insertText } from "../editor/registry";
import { flatten, type Node } from "./flatten";

/** Remembers which branches are open for as long as the app runs. */
const memory = new Map<string, Set<string>>();

export function SchemaTree({ connection }: { connection: string }) {
  const { data, error, isPending } = useCatalog(connection);
  const [filter, setFilter] = useState("");
  const [open, setOpen] = useState(() => memory.get(connection) ?? new Set<string>());
  const [at, setAt] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const nodes = useMemo(() => (data ? flatten(data, open, filter) : []), [data, open, filter]);
  const rows = useVirtualizer({
    count: nodes.length,
    getScrollElement: () => box.current,
    estimateSize: () => 24,
    overscan: 12,
  });
  const d = dialectOf(connection);

  const toggle = (id: string) => {
    const next = new Set(open);
    if (!next.delete(id)) next.add(id);
    memory.set(connection, next);
    setOpen(next);
  };
  const refresh = async () => {
    setRefreshing(true);
    try {
      await refreshCatalog(connection);
    } catch (e) {
      report(e);
    }
    setRefreshing(false);
  };
  const isOpen = (n: Node) =>
    n.type === "schema"
      ? open.has(n.id) !== (n.schema === data?.defaultSchema)
      : n.type === "table" && open.has(n.id);
  const activate = (n: Node) => {
    if (n.type === "schema") toggle(n.id);
    else if (n.type === "table") openTable(connection, n.schema, n.table.name);
    else insertText(ident(n.column.name, d));
  };
  const name = (schema: string, table: string) =>
    schema === data?.defaultSchema ? ident(table, d) : `${ident(schema, d)}.${ident(table, d)}`;

  const current = nodes.findIndex((n) => n.id === at);
  const menu = (): Item[] => {
    const n = nodes[nodes.findIndex((x) => x.id === at)];
    const readOnly = profileOf(connection)?.readOnly;
    if (!n || n.type === "schema")
      return [
        {
          label: "Relationship diagram",
          icon: <IconSitemap size={14} />,
          onSelect: () => openDiagram(connection, n?.schema),
        },
        { label: "Refresh", icon: <IconRefresh size={14} />, onSelect: () => void refresh() },
      ];
    if (n.type === "column")
      return [
        { label: "Insert into query", onSelect: () => activate(n) },
        { label: "Copy name", onSelect: () => void copyText(n.column.name) },
      ];
    const full = name(n.schema, n.table.name);
    const cols = n.table.columns.map((c) => ident(c.name, d));
    const required = n.table.columns.filter((c) => !c.generated);
    return [
      { label: "Open", icon: <IconTable size={14} />, onSelect: () => activate(n) },
      { label: "Structure", onSelect: () => openTable(connection, n.schema, n.table.name, "structure") },
      {
        label: "New query",
        items: [
          {
            label: "SELECT",
            onSelect: () =>
              newQuery(connection, `SELECT\n  ${cols.join(",\n  ")}\nFROM\n  ${full};\n`, n.table.name),
          },
          {
            label: "INSERT",
            onSelect: () =>
              newQuery(
                connection,
                `INSERT INTO ${full} (${required.map((c) => ident(c.name, d)).join(", ")})\nVALUES (${required.map((c) => `/* ${c.typeName || c.name} */`).join(", ")});\n`,
                n.table.name,
              ),
          },
          {
            label: "UPDATE",
            onSelect: () => {
              const pk = n.table.columns
                .filter((c) => c.pk > 0)
                .map((c) => `${ident(c.name, d)} = /* ${c.typeName} */`);
              const first = required.find((c) => !c.pk);
              newQuery(
                connection,
                `UPDATE ${full}\nSET ${ident(first?.name ?? "column", d)} = /* value */\nWHERE ${pk.join(" AND ") || "/* condition */"};\n`,
                n.table.name,
              );
            },
          },
        ],
      },
      { label: "Copy name", onSelect: () => void copyText(full) },
      null,
      {
        label: "Export…",
        onSelect: () => show({ type: "export", connection, tables: [[n.schema, n.table.name]] }),
      },
      n.table.kind === "table" && {
        label: "Import into this table…",
        disabled: readOnly,
        onSelect: () => show({ type: "import", connection, target: [n.schema, n.table.name] }),
      },
    ];
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex shrink-0 items-center gap-0.5 border-b p-1.5">
        <input
          data-schema-filter
          aria-label="Filter the schema"
          placeholder="Filter tables and columns"
          className="field"
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") setFilter("");
            if (e.key === "ArrowDown" || e.key === "Enter") {
              const first = nodes.find((n) => n.type === "table") ?? nodes[0];
              if (first) {
                setAt(first.id);
                if (e.key === "Enter") activate(first);
                else box.current?.focus();
              }
              e.preventDefault();
            }
          }}
        />
        <IconButton label="Relationship diagram" onClick={() => openDiagram(connection)}>
          <IconSitemap size={15} />
        </IconButton>
        <IconButton
          label="Import a file"
          disabled={profileOf(connection)?.readOnly}
          onClick={() => show({ type: "import", connection })}
        >
          <IconDatabaseImport size={15} />
        </IconButton>
        <IconButton label="Refresh the schema" onClick={() => void refresh()}>
          {refreshing ? <Spinner size={15} /> : <IconRefresh size={15} />}
        </IconButton>
      </div>
      {error ? (
        <div className="p-2">
          <ErrorNotice
            error={toError(error)}
            action={
              <button type="button" className="btn" onClick={() => void refresh()}>
                Try again
              </button>
            }
          />
        </div>
      ) : isPending ? (
        <div className="flex items-center gap-2 p-3 text-muted">
          <Spinner /> Reading the schema
        </div>
      ) : !nodes.length ? (
        <p className="p-3 text-muted">
          {filter
            ? "No table or column matches."
            : "This database has no tables yet. Create one with SQL, or import a file."}
        </p>
      ) : (
        <ContextMenu items={menu} className="min-h-0 flex-1">
          <div
            ref={box}
            role="tree"
            aria-label="Schema"
            tabIndex={0}
            className="tree h-full overflow-auto py-1"
            aria-activedescendant={
              rows.getVirtualItems().some((v) => v.index === current) ? `node-${at}` : undefined
            }
            onKeyDown={(e) => {
              const n = nodes[current];
              const go = (i: number) => {
                const next = nodes[Math.max(0, Math.min(nodes.length - 1, i))];
                if (!next) return;
                setAt(next.id);
                rows.scrollToIndex(nodes.indexOf(next));
              };
              if (e.key === "ArrowDown") go(current + 1);
              else if (e.key === "ArrowUp") go(current - 1);
              else if (e.key === "Home") go(0);
              else if (e.key === "End") go(nodes.length - 1);
              else if (e.key === "Enter" && n) activate(n);
              else if (e.key === "ArrowRight" && n && n.type !== "column")
                isOpen(n) ? go(current + 1) : toggle(n.id);
              else if (e.key === "ArrowLeft" && n) {
                if (n.type !== "column" && isOpen(n)) toggle(n.id);
                else for (let i = current - 1; i >= 0; i--) if (nodes[i]?.type !== n.type) return go(i);
              } else return;
              e.preventDefault();
            }}
          >
            <div style={{ height: rows.getTotalSize(), position: "relative" }}>
              {rows.getVirtualItems().map((v) => {
                const n = nodes[v.index];
                if (!n) return null;
                const expanded = isOpen(n) || (n.type === "schema" && filter !== "");
                return (
                  // biome-ignore lint/a11y/useKeyWithClickEvents: the tree handles keys
                  // biome-ignore lint/a11y/useFocusableInteractive: focus stays on the tree
                  <div
                    key={n.id}
                    id={`node-${n.id}`}
                    role="treeitem"
                    aria-level={n.type === "schema" ? 1 : n.type === "table" ? 2 : 3}
                    aria-expanded={n.type === "column" ? undefined : expanded}
                    aria-selected={n.id === at}
                    className="tree-row absolute left-0"
                    style={{
                      top: v.start,
                      paddingLeft: n.type === "schema" ? 6 : n.type === "table" ? 8 : 30,
                    }}
                    onMouseDown={() => setAt(n.id)}
                    onClick={(e) => {
                      if ((e.target as HTMLElement).closest("[data-toggle]")) return;
                      if (n.type === "schema") toggle(n.id);
                    }}
                    onDoubleClick={() => n.type !== "schema" && activate(n)}
                  >
                    {n.type !== "column" && (
                      <button
                        type="button"
                        data-toggle
                        tabIndex={-1}
                        aria-label={expanded ? "Collapse" : "Expand"}
                        className="grid size-4 shrink-0 place-items-center text-faint hover:text-ink"
                        onClick={() => toggle(n.id)}
                      >
                        {expanded ? <IconChevronDown size={13} /> : <IconChevronRight size={13} />}
                      </button>
                    )}
                    <Label node={n} />
                  </div>
                );
              })}
            </div>
          </div>
        </ContextMenu>
      )}
    </div>
  );
}

function Label({ node: n }: { node: Node }) {
  if (n.type === "schema")
    return (
      <>
        <span className="truncate font-semibold">{n.schema}</span>
        <span className="ml-auto text-11 text-faint">{n.count}</span>
      </>
    );
  if (n.type === "table") {
    const Icon = n.table.kind === "table" ? IconTable : IconEye;
    return (
      <>
        <Icon
          size={14}
          className="shrink-0 text-faint"
          aria-label={n.table.kind === "table" ? "Table" : "View"}
        />
        <span className="truncate">{n.table.name}</span>
        <span className="ml-auto pl-2 font-mono text-11 text-faint">{estimate(n.table.rows)}</span>
      </>
    );
  }
  return (
    <span
      className="flex min-w-0 flex-1 items-center gap-1.5 text-12"
      title={n.ref ? `References ${n.ref}` : undefined}
    >
      <span className="grid w-3 shrink-0 place-items-center">
        {n.column.pk > 0 ? (
          <IconKey size={12} className="text-muted" aria-label="Primary key" />
        ) : n.ref ? (
          <IconChevronRight size={12} className="text-muted" aria-label="Foreign key" />
        ) : null}
      </span>
      <span className={cx("truncate", !n.column.nullable && "text-ink", n.column.nullable && "text-muted")}>
        {n.column.name}
      </span>
      <span className="ml-auto truncate pl-2 font-mono text-11 text-faint">{n.column.typeName}</span>
    </span>
  );
}
