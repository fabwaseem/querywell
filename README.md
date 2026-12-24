<p align="center">
  <img src="assets/logo.png" alt="" width="112">
</p>

<h1 align="center">Querywell</h1>

<p align="center">A database client that shows which rows a change will touch before it is saved, and can take it back afterwards.</p>

<p align="center">
  <a href="https://github.com/fabwaseem/querywell/actions/workflows/ci.yml"><img src="https://github.com/fabwaseem/querywell/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/fabwaseem/querywell/releases"><img src="https://img.shields.io/github/v/release/fabwaseem/querywell?include_prereleases&label=release" alt="Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-AGPL--3.0--only-1c5d9c" alt="Licence: AGPL-3.0-only"></a>
</p>

![An UPDATE shown before it is saved: 41 rows with old and new values, and counts of each kind of change](docs/screenshots/preview.png)

## Why it exists

You run an UPDATE on a real database, and it says "41 rows affected". Were they the right 41? If not, what were the old values?

Querywell answers both. It runs the change inside a transaction, rolls it back and shows you the rows, old and new. In the picture above, eight cancelled orders were about to become refunds. If you do save it, the old rows are kept on your computer, so the change can be undone later.

It works with PostgreSQL, MySQL, MariaDB and SQLite. SQL Server can be connected too, but nobody has tested that yet, and it has no preview or undo.

## What it does

**See a change first.** The preview counts every old and new value, and includes rows in other tables that a DELETE takes with it. If the rows change before you agree, nothing runs.

![A DELETE that also removes 10 linked rows in another table](docs/screenshots/preview-linked.png)

**Undo after saving.** Each change stays ready to undo for 30 days, or up to 90. Rows that were changed again since are left alone. You can also save the undo as an SQL script.

![Taking back a saved change, with the exact SQL](docs/screenshots/undo.png)

**A quick, exact grid.** It streams a million rows. Numbers are shown exactly as the database wrote them, never rounded.

![Query results in the grid](docs/screenshots/query.png)

**An editor that knows your schema.** It completes columns through aliases and subqueries, and writes whole joins from foreign keys.

![Completion offering a whole join](docs/screenshots/completion-join.png)

**Editing in the grid.** Edits wait until you have reviewed them, then run in one transaction.

There is also a relationship diagram, a visual EXPLAIN for PostgreSQL, history, saved queries, snippets, and import and export of CSV, JSON and SQL. Production connections get a red striped edge and ask for their name before every write.

## Download

This is version 0.1.0, the first release. Nobody outside the project has tried it yet. Every file is on the [releases page](https://github.com/fabwaseem/querywell/releases).

| System | File | Needs |
| --- | --- | --- |
| Windows | `Querywell_0.1.0_x64-setup.exe` | Windows 10 (22H2) or 11, 64-bit |
| Linux, macOS | Not supported yet; contributions are welcome | |

The file is **not signed**, so Windows shows a warning. [docs/INSTALL.md](docs/INSTALL.md) explains what to press and how to check your download.

## First steps

1. Open Querywell and press **Try a change that goes wrong**. It uses an invented shop on your own computer.
2. Press Ctrl+Enter. The rows appear, and one of the counts should make you stop.
3. Save it anyway, then press **Undo**.
4. Add your own connection. Mark it as production if it is.

The [user guide](docs/USER_GUIDE.md) covers the rest.

## What works where

Querywell supports Windows. Linux and macOS are not supported yet; contributions are welcome. Code for both is in the repository, but it has never been compiled there.

On Windows, passwords are kept in Credential Manager. SSH tunnels work with a password or key file. Sign-in with an SSH agent, and SQL Server sign-in with your Windows account, have not been tested.

| Database | Tested with | Preview and undo |
| --- | --- | --- |
| PostgreSQL | 18.6 | Yes |
| MySQL | 8.4.11 | Yes, for InnoDB tables without triggers |
| MariaDB | 11.8.10 | Yes, for InnoDB tables without triggers |
| SQLite | 3.55 | Yes |
| SQL Server | **Never tested on a real server** | No |

## Limits worth knowing

- A preview really runs the statement and rolls it back. Triggers fire, sequences move on, and the rows are locked for that moment. What a trigger does outside the database is not rolled back.
- INSERT, MERGE and scripts of several statements run without a preview. Querywell says so when it cannot show a change.
- One change can be undone if it touches at most 10,000 rows or 16 MB, linked rows included, and the table has a key.
- An undo is not a backup. Keep making backups.
- Read-only mode guards against mistakes. It does not replace a database user with fewer rights.

## Privacy

There is no account, no telemetry and no update check. Querywell talks to the database and SSH servers you add, and to an AI service only if you set one up and press **Write SQL**. The full list is in [docs/PRIVACY.md](docs/PRIVACY.md).

## Build it yourself

You need Node 24, pnpm, Rust 1.94.1 or newer and the [Tauri requirements](https://tauri.app/start/prerequisites/) for your system.

```sh
pnpm install
pnpm tauri dev
pnpm tauri build
```

[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) has the checks and the test databases, and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) explains how the code fits together.

## Contributing

Bug reports, ideas and code are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md) and the [roadmap](ROADMAP.md). Report security problems [in private](SECURITY.md).

## Licence

Copyright © 2026 [Waseem Anjum](https://fabwaseem.com/).

Querywell is free software under the [GNU Affero General Public License, version 3 only](LICENSE). It comes without any warranty. The software it includes is listed in [THIRD-PARTY.txt](THIRD-PARTY.txt).
