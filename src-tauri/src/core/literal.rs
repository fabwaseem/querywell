// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Turns values into SQL text. The user reads this text before it runs, and exactly this
//! text is what runs.
use super::dialect::Dialect;
use super::number;
use super::value::{Cell, Kind, hex, unhex};
use crate::error::{AppError, Result};

pub fn string(dialect: Dialect, s: &str) -> Result<String> {
    if s.contains('\0') {
        return match dialect {
            Dialect::Sqlite => Ok(format!("CAST(X'{}' AS TEXT)", &hex(s.as_bytes())[2..])),
            Dialect::Mysql => Ok(format!(
                "CONVERT(X'{}' USING utf8mb4)",
                &hex(s.as_bytes())[2..]
            )),
            _ => Err(
                AppError::input("Text cannot contain a zero byte in this database.")
                    .hint("Remove the zero character and try again."),
            ),
        };
    }
    let doubled = s.replace('\'', "''");
    Ok(match dialect {
        Dialect::Mysql => format!("'{}'", doubled.replace('\\', "\\\\")),
        Dialect::Mssql => format!("N'{doubled}'"),
        _ => format!("'{doubled}'"),
    })
}

pub fn binary(dialect: Dialect, bytes: &[u8]) -> String {
    let h = hex(bytes);
    let digits = &h[2..];
    match dialect {
        Dialect::Postgres => format!("'\\x{digits}'::bytea"),
        Dialect::Mssql => h,
        _ => format!("X'{digits}'"),
    }
}

/// A literal for a value the user typed, checked against the column's kind.
pub fn typed(dialect: Dialect, kind: Kind, text: &str) -> Result<String> {
    let not_a = |what: &str| {
        Err(
            AppError::input(format!("“{}” is not {what}.", shorten(text)))
                .hint("Fix the value, or press Ctrl+Backspace in the cell to set NULL."),
        )
    };
    match kind {
        Kind::Int | Kind::Real | Kind::Decimal => {
            let t = text.trim();
            if number::is_number(t) {
                return Ok(t.to_string());
            }
            // PostgreSQL has NaN and Infinity; SQLite stores any type in any column.
            match dialect {
                Dialect::Postgres
                    if kind != Kind::Int
                        && ["nan", "infinity", "-infinity"]
                            .contains(&t.to_lowercase().as_str()) =>
                {
                    string(dialect, t)
                }
                Dialect::Sqlite => string(dialect, text),
                _ => not_a("a number"),
            }
        }
        Kind::Bool => {
            let yes = matches!(
                text.trim().to_lowercase().as_str(),
                "true" | "t" | "1" | "yes"
            );
            let no = matches!(
                text.trim().to_lowercase().as_str(),
                "false" | "f" | "0" | "no"
            );
            if !yes && !no {
                return not_a("true or false");
            }
            Ok(match (dialect, yes) {
                (Dialect::Postgres, true) => "true",
                (Dialect::Postgres, false) => "false",
                (_, true) => "1",
                (_, false) => "0",
            }
            .into())
        }
        Kind::Binary => match unhex(text) {
            Some(b) => Ok(binary(dialect, &b)),
            None => not_a("valid hex, such as 0x00ff"),
        },
        Kind::Datetime if dialect == Dialect::Mssql => string(dialect, &iso_t(text)),
        _ => string(dialect, text),
    }
}

/// `2026-01-02 03:04:05` depends on the login's date format in SQL Server; the `T` form does not.
fn iso_t(text: &str) -> String {
    let t = text.trim();
    let b = t.as_bytes();
    if t.is_ascii() && b.len() > 11 && b[4] == b'-' && b[10] == b' ' && !t[11..].contains(' ') {
        format!("{}T{}", &t[..10], &t[11..])
    } else {
        t.to_string()
    }
}

/// A literal for a value that came from the database.
pub fn cell(dialect: Dialect, c: &Cell) -> Result<String> {
    match c.kind {
        Kind::Null => Ok("NULL".into()),
        Kind::Binary => Ok(binary(dialect, c.bytes)),
        Kind::Real if !number::is_number(&c.text()) => string(dialect, &c.text()),
        k => typed(dialect, k, &c.text()),
    }
}

pub fn shorten(s: &str) -> String {
    if s.chars().count() > 40 {
        format!("{}…", s.chars().take(40).collect::<String>())
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Dialect::*;

    #[test]
    fn strings_cannot_break_out() {
        assert_eq!(string(Postgres, "a'b\\").unwrap(), "'a''b\\'");
        assert_eq!(string(Mysql, "a'b\\").unwrap(), "'a''b\\\\'");
        assert_eq!(string(Mssql, "é'").unwrap(), "N'é'''");
        assert!(string(Postgres, "a\0b").is_err());
        assert_eq!(string(Sqlite, "a\0").unwrap(), "CAST(X'6100' AS TEXT)");
    }
    #[test]
    fn numbers_keep_every_digit() {
        let n = "123456789012345678901234567890.123456789";
        assert_eq!(typed(Postgres, Kind::Decimal, n).unwrap(), n);
        assert!(typed(Postgres, Kind::Int, "1; drop table t").is_err());
        assert_eq!(typed(Postgres, Kind::Decimal, "NaN").unwrap(), "'NaN'");
        assert!(typed(Mysql, Kind::Int, "").is_err());
    }
    #[test]
    fn typed_values() {
        assert_eq!(
            typed(Postgres, Kind::Binary, "0x0aFF").unwrap(),
            "'\\x0aff'::bytea"
        );
        assert_eq!(typed(Mssql, Kind::Bool, "true").unwrap(), "1");
        assert_eq!(typed(Mssql, Kind::Binary, "0x").unwrap(), "0x");
        assert_eq!(
            typed(Mssql, Kind::Datetime, "2026-01-02 03:04:05.123").unwrap(),
            "N'2026-01-02T03:04:05.123'"
        );
        assert_eq!(typed(Postgres, Kind::Text, "").unwrap(), "''");
    }
}
