// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconPlus, IconX } from "@tabler/icons-react";
import { useEffect, useState } from "react";
import { Button } from "@/components/ui";
import type { Column, Op } from "@/lib/ipc";
import type { FilterRule } from "@/lib/store";

export const ops: [Op, string][] = [
  ["contains", "contains"],
  ["notContains", "does not contain"],
  ["eq", "="],
  ["ne", "≠"],
  ["gt", ">"],
  ["gte", "≥"],
  ["lt", "<"],
  ["lte", "≤"],
  ["startsWith", "starts with"],
  ["endsWith", "ends with"],
  ["isNull", "is NULL"],
  ["notNull", "is not NULL"],
  ["isEmpty", "is empty text"],
];
export const needsValue = (op: Op) => op !== "isNull" && op !== "notNull" && op !== "isEmpty";
let nextId = 1;
export const newRule = (column: number, op: Op = "contains", value = ""): FilterRule => ({
  id: nextId++,
  column,
  op,
  value,
});

/** Filters apply on Enter or when a field loses focus, not on every key. */
export function FilterBar({
  columns,
  filters,
  onApply,
  onClose,
}: {
  columns: Column[];
  filters: FilterRule[];
  onApply: (f: FilterRule[]) => void;
  onClose: () => void;
}) {
  const [draft, setDraft] = useState(filters.length ? filters : [newRule(0)]);
  useEffect(() => {
    if (filters.length) setDraft(filters);
  }, [filters]);
  const ready = (d: FilterRule[]) => d.filter((f) => !needsValue(f.op) || f.value !== "");
  const apply = (d: FilterRule[]) => {
    const next = ready(d);
    if (JSON.stringify(next) !== JSON.stringify(filters)) onApply(next);
  };
  const edit = (id: number, p: Partial<FilterRule>, now: boolean) => {
    const d = draft.map((f) => (f.id === id ? { ...f, ...p } : f));
    setDraft(d);
    if (now) apply(d);
  };
  const remove = (id: number) => {
    const d = draft.filter((f) => f.id !== id);
    apply(d);
    if (d.length) setDraft(d);
    else onClose();
  };
  return (
    <div className="flex flex-col gap-1.5 border-b bg-surface px-2 py-1.5">
      {draft.map((f, i) => (
        <div key={f.id} className="flex items-center gap-1.5">
          <span className="w-10 text-right text-12 text-faint">{i ? "and" : "Where"}</span>
          <select
            aria-label="Column"
            className="field font-mono text-12"
            style={{ width: 170 }}
            value={f.column}
            onChange={(e) => edit(f.id, { column: Number(e.target.value) }, f.value !== "")}
          >
            {columns.map((c, n) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: result columns can share a name
              <option key={n} value={n}>
                {c.name}
              </option>
            ))}
          </select>
          <select
            aria-label="Condition"
            className="field"
            style={{ width: 136 }}
            value={f.op}
            onChange={(e) => edit(f.id, { op: e.target.value as Op }, true)}
          >
            {ops.map(([v, l]) => (
              <option key={v} value={v}>
                {l}
              </option>
            ))}
          </select>
          {needsValue(f.op) ? (
            <input
              aria-label="Value"
              className="field font-mono text-12"
              style={{ width: 220 }}
              // biome-ignore lint/a11y/noAutofocus: the bar opens because the user asked to type a filter
              autoFocus={i === draft.length - 1 && f.value === ""}
              value={f.value}
              placeholder="Value"
              onChange={(e) => edit(f.id, { value: e.target.value }, false)}
              onBlur={() => apply(draft)}
              onKeyDown={(e) => {
                if (e.key === "Enter") apply(draft);
                if (e.key === "Escape") onClose();
              }}
            />
          ) : (
            <span style={{ width: 220 }} />
          )}
          <button
            type="button"
            aria-label="Remove filter"
            className="btn btn-plain btn-icon"
            onClick={() => remove(f.id)}
          >
            <IconX size={14} />
          </button>
          {i === draft.length - 1 && (
            <Button variant="plain" onClick={() => setDraft([...draft, newRule(f.column)])}>
              <IconPlus size={14} /> Add
            </Button>
          )}
        </div>
      ))}
    </div>
  );
}
