// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Exact comparison of numbers held as text.
use std::cmp::Ordering;

/// Sign, exponent of the leading digit, and the significant digits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exact {
    neg: bool,
    exp: i64,
    digits: Box<[u8]>,
}

pub fn is_number(s: &str) -> bool {
    parse(s).is_some()
}

pub fn parse(s: &str) -> Option<Exact> {
    let s = s.trim();
    let (neg, body) = match s.as_bytes().first()? {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    let (mantissa, e) = match body.find(['e', 'E']) {
        Some(i) => (&body[..i], body[i + 1..].parse::<i32>().ok()? as i64),
        None => (body, 0),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    if !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let all: Vec<u8> = int.bytes().chain(frac.bytes()).collect();
    let Some(first) = all.iter().position(|b| *b != b'0') else {
        return Some(Exact {
            neg: false,
            exp: 0,
            digits: Box::new([]),
        });
    };
    let last = all.iter().rposition(|b| *b != b'0').unwrap_or(first);
    Some(Exact {
        neg,
        exp: int.len() as i64 - first as i64 + e,
        digits: all[first..=last].into(),
    })
}

impl PartialOrd for Exact {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Exact {
    fn cmp(&self, o: &Self) -> Ordering {
        let sign = |e: &Exact| match (e.digits.is_empty(), e.neg) {
            (true, _) => 0,
            (_, true) => -1,
            _ => 1,
        };
        let (a, b) = (sign(self), sign(o));
        if a != b || a == 0 {
            return a.cmp(&b);
        }
        let mag = self
            .exp
            .cmp(&o.exp)
            .then_with(|| self.digits.cmp(&o.digits));
        if self.neg { mag.reverse() } else { mag }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cmp(a: &str, b: &str) -> Ordering {
        parse(a).unwrap().cmp(&parse(b).unwrap())
    }
    #[test]
    fn compares_beyond_double_precision() {
        assert_eq!(
            cmp("9007199254740993", "9007199254740992"),
            Ordering::Greater
        );
        assert_eq!(cmp("0.10000000000000000001", "0.1"), Ordering::Greater);
        assert_eq!(cmp("-2", "-10"), Ordering::Greater);
        assert_eq!(cmp("1.50", "1.5"), Ordering::Equal);
        assert_eq!(cmp("1e3", "999.99"), Ordering::Greater);
        assert_eq!(cmp("0", "-0.000"), Ordering::Equal);
        assert_eq!(cmp("0.002", "0.01"), Ordering::Less);
        assert_eq!(cmp("-0.5", "0"), Ordering::Less);
    }
    #[test]
    fn rejects_non_numbers() {
        for bad in ["", "-", "1a", "1.2.3", "0x10", "NaN", "1 or 1=1", "."] {
            assert!(!is_number(bad), "{bad}");
        }
        assert!(is_number(".5") && is_number("5.") && is_number("-1.2E-7"));
    }
}
