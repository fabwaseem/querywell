// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! CSV that keeps NULL apart from an empty string: an unquoted empty field is NULL,
//! a quoted one (`""`) is an empty string.
use crate::error::{AppError, Result};
use std::io::BufRead;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub text: String,
    pub quoted: bool,
}

pub struct Reader<R> {
    inner: R,
    delimiter: u8,
    line: u64,
    started: bool,
}

impl<R: BufRead> Reader<R> {
    pub fn new(inner: R, delimiter: u8) -> Self {
        Self {
            inner,
            delimiter,
            line: 0,
            started: false,
        }
    }

    pub fn line(&self) -> u64 {
        self.line
    }

    /// Reads one record. Quoted fields may contain line breaks. Blank lines are skipped.
    pub fn record(&mut self) -> Result<Option<Vec<Field>>> {
        let mut fields = Vec::new();
        let mut field = Vec::new();
        let (mut in_quotes, mut quoted) = (false, false);
        let mut line = Vec::new();
        loop {
            line.clear();
            if self.inner.read_until(b'\n', &mut line)? == 0 {
                if in_quotes {
                    return Err(AppError::input(format!(
                        "Line {} opens a quote that never closes.",
                        self.line
                    ))
                    .hint("Fix the quote in the file, then import it again."));
                }
                return Ok(None);
            }
            self.line += 1;
            let mut s = line.as_slice();
            if !self.started {
                self.started = true;
                s = s.strip_prefix(b"\xef\xbb\xbf").unwrap_or(s);
            }
            if !in_quotes && fields.is_empty() && s.iter().all(|b| matches!(b, b'\r' | b'\n')) {
                continue;
            }
            let mut i = 0;
            while i < s.len() {
                let c = s[i];
                if in_quotes {
                    if c == b'"' {
                        if s.get(i + 1) == Some(&b'"') {
                            field.push(b'"');
                            i += 1;
                        } else {
                            in_quotes = false;
                        }
                    } else {
                        field.push(c);
                    }
                } else if c == b'"' && field.is_empty() && !quoted {
                    in_quotes = true;
                    quoted = true;
                } else if c == self.delimiter {
                    fields.push(self.take(&mut field, quoted)?);
                    quoted = false;
                } else if c == b'\n' || (c == b'\r' && s.get(i + 1) == Some(&b'\n')) {
                    // End of record, handled below.
                } else {
                    field.push(c);
                }
                i += 1;
            }
            if !in_quotes {
                fields.push(self.take(&mut field, quoted)?);
                return Ok(Some(fields));
            }
        }
    }

    fn take(&self, field: &mut Vec<u8>, quoted: bool) -> Result<Field> {
        match String::from_utf8(std::mem::take(field)) {
            Ok(text) => Ok(Field { text, quoted }),
            Err(e) => Err(
                AppError::input(format!("Line {} is not UTF-8 text.", self.line))
                    .hint("Save the file as UTF-8, then import it again.")
                    .detail(e.utf8_error()),
            ),
        }
    }
}

pub fn write_field(out: &mut String, text: Option<&str>, delimiter: char) {
    let Some(t) = text else { return };
    let risky = t.is_empty()
        || t.contains([delimiter, '"', '\n', '\r'])
        || t.starts_with([' ', '\u{feff}'])
        || t.ends_with(' ');
    if risky {
        out.push('"');
        out.push_str(&t.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(t);
    }
}

/// Picks the delimiter that splits the first line into the most fields.
pub fn sniff(sample: &str) -> char {
    let line = sample.lines().next().unwrap_or("");
    [',', ';', '\t', '|']
        .into_iter()
        .max_by_key(|d| {
            let mut quoted = false;
            let n = line
                .chars()
                .filter(|c| {
                    quoted ^= *c == '"';
                    !quoted && c == d
                })
                .count();
            // Prefer the earlier candidate on a tie.
            (n, *d == ',')
        })
        .unwrap_or(',')
}

#[cfg(test)]
mod tests {
    use super::*;
    fn all(s: &str) -> Vec<Vec<(String, bool)>> {
        let mut r = Reader::new(s.as_bytes(), b',');
        let mut out = vec![];
        while let Some(rec) = r.record().unwrap() {
            out.push(rec.into_iter().map(|f| (f.text, f.quoted)).collect());
        }
        out
    }
    #[test]
    fn reads_quotes_newlines_and_null() {
        let r = all("\u{feff}a,b\r\n\"x\"\"y\nz\",\r\n\n,\"\"\n1,2");
        assert_eq!(r[0], [("a".into(), false), ("b".into(), false)]);
        assert_eq!(r[1], [("x\"y\nz".into(), true), ("".into(), false)]);
        assert_eq!(r[2], [("".into(), false), ("".into(), true)]);
        assert_eq!(r[3][1].0, "2");
    }
    #[test]
    fn unclosed_quote_is_an_error() {
        assert!(Reader::new("a,\"b".as_bytes(), b',').record().is_err());
    }
    #[test]
    fn round_trip() {
        let mut line = String::new();
        for (i, v) in [Some("a,b"), None, Some(""), Some("q\"q"), Some("l\nm")]
            .iter()
            .enumerate()
        {
            if i > 0 {
                line.push(',');
            }
            write_field(&mut line, *v, ',');
        }
        assert_eq!(line, "\"a,b\",,\"\",\"q\"\"q\",\"l\nm\"");
        let r = &all(&line)[0];
        assert_eq!(r[1], ("".into(), false));
        assert_eq!(r[2], ("".into(), true));
        assert_eq!(r[4].0, "l\nm");
    }
    #[test]
    fn sniffs_delimiter() {
        assert_eq!(sniff("a;b;c\n1,2;3;4"), ';');
        assert_eq!(sniff("a\tb"), '\t');
        assert_eq!(sniff("\"a;b;c\",d"), ',');
        assert_eq!(sniff("single"), ',');
    }
}
