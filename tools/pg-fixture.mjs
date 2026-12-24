// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

// A private PostgreSQL cluster for tests, in .fixtures/pg on port 54341. It never touches
// an installed server. Usage: node tools/pg-fixture.mjs start|stop
import { execFileSync, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const bin = process.env.PG_BIN ?? "C:/Program Files/PostgreSQL/18/bin";
const root = resolve(import.meta.dirname, "../.fixtures");
const data = join(root, "pg");
const port = "54341";
const run = (exe, args, opts = {}) =>
  execFileSync(join(bin, exe), args, { stdio: ["ignore", "ignore", "inherit"], ...opts });
const running = () =>
  spawnSync(join(bin, "pg_ctl"), ["status", "-D", data], { stdio: "ignore" }).status === 0;

if (process.argv[2] === "stop") {
  if (running()) run("pg_ctl", ["stop", "-D", data, "-m", "fast"]);
} else {
  if (!existsSync(join(data, "PG_VERSION"))) {
    mkdirSync(root, { recursive: true });
    const password = randomBytes(12).toString("hex");
    const pw = join(root, "pg-password.txt");
    writeFileSync(pw, password);
    run("initdb", [
      "-D",
      data,
      "-U",
      "tester",
      "-A",
      "scram-sha-256",
      `--pwfile=${pw}`,
      "-E",
      "UTF8",
      "--locale=C",
    ]);
    const openssl = process.env.OPENSSL ?? "C:/Program Files/Git/usr/bin/openssl.exe";
    execFileSync(
      openssl,
      [
        "req",
        "-new",
        "-x509",
        "-days",
        "3650",
        "-nodes",
        "-newkey",
        "rsa:2048",
        "-subj",
        "/CN=localhost",
        "-addext",
        "subjectAltName=DNS:localhost",
        "-addext",
        "basicConstraints=critical,CA:FALSE",
        "-out",
        join(data, "server.crt"),
        "-keyout",
        join(data, "server.key"),
      ],
      { stdio: "ignore" },
    );
    writeFileSync(
      join(data, "postgresql.auto.conf"),
      `port = ${port}\nlisten_addresses = 'localhost'\nssl = on\nshared_buffers = '64MB'\nfsync = off\n`,
    );
  }
  if (!running()) run("pg_ctl", ["start", "-D", data, "-w", "-l", join(root, "pg.log")]);
  console.log(
    `PostgreSQL is on localhost:${port}, user "tester", password in ${join(root, "pg-password.txt")}`,
  );
  readFileSync(join(root, "pg-password.txt"));
}
