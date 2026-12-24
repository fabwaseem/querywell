// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Querywell's own data: connections, history, saved queries and settings. Secrets are
//! never stored here.
use crate::core::dialect::Dialect;
use crate::drivers::Target;
use crate::error::{AppError, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Db {
    conn: Mutex<Connection>,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    /// Empty when the connection has not been saved yet.
    pub id: String,
    pub name: String,
    pub engine: Dialect,
    pub color: String,
    /// `development`, `staging` or `production`.
    pub environment: String,
    pub read_only: bool,
    pub target: Target,
    #[serde(default)]
    pub sample: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItem {
    pub id: i64,
    pub connection_id: Option<String>,
    pub connection_name: String,
    pub sql: String,
    /// Milliseconds since 1970.
    pub ran_at: i64,
    pub duration_ms: i64,
    pub rows: Option<i64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub id: String,
    pub name: String,
    pub body: String,
    /// `query` or `snippet`.
    pub kind: String,
    /// Typed to insert a snippet, such as `sel`.
    #[serde(default)]
    pub trigger: String,
    #[serde(default)]
    pub updated_at: i64,
}

const MIGRATIONS: &[&str] = &[
    "CREATE TABLE connections (
        id TEXT PRIMARY KEY, name TEXT NOT NULL, engine TEXT NOT NULL, color TEXT NOT NULL,
        environment TEXT NOT NULL, read_only INTEGER NOT NULL, target TEXT NOT NULL,
        sample INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL);
     CREATE TABLE host_keys (
        host TEXT NOT NULL, port INTEGER NOT NULL, algorithm TEXT NOT NULL, fingerprint TEXT NOT NULL,
        trusted_at INTEGER NOT NULL, PRIMARY KEY (host, port));
     CREATE TABLE history (
        id INTEGER PRIMARY KEY, connection_id TEXT, connection_name TEXT NOT NULL, sql TEXT NOT NULL,
        ran_at INTEGER NOT NULL, duration_ms INTEGER NOT NULL, rows INTEGER, error TEXT);
     CREATE INDEX history_ran_at ON history (ran_at DESC);
     CREATE TABLE saved (
        id TEXT PRIMARY KEY, name TEXT NOT NULL, body TEXT NOT NULL, kind TEXT NOT NULL,
        trigger TEXT NOT NULL DEFAULT '', updated_at INTEGER NOT NULL);
     CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
     INSERT INTO saved VALUES
        ('snippet-sel', 'Select from table', 'SELECT * FROM ${table} WHERE ${condition} LIMIT 100;', 'snippet', 'sel', 0),
        ('snippet-cte', 'Common table expression', 'WITH ${name} AS (\n    ${query}\n)\nSELECT * FROM ${name};', 'snippet', 'cte', 0),
        ('snippet-upd', 'Update with condition', 'UPDATE ${table}\nSET ${column} = ${value}\nWHERE ${condition};', 'snippet', 'upd', 0),
        ('snippet-dup', 'Find duplicates', 'SELECT ${column}, count(*) AS copies\nFROM ${table}\nGROUP BY ${column}\nHAVING count(*) > 1\nORDER BY copies DESC;', 'snippet', 'dup', 0);",
    "CREATE TABLE changes (
        id INTEGER PRIMARY KEY AUTOINCREMENT, connection_id TEXT NOT NULL, connection_name TEXT NOT NULL,
        schema TEXT NOT NULL, tbl TEXT NOT NULL, verb TEXT NOT NULL, sql TEXT NOT NULL,
        ran_at INTEGER NOT NULL, rows INTEGER NOT NULL, linked INTEGER NOT NULL, undone_at INTEGER, data BLOB NOT NULL);",
];

/// A saved change that can still be taken back.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub id: i64,
    pub connection_id: String,
    pub connection_name: String,
    pub schema: String,
    pub table: String,
    /// `UPDATE`, `DELETE`, `EDIT` for the grid, or `UNDO`.
    pub verb: String,
    pub sql: String,
    pub ran_at: i64,
    pub rows: i64,
    /// Rows in other tables that changed with them.
    pub linked: i64,
    pub undone_at: Option<i64>,
}

/// All kept rows together stay under this size. The oldest go first.
const CHANGES_BYTES: i64 = 256 * 1024 * 1024;

const HISTORY_KEEP: i64 = 20_000;

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl Db {
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join("querywell.db");
        let mut conn = Connection::open(&path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        migrate(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            path,
        })
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        // A panic while holding the lock cannot leave SQLite half-written, so carry on.
        self.conn.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn profiles(&self) -> Result<Vec<Profile>> {
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT id, name, engine, color, environment, read_only, target, sample FROM connections ORDER BY created_at",
        )?;
        let rows = st.query_map([], |r| {
            Ok((
                Profile {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    engine: Dialect::Sqlite,
                    color: r.get(3)?,
                    environment: r.get(4)?,
                    read_only: r.get(5)?,
                    target: Target::default(),
                    sample: r.get(7)?,
                },
                r.get::<_, String>(2)?,
                r.get::<_, String>(6)?,
            ))
        })?;
        rows.map(|r| {
            let (mut p, engine, target) = r?;
            p.engine = serde_json::from_value(serde_json::Value::String(engine))?;
            p.target = serde_json::from_str(&target)?;
            Ok(p)
        })
        .collect()
    }

    pub fn profile(&self, id: &str) -> Result<Profile> {
        self.profiles()?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| {
                AppError::input("That connection no longer exists.")
                    .hint("Choose another from the list.")
            })
    }

    pub fn save_profile(&self, p: &Profile) -> Result<()> {
        let engine = serde_json::to_value(p.engine)?;
        self.conn().execute(
            "INSERT INTO connections (id, name, engine, color, environment, read_only, target, sample, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (id) DO UPDATE SET name = ?2, engine = ?3, color = ?4, environment = ?5,
             read_only = ?6, target = ?7",
            params![
                p.id,
                p.name,
                engine.as_str(),
                p.color,
                p.environment,
                p.read_only,
                serde_json::to_string(&p.target)?,
                p.sample,
                now()
            ],
        )?;
        Ok(())
    }

    pub fn delete_profile(&self, id: &str) -> Result<()> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM changes WHERE connection_id = ?1", [id])?;
        tx.execute("DELETE FROM connections WHERE id = ?1", [id])?;
        Ok(tx.commit()?)
    }

    /// Keeps a change and lets go of old ones: past `since`, past `most`, or over the size limit.
    pub fn add_change(&self, c: &Change, data: &[u8], since: i64) -> Result<i64> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO changes (connection_id, connection_name, schema, tbl, verb, sql, ran_at, rows, linked, data)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![c.connection_id, c.connection_name, c.schema, c.table, c.verb, c.sql, c.ran_at, c.rows, c.linked, data],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "DELETE FROM changes WHERE ran_at < ?1
             OR id IN (SELECT id FROM (SELECT id, sum(length(data)) OVER (ORDER BY id DESC) AS total
                FROM changes) WHERE total > ?2 AND id <> ?3)",
            params![since, CHANGES_BYTES, id],
        )?;
        tx.commit()?;
        Ok(id)
    }

    pub fn changes(&self, connection: Option<&str>) -> Result<Vec<Change>> {
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT id, connection_id, connection_name, schema, tbl, verb, sql, ran_at, rows, linked, undone_at
             FROM changes WHERE ?1 IS NULL OR connection_id = ?1 ORDER BY id DESC LIMIT 1000",
        )?;
        let rows = st.query_map([connection], |r| {
            Ok(Change {
                id: r.get(0)?,
                connection_id: r.get(1)?,
                connection_name: r.get(2)?,
                schema: r.get(3)?,
                table: r.get(4)?,
                verb: r.get(5)?,
                sql: r.get(6)?,
                ran_at: r.get(7)?,
                rows: r.get(8)?,
                linked: r.get(9)?,
                undone_at: r.get(10)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn change_data(&self, id: i64) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn()
            .query_row("SELECT data FROM changes WHERE id = ?1", [id], |r| r.get(0))
            .optional()?)
    }

    pub fn mark_undone(&self, id: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE changes SET undone_at = ?2 WHERE id = ?1",
            params![id, now()],
        )?;
        Ok(())
    }

    /// Forgets one change, all of them, or those made before a time.
    pub fn forget_changes(&self, id: Option<i64>, before: i64) -> Result<()> {
        let c = self.conn();
        // The old rows must not stay readable in the free pages of the file.
        c.pragma_update(None, "secure_delete", "ON")?;
        c.execute(
            "DELETE FROM changes WHERE (?1 IS NULL OR id = ?1) AND ran_at < ?2",
            params![id, before],
        )?;
        Ok(())
    }

    pub fn host_key(&self, host: &str, port: u16) -> Result<Option<String>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT fingerprint FROM host_keys WHERE host = ?1 AND port = ?2",
                params![host, port],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn trust_host(
        &self,
        host: &str,
        port: u16,
        algorithm: &str,
        fingerprint: &str,
    ) -> Result<()> {
        self.conn().execute(
            "INSERT OR REPLACE INTO host_keys VALUES (?1, ?2, ?3, ?4, ?5)",
            params![host, port, algorithm, fingerprint, now()],
        )?;
        Ok(())
    }

    pub fn add_history(&self, h: &HistoryItem) -> Result<()> {
        let c = self.conn();
        c.execute(
            "INSERT INTO history (connection_id, connection_name, sql, ran_at, duration_ms, rows, error)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![h.connection_id, h.connection_name, h.sql, h.ran_at, h.duration_ms, h.rows, h.error],
        )?;
        c.execute(
            "DELETE FROM history WHERE id <= (SELECT max(id) FROM history) - ?1",
            [HISTORY_KEEP],
        )?;
        Ok(())
    }

    pub fn history(
        &self,
        search: &str,
        before: Option<i64>,
        limit: u32,
    ) -> Result<Vec<HistoryItem>> {
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT id, connection_id, connection_name, sql, ran_at, duration_ms, rows, error FROM history
             WHERE (?1 = '' OR instr(lower(sql), lower(?1)) > 0 OR instr(lower(connection_name), lower(?1)) > 0)
             AND id < ?2 ORDER BY id DESC LIMIT ?3",
        )?;
        let rows = st.query_map(
            params![search.trim(), before.unwrap_or(i64::MAX), limit],
            |r| {
                Ok(HistoryItem {
                    id: r.get(0)?,
                    connection_id: r.get(1)?,
                    connection_name: r.get(2)?,
                    sql: r.get(3)?,
                    ran_at: r.get(4)?,
                    duration_ms: r.get(5)?,
                    rows: r.get(6)?,
                    error: r.get(7)?,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn clear_history(&self, id: Option<i64>) -> Result<()> {
        match id {
            Some(id) => self
                .conn()
                .execute("DELETE FROM history WHERE id = ?1", [id])?,
            None => self.conn().execute("DELETE FROM history", [])?,
        };
        Ok(())
    }

    pub fn saved(&self) -> Result<Vec<Saved>> {
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT id, name, body, kind, trigger, updated_at FROM saved ORDER BY lower(name)",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Saved {
                id: r.get(0)?,
                name: r.get(1)?,
                body: r.get(2)?,
                kind: r.get(3)?,
                trigger: r.get(4)?,
                updated_at: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn put_saved(&self, s: &Saved) -> Result<()> {
        self.conn().execute(
            "INSERT OR REPLACE INTO saved VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![s.id, s.name, s.body, s.kind, s.trigger, now()],
        )?;
        Ok(())
    }

    pub fn delete_saved(&self, id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM saved WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn()
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: Option<&str>) -> Result<()> {
        match value {
            Some(v) => self.conn().execute(
                "INSERT OR REPLACE INTO settings VALUES (?1, ?2)",
                params![key, v],
            )?,
            None => self
                .conn()
                .execute("DELETE FROM settings WHERE key = ?1", [key])?,
        };
        Ok(())
    }
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let version: usize = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > MIGRATIONS.len() {
        return Err(
            AppError::internal("This data file was made by a newer version of Querywell.")
                .hint("Update Querywell, then open it again. Your data has not been changed."),
        );
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", i + 1)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_and_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path()).unwrap();
        let p = Profile {
            id: "a".into(),
            name: "Prod".into(),
            engine: Dialect::Postgres,
            color: "red".into(),
            environment: "production".into(),
            read_only: true,
            target: Target {
                host: "h".into(),
                port: 5432,
                ..Default::default()
            },
            sample: false,
        };
        db.save_profile(&p).unwrap();
        db.save_profile(&Profile {
            name: "Renamed".into(),
            ..p
        })
        .unwrap();
        let back = db.profiles().unwrap();
        assert_eq!(
            (back.len(), back[0].name.as_str(), back[0].target.port),
            (1, "Renamed", 5432)
        );
        assert_eq!(back[0].engine, Dialect::Postgres);

        for i in 0..3 {
            db.add_history(&HistoryItem {
                id: 0,
                connection_id: None,
                connection_name: "x".into(),
                sql: format!("SELECT {i}_%"),
                ran_at: 0,
                duration_ms: 1,
                rows: None,
                error: None,
            })
            .unwrap();
        }
        assert_eq!(
            db.history("select 1_%", None, 10).unwrap().len(),
            1,
            "search is literal, not a pattern"
        );
        assert_eq!(db.history("", None, 2).unwrap().len(), 2);
        assert_eq!(db.saved().unwrap().len(), 4);
        assert_eq!(db.host_key("h", 22).unwrap(), None);
        drop(db);
        // Opening again must not repeat a migration.
        assert_eq!(Db::open(dir.path()).unwrap().profiles().unwrap().len(), 1);
    }

    #[test]
    fn brings_an_older_file_up_to_date() {
        let dir = tempfile::tempdir().unwrap();
        let c = Connection::open(dir.path().join("querywell.db")).unwrap();
        c.execute_batch(MIGRATIONS[0]).unwrap();
        c.execute(
            "INSERT INTO connections (id, name, engine, color, environment, read_only, target, created_at) \
             VALUES ('a', 'Old', 'sqlite', 'teal', 'development', 0, '{}', 1)",
            [],
        )
        .unwrap();
        c.pragma_update(None, "user_version", 1).unwrap();
        drop(c);
        let db = Db::open(dir.path()).unwrap();
        assert!(db.changes(None).unwrap().is_empty());
        drop(db);
        let c = Connection::open(dir.path().join("querywell.db")).unwrap();
        let name: String = c
            .query_row("SELECT name FROM connections", [], |r| r.get(0))
            .unwrap();
        assert_eq!(name, "Old");
    }

    #[test]
    fn refuses_a_newer_file() {
        let dir = tempfile::tempdir().unwrap();
        drop(Db::open(dir.path()).unwrap());
        let c = Connection::open(dir.path().join("querywell.db")).unwrap();
        c.pragma_update(None, "user_version", 99).unwrap();
        drop(c);
        assert!(Db::open(dir.path()).is_err());
    }
}
