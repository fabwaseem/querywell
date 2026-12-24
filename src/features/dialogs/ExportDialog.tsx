// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { useState } from "react";
import { Button, Check, Dialog, ErrorNotice, Field, Segments, Spinner } from "@/components/ui";
import { bytes, duration, plural } from "@/lib/format";
import { type Format, ipc, type TableRef } from "@/lib/ipc";
import { useCatalog } from "@/lib/queries";
import { type Dialog as D, dismiss, toast } from "@/lib/store";
import { useJob } from "./useJob";

const extension: Record<Format, string> = {
  csv: "csv",
  tsv: "tsv",
  json: "json",
  sql: "sql",
  markdown: "md",
};

export function ExportDialog({ connection, result, tables }: Extract<D, { type: "export" }>) {
  const [scope, setScope] = useState<"shown" | "table">(tables ? "table" : "shown");
  const [format, setFormat] = useState<Format>("csv");
  const [header, setHeader] = useState(true);
  const [ddl, setDdl] = useState(true);
  const [picked, setPicked] = useState<TableRef[]>(tables ?? []);
  const { data: catalog } = useCatalog(tables ? connection : null);
  const all =
    catalog?.schemas.flatMap((s) =>
      s.tables.filter((t) => t.kind === "table").map((t): TableRef => [s.name, t.name]),
    ) ?? [];
  const { job, error, start, cancel } = useJob();
  const whole = scope === "table" && tables !== undefined;
  const list = format === "sql" ? picked : (tables ?? []);
  const same = (a: TableRef, b: TableRef) => a[0] === b[0] && a[1] === b[1];

  const go = async () => {
    const name = whole ? (list.length === 1 ? list[0]?.[1] : "database") : "result";
    const path = await ipc.pickSave(format, `${name}.${extension[format]}`).catch(() => null);
    if (!path) return;
    const options = { format, header, ddl: ddl && format === "sql" };
    const done = await start((id, on) =>
      whole
        ? ipc.exportTables(id, connection, list, path, options, on)
        : ipc.exportResult(id, result?.id ?? "", path, options, on),
    );
    if (done) {
      dismiss();
      toast(`Exported ${plural(done.rows, "row")}`, {
        detail: `${path}, ${bytes(done.bytes ?? 0)} in ${duration(done.elapsedMs)}`,
      });
    }
  };
  return (
    <Dialog
      title={tables ? `Export ${tables[0]?.[1]}` : "Export result"}
      width={480}
      busy={job !== null}
      footer={
        job ? (
          <>
            <span className="mr-auto flex items-center gap-2 text-muted">
              <Spinner /> {plural(job.rows, "row")} written
            </span>
            <Button onClick={cancel}>Cancel</Button>
          </>
        ) : (
          <Button variant="primary" data-autofocus disabled={whole && !list.length} onClick={() => void go()}>
            Choose where to save…
          </Button>
        )
      }
    >
      <div className="flex flex-col gap-4">
        {tables && result && (
          <Segments
            label="Rows"
            value={scope}
            onChange={setScope}
            options={[
              { value: "table", label: "The whole table" },
              { value: "shown", label: `${plural(result.visible, "row")} on screen` },
            ]}
          />
        )}
        <Segments
          label="Format"
          value={format}
          onChange={setFormat}
          options={[
            { value: "csv", label: "CSV" },
            { value: "json", label: "JSON" },
            { value: "sql", label: "SQL" },
            { value: "markdown", label: "Markdown" },
          ]}
        />
        {format === "csv" && (
          <Check
            label="Column names in the first line"
            hint="NULL is written as nothing, and empty text as two quotes."
            checked={header}
            onChange={(e) => setHeader(e.target.checked)}
          />
        )}
        {format === "json" && (
          <p className="text-12 text-muted">
            Numbers keep every digit. Some programs round very long ones when they read JSON.
          </p>
        )}
        {format === "sql" && whole && (
          <>
            <Check label="Include CREATE TABLE" checked={ddl} onChange={(e) => setDdl(e.target.checked)} />
            {all.length > 1 && (
              <Field label={`Tables, ${picked.length} chosen`}>
                {(id) => (
                  <div id={id} className="max-h-52 overflow-auto border bg-sheet p-2">
                    <div className="mb-1 flex gap-3 text-12">
                      <button type="button" className="underline" onClick={() => setPicked(all)}>
                        All
                      </button>
                      <button type="button" className="underline" onClick={() => setPicked([])}>
                        None
                      </button>
                    </div>
                    {all.map((t) => (
                      <Check
                        key={t.join(".")}
                        label={catalog && catalog.schemas.length > 1 ? t.join(".") : t[1]}
                        checked={picked.some((x) => same(x, t))}
                        onChange={(e) =>
                          setPicked(e.target.checked ? [...picked, t] : picked.filter((x) => !same(x, t)))
                        }
                      />
                    ))}
                  </div>
                )}
              </Field>
            )}
          </>
        )}
        {error && error.kind !== "cancelled" && <ErrorNotice error={error} />}
        {error?.kind === "cancelled" && <p className="text-muted">Cancelled. No file was written.</p>}
      </div>
    </Dialog>
  );
}
