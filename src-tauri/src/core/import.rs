// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Reads import files row by row, so a large file never has to fit in memory.
use super::csv;
use super::dialect::Dialect;
use super::literal;
use super::number;
use super::value::Kind;
use crate::error::{AppError, Result};
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::value::RawValue;
use std::fmt;
use std::io::{BufRead, Read};

/// `None` is NULL.
pub type Row = Vec<Option<String>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CsvOptions {
    pub delimiter: char,
    pub header: bool,
    /// Treat an unquoted empty field as NULL.
    pub empty_is_null: bool,
}

pub fn csv_rows<R: BufRead>(
    input: R,
    opts: CsvOptions,
    mut on_row: impl FnMut(Row) -> Result<bool>,
) -> Result<Vec<String>> {
    let mut r = csv::Reader::new(input, opts.delimiter as u8);
    let mut names: Option<Vec<String>> = None;
    let mut width = 0;
    while let Some(rec) = r.record()? {
        if names.is_none() {
            width = rec.len();
            if opts.header {
                names = Some(rec.into_iter().map(|f| f.text).collect());
                continue;
            }
            names = Some((1..=width).map(|i| format!("column{i}")).collect());
        }
        if rec.len() != width {
            return Err(AppError::input(format!(
                "Line {} has {} fields, but the file started with {width}.",
                r.line(),
                rec.len()
            ))
            .hint("Check the delimiter, or fix that line and import again."));
        }
        let row = rec
            .into_iter()
            .map(|f| (f.quoted || !f.text.is_empty() || !opts.empty_is_null).then_some(f.text))
            .collect();
        if !on_row(row)? {
            break;
        }
    }
    Ok(names.unwrap_or_default())
}

/// Turns raw JSON into column text without passing numbers through a float.
fn raw_text(raw: &str) -> Result<Option<String>> {
    Ok(match raw.as_bytes().first() {
        Some(b'n') => None,
        Some(b'"') => Some(serde_json::from_str(raw)?),
        _ => Some(raw.to_string()),
    })
}

struct Rows<'a, F> {
    names: &'a mut Vec<String>,
    /// Fix the column list after the first object instead of growing it.
    on_row: F,
    failure: &'a mut Option<AppError>,
}

struct Obj<'a>(&'a mut Vec<String>);

impl<'de> DeserializeSeed<'de> for Obj<'_> {
    type Value = Row;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> std::result::Result<Row, D::Error> {
        d.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Obj<'_> {
    type Value = Row;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("an object for each row")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> std::result::Result<Row, A::Error> {
        let mut row: Row = vec![None; self.0.len()];
        while let Some(k) = m.next_key::<String>()? {
            let raw: Box<RawValue> = m.next_value()?;
            let v = raw_text(raw.get()).map_err(serde::de::Error::custom)?;
            match self.0.iter().position(|n| *n == k) {
                Some(i) => row[i] = v,
                None => {
                    self.0.push(k);
                    row.push(v);
                }
            }
        }
        Ok(row)
    }
}

impl<'de, F: FnMut(&[String], Row) -> Result<bool>> Visitor<'de> for Rows<'_, F> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("an array of objects")
    }
    fn visit_seq<A: SeqAccess<'de>>(mut self, mut seq: A) -> std::result::Result<(), A::Error> {
        while let Some(row) = seq.next_element_seed(Obj(self.names))? {
            match (self.on_row)(self.names, row) {
                Ok(true) => {}
                Ok(false) => return Err(serde::de::Error::custom("stopped")),
                Err(e) => {
                    *self.failure = Some(e);
                    return Err(serde::de::Error::custom("failed"));
                }
            }
        }
        Ok(())
    }
}

/// Reads an array of objects. `on_row` gets the column names known so far; later rows may
/// add names, and earlier names missing from a row are NULL.
pub fn json_rows<R: Read>(
    input: R,
    on_row: impl FnMut(&[String], Row) -> Result<bool>,
) -> Result<Vec<String>> {
    let mut names = Vec::new();
    let mut failure = None;
    let mut stopped = false;
    let mut wrapped = on_row;
    let mut de = serde_json::Deserializer::from_reader(input);
    let res = serde::Deserializer::deserialize_seq(
        &mut de,
        Rows {
            names: &mut names,
            on_row: |n: &[String], r: Row| {
                let go = wrapped(n, r)?;
                stopped = !go;
                Ok(go)
            },
            failure: &mut failure,
        },
    );
    if let Some(e) = failure {
        return Err(e);
    }
    if !stopped {
        res?;
    }
    Ok(names)
}

/// One multi-row `INSERT` for the mapped columns.
pub fn insert_sql(
    dialect: Dialect,
    table: &str,
    columns: &[(String, Kind)],
    rows: &[Row],
    first: u64,
) -> Result<String> {
    let names: Vec<_> = columns
        .iter()
        .map(|(n, _)| dialect.quote_ident(n))
        .collect();
    let mut tuples = Vec::with_capacity(rows.len());
    for (at, row) in (first..).zip(rows) {
        let mut vals = Vec::with_capacity(columns.len());
        for ((name, kind), v) in columns.iter().zip(row) {
            vals.push(match v {
                None => "NULL".into(),
                // An empty CSV field cannot be a number or a date; the column decides.
                Some(t) => literal::typed(dialect, *kind, t).map_err(|e| AppError {
                    message: format!("Row {at}, {name}: {}", e.message),
                    hint: Some("No rows were added. Fix the value in the file, or map this column to another type.".into()),
                    ..e
                })?,
            });
        }
        tuples.push(format!("({})", vals.join(", ")));
    }
    Ok(format!(
        "INSERT INTO {table} ({}) VALUES {}",
        names.join(", "),
        tuples.join(",\n")
    ))
}

/// A cautious guess at a column type for a new table, from sample values.
pub fn guess(values: &[Option<String>]) -> Kind {
    let mut seen = values.iter().flatten().filter(|v| !v.is_empty()).peekable();
    if seen.peek().is_none() {
        return Kind::Text;
    }
    // Leading zeros mean a code, such as a postcode, not a number.
    let coded = |v: &str| v.len() > 1 && v.starts_with('0') && !v.starts_with("0.");
    let seen: Vec<&String> = seen.collect();
    if seen
        .iter()
        .all(|v| v.parse::<i64>().is_ok() && !coded(v) && !v.starts_with('+'))
    {
        Kind::Int
    } else if seen
        .iter()
        .all(|v| number::is_number(v) && !coded(v) && !v.contains(['e', 'E', '+']))
    {
        Kind::Decimal
    } else {
        Kind::Text
    }
}

pub fn type_for(dialect: Dialect, kind: Kind) -> &'static str {
    match (dialect, kind) {
        (Dialect::Sqlite, Kind::Int) => "INTEGER",
        (Dialect::Sqlite, Kind::Decimal) => "NUMERIC",
        (_, Kind::Int) => "bigint",
        (Dialect::Postgres, Kind::Decimal) => "numeric",
        (_, Kind::Decimal) => "decimal(38, 10)",
        (Dialect::Mysql, _) => "longtext",
        (Dialect::Mssql, _) => "nvarchar(max)",
        (Dialect::Sqlite, _) => "TEXT",
        _ => "text",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_numbers_stay_exact() {
        let src = r#"[{"id": 12345678901234567890.10, "n": null, "o": {"a": 1}}, {"x": "\u00e9", "id": 2}]"#;
        let mut rows = vec![];
        let names = json_rows(src.as_bytes(), |_, r| {
            rows.push(r);
            Ok(true)
        })
        .unwrap();
        assert_eq!(names, ["id", "n", "o", "x"]);
        assert_eq!(rows[0][0].as_deref(), Some("12345678901234567890.10"));
        assert_eq!(rows[0][1], None);
        assert_eq!(rows[0][2].as_deref(), Some("{\"a\": 1}"));
        assert_eq!(rows[1], [Some("2".into()), None, None, Some("é".into())]);
    }
    #[test]
    fn json_can_stop_early_and_reports_bad_input() {
        let mut n = 0;
        json_rows(r#"[{"a":1},{"a":2},{"a":3}]"#.as_bytes(), |_, _| {
            n += 1;
            Ok(n < 2)
        })
        .unwrap();
        assert_eq!(n, 2);
        assert!(json_rows(r#"{"a":1}"#.as_bytes(), |_, _| Ok(true)).is_err());
    }
    #[test]
    fn csv_nulls_and_width() {
        let o = CsvOptions {
            delimiter: ',',
            header: true,
            empty_is_null: true,
        };
        let mut rows = vec![];
        let names = csv_rows("a,b\n1,\n2,\"\"\n".as_bytes(), o, |r| {
            rows.push(r);
            Ok(true)
        })
        .unwrap();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(
            rows,
            [
                vec![Some("1".into()), None],
                vec![Some("2".into()), Some("".into())]
            ]
        );
        let e = csv_rows("a,b\n1\n".as_bytes(), o, |_| Ok(true)).unwrap_err();
        assert!(e.message.contains("Line 2"));
    }
    #[test]
    fn guesses_and_sql() {
        let v = |s: &[&str]| s.iter().map(|x| Some(x.to_string())).collect::<Vec<_>>();
        assert_eq!(guess(&v(&["1", "22"])), Kind::Int);
        assert_eq!(guess(&v(&["1.5", "2"])), Kind::Decimal);
        assert_eq!(guess(&v(&["01234", "2"])), Kind::Text);
        assert_eq!(guess(&v(&["99999999999999999999"])), Kind::Decimal);
        let cols = [("a".to_string(), Kind::Int), ("b".to_string(), Kind::Text)];
        let rows = [
            vec![Some("1".into()), None],
            vec![Some("2".into()), Some("x'y".into())],
        ];
        assert_eq!(
            insert_sql(Dialect::Sqlite, "\"t\"", &cols, &rows, 1).unwrap(),
            "INSERT INTO \"t\" (\"a\", \"b\") VALUES (1, NULL),\n(2, 'x''y')"
        );
        let bad = [vec![Some("x".into()), None]];
        assert!(
            insert_sql(Dialect::Postgres, "t", &cols, &bad, 1)
                .unwrap_err()
                .message
                .starts_with("Row 1, a:")
        );
    }
}
