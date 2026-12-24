// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import {
  IconArrowBackUp,
  IconChevronRight,
  IconFileDatabase,
  IconLock,
  IconPlus,
  IconTable,
} from "@tabler/icons-react";
import { Button, ContextMenu, cx, ErrorNotice, Spinner } from "@/components/ui";
import {
  cancelConnect,
  client,
  connColor,
  connect,
  environments,
  openSample,
  openSqlite,
  refreshProfiles,
  report,
  trySampleChange,
} from "@/lib/actions";
import { engineName } from "@/lib/format";
import { type Dialect, ipc, type Profile } from "@/lib/ipc";
import { set, show, useStore } from "@/lib/store";
import { keys, vault } from "@/lib/system";

/** The first screen's list: pick an engine and the form opens ready for it. */
const engines: [Dialect, string, string][] = [
  ["postgres", "PostgreSQL", "postgres://user@host:5432/database"],
  ["mysql", "MySQL and MariaDB", "mysql://user@host:3306/database"],
  ["mssql", "SQL Server", "sqlserver://user@host:1433/database"],
  ["sqlite", "SQLite", "C:\\data\\app.db"],
];

const where = (p: Profile) =>
  p.engine === "sqlite"
    ? p.target.path
    : `${p.target.user ? `${p.target.user}@` : ""}${p.target.host}:${p.target.port}${p.target.database ? `/${p.target.database}` : ""}`;

export function removeConnection(p: Profile) {
  show({
    type: "confirm",
    title: `Delete ${p.name}?`,
    body: `The connection and its saved passwords are removed from this computer. ${p.engine === "sqlite" && !p.sample ? "The database file itself stays where it is." : p.sample ? "The sample file stays in the data folder." : "The database is not touched."}`,
    action: "Delete connection",
    danger: true,
    go: () =>
      void ipc
        .deleteConnection(p.id)
        .then(() => {
          client.removeQueries({ queryKey: [p.id] });
          set((s) => ({
            open: s.open.filter((o) => o.id !== p.id),
            tabs: s.tabs.filter((t) => t.connection !== p.id),
          }));
          return refreshProfiles();
        })
        .catch(report),
  });
}

export function Welcome() {
  const profiles = useStore((s) => s.profiles);
  const open = useStore((s) => s.open);
  const connecting = useStore((s) => s.connecting);
  const failure = useStore((s) => s.connectError);
  const sample = profiles.some((p) => p.sample);
  return (
    <main className="flex min-h-0 flex-1 flex-col overflow-auto bg-surface">
      <div className="mx-auto flex w-full max-w-[860px] flex-1 flex-col px-8 pt-[9vh] pb-8">
        <h1 className="text-20">{profiles.length ? "Connections" : "Connect to a database"}</h1>
        {!profiles.length && (
          <p className="mt-1 max-w-[60ch] text-muted">
            PostgreSQL, MySQL, MariaDB, SQL Server and SQLite. Passwords go to {vault}. Nothing leaves this
            computer except your own queries.
          </p>
        )}
        {!!profiles.length && (
          <div className="mt-5 flex flex-wrap gap-2">
            <Button
              variant="primary"
              title={keys("Ctrl+Shift+N")}
              onClick={() => show({ type: "connection", profile: null })}
            >
              <IconPlus size={15} /> New connection
            </Button>
            <Button onClick={() => void openSqlite()}>
              <IconFileDatabase size={15} /> Open a SQLite file
            </Button>
            {!sample && (
              <Button onClick={() => void openSample()}>
                <IconTable size={15} /> Try the sample database
              </Button>
            )}
          </div>
        )}
        {!profiles.length && (
          <ul className="mt-6 border-t" aria-label="Connect to">
            {engines.map(([engine, name, address]) => (
              <li key={engine} className="border-b">
                <button
                  type="button"
                  className="group flex w-full items-center gap-4 py-2.5 pr-3 pl-3 text-left hover:bg-hover"
                  onClick={() =>
                    engine === "sqlite"
                      ? void openSqlite()
                      : show({ type: "connection", profile: null, engine })
                  }
                >
                  <span className="w-44 shrink-0 font-semibold">{name}</span>
                  <span className="min-w-0 flex-1 truncate font-mono text-12 text-muted">{address}</span>
                  <IconChevronRight size={15} className="shrink-0 text-faint group-hover:text-ink" />
                </button>
              </li>
            ))}
          </ul>
        )}
        {!profiles.length && (
          <section className="mt-9" aria-labelledby="try-it">
            <h2 id="try-it" className="text-15">
              See an UPDATE before it counts
            </h2>
            <p className="mt-1 max-w-[60ch] text-muted">
              Querywell runs a change, rolls it back and shows you every row, old and new. Nothing is saved
              until you agree, and a saved change can be undone. Try it on a sample shop kept on this
              computer.
            </p>
            <div className="mt-3 flex flex-wrap gap-2">
              <Button onClick={() => void trySampleChange()}>
                <IconArrowBackUp size={15} /> Try a change that goes wrong
              </Button>
              <Button onClick={() => void openSample()}>
                <IconTable size={15} /> Try the sample database
              </Button>
            </div>
          </section>
        )}
        {!!profiles.length && (
          <ul className="mt-6 border-t">
            {profiles.map((p) => {
              const on = open.some((o) => o.id === p.id);
              const failed = failure?.id === p.id ? failure.error : null;
              return (
                <li key={p.id} className="border-b" style={connColor(p)}>
                  <ContextMenu
                    items={() => [
                      { label: on ? "Show" : "Connect", onSelect: () => void connect(p.id) },
                      { label: "Edit…", onSelect: () => show({ type: "connection", profile: p }) },
                      {
                        label: "Duplicate…",
                        onSelect: () =>
                          show({
                            type: "connection",
                            profile: { ...p, id: "", name: `${p.name} copy`, sample: false },
                          }),
                      },
                      null,
                      { label: "Delete…", danger: true, onSelect: () => removeConnection(p) },
                    ]}
                  >
                    <div className="group flex items-stretch hover:bg-hover">
                      <span
                        aria-hidden
                        className={cx("w-[6px] shrink-0 bg-conn", p.environment === "production" && "hatch")}
                      />
                      <button
                        type="button"
                        className="flex min-w-0 flex-1 items-center gap-4 px-3 py-2 text-left"
                        disabled={connecting !== null}
                        onClick={() => void connect(p.id)}
                      >
                        <span className="min-w-0 flex-1">
                          <span className="flex items-center gap-2 font-semibold">
                            <span className="truncate">{p.name}</span>
                            {p.readOnly && (
                              <IconLock size={13} className="text-muted" aria-label="Read-only" />
                            )}
                          </span>
                          <span className="block truncate font-mono text-12 text-faint">{where(p)}</span>
                        </span>
                        <span className="w-24 text-12 text-muted">{engineName[p.engine]}</span>
                        <span
                          className={cx(
                            "w-24 text-12",
                            p.environment === "production" ? "font-bold text-conn" : "text-muted",
                          )}
                        >
                          {environments[p.environment]}
                        </span>
                        <span className="w-20 text-right text-12 text-muted">
                          {connecting === p.id ? "Connecting" : on ? "Connected" : ""}
                        </span>
                      </button>
                      {connecting === p.id ? (
                        <button
                          type="button"
                          className="flex items-center gap-2 px-3 text-muted hover:text-ink"
                          onClick={cancelConnect}
                        >
                          <Spinner /> Cancel
                        </button>
                      ) : (
                        <button
                          type="button"
                          className="px-3 text-muted opacity-0 group-hover:opacity-100 hover:text-ink focus-visible:opacity-100"
                          onClick={() => show({ type: "connection", profile: p })}
                        >
                          Edit
                        </button>
                      )}
                    </div>
                  </ContextMenu>
                  {failed && (
                    <div className="pb-3 pl-[18px]">
                      <ErrorNotice
                        error={failed}
                        action={
                          <>
                            <Button onClick={() => void connect(p.id)}>Try again</Button>
                            <Button onClick={() => show({ type: "connection", profile: p })}>
                              Edit connection
                            </Button>
                          </>
                        }
                      />
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </main>
  );
}
