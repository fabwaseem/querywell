// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

// Private MySQL and MariaDB servers for tests, in .fixtures, on 127.0.0.1 only. No service is installed.
// Usage: node tools/mysql-fixture.mjs start|stop [mysql|mariadb]
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync, openSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "../.fixtures");
const all = {
  mysql: { port: "54342", server: "mysqld.exe", admin: "mysqladmin.exe" },
  mariadb: { port: "54343", server: "mariadbd.exe", admin: "mariadb-admin.exe" },
};
const [action, only] = process.argv.slice(2);

for (const [name, s] of Object.entries(all)) {
  if (only && only !== name) continue;
  const home = join(root, name, "server");
  const data = join(root, name, "data");
  const secret = join(root, name, "password.txt");
  if (!existsSync(join(home, "bin", s.server))) {
    console.log(`${name}: unpack its zip into .fixtures/${name}/server first`);
    continue;
  }
  const admin = (...args) =>
    spawnSync(
      join(home, "bin", s.admin),
      ["--no-defaults", "-h127.0.0.1", `-P${s.port}`, "-utester", ...args],
      {
        env: { ...process.env, MYSQL_PWD: existsSync(secret) ? readFileSync(secret, "utf8") : "" },
        stdio: "ignore",
      },
    ).status === 0;
  if (action === "stop") {
    console.log(`${name}: ${admin("shutdown") ? "stopped" : "was not running"}`);
    continue;
  }
  if (admin("ping")) {
    console.log(`${name}: already on ${s.port}`);
    continue;
  }
  const args = [
    "--no-defaults",
    `--datadir=${data}`,
    `--port=${s.port}`,
    "--bind-address=127.0.0.1",
    "--console",
  ];
  if (name === "mysql") args.push("--mysqlx=OFF");
  if (!existsSync(join(data, "mysql"))) {
    mkdirSync(join(root, name), { recursive: true });
    rmSync(data, { recursive: true, force: true });
    if (name === "mysql")
      execFileSync(join(home, "bin", s.server), [...args, "--initialize-insecure"], { stdio: "ignore" });
    else
      execFileSync(join(home, "bin", "mariadb-install-db.exe"), [`--datadir=${data}`], { stdio: "ignore" });
    const password = randomBytes(12).toString("hex");
    writeFileSync(secret, password);
    // The server runs this once at start. Only the test account is left with a way in.
    const setup = join(root, name, "setup.sql");
    writeFileSync(
      setup,
      `CREATE USER IF NOT EXISTS 'tester'@'%' IDENTIFIED BY '${password}';
GRANT ALL ON *.* TO 'tester'@'%' WITH GRANT OPTION;
ALTER USER 'root'@'localhost' IDENTIFIED BY '${randomBytes(16).toString("hex")}';
CREATE DATABASE IF NOT EXISTS shop;\n`,
    );
    args.push(`--init-file=${setup}`);
  }
  const log = openSync(join(root, name, "server.log"), "w");
  spawn(join(home, "bin", s.server), args, { detached: true, stdio: ["ignore", log, log] }).unref();
  const start = Date.now();
  while (!admin("ping")) {
    if (Date.now() - start > 40_000)
      throw new Error(`${name} did not start; see .fixtures/${name}/server.log`);
    await new Promise((r) => setTimeout(r, 300));
  }
  console.log(`${name}: ready on ${s.port}`);
}
