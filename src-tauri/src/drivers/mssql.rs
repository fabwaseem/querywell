// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! SQL Server over TDS. Values arrive in binary form and are written out as exact text.
use super::{Canceller, Driver, Endpoint, Flow, Sink, Target, TlsMode, tls};
use crate::core::dialect::Dialect;
use crate::core::sql;
use crate::core::value::{Column, Kind, RowWriter};
use crate::error::{AppError, ErrorKind, Result};
use async_trait::async_trait;
use futures_util::TryStreamExt;
use std::sync::Arc;
use std::time::Duration;
use tiberius::{AuthMethod, Client, ColumnData, ColumnType, Config, EncryptionLevel, QueryItem};
use tokio::net::TcpStream;
use tokio::sync::Notify;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

/// Added to a lone INSERT, UPDATE, DELETE or MERGE so the affected row count comes back.
const COUNT: &str = "__querywell_rows";

pub struct Mssql {
    client: Client<Compat<TcpStream>>,
    stop: Arc<Stop>,
    server: String,
    closed: bool,
}

#[derive(Default)]
struct Stop(Notify);

#[async_trait]
impl Canceller for Stop {
    async fn cancel(&self) {
        // Only wakes a run that is waiting now, so a late cancel cannot hit the next query.
        self.0.notify_waiters();
    }
}

impl Mssql {
    pub async fn open(
        target: &Target,
        password: Option<&str>,
        at: &Endpoint,
        read_only: bool,
    ) -> Result<Self> {
        let mut c = Config::new();
        c.host(&target.host);
        c.port(at.port);
        if !target.database.is_empty() {
            c.database(&target.database);
        }
        c.application_name("Querywell");
        c.readonly(read_only);
        c.command_timeout(None);
        c.authentication(if target.windows_auth {
            windows_auth()?
        } else {
            AuthMethod::sql_server(&target.user, password.unwrap_or_default())
        });
        match target.tls {
            TlsMode::Disable => c.encryption(EncryptionLevel::NotSupported),
            TlsMode::Prefer => {
                c.encryption(EncryptionLevel::On);
                c.trust_cert();
            }
            TlsMode::Require => {
                c.encryption(EncryptionLevel::Required);
                c.trust_cert();
            }
            TlsMode::Verify => {
                c.encryption(EncryptionLevel::Required);
                if !target.ca_path.is_empty() {
                    c.trust_cert_ca(&target.ca_path);
                }
            }
        }
        let fail = |e: String| tls::connect_error(e, &target.host, target.port);
        let work = async {
            let tcp = TcpStream::connect((at.host.as_str(), at.port))
                .await
                .map_err(|e| fail(e.to_string()))?;
            tcp.set_nodelay(true)?;
            Client::connect(c, tcp.compat_write())
                .await
                .map_err(|e| connect_error(e, target))
        };
        let client = tokio::time::timeout(Duration::from_secs(20), work)
            .await
            .map_err(|_| fail("timed out".into()))??;
        let mut me = Self {
            client,
            stop: Arc::default(),
            server: String::new(),
            closed: false,
        };
        let v = super::query(
            &mut me,
            "SELECT CAST(SERVERPROPERTY('ProductVersion') AS nvarchar(40))",
        )
        .await?;
        let v = v.into_iter().flatten().flatten().next().unwrap_or_default();
        me.server = format!(
            "SQL Server {}",
            v.split('.').take(2).collect::<Vec<_>>().join(".")
        );
        Ok(me)
    }

    async fn stream(
        &mut self,
        text: &str,
        sink: &mut dyn Sink,
    ) -> std::result::Result<Ended, tiberius::error::Error> {
        let v = sql::judge(text, Dialect::Mssql);
        let lone = sql::split(text, Dialect::Mssql).len() == 1
            && matches!(v.verb.as_str(), "INSERT" | "UPDATE" | "DELETE" | "MERGE");
        let body = if lone {
            format!("{text}\n;SELECT CAST(@@ROWCOUNT AS bigint) AS [{COUNT}]")
        } else {
            text.to_string()
        };
        let stop = self.stop.clone();
        let mut result = tokio::select! {
            r = self.client.simple_query(body) => r?,
            () = stop.0.notified() => return Ok(Ended::Cancelled),
        };
        let (mut open, mut counting, mut any) = (false, false, false);
        let mut kinds: Vec<Kind> = Vec::new();
        let mut w = RowWriter::default();
        loop {
            let item = tokio::select! {
                i = result.try_next() => i?,
                () = stop.0.notified() => return Ok(Ended::Cancelled),
            };
            let step = match item {
                None => break,
                Some(QueryItem::Metadata(m)) => {
                    counting = m.columns().len() == 1 && m.columns()[0].name() == COUNT;
                    if counting {
                        continue;
                    }
                    let mut r = Ok(());
                    if std::mem::replace(&mut open, true) {
                        r = sink.done(None);
                    }
                    any = true;
                    let cols: Vec<Column> = m
                        .columns()
                        .iter()
                        .map(|c| {
                            let (name, kind) = describe(c.column_type());
                            Column::new(c.name(), name, kind)
                        })
                        .collect();
                    kinds = cols.iter().map(|c| c.kind).collect();
                    r.and_then(|()| sink.columns(cols)).map(|()| Flow::Continue)
                }
                Some(QueryItem::Row(row)) if counting => {
                    let n: Option<i64> = row.try_get(0)?;
                    if std::mem::take(&mut open)
                        && let Err(e) = sink.done(None)
                    {
                        return Ok(Ended::Sink(e));
                    }
                    any = true;
                    sink.done(n.and_then(|n| u64::try_from(n).ok()))
                        .map(|()| Flow::Continue)
                }
                Some(QueryItem::Row(row)) => {
                    w.clear();
                    for (i, (_, d)) in row.cells().enumerate() {
                        write(&mut w, d, kinds.get(i).copied().unwrap_or(Kind::Text));
                    }
                    sink.row(&w)
                }
            };
            match step {
                Ok(Flow::Continue) => {}
                Ok(Flow::Stop) => return Ok(Ended::Enough),
                Err(e) => return Ok(Ended::Sink(e)),
            }
        }
        if (open || !any)
            && let Err(e) = sink.done(None)
        {
            return Ok(Ended::Sink(e));
        }
        Ok(Ended::Complete)
    }
}

enum Ended {
    Complete,
    Cancelled,
    Enough,
    Sink(AppError),
}

#[cfg(windows)]
fn windows_auth() -> Result<AuthMethod> {
    Ok(AuthMethod::Integrated)
}
#[cfg(not(windows))]
fn windows_auth() -> Result<AuthMethod> {
    Err(AppError::input("Windows sign-in works only on Windows."))
}

fn connect_error(e: tiberius::error::Error, target: &Target) -> AppError {
    match &e {
        tiberius::error::Error::Server(t) => match t.code() {
            18456 => AppError::new(ErrorKind::Auth, "The server rejected that user name or password.")
                .hint("Check both. The server must also allow SQL Server sign-in, not only Windows sign-in."),
            4060 => AppError::new(ErrorKind::Connect, format!("The database “{}” could not be opened.", target.database))
                .hint("Check the name and that this login has access to it."),
            _ => AppError::new(ErrorKind::Connect, t.message()),
        }
        .detail(&e),
        _ => tls::connect_error(e, &target.host, target.port),
    }
}

fn error(e: tiberius::error::Error, text: &str) -> AppError {
    match &e {
        tiberius::error::Error::Server(t) => {
            // The server gives a line, not a column. Point at the line's first character.
            let line = t.line().saturating_sub(1) as usize;
            let start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
            let blank = text[start.min(text.len())..]
                .chars()
                .take_while(|c| c.is_whitespace());
            let start = start + blank.map(char::len_utf8).sum::<usize>();
            AppError::new(ErrorKind::Query, t.message())
                .at((t.line() > 0 && start < text.len()).then(|| sql::utf16(text, start)))
                .detail(format!(
                    "Error {}, level {}, state {}",
                    t.code(),
                    t.class(),
                    t.state()
                ))
        }
        tiberius::error::Error::Io { .. } => {
            AppError::new(ErrorKind::Connect, "The connection to the server was lost.")
                .hint("Run it again to reconnect. Any open transaction was rolled back.")
                .detail(e)
        }
        _ => AppError::new(ErrorKind::Query, "The server's reply could not be read.").detail(e),
    }
}

fn describe(t: ColumnType) -> (&'static str, Kind) {
    use ColumnType as T;
    match t {
        T::Bit | T::Bitn => ("bit", Kind::Bool),
        T::Int1 => ("tinyint", Kind::Int),
        T::Int2 => ("smallint", Kind::Int),
        T::Int4 | T::Intn => ("int", Kind::Int),
        T::Int8 => ("bigint", Kind::Int),
        T::Float4 => ("real", Kind::Real),
        T::Float8 | T::Floatn => ("float", Kind::Real),
        T::Money => ("money", Kind::Decimal),
        T::Money4 => ("smallmoney", Kind::Decimal),
        T::Decimaln => ("decimal", Kind::Decimal),
        T::Numericn => ("numeric", Kind::Decimal),
        T::Datetime4 => ("smalldatetime", Kind::Datetime),
        T::Datetime | T::Datetimen => ("datetime", Kind::Datetime),
        T::Datetime2 => ("datetime2", Kind::Datetime),
        T::DatetimeOffsetn => ("datetimeoffset", Kind::Datetime),
        T::Daten => ("date", Kind::Date),
        T::Timen => ("time", Kind::Time),
        T::Guid => ("uniqueidentifier", Kind::Uuid),
        T::BigVarBin => ("varbinary", Kind::Binary),
        T::BigBinary => ("binary", Kind::Binary),
        T::Image => ("image", Kind::Binary),
        T::Udt => ("udt", Kind::Binary),
        T::BigVarChar => ("varchar", Kind::Text),
        T::BigChar => ("char", Kind::Text),
        T::NVarchar => ("nvarchar", Kind::Text),
        T::NChar => ("nchar", Kind::Text),
        T::Text => ("text", Kind::Text),
        T::NText => ("ntext", Kind::Text),
        T::Xml => ("xml", Kind::Other),
        T::SSVariant => ("sql_variant", Kind::Other),
        T::Null => ("", Kind::Text),
    }
}

fn write(w: &mut RowWriter, d: &ColumnData<'static>, kind: Kind) {
    use ColumnData as D;
    // sql_variant columns take the kind of each value.
    let or = |k: Kind| if kind == Kind::Other { k } else { kind };
    match d {
        D::U8(Some(n)) => w.text(or(Kind::Int), &n.to_string()),
        D::I16(Some(n)) => w.text(or(Kind::Int), &n.to_string()),
        D::I32(Some(n)) => w.text(or(Kind::Int), &n.to_string()),
        D::I64(Some(n)) => w.text(or(Kind::Int), &n.to_string()),
        D::F32(Some(n)) => w.text(or(Kind::Real), &format!("{n:?}")),
        D::F64(Some(n)) if kind == Kind::Decimal => match money(*n) {
            (t, true) => w.text(Kind::Decimal, &t),
            (t, false) => w.text(Kind::Other, &t),
        },
        D::F64(Some(n)) => w.text(or(Kind::Real), &format!("{n:?}")),
        D::Bit(Some(b)) => w.text(Kind::Bool, if *b { "true" } else { "false" }),
        D::String(Some(s)) => w.text(or(Kind::Text), s),
        D::Guid(Some(g)) => w.text(Kind::Uuid, &g.to_string()),
        D::Binary(Some(b)) => w.binary(b),
        D::Numeric(Some(n)) => w.text(Kind::Decimal, &scaled(n.value(), n.scale())),
        D::Xml(Some(x)) => w.text(Kind::Other, &x.as_ref().clone().into_string()),
        D::DateTime(Some(t)) => {
            // Ticks of 1/300 s, shown to the millisecond as the server shows them.
            let f = u64::from(t.seconds_fragments());
            let ms = (f * 10 + 1) / 3;
            w.text(
                Kind::Datetime,
                &format!("{} {}", date(i64::from(t.days()) + D1900), clock(ms, 3)),
            );
        }
        D::SmallDateTime(Some(t)) => {
            let secs = u64::from(t.seconds_fragments()) * 60;
            w.text(
                Kind::Datetime,
                &format!("{} {}", date(i64::from(t.days()) + D1900), clock(secs, 0)),
            );
        }
        D::Time(Some(t)) => w.text(Kind::Time, &clock(t.increments(), t.scale())),
        D::Date(Some(x)) => w.text(Kind::Date, &date(i64::from(x.days()))),
        D::DateTime2(Some(t)) => w.text(
            Kind::Datetime,
            &format!(
                "{} {}",
                date(i64::from(t.date().days())),
                clock(t.time().increments(), t.time().scale())
            ),
        ),
        D::DateTimeOffset(Some(t)) => {
            let (d2, off) = (t.datetime2(), i64::from(t.offset()));
            w.text(
                Kind::Datetime,
                &offset(
                    i64::from(d2.date().days()),
                    d2.time().increments(),
                    d2.time().scale(),
                    off,
                ),
            );
        }
        _ => w.null(),
    }
}

/// Days from 0001-01-01 to 1900-01-01.
const D1900: i64 = 693_595;

/// The wire holds UTC and an offset in minutes; people read local time with the offset.
fn offset(days: i64, increments: u64, scale: u8, minutes: i64) -> String {
    let unit = 10i64.pow(u32::from(scale));
    let day = 86_400 * unit;
    let local = days * day + increments as i64 + minutes * 60 * unit;
    let (days, inc) = (local.div_euclid(day), local.rem_euclid(day));
    let sign = if minutes < 0 { '-' } else { '+' };
    let m = minutes.abs();
    format!(
        "{} {} {sign}{:02}:{:02}",
        date(days),
        clock(inc as u64, scale),
        m / 60,
        m % 60
    )
}

fn scaled(value: i128, scale: u8) -> String {
    let digits = value.unsigned_abs().to_string();
    let scale = usize::from(scale);
    let sign = if value < 0 { "-" } else { "" };
    if scale == 0 {
        return format!("{sign}{digits}");
    }
    let padded = format!("{digits:0>width$}", width = scale + 1);
    let (int, frac) = padded.split_at(padded.len() - scale);
    format!("{sign}{int}.{frac}")
}

/// The driver hands `money` over as a double. Below 2^53 ten-thousandths that converts
/// back exactly; above it the last digits are unknown, so the value is marked and not exact.
fn money(v: f64) -> (String, bool) {
    let n = (v * 1e4).round();
    let exact = n.abs() < 9_007_199_254_740_992.0;
    let t = scaled(n as i128, 4);
    if exact {
        (t, true)
    } else {
        (format!("≈{t}"), false)
    }
}

fn clock(increments: u64, scale: u8) -> String {
    let unit = 10u64.pow(u32::from(scale));
    let (secs, frac) = (increments / unit, increments % unit);
    let base = format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60);
    if scale == 0 {
        base
    } else {
        format!("{base}.{frac:0>width$}", width = usize::from(scale))
    }
}

/// Civil date from days since 0001-01-01 (Howard Hinnant's algorithm).
fn date(days: i64) -> String {
    let z = days + 306;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[async_trait]
impl Driver for Mssql {
    fn dialect(&self) -> Dialect {
        Dialect::Mssql
    }

    async fn run(&mut self, text: &str, sink: &mut dyn Sink) -> Result<()> {
        let ended = self.stream(text, sink).await;
        let outcome = match ended {
            Ok(Ended::Complete) => return Ok(()),
            Err(e) => {
                let e = error(e, text);
                self.closed |= e.kind == ErrorKind::Connect;
                return Err(e);
            }
            Ok(Ended::Cancelled) => Err(AppError::cancelled()),
            Ok(Ended::Enough) => sink.done(None),
            Ok(Ended::Sink(e)) => Err(e),
        };
        // The server is still sending. Tell it to stop and drain what is left.
        let drain = tokio::time::timeout(Duration::from_secs(10), self.client.cancel_query()).await;
        if !matches!(drain, Ok(Ok(()))) {
            self.closed = true;
        }
        outcome
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        self.stop.clone()
    }
    fn is_closed(&self) -> bool {
        self.closed
    }
    fn server(&self) -> String {
        self.server.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiberius::numeric::Numeric;
    use tiberius::time::{Date, DateTime, DateTime2, DateTimeOffset, SmallDateTime, Time};

    fn text(d: ColumnData<'static>, k: Kind) -> String {
        let mut w = RowWriter::default();
        write(&mut w, &d, k);
        crate::core::value::RowReader::new(w.as_bytes())
            .next()
            .unwrap()
            .text()
            .into_owned()
    }

    #[test]
    fn decimals_are_exact() {
        let n = |v, s| {
            text(
                ColumnData::Numeric(Some(Numeric::new_with_scale(v, s))),
                Kind::Decimal,
            )
        };
        assert_eq!(n(-5, 2), "-0.05");
        assert_eq!(
            n(12345678901234567890123456789012345678, 10),
            "1234567890123456789012345678.9012345678"
        );
        assert_eq!(n(100, 2), "1.00");
        assert_eq!(n(-7, 0), "-7");
    }

    #[test]
    fn money_is_exact_or_marked() {
        assert_eq!(money(-0.0001), ("-0.0001".into(), true));
        assert_eq!(money(429_499.729_6), ("429499.7296".into(), true));
        assert_eq!(money(900_719_925_474.099_1).0, "900719925474.0991");
        assert!(!money(922_337_203_685_477.6).1);
    }

    #[test]
    fn dates_and_times() {
        assert_eq!(date(0), "0001-01-01");
        assert_eq!(date(D1900), "1900-01-01");
        assert_eq!(date(3_652_058), "9999-12-31");
        assert_eq!(
            text(
                ColumnData::DateTime(Some(DateTime::new(0, 1))),
                Kind::Datetime
            ),
            "1900-01-01 00:00:00.003"
        );
        assert_eq!(
            text(
                ColumnData::DateTime(Some(DateTime::new(-1, 299))),
                Kind::Datetime
            ),
            "1899-12-31 00:00:00.997"
        );
        assert_eq!(
            text(
                ColumnData::DateTime(Some(DateTime::new(45_290, 2))),
                Kind::Datetime
            ),
            "2024-01-01 00:00:00.007"
        );
        assert_eq!(
            text(
                ColumnData::SmallDateTime(Some(SmallDateTime::new(45_290, 61))),
                Kind::Datetime
            ),
            "2024-01-01 01:01:00"
        );
        let dt = DateTime2::new(Date::new(738_885), Time::new(863_999_999_999, 7));
        assert_eq!(
            text(ColumnData::DateTime2(Some(dt)), Kind::Datetime),
            "2024-01-01 23:59:59.9999999"
        );
        // 23:59:59.9999999 UTC at +05:30 is the next morning.
        let dto = DateTimeOffset::new(dt, 330);
        assert_eq!(
            text(ColumnData::DateTimeOffset(Some(dto)), Kind::Datetime),
            "2024-01-02 05:29:59.9999999 +05:30"
        );
    }
}
