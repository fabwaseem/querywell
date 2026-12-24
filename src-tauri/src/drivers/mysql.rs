// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! MySQL and MariaDB over the text protocol, so numbers and dates arrive as the server
//! wrote them.
use super::{Canceller, Driver, Endpoint, Flow, Sink, Target, TlsMode, tls};
use crate::core::dialect::Dialect;
use crate::core::sql;
use crate::core::value::{Column, Kind, RowWriter};
use crate::error::{AppError, ErrorKind, Result};
use async_trait::async_trait;
use mysql_async::consts::{ColumnFlags, ColumnType};
use mysql_async::prelude::Queryable;
use mysql_async::{Conn, Opts, OptsBuilder, SslOpts, Value};
use std::sync::Arc;
use std::time::Duration;

pub struct Mysql {
    conn: Conn,
    cancel: Arc<Kill>,
    server: String,
    closed: bool,
}

struct Kill {
    opts: Opts,
    id: u32,
}

#[async_trait]
impl Canceller for Kill {
    async fn cancel(&self) {
        let work = async {
            let mut c = Conn::new(self.opts.clone()).await?;
            c.query_drop(format!("KILL QUERY {}", self.id)).await?;
            c.disconnect().await
        };
        if let Ok(Err(e)) = tokio::time::timeout(Duration::from_secs(10), work).await {
            tracing::warn!("KILL QUERY failed: {e}");
        }
    }
}

impl Mysql {
    pub async fn open(
        target: &Target,
        password: Option<&str>,
        at: &Endpoint,
        read_only: bool,
    ) -> Result<Self> {
        let base = OptsBuilder::default()
            .ip_or_hostname(at.host.clone())
            .tcp_port(at.port)
            .user(Some(target.user.clone()))
            .pass(password.map(str::to_owned))
            .db_name((!target.database.is_empty()).then(|| target.database.clone()))
            .prefer_socket(false)
            // Report matched rows, so an update to the same value still counts.
            .client_found_rows(true)
            .tcp_keepalive(Some(Duration::from_secs(60)));
        let plain: Opts = base.clone().ssl_opts(None).into();
        let opts: Opts = if target.tls == TlsMode::Disable {
            plain.clone()
        } else {
            let mut ssl = SslOpts::default();
            if target.tls == TlsMode::Verify {
                let certs = tls::roots(&target.ca_path)?;
                ssl = ssl
                    .with_root_certs(certs.into_iter().map(|c| c.to_vec().into()).collect())
                    .with_danger_tls_hostname_override(Some(target.host.clone()));
            } else {
                ssl = ssl
                    .with_danger_accept_invalid_certs(true)
                    .with_danger_skip_domain_validation(true);
            }
            base.ssl_opts(ssl).into()
        };
        let connect = |o: Opts| async {
            tokio::time::timeout(Duration::from_secs(20), Conn::new(o))
                .await
                .map_err(|_| tls::connect_error("timed out", &target.host, target.port))
        };
        let (mut conn, used) = match connect(opts.clone()).await? {
            Ok(c) => (c, opts),
            Err(e) if target.tls == TlsMode::Prefer && no_tls(&e) => {
                let c = connect(plain.clone())
                    .await?
                    .map_err(|e| connect_error(e, target))?;
                (c, plain)
            }
            Err(e) => return Err(connect_error(e, target)),
        };
        // Literals Querywell writes rely on backslash escapes being on.
        for setup in [
            "SET NAMES utf8mb4",
            "SET SESSION sql_mode = REPLACE(@@SESSION.sql_mode, 'NO_BACKSLASH_ESCAPES', '')",
        ] {
            conn.query_drop(setup).await.map_err(error)?;
        }
        if read_only {
            conn.query_drop("SET SESSION TRANSACTION READ ONLY")
                .await
                .map_err(error)?;
        }
        let version: Option<String> = conn.query_first("SELECT VERSION()").await.map_err(error)?;
        let version = version.unwrap_or_default();
        let maria = version.to_lowercase().contains("mariadb");
        let short = version.split('-').next().unwrap_or("").to_string();
        let cancel = Arc::new(Kill {
            // Given up front, so the connection that cancels does not first ask the server.
            opts: OptsBuilder::from_opts(used)
                .max_allowed_packet(Some(1 << 24))
                .wait_timeout(Some(60))
                .into(),
            id: conn.id(),
        });
        Ok(Self {
            conn,
            cancel,
            server: format!("{} {short}", if maria { "MariaDB" } else { "MySQL" }),
            closed: false,
        })
    }
}

fn no_tls(e: &mysql_async::Error) -> bool {
    matches!(
        e,
        mysql_async::Error::Driver(mysql_async::DriverError::NoClientSslFlagFromServer)
    )
}

fn connect_error(e: mysql_async::Error, target: &Target) -> AppError {
    if let mysql_async::Error::Server(s) = &e {
        return match s.code {
            1045 | 1698 => AppError::new(
                ErrorKind::Auth,
                "The server rejected that user name or password.",
            )
            .hint("Check both. MySQL accounts are also tied to the host you connect from."),
            1049 => AppError::new(
                ErrorKind::Connect,
                format!("There is no database called “{}”.", target.database),
            )
            .hint("Check the name, or leave it empty to browse every database."),
            1040 => AppError::new(ErrorKind::Connect, "The server has no free connections.")
                .hint("Close other clients, or try again shortly."),
            _ => AppError::new(ErrorKind::Connect, s.message.clone()),
        }
        .detail(&e);
    }
    if no_tls(&e) {
        return AppError::new(ErrorKind::Tls, "This server does not offer TLS.")
            .hint("Choose “Prefer” or “Off” if you accept an unencrypted connection.");
    }
    tls::connect_error(e, &target.host, target.port)
}

fn error(e: mysql_async::Error) -> AppError {
    match &e {
        mysql_async::Error::Server(s) => match s.code {
            1317 | 1028 => AppError::cancelled(),
            1792 => AppError::new(ErrorKind::ReadOnly, s.message.clone()),
            _ => AppError::new(ErrorKind::Query, s.message.clone())
                .detail(format!("Error {} ({})", s.code, s.state)),
        },
        _ => AppError::new(ErrorKind::Connect, "The connection to the server was lost.")
            .hint("Run it again to reconnect. Any open transaction was rolled back.")
            .detail(e),
    }
}

/// `BINARY` data is flagged by character set 63; without that, blobs are text columns.
fn describe(c: &mysql_async::Column) -> Column {
    use ColumnType::*;
    let raw = c.character_set() == 63;
    let unsigned = c.flags().contains(ColumnFlags::UNSIGNED_FLAG);
    let int = |n: &str| {
        (
            format!("{n}{}", if unsigned { " unsigned" } else { "" }),
            Kind::Int,
        )
    };
    let own = |n: &str, k: Kind| (n.to_string(), k);
    let (name, kind) = match c.column_type() {
        MYSQL_TYPE_TINY => int("tinyint"),
        MYSQL_TYPE_SHORT => int("smallint"),
        MYSQL_TYPE_INT24 => int("mediumint"),
        MYSQL_TYPE_LONG => int("int"),
        MYSQL_TYPE_LONGLONG => int("bigint"),
        MYSQL_TYPE_YEAR => own("year", Kind::Int),
        MYSQL_TYPE_BIT => own("bit", Kind::Int),
        MYSQL_TYPE_FLOAT => own("float", Kind::Real),
        MYSQL_TYPE_DOUBLE => own("double", Kind::Real),
        MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL => own("decimal", Kind::Decimal),
        MYSQL_TYPE_DATE | MYSQL_TYPE_NEWDATE => own("date", Kind::Date),
        MYSQL_TYPE_TIME | MYSQL_TYPE_TIME2 => own("time", Kind::Time),
        MYSQL_TYPE_DATETIME | MYSQL_TYPE_DATETIME2 => own("datetime", Kind::Datetime),
        MYSQL_TYPE_TIMESTAMP | MYSQL_TYPE_TIMESTAMP2 => own("timestamp", Kind::Datetime),
        MYSQL_TYPE_JSON => own("json", Kind::Json),
        MYSQL_TYPE_GEOMETRY => own("geometry", Kind::Binary),
        MYSQL_TYPE_TINY_BLOB | MYSQL_TYPE_MEDIUM_BLOB | MYSQL_TYPE_LONG_BLOB | MYSQL_TYPE_BLOB => {
            if raw {
                own("blob", Kind::Binary)
            } else {
                own("text", Kind::Text)
            }
        }
        MYSQL_TYPE_VARCHAR | MYSQL_TYPE_VAR_STRING if raw => own("varbinary", Kind::Binary),
        MYSQL_TYPE_STRING if raw => own("binary", Kind::Binary),
        MYSQL_TYPE_STRING if c.flags().contains(ColumnFlags::ENUM_FLAG) => own("enum", Kind::Text),
        MYSQL_TYPE_STRING if c.flags().contains(ColumnFlags::SET_FLAG) => own("set", Kind::Text),
        MYSQL_TYPE_STRING => own("char", Kind::Text),
        _ => own("varchar", Kind::Text),
    };
    Column::new(c.name_str(), name, kind)
}

fn write(w: &mut RowWriter, v: &Value, col: &Column) {
    match v {
        Value::NULL => w.null(),
        Value::Bytes(b) if col.type_name == "bit" => {
            let n = b.iter().fold(0u64, |n, b| (n << 8) | u64::from(*b));
            w.text(Kind::Int, &n.to_string());
        }
        Value::Bytes(b) if col.kind == Kind::Binary => w.binary(b),
        Value::Bytes(b) => w.text_bytes(col.kind, b),
        // The text protocol only sends bytes; these keep the match total.
        Value::Int(n) => w.text(col.kind, &n.to_string()),
        Value::UInt(n) => w.text(col.kind, &n.to_string()),
        Value::Float(n) => w.text(col.kind, &n.to_string()),
        Value::Double(n) => w.text(col.kind, &n.to_string()),
        other => w.text(col.kind, other.as_sql(false).trim_matches('\'')),
    }
}

#[async_trait]
impl Driver for Mysql {
    fn dialect(&self) -> Dialect {
        Dialect::Mysql
    }

    async fn run(&mut self, text: &str, sink: &mut dyn Sink) -> Result<()> {
        let mut stopped = false;
        let outcome: Result<()> = async {
            let mut result = self.conn.query_iter(text).await.map_err(error)?;
            let mut w = RowWriter::default();
            // A stored procedure can return several result sets.
            loop {
                let columns: Vec<Column> = result.columns_ref().iter().map(describe).collect();
                if columns.is_empty() {
                    let n = result.affected_rows();
                    if result.is_empty() {
                        let dml = sql::judge(text, Dialect::Mysql).effect == sql::Effect::Write;
                        sink.done(dml.then_some(n))?;
                        break;
                    }
                    while result.next().await.map_err(error)?.is_some() {}
                    continue;
                }
                sink.columns(columns.clone())?;
                loop {
                    let row = match result.next().await {
                        Ok(Some(r)) => r,
                        Ok(None) => break,
                        Err(_) if stopped => return sink.done(None),
                        Err(e) => return Err(error(e)),
                    };
                    if stopped {
                        continue;
                    }
                    w.clear();
                    for (i, c) in columns.iter().enumerate() {
                        write(&mut w, row.as_ref(i).unwrap_or(&Value::NULL), c);
                    }
                    if sink.row(&w)? == Flow::Stop {
                        stopped = true;
                        self.cancel.cancel().await;
                    }
                }
                sink.done(None)?;
                if result.is_empty() || stopped {
                    break;
                }
            }
            result
                .drop_result()
                .await
                .or_else(|e| if stopped { Ok(()) } else { Err(error(e)) })
        }
        .await;
        if let Err(e) = &outcome {
            self.closed |= e.kind == ErrorKind::Connect;
        }
        outcome
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        self.cancel.clone()
    }
    fn is_closed(&self) -> bool {
        self.closed || self.conn.is_disconnected()
    }
    fn server(&self) -> String {
        self.server.clone()
    }
}
