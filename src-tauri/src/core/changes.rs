// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Turns staged edits into the SQL that will run.
use super::dialect::Dialect;
use super::literal;
use super::store::Store;
use super::value::{Column, Kind};
use crate::error::{AppError, ErrorKind, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum NewValue {
    Null,
    Default,
    Text { text: String },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Assign {
    pub column: usize,
    pub value: NewValue,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum Edit {
    Update { row: usize, values: Vec<Assign> },
    Insert { values: Vec<Assign> },
    Delete { row: usize },
}

/// The table a result came from and how to find one of its rows again.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub schema: String,
    pub table: String,
    /// Positions of the key columns in the result.
    pub key: Vec<usize>,
}

fn assign(dialect: Dialect, col: &Column, v: &NewValue) -> Result<String> {
    match v {
        NewValue::Null => Ok("NULL".into()),
        NewValue::Default if dialect == Dialect::Sqlite => Err(AppError::input(
            "SQLite cannot reset an existing value to its default.",
        )
        .hint("Type the value you want instead.")),
        NewValue::Default => Ok("DEFAULT".into()),
        NewValue::Text { text } => literal::typed(dialect, col.kind, text).map_err(|e| AppError {
            message: format!("{}: {}", col.name, e.message),
            ..e
        }),
    }
}

/// Old values are compared only for kinds where `=` is exact and always defined.
pub fn comparable(col: &Column, kind: Kind, len: usize) -> bool {
    let t = col.type_name.to_lowercase();
    if ["xml", "ntext", "image", "sql_variant", "float"].contains(&t.as_str())
        || (t == "text" && col.kind == Kind::Other)
    {
        return false;
    }
    len <= 200
        && matches!(
            kind,
            Kind::Int
                | Kind::Decimal
                | Kind::Bool
                | Kind::Text
                | Kind::Uuid
                | Kind::Date
                | Kind::Null
        )
}

fn row_filter(
    dialect: Dialect,
    store: &mut Store,
    source: &Source,
    row: usize,
    also: &[usize],
) -> Result<String> {
    if source.key.is_empty() {
        return Err(AppError::new(
            ErrorKind::Input,
            "This table has no primary key, so a single row cannot be found safely.",
        )
        .hint("Add a primary key or a unique index on required columns."));
    }
    let columns = store.columns.clone();
    let terms = store.with_row(row, |r| {
        let mut terms = Vec::new();
        for (i, cell) in r.enumerate() {
            let key = source.key.contains(&i);
            let (Some(col), true) = (columns.get(i), key || also.contains(&i)) else {
                continue;
            };
            if !key && !comparable(col, cell.kind, cell.bytes.len()) {
                continue;
            }
            // SQL Server's old text type has no equality.
            if !key && dialect == Dialect::Mssql && col.type_name == "text" {
                continue;
            }
            let name = dialect.quote_ident(&col.name);
            terms.push(if cell.is_null() {
                format!("{name} IS NULL")
            } else {
                format!("{name} = {}", literal::cell(dialect, &cell)?)
            });
        }
        Ok::<_, AppError>(terms)
    })?;
    match terms {
        Some(t) => Ok(t?.join(" AND ")),
        None => Err(
            AppError::new(ErrorKind::Stale, "That row is no longer loaded.")
                .hint("Refresh the table and make the change again."),
        ),
    }
}

/// Deletes run first, then updates, then inserts, so freed unique values can be reused.
pub fn to_sql(
    dialect: Dialect,
    store: &mut Store,
    source: &Source,
    edits: &[Edit],
) -> Result<Vec<String>> {
    let table = dialect.qualify(&source.schema, &source.table);
    let columns = store.columns.clone();
    let column = |i: usize| {
        columns
            .get(i)
            .ok_or_else(|| AppError::internal("An edit refers to a column that does not exist."))
    };
    let (mut deletes, mut updates, mut inserts) = (Vec::new(), Vec::new(), Vec::new());
    for edit in edits {
        match edit {
            Edit::Delete { row } => {
                let filter = row_filter(dialect, store, source, *row, &[])?;
                deletes.push(format!("DELETE FROM {table} WHERE {filter}"));
            }
            Edit::Update { row, values } => {
                if values.is_empty() {
                    continue;
                }
                let mut sets = Vec::new();
                for a in values {
                    let c = column(a.column)?;
                    sets.push(format!(
                        "{} = {}",
                        dialect.quote_ident(&c.name),
                        assign(dialect, c, &a.value)?
                    ));
                }
                let touched: Vec<usize> = values.iter().map(|a| a.column).collect();
                let filter = row_filter(dialect, store, source, *row, &touched)?;
                updates.push(format!(
                    "UPDATE {table} SET {} WHERE {filter}",
                    sets.join(", ")
                ));
            }
            Edit::Insert { values } => {
                let (mut names, mut vals) = (Vec::new(), Vec::new());
                for a in values.iter().filter(|a| a.value != NewValue::Default) {
                    let c = column(a.column)?;
                    names.push(dialect.quote_ident(&c.name));
                    vals.push(assign(dialect, c, &a.value)?);
                }
                inserts.push(match (names.is_empty(), dialect) {
                    (true, Dialect::Mysql) => format!("INSERT INTO {table} () VALUES ()"),
                    (true, _) => format!("INSERT INTO {table} DEFAULT VALUES"),
                    _ => format!(
                        "INSERT INTO {table} ({}) VALUES ({})",
                        names.join(", "),
                        vals.join(", ")
                    ),
                });
            }
        }
    }
    deletes.extend(updates);
    deletes.extend(inserts);
    Ok(deletes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::value::RowWriter;

    fn setup() -> (Store, Source) {
        let mut s = Store::new(
            vec![
                Column::new("id", "bigint", Kind::Int),
                Column::new("na\"me", "text", Kind::Text),
                Column::new("price", "numeric", Kind::Decimal),
                Column::new("doc", "json", Kind::Json),
            ],
            usize::MAX,
        );
        let mut w = RowWriter::default();
        w.text(Kind::Int, "9007199254740993");
        w.text(Kind::Text, "");
        w.null();
        w.text(Kind::Json, "{}");
        s.push(w.as_bytes()).unwrap();
        let src = Source {
            schema: "app".into(),
            table: "t".into(),
            key: vec![0],
        };
        (s, src)
    }
    fn text(column: usize, t: &str) -> Assign {
        Assign {
            column,
            value: NewValue::Text { text: t.into() },
        }
    }

    #[test]
    fn update_finds_the_exact_row_and_checks_old_values() {
        let (mut s, src) = setup();
        let edits = [Edit::Update {
            row: 0,
            values: vec![text(1, "O'Hara"), text(2, "1.10"), text(3, "[]")],
        }];
        assert_eq!(
            to_sql(Dialect::Postgres, &mut s, &src, &edits).unwrap(),
            [
                "UPDATE \"app\".\"t\" SET \"na\"\"me\" = 'O''Hara', \"price\" = 1.10, \"doc\" = '[]' \
              WHERE \"id\" = 9007199254740993 AND \"na\"\"me\" = '' AND \"price\" IS NULL"
            ]
        );
    }

    #[test]
    fn order_and_inserts() {
        let (mut s, src) = setup();
        let edits = [
            Edit::Insert {
                values: vec![
                    text(0, "1"),
                    Assign {
                        column: 1,
                        value: NewValue::Null,
                    },
                ],
            },
            Edit::Insert { values: vec![] },
            Edit::Delete { row: 0 },
        ];
        assert_eq!(
            to_sql(Dialect::Mysql, &mut s, &src, &edits).unwrap(),
            [
                "DELETE FROM `app`.`t` WHERE `id` = 9007199254740993",
                "INSERT INTO `app`.`t` (`id`, `na\"me`) VALUES (1, NULL)",
                "INSERT INTO `app`.`t` () VALUES ()",
            ]
        );
    }

    #[test]
    fn refuses_without_a_key_or_with_a_bad_number() {
        let (mut s, mut src) = setup();
        let bad = [Edit::Update {
            row: 0,
            values: vec![text(2, "1); drop")],
        }];
        let e = to_sql(Dialect::Postgres, &mut s, &src, &bad).unwrap_err();
        assert!(e.message.starts_with("price:"));
        src.key.clear();
        assert!(to_sql(Dialect::Postgres, &mut s, &src, &[Edit::Delete { row: 0 }]).is_err());
    }
}
