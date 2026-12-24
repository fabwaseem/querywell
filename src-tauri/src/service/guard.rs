// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Shows what a hand-written change does before it counts, keeps the old rows, and takes
//! saved changes back.
//!
//! A preview really runs the statement, inside a transaction that is rolled back, so what it
//! shows is what the database did, triggers and defaults included. Nothing stays locked while
//! the user reads. The later run compares the rows with the preview first.
//! SQL Server is left out until this has been tested against a live one.
use super::live::Live;
use super::{App, lock, new_id};
use crate::core::changes::{Edit, NewValue, Source};
use crate::core::dialect::Dialect;
use crate::core::literal;
use crate::core::sql::{self, Target};
use crate::core::undo::{self, ChangeSet, Filled, Part, RowChange, Sheet, key_of};
use crate::core::value::{Column, RowWriter};
use crate::db::{Change, HistoryItem, now};
use crate::drivers::catalog::{Catalog, ForeignKey, Table, row_key};
use crate::drivers::{Driver, Flow, Sink, execute, query};
use crate::error::{AppError, ErrorKind, Result};
use crate::platform::{Platform, Sealed};
use async_recursion::async_recursion as boxed;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Larger changes run without a way back, and the preview says so.
const MOST_ROWS: usize = 10_000;
const MOST_BYTES: usize = 16 * 1024 * 1024;
/// Rows sent to the page.
const SHOWN: usize = 200;
/// Longer scripts run plainly, because every guarded statement needs a few extra round trips.
pub const MOST_STATEMENTS: usize = 20;

pub const SETTING: &str = "undo_days";
pub const DEFAULT_DAYS: i64 = 30;
const DAY: i64 = 86_400_000;
const TOO_MUCH: &str = "This is more than Querywell keeps for an undo: 10,000 rows or 16 MB.";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Linked {
    pub table: String,
    pub deleted: usize,
    /// Rows whose reference was set to NULL or its default.
    pub cleared: usize,
}

/// What a guarded statement did.
#[derive(Debug, Clone)]
pub struct Tried {
    pub set: ChangeSet,
    /// Rows that match. More than the set holds when there were too many to read.
    pub delete: bool,
    pub total: u64,
    /// The rows that match, as they were. None when there are too many.
    pub before: Option<Vec<Vec<u8>>>,
    pub affected: u64,
    pub triggers: bool,
    /// Why this cannot be taken back, when it cannot.
    pub lasting: Option<String>,
}

#[derive(Default)]
pub struct Guard {
    /// Commit at the end, instead of rolling back.
    pub keep: bool,
    /// The rows a preview showed. The change runs only if they are still the same.
    pub expect: Option<Vec<Vec<u8>>>,
    /// Filled by a preview.
    pub out: Arc<Mutex<Option<Attempt>>>,
}

/// The last preview, waiting for a yes.
pub struct Waiting {
    id: String,
    connection: String,
    tab: String,
    sql: String,
    /// None when there were too many rows to compare.
    rows: Option<Vec<Vec<u8>>>,
}

pub struct UndoPlan {
    id: String,
    change: Change,
    statements: Vec<(String, u64)>,
    /// The rows being put back, as the change left them and as they were.
    set: ChangeSet,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub id: String,
    /// Why the rows cannot be shown, when they cannot.
    pub blind: Option<&'static str>,
    pub delete: bool,
    pub table: String,
    pub total: u64,
    /// Rows that match but already have these values.
    pub same: usize,
    pub sheets: Vec<Sheet>,
    pub changed: usize,
    pub linked: Vec<Linked>,
    pub triggers: bool,
    pub lasting: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoPreview {
    pub id: String,
    pub sql: Vec<String>,
    pub sheets: Vec<Sheet>,
    pub changed: usize,
    /// Rows that someone changed again since. They are left alone.
    pub skipped: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Undone {
    pub rows: usize,
    /// Columns the database set again by itself, such as an update time.
    pub differs: Vec<String>,
}

/// Collects rows in encoded form, up to a size.
#[derive(Default)]
struct Grab {
    columns: Vec<Column>,
    rows: Vec<Vec<u8>>,
    bytes: usize,
}

impl Sink for Grab {
    fn columns(&mut self, columns: Vec<Column>) -> Result<()> {
        self.columns = columns;
        Ok(())
    }
    fn row(&mut self, row: &RowWriter) -> Result<Flow> {
        self.bytes += row.as_bytes().len();
        // Stopping early would break the transaction, so the rest is read and dropped.
        if self.bytes <= MOST_BYTES {
            self.rows.push(row.as_bytes().to_vec());
        }
        Ok(Flow::Continue)
    }
    fn done(&mut self, _: Option<u64>) -> Result<()> {
        Ok(())
    }
}

#[boxed]
async fn grab(d: &mut dyn Driver, sql: &str) -> Result<Grab> {
    let mut g = Grab::default();
    d.run(sql, &mut g).await?;
    Ok(g)
}

/// Reads rows of one table by their keys.
#[boxed]
async fn by_key(
    d: &mut dyn Driver,
    table: &str,
    columns: &[Column],
    key: &[usize],
    rows: &[&[u8]],
    lock_rows: bool,
) -> Result<HashMap<Vec<u8>, Vec<u8>>> {
    let mut out = HashMap::new();
    let dialect = d.dialect();
    let names: Vec<&str> = key.iter().map(|k| columns[*k].name.as_str()).collect();
    for f in undo::filters(dialect, &names, key, rows)? {
        let suffix = if lock_rows { for_update(dialect) } else { "" };
        let g = grab(d, &format!("SELECT * FROM {table} WHERE {f}{suffix}")).await?;
        if g.columns.len() != columns.len() || g.bytes > MOST_BYTES {
            return Err(AppError::internal("The rows could not be read again."));
        }
        out.extend(g.rows.into_iter().map(|r| (key_of(&r, key), r)));
    }
    Ok(out)
}

fn for_update(d: Dialect) -> &'static str {
    match d {
        Dialect::Postgres | Dialect::Mysql => " FOR UPDATE",
        _ => "",
    }
}

fn text(row: &[Option<String>], i: usize) -> String {
    row.get(i).cloned().flatten().unwrap_or_default()
}

fn find<'a>(cat: &'a Catalog, d: Dialect, schema: &str, table: &str) -> Option<&'a Table> {
    let same = |a: &str, b: &str| match d {
        Dialect::Postgres => a == b,
        _ => a.eq_ignore_ascii_case(b),
    };
    cat.schemas
        .iter()
        .find(|s| same(&s.name, schema))?
        .tables
        .iter()
        .find(|t| t.kind == "table" && same(&t.name, table))
}

struct Place {
    schema: String,
    table: String,
    key: Vec<String>,
    triggers: bool,
    zone: Option<String>,
}

/// Finds the real table behind the name in this very session, and checks that a rollback
/// would undo everything. `None` means the statement should run as it always did.
#[boxed]
async fn place(live: &Live, d: &mut dyn Driver, sql: &str, t: &Target) -> Result<Option<Place>> {
    let dialect = d.dialect();
    let lit = |s: &str| literal::string(dialect, s);
    let last = t.name.last().map(String::as_str).unwrap_or_default();
    let q = match dialect {
        Dialect::Postgres => format!(
            "SELECT n.nspname, c.relname, (SELECT count(*) FROM pg_trigger g WHERE g.tgrelid = c.oid AND NOT g.tgisinternal) \
             FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE c.oid = to_regclass({}) AND c.relkind IN ('r', 'p') AND NOT c.relhasrules",
            lit(&sql[t.table.start..t.table.end])?
        ),
        // Only InnoDB can roll back, and a trigger may write to a table that cannot.
        Dialect::Mysql => format!(
            "SELECT t.table_schema, t.table_name, 0, @@session.time_zone FROM information_schema.tables t \
             WHERE t.table_schema = {} AND t.table_name = {} AND t.table_type = 'BASE TABLE' AND t.engine = 'InnoDB' \
             AND @@session.autocommit = 1 AND NOT EXISTS (SELECT 1 FROM information_schema.triggers g \
             WHERE g.event_object_schema = t.table_schema AND g.event_object_table = t.table_name)",
            match t.name.as_slice() {
                [schema, _] => lit(schema)?,
                _ => "DATABASE()".into(),
            },
            lit(last)?
        ),
        Dialect::Sqlite => {
            if t.name.len() == 2 && !t.name[0].eq_ignore_ascii_case("main") {
                return Ok(None);
            }
            format!(
                "SELECT 'main', m.name, (SELECT count(*) FROM main.sqlite_master g WHERE g.type = 'trigger' \
                 AND lower(g.tbl_name) = lower(m.name)) FROM main.sqlite_master m WHERE m.type = 'table' \
                 AND lower(m.name) = lower({0}) AND NOT EXISTS (SELECT 1 FROM temp.sqlite_master x WHERE lower(x.name) = lower({0}))",
                lit(last)?
            )
        }
        Dialect::Mssql => return Ok(None),
    };
    let rows = query(d, &q).await?;
    let Some(r) = rows.first() else {
        return Ok(None);
    };
    let cat = live.catalog(false).await?;
    let (schema, name) = (text(r, 0), text(r, 1));
    let Some(table) = find(&cat, dialect, &schema, &name) else {
        return Ok(None);
    };
    let mut key = row_key(table, None);
    if key.is_empty() {
        key = row_key(table, Some(&live.detail(&schema, &name).await?));
    }
    Ok((!key.is_empty()).then(|| Place {
        table: table.name.clone(),
        key,
        triggers: text(r, 2) != "0",
        zone: r.get(3).cloned().flatten(),
        schema,
    }))
}

/// Reads the rows in other tables that go, or are cleared, when these rows are deleted, and
/// the rows that follow those in turn. Gives a reason when that cannot be known in full.
#[boxed]
async fn followers(
    cat: &Catalog,
    d: &mut dyn Driver,
    parts: &mut Vec<Part>,
) -> Result<Option<String>> {
    let dialect = d.dialect();
    let mut seen: usize = parts.iter().map(|p| p.rows.len()).sum();
    let mut bytes = 0;
    // Rows that are deleted, by the part they are in.
    let mut waiting: Vec<(usize, Vec<Vec<u8>>)> = vec![(
        0,
        parts[0]
            .rows
            .iter()
            .filter_map(|r| r.before.clone())
            .collect(),
    )];
    while let Some((at, rows)) = waiting.pop() {
        let (schema, table) = (parts[at].schema.clone(), parts[at].table.clone());
        for fk in &cat.foreign_keys {
            let acts = fk.on_delete == "CASCADE" || fk.on_delete.starts_with("SET");
            if !acts || fk.ref_table != table || fk.ref_schema != schema {
                continue;
            }
            let from: Vec<usize> = fk
                .ref_columns
                .iter()
                .filter_map(|c| parts[at].columns.iter().position(|x| x.name == *c))
                .collect();
            // Nothing can point at a NULL.
            let known: Vec<&[u8]> = rows
                .iter()
                .map(Vec::as_slice)
                .filter(|r| from.iter().all(|i| !undo::cells(r)[*i].is_null()))
                .collect();
            let names: Vec<&str> = fk.columns.iter().map(String::as_str).collect();
            let name = dialect.qualify(&fk.schema, &fk.table);
            for f in undo::filters(dialect, &names, &from, &known)? {
                let sql = format!(
                    "SELECT * FROM {name} WHERE {f} LIMIT {}{}",
                    MOST_ROWS + 1,
                    for_update(dialect)
                );
                let g = grab(d, &sql).await?;
                if g.rows.is_empty() && g.bytes == 0 {
                    continue;
                }
                seen += g.rows.len();
                bytes += g.bytes;
                if seen > MOST_ROWS || bytes > MOST_BYTES {
                    return Ok(Some(TOO_MUCH.into()));
                }
                let key: Vec<usize> = find(cat, dialect, &fk.schema, &fk.table)
                    .map(|t| row_key(t, None))
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|k| g.columns.iter().position(|c| c.name == *k))
                    .collect();
                if key.is_empty() {
                    return Ok(Some(format!(
                        "Rows in {} go with these, and that table has no primary key to find them by.",
                        fk.table
                    )));
                }
                let place = parts
                    .iter()
                    .position(|p| p.schema == fk.schema && p.table == fk.table);
                let place = place.unwrap_or_else(|| {
                    parts.push(Part {
                        schema: fk.schema.clone(),
                        table: fk.table.clone(),
                        columns: g.columns,
                        key: key.clone(),
                        rows: Vec::new(),
                    });
                    parts.len() - 1
                });
                let part = &mut parts[place];
                let had: HashSet<Vec<u8>> = part
                    .rows
                    .iter()
                    .filter_map(|r| r.before.as_ref().map(|b| key_of(b, &key)))
                    .collect();
                let new: Vec<Vec<u8>> = g
                    .rows
                    .into_iter()
                    .filter(|r| !had.contains(&key_of(r, &key)))
                    .collect();
                part.rows.extend(new.iter().map(|r| RowChange {
                    before: Some(r.clone()),
                    after: None,
                }));
                if fk.on_delete == "CASCADE" && !new.is_empty() {
                    waiting.push((place, new));
                }
            }
        }
    }
    Ok(None)
}

/// Reads what became of the rows in every part but the first.
#[boxed]
async fn settle(d: &mut dyn Driver, parts: &mut [Part]) -> Result<()> {
    for p in parts.iter_mut().skip(1) {
        let name = d.dialect().qualify(&p.schema, &p.table);
        let rows: Vec<&[u8]> = p.rows.iter().filter_map(|r| r.before.as_deref()).collect();
        let mut after = by_key(d, &name, &p.columns, &p.key, &rows, false).await?;
        for r in &mut p.rows {
            let key = r.before.as_ref().map(|b| key_of(b, &p.key));
            r.after = key.and_then(|k| after.remove(&k));
        }
    }
    Ok(())
}

fn summary(set: &ChangeSet) -> Vec<Linked> {
    let count = |p: &Part, gone: bool| {
        let of = |r: &&RowChange| r.is_change() && r.after.is_none() == gone;
        p.rows.iter().filter(of).count()
    };
    set.parts
        .iter()
        .skip(1)
        .map(|p| Linked {
            table: p.table.clone(),
            deleted: count(p, true),
            cleared: count(p, false),
        })
        .filter(|l| l.deleted + l.cleared > 0)
        .collect()
}

/// Ends the transaction. A cancel that is still on its way may hit the first try.
#[boxed]
async fn roll_back(d: &mut dyn Driver) {
    let sql = d.dialect().rollback();
    for _ in 0..3 {
        if execute(d, sql).await.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(60)).await;
    }
    tracing::warn!("a rollback did not get through");
}

pub fn moved() -> AppError {
    AppError::new(
        ErrorKind::Stale,
        "These rows changed after you looked at them, so nothing was run.",
    )
    .hint("Run it again to see them as they are now.")
}

/// What a guarded statement did, or why it was not run that way.
pub type Attempt = std::result::Result<Tried, &'static str>;
const UNREAD: &str = "It is written in a way that Querywell cannot check row by row.";
const UNSTEADY: &str =
    "It picks its rows with a LIMIT or a window, so it could pick others the next time.";

/// Runs one `UPDATE` or `DELETE` in a transaction of its own and reads the rows on both sides
/// of it. `Err` means it was not run, because it cannot be guarded.
#[boxed]
pub async fn attempt(
    live: &Live,
    d: &mut dyn Driver,
    sql: &str,
    g: &Guard,
    done: &AtomicBool,
) -> Result<Attempt> {
    let dialect = d.dialect();
    if dialect == Dialect::Mssql {
        return Ok(Err(
            "Querywell does not try changes on SQL Server first yet.",
        ));
    }
    let Some(t) = sql::target(sql, dialect) else {
        return Ok(Err(UNREAD));
    };
    if t.unsteady && !t.delete {
        return Ok(Err(UNSTEADY));
    }
    let Some(p) = place(live, d, sql, &t).await? else {
        return Ok(Err(if dialect == Dialect::Mysql {
            "Only InnoDB tables with a key and no triggers, with autocommit on, can be tried and rolled back safely."
        } else {
            "Only ordinary tables with a primary key can be tried and compared row by row."
        }));
    };
    let cat = live.catalog(false).await?;
    execute(d, dialect.begin()).await?;
    let out = inside(&cat, d, sql, &t, p, g).await;
    done.store(true, Ordering::Relaxed);
    match out {
        Ok((true, tried)) if g.keep => match execute(d, dialect.commit()).await {
            Ok(_) => Ok(Ok(tried)),
            Err(e) => {
                roll_back(d).await;
                Err(e)
            }
        },
        Ok((_, tried)) => {
            roll_back(d).await;
            // Too many rows to guard: the caller runs it plainly.
            Ok(if g.keep { Err(TOO_MUCH) } else { Ok(tried) })
        }
        Err(e) => {
            roll_back(d).await;
            Err(e)
        }
    }
}

/// Also says whether the statement ran.
#[boxed]
async fn inside(
    cat: &Catalog,
    d: &mut dyn Driver,
    sql: &str,
    t: &Target,
    p: Place,
    g: &Guard,
) -> Result<(bool, Tried)> {
    let dialect = d.dialect();
    let raw = &sql[t.table.start..t.table.end];
    let alias = t.alias.as_ref().map(|a| &sql[a.start..a.end]);
    let from = alias.map_or_else(|| raw.to_string(), |a| format!("{raw} AS {a}"));
    let condition = t
        .condition
        .as_ref()
        .map_or("1 = 1", |c| &sql[c.start..c.end]);
    // These are the user's own text, so a line break ends any comment in them.
    let with = t.prefix.as_ref().map_or("", |p| &sql[p.start..p.end]);
    let filter = match t.from.as_ref().map(|f| &sql[f.start..f.end]) {
        None => format!("FROM {from} WHERE ({condition}\n)"),
        // A row counts once, however many rows of the other tables it meets.
        Some(o) => format!("FROM {from} WHERE EXISTS (SELECT 1 FROM {o}\n WHERE ({condition}\n))"),
    };
    let order: Vec<String> = p.key.iter().map(|k| dialect.quote_ident(k)).collect();
    let before = grab(
        d,
        &format!(
            "{with}\nSELECT * {filter} ORDER BY {} LIMIT {}{}",
            order.join(", "),
            MOST_ROWS + 1,
            for_update(dialect)
        ),
    )
    .await?;
    let key: Vec<usize> = p
        .key
        .iter()
        .filter_map(|k| before.columns.iter().position(|c| c.name == *k))
        .collect();
    let mut tried = Tried {
        delete: t.delete,
        total: before.rows.len() as u64,
        before: None,
        affected: 0,
        triggers: p.triggers,
        lasting: None,
        set: ChangeSet {
            zone: p.zone,
            parts: vec![Part {
                schema: p.schema,
                table: p.table,
                columns: before.columns,
                key: key.clone(),
                rows: Vec::new(),
            }],
        },
    };
    if before.rows.len() > MOST_ROWS || before.bytes > MOST_BYTES || key.len() != p.key.len() {
        if g.expect.is_some() {
            return Err(moved());
        }
        if !g.keep {
            let n = query(d, &format!("{with}\nSELECT count(*) {filter}")).await?;
            tried.total = n
                .first()
                .and_then(|r| text(r, 0).parse().ok())
                .unwrap_or(tried.total);
        }
        tried.lasting = Some(TOO_MUCH.into());
        return Ok((false, tried));
    }
    if g.expect.as_ref().is_some_and(|e| *e != before.rows) {
        return Err(moved());
    }
    let rows: Vec<&[u8]> = before.rows.iter().map(Vec::as_slice).collect();
    let columns = tried.set.parts[0].columns.clone();
    tried.before = (!g.keep).then(|| before.rows.clone());
    if t.delete {
        let parts = &mut tried.set.parts;
        parts[0].rows = before
            .rows
            .iter()
            .map(|b| RowChange {
                before: Some(b.clone()),
                after: None,
            })
            .collect();
        tried.lasting = followers(cat, d, parts).await?;
    }
    tried.affected = execute(d, sql).await?;
    if dialect == Dialect::Postgres && !g.keep {
        // Constraints that wait for the commit should speak up in the preview.
        execute(d, "SET CONSTRAINTS ALL IMMEDIATE").await?;
    }
    let mut after = by_key(d, raw, &columns, &key, &rows, false).await?;
    settle(d, &mut tried.set.parts).await?;
    // A cascade may take rows of this table too, before the statement reaches them.
    let own = |f: &ForeignKey| f.table == f.ref_table && f.schema == f.ref_schema;
    let itself = cat
        .foreign_keys
        .iter()
        .any(|f| own(f) && f.ref_table == tried.set.parts[0].table);
    if tried.lasting.is_some() {
        // Already explained.
    } else if tried.affected != before.rows.len() as u64 && !(t.delete && itself && !t.unsteady) {
        tried.lasting = Some("The database changed a different number of rows than match.".into());
    } else if after.len() != if t.delete { 0 } else { before.rows.len() } {
        tried.lasting = Some("The change sets new keys, so the rows cannot be found again.".into());
    }
    let part = &mut tried.set.parts[0];
    if t.delete {
        // Rows of this table that a cascade added are gone as well.
        let rows: Vec<&[u8]> = part
            .rows
            .iter()
            .filter_map(|r| r.before.as_deref())
            .collect();
        let mut left = by_key(d, raw, &columns, &key, &rows, false).await?;
        for r in &mut part.rows {
            r.after = r
                .before
                .as_ref()
                .and_then(|b| left.remove(&key_of(b, &key)));
        }
    } else {
        part.rows = before
            .rows
            .into_iter()
            .map(|b| RowChange {
                after: after.remove(&key_of(&b, &key)),
                before: Some(b),
            })
            .collect();
    }
    let set = &tried.set.parts[0];
    let renamed = cat
        .foreign_keys
        .iter()
        .filter(|f| f.ref_table == set.table && f.ref_schema == set.schema);
    let pointed: Vec<usize> = renamed
        .flat_map(|f| &f.ref_columns)
        .filter_map(|c| set.columns.iter().position(|x| x.name == *c))
        .collect();
    let touches = |r: &RowChange| match (&r.before, &r.after) {
        (Some(b), Some(a)) => undo::differing(b, a).iter().any(|i| pointed.contains(i)),
        _ => false,
    };
    if tried.lasting.is_none() && set.rows.iter().any(touches) {
        tried.lasting =
            Some("Other tables point at the values that change, and may change with them.".into());
    }
    Ok((true, tried))
}

/// Runs statements for the grid or an undo, each of which must touch an exact number of rows.
#[boxed]
async fn run_exact(d: &mut dyn Driver, statements: &[(String, u64)]) -> Result<()> {
    for (i, (s, want)) in statements.iter().enumerate() {
        exact(d, i, s, *want).await?;
    }
    Ok(())
}

#[boxed]
async fn exact(d: &mut dyn Driver, i: usize, s: &str, want: u64) -> Result<()> {
    let n = i + 1;
    let stale = |m: String| AppError::new(ErrorKind::Stale, m).detail(s);
    match execute(d, s).await {
        Ok(got) if got == want => Ok(()),
        Ok(0) => Err(stale(format!(
            "Change {n} did not find its row, so nothing was saved."
        ))
        .hint("Someone may have changed or deleted it. Refresh the table and try again.")),
        Ok(got) => Err(stale(format!(
            "Change {n} matched {got} rows instead of {want}, so nothing was saved."
        ))),
        Err(e) => Err(AppError {
            message: format!("Change {n} failed, so nothing was saved: {}", e.message),
            position: None,
            detail: Some(s.into()),
            ..e
        }),
    }
}

#[boxed]
async fn finish<T: Send>(d: &mut dyn Driver, out: Result<T>) -> Result<T> {
    let commit = d.dialect().commit();
    let out = match out {
        // Deferred constraints fail here.
        Ok(v) => execute(d, commit).await.map(|_| v),
        Err(e) => Err(e),
    };
    if out.is_err() {
        roll_back(d).await;
    }
    out
}

/// Finds the row an insert just made, when its key is known for certain.
fn inserted_filter(
    d: Dialect,
    table: &Table,
    source: &Source,
    columns: &[Column],
    edit: &Edit,
) -> Option<String> {
    let Edit::Insert { values } = edit else {
        return None;
    };
    let mut terms = Vec::new();
    for k in &source.key {
        let c = columns.get(*k)?;
        let name = d.quote_ident(&c.name);
        let given = values.iter().find(|v| v.column == *k).map(|v| &v.value);
        terms.push(match given {
            Some(NewValue::Text { text }) => {
                format!("{name} = {}", literal::typed(d, c.kind, text).ok()?)
            }
            Some(NewValue::Null) => return None,
            _ if source.key.len() > 1 => return None,
            _ => {
                let col = table.columns.iter().find(|x| x.name == c.name)?;
                match d {
                    Dialect::Sqlite if col.pk > 0 && col.type_name == "integer" => {
                        format!("{name} = last_insert_rowid()")
                    }
                    Dialect::Mysql => format!("{name} = LAST_INSERT_ID()"),
                    Dialect::Postgres => format!(
                        "{name} = currval(pg_get_serial_sequence({}, {}))",
                        literal::string(d, &d.qualify(&source.schema, &source.table)).ok()?,
                        literal::string(d, &c.name).ok()?
                    ),
                    _ => return None,
                }
            }
        });
    }
    Some(terms.join(" AND "))
}

/// Saves staged edits in one transaction and reads the rows on both sides. The set is `None`
/// when the change cannot be taken back.
#[boxed]
pub async fn save_edits(
    d: &mut dyn Driver,
    cat: &Catalog,
    source: &Source,
    columns: &[Column],
    touched: &[Vec<u8>],
    edits: &[Edit],
    statements: &[String],
) -> Result<Option<ChangeSet>> {
    let dialect = d.dialect();
    let table = dialect.qualify(&source.schema, &source.table);
    let deletes = edits
        .iter()
        .filter(|e| matches!(e, Edit::Delete { .. }))
        .count();
    let inserts: Vec<&Edit> = edits
        .iter()
        .filter(|e| matches!(e, Edit::Insert { .. }))
        .collect();
    let moves = edits.iter().any(
        |e| matches!(e, Edit::Update { values, .. } if values.iter().any(|v| source.key.contains(&v.column))),
    );
    let known = find(cat, dialect, &source.schema, &source.table);
    let zone = match dialect {
        Dialect::Mysql => {
            let r = query(d, "SELECT @@session.time_zone, LAST_INSERT_ID(0)").await?;
            r.first().and_then(|r| r[0].clone())
        }
        _ => None,
    };
    let mut keep =
        dialect != Dialect::Mssql && touched.len() <= MOST_ROWS && !moves && known.is_some();
    execute(d, dialect.begin()).await?;
    let work = async {
        let rows: Vec<&[u8]> = touched.iter().map(Vec::as_slice).collect();
        let mut before = HashMap::new();
        let mut parts = vec![Part {
            schema: source.schema.clone(),
            table: source.table.clone(),
            columns: columns.to_vec(),
            key: source.key.clone(),
            rows: Vec::new(),
        }];
        if keep {
            before = by_key(d, &table, columns, &source.key, &rows, true).await?;
            if deletes > 0 {
                parts[0].rows = rows[..deletes]
                    .iter()
                    .filter_map(|r| before.get(&key_of(r, &source.key)))
                    .map(|b| RowChange {
                        before: Some(b.clone()),
                        after: None,
                    })
                    .collect();
                let n = parts[0].rows.len();
                keep = followers(cat, d, &mut parts).await?.is_none() && parts[0].rows.len() == n;
            }
        }
        let mut added = Vec::new();
        let first_insert = statements.len() - inserts.len();
        for (i, s) in statements.iter().enumerate() {
            exact(d, i, s, 1).await?;
            if !keep || i < first_insert {
                continue;
            }
            let filter = known.and_then(|t| {
                inserted_filter(dialect, t, source, columns, inserts[i - first_insert])
            });
            match filter {
                Some(f) => {
                    let g = grab(d, &format!("SELECT * FROM {table} WHERE {f}")).await?;
                    keep &= g.rows.len() == 1;
                    added.extend(g.rows);
                }
                None => keep = false,
            }
        }
        if !keep {
            return Ok(None);
        }
        let mut after = by_key(d, &table, columns, &source.key, &rows, false).await?;
        // A new row may take the key of one that was just deleted. Together they are one change.
        let gone: Vec<Vec<u8>> = rows[..deletes]
            .iter()
            .map(|r| key_of(r, &source.key))
            .collect();
        let all = added.len();
        added.retain(|a| !gone.contains(&key_of(a, &source.key)));
        keep =
            after.len() == rows.len() - deletes + all - added.len() && before.len() == rows.len();
        settle(d, &mut parts).await?;
        // A row that is also edited here has its own place in the first part.
        let set = &mut parts[0];
        set.rows.clear();
        for r in rows {
            let k = key_of(r, &source.key);
            set.rows.push(RowChange {
                before: before.remove(&k),
                after: after.remove(&k),
            });
        }
        set.rows.extend(added.into_iter().map(|a| RowChange {
            before: None,
            after: Some(a),
        }));
        Ok(keep.then_some(ChangeSet { zone, parts }))
    };
    let out = work.await;
    finish(d, out).await
}

fn no_change() -> AppError {
    AppError::input("The rows for this change are no longer kept.")
}

impl App {
    pub fn undo_days(&self) -> i64 {
        let stored = self.db.setting(SETTING).ok().flatten();
        stored.and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_DAYS)
    }

    pub fn set_undo_days(&self, days: i64) -> Result<()> {
        if !(0..=365).contains(&days) {
            return Err(AppError::input("Choose between 0 and 365 days."));
        }
        self.db.set_setting(SETTING, Some(&days.to_string()))?;
        self.forget_old_changes()
    }

    pub fn forget_old_changes(&self) -> Result<()> {
        // With zero days this is a moment ahead, so nothing stays.
        let since = now() - self.undo_days() * DAY;
        self.db
            .forget_changes(None, since + i64::from(since >= now()))
    }

    /// Keeps the rows of a saved change. The change itself is already done, so a problem here
    /// only means that it cannot be taken back.
    pub fn keep_change(&self, live: &Live, verb: &str, sql: &str, set: &ChangeSet) -> Option<i64> {
        let days = self.undo_days();
        if days == 0 || set.changed() == 0 {
            return None;
        }
        let part = set.parts.first()?;
        let change = Change {
            id: 0,
            connection_id: live.profile.id.clone(),
            connection_name: live.profile.name.clone(),
            schema: part.schema.clone(),
            table: part.table.clone(),
            verb: verb.into(),
            sql: sql.chars().take(20_000).collect(),
            ran_at: now(),
            rows: part.changed() as i64,
            linked: (set.changed() - part.changed()) as i64,
            undone_at: None,
        };
        let kept = set
            .encode()
            .and_then(|d| Platform::seal(&d))
            .and_then(|d| self.db.add_change(&change, &d, now() - days * DAY));
        kept.inspect_err(|e| tracing::warn!("the change was not kept: {e}"))
            .ok()
    }

    /// Runs a change, reads what it did and rolls it back. `None` when it cannot be shown.
    #[boxed]
    pub async fn preview_run(
        &self,
        connection: &str,
        tab: &str,
        text: &str,
    ) -> Result<Option<Preview>> {
        let live = self.live(connection)?;
        let d = live.dialect();
        let units = sql::units(text, d);
        let [one] = units.as_slice() else {
            return Ok(None);
        };
        let part = &text[one.start..one.end];
        if live.profile.read_only
            || !sql::changes_rows(part, d)
            || live.session(tab).in_transaction.load(Ordering::Relaxed)
        {
            return Ok(None);
        }
        self.ready(&live, tab)?;
        let guard = Guard::default();
        let out = guard.out.clone();
        let quiet: super::run::Emit = Arc::new(|_| {});
        self.unit(
            connection,
            tab,
            part,
            0,
            0,
            None,
            false,
            &quiet,
            Some(guard),
        )
        .await
        .map_err(|e| {
            let at = e.position.map(|p| p + sql::utf16(text, one.start));
            e.at(at)
        })?;
        let Some(tried) = lock(&out).take() else {
            return Ok(None);
        };
        let t = match tried {
            Ok(t) => t,
            Err(why) => {
                return Ok(Some(Preview {
                    blind: Some(why),
                    ..Default::default()
                }));
            }
        };
        let mut t = t;
        if t.lasting.is_none() && !Platform::ready() {
            t.lasting = Some("There is no system keyring here to protect the old rows.".into());
        }
        let id = new_id();
        let first = &t.set.parts[0];
        // Nothing was read when there were too many.
        let whole = t.total == 0 || !first.rows.is_empty();
        let changed = first.changed();
        let preview = Preview {
            id: id.clone(),
            blind: None,
            delete: t.delete,
            table: first.table.clone(),
            total: t.total,
            same: first.rows.len() - changed,
            sheets: undo::view(&t.set, SHOWN),
            changed: if whole {
                t.set.changed()
            } else {
                t.total as usize
            },
            linked: summary(&t.set),
            triggers: t.triggers,
            lasting: t.lasting,
        };
        *lock(&self.waiting) = Some(Waiting {
            id,
            connection: connection.into(),
            tab: tab.into(),
            sql: part.into(),
            rows: t.before,
        });
        Ok(Some(preview))
    }

    /// The rows an approved preview showed. The approval is used up.
    pub(super) fn approved(
        &self,
        id: &str,
        connection: &str,
        tab: &str,
        sql: &str,
    ) -> Result<Option<Vec<Vec<u8>>>> {
        lock(&self.waiting)
            .take_if(|w| w.id == id && w.connection == connection && w.tab == tab && w.sql == sql)
            .map(|w| w.rows)
            .ok_or_else(moved)
    }

    /// Works out how to take a change back, leaving out rows that changed again since.
    #[boxed]
    pub async fn undo_preview(&self, id: i64) -> Result<UndoPreview> {
        let change = self
            .db
            .changes(None)?
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(no_change)?;
        if change.undone_at.is_some() {
            return Err(AppError::input("This change was already taken back."));
        }
        let live = self
            .live(&change.connection_id)
            .map_err(|e| e.hint(format!("Connect to {} first.", change.connection_name)))?;
        if live.profile.read_only {
            return Err(AppError::read_only());
        }
        let data = self.db.change_data(id)?.ok_or_else(no_change)?;
        let mut set = ChangeSet::decode(&Platform::unseal(&data)?)?;
        let cat = live.catalog(true).await?;
        let dialect = live.dialect();
        let mut d = live.open_driver().await?;
        same_zone(d.as_mut(), &set).await?;
        let (mut all, mut filled) = (0, Vec::new());
        for p in &mut set.parts {
            let shape = || {
                AppError::input(format!(
                    "The columns of {} are not the same as when this was saved.",
                    p.table
                ))
                .hint("The old rows no longer fit the table, so nothing was changed.")
            };
            let table = find(&cat, dialect, &p.schema, &p.table).ok_or_else(shape)?;
            let names = table.columns.iter().map(|c| &c.name);
            if !names.eq(p.columns.iter().map(|c| &c.name)) {
                return Err(shape());
            }
            filled.push(Filled {
                computed: (0..table.columns.len())
                    .filter(|i| table.columns[*i].generated && table.columns[*i].identity.is_none())
                    .collect(),
                always_identity: table
                    .columns
                    .iter()
                    .any(|c| c.identity.as_deref() == Some("ALWAYS")),
            });
            p.rows.retain(RowChange::is_change);
            all += p.rows.len();
            let now = now_of(d.as_mut(), p).await?;
            let key = p.key.clone();
            p.rows.retain(|r| match (&r.before, &r.after) {
                (Some(b), None) => !now.contains_key(&key_of(b, &key)),
                (before, Some(a)) => now.get(&key_of(a, &key)).is_some_and(|n| {
                    let moved = undo::differing(a, n);
                    match before {
                        Some(b) => undo::differing(b, a).iter().all(|i| !moved.contains(i)),
                        None => moved.is_empty(),
                    }
                }),
                (None, None) => false,
            });
        }
        let statements = undo::reverse(dialect, &set, &filled)?;
        let plan = new_id();
        let out = UndoPreview {
            id: plan.clone(),
            sql: statements.iter().map(|s| s.0.clone()).collect(),
            sheets: undo::view(&set.turned(), SHOWN),
            changed: set.changed(),
            skipped: all - set.changed(),
        };
        *lock(&self.undoing) = Some(UndoPlan {
            id: plan,
            change,
            statements,
            set,
        });
        Ok(out)
    }

    /// Saves the undo on screen as a script, for a ticket or for someone else to run.
    pub fn save_undo(&self, plan: &str, path: &str) -> Result<()> {
        self.files.check(path)?;
        let undoing = lock(&self.undoing);
        let plan = undoing
            .as_ref()
            .filter(|p| p.id == plan)
            .ok_or_else(moved)?;
        let dialect = self.live(&plan.change.connection_id)?.dialect();
        std::fs::write(path, script(plan, dialect)?).map_err(AppError::from)
    }

    /// Runs an undo exactly as it was shown, in one transaction.
    #[boxed]
    pub async fn undo_apply(&self, plan: &str) -> Result<Undone> {
        let plan = lock(&self.undoing)
            .take_if(|p| p.id == plan)
            .ok_or_else(moved)?;
        let live = self.live(&plan.change.connection_id)?;
        if live.profile.read_only {
            return Err(AppError::read_only());
        }
        let dialect = live.dialect();
        let (started, ran_at) = (Instant::now(), now());
        let mut d = live.open_driver().await?;
        let d = d.as_mut();
        same_zone(d, &plan.set).await?;
        let set = &plan.set;
        execute(d, dialect.begin()).await?;
        let work = async {
            run_exact(d, &plan.statements).await?;
            let mut now = Vec::new();
            for p in &set.parts {
                now.push(now_of(d, p).await?);
            }
            Ok(now)
        };
        let out = work.await;
        let out = finish(d, out).await;
        let sql = plan
            .statements
            .iter()
            .map(|s| s.0.as_str())
            .collect::<Vec<_>>()
            .join(";\n");
        let _ = self.db.add_history(&HistoryItem {
            id: 0,
            connection_id: Some(plan.change.connection_id.clone()),
            connection_name: live.profile.name.clone(),
            sql: sql.chars().take(100_000).collect(),
            ran_at,
            duration_ms: started.elapsed().as_millis() as i64,
            rows: out.is_ok().then_some(set.changed() as i64),
            error: out.as_ref().err().map(|e| e.message.clone()),
        });
        let mut now = out?;
        self.db.mark_undone(plan.change.id)?;
        // What the table holds now, so that the undo can be taken back as well.
        let mut differs = Vec::new();
        let mut turned = set.turned();
        for (p, now) in turned.parts.iter_mut().zip(&mut now) {
            for r in &mut p.rows {
                let key = r.after.as_ref().or(r.before.as_ref());
                let real = key.and_then(|k| now.remove(&key_of(k, &p.key)));
                if let (Some(want), Some(got)) = (&r.after, &real) {
                    let names = undo::differing(want, got).into_iter();
                    differs.extend(names.filter_map(|i| p.columns.get(i).map(|c| c.name.clone())));
                }
                r.after = real;
            }
        }
        differs.sort_unstable();
        differs.dedup();
        self.keep_change(&live, "UNDO", &plan.change.sql, &turned);
        Ok(Undone {
            rows: set.changed(),
            differs,
        })
    }
}

/// The undo as a file that any SQL tool can run, with a note of what it takes back.
fn script(plan: &UndoPlan, dialect: Dialect) -> Result<String> {
    let c = &plan.change;
    let when = utc(c.ran_at);
    let note = |text: &str| {
        let lines = text.split(['\n', '\r']).filter(|l| !l.trim().is_empty());
        lines.map(|l| format!("-- {l}\n")).collect::<String>()
    };
    let mut out = note(&format!(
        "Takes back a change to {} on {}.\nSaved {when} UTC. {} rows in this table{}.\nThe change was:",
        c.table,
        c.connection_name,
        c.rows,
        if c.linked > 0 {
            format!(", {} in linked tables", c.linked)
        } else {
            String::new()
        }
    ));
    out += &note(&c.sql);
    out += &note("Each statement says how many rows it must touch. If one differs, roll back.");
    if let Some(z) = &plan.set.zone {
        out += &format!("SET time_zone = {};\n", literal::string(dialect, z)?);
    }
    out += &format!("{};\n", dialect.begin());
    for (sql, n) in &plan.statements {
        out += &format!(
            "\n-- {n} {}\n{sql};\n",
            if *n == 1 { "row" } else { "rows" }
        );
    }
    out += &format!("\n{};\n", dialect.commit());
    Ok(out)
}

/// `2026-12-24 14:22:05`, worked out from the epoch.
fn utc(ms: i64) -> String {
    let (days, s) = (
        (ms / 1000).div_euclid(86_400),
        (ms / 1000).rem_euclid(86_400),
    );
    // Civil date from a day count, after Howard Hinnant.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (
        doy - (153 * mp + 2) / 5 + 1,
        if mp < 10 { mp + 3 } else { mp - 9 },
    );
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

/// The rows of one part as the table holds them now.
#[boxed]
async fn now_of(d: &mut dyn Driver, p: &Part) -> Result<HashMap<Vec<u8>, Vec<u8>>> {
    let name = d.dialect().qualify(&p.schema, &p.table);
    let rows: Vec<&[u8]> = p
        .rows
        .iter()
        .filter_map(|r| r.after.as_deref().or(r.before.as_deref()))
        .collect();
    by_key(d, &name, &p.columns, &p.key, &rows, false).await
}

#[boxed]
async fn same_zone(d: &mut dyn Driver, set: &ChangeSet) -> Result<()> {
    if let Some(z) = &set.zone {
        let sql = format!("SET time_zone = {}", literal::string(d.dialect(), z)?);
        execute(d, &sql).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_keeps_foreign_text_inside_its_comments() {
        assert_eq!(utc(0), "1970-01-01 00:00:00");
        assert_eq!(utc(1_709_251_199_000), "2024-02-29 23:59:59");
        let plan = UndoPlan {
            id: "1".into(),
            change: Change {
                id: 1,
                connection_id: "c".into(),
                connection_name: "x\nDROP TABLE t;".into(),
                schema: "main".into(),
                table: "t\r\nDELETE FROM t".into(),
                verb: "UPDATE".into(),
                sql: "UPDATE t\rSET a = 1".into(),
                ran_at: 0,
                rows: 1,
                linked: 0,
                undone_at: None,
            },
            statements: vec![("UPDATE t SET a = 0".into(), 1)],
            set: ChangeSet::default(),
        };
        let out = script(&plan, Dialect::Sqlite).unwrap();
        let live: Vec<_> = out
            .split(['\n', '\r'])
            .filter(|l| !l.is_empty() && !l.starts_with("--"))
            .collect();
        assert_eq!(live.len(), 3, "{live:?}");
        assert_eq!(live[1], "UPDATE t SET a = 0;");
    }
}
