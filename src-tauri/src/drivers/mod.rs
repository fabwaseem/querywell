// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! One trait over every database engine. A driver runs a unit of SQL and pushes encoded
//! rows into a sink; a canceller stops it from another task.
pub mod catalog;
pub mod mssql;
pub mod mysql;
pub mod postgres;
pub mod sqlite;
pub mod tls;
pub mod tunnel;

use crate::core::dialect::Dialect;
use crate::core::value::{Column, RowReader, RowWriter};
use crate::error::Result;
use async_recursion::async_recursion as boxed;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Continue,
    /// The sink has all it wants, or the user cancelled. Stop the server's work too.
    Stop,
}

/// Receives the output of a run. Everything is pushed in order.
pub trait Sink: Send {
    fn columns(&mut self, columns: Vec<Column>) -> Result<()>;
    fn row(&mut self, row: &RowWriter) -> Result<Flow>;
    /// Ends the current result set, or reports a statement that returned none.
    fn done(&mut self, affected: Option<u64>) -> Result<()>;
}

#[async_trait]
pub trait Driver: Send {
    fn dialect(&self) -> Dialect;
    /// Runs one unit: a statement, or a T-SQL batch.
    async fn run(&mut self, sql: &str, sink: &mut dyn Sink) -> Result<()>;
    fn canceller(&self) -> Arc<dyn Canceller>;
    fn is_closed(&self) -> bool;
    /// A short server version for the status bar.
    fn server(&self) -> String;
}

#[async_trait]
pub trait Canceller: Send + Sync {
    async fn cancel(&self);
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TlsMode {
    Disable,
    /// Encrypt when the server offers it. The certificate is not checked.
    #[default]
    Prefer,
    /// Always encrypt. The certificate is not checked.
    Require,
    /// Always encrypt and check the certificate and host name.
    Verify,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SshAuth {
    #[default]
    Password,
    Key,
    Agent,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SshConfig {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: SshAuth,
    pub key_path: String,
}

/// Everything needed to connect except secrets.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Target {
    /// SQLite only.
    pub path: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub database: String,
    pub tls: TlsMode,
    pub ca_path: String,
    /// SQL Server only: use the signed-in Windows account.
    pub windows_auth: bool,
    pub ssh: SshConfig,
}

/// Where to open the socket. With a tunnel this is a local port, while `Target::host`
/// stays the name the certificate must match.
#[derive(Debug, Clone)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
    pub tunnelled: bool,
}

/// Boxed because the compiler cannot prove `Send` through the engines' nested futures.
#[boxed]
pub async fn open(
    dialect: Dialect,
    target: &Target,
    password: Option<&str>,
    endpoint: &Endpoint,
    read_only: bool,
) -> Result<Box<dyn Driver>> {
    let driver: Box<dyn Driver> = match dialect {
        Dialect::Sqlite => Box::new(sqlite::Sqlite::open(&target.path, read_only)?),
        Dialect::Postgres => {
            Box::new(postgres::Postgres::open(target, password, endpoint, read_only).await?)
        }
        Dialect::Mysql => {
            Box::new(mysql::Mysql::open(target, password, endpoint, read_only).await?)
        }
        Dialect::Mssql => {
            Box::new(mssql::Mssql::open(target, password, endpoint, read_only).await?)
        }
    };
    Ok(driver)
}

/// Collects small results, such as catalogue queries, as text.
#[derive(Default)]
pub struct Collect {
    pub rows: Vec<Vec<Option<String>>>,
    pub affected: Option<u64>,
}

impl Sink for Collect {
    fn columns(&mut self, _: Vec<Column>) -> Result<()> {
        self.rows.clear();
        Ok(())
    }
    fn row(&mut self, row: &RowWriter) -> Result<Flow> {
        self.rows.push(
            RowReader::new(row.as_bytes())
                .map(|c| (!c.is_null()).then(|| c.text().into_owned()))
                .collect(),
        );
        Ok(Flow::Continue)
    }
    fn done(&mut self, affected: Option<u64>) -> Result<()> {
        self.affected = affected;
        Ok(())
    }
}

#[boxed]
pub async fn query(d: &mut dyn Driver, sql: &str) -> Result<Vec<Vec<Option<String>>>> {
    let mut c = Collect::default();
    d.run(sql, &mut c).await?;
    Ok(c.rows)
}

#[boxed]
pub async fn execute(d: &mut dyn Driver, sql: &str) -> Result<u64> {
    let mut c = Collect::default();
    d.run(sql, &mut c).await?;
    Ok(c.affected.unwrap_or(0))
}
