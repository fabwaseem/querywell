// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { useState } from "react";
import { Button, Dialog, ErrorNotice, Field } from "@/components/ui";
import { client } from "@/lib/actions";
import { type AppError, ipc, toError } from "@/lib/ipc";
import { type Dialog as D, dismiss, patchTab, toast } from "@/lib/store";

export function SaveDialog({ item, tab }: Extract<D, { type: "save" }>) {
  const [s, setS] = useState(item);
  const [error, setError] = useState<AppError | null>(null);
  const snippet = s.kind === "snippet";
  const save = async () => {
    try {
      const done = await ipc.putSaved(s);
      if (tab) patchTab(tab, { title: done.name, savedId: done.id });
      client.invalidateQueries({ queryKey: ["saved"] });
      dismiss();
      toast(`Saved ${done.name}`);
    } catch (e) {
      setError(toError(e));
    }
  };
  return (
    <Dialog
      title={snippet ? (s.id ? "Edit snippet" : "New snippet") : "Save query"}
      width={tab ? 400 : 560}
      footer={
        <>
          <Button onClick={dismiss}>Cancel</Button>
          <Button
            variant="primary"
            disabled={!s.name.trim() || (snippet && !s.trigger.trim())}
            onClick={() => void save()}
          >
            Save
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <div className="flex gap-3">
          <Field label="Name" className="flex-1">
            {(id) => (
              <input
                id={id}
                data-autofocus
                className="field"
                value={s.name}
                onFocus={(e) => e.target.select()}
                onChange={(e) => setS({ ...s, name: e.target.value })}
              />
            )}
          </Field>
          {snippet && (
            <Field label="Trigger" className="w-32">
              {(id) => (
                <input
                  id={id}
                  className="field font-mono text-12"
                  value={s.trigger}
                  onChange={(e) => setS({ ...s, trigger: e.target.value.replace(/\W/g, "") })}
                />
              )}
            </Field>
          )}
        </div>
        {!tab && (
          <Field
            label="SQL"
            hint={
              snippet
                ? "Write #{name} where you want to fill something in. Tab moves between them."
                : undefined
            }
          >
            {(id) => (
              <textarea
                id={id}
                rows={10}
                spellCheck={false}
                className="field font-mono text-12"
                value={s.body}
                onChange={(e) => setS({ ...s, body: e.target.value })}
              />
            )}
          </Field>
        )}
        {error && <ErrorNotice error={error} />}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
