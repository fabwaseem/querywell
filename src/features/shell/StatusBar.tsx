// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconLock } from "@tabler/icons-react";
import { useEffect, useState } from "react";
import { cx } from "@/components/ui";
import { environments } from "@/lib/actions";
import { duration, engineName, plural } from "@/lib/format";
import { idle, useFront, useProfile, useStore } from "@/lib/store";
import { useSelectionText } from "../grid/selection";

export function StatusBar() {
  const active = useStore((s) => s.active);
  const profile = useProfile(active);
  const server = useStore((s) => s.open.find((o) => o.id === active)?.server);
  const tab = useFront();
  const run = useStore((s) => (tab ? s.runs[tab.id] : undefined)) ?? idle;
  const selection = useSelectionText();
  if (!profile) return null;
  const result = typeof run.active === "number" ? run.results[run.active] : undefined;
  const t = profile.target;
  return (
    <footer className="flex h-6 shrink-0 items-center gap-4 overflow-hidden border-t bg-ground px-3 text-12 whitespace-nowrap text-muted">
      <span
        className={cx(
          "flex items-center gap-1.5",
          profile.environment === "production" && "font-semibold text-ink",
        )}
      >
        <span aria-hidden className="size-2 bg-conn" />
        {environments[profile.environment]}
      </span>
      {profile.readOnly && (
        <span className="flex items-center gap-1">
          <IconLock size={12} /> Read-only
        </span>
      )}
      <span className="truncate">
        {server ?? engineName[profile.engine]}
        {profile.engine !== "sqlite" &&
          ` on ${t.host}:${t.port}${t.ssh.enabled ? ` through ${t.ssh.host}` : ""}`}
      </span>
      {run.inTransaction && <span className="font-semibold text-warn">Transaction open</span>}
      <span className="flex-1" />
      {selection && <span>{selection}</span>}
      {run.running ? (
        <Clock since={run.startedAt} rows={result?.rows} />
      ) : result ? (
        <span>
          {result.visible !== result.rows
            ? `${plural(result.visible, "row")} of ${result.rows.toLocaleString("en-US")}`
            : plural(result.rows, "row")}
          {result.state === "limited" && ", more on the server"} in {duration(result.elapsedMs)}
        </span>
      ) : null}
    </footer>
  );
}

function Clock({ since, rows }: { since: number; rows?: number }) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 100);
    return () => clearInterval(t);
  }, []);
  return (
    <span className="font-mono">
      {rows ? `${plural(rows, "row")}, ` : ""}
      {((now - since) / 1000).toFixed(1)} s
    </span>
  );
}
