// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconFileExport } from "@tabler/icons-react";
import { useEffect, useRef, useState } from "react";
import { Button, cx, Dialog, ErrorNotice, Field, Spinner } from "@/components/ui";
import { client, connColor, connect, reloadTable } from "@/lib/actions";
import { plural, when } from "@/lib/format";
import { type AppError, ipc, type SavedChange, toError, type UndoPreview } from "@/lib/ipc";
import { dismiss, profileOf, set, toast, useStore } from "@/lib/store";
import { Code } from "../editor/Code";
import { Sheets } from "./Sheets";

/** Takes a saved change back. What runs is what is shown. */
export function UndoDialog({ change }: { change: SavedChange }) {
  const profile = profileOf(change.connectionId);
  const open = useStore((s) => s.open.some((o) => o.id === change.connectionId));
  const [plan, setPlan] = useState<UndoPreview | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  const [busy, setBusy] = useState(false);
  const [typed, setTyped] = useState("");
  useEffect(() => {
    if (!open) return;
    let live = true;
    ipc.undoPreview(change.id).then(
      (p) => live && setPlan(p),
      (e) => live && setError(toError(e)),
    );
    return () => {
      live = false;
    };
  }, [change.id, open]);
  // The main button cannot take the focus until there is something to put back.
  const body = useRef<HTMLDivElement>(null);
  const shown = plan !== null;
  useEffect(() => {
    if (!shown) return;
    const dialog = body.current?.closest("[role=dialog]");
    dialog?.querySelector<HTMLElement>("[data-autofocus]:not(:disabled)")?.focus();
  }, [shown]);
  if (!profile) return null;
  const production = profile.environment === "production";
  const nothing = plan?.changed === 0;
  const ready = plan && !nothing && (!production || typed.trim() === profile.name.trim());
  const undo = async () => {
    if (!plan || !ready || busy) return;
    setBusy(true);
    setError(null);
    try {
      const r = await ipc.undoApply(plan.id);
      dismiss();
      // Older messages may still offer to undo this same change.
      set((s) => ({ toasts: s.toasts.filter((t) => t.action?.label !== "Undo") }));
      toast(`Put back ${plural(r.rows, "row")} in ${change.table}`, {
        detail: r.differs.length ? `The database set ${r.differs.join(", ")} again by itself.` : undefined,
      });
      client.invalidateQueries({ queryKey: ["changes"] });
      client.invalidateQueries({ queryKey: ["history"] });
      reloadTable(change.connectionId, change.schema, change.table);
    } catch (e) {
      setError(toError(e));
      ipc.undoPreview(change.id).then(setPlan, () => setPlan(null));
      setBusy(false);
    }
  };
  const save = async () => {
    if (!plan) return;
    try {
      const path = await ipc.pickSave("sql", `undo-${change.table}.sql`);
      if (!path) return;
      await ipc.saveUndo(plan.id, path);
      toast("Saved the undo script");
    } catch (e) {
      setError(toError(e));
    }
  };
  return (
    <Dialog
      title="Undo a saved change"
      width={820}
      height={600}
      busy={busy}
      footer={
        <>
          <span className="mr-auto text-12 text-muted">
            Runs in one transaction. If one row fails, none are put back.
          </span>
          <Button disabled={busy} data-autofocus={(!production && nothing) || undefined} onClick={dismiss}>
            {nothing ? "Close" : "Cancel"}
          </Button>
          {!open ? (
            <Button variant="primary" data-autofocus onClick={() => void connect(profile.id)}>
              Connect to {profile.name}
            </Button>
          ) : (
            !nothing && (
              <Button
                variant="primary"
                data-autofocus={!production || undefined}
                disabled={!ready || busy}
                onClick={() => void undo()}
              >
                {busy && <Spinner />} Put back {plan ? plural(plan.changed, "row") : ""}
              </Button>
            )
          )}
        </>
      }
    >
      <div ref={body} className="flex h-full flex-col gap-3" style={connColor(profile)}>
        <p className="text-muted">
          <span
            aria-hidden
            className={cx("mr-2 inline-block h-3.5 bg-conn align-[-2px]", production ? "hatch w-7" : "w-2")}
          />
          <strong className="font-semibold text-ink">{change.table}</strong> on{" "}
          <strong className="font-semibold text-ink">{profile.name}</strong>
          {production && " (production)"}, saved {when(change.ranAt).toLowerCase()}
        </p>
        {error && <ErrorNotice error={error} />}
        {plan && plan.skipped > 0 && (
          <p className="text-warn">
            {plural(plan.skipped, "row")} changed again after this, so{" "}
            {plan.skipped === 1 ? "it is" : "they are"} left as {plan.skipped === 1 ? "it is" : "they are"}{" "}
            now.
          </p>
        )}
        {open && !plan && !error && <Spinner />}
        {plan && !nothing && (
          <>
            <Sheets sheets={plan.sheets} className="max-h-[56%] shrink-0" />
            <div className="-mb-1.5 flex items-center">
              <h3 className="flex-1 text-12 text-muted">Exactly this SQL will run</h3>
              <Button onClick={() => void save()}>
                <IconFileExport size={15} /> Save as a script
              </Button>
            </div>
            <div className="min-h-0 flex-1 border">
              <Code text={plan.sql.map((s) => `${s};`).join("\n\n")} dialect={profile.engine} />
            </div>
          </>
        )}
        {nothing && <p className="text-muted">There is nothing left to put back.</p>}
        {production && plan && !nothing && (
          <Field label={`Type ${profile.name} to confirm`}>
            {(id) => (
              <input
                id={id}
                data-autofocus
                className="field"
                autoComplete="off"
                value={typed}
                onChange={(e) => setTyped(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && void undo()}
              />
            )}
          </Field>
        )}
      </div>
    </Dialog>
  );
}
