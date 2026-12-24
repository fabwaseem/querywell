// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconArrowRight, IconFileImport } from "@tabler/icons-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { Button, Check, cx, Dialog, ErrorNotice, Field, Segments, Spinner } from "@/components/ui";
import { client, loadTable, openTable, refreshCatalog, report } from "@/lib/actions";
import { duration, plural } from "@/lib/format";
import { type CsvOptions, type ImportPlan, type ImportPreview, ipc, toError } from "@/lib/ipc";
import { findTable, useCatalog } from "@/lib/queries";
import { type Dialog as D, dismiss, get, profileOf, toast } from "@/lib/store";
import { useJob } from "./useJob";

type Kind = "csv" | "json" | "sql";
const kindOf = (path: string): Kind =>
  /\.sql$/i.test(path) ? "sql" : /\.(json|jsonl|ndjson)$/i.test(path) ? "json" : "csv";
const tableName = (path: string) =>
  (path.split(/[\\/]/).pop() ?? "")
    .replace(/\.[^.]+$/, "")
    .replace(/\W+/g, "_")
    .toLowerCase() || "imported";

export function ImportDialog({ connection, target }: Extract<D, { type: "import" }>) {
  const { data: catalog } = useCatalog(connection);
  const profile = profileOf(connection);
  const [path, setPath] = useState<string | null>(null);
  const [preview, setPreview] = useState<ImportPreview | null>(null);
  const [csv, setCsv] = useState<CsvOptions | null>(null);
  const [create, setCreate] = useState(!target);
  const [schema, setSchema] = useState(target?.[0] ?? "");
  const [table, setTable] = useState(target?.[1] ?? "");
  /** For each file column: the target column, or empty to skip it. */
  const [map, setMap] = useState<{ column: string; typeName: string }[]>([]);
  const { job, error, setError, start, cancel } = useJob();
  const [typed, setTyped] = useState("");
  const kind = path ? kindOf(path) : null;
  const known = findTable(catalog, schema, table);
  const targets = known?.columns.filter((c) => !c.generated) ?? [];

  const load = useCallback(
    async (file: string, options: CsvOptions | null) => {
      const k = kindOf(file);
      if (k === "sql") return;
      try {
        const r = await ipc.importPreview(connection, file, k, options);
        setPreview(r.preview);
        setCsv(r.csv);
        setError(null);
      } catch (e) {
        setPreview(null);
        setError(toError(e));
      }
    },
    [connection, setError],
  );
  const choose = useCallback(async () => {
    try {
      const file = await ipc.pickOpen("import");
      if (!file) return;
      setPath(file);
      setPreview(null);
      if (!target) setTable(tableName(file));
      await load(file, null);
    } catch (e) {
      report(e);
    }
  }, [load, target]);
  const asked = useRef(false);
  useEffect(() => {
    if (asked.current) return;
    asked.current = true;
    void choose();
  }, [choose]);
  useEffect(() => {
    if (!schema && catalog) setSchema(catalog.defaultSchema);
  }, [catalog, schema]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: match again only when the file or target changes
  useEffect(() => {
    if (!preview) return;
    const plain = (s: string) => s.toLowerCase().replace(/[^a-z0-9]/g, "");
    setMap(
      preview.names.map((n, i) => ({
        column: create
          ? n.trim() || `column${i + 1}`
          : (targets.find((c) => plain(c.name) === plain(n))?.name ?? ""),
        typeName: preview.types[i] ?? "text",
      })),
    );
  }, [preview, create, known]);

  const used = map.filter((m) => m.column);
  const twice = used.find((m, i) => used.findIndex((x) => x.column === m.column) !== i)?.column;
  const missing = create
    ? []
    : targets.filter(
        (c) =>
          !c.nullable &&
          c.default === null &&
          !c.identity &&
          !(c.pk && profile?.engine === "sqlite") &&
          !used.some((m) => m.column === c.name),
      );
  const production = profile?.environment === "production";
  const sure = !production || typed.trim() === profile?.name.trim();
  const ready =
    sure && (kind === "sql" || (preview && used.length > 0 && !twice && table.trim() && (create || known)));

  const go = async () => {
    if (!path || !kind) return;
    const plan: ImportPlan | null =
      kind !== "sql"
        ? {
            source: kind,
            csv: csv ?? { delimiter: ",", header: true, emptyIsNull: true },
            schema,
            table: table.trim(),
            create,
            mapping: map.flatMap((m, source) =>
              m.column ? [{ source, column: m.column, typeName: m.typeName }] : [],
            ),
          }
        : null;
    const done = await start((id, on) =>
      plan ? ipc.importRows(id, connection, path, plan, on) : ipc.importSql(id, connection, path, true, on),
    );
    if (!done) return;
    dismiss();
    client.invalidateQueries({ queryKey: [connection] });
    toast(
      plan
        ? `Imported ${plural(done.rows, "row")} into ${plan.table}`
        : `Ran ${plural(done.rows, "statement")}`,
      { detail: `In ${duration(done.elapsedMs)}` },
    );
    if (plan) {
      await refreshCatalog(connection).catch(report);
      const open = get().tabs.find(
        (t) =>
          t.connection === connection && t.kind === "table" && t.schema === schema && t.table === plan.table,
      );
      openTable(connection, schema, plan.table);
      if (open) await loadTable(open);
    }
  };
  return (
    <Dialog
      title="Import a file"
      width={kind === "sql" || !preview ? 520 : 860}
      busy={job !== null}
      footer={
        job ? (
          <>
            <span className="mr-auto flex items-center gap-2 text-muted">
              <Spinner /> {plural(job.rows, kind === "sql" ? "statement" : "row")}
            </span>
            <Button onClick={cancel}>Cancel</Button>
          </>
        ) : (
          <>
            <span className="mr-auto text-12 text-muted">
              {path && "If anything fails, nothing is added."}
            </span>
            <Button onClick={() => void choose()}>Choose another file</Button>
            <Button variant="primary" disabled={!ready} onClick={() => void go()}>
              <IconFileImport size={15} /> {kind === "sql" ? "Run this file" : "Import"}
            </Button>
          </>
        )
      }
    >
      <div className="flex flex-col gap-4">
        {!path && (
          <p className="text-muted">
            Choose a CSV, JSON or SQL file. CSV and JSON files add rows to a table. SQL files run as they are.
          </p>
        )}
        {path && <p className="selectable truncate font-mono text-12 text-muted">{path}</p>}
        {kind === "sql" && (
          <p>
            Every statement in this file will run on{" "}
            <strong className="font-semibold">{profile?.name}</strong>
            {profile?.environment === "production" && ", which is a production database"}. It runs in one
            transaction unless the file has its own.
          </p>
        )}
        {preview && csv && (
          <>
            <div className="flex flex-wrap items-end gap-3">
              <Segments
                label="Target"
                value={create ? "new" : "old"}
                onChange={(v) => {
                  setCreate(v === "new");
                  if (v === "new" && path) setTable(tableName(path));
                }}
                options={[
                  { value: "new", label: "New table" },
                  { value: "old", label: "Existing table" },
                ]}
              />
              {(catalog?.schemas.length ?? 0) > 1 && (
                <Field label="Schema">
                  {(id) => (
                    <select
                      id={id}
                      className="field"
                      value={schema}
                      onChange={(e) => setSchema(e.target.value)}
                    >
                      {catalog?.schemas.map((s) => (
                        <option key={s.name}>{s.name}</option>
                      ))}
                    </select>
                  )}
                </Field>
              )}
              <Field label="Table" className="w-56">
                {(id) =>
                  create ? (
                    <input
                      id={id}
                      className="field font-mono text-12"
                      value={table}
                      onChange={(e) => setTable(e.target.value)}
                    />
                  ) : (
                    <select
                      id={id}
                      className="field font-mono text-12"
                      value={known ? table : ""}
                      onChange={(e) => setTable(e.target.value)}
                    >
                      <option value="" disabled>
                        Choose a table
                      </option>
                      {catalog?.schemas
                        .find((s) => s.name === schema)
                        ?.tables.filter((t) => t.kind === "table")
                        .map((t) => (
                          <option key={t.name}>{t.name}</option>
                        ))}
                    </select>
                  )
                }
              </Field>
              {kind === "csv" && (
                <>
                  <Field label="Separator">
                    {(id) => (
                      <select
                        id={id}
                        className="field"
                        value={csv.delimiter}
                        onChange={(e) => void load(path ?? "", { ...csv, delimiter: e.target.value })}
                      >
                        <option value=",">Comma</option>
                        <option value=";">Semicolon</option>
                        <option value={"\t"}>Tab</option>
                        <option value="|">Pipe</option>
                      </select>
                    )}
                  </Field>
                  <div className="flex flex-col gap-0.5">
                    <Check
                      label="First line has names"
                      checked={csv.header}
                      onChange={(e) => void load(path ?? "", { ...csv, header: e.target.checked })}
                    />
                    <Check
                      label="Empty means NULL"
                      checked={csv.emptyIsNull}
                      onChange={(e) => void load(path ?? "", { ...csv, emptyIsNull: e.target.checked })}
                    />
                  </div>
                </>
              )}
            </div>
            <div className="overflow-auto border bg-sheet" style={{ maxHeight: 300 }}>
              <table className="plain-table w-max! min-w-full">
                <thead>
                  <tr>
                    {preview.names.map((n, i) => {
                      const m = map[i];
                      const edit = (x: Partial<{ column: string; typeName: string }>) =>
                        setMap(map.map((o, j) => (j === i ? { ...o, ...x } : o)));
                      return (
                        // biome-ignore lint/suspicious/noArrayIndexKey: file columns can share a name
                        <th key={i} className="border-r px-1.5! py-1.5! align-top">
                          <div className="flex items-center gap-1 px-1 pb-1 font-mono text-12">
                            {n || `(column ${i + 1})`} <IconArrowRight size={12} className="text-faint" />
                          </div>
                          {create ? (
                            <div className="flex flex-col gap-1">
                              <input
                                aria-label={`Name for ${n}`}
                                className="field min-w-32 font-mono text-12"
                                value={m?.column ?? ""}
                                placeholder="Skip"
                                onChange={(e) => edit({ column: e.target.value })}
                              />
                              <input
                                aria-label={`Type for ${n}`}
                                className="field font-mono text-12"
                                value={m?.typeName ?? ""}
                                disabled={!m?.column}
                                onChange={(e) => edit({ typeName: e.target.value })}
                              />
                            </div>
                          ) : (
                            <select
                              aria-label={`Column for ${n}`}
                              className={cx("field min-w-36 font-mono text-12", !m?.column && "text-faint")}
                              value={m?.column ?? ""}
                              onChange={(e) => edit({ column: e.target.value })}
                            >
                              <option value="">Skip</option>
                              {targets.map((c) => (
                                <option key={c.name} value={c.name}>
                                  {c.name} ({c.typeName})
                                </option>
                              ))}
                            </select>
                          )}
                        </th>
                      );
                    })}
                  </tr>
                </thead>
                <tbody>
                  {preview.rows.map((r, i) => (
                    // biome-ignore lint/suspicious/noArrayIndexKey: a fixed sample
                    <tr key={i}>
                      {r.map((v, j) => (
                        <td
                          // biome-ignore lint/suspicious/noArrayIndexKey: a fixed sample
                          key={j}
                          className={cx(
                            "max-w-64 truncate border-r",
                            !map[j]?.column && "opacity-40",
                            v === null && "text-faint italic",
                          )}
                        >
                          {v === null ? "NULL" : v}
                        </td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            {twice && <p className="text-warn">Two file columns go into {twice}. Skip one of them.</p>}
            {missing.length > 0 && (
              <p className="text-warn">
                {known?.name} also needs a value for {missing.map((c) => c.name).join(", ")}.
              </p>
            )}
          </>
        )}
        {production && path && (
          <Field label={`Type ${profile?.name} to confirm`}>
            {(id) => (
              <input
                id={id}
                className="field"
                autoComplete="off"
                value={typed}
                onChange={(e) => setTyped(e.target.value)}
              />
            )}
          </Field>
        )}
        {error && error.kind !== "cancelled" && <ErrorNotice error={error} />}
        {error?.kind === "cancelled" && <p className="text-muted">{error.message}</p>}
      </div>
    </Dialog>
  );
}
