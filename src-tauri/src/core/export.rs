// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Writes rows as CSV, JSON, SQL or Markdown, for the clipboard and for files.
use super::csv::write_field;
use super::dialect::Dialect;
use super::literal;
use super::number;
use super::value::{Cell, Column, Kind};
use crate::error::Result;
use serde::Deserialize;
use std::fmt::Write;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Csv,
    Tsv,
    Json,
    Sql,
    Markdown,
}

pub struct Writer {
    pub format: Format,
    pub dialect: Dialect,
    /// Qualified, quoted table name for `INSERT` statements.
    pub table: String,
    pub header: bool,
    /// Goes before `VALUES`, for PostgreSQL's `OVERRIDING SYSTEM VALUE`.
    pub before_values: &'static str,
    columns: Vec<Column>,
    rows: u64,
}

impl Writer {
    pub fn new(
        format: Format,
        dialect: Dialect,
        table: String,
        header: bool,
        columns: Vec<Column>,
    ) -> Self {
        Self {
            format,
            dialect,
            table,
            header,
            before_values: "",
            columns,
            rows: 0,
        }
    }

    pub fn start(&self, out: &mut String) {
        match self.format {
            Format::Csv | Format::Tsv if self.header => {
                let d = if self.format == Format::Csv {
                    ','
                } else {
                    '\t'
                };
                for (i, c) in self.columns.iter().enumerate() {
                    if i > 0 {
                        out.push(d);
                    }
                    write_field(out, Some(&c.name), d);
                }
                out.push('\n');
            }
            Format::Json => out.push('['),
            Format::Markdown => {
                out.push('|');
                for c in &self.columns {
                    let _ = write!(out, " {} |", markdown(&c.name));
                }
                out.push_str("\n|");
                for c in &self.columns {
                    out.push_str(if c.kind.is_numeric() {
                        " ---: |"
                    } else {
                        " --- |"
                    });
                }
                out.push('\n');
            }
            _ => {}
        }
    }

    pub fn row<'a>(
        &mut self,
        out: &mut String,
        cells: impl Iterator<Item = Cell<'a>>,
    ) -> Result<()> {
        match self.format {
            Format::Csv | Format::Tsv => {
                let d = if self.format == Format::Csv {
                    ','
                } else {
                    '\t'
                };
                for (i, c) in cells.enumerate() {
                    if i > 0 {
                        out.push(d);
                    }
                    write_field(out, (!c.is_null()).then(|| c.text()).as_deref(), d);
                }
                out.push('\n');
            }
            Format::Json => {
                out.push_str(if self.rows == 0 { "\n  {" } else { ",\n  {" });
                for (i, c) in cells.enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    let name = self.columns.get(i).map_or("", |c| c.name.as_str());
                    let _ = write!(out, "{}: ", quote_json(name));
                    json_value(out, &c);
                }
                out.push('}');
            }
            Format::Sql => {
                let names: Vec<_> = self
                    .columns
                    .iter()
                    .map(|c| self.dialect.quote_ident(&c.name))
                    .collect();
                let mut vals = Vec::with_capacity(names.len());
                for c in cells {
                    vals.push(literal::cell(self.dialect, &c)?);
                }
                let _ = writeln!(
                    out,
                    "INSERT INTO {} ({}) {}VALUES ({});",
                    self.table,
                    names.join(", "),
                    self.before_values,
                    vals.join(", ")
                );
            }
            Format::Markdown => {
                out.push('|');
                for c in cells {
                    let t = if c.is_null() {
                        "NULL".into()
                    } else {
                        markdown(&c.text())
                    };
                    let _ = write!(out, " {t} |");
                }
                out.push('\n');
            }
        }
        self.rows += 1;
        Ok(())
    }

    pub fn finish(&self, out: &mut String) {
        if self.format == Format::Json {
            out.push_str(if self.rows == 0 { "]\n" } else { "\n]\n" });
        }
    }
}

fn markdown(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace("\r\n", "<br>")
        .replace('\n', "<br>")
}

fn quote_json(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// Numbers are written with all their digits. JSON puts no limit on precision, but some
/// readers do.
fn json_value(out: &mut String, c: &Cell) {
    let t = c.text();
    match c.kind {
        Kind::Null => out.push_str("null"),
        Kind::Int | Kind::Decimal | Kind::Real if number::is_number(&t) => {
            // JSON forbids `.5`, `5.`, `+5` and leading zeros.
            if serde_json::from_str::<&serde_json::value::RawValue>(&t).is_ok() {
                out.push_str(&t);
            } else {
                out.push_str(&quote_json(&t));
            }
        }
        Kind::Bool => out.push_str(if matches!(t.as_ref(), "t" | "true" | "1") {
            "true"
        } else {
            "false"
        }),
        Kind::Json if serde_json::from_str::<&serde_json::value::RawValue>(&t).is_ok() => {
            out.push_str(&t)
        }
        _ => out.push_str(&quote_json(&t)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::value::{RowReader, RowWriter};

    fn render(format: Format) -> String {
        let cols = vec![
            Column::new("id", "", Kind::Int),
            Column::new("amt", "", Kind::Decimal),
            Column::new("note", "", Kind::Text),
            Column::new("doc", "", Kind::Json),
            Column::new("ok", "", Kind::Bool),
        ];
        let mut w = Writer::new(format, Dialect::Postgres, "\"t\"".into(), true, cols);
        let mut r = RowWriter::default();
        r.text(Kind::Int, "9007199254740993");
        r.text(Kind::Decimal, "0.10000000000000000001");
        r.text(Kind::Text, "a|\"b\"");
        r.text(Kind::Json, "{\"a\":1}");
        r.text(Kind::Bool, "t");
        let mut n = RowWriter::default();
        (0..5).for_each(|i| {
            if i == 2 {
                n.text(Kind::Text, "")
            } else {
                n.null()
            }
        });
        let mut out = String::new();
        w.start(&mut out);
        w.row(&mut out, RowReader::new(r.as_bytes())).unwrap();
        w.row(&mut out, RowReader::new(n.as_bytes())).unwrap();
        w.finish(&mut out);
        out
    }

    #[test]
    fn json_is_valid_and_exact() {
        let s = render(Format::Json);
        assert!(s.contains("\"id\": 9007199254740993,"));
        assert!(s.contains("0.10000000000000000001"));
        assert!(s.contains("\"doc\": {\"a\":1}") && s.contains("\"ok\": true"));
        assert!(s.contains("\"note\": \"\"") && s.contains("\"id\": null"));
        serde_json::from_str::<serde_json::Value>(&s).unwrap();
    }
    #[test]
    fn other_formats() {
        assert!(render(Format::Csv).ends_with(",,\"\",,\n"));
        assert!(render(Format::Markdown).contains("a\\|\"b\""));
        assert!(render(Format::Sql).contains(
            "VALUES (9007199254740993, 0.10000000000000000001, 'a|\"b\"', '{\"a\":1}', true);"
        ));
    }
}
