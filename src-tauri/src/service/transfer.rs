// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Import and export of files, in the background, with progress and cancel.
use super::live::Live;
use super::{App, Job};
use crate::core::csv;
use crate::core::dialect::Dialect;
use crate::core::export::{Format, Writer};
use crate::core::import::{self, CsvOptions, Row};
use crate::core::literal;
use crate::core::sql::{self, Effect};
use crate::core::value::{Cell, Column, Kind, RowReader, RowWriter};
use crate::drivers::catalog::{Catalog, TableColumn};
use crate::drivers::{Driver, Flow, Sink, execute};
use crate::error::{AppError, Result};
use async_recursion::async_recursion as boxed;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

pub type Progress = Arc<dyn Fn(u64) + Send + Sync>;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Done {
    pub rows: u64,
    pub bytes: Option<u64>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportOptions {
    pub format: Format,
    pub header: bool,
    /// Include `CREATE TABLE` statements in SQL files.
    #[serde(default)]
    pub ddl: bool,
}

/// Writes beside the target and renames at the end, so a failed export never leaves a
/// broken file or destroys the old one.
struct Output {
    file: BufWriter<tempfile::NamedTempFile>,
    path: PathBuf,
    bytes: u64,
    text: String,
}

impl Output {
    fn new(path: &Path) -> Result<Self> {
        let dir = path
            .parent()
            .ok_or_else(|| AppError::input("Choose a folder for the file."))?;
        let tmp = tempfile::Builder::new()
            .prefix(".querywell-")
            .suffix(".part")
            .tempfile_in(dir)?;
        Ok(Self {
            file: BufWriter::with_capacity(1 << 18, tmp),
            path: path.into(),
            bytes: 0,
            text: String::new(),
        })
    }
    fn flush_text(&mut self) -> Result<()> {
        self.file.write_all(self.text.as_bytes())?;
        self.bytes += self.text.len() as u64;
        self.text.clear();
        Ok(())
    }
    fn finish(mut self) -> Result<u64> {
        self.flush_text()?;
        let tmp = self
            .file
            .into_inner()
            .map_err(|e| AppError::from(e.into_error()))?;
        tmp.as_file().sync_all()?;
        tmp.persist(&self.path)
            .map_err(|e| AppError::from(e.error))?;
        Ok(self.bytes)
    }
}

struct FileSink<'a> {
    out: &'a mut Output,
    make: &'a (dyn Fn(Vec<Column>) -> Writer + Sync),
    writer: Option<Writer>,
    rows: &'a mut u64,
    job: &'a Job,
    progress: &'a Progress,
}

impl Sink for FileSink<'_> {
    fn columns(&mut self, columns: Vec<Column>) -> Result<()> {
        let w = (self.make)(columns);
        w.start(&mut self.out.text);
        self.writer = Some(w);
        Ok(())
    }
    fn row(&mut self, row: &RowWriter) -> Result<Flow> {
        if self.job.is_cancelled() {
            return Ok(Flow::Stop);
        }
        if let Some(w) = &mut self.writer {
            w.row(&mut self.out.text, RowReader::new(row.as_bytes()))?;
        }
        *self.rows += 1;
        if self.out.text.len() > 1 << 16 {
            self.out.flush_text()?;
        }
        if self.rows.is_multiple_of(5000) {
            (self.progress)(*self.rows);
        }
        Ok(Flow::Continue)
    }
    fn done(&mut self, _: Option<u64>) -> Result<()> {
        if let Some(w) = self.writer.take() {
            w.finish(&mut self.out.text);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Csv,
    Json,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub delimiter: char,
    pub names: Vec<String>,
    pub rows: Vec<Row>,
    /// Guessed type for each column if a new table is made.
    pub kinds: Vec<Kind>,
    pub types: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mapping {
    /// Position in the file.
    pub source: usize,
    pub column: String,
    /// Used only for a new table.
    #[serde(default)]
    pub type_name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPlan {
    pub source: Source,
    pub csv: CsvOptions,
    pub schema: String,
    pub table: String,
    pub create: bool,
    pub mapping: Vec<Mapping>,
}

const BATCH_ROWS: usize = 500;
const BATCH_BYTES: usize = 512 * 1024;

fn open(path: &Path) -> Result<BufReader<File>> {
    Ok(BufReader::with_capacity(1 << 18, File::open(path)?))
}

/// What a catalogue type accepts, which decides how a value is quoted.
pub fn kind_of(type_name: &str) -> Kind {
    let t = type_name.to_lowercase();
    let base = t.split(['(', ' ']).next().unwrap_or("");
    if t.ends_with("[]") || base == "interval" || base == "point" {
        return Kind::Other;
    }
    match base {
        "bit" | "bool" | "boolean" => Kind::Bool,
        "int" | "integer" | "bigint" | "smallint" | "tinyint" | "mediumint" | "int2" | "int4"
        | "int8" | "serial" | "bigserial" | "year" => Kind::Int,
        "decimal" | "numeric" | "money" | "smallmoney" => Kind::Decimal,
        "real" | "float" | "double" => Kind::Real,
        "bytea" | "blob" | "binary" | "varbinary" | "image" | "longblob" | "mediumblob"
        | "tinyblob" => Kind::Binary,
        "json" | "jsonb" => Kind::Json,
        "date" => Kind::Date,
        "time" => Kind::Time,
        "datetime" | "datetime2" | "timestamp" | "smalldatetime" => Kind::Datetime,
        "uuid" | "uniqueidentifier" => Kind::Uuid,
        _ => Kind::Text,
    }
}

/// Parents before children, so a dump loads without breaking foreign keys. Tables in a
/// cycle keep the order they were given in.
fn by_dependency(cat: &Catalog, tables: &[(String, String)]) -> Vec<(String, String)> {
    let mut left: Vec<_> = tables.to_vec();
    let mut out = Vec::new();
    while !left.is_empty() {
        let ready = left.iter().position(|(s, t)| {
            !cat.foreign_keys.iter().any(|f| {
                f.schema == *s
                    && f.table == *t
                    && (f.ref_schema != *s || f.ref_table != *t)
                    && left
                        .iter()
                        .any(|(rs, rt)| *rs == f.ref_schema && *rt == f.ref_table)
            })
        });
        out.push(left.remove(ready.unwrap_or(0)));
    }
    out
}

impl App {
    pub fn export_result(
        &self,
        result: &str,
        path: &str,
        o: &ExportOptions,
        job: &Job,
        progress: &Progress,
    ) -> Result<Done> {
        let path = self.files.check(path)?;
        let started = Instant::now();
        let set = self.result(result)?;
        let table = match &set.source {
            Some(s) => set.dialect.qualify(&s.schema, &s.table),
            None => set.dialect.quote_ident("exported_rows"),
        };
        let mut w = Writer::new(
            o.format,
            set.dialect,
            table,
            o.header,
            self.columns(result)?,
        );
        let mut out = Output::new(&path)?;
        w.start(&mut out.text);
        let mut rows = 0;
        self.each_row(result, |cells: Vec<Cell>| {
            if job.is_cancelled() {
                return Err(AppError::cancelled());
            }
            w.row(&mut out.text, cells.into_iter())?;
            rows += 1;
            if out.text.len() > 1 << 16 {
                out.flush_text()?;
            }
            if rows % 5000 == 0 {
                progress(rows);
            }
            Ok(true)
        })?;
        w.finish(&mut out.text);
        Ok(Done {
            rows,
            bytes: Some(out.finish()?),
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }

    /// Streams whole tables from the server to a file. SQL files may hold several tables.
    #[boxed]
    pub async fn export_tables(
        &self,
        connection: &str,
        tables: &[(String, String)],
        path: &str,
        o: &ExportOptions,
        job: &Job,
        progress: &Progress,
    ) -> Result<Done> {
        let path = self.files.check(path)?;
        if tables.is_empty() || (tables.len() > 1 && o.format != Format::Sql) {
            return Err(AppError::input(
                "Choose one table, or use the SQL format for several.",
            ));
        }
        let live = self.live(connection)?;
        let dialect = live.dialect();
        let started = Instant::now();
        let mut out = Output::new(&path)?;
        let mut rows = 0;
        let mut driver = live.open_driver().await?;
        job.watch(driver.canceller());
        let cat = live.catalog(false).await?;
        let mut later = String::new();
        for (schema, table) in by_dependency(&cat, tables) {
            let name = dialect.qualify(&schema, &table);
            if o.format == Format::Sql && o.ddl {
                let ddl = live.detail(&schema, &table).await?.ddl;
                // Indexes and triggers come after the rows: faster, and triggers must not fire.
                for (i, r) in sql::split(&ddl, dialect).iter().enumerate() {
                    let text = &ddl[r.start..r.end];
                    if i == 0 {
                        out.text.push_str(&format!("{text};\n\n"))
                    } else {
                        later.push_str(&format!("{text};\n\n"))
                    }
                }
            }
            let found = cat
                .schemas
                .iter()
                .find(|s| s.name == schema)
                .and_then(|s| s.tables.iter().find(|t| t.name == table));
            let columns = found.map(|t| t.columns.as_slice()).unwrap_or_default();
            let always = columns
                .iter()
                .any(|c| c.identity.as_deref() == Some("ALWAYS"));
            let mut select = "*".to_string();
            if o.format == Format::Sql {
                // Computed columns cannot be inserted, so they are left for the server to fill.
                let stored: Vec<_> = columns
                    .iter()
                    .filter(|c| !c.generated || c.identity.is_some())
                    .map(|c| dialect.quote_ident(&c.name))
                    .collect();
                if stored.len() < columns.len() {
                    select = stored.join(", ");
                }
                if always && dialect == Dialect::Mssql {
                    out.text
                        .push_str(&format!("SET IDENTITY_INSERT {name} ON;\n"));
                    later.insert_str(0, &format!("SET IDENTITY_INSERT {name} OFF;\n"));
                }
                if o.ddl && dialect == Dialect::Postgres {
                    let counted = |c: &&TableColumn| {
                        c.identity.is_some()
                            || c.default
                                .as_ref()
                                .is_some_and(|d| d.starts_with("nextval("))
                    };
                    for c in columns.iter().filter(counted) {
                        later.push_str(&format!(
                            "SELECT setval(pg_get_serial_sequence({}, {}), coalesce(max({col}), 1), max({col}) IS NOT NULL) FROM {name};\n\n",
                            literal::string(dialect, &name)?,
                            literal::string(dialect, &c.name)?,
                            col = dialect.quote_ident(&c.name)
                        ));
                    }
                }
            }
            let make = |c: Vec<Column>| {
                let mut w = Writer::new(o.format, dialect, name.clone(), o.header, c);
                if always && dialect == Dialect::Postgres {
                    w.before_values = "OVERRIDING SYSTEM VALUE ";
                }
                w
            };
            let mut sink = FileSink {
                out: &mut out,
                make: &make,
                writer: None,
                rows: &mut rows,
                job,
                progress,
            };
            driver
                .run(&format!("SELECT {select} FROM {name}"), &mut sink)
                .await?;
            if job.is_cancelled() {
                return Err(AppError::cancelled());
            }
            if o.format == Format::Sql {
                out.text.push('\n');
            }
        }
        out.text.push_str(&later);
        Ok(Done {
            rows,
            bytes: Some(out.finish()?),
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }

    pub fn import_preview(
        &self,
        path: &str,
        source: Source,
        csv: Option<CsvOptions>,
        dialect: Dialect,
    ) -> Result<(ImportPreview, CsvOptions)> {
        const ROWS: usize = 200;
        let path = self.files.check(path)?;
        let opts = match csv {
            Some(o) => o,
            None => {
                let mut head = vec![0; 1 << 16];
                let n = File::open(&path)?.read(&mut head)?;
                let delimiter = csv::sniff(&String::from_utf8_lossy(&head[..n]));
                CsvOptions {
                    delimiter,
                    header: true,
                    empty_is_null: true,
                }
            }
        };
        let mut rows: Vec<Row> = Vec::new();
        let names = match source {
            Source::Csv => import::csv_rows(open(&path)?, opts, |r| {
                rows.push(r);
                Ok(rows.len() < ROWS)
            })?,
            Source::Json => import::json_rows(open(&path)?, |_, r| {
                rows.push(r);
                Ok(rows.len() < ROWS)
            })?,
        };
        rows.iter_mut().for_each(|r| r.resize(names.len(), None));
        if names.is_empty() {
            return Err(
                AppError::input("That file has no rows in it.").hint("Choose a different file.")
            );
        }
        let kinds: Vec<Kind> = (0..names.len())
            .map(|i| import::guess(&rows.iter().map(|r| r[i].clone()).collect::<Vec<_>>()))
            .collect();
        let types = kinds
            .iter()
            .map(|k| import::type_for(dialect, *k).to_string())
            .collect();
        rows.truncate(20);
        Ok((
            ImportPreview {
                delimiter: opts.delimiter,
                names,
                rows,
                kinds,
                types,
            },
            opts,
        ))
    }

    /// Loads a file in one transaction: every row arrives or none does.
    #[boxed]
    pub async fn import(
        &self,
        connection: &str,
        path: &str,
        plan: &ImportPlan,
        job: &Job,
        progress: &Progress,
    ) -> Result<Done> {
        let path = self.files.check(path)?;
        let live = self.live(connection)?;
        if live.profile.read_only {
            return Err(AppError::read_only());
        }
        if plan.mapping.is_empty() {
            return Err(AppError::input("Choose at least one column to import."));
        }
        let d = live.dialect();
        let table = d.qualify(&plan.schema, &plan.table);
        let columns = target_columns(&live, plan).await?;
        let started = Instant::now();
        let mut driver = live.open_driver().await?;
        job.watch(driver.canceller());
        if plan.create {
            // Checked here so a typed type name cannot carry extra SQL.
            let ok = |t: &str| {
                !t.trim().is_empty()
                    && t.chars()
                        .all(|c| c.is_ascii_alphanumeric() || " (),_[]".contains(c))
            };
            if let Some(m) = plan.mapping.iter().find(|m| !ok(&m.type_name)) {
                return Err(AppError::input(format!(
                    "“{}” is not a valid type for {}.",
                    m.type_name, m.column
                )));
            }
        }
        execute(driver.as_mut(), d.begin()).await?;
        let work = async {
            if plan.create {
                let cols: Vec<String> = plan
                    .mapping
                    .iter()
                    .map(|m| format!("{} {}", d.quote_ident(&m.column), m.type_name))
                    .collect();
                execute(
                    driver.as_mut(),
                    &format!("CREATE TABLE {table} (\n    {}\n)", cols.join(",\n    ")),
                )
                .await?;
            }
            load(
                driver.as_mut(),
                &path,
                plan,
                &table,
                &columns,
                job,
                progress,
            )
            .await
        }
        .await;
        let rows = match work {
            Ok(n) => {
                execute(driver.as_mut(), d.commit()).await?;
                n
            }
            Err(e) => {
                let _ = execute(driver.as_mut(), d.rollback()).await;
                return Err(if job.is_cancelled() {
                    AppError::new(
                        crate::error::ErrorKind::Cancelled,
                        "You cancelled the import. No rows were added.",
                    )
                } else {
                    e
                });
            }
        };
        if plan.create {
            live.catalog(true).await?;
        }
        Ok(Done {
            rows,
            bytes: None,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }

    /// Runs a SQL file. It is wrapped in a transaction unless it manages its own.
    #[boxed]
    pub async fn import_sql(
        &self,
        connection: &str,
        path: &str,
        confirmed: bool,
        job: &Job,
        progress: &Progress,
    ) -> Result<Done> {
        const MAX: u64 = 512 * 1024 * 1024;
        let path = self.files.check(path)?;
        let live = self.live(connection)?;
        if std::fs::metadata(&path)?.len() > MAX {
            return Err(AppError::input("SQL files over 512 MB are not supported.")
                .hint("Split the file and import the parts in order."));
        }
        let text = String::from_utf8(std::fs::read(&path)?).map_err(|e| {
            AppError::input("That SQL file is not UTF-8 text.")
                .hint("Save it as UTF-8, then try again.")
                .detail(e.utf8_error())
        })?;
        let text = text.trim_start_matches('\u{feff}');
        let d = live.dialect();
        let units = sql::units(text, d);
        if units.is_empty() {
            return Err(AppError::input("That file has no SQL statements in it."));
        }
        let verdicts: Vec<_> = units
            .iter()
            .map(|r| sql::judge(&text[r.start..r.end], d))
            .collect();
        if live.profile.read_only && !verdicts.iter().all(|v| v.allowed_read_only()) {
            return Err(AppError::read_only());
        }
        if !confirmed && !self.warnings(connection, text)?.is_empty() {
            return Err(AppError::input(
                "This file needs to be confirmed before it runs.",
            ));
        }
        let own = verdicts.iter().any(|v| v.effect == Effect::Transaction);
        let started = Instant::now();
        let mut driver = live.open_driver().await?;
        job.watch(driver.canceller());
        if !own {
            execute(driver.as_mut(), d.begin()).await?;
        }
        for (i, r) in units.iter().enumerate() {
            let step = if job.is_cancelled() {
                Err(AppError::cancelled())
            } else {
                execute(driver.as_mut(), &text[r.start..r.end]).await
            };
            if let Err(e) = step {
                if !own {
                    let _ = execute(driver.as_mut(), d.rollback()).await;
                }
                let line = text[..r.start].matches('\n').count() + 1;
                let kept = if own {
                    "Earlier statements may have been saved."
                } else {
                    "Nothing was saved."
                };
                return Err(AppError {
                    message: format!("Statement {} on line {line} failed: {}", i + 1, e.message),
                    hint: Some(kept.into()),
                    position: None,
                    ..e
                });
            }
            if i % 200 == 0 {
                progress(i as u64);
            }
        }
        if !own {
            execute(driver.as_mut(), d.commit()).await?;
        }
        live.catalog(true).await?;
        Ok(Done {
            rows: units.len() as u64,
            bytes: None,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }

    /// Everything Querywell stores, as readable JSON. Secrets are never included.
    pub fn export_user_data(&self, path: &str) -> Result<()> {
        let path = self.files.check(path)?;
        let mut history = Vec::new();
        let mut before = None;
        loop {
            let page = self.db.history("", before, 1000)?;
            let Some(last) = page.last() else { break };
            before = Some(last.id);
            history.extend(page);
        }
        let all = serde_json::json!({
            "app": "Querywell",
            "exportedAt": crate::db::now(),
            "note": "Passwords and API keys stay in the system's own keychain and are not in this file.",
            "connections": self.db.profiles()?,
            "saved": self.db.saved()?,
            "history": history,
        });
        let mut out = Output::new(&path)?;
        out.text = serde_json::to_string_pretty(&all)?;
        out.finish()?;
        Ok(())
    }
}

#[boxed]
async fn target_columns(live: &Live, plan: &ImportPlan) -> Result<Vec<(String, Kind)>> {
    if plan.create {
        return Ok(plan
            .mapping
            .iter()
            .map(|m| (m.column.clone(), kind_of(&m.type_name)))
            .collect());
    }
    let cat = live.catalog(false).await?;
    let table = cat
        .schemas
        .iter()
        .find(|s| s.name == plan.schema)
        .and_then(|s| s.tables.iter().find(|t| t.name == plan.table))
        .ok_or_else(|| {
            AppError::input("That table no longer exists.").hint("Refresh the schema list.")
        })?;
    plan.mapping
        .iter()
        .map(|m| {
            let c = table.columns.iter().find(|c| c.name == m.column);
            let c = c.ok_or_else(|| {
                AppError::input(format!("{} has no column “{}”.", plan.table, m.column))
            })?;
            Ok((c.name.clone(), kind_of(&c.type_name)))
        })
        .collect()
}

#[boxed]
async fn load(
    driver: &mut dyn Driver,
    path: &Path,
    plan: &ImportPlan,
    table: &str,
    columns: &[(String, Kind)],
    job: &Job,
    progress: &Progress,
) -> Result<u64> {
    // The file is read on a blocking thread; a small channel keeps memory flat.
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<Row>>(4);
    let (path, plan) = (path.to_path_buf(), plan.clone());
    let reader = tokio::task::spawn_blocking(move || {
        let mut batch: Vec<Row> = Vec::new();
        let mut size = 0;
        let mut push = |r: Row| -> Result<bool> {
            let row: Row = plan
                .mapping
                .iter()
                .map(|m| r.get(m.source).cloned().flatten())
                .collect();
            size += row.iter().flatten().map(String::len).sum::<usize>();
            batch.push(row);
            if batch.len() >= BATCH_ROWS || size > BATCH_BYTES {
                size = 0;
                return Ok(tx.blocking_send(std::mem::take(&mut batch)).is_ok());
            }
            Ok(true)
        };
        match plan.source {
            Source::Csv => import::csv_rows(open(&path)?, plan.csv, push)?,
            Source::Json => import::json_rows(open(&path)?, |_, r| push(r))?,
        };
        if !batch.is_empty() {
            let _ = tx.blocking_send(batch);
        }
        Ok::<_, AppError>(())
    });
    let mut rows = 0;
    while let Some(batch) = rx.recv().await {
        if job.is_cancelled() {
            return Err(AppError::cancelled());
        }
        let text = import::insert_sql(driver.dialect(), table, columns, &batch, rows + 1)?;
        execute(driver, &text).await.map_err(|e| AppError {
            message: format!(
                "Rows {} to {} were rejected: {}",
                rows + 1,
                rows + batch.len() as u64,
                e.message
            ),
            hint: Some("No rows were added. Check the column mapping and the values.".into()),
            position: None,
            ..e
        })?;
        rows += batch.len() as u64;
        progress(rows);
    }
    reader
        .await
        .map_err(|e| AppError::internal("The file could not be read.").detail(e))??;
    Ok(rows)
}
