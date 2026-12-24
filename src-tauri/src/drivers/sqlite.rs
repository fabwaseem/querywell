// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

use super::{Canceller, Driver, Flow, Sink};
use crate::core::dialect::Dialect;
use crate::core::sql;
use crate::core::value::{Column, Kind, RowWriter};
use crate::error::{AppError, ErrorKind, Result};
use async_trait::async_trait;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, InterruptHandle, OpenFlags};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub struct Sqlite {
    conn: Connection,
    interrupt: Arc<Interrupt>,
}

struct Interrupt(InterruptHandle);

#[async_trait]
impl Canceller for Interrupt {
    async fn cancel(&self) {
        self.0.interrupt();
    }
}

impl Sqlite {
    pub fn open(path: &str, read_only: bool) -> Result<Self> {
        if path.trim().is_empty() {
            return Err(AppError::input("Choose a SQLite file first."));
        }
        if !Path::new(path).is_file() {
            return Err(AppError::new(
                ErrorKind::Connect,
                "There is no database file at that path.",
            )
            .hint("Check the path. The file may have moved or its drive may be unplugged.")
            .detail(path));
        }
        let access = if read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE
        };
        let conn = Connection::open_with_flags(path, access | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .map_err(|e| error(e, ""))?;
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|e| error(e, ""))?;
        // SQLite reads the file lazily, so ask it something to find out if it is a database.
        conn.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))
            .map_err(|e| error(e, ""))?;
        conn.execute_batch("PRAGMA foreign_keys = ON")
            .map_err(|e| error(e, ""))?;
        if read_only {
            conn.execute_batch("PRAGMA query_only = ON")
                .map_err(|e| error(e, ""))?;
        }
        let interrupt = Arc::new(Interrupt(conn.get_interrupt_handle()));
        Ok(Self { conn, interrupt })
    }

    fn run_blocking(&mut self, text: &str, sink: &mut dyn Sink) -> Result<()> {
        let mut stmt = self.conn.prepare(text).map_err(|e| error(e, text))?;
        if stmt.column_count() == 0 {
            let before = self.conn.total_changes();
            stmt.raw_execute().map_err(|e| error(e, text))?;
            drop(stmt);
            let changed = self.conn.total_changes() - before;
            let dml = sql::judge(text, Dialect::Sqlite).effect == sql::Effect::Write;
            return sink.done(dml.then(|| changed.min(self.conn.changes())));
        }
        let mut columns = stmt
            .columns()
            .map(|c| {
                let t = c.decl_type().unwrap_or("");
                Column::new(c.name(), t.to_lowercase(), declared(t))
            })
            .collect::<Vec<_>>();
        let mut w = RowWriter::default();
        let mut rows = stmt.raw_query();
        let mut next = rows.next().map_err(|e| error(e, text))?;
        // Expressions have no declared type, so the first row decides how they are shown.
        if let Some(row) = next {
            for (i, c) in columns
                .iter_mut()
                .enumerate()
                .filter(|(_, c)| c.type_name.is_empty())
            {
                (c.kind, c.type_name) = match row.get_ref(i).map_err(|e| error(e, text))? {
                    ValueRef::Integer(_) => (Kind::Int, "integer".into()),
                    ValueRef::Real(_) => (Kind::Real, "real".into()),
                    ValueRef::Blob(_) => (Kind::Binary, "blob".into()),
                    ValueRef::Text(_) | ValueRef::Null => (Kind::Text, String::new()),
                };
            }
        }
        let kinds: Vec<Kind> = columns.iter().map(|c| c.kind).collect();
        sink.columns(columns)?;
        while let Some(row) = next {
            w.clear();
            for (i, kind) in kinds.iter().enumerate() {
                match row.get_ref(i).map_err(|e| error(e, text))? {
                    ValueRef::Null => w.null(),
                    ValueRef::Integer(n) => w.text(Kind::Int, &n.to_string()),
                    ValueRef::Real(f) => w.text(Kind::Real, &real(f)),
                    // Text keeps the declared flavour (JSON, dates) but never claims to be a number.
                    ValueRef::Text(t) => {
                        w.text_bytes(if kind.is_numeric() { Kind::Text } else { *kind }, t)
                    }
                    ValueRef::Blob(b) => w.binary(b),
                }
            }
            if sink.row(&w)? == Flow::Stop {
                break;
            }
            next = rows.next().map_err(|e| error(e, text))?;
        }
        drop(rows);
        drop(stmt);
        sink.done(None)
    }
}

/// Shortest text that reads back as the same double, always recognisable as a real.
fn real(f: f64) -> String {
    if f.is_infinite() {
        return if f > 0.0 { "Inf" } else { "-Inf" }.into();
    }
    format!("{f:?}")
}

fn declared(t: &str) -> Kind {
    let t = t.to_ascii_uppercase();
    let has = |s: &str| t.contains(s);
    if has("INT") {
        Kind::Int
    } else if has("JSON") {
        Kind::Json
    } else if has("UUID") || has("GUID") {
        Kind::Uuid
    } else if has("DATETIME") || has("TIMESTAMP") {
        Kind::Datetime
    } else if t == "DATE" {
        Kind::Date
    } else if t == "TIME" {
        Kind::Time
    } else if has("REAL") || has("FLOA") || has("DOUB") {
        Kind::Real
    } else if has("DEC") || has("NUMERIC") || has("MONEY") {
        Kind::Decimal
    } else if has("BLOB") || has("BINARY") {
        Kind::Binary
    } else {
        Kind::Text
    }
}

fn error(e: rusqlite::Error, text: &str) -> AppError {
    use rusqlite::ErrorCode as C;
    let position = match &e {
        rusqlite::Error::SqlInputError { offset, .. } if *offset >= 0 => {
            Some(sql::utf16(text, *offset as usize))
        }
        _ => None,
    };
    let message = match &e {
        rusqlite::Error::SqlInputError { msg, .. } => msg.clone(),
        rusqlite::Error::SqliteFailure(_, Some(m)) => m.clone(),
        other => other.to_string(),
    };
    let err = match e.sqlite_error_code() {
        Some(C::OperationInterrupted) => return AppError::cancelled(),
        Some(C::DatabaseBusy | C::DatabaseLocked) => {
            AppError::new(ErrorKind::Query, "Another program is writing to this database.")
                .hint("Wait for it to finish, or close it, then run this again.")
        }
        Some(C::NotADatabase) => {
            AppError::new(ErrorKind::Connect, "That file is not a SQLite database, or it is encrypted.")
                .hint("Choose a different file. Querywell does not open encrypted SQLite files.")
        }
        Some(C::ReadOnly) => {
            AppError::new(ErrorKind::ReadOnly, "This database is open read-only.")
                .hint("Turn off read-only mode in the connection settings, or check the file's permissions.")
        }
        Some(C::CannotOpen) => AppError::new(ErrorKind::Connect, "SQLite could not open that file.")
            .hint("Check that you have permission to read it."),
        _ => return AppError::new(ErrorKind::Query, message).at(position),
    };
    err.detail(message)
}

#[async_trait]
impl Driver for Sqlite {
    fn dialect(&self) -> Dialect {
        Dialect::Sqlite
    }
    async fn run(&mut self, sql: &str, sink: &mut dyn Sink) -> Result<()> {
        tokio::task::block_in_place(|| self.run_blocking(sql, sink))
    }
    fn canceller(&self) -> Arc<dyn Canceller> {
        self.interrupt.clone()
    }
    fn is_closed(&self) -> bool {
        false
    }
    fn server(&self) -> String {
        format!("SQLite {}", rusqlite::version())
    }
}
