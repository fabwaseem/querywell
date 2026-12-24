// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Runs SQL, streams rows into a result store, and answers questions about results.
use super::guard::{self, Guard};
use super::live::Running;
use super::{App, lock, new_id};
use crate::core::changes::{self, Edit, Source};
use crate::core::dialect::Dialect;
use crate::core::export::{Format, Writer};
use crate::core::sql::{self, Effect, Risk};
use crate::core::store::Store;
use crate::core::value::{Cell, Column, Kind, RowWriter};
use crate::core::view::{self, Filter, Op, Sort};
use crate::core::{explain, literal};
use crate::db::{HistoryItem, now};
use crate::drivers::catalog::row_key;
use crate::drivers::{Flow, Sink, execute, query};
use crate::error::{AppError, ErrorKind, Result};
use async_recursion::async_recursion as boxed;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Memory one result may use before older rows move to a temporary file.
const MEMORY_BUDGET: usize = 256 * 1024 * 1024;
/// Longer values are cut for the grid; the full value is fetched on demand.
const PREVIEW: usize = 400;

pub struct ResultSet {
    pub connection: String,
    pub tab: String,
    pub dialect: Dialect,
    pub source: Option<Source>,
    store: Mutex<Store>,
    view: Mutex<Option<Arc<Vec<u32>>>>,
    /// Set to stop a sort or filter that a newer one replaced.
    view_cancel: Mutex<Arc<AtomicBool>>,
    plan: Mutex<Option<EditPlan>>,
}

/// Staged edits as they were reviewed.
pub struct EditPlan {
    pub id: String,
    pub source: Source,
    pub columns: Arc<Vec<Column>>,
    /// The rows to delete, then those to update, as they were loaded.
    pub touched: Vec<Vec<u8>>,
    pub edits: Vec<Edit>,
    pub statements: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Applied {
    pub saved: usize,
    /// Set when the change can be taken back.
    pub change: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EndState {
    Complete,
    /// Stopped at the row limit; more rows exist.
    Limited,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type"
)]
pub enum RunEvent {
    ResultStart {
        result_id: String,
        statement: usize,
        columns: Vec<Column>,
        sql: String,
    },
    Progress {
        result_id: String,
        rows: usize,
    },
    ResultEnd {
        result_id: String,
        rows: usize,
        state: EndState,
        elapsed_ms: u64,
    },
    Statement {
        statement: usize,
        verb: String,
        affected: Option<u64>,
        elapsed_ms: u64,
        sql: String,
        /// Set when the change can be taken back.
        change: Option<i64>,
    },
}

pub type Emit = Arc<dyn Fn(RunEvent) + Send + Sync>;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RunOptions {
    /// The user has seen the warnings and chose to go on.
    pub confirmed: bool,
    /// UTF-16 position of this text in the editor, so errors point at the right place.
    pub offset: u32,
    /// Zero means no limit.
    pub row_limit: usize,
    /// The preview the user approved. The change runs only if its rows are still the same.
    pub preview: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    pub elapsed_ms: u64,
    pub statements: usize,
    /// Known for SQLite and PostgreSQL.
    pub in_transaction: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Warning {
    pub risk: Option<Risk>,
    pub verb: String,
    pub sql: String,
}

struct StoreSink<'a> {
    app: &'a App,
    emit: &'a Emit,
    connection: &'a str,
    tab: &'a str,
    dialect: Dialect,
    source: Option<Source>,
    sql: String,
    statement: usize,
    limit: usize,
    cancelled: Arc<AtomicBool>,
    started: Instant,
    last: Instant,
    current: Option<(String, Arc<ResultSet>, usize)>,
    state: EndState,
    affected: Option<u64>,
    total: Option<i64>,
    change: Option<i64>,
}

impl StoreSink<'_> {
    fn finish(&mut self, state: EndState) {
        if let Some((result_id, _, rows)) = self.current.take() {
            self.total = Some(rows as i64);
            (self.emit)(RunEvent::ResultEnd {
                result_id,
                rows,
                state,
                elapsed_ms: self.started.elapsed().as_millis() as u64,
            });
        }
    }
}

impl Sink for StoreSink<'_> {
    fn columns(&mut self, columns: Vec<Column>) -> Result<()> {
        self.finish(EndState::Complete);
        self.state = EndState::Complete;
        let id = new_id();
        let mut source = self.source.take();
        if let Some(s) = &mut source
            && s.key.iter().any(|k| *k >= columns.len())
        {
            s.key.clear();
        }
        let set = Arc::new(ResultSet {
            connection: self.connection.into(),
            tab: self.tab.into(),
            dialect: self.dialect,
            source,
            store: Mutex::new(Store::new(columns.clone(), MEMORY_BUDGET)),
            view: Mutex::default(),
            view_cancel: Mutex::default(),
            plan: Mutex::default(),
        });
        lock(&self.app.results).insert(id.clone(), set.clone());
        (self.emit)(RunEvent::ResultStart {
            result_id: id.clone(),
            statement: self.statement,
            columns,
            sql: self.sql.clone(),
        });
        self.current = Some((id, set, 0));
        Ok(())
    }

    fn row(&mut self, row: &RowWriter) -> Result<Flow> {
        if self.cancelled.load(Ordering::Relaxed) {
            self.state = EndState::Cancelled;
            return Ok(Flow::Stop);
        }
        let Some((id, set, n)) = &mut self.current else {
            return Ok(Flow::Stop);
        };
        if self.limit > 0 && *n >= self.limit {
            self.state = EndState::Limited;
            return Ok(Flow::Stop);
        }
        lock(&set.store).push(row.as_bytes())?;
        *n += 1;
        if *n == 200 || (*n % 512 == 0 && self.last.elapsed() > Duration::from_millis(80)) {
            self.last = Instant::now();
            (self.emit)(RunEvent::Progress {
                result_id: id.clone(),
                rows: *n,
            });
        }
        Ok(Flow::Continue)
    }

    fn done(&mut self, affected: Option<u64>) -> Result<()> {
        if self.current.is_some() {
            self.finish(self.state);
        } else {
            self.affected = affected;
            self.total = affected.map(|a| a as i64);
            (self.emit)(RunEvent::Statement {
                statement: self.statement,
                verb: sql::judge(&self.sql, self.dialect).verb,
                affected,
                elapsed_ms: self.started.elapsed().as_millis() as u64,
                sql: self.sql.clone(),
                change: self.change,
            });
        }
        Ok(())
    }
}

/// What a grid cell looks like on the wire: `null`, a plain string when the cell has its
/// column's kind and is complete, or an object with the details.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum WireCell {
    Null(()),
    Plain(String),
    Detailed { k: Kind, v: String, n: usize },
}

fn wire(c: &Cell, column: Kind) -> WireCell {
    if c.is_null() {
        return WireCell::Null(());
    }
    let cut = c.bytes.len() > PREVIEW;
    let v = if cut {
        let mut end = PREVIEW;
        while c.kind != Kind::Binary && end > 0 && c.bytes[end] & 0xC0 == 0x80 {
            end -= 1;
        }
        Cell {
            kind: c.kind,
            bytes: &c.bytes[..end],
        }
        .text()
        .into_owned()
    } else {
        c.text().into_owned()
    };
    if cut || c.kind != column || c.kind == Kind::Binary {
        WireCell::Detailed {
            k: c.kind,
            v,
            n: c.bytes.len(),
        }
    } else {
        WireCell::Plain(v)
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FullCell {
    pub kind: Kind,
    /// Exact text; hex for binary, cut at 64 KB.
    pub text: String,
    pub bytes: usize,
    pub complete: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseFilter {
    pub column: String,
    pub kind: Kind,
    pub op: Op,
    #[serde(default)]
    pub value: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Browse {
    pub schema: String,
    pub table: String,
    #[serde(default)]
    pub filters: Vec<BrowseFilter>,
    pub sort: Option<(String, bool)>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Browsed {
    pub sql: String,
    pub elapsed_ms: u64,
    pub key: Vec<String>,
    /// Why rows cannot be edited, when they cannot.
    pub locked: Option<String>,
}

fn condition(d: Dialect, f: &BrowseFilter) -> Result<String> {
    let col = d.quote_ident(&f.column);
    let like = |pattern: String, not: &str| -> Result<String> {
        let text = match d {
            Dialect::Postgres => format!("{col}::text"),
            Dialect::Mysql => format!("CAST({col} AS CHAR)"),
            Dialect::Mssql => format!("CAST({col} AS nvarchar(max))"),
            Dialect::Sqlite => format!("CAST({col} AS TEXT)"),
        };
        let word = if d == Dialect::Postgres {
            "ILIKE"
        } else {
            "LIKE"
        };
        Ok(format!(
            "{text} {not}{word} {} ESCAPE '!'",
            literal::string(d, &pattern)?
        ))
    };
    let mut v = f
        .value
        .replace('!', "!!")
        .replace('%', "!%")
        .replace('_', "!_");
    if d == Dialect::Mssql {
        v = v.replace('[', "![");
    }
    let compare = |op: &str| {
        Ok(format!(
            "{col} {op} {}",
            literal::typed(d, f.kind, &f.value)?
        ))
    };
    match f.op {
        Op::IsNull => Ok(format!("{col} IS NULL")),
        Op::NotNull => Ok(format!("{col} IS NOT NULL")),
        Op::IsEmpty => Ok(format!("{col} = {}", literal::string(d, "")?)),
        Op::Eq => compare("="),
        Op::Ne => compare("<>"),
        Op::Gt => compare(">"),
        Op::Gte => compare(">="),
        Op::Lt => compare("<"),
        Op::Lte => compare("<="),
        Op::Contains => like(format!("%{v}%"), ""),
        Op::NotContains => like(format!("%{v}%"), "NOT "),
        Op::StartsWith => like(format!("{v}%"), ""),
        Op::EndsWith => like(format!("%{v}"), ""),
    }
}

pub fn browse_sql(d: Dialect, b: &Browse, key: &[String], limit: usize) -> Result<String> {
    let mut s = String::from("SELECT ");
    if d == Dialect::Mssql && limit > 0 {
        s.push_str(&format!("TOP ({limit}) "));
    }
    s.push_str(&format!("* FROM {}", d.qualify(&b.schema, &b.table)));
    let terms = b
        .filters
        .iter()
        .map(|f| condition(d, f))
        .collect::<Result<Vec<_>>>()?;
    if !terms.is_empty() {
        s.push_str(&format!(" WHERE {}", terms.join(" AND ")));
    }
    let order: Vec<String> = match &b.sort {
        Some((c, desc)) => vec![format!(
            "{}{}",
            d.quote_ident(c),
            if *desc { " DESC" } else { "" }
        )],
        None => key.iter().map(|k| d.quote_ident(k)).collect(),
    };
    if !order.is_empty() {
        s.push_str(&format!(" ORDER BY {}", order.join(", ")));
    }
    if d != Dialect::Mssql && limit > 0 {
        s.push_str(&format!(" LIMIT {limit}"));
    }
    Ok(s)
}

impl App {
    /// Lists what the user should confirm before this SQL runs.
    pub fn warnings(&self, connection: &str, text: &str) -> Result<Vec<Warning>> {
        let live = self.live(connection)?;
        let d = live.dialect();
        let production = live.profile.environment == "production";
        let mut out = Vec::new();
        for r in sql::units(text, d) {
            let part = &text[r.start..r.end];
            let v = sql::judge(part, d);
            for risk in &v.risks {
                out.push(Warning {
                    risk: Some(*risk),
                    verb: v.verb.clone(),
                    sql: part.into(),
                });
            }
            if production
                && v.risks.is_empty()
                && matches!(v.effect, Effect::Write | Effect::Schema)
            {
                out.push(Warning {
                    risk: None,
                    verb: v.verb,
                    sql: part.into(),
                });
            }
        }
        Ok(out)
    }

    #[boxed]
    pub async fn run(
        &self,
        connection: &str,
        tab: &str,
        text: &str,
        opts: RunOptions,
        emit: Emit,
    ) -> Result<RunSummary> {
        let live = self.live(connection)?;
        let d = live.dialect();
        let units = sql::units(text, d);
        if units.is_empty() {
            return Err(AppError::input("There is no SQL to run.").hint("Type a query first."));
        }
        if live.profile.read_only {
            for r in &units {
                if !sql::judge(&text[r.start..r.end], d).allowed_read_only() {
                    return Err(
                        AppError::read_only().at(Some(opts.offset + sql::utf16(text, r.start)))
                    );
                }
            }
        }
        if !opts.confirmed && !self.warnings(connection, text)?.is_empty() {
            return Err(AppError::input(
                "This SQL needs to be confirmed before it runs.",
            ));
        }
        let started = Instant::now();
        self.ready(&live, tab)?;
        self.drop_results(|r| r.tab == tab);
        let keeps = self.undo_days() > 0;
        for (i, r) in units.iter().enumerate() {
            let part = &text[r.start..r.end];
            let base = opts.offset + sql::utf16(text, r.start);
            let expect = match &opts.preview {
                Some(id) => self.approved(id, connection, tab, part)?,
                None => None,
            };
            let guarded = d != Dialect::Mssql
                && units.len() <= guard::MOST_STATEMENTS
                && !live.session(tab).in_transaction.load(Ordering::Relaxed)
                && (expect.is_some() || keeps)
                && sql::target(part, d).is_some();
            let guard = guarded.then_some(Guard {
                keep: true,
                expect,
                ..Default::default()
            });
            let out = self
                .unit(
                    connection,
                    tab,
                    part,
                    i,
                    opts.row_limit,
                    None,
                    true,
                    &emit,
                    guard,
                )
                .await;
            out.map_err(|e| {
                let at = e.position.map(|p| p + base).or(Some(base));
                e.at(at)
            })?;
        }
        let session = live.session(tab);
        Ok(RunSummary {
            elapsed_ms: started.elapsed().as_millis() as u64,
            statements: units.len(),
            in_transaction: matches!(d, Dialect::Sqlite | Dialect::Postgres)
                .then(|| session.in_transaction.load(Ordering::Relaxed)),
        })
    }

    /// Forgets an earlier cancel, unless a run in this tab is still busy obeying it.
    pub(super) fn ready(&self, live: &super::live::Live, tab: &str) -> Result<()> {
        let session = live.session(tab);
        if session.driver.try_lock().is_ok() {
            session.stop.store(false, Ordering::Relaxed);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    #[boxed]
    pub(super) async fn unit(
        &self,
        connection: &str,
        tab: &str,
        text: &str,
        statement: usize,
        limit: usize,
        source: Option<Source>,
        record: bool,
        emit: &Emit,
        guard: Option<Guard>,
    ) -> Result<()> {
        let live = self.live(connection)?;
        let session = live.session(tab);
        let Ok(mut slot) = session.driver.try_lock() else {
            return Err(AppError::input("This tab is still running a query.")
                .hint("Wait for it to finish, or cancel it first."));
        };
        if slot.as_ref().is_none_or(|d| d.is_closed()) {
            *slot = Some(live.open_driver().await?);
            session.in_transaction.store(false, Ordering::Relaxed);
        }
        let Some(driver) = slot.as_mut() else {
            return Err(AppError::internal("The connection is not open."));
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        {
            let _gate = session.gate.lock().await;
            // Pressed while the connection was opening, or between two statements.
            if session.stop.load(Ordering::Relaxed) {
                return Err(AppError::cancelled());
            }
            *lock(&session.running) = Some(Running {
                done: done.clone(),
                cancelled: cancelled.clone(),
                canceller: driver.canceller(),
            });
        }
        let started = Instant::now();
        let ran_at = now();
        let mut sink = StoreSink {
            app: self,
            emit,
            connection,
            tab,
            dialect: live.dialect(),
            source,
            sql: text.to_string(),
            statement,
            limit,
            cancelled: cancelled.clone(),
            started,
            last: started,
            current: None,
            state: EndState::Complete,
            affected: None,
            total: None,
            change: None,
        };
        let mut out = match &guard {
            None => driver.run(text, &mut sink).await,
            Some(g) => match guard::attempt(&live, driver.as_mut(), text, g, &done).await {
                Err(e) => Err(e),
                Ok(Ok(t)) if g.keep => {
                    if t.lasting.is_none() {
                        let verb = if t.delete { "DELETE" } else { "UPDATE" };
                        sink.change = self.keep_change(&live, verb, text, &t.set);
                    }
                    sink.done(Some(t.affected))
                }
                Ok(t) if !g.keep => {
                    *lock(&g.out) = Some(t);
                    Ok(())
                }
                Ok(_) if g.expect.is_some() => Err(guard::moved()),
                Ok(_) if cancelled.load(Ordering::Relaxed) => Err(AppError::cancelled()),
                Ok(_) => {
                    done.store(false, Ordering::Relaxed);
                    driver.run(text, &mut sink).await
                }
            },
        };
        done.store(true, Ordering::Relaxed);
        let stopped_by_user = cancelled.load(Ordering::Relaxed);
        if stopped_by_user && out.is_ok() && sink.state == EndState::Cancelled {
            out = Err(AppError::cancelled());
        }
        if let Err(e) = &out {
            sink.finish(if e.kind == ErrorKind::Cancelled {
                EndState::Cancelled
            } else {
                EndState::Failed
            });
        }
        // A cancel that is still on its way must land before another query can start.
        {
            let _gate = session.gate.lock().await;
            *lock(&session.running) = None;
        }
        let v = sql::judge(text, live.dialect());
        if v.effect == Effect::Transaction && out.is_ok() {
            let opens = matches!(v.verb.as_str(), "BEGIN" | "START");
            let nested = matches!(v.verb.as_str(), "SAVEPOINT" | "RELEASE")
                || text.to_ascii_uppercase().contains(" TO ");
            if !nested {
                session.in_transaction.store(opens, Ordering::Relaxed);
            }
        }
        if record {
            let item = HistoryItem {
                id: 0,
                connection_id: Some(connection.into()),
                connection_name: live.profile.name.clone(),
                sql: text.into(),
                ran_at,
                duration_ms: started.elapsed().as_millis() as i64,
                rows: sink.total,
                error: out.as_ref().err().map(|e| e.message.clone()),
            };
            if let Err(e) = self.db.add_history(&item) {
                tracing::warn!("history was not saved: {e}");
            }
        }
        out
    }

    #[boxed]
    pub async fn browse(
        &self,
        connection: &str,
        tab: &str,
        b: Browse,
        limit: usize,
        emit: Emit,
    ) -> Result<Browsed> {
        let live = self.live(connection)?;
        let cat = live.catalog(false).await?;
        let table = cat
            .schemas
            .iter()
            .find(|s| s.name == b.schema)
            .and_then(|s| s.tables.iter().find(|t| t.name == b.table))
            .ok_or_else(|| {
                AppError::input(format!("“{}” is not in the schema any more.", b.table))
                    .hint("Refresh the schema list.")
            })?;
        let known = |n: &String| table.columns.iter().any(|c| c.name == *n);
        if !b.filters.iter().all(|f| known(&f.column)) || !b.sort.iter().all(|(c, _)| known(c)) {
            return Err(
                AppError::input("A filter uses a column that no longer exists.")
                    .hint("Clear the filters."),
            );
        }
        let mut key = Vec::new();
        if table.kind == "table" {
            key = row_key(table, None);
            if key.is_empty() {
                key = row_key(table, Some(&live.detail(&b.schema, &b.table).await?));
            }
        }
        let locked = if table.kind != "table" {
            Some("Views are read-only here.".to_string())
        } else if live.profile.read_only {
            Some("This connection is read-only.".to_string())
        } else if key.is_empty() {
            Some("This table has no primary key or required unique index, so a single row cannot be changed safely.".to_string())
        } else {
            None
        };
        // One extra row tells us whether more exist.
        let text = browse_sql(
            live.dialect(),
            &b,
            &key,
            if limit > 0 { limit + 1 } else { 0 },
        )?;
        let source = Source {
            schema: b.schema.clone(),
            table: b.table.clone(),
            key: key
                .iter()
                .filter_map(|k| table.columns.iter().position(|c| c.name == *k))
                .collect(),
        };
        let started = Instant::now();
        self.drop_results(|r| r.tab == tab);
        self.ready(&live, tab)?;
        self.unit(
            connection,
            tab,
            &text,
            0,
            limit,
            Some(source),
            false,
            &emit,
            None,
        )
        .await?;
        Ok(Browsed {
            sql: text,
            elapsed_ms: started.elapsed().as_millis() as u64,
            key,
            locked,
        })
    }

    pub fn result(&self, id: &str) -> Result<Arc<ResultSet>> {
        lock(&self.results).get(id).cloned().ok_or_else(|| {
            AppError::new(ErrorKind::Stale, "This result was closed.").hint("Run the query again.")
        })
    }

    pub fn drop_results(&self, f: impl Fn(&ResultSet) -> bool) {
        lock(&self.results).retain(|_, r| !f(r));
    }

    pub fn rows(&self, id: &str, start: usize, count: usize) -> Result<Vec<Vec<WireCell>>> {
        let set = self.result(id)?;
        let view = lock(&set.view).clone();
        let mut store = lock(&set.store);
        let kinds: Vec<Kind> = store.columns.iter().map(|c| c.kind).collect();
        let mut out = Vec::with_capacity(count.min(1000));
        for i in start..start.saturating_add(count.min(1000)) {
            let row = match &view {
                Some(v) => match v.get(i) {
                    Some(r) => *r as usize,
                    None => break,
                },
                None => i,
            };
            let cells = store.with_row(row, |r| {
                r.zip(&kinds).map(|(c, k)| wire(&c, *k)).collect::<Vec<_>>()
            })?;
            match cells {
                Some(c) => out.push(c),
                None => break,
            }
        }
        Ok(out)
    }

    fn actual_row(set: &ResultSet, row: usize) -> usize {
        lock(&set.view)
            .as_ref()
            .and_then(|v| v.get(row))
            .map_or(row, |r| *r as usize)
    }

    pub fn cell(&self, id: &str, row: usize, column: usize) -> Result<FullCell> {
        const MAX_HEX: usize = 64 * 1024;
        let set = self.result(id)?;
        let row = Self::actual_row(&set, row);
        let found = lock(&set.store).with_row(row, |mut r| {
            r.nth(column).map(|c| {
                let complete = c.kind != Kind::Binary || c.bytes.len() <= MAX_HEX;
                let shown = if complete {
                    c
                } else {
                    Cell {
                        kind: c.kind,
                        bytes: &c.bytes[..MAX_HEX],
                    }
                };
                FullCell {
                    kind: c.kind,
                    text: shown.text().into_owned(),
                    bytes: c.bytes.len(),
                    complete,
                }
            })
        })?;
        found
            .flatten()
            .ok_or_else(|| AppError::new(ErrorKind::Stale, "That cell is no longer loaded."))
    }

    /// Filters and sorts what is already loaded. Returns the number of visible rows.
    pub fn set_view(&self, id: &str, filters: &[Filter], sort: Option<Sort>) -> Result<usize> {
        let set = self.result(id)?;
        let cancel = Arc::new(AtomicBool::new(false));
        std::mem::replace(&mut *lock(&set.view_cancel), cancel.clone())
            .store(true, Ordering::Relaxed);
        let mut store = lock(&set.store);
        let v = view::build(&mut store, filters, sort, &cancel)?;
        let n = v.as_ref().map_or(store.len(), Vec::len);
        *lock(&set.view) = v.map(Arc::new);
        Ok(n)
    }

    /// Formats chosen rows for the clipboard. Rows are positions in the current view.
    pub fn format_rows(
        &self,
        id: &str,
        ranges: &[(usize, usize)],
        columns: &[usize],
        format: Format,
        header: bool,
    ) -> Result<String> {
        const MAX: usize = 32 * 1024 * 1024;
        let set = self.result(id)?;
        let mut out = String::new();
        let table = match &set.source {
            Some(s) => set.dialect.qualify(&s.schema, &s.table),
            None => set.dialect.quote_ident("table_name"),
        };
        let mut store = lock(&set.store);
        let cols: Vec<Column> = columns
            .iter()
            .filter_map(|c| store.columns.get(*c).cloned())
            .collect();
        let mut w = Writer::new(format, set.dialect, table, header, cols);
        w.start(&mut out);
        for (from, to) in ranges {
            for i in *from..=*to {
                let row = Self::actual_row(&set, i);
                let r = store.with_row(row, |r| {
                    let all: Vec<Cell> = r.collect();
                    w.row(
                        &mut out,
                        columns.iter().filter_map(|c| all.get(*c).copied()),
                    )
                })?;
                match r {
                    Some(r) => r?,
                    None => break,
                }
                if out.len() > MAX {
                    return Err(AppError::input("That is too much to put on the clipboard.")
                        .hint("Copy fewer rows, or export the result to a file."));
                }
            }
        }
        w.finish(&mut out);
        if matches!(format, Format::Csv | Format::Tsv) && out.ends_with('\n') {
            out.pop();
        }
        Ok(out)
    }

    /// Visits every row of the current view in order.
    pub fn each_row(&self, id: &str, mut f: impl FnMut(Vec<Cell>) -> Result<bool>) -> Result<()> {
        let set = self.result(id)?;
        let view = lock(&set.view).clone();
        let mut store = lock(&set.store);
        let n = view.as_ref().map_or(store.len(), |v| v.len());
        for i in 0..n {
            let row = view.as_ref().map_or(i, |v| v[i] as usize);
            if let Some(go) = store.with_row(row, |r| f(r.collect()))?
                && !go?
            {
                break;
            }
        }
        Ok(())
    }

    pub fn columns(&self, id: &str) -> Result<Vec<Column>> {
        Ok(lock(&self.result(id)?.store).columns.to_vec())
    }

    /// Writes the SQL for staged edits and keeps it, so what runs is what was shown.
    pub fn preview_changes(&self, id: &str, edits: Vec<Edit>) -> Result<(String, Vec<String>)> {
        let set = self.result(id)?;
        let source = set.source.as_ref().ok_or_else(|| {
            AppError::input("Rows from a query cannot be edited.")
                .hint("Open the table to edit it.")
        })?;
        let edits: Vec<Edit> = edits
            .into_iter()
            .map(|e| match e {
                Edit::Update { row, values } => Edit::Update {
                    row: Self::actual_row(&set, row),
                    values,
                },
                Edit::Delete { row } => Edit::Delete {
                    row: Self::actual_row(&set, row),
                },
                insert => insert,
            })
            .collect();
        let mut store = lock(&set.store);
        let statements = changes::to_sql(set.dialect, &mut store, source, &edits)?;
        // In the order the statements run.
        let deleted = edits.iter().filter_map(|e| match e {
            Edit::Delete { row } => Some(*row),
            _ => None,
        });
        let updated = edits.iter().filter_map(|e| match e {
            Edit::Update { row, values } if !values.is_empty() => Some(*row),
            _ => None,
        });
        let mut touched = Vec::new();
        for row in deleted.chain(updated) {
            let copy = store.with_row(row, |r| {
                let mut w = RowWriter::default();
                for c in r {
                    w.cell(&c);
                }
                w.as_bytes().to_vec()
            })?;
            touched.extend(copy);
        }
        let id = new_id();
        *lock(&set.plan) = Some(EditPlan {
            id: id.clone(),
            source: source.clone(),
            columns: store.columns.clone(),
            touched,
            edits,
            statements: statements.clone(),
        });
        Ok((id, statements))
    }

    /// Runs a previewed plan in one transaction. Every statement must change exactly one
    /// row, or nothing is saved.
    #[boxed]
    pub async fn apply_changes(&self, id: &str, plan: &str) -> Result<Applied> {
        let set = self.result(id)?;
        let live = self.live(&set.connection)?;
        if live.profile.read_only {
            return Err(AppError::read_only());
        }
        let taken = lock(&set.plan).take_if(|p| p.id == plan);
        let Some(plan) = taken else {
            return Err(AppError::new(
                ErrorKind::Stale,
                "The changes were edited after this preview.",
            )
            .hint("Review the SQL again, then save."));
        };
        let started = Instant::now();
        let ran_at = now();
        let out = live.save_edits(&plan).await;
        for s in &plan.statements {
            let item = HistoryItem {
                id: 0,
                connection_id: Some(set.connection.clone()),
                connection_name: live.profile.name.clone(),
                sql: s.clone(),
                ran_at,
                duration_ms: started.elapsed().as_millis() as i64,
                rows: out.is_ok().then_some(1),
                error: out.as_ref().err().map(|e| e.message.clone()),
            };
            if let Err(e) = self.db.add_history(&item) {
                tracing::warn!("history was not saved: {e}");
            }
        }
        let kept = out?;
        let sql = plan.statements.join(";\n");
        Ok(Applied {
            saved: plan.statements.len(),
            change: kept.and_then(|set| self.keep_change(&live, "EDIT", &sql, &set)),
        })
    }

    /// Asks PostgreSQL for a plan. With `analyze` the statement really runs, inside a
    /// transaction that is always rolled back.
    #[boxed]
    pub async fn explain(
        &self,
        connection: &str,
        text: &str,
        analyze: bool,
    ) -> Result<explain::Plan> {
        let live = self.live(connection)?;
        if live.dialect() != Dialect::Postgres {
            return Err(AppError::input(
                "The visual plan is available for PostgreSQL only.",
            ));
        }
        let parts = sql::split(text, Dialect::Postgres);
        let [one] = parts.as_slice() else {
            return Err(AppError::input("Choose one statement to explain.")
                .hint("Select it, or put the cursor in it."));
        };
        let part = &text[one.start..one.end];
        let v = sql::judge(part, Dialect::Postgres);
        if analyze && live.profile.read_only && v.effect != Effect::Read {
            return Err(AppError::read_only());
        }
        let options = if analyze {
            "ANALYZE, BUFFERS, FORMAT JSON"
        } else {
            "FORMAT JSON"
        };
        let prefix = format!("EXPLAIN ({options}) ");
        let full = format!("{prefix}{part}");
        let mut d = live.open_driver().await?;
        execute(d.as_mut(), "BEGIN").await?;
        let rows = query(d.as_mut(), &full).await;
        let _ = execute(d.as_mut(), "ROLLBACK").await;
        let rows = rows.map_err(|e| {
            let base = sql::utf16(text, one.start);
            let at = e
                .position
                .map(|p| p.saturating_sub(prefix.len() as u32) + base);
            e.at(at)
        })?;
        let json = rows
            .into_iter()
            .flatten()
            .flatten()
            .next()
            .unwrap_or_default();
        explain::parse(&json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(op: Op, value: &str, kind: Kind) -> Browse {
        Browse {
            schema: "s".into(),
            table: "t".into(),
            filters: vec![BrowseFilter {
                column: "c".into(),
                kind,
                op,
                value: value.into(),
            }],
            sort: None,
        }
    }

    #[test]
    fn browse_sql_escapes_patterns_and_checks_numbers() {
        let key = ["id".to_string()];
        assert_eq!(
            browse_sql(
                Dialect::Postgres,
                &b(Op::Contains, "50%_'x", Kind::Text),
                &key,
                10
            )
            .unwrap(),
            "SELECT * FROM \"s\".\"t\" WHERE \"c\"::text ILIKE '%50!%!_''x%' ESCAPE '!' ORDER BY \"id\" LIMIT 10"
        );
        assert_eq!(
            browse_sql(
                Dialect::Mssql,
                &b(Op::StartsWith, "a[b", Kind::Text),
                &[],
                5
            )
            .unwrap(),
            "SELECT TOP (5) * FROM [s].[t] WHERE CAST([c] AS nvarchar(max)) LIKE N'a![b%' ESCAPE '!'"
        );
        assert!(browse_sql(Dialect::Postgres, &b(Op::Gt, "1 or 1=1", Kind::Int), &[], 5).is_err());
    }

    #[test]
    fn long_text_is_cut_on_a_character_boundary() {
        let s = "é".repeat(300);
        let c = Cell {
            kind: Kind::Text,
            bytes: s.as_bytes(),
        };
        match wire(&c, Kind::Text) {
            WireCell::Detailed { v, n, .. } => {
                assert_eq!((v.chars().count(), n), (200, 600));
            }
            other => panic!("{other:?}"),
        }
    }
}
