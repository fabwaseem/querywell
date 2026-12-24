// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Rows as they were and as they became, and the SQL that takes a change back.
use super::changes::comparable;
use super::dialect::Dialect;
use super::literal;
use super::value::{Cell, Column, RowReader};
use crate::error::{AppError, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// One row, encoded as `RowWriter` does. A missing side means it did not exist.
#[derive(Debug, Clone, PartialEq)]
pub struct RowChange {
    pub before: Option<Vec<u8>>,
    pub after: Option<Vec<u8>>,
}

impl RowChange {
    pub fn is_change(&self) -> bool {
        self.before != self.after
    }
    /// The side that says which row this is.
    fn any(&self) -> &[u8] {
        self.after
            .as_deref()
            .or(self.before.as_deref())
            .unwrap_or_default()
    }
}

/// The rows of one table.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub schema: String,
    pub table: String,
    pub columns: Vec<Column>,
    /// Positions of the key columns.
    pub key: Vec<usize>,
    pub rows: Vec<RowChange>,
}

/// Everything one change did. The first part is the table the user changed. The others hold
/// rows that the database deleted or cleared with it, parents before children.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChangeSet {
    /// MySQL shows timestamps in the session's time zone, so an undo must use the same one.
    pub zone: Option<String>,
    pub parts: Vec<Part>,
}

#[derive(Serialize, Deserialize)]
struct Head {
    zone: Option<String>,
    parts: Vec<HeadPart>,
}
#[derive(Serialize, Deserialize)]
struct HeadPart {
    schema: String,
    table: String,
    columns: Vec<Column>,
    key: Vec<usize>,
    rows: usize,
}

impl Part {
    pub fn changed(&self) -> usize {
        self.rows.iter().filter(|r| r.is_change()).count()
    }
    fn turned(&self) -> Self {
        Self {
            rows: self
                .rows
                .iter()
                .map(|r| RowChange {
                    before: r.after.clone(),
                    after: r.before.clone(),
                })
                .collect(),
            ..self.clone()
        }
    }
}

pub fn cells(row: &[u8]) -> Vec<Cell<'_>> {
    RowReader::new(row).collect()
}

/// The bytes of the key cells, to match one read of a row with another.
pub fn key_of(row: &[u8], key: &[usize]) -> Vec<u8> {
    let all = cells(row);
    let mut out = Vec::new();
    for c in key.iter().filter_map(|k| all.get(*k)) {
        out.push(c.kind as u8);
        out.extend((c.bytes.len() as u32).to_le_bytes());
        out.extend(c.bytes);
    }
    out
}

/// Positions whose values differ.
pub fn differing(a: &[u8], b: &[u8]) -> Vec<usize> {
    let (a, b) = (cells(a), cells(b));
    (0..a.len().max(b.len()))
        .filter(|i| a.get(*i) != b.get(*i))
        .collect()
}

impl ChangeSet {
    pub fn encode(&self) -> Result<Vec<u8>> {
        let head = serde_json::to_vec(&Head {
            zone: self.zone.clone(),
            parts: self
                .parts
                .iter()
                .map(|p| HeadPart {
                    schema: p.schema.clone(),
                    table: p.table.clone(),
                    columns: p.columns.clone(),
                    key: p.key.clone(),
                    rows: p.rows.len(),
                })
                .collect(),
        })?;
        let mut out = Vec::new();
        let put = |out: &mut Vec<u8>, b: &[u8]| {
            out.extend((b.len() as u32).to_le_bytes());
            out.extend(b);
        };
        put(&mut out, &head);
        for r in self.parts.iter().flat_map(|p| &p.rows) {
            out.push(u8::from(r.before.is_some()) | u8::from(r.after.is_some()) << 1);
            for side in [&r.before, &r.after].into_iter().flatten() {
                put(&mut out, side);
            }
        }
        Ok(out)
    }

    pub fn decode(data: &[u8]) -> Result<Self> {
        fn take<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
            let (n, r) = rest.split_first_chunk::<4>()?;
            let (part, r) = r.split_at_checked(u32::from_le_bytes(*n) as usize)?;
            *rest = r;
            Some(part)
        }
        let broken = || AppError::internal("The rows kept for this change cannot be read.");
        let mut rest = data;
        let head: Head = serde_json::from_slice(take(&mut rest).ok_or_else(broken)?)?;
        let mut parts = Vec::new();
        for p in head.parts {
            let mut rows = Vec::new();
            for _ in 0..p.rows {
                let (flags, r) = rest.split_first().ok_or_else(broken)?;
                rest = r;
                let mut side = |bit: u8| {
                    (flags & bit != 0)
                        .then(|| take(&mut rest).map(<[u8]>::to_vec).ok_or_else(broken))
                        .transpose()
                };
                let (before, after) = (side(1)?, side(2)?);
                rows.push(RowChange { before, after });
            }
            parts.push(Part {
                schema: p.schema,
                table: p.table,
                columns: p.columns,
                key: p.key,
                rows,
            });
        }
        Ok(Self {
            zone: head.zone,
            parts,
        })
    }

    /// The same change backwards.
    pub fn turned(&self) -> Self {
        Self {
            zone: self.zone.clone(),
            parts: self.parts.iter().map(Part::turned).collect(),
        }
    }
    pub fn changed(&self) -> usize {
        self.parts.iter().map(Part::changed).sum()
    }
}

/// `k = 1`, or `a = 1 AND b = 2`. The values come from these positions of the row.
fn equals(d: Dialect, names: &[&str], from: &[usize], row: &[u8]) -> Result<String> {
    let all = cells(row);
    let mut terms = Vec::new();
    for (n, i) in names.iter().zip(from) {
        let v = all
            .get(*i)
            .ok_or_else(|| AppError::internal("A key column is missing."))?;
        terms.push(format!("{} = {}", d.quote_ident(n), literal::cell(d, v)?));
    }
    Ok(terms.join(" AND "))
}

/// Conditions that together find every row whose columns `names` hold the values these rows
/// have at `from`, a few hundred at a time.
pub fn filters(d: Dialect, names: &[&str], from: &[usize], rows: &[&[u8]]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for part in rows.chunks(if from.len() == 1 { 500 } else { 100 }) {
        out.push(if let ([n], [i]) = (names, from) {
            let mut list = Vec::with_capacity(part.len());
            for r in part {
                let all = cells(r);
                let v = all
                    .get(*i)
                    .ok_or_else(|| AppError::internal("A key column is missing."))?;
                list.push(literal::cell(d, v)?);
            }
            format!("{} IN ({})", d.quote_ident(n), list.join(", "))
        } else {
            let list = part
                .iter()
                .map(|r| Ok(format!("({})", equals(d, names, from, r)?)))
                .collect::<Result<Vec<_>>>()?;
            list.join(" OR ")
        });
    }
    Ok(out)
}

/// SQL statements, each with the number of rows it must touch.
type Steps = Vec<(String, u64)>;

/// What the database fills in by itself in one table.
#[derive(Debug, Clone, Default)]
pub struct Filled {
    /// Generated columns, which cannot be written.
    pub computed: Vec<usize>,
    /// PostgreSQL refuses a given key for these unless told otherwise.
    pub always_identity: bool,
}

/// SQL that takes the whole change back. A row that changed again since is not matched.
pub fn reverse(d: Dialect, set: &ChangeSet, filled: &[Filled]) -> Result<Steps> {
    let mut each = Vec::new();
    for (p, f) in set.parts.iter().zip(filled) {
        each.push(reverse_part(d, p, f)?);
    }
    let (mut removes, mut updates, mut linked, mut inserts) = (vec![], vec![], vec![], vec![]);
    // Children go before their parents, and come back after them.
    for (i, (r, u, n)) in each.into_iter().enumerate() {
        removes.splice(0..0, r);
        if i == 0 { &mut updates } else { &mut linked }.extend(u);
        inserts.extend(n);
    }
    let mut out = Vec::new();
    // A cleared reference can only point at its row again once that row is back.
    let first = !removes.is_empty();
    if first {
        out.append(&mut linked);
    }
    out.append(&mut removes);
    out.append(&mut updates);
    out.append(&mut inserts);
    out.append(&mut linked);
    Ok(out)
}

/// Removals, updates and insertions for one table.
fn reverse_part(d: Dialect, set: &Part, filled: &Filled) -> Result<(Steps, Steps, Steps)> {
    let table = d.qualify(&set.schema, &set.table);
    let computed = &filled.computed;
    let names: Vec<&str> = set.columns.iter().map(|c| c.name.as_str()).collect();
    let keys: Vec<&str> = set.key.iter().map(|k| names[*k]).collect();
    let (mut removes, mut updates, mut inserts) = (Steps::new(), Steps::new(), Steps::new());
    let name = |i: usize| d.quote_ident(&set.columns[i].name);
    for r in set.rows.iter().rev().filter(|r| r.is_change()) {
        let Some(after) = &r.after else { continue };
        let mut filter = equals(d, &keys, &set.key, after)?;
        let now = cells(after);
        let check: Vec<usize> = match &r.before {
            Some(b) => differing(b, after),
            None => (0..now.len()).collect(),
        };
        for i in check.iter().filter(|i| !set.key.contains(i)) {
            let c = &now[*i];
            if comparable(&set.columns[*i], c.kind, c.bytes.len()) {
                filter.push_str(&if c.is_null() {
                    format!(" AND {} IS NULL", name(*i))
                } else {
                    format!(" AND {} = {}", name(*i), literal::cell(d, c)?)
                });
            }
        }
        let Some(b) = &r.before else {
            removes.push((format!("DELETE FROM {table} WHERE {filter}"), 1));
            continue;
        };
        let old = cells(b);
        let mut sets = Vec::new();
        for i in check.iter().filter(|i| !computed.contains(i)) {
            sets.push(format!("{} = {}", name(*i), literal::cell(d, &old[*i])?));
        }
        if !sets.is_empty() {
            let sets = sets.join(", ");
            updates.push((format!("UPDATE {table} SET {sets} WHERE {filter}"), 1));
        }
    }
    // Rows go back in the order they had, so a parent comes before its children.
    let gone: Vec<&Vec<u8>> = set
        .rows
        .iter()
        .filter(|r| r.after.is_none())
        .filter_map(|r| r.before.as_ref())
        .collect();
    let kept: Vec<usize> = (0..set.columns.len())
        .filter(|i| !computed.contains(i))
        .collect();
    let names: Vec<String> = kept.iter().map(|i| name(*i)).collect();
    for part in gone.chunks(200) {
        let rows = part
            .iter()
            .map(|r| {
                let all = cells(r);
                let v = kept
                    .iter()
                    .map(|i| literal::cell(d, &all[*i]))
                    .collect::<Result<Vec<_>>>()?;
                Ok(format!("({})", v.join(", ")))
            })
            .collect::<Result<Vec<_>>>()?;
        inserts.push((
            format!(
                "INSERT INTO {table} ({}){} VALUES {}",
                names.join(", "),
                if filled.always_identity && d == Dialect::Postgres {
                    " OVERRIDING SYSTEM VALUE"
                } else {
                    ""
                },
                rows.join(",\n    ")
            ),
            part.len() as u64,
        ));
    }
    Ok((removes, updates, inserts))
}

/// The changed rows of one table, ready to show.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sheet {
    pub table: String,
    pub key: Vec<String>,
    pub columns: Vec<String>,
    /// Columns that are not shown, because a whole row was added or deleted.
    pub more_columns: usize,
    pub updated: usize,
    pub inserted: usize,
    pub deleted: usize,
    pub rows: Vec<SheetRow>,
    pub moves: Vec<Moves>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetRow {
    pub kind: &'static str,
    pub key: Vec<String>,
    /// One for each column: the old and the new value, or `None` where nothing changed.
    pub cells: Vec<Option<(Option<String>, Option<String>)>>,
}

/// What one column went from and to, counted over every row and not only those shown.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Moves {
    pub column: String,
    pub top: Vec<(Option<String>, Option<String>, usize)>,
    /// Rows with some other pair of values.
    pub other: usize,
}

/// Columns shown of a row that was added or deleted.
const WIDE: usize = 8;
const TOP: usize = 5;

fn show(c: Option<&Cell>) -> Option<String> {
    let c = c.filter(|c| !c.is_null())?;
    let t = c.text();
    Some(match t.char_indices().nth(400) {
        Some((i, _)) => format!("{}…", &t[..i]),
        None => t.into_owned(),
    })
}

type Value<'a> = Option<&'a [u8]>;
fn value<'a>(c: &Cell<'a>) -> Value<'a> {
    (!c.is_null()).then_some(c.bytes)
}

/// The first table gets most of the room, and every other one keeps some.
pub fn view(set: &ChangeSet, limit: usize) -> Vec<Sheet> {
    let room = |i: usize| if i == 0 { limit } else { limit / 4 };
    let parts = set.parts.iter().enumerate();
    parts
        .map(|(i, p)| sheet(p, room(i)))
        .filter(|s| !s.rows.is_empty())
        .collect()
}

fn sheet(set: &Part, limit: usize) -> Sheet {
    let mut out = Sheet {
        table: set.table.clone(),
        key: set
            .key
            .iter()
            .map(|k| set.columns[*k].name.clone())
            .collect(),
        ..Default::default()
    };
    let mut touched = vec![false; set.columns.len()];
    let mut seen: HashMap<usize, HashMap<(Value, Value), usize>> = HashMap::new();
    for r in set.rows.iter().filter(|r| r.is_change()) {
        match (&r.before, &r.after) {
            (Some(b), Some(a)) => {
                out.updated += 1;
                for i in differing(b, a) {
                    touched[i] = true;
                    let pair = (value(&cells(b)[i]), value(&cells(a)[i]));
                    *seen.entry(i).or_default().entry(pair).or_default() += 1;
                }
            }
            (None, _) => out.inserted += 1,
            _ => out.deleted += 1,
        }
    }
    if out.inserted + out.deleted > 0 {
        let others: Vec<usize> = (0..touched.len())
            .filter(|i| !touched[*i] && !set.key.contains(i))
            .collect();
        others.iter().take(WIDE).for_each(|i| touched[*i] = true);
        out.more_columns = others.len().saturating_sub(WIDE);
    }
    let columns: Vec<usize> = (0..touched.len()).filter(|i| touched[*i]).collect();
    out.columns = columns
        .iter()
        .map(|i| set.columns[*i].name.clone())
        .collect();
    let changed = set.rows.iter().filter(|r| r.is_change());
    out.rows = changed
        .take(limit)
        .map(|r| {
            let any = cells(r.any());
            let old = r.before.as_deref().map(cells).unwrap_or_default();
            let new = r.after.as_deref().map(cells).unwrap_or_default();
            let whole = old.is_empty() || new.is_empty();
            SheetRow {
                kind: match (old.is_empty(), new.is_empty()) {
                    (true, _) => "insert",
                    (_, true) => "delete",
                    _ => "update",
                },
                key: set
                    .key
                    .iter()
                    .map(|k| show(any.get(*k)).unwrap_or_else(|| "NULL".into()))
                    .collect(),
                cells: columns
                    .iter()
                    .map(|i| {
                        let pair = || (show(old.get(*i)), show(new.get(*i)));
                        (whole || old.get(*i) != new.get(*i)).then(pair)
                    })
                    .collect(),
            }
        })
        .collect();
    for i in columns {
        let Some(pairs) = seen.remove(&i) else {
            continue;
        };
        let mut pairs: Vec<_> = pairs.into_iter().collect();
        pairs.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        // A list of values that are all different says nothing.
        if pairs[0].1 < 2 {
            continue;
        }
        let find = |pair: &(Value, Value)| {
            set.rows.iter().find_map(|r| {
                let (b, a) = (cells(r.before.as_ref()?), cells(r.after.as_ref()?));
                (value(&b[i]) == pair.0 && value(&a[i]) == pair.1)
                    .then(|| (show(b.get(i)), show(a.get(i))))
            })
        };
        let top = pairs.iter().take(TOP);
        out.moves.push(Moves {
            column: set.columns[i].name.clone(),
            top: top
                .filter_map(|(p, n)| find(p).map(|(b, a)| (b, a, *n)))
                .collect(),
            other: pairs.iter().skip(TOP).map(|p| p.1).sum(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::value::{Kind, RowWriter};

    fn row(id: &str, name: Option<&str>, at: &str) -> Vec<u8> {
        let mut w = RowWriter::default();
        w.text(Kind::Int, id);
        match name {
            Some(n) => w.text(Kind::Text, n),
            None => w.null(),
        }
        w.text(Kind::Datetime, at);
        w.as_bytes().to_vec()
    }
    fn set() -> ChangeSet {
        ChangeSet {
            zone: Some("SYSTEM".into()),
            parts: vec![part("t")],
        }
    }
    fn part(table: &str) -> Part {
        Part {
            schema: "s".into(),
            table: table.into(),
            columns: vec![
                Column::new("id", "bigint", Kind::Int),
                Column::new("name", "text", Kind::Text),
                Column::new("at", "timestamp", Kind::Datetime),
            ],
            key: vec![0],
            rows: vec![
                RowChange {
                    before: Some(row("1", Some("O'Neil"), "a")),
                    after: Some(row("1", None, "b")),
                },
                RowChange {
                    before: Some(row("2", Some("x"), "a")),
                    after: Some(row("2", Some("x"), "a")),
                },
                RowChange {
                    before: Some(row("3", None, "a")),
                    after: None,
                },
                RowChange {
                    before: None,
                    after: Some(row("9007199254740993", Some("n"), "a")),
                },
            ],
        }
    }

    #[test]
    fn survives_storage() {
        let s = set();
        let data = s.encode().unwrap();
        assert_eq!(ChangeSet::decode(&data).unwrap(), s);
        assert!(ChangeSet::decode(&data[..data.len() - 3]).is_err());
        assert_eq!(s.turned().turned(), s);
    }

    #[test]
    fn writes_the_way_back() {
        let f = Filled {
            computed: vec![],
            always_identity: true,
        };
        let sql = reverse(Dialect::Postgres, &set(), &[f]).unwrap();
        let sql: Vec<_> = sql.iter().map(|s| s.0.as_str()).collect();
        assert_eq!(
            sql,
            [
                r#"DELETE FROM "s"."t" WHERE "id" = 9007199254740993 AND "name" = 'n'"#,
                r#"UPDATE "s"."t" SET "name" = 'O''Neil', "at" = 'a' WHERE "id" = 1 AND "name" IS NULL"#,
                r#"INSERT INTO "s"."t" ("id", "name", "at") OVERRIDING SYSTEM VALUE VALUES (3, NULL, 'a')"#,
            ]
        );
    }

    #[test]
    fn parents_come_back_before_children_and_go_after_them() {
        let only = |table: &str, before: bool, after: bool| Part {
            rows: vec![RowChange {
                before: before.then(|| row("1", Some("x"), "a")),
                after: after.then(|| row("1", None, "a")),
            }],
            ..part(table)
        };
        let gone = ChangeSet {
            zone: None,
            parts: vec![
                only("parent", true, false),
                only("cleared", true, true),
                only("child", true, false),
            ],
        };
        let f = vec![Filled::default(); 3];
        let order = |s: &ChangeSet| {
            reverse(Dialect::Sqlite, s, &f)
                .unwrap()
                .iter()
                .map(|x| x.0.split_whitespace().take(3).collect::<Vec<_>>().join(" "))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            order(&gone),
            [
                "INSERT INTO \"s\".\"parent\"",
                "INSERT INTO \"s\".\"child\"",
                "UPDATE \"s\".\"cleared\" SET"
            ]
        );
        assert_eq!(
            order(&gone.turned()),
            [
                "UPDATE \"s\".\"cleared\" SET",
                "DELETE FROM \"s\".\"child\"",
                "DELETE FROM \"s\".\"parent\""
            ]
        );
    }

    #[test]
    fn shows_the_rows_and_counts_what_they_become() {
        let up = |id: &str, a: Option<&str>, b: Option<&str>| RowChange {
            before: Some(row(id, a, "same")),
            after: Some(row(id, b, "same")),
        };
        let mut p = part("t");
        p.rows = vec![
            up("1", Some("paid"), Some("x")),
            up("2", None, Some("x")),
            up("3", Some("paid"), Some("x")),
            up("4", Some("x"), Some("x")),
        ];
        let all = ChangeSet {
            zone: None,
            parts: vec![p],
        };
        let s = &view(&all, 1)[0];
        assert_eq!(
            (s.updated, s.rows.len()),
            (3, 1),
            "unchanged rows are left out"
        );
        assert_eq!(s.columns, ["name"]);
        let is = |t: &str| Some(t.to_string());
        assert_eq!(s.rows[0].cells, [Some((is("paid"), is("x")))]);
        assert_eq!(
            s.moves[0].top,
            [(is("paid"), is("x"), 2), (None, is("x"), 1)]
        );
        // Rows that come or go show their other columns.
        let s = &view(&set(), 10)[0];
        assert_eq!((s.updated, s.inserted, s.deleted), (1, 1, 1));
        assert_eq!(s.columns, ["name", "at"]);
    }
}
