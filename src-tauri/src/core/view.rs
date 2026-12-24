// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Filtering and sorting a finished result without asking the server again.
use super::number;
use super::store::Store;
use super::value::{Cell, Kind};
use crate::error::Result;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::sync::atomic::{AtomicBool, Ordering as Atomic};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Op {
    Eq,
    Ne,
    Gt,
    Gte,
    Lt,
    Lte,
    Contains,
    NotContains,
    StartsWith,
    EndsWith,
    IsNull,
    NotNull,
    IsEmpty,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub column: usize,
    pub op: Op,
    #[serde(default)]
    pub value: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sort {
    pub column: usize,
    pub descending: bool,
}

pub fn matches(cell: &Cell, f: &Filter) -> bool {
    match f.op {
        Op::IsNull => return cell.is_null(),
        Op::NotNull => return !cell.is_null(),
        Op::IsEmpty => return !cell.is_null() && cell.bytes.is_empty(),
        _ => {}
    }
    if cell.is_null() {
        return false;
    }
    let text = cell.text();
    let order = || {
        if cell.kind.is_numeric()
            && let (Some(a), Some(b)) = (number::parse(&text), number::parse(&f.value))
        {
            return a.cmp(&b);
        }
        text.as_ref().cmp(f.value.as_str())
    };
    let folded = || (text.to_lowercase(), f.value.to_lowercase());
    match f.op {
        Op::Eq => order().is_eq(),
        Op::Ne => order().is_ne(),
        Op::Gt => order().is_gt(),
        Op::Gte => order().is_ge(),
        Op::Lt => order().is_lt(),
        Op::Lte => order().is_le(),
        Op::Contains => {
            let (a, b) = folded();
            a.contains(&b)
        }
        Op::NotContains => {
            let (a, b) = folded();
            !a.contains(&b)
        }
        Op::StartsWith => {
            let (a, b) = folded();
            a.starts_with(&b)
        }
        Op::EndsWith => {
            let (a, b) = folded();
            a.ends_with(&b)
        }
        Op::IsNull | Op::NotNull | Op::IsEmpty => false,
    }
}

enum Key {
    Null,
    /// `f64` rounding never reverses an order, so it settles most comparisons.
    /// The exact digits are kept only when the double could hide a difference.
    Number(f64, Option<Box<str>>),
    Text(Box<str>),
}

fn key(cell: Cell) -> Key {
    if cell.is_null() {
        return Key::Null;
    }
    let text = cell.text();
    if cell.kind.is_numeric()
        && number::is_number(&text)
        && let Ok(approx) = text.trim().parse::<f64>()
    {
        let digits = text.bytes().filter(u8::is_ascii_digit).count();
        return Key::Number(approx, (digits > 15).then(|| text.as_ref().into()));
    }
    Key::Text(text.into_owned().into())
}

fn compare(a: &Key, b: &Key) -> Ordering {
    match (a, b) {
        (Key::Number(x, xe), Key::Number(y, ye)) => {
            x.partial_cmp(y).unwrap_or(Ordering::Equal).then_with(|| {
                if xe.is_none() && ye.is_none() {
                    return Ordering::Equal;
                }
                let side = |v: &f64, e: &Option<Box<str>>| {
                    number::parse(&e.as_deref().map_or_else(|| v.to_string(), str::to_owned))
                };
                side(x, xe).cmp(&side(y, ye))
            })
        }
        (Key::Text(x), Key::Text(y)) => x.cmp(y),
        (Key::Number(..), _) => Ordering::Less,
        (_, Key::Number(..)) => Ordering::Greater,
        _ => Ordering::Equal,
    }
}

/// Returns the visible rows in order, or `None` when nothing is filtered or sorted.
/// Nulls always sort last. Equal rows keep their original order.
pub fn build(
    store: &mut Store,
    filters: &[Filter],
    sort: Option<Sort>,
    cancel: &AtomicBool,
) -> Result<Option<Vec<u32>>> {
    if filters.is_empty() && sort.is_none() {
        return Ok(None);
    }
    let mut rows = Vec::new();
    let mut keys = Vec::new();
    for i in 0..store.len() {
        if i % 4096 == 0 && cancel.load(Atomic::Relaxed) {
            return Err(crate::error::AppError::cancelled());
        }
        let hit = store.with_row(i, |r| {
            let mut k = None;
            for (c, cell) in r.enumerate() {
                if filters.iter().any(|f| f.column == c && !matches(&cell, f)) {
                    return None;
                }
                if sort.is_some_and(|s| s.column == c) {
                    k = Some(key(cell));
                }
            }
            Some(k.unwrap_or(Key::Null))
        })?;
        if let Some(Some(k)) = hit {
            rows.push(i as u32);
            if sort.is_some() {
                keys.push(k);
            }
        }
    }
    let Some(sort) = sort else {
        return Ok(Some(rows));
    };
    let mut order: Vec<u32> = (0..rows.len() as u32).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (&keys[a as usize], &keys[b as usize]);
        match (matches!(a, Key::Null), matches!(b, Key::Null)) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            _ if sort.descending => compare(b, a),
            _ => compare(a, b),
        }
    });
    Ok(Some(order.into_iter().map(|i| rows[i as usize]).collect()))
}

/// Whether a kind sorts and filters as a number.
pub fn numeric(kind: Kind) -> bool {
    kind.is_numeric()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::value::{Column, RowWriter};

    fn store(values: &[Option<&str>], kind: Kind) -> Store {
        let mut s = Store::new(vec![Column::new("v", "", kind)], usize::MAX);
        let mut w = RowWriter::default();
        for v in values {
            w.clear();
            match v {
                Some(v) => w.text(kind, v),
                None => w.null(),
            }
            s.push(w.as_bytes()).unwrap();
        }
        s
    }
    fn run(s: &mut Store, f: &[Filter], sort: Option<bool>) -> Vec<u32> {
        let sort = sort.map(|descending| Sort {
            column: 0,
            descending,
        });
        build(s, f, sort, &AtomicBool::new(false)).unwrap().unwrap()
    }

    #[test]
    fn sorts_numbers_exactly_with_nulls_last() {
        let mut s = store(
            &[
                Some("9007199254740993"),
                None,
                Some("9007199254740992"),
                Some("10"),
                Some("9"),
            ],
            Kind::Int,
        );
        assert_eq!(run(&mut s, &[], Some(false)), [4, 3, 2, 0, 1]);
        assert_eq!(run(&mut s, &[], Some(true)), [0, 2, 3, 4, 1]);
    }

    #[test]
    fn null_and_empty_are_different() {
        let mut s = store(&[Some(""), None, Some("a")], Kind::Text);
        let f = |op| {
            [Filter {
                column: 0,
                op,
                value: String::new(),
            }]
        };
        assert_eq!(run(&mut s, &f(Op::IsNull), None), [1]);
        assert_eq!(run(&mut s, &f(Op::IsEmpty), None), [0]);
        assert_eq!(run(&mut s, &f(Op::NotNull), None), [0, 2]);
        assert_eq!(
            run(&mut s, &f(Op::Ne), None),
            [2],
            "null never matches a comparison"
        );
    }

    #[test]
    fn numeric_filter_is_not_textual() {
        let mut s = store(&[Some("9"), Some("10"), Some("100.5")], Kind::Decimal);
        let f = [Filter {
            column: 0,
            op: Op::Gt,
            value: "9.5".into(),
        }];
        assert_eq!(run(&mut s, &f, None), [1, 2]);
    }
}
