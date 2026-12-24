// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { useMemo, useState } from "react";
import { cx } from "@/components/ui";
import type { Plan as PlanData } from "@/lib/ipc";
import { rowsOf } from "./rows";

const num = new Intl.NumberFormat("en-US", { maximumFractionDigits: 0 });
const ms = (n: number | null) =>
  n === null ? "" : n < 10 ? n.toFixed(2) : n < 1000 ? n.toFixed(0) : `${(n / 1000).toFixed(2)} s`;

/** The plan as an indented tree, with each step's own share of the cost drawn as a bar. */
export function Plan({ plan }: { plan: PlanData }) {
  const rows = useMemo(() => rowsOf(plan.root), [plan]);
  const worst = useMemo(() => rows.reduce((a, b) => (b.node.share > a.node.share ? b : a)), [rows]);
  const [at, setAt] = useState(worst.id);
  const node = (rows[at] ?? worst).node;
  const grid = "grid grid-cols-[minmax(280px,1fr)_150px_110px_110px_90px] items-center";
  return (
    <div className="flex min-h-0 flex-1 bg-sheet">
      <div className="flex min-w-0 flex-1 flex-col overflow-auto">
        <div className={cx(grid, "sticky top-0 z-10 h-7 shrink-0 border-b bg-surface text-12 text-muted")}>
          <span className="pl-3">Step</span>
          <span>{plan.analyzed ? "Share of time" : "Share of cost"}</span>
          <span className="pr-3 text-right">Rows expected</span>
          <span className="pr-3 text-right">{plan.analyzed ? "Rows seen" : ""}</span>
          <span className="pr-3 text-right">{plan.analyzed ? "Time, ms" : "Cost"}</span>
        </div>
        <div
          role="listbox"
          aria-label="Query plan"
          tabIndex={0}
          aria-activedescendant={`plan-${at}`}
          className="tree flex-1"
          onKeyDown={(e) => {
            const by = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
            if (!by) return;
            e.preventDefault();
            setAt(Math.max(0, Math.min(rows.length - 1, at + by)));
          }}
        >
          {rows.map((r) => {
            const hot = r.node.share >= 0.4 ? "bg-danger" : r.node.share >= 0.15 ? "bg-warn" : "bg-strong";
            const off = r.node.misestimate !== null && r.node.misestimate >= 10;
            return (
              // biome-ignore lint/a11y/useKeyWithClickEvents: the list handles keys
              // biome-ignore lint/a11y/useFocusableInteractive: focus stays on the list
              <div
                key={r.id}
                id={`plan-${r.id}`}
                role="option"
                aria-selected={r.id === at}
                className={cx(grid, "h-8 border-b", r.id === at ? "bg-[var(--select)]" : "hover:bg-hover")}
                onClick={() => setAt(r.id)}
              >
                <span className="flex h-full min-w-0 items-center pl-3">
                  {r.rails.slice(1).map((on, i) => (
                    // biome-ignore lint/suspicious/noArrayIndexKey: levels are positions
                    <span key={i} className={cx("h-full w-4 shrink-0", on && "border-l border-strong")} />
                  ))}
                  {r.depth > 0 && (
                    <span className="relative h-full w-4 shrink-0">
                      <span
                        className={cx(
                          "absolute top-0 left-0 border-l border-strong",
                          r.last ? "h-1/2" : "h-full",
                        )}
                      />
                      <span className="absolute top-1/2 left-0 w-3 border-t border-strong" />
                    </span>
                  )}
                  <span className={cx("truncate font-semibold", r.node.neverRan && "text-faint")}>
                    {r.node.kind}
                  </span>
                  {r.node.target && (
                    <span className="truncate pl-2 font-mono text-12 text-muted">{r.node.target}</span>
                  )}
                </span>
                <span className="flex items-center gap-2 pr-3">
                  <span className="h-2 flex-1 bg-line">
                    <span
                      className={cx("block h-full", hot)}
                      style={{ width: `${Math.max(1, r.node.share * 100)}%` }}
                    />
                  </span>
                  <span className="w-9 text-right font-mono text-12">{Math.round(r.node.share * 100)}%</span>
                </span>
                <span className="pr-3 text-right font-mono text-12 text-muted">
                  {num.format(r.node.planRows)}
                </span>
                <span className={cx("pr-3 text-right font-mono text-12", off ? "text-warn" : "text-muted")}>
                  {r.node.neverRan
                    ? "not run"
                    : r.node.actualRows === null
                      ? ""
                      : num.format(r.node.actualRows * (r.node.loops ?? 1))}
                </span>
                <span className="pr-3 text-right font-mono text-12">
                  {plan.analyzed ? ms(r.node.selfMs) : num.format(r.node.selfCost)}
                </span>
              </div>
            );
          })}
        </div>
        {plan.executionMs !== null && (
          <p className="border-t px-3 py-1.5 text-12 text-muted">
            Planned in {ms(plan.planningMs)} ms, ran in {ms(plan.executionMs)} ms, then rolled back.
          </p>
        )}
      </div>
      <aside aria-label="Step detail" className="w-[300px] shrink-0 overflow-auto border-l bg-surface">
        <h2 className="border-b px-3 py-2">{node.kind}</h2>
        {node.misestimate !== null && node.misestimate >= 10 && (
          <p className="notice notice-warn m-2 text-12">
            PostgreSQL misjudged the rows here by {num.format(node.misestimate)} times. Running ANALYZE on the
            table may lead to a better plan.
          </p>
        )}
        <dl className="p-3 text-12">
          {node.details.map(([k, v]) => (
            <div key={k} className="mb-2.5">
              <dt className="text-faint">{k}</dt>
              <dd className="selectable font-mono break-words">{v}</dd>
            </div>
          ))}
        </dl>
      </aside>
    </div>
  );
}
