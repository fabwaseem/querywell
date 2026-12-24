// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Lossless cell values. A cell is a kind plus the exact text (or bytes) the database
//! gave us. Numbers are never parsed into floating point on their way to the screen.
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[repr(u8)]
pub enum Kind {
    Null = 0,
    Text = 1,
    Int = 2,
    Real = 3,
    Decimal = 4,
    Bool = 5,
    Binary = 6,
    Json = 7,
    Date = 8,
    Time = 9,
    Datetime = 10,
    Uuid = 11,
    /// Anything else the server renders as text: arrays, ranges, geometry, intervals.
    Other = 12,
}

impl Kind {
    fn from_u8(b: u8) -> Kind {
        match b {
            0 => Kind::Null,
            2 => Kind::Int,
            3 => Kind::Real,
            4 => Kind::Decimal,
            5 => Kind::Bool,
            6 => Kind::Binary,
            7 => Kind::Json,
            8 => Kind::Date,
            9 => Kind::Time,
            10 => Kind::Datetime,
            11 => Kind::Uuid,
            12 => Kind::Other,
            _ => Kind::Text,
        }
    }
    pub fn is_numeric(self) -> bool {
        matches!(self, Kind::Int | Kind::Real | Kind::Decimal)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Column {
    pub name: String,
    /// The database's own name for the type, for display.
    pub type_name: String,
    pub kind: Kind,
}

impl Column {
    pub fn new(name: impl Into<String>, type_name: impl Into<String>, kind: Kind) -> Self {
        Self {
            name: name.into(),
            type_name: type_name.into(),
            kind,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell<'a> {
    pub kind: Kind,
    pub bytes: &'a [u8],
}

impl<'a> Cell<'a> {
    pub fn is_null(&self) -> bool {
        self.kind == Kind::Null
    }
    /// The exact text of the value. Binary becomes `0x…` hex.
    pub fn text(&self) -> Cow<'a, str> {
        match self.kind {
            Kind::Null => Cow::Borrowed(""),
            Kind::Binary => Cow::Owned(hex(self.bytes)),
            // Only valid UTF-8 is ever written with a text kind.
            _ => String::from_utf8_lossy(self.bytes),
        }
    }
}

pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(2 + bytes.len() * 2);
    s.push_str("0x");
    for b in bytes {
        s.push(DIGITS[(b >> 4) as usize] as char);
        s.push(DIGITS[(b & 15) as usize] as char);
    }
    s
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    let t = text.trim();
    let t = t
        .strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .or_else(|| t.strip_prefix("\\x"))
        .unwrap_or(t);
    if !t.len().is_multiple_of(2) || !t.is_ascii() {
        return None;
    }
    t.as_bytes()
        .chunks(2)
        .map(|p| {
            let hi = (p[0] as char).to_digit(16)?;
            let lo = (p[1] as char).to_digit(16)?;
            Some((hi * 16 + lo) as u8)
        })
        .collect()
}

/// Builds one encoded row: for each cell a kind byte, then a varint length and the bytes.
#[derive(Default)]
pub struct RowWriter {
    buf: Vec<u8>,
}

impl RowWriter {
    pub fn clear(&mut self) {
        self.buf.clear();
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf
    }
    pub fn null(&mut self) {
        self.buf.push(Kind::Null as u8);
    }
    pub fn text(&mut self, kind: Kind, text: &str) {
        self.raw(kind, text.as_bytes());
    }
    pub fn cell(&mut self, c: &Cell) {
        if c.is_null() {
            self.null();
        } else {
            self.raw(c.kind, c.bytes);
        }
    }
    pub fn binary(&mut self, bytes: &[u8]) {
        self.raw(Kind::Binary, bytes);
    }
    /// Text that may not be valid UTF-8 is kept byte for byte as binary instead of mangled.
    pub fn text_bytes(&mut self, kind: Kind, bytes: &[u8]) {
        if std::str::from_utf8(bytes).is_ok() {
            self.raw(kind, bytes);
        } else {
            self.raw(Kind::Binary, bytes);
        }
    }
    fn raw(&mut self, kind: Kind, bytes: &[u8]) {
        self.buf.push(kind as u8);
        let mut n = bytes.len();
        while n >= 0x80 {
            self.buf.push((n as u8) | 0x80);
            n >>= 7;
        }
        self.buf.push(n as u8);
        self.buf.extend_from_slice(bytes);
    }
}

/// Walks the cells of an encoded row.
pub struct RowReader<'a> {
    rest: &'a [u8],
}

impl<'a> RowReader<'a> {
    pub fn new(row: &'a [u8]) -> Self {
        Self { rest: row }
    }
}

impl<'a> Iterator for RowReader<'a> {
    type Item = Cell<'a>;
    fn next(&mut self) -> Option<Cell<'a>> {
        let (&tag, mut rest) = self.rest.split_first()?;
        let kind = Kind::from_u8(tag);
        if kind == Kind::Null {
            self.rest = rest;
            return Some(Cell { kind, bytes: &[] });
        }
        let (mut len, mut shift) = (0usize, 0u32);
        loop {
            let (&b, r) = rest.split_first()?;
            rest = r;
            len |= ((b & 0x7f) as usize) << shift;
            if b < 0x80 {
                break;
            }
            shift += 7;
        }
        if len > rest.len() {
            return None;
        }
        let (bytes, rest) = rest.split_at(len);
        self.rest = rest;
        Some(Cell { kind, bytes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_shape() {
        let long = "x".repeat(70_000);
        let mut w = RowWriter::default();
        w.null();
        w.text(Kind::Text, "");
        w.text(Kind::Decimal, "12345678901234567890.123456789012345678900");
        w.binary(&[0, 255, 16]);
        w.text(Kind::Text, &long);
        w.text(Kind::Int, "-9223372036854775808");
        let cells: Vec<_> = RowReader::new(w.as_bytes()).collect();
        assert_eq!(cells.len(), 6);
        assert!(cells[0].is_null());
        assert!(!cells[1].is_null(), "an empty string is not null");
        assert_eq!(cells[1].text(), "");
        assert_eq!(
            cells[2].text(),
            "12345678901234567890.123456789012345678900"
        );
        assert_eq!(cells[3].text(), "0x00ff10");
        assert_eq!(cells[4].text(), long);
        assert_eq!(cells[5].text(), "-9223372036854775808");
    }

    #[test]
    fn invalid_utf8_is_kept_as_bytes() {
        let mut w = RowWriter::default();
        w.text_bytes(Kind::Text, &[0x66, 0xff]);
        let c = RowReader::new(w.as_bytes()).next().unwrap();
        assert_eq!(c.kind, Kind::Binary);
        assert_eq!(c.bytes, &[0x66, 0xff]);
    }

    #[test]
    fn hex_round_trip() {
        assert_eq!(unhex("0x00Ff"), Some(vec![0, 255]));
        assert_eq!(unhex("\\x"), Some(vec![]));
        assert_eq!(unhex("0x0"), None);
        assert_eq!(unhex("zz"), None);
    }
}
