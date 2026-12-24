// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconAlertTriangle } from "@tabler/icons-react";
import { useState } from "react";
import { Button, Dialog, Field } from "@/components/ui";
import { connColor, report } from "@/lib/actions";
import { plural } from "@/lib/format";
import { ipc, type Risk } from "@/lib/ipc";
import { type Dialog as D, dismiss } from "@/lib/store";

type Of<T extends D["type"]> = Extract<D, { type: T }>;
const then = (f: () => void) => () => {
  dismiss();
  f();
};

export function ConfirmDialog({ title, body, action, danger, go, other }: Of<"confirm">) {
  return (
    <Dialog
      title={title}
      width={420}
      footer={
        <>
          {other && (
            <Button className="mr-auto" onClick={then(other.go)}>
              {other.label}
            </Button>
          )}
          <Button data-autofocus onClick={dismiss}>
            Cancel
          </Button>
          <Button variant={danger ? "danger" : "primary"} onClick={then(go)}>
            {action}
          </Button>
        </>
      }
    >
      <p className="text-muted">{body}</p>
    </Dialog>
  );
}

export const risks: Record<Risk, string> = {
  updateWithoutWhere: "This UPDATE has no WHERE, so it changes every row in the table.",
  deleteWithoutWhere: "This DELETE has no WHERE, so it removes every row in the table.",
  truncate: "TRUNCATE removes every row in the table.",
  drop: "DROP removes the object and everything in it.",
};

export function ConfirmRunDialog({ connection, warnings, go }: Of<"confirmRun">) {
  const production = connection.environment === "production";
  const [typed, setTyped] = useState("");
  const ready = !production || typed.trim() === connection.name.trim();
  return (
    <Dialog
      title={`Run on ${connection.name}?`}
      width={560}
      footer={
        <>
          <Button data-autofocus={!production || undefined} onClick={dismiss}>
            Cancel
          </Button>
          <Button variant="danger" disabled={!ready} onClick={then(go)}>
            Run {plural(warnings.length, "statement")}
          </Button>
        </>
      }
    >
      <div style={connColor(connection)}>
        {production && (
          <p className="mb-3 flex items-center gap-2 font-semibold">
            <span aria-hidden className="hatch h-4 w-7 bg-conn" /> This is a production database.
          </p>
        )}
        <ul className="flex flex-col gap-3">
          {warnings.slice(0, 20).map((w, i) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: a fixed list
            <li key={i}>
              <p className="flex items-start gap-2">
                <IconAlertTriangle size={15} className="mt-0.5 shrink-0 text-warn" />
                {w.risk ? risks[w.risk] : `This ${w.verb} changes the database.`}
              </p>
              <pre
                tabIndex={0}
                className="selectable code-block mt-1.5 max-h-32 overflow-auto border bg-sheet p-2"
              >
                {w.sql}
              </pre>
            </li>
          ))}
        </ul>
        {warnings.length > 20 && (
          <p className="mt-2 text-muted">And {plural(warnings.length - 20, "more statement")}.</p>
        )}
        {production && (
          <Field label={`Type ${connection.name} to confirm`} className="mt-4">
            {(id) => (
              <input
                id={id}
                data-autofocus
                className="field"
                value={typed}
                autoComplete="off"
                onChange={(e) => setTyped(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && ready && then(go)()}
              />
            )}
          </Field>
        )}
      </div>
    </Dialog>
  );
}

export function HostKeyDialog({ host, retry }: Of<"hostKey">) {
  const changed = host.previous !== null;
  const trust = async () => {
    try {
      await ipc.trustHost(host);
      then(retry)();
    } catch (e) {
      report(e);
    }
  };
  return (
    <Dialog
      title={changed ? "The SSH server's key has changed" : "Trust this SSH server?"}
      width={540}
      footer={
        <>
          <Button data-autofocus onClick={dismiss}>
            Cancel
          </Button>
          <Button variant={changed ? "danger" : "primary"} onClick={() => void trust()}>
            {changed ? "Trust the new key" : "Trust and connect"}
          </Button>
        </>
      }
    >
      <p className={changed ? "text-danger" : "text-muted"}>
        {changed
          ? "This can mean the server was rebuilt, or that someone is intercepting the connection. Ask whoever runs the server before you go on."
          : "You have not connected to this server before. Compare the fingerprint with the one its administrator gave you."}
      </p>
      <dl className="mt-3 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1.5 text-12">
        <dt className="text-muted">Server</dt>
        <dd className="selectable font-mono">
          {host.host}:{host.port}
        </dd>
        <dt className="text-muted">Key type</dt>
        <dd className="selectable font-mono">{host.algorithm}</dd>
        <dt className="text-muted">Fingerprint</dt>
        <dd className="selectable font-mono break-all">{host.fingerprint}</dd>
        {host.previous && (
          <>
            <dt className="text-muted">Known before</dt>
            <dd className="selectable font-mono break-all">{host.previous}</dd>
          </>
        )}
      </dl>
    </Dialog>
  );
}
