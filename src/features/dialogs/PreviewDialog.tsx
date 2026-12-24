// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconAlertTriangle, IconArrowBackUp } from "@tabler/icons-react";
import { useState } from "react";
import { Button, cx, Dialog, Field } from "@/components/ui";
import { connColor } from "@/lib/actions";
import { count, plural } from "@/lib/format";
import { type Dialog as D, dismiss, useStore } from "@/lib/store";
import { Code } from "../editor/Code";
import { risks } from "./Confirm";
import { Sheets } from "./Sheets";

type Of<T extends D["type"]> = Extract<D, { type: T }>;

/** What a hand-written UPDATE or DELETE does, before it counts. */
export function PreviewDialog(d: Of<"previewRun">) {
  return d.preview.blind ? <Unseen {...d} why={d.preview.blind} /> : <Seen {...d} />;
}

/** Some statements cannot be tried first. Saying so is better than running them in silence. */
function Unseen({ connection, sql, warnings, go, why }: Of<"previewRun"> & { why: string }) {
  const production = connection.environment === "production";
  const [typed, setTyped] = useState("");
  const ready = !production || typed.trim() === connection.name.trim();
  const risk = warnings.find((w) => w.risk)?.risk;
  const run = () => {
    dismiss();
    go();
  };
  return (
    <Dialog
      title="The rows cannot be shown first"
      width={620}
      footer={
        <>
          <Button onClick={dismiss} data-autofocus={(!production && risk) || undefined}>
            Cancel
          </Button>
          <Button
            variant={risk ? "danger" : "primary"}
            data-autofocus={(!production && !risk) || undefined}
            disabled={!ready}
            onClick={run}
          >
            Run without a preview
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3" style={connColor(connection)}>
        <p>{why}</p>
        <div className="max-h-40 min-h-9 overflow-auto border">
          <Code text={sql} dialect={connection.engine} />
        </div>
        {risk && (
          <p className="flex items-start gap-2">
            <IconAlertTriangle size={15} className="mt-0.5 shrink-0 text-warn" />
            {risks[risk]}
          </p>
        )}
        <p className="text-muted">
          It would run on <strong className="font-semibold text-ink">{connection.name}</strong>
          {production && " (production)"} at once, and Querywell could not undo it. To keep a way back, run
          BEGIN first and end with COMMIT or ROLLBACK.
        </p>
        {production && (
          <Field label={`Type ${connection.name} to confirm`}>
            {(id) => (
              <input
                id={id}
                data-autofocus
                className="field"
                autoComplete="off"
                value={typed}
                onChange={(e) => setTyped(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && ready && run()}
              />
            )}
          </Field>
        )}
      </div>
    </Dialog>
  );
}

function Seen({ connection, sql, preview: p, warnings, go }: Of<"previewRun">) {
  const production = connection.environment === "production";
  const days = useStore((s) => s.boot?.undoDays ?? 0);
  const [typed, setTyped] = useState("");
  const ready = !production || typed.trim() === connection.name.trim();
  const risk = warnings.find((w) => w.risk)?.risk;
  const verb = p.delete ? "Delete" : "Update";
  const lasting = p.lasting ?? (days === 0 ? "Keeping old rows is turned off in Settings." : null);
  const none = p.total === 0;
  const linked = p.linked.reduce((n, l) => n + l.deleted + l.cleared, 0);
  const run = () => {
    dismiss();
    go();
  };
  return (
    <Dialog
      title={
        none
          ? "No row matches"
          : `This ${p.delete ? "deletes" : "updates"} ${plural(p.total, "row")}${linked ? ` and changes ${count(linked)} linked` : ""}`
      }
      width={820}
      height={600}
      footer={
        <>
          <span className="mr-auto text-12 text-muted">
            Tried in a transaction and rolled back. Nothing has changed yet.
          </span>
          <Button data-autofocus={(!production && (risk || none)) || undefined} onClick={dismiss}>
            {none ? "Close" : "Cancel"}
          </Button>
          {!none && (
            <Button
              variant={p.delete || risk ? "danger" : "primary"}
              data-autofocus={(!production && !risk) || undefined}
              disabled={!ready}
              onClick={run}
            >
              {verb} {plural(p.total, "row")}
            </Button>
          )}
        </>
      }
    >
      <div className="flex h-full flex-col gap-3" style={connColor(connection)}>
        <p className="text-muted">
          <span
            aria-hidden
            className={cx("mr-2 inline-block h-3.5 bg-conn align-[-2px]", production ? "hatch w-7" : "w-2")}
          />
          <strong className="font-semibold text-ink">{p.table}</strong> on{" "}
          <strong className="font-semibold text-ink">{connection.name}</strong>
          {production && " (production)"}
          {p.same > 0 && `. ${plural(p.same, "row")} already ${p.same === 1 ? "has" : "have"} these values.`}
        </p>
        {(risk || p.linked.length > 0) && (
          <ul className="flex flex-col gap-1">
            {risk && (
              <li className="flex items-start gap-2">
                <IconAlertTriangle size={15} className="mt-0.5 shrink-0 text-warn" />
                {risks[risk]}
              </li>
            )}
            {p.linked.map((l) => (
              <li key={l.table} className="flex items-start gap-2">
                <IconAlertTriangle size={15} className="mt-0.5 shrink-0 text-warn" />
                {l.deleted > 0
                  ? `Also deletes ${plural(l.deleted, "row")} in ${l.table}.`
                  : `Also clears the link in ${plural(l.cleared, "row")} of ${l.table}.`}
                {l.deleted > 0 && l.cleared > 0 && ` Clears the link in ${plural(l.cleared, "row")} more.`}
              </li>
            ))}
          </ul>
        )}
        <div className="max-h-28 min-h-9 shrink-0 overflow-auto border">
          <Code text={sql} dialect={connection.engine} />
        </div>
        {p.sheets.length > 0 ? (
          <Sheets sheets={p.sheets} className="flex-1" />
        ) : (
          <p className="min-h-0 flex-1 border bg-sheet px-3 py-2 text-muted">
            {none
              ? "The WHERE matches nothing, so there is nothing to do."
              : p.changed === 0
                ? "Every row already has these values."
                : "There are too many rows to list."}
          </p>
        )}
        {!none && (
          <p className={cx("flex items-start gap-2 text-12", lasting ? "text-warn" : "text-muted")}>
            {lasting ? (
              <IconAlertTriangle size={14} className="mt-px shrink-0" />
            ) : (
              <IconArrowBackUp size={14} className="mt-px shrink-0" />
            )}
            <span>
              {lasting ? `You cannot undo this in Querywell. ${lasting}` : "You can undo this afterwards."}
              {p.triggers &&
                !lasting &&
                " Triggers on this table run too. An undo does not reverse their other work."}
            </span>
          </p>
        )}
        {production && !none && (
          <Field label={`Type ${connection.name} to confirm`}>
            {(id) => (
              <input
                id={id}
                data-autofocus
                className="field"
                autoComplete="off"
                value={typed}
                onChange={(e) => setTyped(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && ready && run()}
              />
            )}
          </Field>
        )}
      </div>
    </Dialog>
  );
}
