// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import type { Dialect, Target, TlsMode } from "./ipc";

export const defaultPort: Record<Dialect, number> = { sqlite: 0, postgres: 5432, mysql: 3306, mssql: 1433 };

export const emptyTarget = (engine: Dialect): Target => ({
  path: "",
  host: engine === "sqlite" ? "" : "localhost",
  port: defaultPort[engine],
  user: "",
  database: "",
  tls: "prefer",
  caPath: "",
  windowsAuth: false,
  ssh: { enabled: false, host: "", port: 22, user: "", auth: "password", keyPath: "" },
});

const schemes: Record<string, Dialect> = {
  postgres: "postgres",
  postgresql: "postgres",
  mysql: "mysql",
  mariadb: "mysql",
  mssql: "mssql",
  sqlserver: "mssql",
};
const modes: Record<string, TlsMode> = {
  disable: "disable",
  disabled: "disable",
  allow: "prefer",
  prefer: "prefer",
  preferred: "prefer",
  require: "require",
  required: "require",
  true: "require",
  "verify-ca": "verify",
  "verify-full": "verify",
  verify_ca: "verify",
  verify_identity: "verify",
};

/** Reads `postgres://user:password@host:port/database?sslmode=…` and its relatives. */
export function parseUrl(text: string): { engine: Dialect; target: Target; password: string } | null {
  const m =
    /^\s*([a-z]+):\/\/(?:([^:@/]*)(?::([^@/]*))?@)?(\[[^\]]+\]|[^:/?#]*)(?::(\d+))?(?:\/([^?#]*))?(?:\?(\S*))?\s*$/i.exec(
      text,
    );
  const engine = m?.[1] && schemes[m[1].toLowerCase()];
  if (!m || !engine) return null;
  let part: (s?: string) => string;
  try {
    part = (s = "") => decodeURIComponent(s);
    const q = new URLSearchParams(m[7]);
    const mode = modes[(q.get("sslmode") ?? q.get("ssl-mode") ?? q.get("ssl") ?? "").toLowerCase()];
    return {
      engine,
      password: part(m[3]),
      target: {
        ...emptyTarget(engine),
        host: part(m[4]).replace(/^\[|\]$/g, "") || "localhost",
        port: m[5] ? Number(m[5]) : defaultPort[engine],
        user: part(m[2]),
        database: part(m[6]),
        tls: mode ?? "prefer",
      },
    };
  } catch {
    return null;
  }
}
