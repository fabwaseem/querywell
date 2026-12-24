// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconArrowBackUp, IconArrowNarrowRight } from "@tabler/icons-react";
import { useEffect, useState } from "react";
import { Button, cx, Dialog, ErrorNotice, Field, IconButton, Spinner } from "@/components/ui";
import { changed, client, connColor, loadTable } from "@/lib/actions";
import { plural } from "@/lib/format";
import { type AppError, ipc, toError, type WireCell } from "@/lib/ipc";
import { dismiss, get, patchRun, profileOf, runOf, useRun } from "@/lib/store";
import { Code } from "../editor/Code";
import { countChanges, stage, toEdits } from "../table/edits";
import { type Change, drop, listChanges } from "../table/review";

const SHOWN = 200;
const kinds = { update: "Update", insert: "Add", delete: "Delete" };

function Value({ text, byDefault, old }: { text: string | null; byDefault?: boolean; old?: boolean }) {
  if (byDefault) return <span className="text-muted italic">default</span>;
  if (text === null) return <span className={cx("text-muted italic", old && "line-through")}>NULL</span>;
  const short = text.length > 160 ? `${text.slice(0, 160)}…` : text;
  return (
    <span
      className={cx("selectable min-w-0 break-words whitespace-pre-wrap", old && "text-muted line-through")}
      title={text.length > 160 ? `${text.length} characters` : undefined}
    >
      {short === "" ? "(empty text)" : short}
    </span>
  );
}

function ChangeRow({ n, x, onDrop }: { n: number; x: Change; onDrop?: () => void }) {
  return (
    <li className="group flex items-start gap-3 border-b px-3 py-1.5 last:border-b-0">
      <span className="w-6 shrink-0 pt-px text-right font-mono text-12 text-faint">{n}</span>
      <span
        className={cx(
          "w-14 shrink-0 font-semibold",
          x.kind === "delete" ? "text-danger" : x.kind === "insert" ? "text-good" : "text-warn",
        )}
      >
        {kinds[x.kind]}
      </span>
      <div className="min-w-0 flex-1 font-mono text-12 leading-[19px]">
        <div className="text-muted">{x.key || "New row"}</div>
        {x.diffs.map((d) => (
          <div key={d.column} className="flex min-w-0 items-start gap-2">
            <span className="w-40 shrink-0 truncate" title={d.column}>
              {d.column}
            </span>
            {x.kind !== "insert" && <Value text={d.before} old />}
            {x.kind === "update" && (
              <IconArrowNarrowRight size={15} className="mt-0.5 shrink-0 text-faint" aria-label="becomes" />
            )}
            {x.kind !== "delete" && <Value text={d.after} byDefault={d.byDefault} />}
          </div>
        ))}
      </div>
      {onDrop && (
        <IconButton label="Take this change out" onClick={onDrop}>
          <IconArrowBackUp size={15} />
        </IconButton>
      )}
    </li>
  );
}

/** Shows the exact SQL for staged edits. What runs is what was shown. */
export function ReviewDialog({ tab: id }: { tab: string }) {
  const tab = get().tabs.find((t) => t.id === id);
  const profile = profileOf(tab?.connection);
  const result = runOf(id).results[0];
  const [plan, setPlan] = useState<{ id: string; sql: string[] } | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  const [busy, setBusy] = useState(false);
  const [typed, setTyped] = useState("");
  const run = useRun(id);
  const now = run.staged.now;
  const [rows, setRows] = useState<Map<number, WireCell[]>>(new Map());
  // Each change to the set makes a new plan, so what is shown is always what would run.
  useEffect(() => {
    if (!result) return;
    let live = true;
    ipc.previewChanges(result.id, toEdits(now)).then(
      ([p, sql]) => live && setPlan({ id: p, sql }),
      (e) => live && setError(toError(e)),
    );
    return () => {
      live = false;
    };
  }, [result, now]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: later changes only take rows away
  useEffect(() => {
    if (!result) return;
    const wanted = [...Object.keys(now.deleted), ...Object.keys(now.updated)].map(Number).slice(0, SHOWN);
    Promise.all(
      wanted.map(async (r) => [r, (await ipc.rows(result.id, r, 1))[0] ?? []] as [number, WireCell[]]),
    ).then(
      (x) => setRows(new Map(x)),
      () => {},
    );
  }, []);
  if (!tab || !profile || !result) return null;
  const production = profile.environment === "production";
  const ready = plan && (!production || typed.trim() === profile.name.trim());
  const list = listChanges(now, result.columns, run.browsed?.key ?? [], rows, SHOWN);
  const total = countChanges(now);
  const remove = (x: Change) => {
    const next = drop(now, x);
    setError(null);
    patchRun(id, (r) => ({ staged: stage(r.staged, next) }));
    if (!countChanges(next)) dismiss();
  };
  const save = async () => {
    if (!plan || !ready) return;
    setBusy(true);
    setError(null);
    try {
      const done = await ipc.applyChanges(result.id, plan.id);
      dismiss();
      changed(`Saved ${plural(done.saved, "change")} to ${tab.table}`, done.change);
      client.invalidateQueries({ queryKey: ["history"] });
      await loadTable(tab);
    } catch (e) {
      setError(toError(e));
      // The plan is used up, so make a fresh one for another try.
      ipc.previewChanges(result.id, toEdits(runOf(id).staged.now)).then(
        ([p, sql]) => setPlan({ id: p, sql }),
        () => setPlan(null),
      );
    }
    setBusy(false);
  };
  return (
    <Dialog
      title="Review changes"
      width={820}
      height={600}
      busy={busy}
      footer={
        <>
          <span className="mr-auto text-12 text-muted">
            Runs in one transaction. If one change fails, none are saved.
          </span>
          <Button disabled={busy} onClick={dismiss}>
            Back
          </Button>
          <Button
            variant="primary"
            data-autofocus={!production || undefined}
            disabled={!ready || busy}
            onClick={() => void save()}
          >
            {busy && <Spinner />} Save {plan ? plural(plan.sql.length, "change") : ""}
          </Button>
        </>
      }
    >
      <div className="flex h-full flex-col gap-3" style={connColor(profile)}>
        <p className="text-muted">
          <span
            aria-hidden
            className={cx("mr-2 inline-block h-3.5 bg-conn align-[-2px]", production ? "hatch w-7" : "w-2")}
          />
          {plural(total, "change")} to <strong className="font-semibold text-ink">{tab.table}</strong> on{" "}
          <strong className="font-semibold text-ink">{profile.name}</strong>
          {production && " (production)"}
        </p>
        {error && <ErrorNotice error={error} />}
        <ol aria-label="Changes" className="max-h-[52%] min-h-0 shrink-0 overflow-auto border bg-sheet">
          {list.map((x, i) => (
            <ChangeRow key={x.id} n={i + 1} x={x} onDrop={busy ? undefined : () => remove(x)} />
          ))}
          {total > list.length && (
            <li className="px-3 py-2 text-muted">
              And {plural(total - list.length, "more change")}. The SQL below lists every one.
            </li>
          )}
        </ol>
        <h3 className="-mb-1.5 text-12 text-muted">Exactly this SQL will run</h3>
        <div className="min-h-0 flex-1 border">
          {plan ? (
            <Code text={plan.sql.map((s) => `${s};`).join("\n\n")} dialect={profile.engine} />
          ) : (
            !error && <Spinner />
          )}
        </div>
        {production && (
          <Field label={`Type ${profile.name} to confirm`}>
            {(fid) => (
              <input
                id={fid}
                data-autofocus
                className="field"
                autoComplete="off"
                value={typed}
                onChange={(e) => setTyped(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && void save()}
              />
            )}
          </Field>
        )}
      </div>
    </Dialog>
  );
}
