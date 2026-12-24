// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconCopy, IconX } from "@tabler/icons-react";
import { useEffect, useMemo, useState } from "react";
import { Button, cx, ErrorNotice, IconButton, Splitter } from "@/components/ui";
import { copyText } from "@/lib/actions";
import { bytes } from "@/lib/format";
import { type AppError, type FullCell, ipc, type NewValue, toError } from "@/lib/ipc";
import { get, type Result, setPrefs, useStore } from "@/lib/store";
import { useSelection } from "../grid/selection";
import type { Changes } from "./edits";
import { prettyJson } from "./json";

/** The whole value of the active cell, with editing when the table allows it. */
export function Inspector({
  result,
  changes,
  onEdit,
}: {
  result: Result;
  changes?: Changes;
  onEdit?: (row: number, col: number, value: NewValue | null) => void;
}) {
  const open = useStore((s) => s.prefs.inspectorOpen);
  const width = useStore((s) => s.prefs.inspector);
  const focus = useSelection((s) => (s.result === result.id ? s.range?.focus : undefined));
  if (!open) return null;
  return (
    <>
      <Splitter
        axis="x"
        label="Value panel width"
        onMove={(d) => setPrefs({ inspector: Math.min(720, Math.max(220, get().prefs.inspector - d)) })}
      />
      <aside aria-label="Value" className="flex min-w-0 shrink-0 flex-col bg-surface" style={{ width }}>
        {focus ? (
          <Value
            key={`${focus.row}:${focus.col}:${result.cache.version}`}
            result={result}
            row={focus.row}
            col={focus.col}
            changes={changes}
            onEdit={onEdit}
          />
        ) : (
          <p className="p-3 text-muted">Select a cell to see its whole value.</p>
        )}
      </aside>
    </>
  );
}

function Value({
  result,
  row,
  col,
  changes,
  onEdit,
}: {
  result: Result;
  row: number;
  col: number;
  changes?: Changes;
  onEdit?: (row: number, col: number, value: NewValue | null) => void;
}) {
  const column = result.columns[col];
  const isNew = row >= result.visible;
  const staged = isNew
    ? (changes?.inserted[row - result.visible]?.values[col] ?? { type: "default" as const })
    : changes?.updated[row]?.[col];
  const [full, setFull] = useState<FullCell | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  useEffect(() => {
    if (isNew) return;
    let live = true;
    ipc.cell(result.id, row, col).then(
      (c) => live && setFull(c),
      (e) => live && setError(toError(e)),
    );
    return () => {
      live = false;
    };
  }, [result.id, row, col, isNew]);
  const server = full && full.kind !== "null" ? full.text : null;
  const value = staged ? (staged.type === "text" ? staged.text : null) : server;
  const json =
    column?.kind === "json" ||
    full?.kind === "json" ||
    (value !== null && value.length < 200_000 && /^\s*[[{]/.test(value));
  const [pretty, setPretty] = useState(true);
  const shown = useMemo(
    () => (json && pretty && value !== null && draft === null ? prettyJson(value) : value),
    [json, pretty, value, draft],
  );
  if (!column) return null;
  const canEdit = onEdit !== undefined && !changes?.deleted[row] && (full?.complete ?? isNew);
  const commit = () => {
    if (draft !== null && draft !== value)
      onEdit?.(row, col, draft === server ? null : { type: "text", text: draft });
    setDraft(null);
  };
  return (
    <>
      <header className="flex h-9 shrink-0 items-center gap-2 border-b pr-1 pl-3">
        <span className="truncate font-semibold">{column.name}</span>
        <span className="truncate font-mono text-11 text-faint">{column.typeName}</span>
        <span className="flex-1" />
        {value !== null && (
          <IconButton label="Copy value" onClick={() => void copyText(value)}>
            <IconCopy size={14} />
          </IconButton>
        )}
        <IconButton label="Close" keys="Ctrl+I" onClick={() => setPrefs({ inspectorOpen: false })}>
          <IconX size={14} />
        </IconButton>
      </header>
      {error ? (
        <div className="p-2">
          <ErrorNotice error={error} />
        </div>
      ) : (
        <textarea
          aria-label={`Value of ${column.name}`}
          className={cx(
            "field min-h-0 flex-1 rounded-none border-0 font-mono text-12",
            value === null && draft === null && "italic",
          )}
          spellCheck={false}
          readOnly={!canEdit}
          placeholder={
            staged?.type === "default"
              ? "The column's default"
              : value === null && (full || staged)
                ? "NULL"
                : value === ""
                  ? "Empty text"
                  : ""
          }
          value={draft ?? shown ?? ""}
          onFocus={() => canEdit && setDraft(value ?? "")}
          onChange={(e) => canEdit && setDraft(e.target.value)}
          onBlur={() => (value === null && draft === "" ? setDraft(null) : commit())}
        />
      )}
      <footer className="flex min-h-9 shrink-0 flex-wrap items-center gap-1 border-t px-2 text-12 text-muted">
        <span className="px-1">
          {staged ? "Staged" : full ? (full.kind === "null" ? "NULL" : bytes(full.bytes)) : ""}
          {full && !full.complete && ", showing the first 64 KB"}
        </span>
        <span className="flex-1" />
        {json && (
          <Button variant="plain" aria-pressed={pretty} onClick={() => setPretty(!pretty)}>
            Indent
          </Button>
        )}
        {canEdit && value !== null && (
          <Button variant="plain" onClick={() => onEdit?.(row, col, { type: "null" })}>
            Set NULL
          </Button>
        )}
        {staged && !isNew && (
          <Button variant="plain" onClick={() => onEdit?.(row, col, null)}>
            Reset
          </Button>
        )}
      </footer>
    </>
  );
}
