// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Button, Check, Dialog, ErrorNotice, Field, Spinner } from "@/components/ui";
import { type AppError, ipc, type TableRef, toError } from "@/lib/ipc";
import { useCatalog } from "@/lib/queries";
import { dismiss, get, show } from "@/lib/store";
import { currentView } from "../editor/registry";

/** Writes SQL into the editor. It never runs it. */
export function AssistantDialog({ tab: id }: { tab: string }) {
  const connection = get().tabs.find((t) => t.id === id)?.connection ?? "";
  const status = useQuery({ queryKey: ["ai"], queryFn: ipc.aiStatus });
  const { data: catalog } = useCatalog(connection);
  const [question, setQuestion] = useState("");
  const [choose, setChoose] = useState(false);
  const [picked, setPicked] = useState<TableRef[]>([]);
  const [seeing, setSeeing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<AppError | null>(null);
  const tables = choose ? picked : [];
  const preview = useQuery({
    queryKey: [connection, "ai-preview", tables],
    queryFn: () => ipc.aiPreview(connection, tables),
    enabled: seeing,
  });
  const all = catalog?.schemas.flatMap((s) => s.tables.map((t): TableRef => [s.name, t.name])) ?? [];
  const s = status.data;
  const ready = s && (s.hasKey || s.settings.provider === "compatible");

  const go = async () => {
    setBusy(true);
    setError(null);
    try {
      const sql = await ipc.aiGenerate(connection, question, tables);
      const v = currentView();
      dismiss();
      if (!v) return;
      const end = v.state.doc.length;
      const lead = end ? (v.state.doc.toString().endsWith("\n") ? "\n" : "\n\n") : "";
      v.dispatch({
        changes: { from: end, insert: `${lead}${sql}\n` },
        selection: { anchor: end + lead.length, head: end + lead.length + sql.length },
        scrollIntoView: true,
      });
      setTimeout(() => v.focus());
    } catch (e) {
      setError(toError(e));
    }
    setBusy(false);
  };
  return (
    <Dialog
      title="Ask for SQL"
      width={580}
      busy={busy}
      footer={
        ready ? (
          <>
            <span className="mr-auto text-12 text-muted">
              The SQL goes into the editor. You decide whether to run it.
            </span>
            <Button
              variant="primary"
              disabled={busy || !question.trim() || (choose && !picked.length)}
              onClick={() => void go()}
            >
              {busy && <Spinner />} {busy ? "Writing" : "Write SQL"}
            </Button>
          </>
        ) : (
          <Button
            variant="primary"
            data-autofocus
            onClick={() => {
              dismiss();
              show({ type: "settings", section: "assistant" });
            }}
          >
            Set up the assistant
          </Button>
        )
      }
    >
      {status.error ? (
        <ErrorNotice error={toError(status.error)} />
      ) : !s ? (
        <Spinner />
      ) : !ready ? (
        <p className="text-muted">
          Describe what you want and a language model writes the query. It needs your own API key, or a model
          running on your PC. Only table and column names are sent, never the rows in your tables.
        </p>
      ) : (
        <div className="flex flex-col gap-3">
          <Field label="What do you want to know?">
            {(fid) => (
              <textarea
                id={fid}
                data-autofocus
                rows={3}
                className="field"
                value={question}
                placeholder="Orders placed last month that have not shipped, by region"
                onChange={(e) => setQuestion(e.target.value)}
                onKeyDown={(e) =>
                  e.key === "Enter" && (e.ctrlKey || e.metaKey) && question.trim() && void go()
                }
              />
            )}
          </Field>
          <Check
            label="Send only some tables"
            checked={choose}
            onChange={(e) => setChoose(e.target.checked)}
          />
          {choose && (
            <div className="max-h-40 overflow-auto border bg-sheet p-2">
              {all.map((t) => (
                <Check
                  key={t.join(".")}
                  label={(catalog?.schemas.length ?? 0) > 1 ? t.join(".") : t[1]}
                  checked={picked.some((x) => x.join(".") === t.join("."))}
                  onChange={(e) =>
                    setPicked(
                      e.target.checked ? [...picked, t] : picked.filter((x) => x.join(".") !== t.join(".")),
                    )
                  }
                />
              ))}
            </div>
          )}
          <details onToggle={(e) => setSeeing(e.currentTarget.open)}>
            <summary className="w-fit text-muted hover:text-ink">
              See what is sent to <span className="font-mono text-12">{s.destination}</span>
            </summary>
            <pre
              tabIndex={0}
              className="selectable code-block mt-2 max-h-52 overflow-auto border bg-sheet p-2"
            >
              {preview.data ?? "Reading the schema"}
            </pre>
            <p className="mt-1 text-12 text-faint">
              This, your question, and the name of the database type. Column defaults, comments and rows are
              never sent.
            </p>
          </details>
          {error && <ErrorNotice error={error} />}
        </div>
      )}
    </Dialog>
  );
}
