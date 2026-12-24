# Architecture

Querywell is a [Tauri](https://tauri.app/) app: a Rust program with a React page as its window.

```
src/                     the page
  lib/ipc.ts             every command the page can call
  lib/system.ts          what differs between Windows, Linux and macOS
  features/              one folder for each part of the screen
src-tauri/src/
  commands/              thin layer for Tauri
  service/               connections, runs, preview and undo, import and export
  core/                  logic without input or output, with unit tests
  drivers/               one file for each database, behind one trait
  platform/              code that depends on the operating system
e2e/                     tests that drive the real app on Windows
```

## Values

A number travels as text from the server to the screen and to files. JavaScript never turns one into a float. Results are kept in Rust in packed chunks. The page asks only for the rows it shows. Past 256 MB they move to a temporary file.

## Preview and undo

This lives in `service/guard.rs`, with the logic in `core/undo.rs`.

1. `core/sql.rs` reads the statement and finds its table and WHERE part. Anything it does not fully understand is refused, with a reason.
2. In a transaction, the matching rows are read and locked, and foreign keys are followed to rows that will go too.
3. The statement runs. The rows are read again by key.
4. The transaction is rolled back. The page shows the difference.
5. When you agree, the same steps run again. If the rows are not the same as in the preview, it is rolled back.
6. After the commit, old and new rows are encrypted and stored.

An undo builds statements from the stored rows. Each one also checks the values that the change left behind, so newer work is never overwritten.

## Secrets

Passwords are in the system's own keychain (`service/vault.rs`). Stored rows are encrypted with DPAPI on Windows. Elsewhere it is AES-256-GCM with a key that is kept in the keychain (`platform/`).

## The page has few rights

The content security policy allows only the app's own scripts. The page cannot read files, start programs or open addresses. It can only call the commands in `src-tauri/src/commands`, and a file only after you chose it in a dialog.
