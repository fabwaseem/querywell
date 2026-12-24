// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconCopy, IconKey } from "@tabler/icons-react";
import { Button, ErrorNotice, Spinner } from "@/components/ui";
import { copyText, dialectOf, openTable } from "@/lib/actions";
import { toError } from "@/lib/ipc";
import { findTable, useCatalog, useDetail } from "@/lib/queries";
import type { Tab } from "@/lib/store";
import { Code } from "../editor/Code";

export function Structure({ tab }: { tab: Tab }) {
  const [schema, name] = [tab.schema ?? "", tab.table ?? ""];
  const { data: catalog } = useCatalog(tab.connection);
  const detail = useDetail(tab.connection, schema, name);
  const table = findTable(catalog, schema, name);
  const links = catalog?.foreignKeys.filter((f) => f.refSchema === schema && f.refTable === name) ?? [];
  const d = detail.data;
  if (detail.error)
    return (
      <div className="p-3">
        <ErrorNotice
          error={toError(detail.error)}
          action={<Button onClick={() => void detail.refetch()}>Try again</Button>}
        />
      </div>
    );
  return (
    <div className="grid min-h-0 flex-1 grid-cols-[minmax(0,8fr)_minmax(0,5fr)]">
      <div className="min-h-0 overflow-auto border-r">
        <table className="plain-table">
          <thead>
            <tr>
              <th className="w-6" />
              <th>Column</th>
              <th>Type</th>
              <th>Null</th>
              <th>Default</th>
            </tr>
          </thead>
          <tbody>
            {table?.columns.map((c) => (
              <tr key={c.name}>
                <td className="pr-0! text-muted">
                  {c.pk > 0 && <IconKey size={13} aria-label="Primary key" />}
                </td>
                <td className="selectable max-w-[22ch] truncate" title={c.name}>
                  {c.name}
                </td>
                <td className="selectable text-[var(--type-date)]">{c.typeName}</td>
                <td className="font-ui! text-muted">{c.nullable ? "Yes" : "No"}</td>
                <td className="selectable text-muted">{c.identity ? "Numbered by the server" : c.default}</td>
              </tr>
            ))}
          </tbody>
        </table>
        {!d ? (
          <p className="flex items-center gap-2 p-3 text-muted">
            <Spinner /> Reading keys and indexes
          </p>
        ) : (
          <>
            {d.constraints.length > 0 && (
              <>
                <h2 className="px-3 pt-5 pb-1.5">Keys and checks</h2>
                <table className="plain-table border-t">
                  <tbody>
                    {d.constraints.map((c) => (
                      <tr key={c.kind + c.name}>
                        <td className="w-28 font-ui! text-muted">{c.kind}</td>
                        <td className="selectable py-1! break-words">{c.definition}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </>
            )}
            <h2 className="px-3 pt-5 pb-1.5">Indexes</h2>
            {d.indexes.length ? (
              <table className="plain-table border-t">
                <tbody>
                  {d.indexes.map((i) => (
                    <tr key={i.name}>
                      <td className="selectable max-w-[22ch] truncate" title={i.name}>
                        {i.name}
                      </td>
                      <td className="selectable">{i.columns.join(", ")}</td>
                      <td className="font-ui! text-muted">
                        {[i.primary ? "primary" : i.unique ? "unique" : "", i.note]
                          .filter(Boolean)
                          .join(", ")}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : (
              <p className="px-3 text-muted">No indexes.</p>
            )}
            {links.length > 0 && (
              <>
                <h2 className="px-3 pt-5 pb-1.5">Referenced by</h2>
                <ul className="px-1 pb-4">
                  {links.map((f) => (
                    <li key={f.schema + f.table + f.name}>
                      <button
                        type="button"
                        className="tree-row px-2 font-mono text-12"
                        onClick={() => openTable(tab.connection, f.schema, f.table, "structure")}
                      >
                        {f.table} ({f.columns.join(", ")})
                      </button>
                    </li>
                  ))}
                </ul>
              </>
            )}
          </>
        )}
      </div>
      <div className="flex min-h-0 flex-col">
        <div className="flex h-9 shrink-0 items-center gap-2 border-b pr-1 pl-3">
          <h2>DDL</h2>
          {d?.ddlRebuilt && <span className="truncate text-12 text-faint">Rebuilt from the catalogue</span>}
          <span className="flex-1" />
          <Button variant="plain" disabled={!d?.ddl} onClick={() => void copyText(d?.ddl ?? "")}>
            <IconCopy size={14} /> Copy
          </Button>
        </div>
        <div className="min-h-0 flex-1">{d && <Code text={d.ddl} dialect={dialectOf(tab.connection)} />}</div>
      </div>
    </div>
  );
}
