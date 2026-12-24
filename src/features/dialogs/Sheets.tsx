// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconArrowNarrowRight } from "@tabler/icons-react";
import { cx } from "@/components/ui";
import { count, plural } from "@/lib/format";
import type { Sheet } from "@/lib/ipc";

function Value({ v, old }: { v: string | null; old?: boolean }) {
  return (
    <span
      className={cx(
        "inline-block max-w-64 truncate align-bottom",
        (old || v === null) && "text-muted",
        old && "line-through",
      )}
      title={v !== null && v.length > 30 ? v : undefined}
    >
      {v === null ? <em>NULL</em> : v === "" ? <em className="text-muted">(empty text)</em> : v}
    </span>
  );
}

const Becomes = () => (
  <IconArrowNarrowRight size={14} role="img" aria-label="becomes" className="inline shrink-0 text-faint" />
);

const kinds = { update: "Updated", insert: "Added", delete: "Deleted" };

/** Changed rows, one table after another. The counts cover every row, not only those listed. */
export function Sheets({ sheets, className }: { sheets: Sheet[]; className?: string }) {
  return (
    <section
      aria-label="Rows"
      tabIndex={0}
      className={cx("min-h-0 overflow-auto border bg-sheet", className)}
    >
      {sheets.map((s) => {
        const total = s.updated + s.inserted + s.deleted;
        const mixed = [s.updated, s.inserted, s.deleted].filter(Boolean).length > 1;
        return (
          <div key={s.table} className="border-b last:border-b-0">
            <h3 className="sticky left-0 flex w-fit items-baseline gap-2 px-3 pt-2.5 pb-1.5">
              <span className="font-semibold">{s.table}</span>
              {s.updated > 0 && <span className="text-warn">{plural(s.updated, "row")} updated</span>}
              {s.deleted > 0 && <span className="text-danger">{plural(s.deleted, "row")} deleted</span>}
              {s.inserted > 0 && <span className="text-good">{plural(s.inserted, "row")} added</span>}
            </h3>
            {s.moves.length > 0 && (
              <dl className="sticky left-0 grid w-fit max-w-full grid-cols-[auto_1fr] gap-x-4 gap-y-1 px-3 pb-3 font-mono text-12">
                {s.moves.map((m) => (
                  <div key={m.column} className="contents">
                    <dt className="text-muted">{m.column}</dt>
                    <dd className="flex flex-wrap gap-x-6 gap-y-1">
                      {m.top.map(([a, b, n]) => (
                        <span key={`${a}\0${b}\0${a === null}${b === null}`} className="whitespace-nowrap">
                          <b className="mr-2 font-semibold tabular-nums">{count(n)}×</b>
                          <Value v={a} /> <Becomes /> <Value v={b} />
                        </span>
                      ))}
                      {m.other > 0 && <span className="text-muted">{count(m.other)} other</span>}
                    </dd>
                  </div>
                ))}
              </dl>
            )}
            <table className="min-w-full border-collapse font-mono text-12">
              <thead>
                <tr className="border-y text-left text-muted">
                  {mixed && <th className="px-3 py-1 font-normal">Change</th>}
                  {s.key.map((k) => (
                    <th key={k} className="px-3 py-1 font-normal">
                      {k}
                    </th>
                  ))}
                  {s.columns.map((c) => (
                    <th key={c} className="px-3 py-1 font-normal">
                      {c}
                    </th>
                  ))}
                  {s.moreColumns > 0 && (
                    <th className="px-3 py-1 font-sans font-normal whitespace-nowrap">
                      {plural(s.moreColumns, "more column")}
                    </th>
                  )}
                  <th className="w-full" aria-hidden />
                </tr>
              </thead>
              <tbody>
                {s.rows.map((r) => (
                  <tr key={`${r.kind}\0${r.key.join("\0")}`} className="border-b last:border-b-0">
                    {mixed && (
                      <td
                        className={cx(
                          "px-3 py-1 font-sans font-semibold",
                          r.kind === "delete"
                            ? "text-danger"
                            : r.kind === "insert"
                              ? "text-good"
                              : "text-warn",
                        )}
                      >
                        {kinds[r.kind]}
                      </td>
                    )}
                    {r.key.map((k, i) => (
                      <td key={s.key[i]} className="px-3 py-1 whitespace-nowrap">
                        {k}
                      </td>
                    ))}
                    {r.cells.map((c, i) => (
                      <td key={s.columns[i]} className="selectable px-3 py-1 whitespace-nowrap">
                        {c && r.kind !== "insert" && <Value v={c[0]} old={r.kind === "update"} />}
                        {c && r.kind === "update" && (
                          <>
                            {" "}
                            <Becomes />{" "}
                          </>
                        )}
                        {c && r.kind !== "delete" && <Value v={c[1]} />}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
            {total > s.rows.length && (
              <p className="sticky left-0 w-fit px-3 py-2 text-muted">
                And {plural(total - s.rows.length, "more row")}.
                {s.moves.length > 0 && " The counts above cover all of them."}
              </p>
            )}
          </div>
        );
      })}
    </section>
  );
}
