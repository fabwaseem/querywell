# Development

You need Node 24, pnpm, Rust 1.94.1 or newer and the [Tauri requirements](https://tauri.app/start/prerequisites/) for your system. Linux also needs the OpenSSL development files.

```sh
pnpm install
pnpm tauri dev
```

## Checks

```sh
pnpm typecheck
pnpm lint
pnpm headers
pnpm test
cd src-tauri
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The Rust tests use the system's keychain, under the name "Querywell (tests)". On Linux without a desktop, start them inside `dbus-run-session` with an unlocked `gnome-keyring-daemon`.

`.cargo/config.toml` builds with one job at a time. Change it on your own computer if you like, for example with `CARGO_BUILD_JOBS`.

## Tests with real servers

These scripts are for Windows. They start private servers on ports 54341 to 54343, with data in `.fixtures`, and never touch an installed one.

```sh
node tools/pg-fixture.mjs start      # needs the PostgreSQL 18 programs, or set PG_BIN
node tools/mysql-fixture.mjs start   # unpack the zip files into .fixtures/mysql/server and .fixtures/mariadb/server first
cd src-tauri
cargo test -- --include-ignored
```

The last tests used MySQL Community Server 8.4.11 and MariaDB Server 11.8.10, from cdn.mysql.com and archive.mariadb.org. Use `stop` in place of `start` when you are done.

## Tests of the whole app

These need Windows, because they drive the window through WebView2.

```sh
cd src-tauri && cargo build --no-default-features && cd ..
pnpm e2e                    # add --shots for pictures and an accessibility check
node e2e/run.mjs --release  # the same on a release build, without the tests that pick files
node tools/measure.mjs      # start-up time and memory of a release build
```

MySQL and MariaDB tests are skipped when their servers are not running. PostgreSQL is needed.

## Environment variables

| Name | Use |
| --- | --- |
| `QUERYWELL_DATA_DIR` | Keeps data in another folder, with its own passwords |
| `QUERYWELL_TEST_PICK` | Debug builds only: a text file that holds the path the next file dialog returns |

## Dependencies

Run `pnpm notices` after changing one. It writes `THIRD-PARTY.txt` and stops when a licence may not be combined with AGPL-3.0.

The look and its rules are in [DESIGN.md](../DESIGN.md).
