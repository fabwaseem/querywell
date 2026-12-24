// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! PostgreSQL over the simple query protocol. The server renders every value as text, so
//! nothing is lost in decoding. Statements that return rows are described first to learn
//! the column types.
use super::{Canceller, Driver, Endpoint, Flow, Sink, Target, TlsMode, tls};
use crate::core::dialect::Dialect;
use crate::core::sql;
use crate::core::value::{Column, Kind, RowWriter, unhex};
use crate::error::{AppError, ErrorKind, Result};
use async_trait::async_trait;
use futures_util::StreamExt;
use std::sync::Arc;
use std::time::Duration;
use tokio_postgres::config::SslMode;
use tokio_postgres::error::ErrorPosition;
use tokio_postgres::types::{Kind as PgKind, Type};
use tokio_postgres::{CancelToken, Client, SimpleQueryMessage};
use tokio_postgres_rustls::MakeRustlsConnect;

pub struct Postgres {
    client: Client,
    cancel: Arc<Cancel>,
    server: String,
}

struct Cancel {
    token: CancelToken,
    tls: MakeRustlsConnect,
}

#[async_trait]
impl Canceller for Cancel {
    async fn cancel(&self) {
        let work = self.token.cancel_query(self.tls.clone());
        if let Ok(Err(e)) = tokio::time::timeout(Duration::from_secs(10), work).await {
            tracing::warn!("cancel request failed: {e}");
        }
    }
}

impl Postgres {
    pub async fn open(
        target: &Target,
        password: Option<&str>,
        at: &Endpoint,
        read_only: bool,
    ) -> Result<Self> {
        let mut c = tokio_postgres::Config::new();
        // `host` is what the certificate must match; `hostaddr` is where the socket goes.
        c.host(&target.host).port(at.port).user(&target.user);
        if at.tunnelled {
            c.hostaddr(std::net::IpAddr::from([127, 0, 0, 1]));
        }
        c.dbname(if target.database.is_empty() {
            "postgres"
        } else {
            &target.database
        });
        if let Some(p) = password {
            c.password(p);
        }
        c.application_name("Querywell")
            .connect_timeout(Duration::from_secs(12));
        c.keepalives_idle(Duration::from_secs(60));
        c.ssl_mode(match target.tls {
            TlsMode::Disable => SslMode::Disable,
            TlsMode::Prefer => SslMode::Prefer,
            _ => SslMode::Require,
        });
        let tls = MakeRustlsConnect::new(tls::client_config(target.tls, &target.ca_path)?);
        let (client, conn) = tokio::time::timeout(Duration::from_secs(20), c.connect(tls.clone()))
            .await
            .map_err(|_| tls::connect_error("timed out", &target.host, target.port))?
            .map_err(|e| connect_error(e, target))?;
        tokio::spawn(async move {
            if let Err(e) = conn.await {
                tracing::info!("PostgreSQL connection ended: {e}");
            }
        });
        let cancel = Arc::new(Cancel {
            token: client.cancel_token(),
            tls,
        });
        let mut me = Self {
            client,
            cancel,
            server: String::new(),
        };
        // Everything Querywell reads or writes assumes these formats.
        let mut setup = String::from(
            "SET bytea_output = 'hex'; SET DateStyle = 'ISO, YMD'; SET IntervalStyle = 'postgres'; \
             SET standard_conforming_strings = on; SET client_encoding = 'UTF8';",
        );
        if read_only {
            setup.push_str("SET default_transaction_read_only = on;");
        }
        me.client
            .batch_execute(&setup)
            .await
            .map_err(|e| error(e, ""))?;
        let v = super::query(&mut me, "SHOW server_version").await?;
        let v = v.into_iter().flatten().flatten().next().unwrap_or_default();
        me.server = format!("PostgreSQL {}", v.split(' ').next().unwrap_or(""));
        Ok(me)
    }

    async fn describe(&self, text: &str) -> Result<Option<Vec<Column>>> {
        if !sql::returns_rows(text, Dialect::Postgres) {
            return Ok(None);
        }
        let stmt = self
            .client
            .prepare(text)
            .await
            .map_err(|e| error(e, text))?;
        Ok(Some(
            stmt.columns()
                .iter()
                .map(|c| Column::new(c.name(), type_name(c.type_()), kind(c.type_())))
                .collect(),
        ))
    }
}

fn type_name(t: &Type) -> String {
    match t.name() {
        "int2" => "smallint",
        "int4" => "integer",
        "int8" => "bigint",
        "float4" => "real",
        "float8" => "double precision",
        "bool" => "boolean",
        "bpchar" => "char",
        n => match t.kind() {
            PgKind::Array(inner) => return format!("{}[]", type_name(inner)),
            _ => return n.to_string(),
        },
    }
    .to_string()
}

fn kind(t: &Type) -> Kind {
    match t.name() {
        "int2" | "int4" | "int8" | "oid" => Kind::Int,
        "float4" | "float8" => Kind::Real,
        "numeric" => Kind::Decimal,
        "bool" => Kind::Bool,
        "bytea" => Kind::Binary,
        "json" | "jsonb" => Kind::Json,
        "date" => Kind::Date,
        "time" | "timetz" => Kind::Time,
        "timestamp" | "timestamptz" => Kind::Datetime,
        "uuid" => Kind::Uuid,
        "text" | "varchar" | "bpchar" | "name" | "citext" | "unknown" => Kind::Text,
        _ => match t.kind() {
            PgKind::Enum(_) => Kind::Text,
            PgKind::Domain(inner) => kind(inner),
            _ => Kind::Other,
        },
    }
}

fn connect_error(e: tokio_postgres::Error, target: &Target) -> AppError {
    if let Some(db) = e.as_db_error() {
        let code = db.code().code();
        return match code {
            "28P01" | "28000" => AppError::new(
                ErrorKind::Auth,
                "The server rejected that user name or password.",
            )
            .hint("Check both. Access may also be limited by the server's pg_hba.conf file."),
            "3D000" => AppError::new(
                ErrorKind::Connect,
                format!("There is no database called “{}”.", target.database),
            )
            .hint("Check the name, or leave it empty to use “postgres”."),
            "53300" => AppError::new(ErrorKind::Connect, "The server has no free connections.")
                .hint("Close other clients, or try again shortly."),
            _ => AppError::new(ErrorKind::Connect, db.message()),
        }
        .detail(format!("{} ({code})", db.message()));
    }
    let mut text = e.to_string();
    let mut src = std::error::Error::source(&e);
    while let Some(s) = src {
        text = format!("{text}: {s}");
        src = s.source();
    }
    if text.contains("password missing") {
        return AppError::new(ErrorKind::Auth, "This server needs a password.")
            .hint("Add it in the connection settings.");
    }
    if text.contains("server does not support TLS") {
        return AppError::new(ErrorKind::Tls, "This server does not offer TLS.")
            .hint("Choose “Prefer” or “Off” if you accept an unencrypted connection.");
    }
    tls::connect_error(text, &target.host, target.port)
}

fn error(e: tokio_postgres::Error, text: &str) -> AppError {
    let Some(db) = e.as_db_error() else {
        if e.is_closed() || e.to_string().contains("communicating") {
            return AppError::new(ErrorKind::Connect, "The connection to the server was lost.")
                .hint("Run it again to reconnect. Any open transaction was rolled back.")
                .detail(e);
        }
        if text.trim_start().to_ascii_lowercase().starts_with("copy") {
            return AppError::new(
                ErrorKind::Query,
                "COPY to or from the client is not supported in the editor.",
            )
            .hint("Use Import or Export instead.");
        }
        return AppError::new(ErrorKind::Query, "The server's reply could not be read.").detail(e);
    };
    if db.code().code() == "57014" {
        return AppError::cancelled().detail(db.message());
    }
    let position = match db.position() {
        // Characters, counted from 1.
        Some(ErrorPosition::Original(p)) => {
            let byte = text
                .char_indices()
                .nth((*p as usize).saturating_sub(1))
                .map_or(text.len(), |c| c.0);
            Some(sql::utf16(text, byte))
        }
        _ => None,
    };
    let kind = if db.code().code() == "25006" {
        ErrorKind::ReadOnly
    } else {
        ErrorKind::Query
    };
    let mut err = AppError::new(kind, db.message()).at(position);
    err.hint = db.hint().map(str::to_owned);
    err.detail(match db.detail() {
        Some(d) => format!("{d} ({})", db.code().code()),
        None => format!("SQLSTATE {}", db.code().code()),
    })
}

#[async_trait]
impl Driver for Postgres {
    fn dialect(&self) -> Dialect {
        Dialect::Postgres
    }

    async fn run(&mut self, text: &str, sink: &mut dyn Sink) -> Result<()> {
        let mut described = self.describe(text).await?;
        let mut stream = Box::pin(
            self.client
                .simple_query_raw(text)
                .await
                .map_err(|e| error(e, text))?,
        );
        let mut kinds: Vec<Kind> = Vec::new();
        let mut in_rows = false;
        let mut stopped = false;
        let mut w = RowWriter::default();
        while let Some(msg) = stream.next().await {
            let msg = match msg {
                Ok(m) => m,
                // The cancel we asked for ourselves after the sink had enough.
                Err(_) if stopped => break,
                Err(e) => return Err(error(e, text)),
            };
            match msg {
                SimpleQueryMessage::RowDescription(cols) => {
                    let cols = match described.take() {
                        Some(d) if d.len() == cols.len() => d,
                        _ => cols
                            .iter()
                            .map(|c| Column::new(c.name(), "", Kind::Text))
                            .collect(),
                    };
                    kinds = cols.iter().map(|c| c.kind).collect();
                    in_rows = true;
                    sink.columns(cols)?;
                }
                SimpleQueryMessage::Row(row) if !stopped => {
                    w.clear();
                    for (i, k) in kinds.iter().enumerate() {
                        match row.try_get(i).map_err(|e| error(e, text))? {
                            None => w.null(),
                            Some(v) if *k == Kind::Binary => match unhex(v) {
                                Some(b) => w.binary(&b),
                                None => w.text(Kind::Text, v),
                            },
                            Some(v) if *k == Kind::Bool => {
                                w.text(Kind::Bool, if v == "t" { "true" } else { "false" })
                            }
                            Some(v) => w.text(*k, v),
                        }
                    }
                    if sink.row(&w)? == Flow::Stop {
                        stopped = true;
                        self.cancel.cancel().await;
                    }
                }
                SimpleQueryMessage::CommandComplete(n) => {
                    let dml = sql::judge(text, Dialect::Postgres).effect == sql::Effect::Write;
                    sink.done((!in_rows && dml).then_some(n))?;
                    in_rows = false;
                }
                _ => {}
            }
        }
        if stopped && in_rows {
            sink.done(None)?;
        }
        Ok(())
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        self.cancel.clone()
    }
    fn is_closed(&self) -> bool {
        self.client.is_closed()
    }
    fn server(&self) -> String {
        self.server.clone()
    }
}
