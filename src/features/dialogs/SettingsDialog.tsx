// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Button, cx, Dialog, ErrorNotice, Field, Segments, Spinner } from "@/components/ui";
import { client, report } from "@/lib/actions";
import { type AiSettings, type AiStatus, type AppError, ipc, toError } from "@/lib/ipc";
import { dismiss, type Prefs, type SettingsSection, set, setPrefs, show, toast, useStore } from "@/lib/store";
import { keys, vault } from "@/lib/system";
import { zooms } from "../shell/shortcuts";

const sections: [SettingsSection, string][] = [
  ["appearance", "Appearance"],
  ["queries", "Queries"],
  ["assistant", "SQL assistant"],
  ["data", "Your data"],
  ["about", "About"],
];

export function SettingsDialog({ section }: { section: SettingsSection }) {
  const [at, setAt] = useState(section);
  const Page = {
    appearance: Appearance,
    queries: Queries,
    assistant: Assistant,
    data: Data,
    about: About,
  }[at];
  return (
    <Dialog title="Settings" width={720} height={480}>
      <div className="-m-4 flex h-[calc(100%+32px)]">
        <div
          role="tablist"
          aria-label="Settings"
          aria-orientation="vertical"
          className="w-40 shrink-0 border-r bg-surface py-2"
        >
          {sections.map(([id, label]) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={at === id}
              data-autofocus={section === id || undefined}
              className={cx("tree-row h-7! pl-4", at === id && "font-semibold")}
              onClick={() => setAt(id)}
            >
              {label}
            </button>
          ))}
        </div>
        <div role="tabpanel" className="flex min-w-0 flex-1 flex-col items-start gap-5 overflow-auto p-5">
          <Page />
        </div>
      </div>
    </Dialog>
  );
}

function Labelled({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) {
  return (
    <div>
      <div className="mb-1.5 text-muted">{label}</div>
      {children}
      {hint && <p className="mt-1.5 max-w-[52ch] text-12 text-faint">{hint}</p>}
    </div>
  );
}

function Appearance() {
  const { theme, editorSize, zoom } = useStore((s) => s.prefs);
  return (
    <>
      <Labelled label="Theme">
        <Segments
          label="Theme"
          value={theme}
          onChange={(v) => setPrefs({ theme: v })}
          options={[
            { value: "system", label: "Same as the system" },
            { value: "light", label: "Light" },
            { value: "dark", label: "Dark" },
          ]}
        />
      </Labelled>
      <Labelled
        label="Size of everything"
        hint={`${keys("Ctrl+Plus, Ctrl+Minus")} and ${keys("Ctrl+0")} work anywhere.`}
      >
        <Segments
          label="Size of everything"
          value={String(zoom)}
          onChange={(v) => setPrefs({ zoom: Number(v) })}
          options={zooms.map((v) => ({ value: String(v), label: `${v}%` }))}
        />
      </Labelled>
      <Labelled label="Editor text size">
        <Segments
          label="Editor text size"
          value={String(editorSize)}
          onChange={(v) => setPrefs({ editorSize: Number(v) })}
          options={["12", "13", "14", "16", "18"].map((v) => ({ value: v, label: v }))}
        />
      </Labelled>
    </>
  );
}

function Queries() {
  const { rowLimit, keywordCase, preview } = useStore((s) => s.prefs);
  return (
    <>
      <Labelled
        label="Show the rows before an UPDATE or DELETE"
        hint="Querywell tries the statement in a transaction, rolls it back, and shows each row before and after. Joins, scripts and SQL Server run without this."
      >
        <Segments
          label="Show the rows first"
          value={preview}
          onChange={(v: Prefs["preview"]) => setPrefs({ preview: v })}
          options={[
            { value: "always", label: "Always" },
            { value: "production", label: "On production" },
            { value: "never", label: "Never" },
          ]}
        />
      </Labelled>
      <Labelled
        label="Stop loading after"
        hint="Applies to each result and table. “Load all” is always one click away. Rows past 256 MB move to a temporary file, so memory stays low."
      >
        <Segments
          label="Row limit"
          value={String(rowLimit)}
          onChange={(v) => setPrefs({ rowLimit: Number(v) })}
          options={[
            { value: "1000", label: "1,000" },
            { value: "10000", label: "10,000" },
            { value: "100000", label: "100,000" },
            { value: "1000000", label: "1 million" },
            { value: "0", label: "No limit" },
          ]}
        />
      </Labelled>
      <Labelled label="Keywords when formatting">
        <Segments
          label="Keyword case"
          value={keywordCase}
          onChange={(v: Prefs["keywordCase"]) => setPrefs({ keywordCase: v })}
          options={[
            { value: "upper", label: "SELECT" },
            { value: "lower", label: "select" },
            { value: "preserve", label: "As typed" },
          ]}
        />
      </Labelled>
    </>
  );
}

function Assistant() {
  const { data, error } = useQuery({ queryKey: ["ai"], queryFn: ipc.aiStatus });
  if (error) return <ErrorNotice error={toError(error)} />;
  return data ? <AssistantForm key={data.settings.provider} status={data} /> : <Spinner />;
}

function AssistantForm({ status }: { status: AiStatus }) {
  const [s, setS] = useState<AiSettings>(status.settings);
  const [key, setKey] = useState("");
  const [error, setError] = useState<AppError | null>(null);
  const save = async (k: string | null) => {
    setError(null);
    try {
      client.setQueryData(["ai"], await ipc.setAi(s, k));
      setKey("");
      toast(k === "" ? "Key removed" : "Assistant settings saved");
    } catch (e) {
      setError(toError(e));
    }
  };
  const own = s.provider === "compatible";
  const stored = status.hasKey && s.provider === status.settings.provider;
  return (
    <form
      className="flex w-full flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault();
        void save(key || null);
      }}
    >
      <p className="max-w-[60ch] text-muted">
        Optional. Writes SQL from a description, with your own account. Only table and column names and your
        question are sent. Nothing is sent until you ask.
      </p>
      <Segments
        label="Provider"
        value={s.provider}
        onChange={(provider) =>
          setS({
            ...s,
            provider,
            model:
              provider === status.settings.provider
                ? status.settings.model
                : provider === "anthropic"
                  ? "claude-opus-5-6"
                  : "",
          })
        }
        options={[
          { value: "anthropic", label: "Anthropic" },
          { value: "compatible", label: "OpenAI-compatible or local" },
        ]}
      />
      {own && (
        <Field
          label="Address"
          hint="For example http://localhost:11434/v1 for a model running on this computer."
        >
          {(id) => (
            <input
              id={id}
              className="field font-mono text-12"
              spellCheck={false}
              value={s.baseUrl}
              onChange={(e) => setS({ ...s, baseUrl: e.target.value })}
            />
          )}
        </Field>
      )}
      <Field
        label="Model"
        hint={
          own
            ? undefined
            : "Claude Opus 5.6 keeps requests for 30 days under Anthropic's terms. If it declines a request by mistake, Anthropic may answer with another Claude model."
        }
      >
        {(id) => (
          <input
            id={id}
            className="field font-mono text-12"
            spellCheck={false}
            value={s.model}
            onChange={(e) => setS({ ...s, model: e.target.value })}
          />
        )}
      </Field>
      <Field label={own ? "API key, if the server needs one" : "API key"} hint={`Kept in ${vault}.`}>
        {(id) => (
          <input
            id={id}
            type="password"
            autoComplete="off"
            className="field"
            placeholder={stored ? "A key is saved" : ""}
            value={key}
            onChange={(e) => setKey(e.target.value)}
          />
        )}
      </Field>
      {error && <ErrorNotice error={error} />}
      <div className="flex gap-2">
        <Button variant="primary" type="submit" disabled={!s.model.trim() || (own && !s.baseUrl.trim())}>
          Save
        </Button>
        {stored && <Button onClick={() => void save("")}>Remove key</Button>}
      </div>
    </form>
  );
}

function Data() {
  const dir = useStore((s) => s.boot?.dataDir);
  const days = useStore((s) => s.boot?.undoDays ?? 30);
  const keep = async (undoDays: number) => {
    try {
      await ipc.setUndoDays(undoDays);
      set((s) => ({ boot: s.boot && { ...s.boot, undoDays } }));
      client.invalidateQueries({ queryKey: ["changes"] });
    } catch (e) {
      report(e);
    }
  };
  const save = async () => {
    try {
      const path = await ipc.pickSave("json", "querywell-data.json");
      if (!path) return;
      await ipc.exportUserData(path);
      toast("Exported your data", { detail: path });
    } catch (e) {
      report(e);
    }
  };
  return (
    <>
      <Labelled label="Stored on this computer in">
        <p className="selectable font-mono text-12 break-all">{dir}</p>
        <Button className="mt-2" onClick={() => void ipc.openDataFolder().catch(report)}>
          Show the folder
        </Button>
      </Labelled>
      <Labelled
        label="Take it with you"
        hint={`Connections, saved queries, snippets and history as one readable JSON file. Passwords and keys stay in ${vault} and are not included.`}
      >
        <Button onClick={() => void save()}>Export everything…</Button>
      </Labelled>
      <Labelled
        label="Keep the old rows of saved changes"
        hint={"Encrypted for your account, on this computer only. Turning this off deletes what is kept."}
      >
        <Segments
          label="Keep old rows"
          value={String(days)}
          onChange={(v) => void keep(Number(v))}
          options={[
            { value: "0", label: "Off" },
            { value: "7", label: "7 days" },
            { value: "30", label: "30 days" },
            { value: "90", label: "90 days" },
          ]}
        />
      </Labelled>
      <Labelled label="History">
        <Button
          variant="danger"
          onClick={() =>
            show({
              type: "confirm",
              title: "Clear the whole history?",
              body: "Every statement you ran, on every connection, is removed from this computer. Saved queries stay.",
              action: "Clear history",
              danger: true,
              go: () =>
                void ipc
                  .clearHistory(null)
                  .then(() => client.invalidateQueries({ queryKey: ["history"] }), report),
            })
          }
        >
          Clear history
        </Button>
      </Labelled>
    </>
  );
}

function About() {
  const boot = useStore((s) => s.boot);
  return (
    <>
      <div>
        <p className="text-15 font-semibold">Querywell {boot?.version}</p>
        <p className="mt-1 max-w-[56ch] text-muted">
          A database client that shows exactly what the server said. It has no telemetry and contacts only the
          servers you set up.
        </p>
      </div>
      <Button
        onClick={() => {
          dismiss();
          show({ type: "shortcuts" });
        }}
      >
        Keyboard shortcuts
      </Button>
      <div className="flex flex-col gap-1 text-12 text-muted">
        <p>
          Made by Waseem Anjum,{" "}
          <button
            type="button"
            className="underline"
            onClick={() => void ipc.openLink("author").catch(report)}
          >
            fabwaseem.com
          </button>
        </p>
        <p>
          Copyright © 2026 Waseem Anjum. Free software under the GNU AGPL, version 3 only.{" "}
          <button
            type="button"
            className="underline"
            onClick={() => void ipc.openLink("source").catch(report)}
          >
            Source code
          </button>
        </p>
        <p>
          Includes open-source software.{" "}
          <button type="button" className="underline" onClick={() => void ipc.openNotices().catch(report)}>
            Show its licences
          </button>
        </p>
      </div>
    </>
  );
}
