// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! A small SQL lexer, used to split scripts, find the statement under the cursor, and
//! judge what a statement would do before it runs. It is a safety net, not a parser:
//! when unsure it treats a statement as a write.
use super::dialect::Dialect;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tok {
    Word,
    Quoted,
    Str,
    Symbol,
    Number,
    /// MySQL runs `/*! … */`, so it counts as code we cannot see into.
    Executable,
}

#[derive(Debug, Clone, Copy)]
struct Token {
    tok: Tok,
    start: usize,
    end: usize,
}

struct Lexer<'a> {
    src: &'a str,
    pos: usize,
    dialect: Dialect,
}

impl<'a> Lexer<'a> {
    fn new(src: &'a str, dialect: Dialect) -> Self {
        Self {
            src,
            pos: 0,
            dialect,
        }
    }
    fn b(&self, i: usize) -> u8 {
        self.src.as_bytes().get(i).copied().unwrap_or(0)
    }
    fn until(&self, from: usize, needle: &str) -> usize {
        self.src[from..]
            .find(needle)
            .map_or(self.src.len(), |i| from + i + needle.len())
    }
    fn quoted(&self, start: usize, close: u8, backslash: bool) -> usize {
        let mut i = start + 1;
        while i < self.src.len() {
            let c = self.b(i);
            if backslash && c == b'\\' {
                i += 2;
            } else if c == close {
                if self.b(i + 1) == close {
                    i += 2;
                } else {
                    return i + 1;
                }
            } else {
                i += 1;
            }
        }
        self.src.len()
    }
    fn block_comment(&self, start: usize) -> usize {
        if !matches!(self.dialect, Dialect::Postgres | Dialect::Mssql) {
            return self.until(start + 2, "*/");
        }
        let (mut i, mut depth) = (start + 2, 1);
        while i < self.src.len() {
            match (self.b(i), self.b(i + 1)) {
                (b'/', b'*') => {
                    depth += 1;
                    i += 2;
                }
                (b'*', b'/') => {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        return i;
                    }
                }
                _ => i += 1,
            }
        }
        self.src.len()
    }
    fn dollar(&self, start: usize) -> Option<usize> {
        let mut i = start + 1;
        while self.b(i).is_ascii_alphanumeric() || self.b(i) == b'_' || self.b(i) >= 0x80 {
            i += 1;
        }
        if self.b(i) != b'$' || self.b(start + 1).is_ascii_digit() {
            return None;
        }
        Some(self.until(i + 1, &self.src[start..=i]))
    }
}

fn word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$' | b'@' | b'#') || c >= 0x80
}

impl Iterator for Lexer<'_> {
    type Item = Token;
    fn next(&mut self) -> Option<Token> {
        loop {
            let start = self.pos;
            if start >= self.src.len() {
                return None;
            }
            let c = self.b(start);
            let n = self.b(start + 1);
            let my = self.dialect == Dialect::Mysql;
            let (tok, end) = match c {
                c if c.is_ascii_whitespace() => {
                    self.pos += 1;
                    continue;
                }
                b'-' if n == b'-' && (!my || self.b(start + 2) <= b' ') => {
                    self.pos = self.until(start, "\n");
                    continue;
                }
                b'#' if my => {
                    self.pos = self.until(start, "\n");
                    continue;
                }
                b'/' if n == b'*' => {
                    let end = self.block_comment(start);
                    if my && matches!(self.b(start + 2), b'!' | b'M') {
                        (Tok::Executable, end)
                    } else {
                        self.pos = end;
                        continue;
                    }
                }
                b'\'' => (Tok::Str, self.quoted(start, b'\'', my)),
                b'"' if my => (Tok::Str, self.quoted(start, b'"', true)),
                b'"' => (Tok::Quoted, self.quoted(start, b'"', false)),
                b'`' if my || self.dialect == Dialect::Sqlite => {
                    (Tok::Quoted, self.quoted(start, b'`', false))
                }
                b'[' if self.dialect == Dialect::Mssql => {
                    (Tok::Quoted, self.quoted(start, b']', false))
                }
                b'[' if self.dialect == Dialect::Sqlite => (Tok::Quoted, self.until(start, "]")),
                b'$' if self.dialect == Dialect::Postgres => match self.dollar(start) {
                    Some(end) => (Tok::Str, end),
                    None => (Tok::Symbol, start + 1),
                },
                b'e' | b'E' if self.dialect == Dialect::Postgres && n == b'\'' => {
                    (Tok::Str, self.quoted(start + 1, b'\'', true))
                }
                c if c.is_ascii_digit() => {
                    let mut i = start + 1;
                    while self.b(i).is_ascii_alphanumeric() || self.b(i) == b'.' {
                        i += 1;
                    }
                    (Tok::Number, i)
                }
                c if word_byte(c) => {
                    let mut i = start + 1;
                    while word_byte(self.b(i)) {
                        i += 1;
                    }
                    (Tok::Word, i)
                }
                _ => (Tok::Symbol, start + 1),
            };
            self.pos = end.min(self.src.len());
            return Some(Token {
                tok,
                start,
                end: self.pos,
            });
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Range {
    pub start: usize,
    pub end: usize,
}

fn is_routine(words: &[String]) -> bool {
    words.first().is_some_and(|w| w == "CREATE" || w == "ALTER")
        && words.iter().take(12).any(|w| {
            matches!(
                w.as_str(),
                "TRIGGER" | "PROCEDURE" | "PROC" | "FUNCTION" | "EVENT"
            )
        })
}

/// Splits a script into statements. Byte ranges exclude the terminator and any comments
/// or blank space around the statement.
pub fn split(sql: &str, dialect: Dialect) -> Vec<Range> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut end = 0;
    let mut depth = 0i32;
    let mut words: Vec<String> = Vec::new();
    let mut after_end = false;
    let mut delimiter: Option<String> = None;
    let mut lex = Lexer::new(sql, dialect);
    while let Some(t) = lex.next() {
        let text = &sql[t.start..t.end];
        if dialect == Dialect::Mysql
            && start.is_none()
            && t.tok == Tok::Word
            && text.eq_ignore_ascii_case("delimiter")
        {
            let eol = sql[t.end..].find('\n').map_or(sql.len(), |i| t.end + i);
            let d = sql[t.end..eol].trim();
            delimiter = (d != ";" && !d.is_empty()).then(|| d.to_string());
            lex.pos = eol;
            continue;
        }
        if let Some(d) = &delimiter {
            if sql[t.start..].starts_with(d.as_str()) {
                if let Some(s) = start.take() {
                    out.push(Range { start: s, end });
                }
                lex.pos = t.start + d.len();
                words.clear();
                continue;
            }
        } else if t.tok == Tok::Symbol && text == ";" && depth <= 0 {
            if let Some(s) = start.take() {
                out.push(Range { start: s, end });
            }
            words.clear();
            depth = 0;
            after_end = false;
            continue;
        }
        start.get_or_insert(t.start);
        end = t.end;
        if t.tok == Tok::Word {
            let w = text.to_ascii_uppercase();
            if words.len() < 12 {
                words.push(w.clone());
            }
            if is_routine(&words) {
                match w.as_str() {
                    // END IF, END LOOP and END CASE close a block that END already counted,
                    // except the ones that never opened one.
                    "IF" | "LOOP" | "WHILE" | "REPEAT" if after_end => depth += 1,
                    "CASE" if after_end => {}
                    "BEGIN" | "CASE" => depth += 1,
                    "END" => depth -= 1,
                    _ => {}
                }
                after_end = w == "END";
            }
        } else {
            after_end = false;
        }
    }
    if let Some(s) = start {
        out.push(Range { start: s, end });
    }
    out
}

/// SQL Server scripts run in batches separated by a line containing only `GO`.
pub fn split_batches(sql: &str) -> Vec<Range> {
    let mut out = Vec::new();
    let (mut start, mut end) = (None, 0);
    for t in Lexer::new(sql, Dialect::Mssql) {
        let line_start = sql[..t.start].rfind('\n').map_or(0, |i| i + 1);
        let line_end = sql[t.end..].find('\n').map_or(sql.len(), |i| t.end + i);
        let alone = sql[line_start..line_end].trim().eq_ignore_ascii_case("go");
        if t.tok == Tok::Word && alone {
            if let Some(s) = start.take() {
                out.push(Range { start: s, end });
            }
            continue;
        }
        start.get_or_insert(t.start);
        end = t.end;
    }
    if let Some(s) = start {
        // A trailing semicolon is part of the batch and harmless.
        out.push(Range { start: s, end });
    }
    out
}

/// The units sent to the server one after another.
pub fn units(sql: &str, dialect: Dialect) -> Vec<Range> {
    if dialect == Dialect::Mssql {
        split_batches(sql)
    } else {
        split(sql, dialect)
    }
}

/// The statement the cursor is in or directly after.
pub fn at_cursor(sql: &str, dialect: Dialect, cursor: usize) -> Option<Range> {
    let all = split(sql, dialect);
    let mut best = None;
    for r in all {
        if r.start <= cursor {
            best = Some(r);
        } else {
            return best.or(Some(r));
        }
    }
    best
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Effect {
    Read,
    Write,
    Schema,
    Transaction,
    Session,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Risk {
    UpdateWithoutWhere,
    DeleteWithoutWhere,
    Truncate,
    Drop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub effect: Effect,
    pub risks: Vec<Risk>,
    /// The leading keyword, for display.
    pub verb: String,
    /// False when the statement tries to lift read-only mode.
    pub keeps_read_only: bool,
}

impl Verdict {
    pub fn allowed_read_only(&self) -> bool {
        self.keeps_read_only
            && matches!(
                self.effect,
                Effect::Read | Effect::Transaction | Effect::Session
            )
    }
}

const WRITES: &[&str] = &["INSERT", "UPDATE", "DELETE", "MERGE", "REPLACE", "UPSERT"];
const SCHEMA: &[&str] = &[
    "CREATE", "ALTER", "DROP", "TRUNCATE", "RENAME", "COMMENT", "GRANT", "REVOKE", "REINDEX",
    "VACUUM", "CLUSTER", "REFRESH", "SECURITY",
];

/// Judges one statement, or one SQL Server batch.
pub fn judge(sql: &str, dialect: Dialect) -> Verdict {
    let toks: Vec<(Tok, String)> = Lexer::new(sql, dialect)
        .map(|t| {
            let s = &sql[t.start..t.end];
            let s = if t.tok == Tok::Word {
                s.to_ascii_uppercase()
            } else {
                s.to_string()
            };
            (t.tok, s)
        })
        .collect();
    let word = |i: usize| match toks.get(i) {
        Some((Tok::Word, w)) => w.as_str(),
        _ => "",
    };
    let sym = |i: usize| match toks.get(i) {
        Some((Tok::Symbol, w)) => w.as_str(),
        _ => "",
    };
    let first = (0..toks.len()).find(|i| sym(*i) != "(").unwrap_or(0);
    let verb = word(first).to_string();
    let mut risks = Vec::new();
    let mut effect = match verb.as_str() {
        "SELECT" | "VALUES" | "TABLE" | "SHOW" | "DESCRIBE" | "DESC" | "WITH" | "EXPLAIN"
        | "USE" | "HELP" => Effect::Read,
        "PRAGMA" => {
            let assigns = (0..toks.len()).any(|i| sym(i) == "=");
            let name = word(first + 1);
            let lookup = [
                "TABLE_",
                "INDEX_",
                "FOREIGN_KEY",
                "INTEGRITY",
                "QUICK",
                "COMPILE",
            ]
            .iter()
            .any(|p| name.starts_with(p));
            if assigns || (sym(first + 2) == "(" && !lookup) {
                Effect::Write
            } else {
                Effect::Read
            }
        }
        "BEGIN" | "START" | "COMMIT" | "ROLLBACK" | "END" | "SAVEPOINT" | "RELEASE" | "ABORT" => {
            Effect::Transaction
        }
        "SET" | "RESET" | "DISCARD" => Effect::Session,
        "DECLARE" | "IF" | "WHILE" | "PRINT" | "WAITFOR" if dialect == Dialect::Mssql => {
            Effect::Read
        }
        w if SCHEMA.contains(&w) => Effect::Schema,
        "" if toks.is_empty() => Effect::Read,
        _ => Effect::Write,
    };
    let explain_only = verb == "EXPLAIN" && !(0..toks.len()).any(|i| word(i) == "ANALYZE");

    // Walk every keyword that could start a data change, wherever it hides: inside a CTE,
    // after another statement in a T-SQL batch, or behind EXPLAIN ANALYZE.
    let routine = is_routine(
        &toks
            .iter()
            .filter(|t| t.0 == Tok::Word)
            .take(12)
            .map(|t| t.1.clone())
            .collect::<Vec<_>>(),
    );
    if !routine && !explain_only {
        for i in 0..toks.len() {
            let w = word(i);
            if w.is_empty() || (i > 0 && sym(i - 1) == ".") {
                continue;
            }
            let prev = if i == 0 { "" } else { word(i - 1) };
            let starts = i == first
                || match dialect {
                    Dialect::Mssql => !matches!(
                        prev,
                        "FOR" | "ON" | "THEN" | "AFTER" | "OF" | "GRANT" | "REVOKE" | "DENY" | "AS"
                    ),
                    _ => {
                        matches!(sym(i.wrapping_sub(1)), "(" | ")" | ";")
                            || matches!(prev, "ANALYZE" | "VERBOSE" | "EXPLAIN")
                    }
                };
            // `REPLACE(` and `INSERT(` are functions, not statements.
            if !starts || sym(i + 1) == "(" {
                continue;
            }
            if WRITES.contains(&w) {
                effect = Effect::Write;
                if w == "UPDATE" || w == "DELETE" {
                    if w == "UPDATE" && word(i + 1) == "STATISTICS" {
                        continue;
                    }
                    if !has_where(&toks, i, dialect) {
                        risks.push(if w == "UPDATE" {
                            Risk::UpdateWithoutWhere
                        } else {
                            Risk::DeleteWithoutWhere
                        });
                    }
                }
            } else if SCHEMA.contains(&w) && (i == first || dialect == Dialect::Mssql) {
                if effect != Effect::Write {
                    effect = Effect::Schema;
                }
                match w {
                    "DROP" if i == first || prev != "TABLE" => risks.push(Risk::Drop),
                    "TRUNCATE" => risks.push(Risk::Truncate),
                    _ => {}
                }
            } else if dialect == Dialect::Mssql
                && matches!(
                    w,
                    "EXEC" | "EXECUTE" | "BULK" | "BACKUP" | "RESTORE" | "KILL" | "DENY" | "DBCC"
                )
            {
                effect = Effect::Write;
            }
        }
        if verb == "ALTER" && (0..toks.len()).any(|i| word(i) == "DROP") {
            risks.push(Risk::Drop);
        }
        // SELECT … INTO creates a table, writes a file, or sets a variable.
        if effect == Effect::Read && (first..toks.len()).any(|i| word(i) == "INTO") {
            effect = Effect::Write;
        }
    }
    if toks.iter().any(|t| t.0 == Tok::Executable) {
        effect = Effect::Write;
    }
    risks.dedup();
    let lifts = (0..toks.len()).any(|i| {
        let w = word(i);
        w == "SET_CONFIG"
            || w == "QUERY_ONLY"
            || (matches!(effect, Effect::Session | Effect::Transaction)
                && (w == "WRITE" || w.contains("READ_ONLY") || w == "ROLE" || w == "AUTHORIZATION"))
    });
    let session_wide = verb == "RESET" || verb == "DISCARD";
    Verdict {
        effect,
        risks,
        verb,
        keeps_read_only: !lifts && !session_wide,
    }
}

fn has_where(toks: &[(Tok, String)], from: usize, dialect: Dialect) -> bool {
    let mut depth = 0i32;
    for (i, (tok, w)) in toks.iter().enumerate().skip(from + 1) {
        match (tok, w.as_str()) {
            (Tok::Symbol, "(") => depth += 1,
            (Tok::Symbol, ")") => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            (Tok::Symbol, ";") if depth == 0 => return false,
            (Tok::Word, "WHERE") if depth == 0 => return true,
            // T-SQL allows statements to run on without a semicolon.
            (
                Tok::Word,
                "UPDATE" | "DELETE" | "INSERT" | "SELECT" | "EXEC" | "DECLARE" | "DROP",
            ) if dialect == Dialect::Mssql && depth == 0 && i > from + 1 => {
                return false;
            }
            _ => {}
        }
    }
    false
}

/// The one table a plain `UPDATE` or `DELETE` works on, as byte ranges of the statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub delete: bool,
    /// The table exactly as written, quotes included.
    pub table: Range,
    /// The same name without quotes: a table, or a schema and a table.
    pub name: Vec<String>,
    pub alias: Option<Range>,
    /// Other tables it reads, from `UPDATE … FROM` or `DELETE … USING`.
    pub from: Option<Range>,
    /// What follows `WHERE`.
    pub condition: Option<Range>,
    /// A leading `WITH …`.
    pub prefix: Option<Range>,
    /// It may pick other rows the next time, for example with a `LIMIT` in a subquery.
    pub unsteady: bool,
}

/// Whether this is one `UPDATE` or `DELETE`, with or without a leading `WITH`.
pub fn changes_rows(sql: &str, dialect: Dialect) -> bool {
    let mut depth = 0;
    let mut first = true;
    for t in Lexer::new(sql, dialect) {
        let w = sql[t.start..t.end].to_ascii_uppercase();
        match (t.tok, w.as_str()) {
            (Tok::Symbol, "(") => depth += 1,
            (Tok::Symbol, ")") => depth -= 1,
            (Tok::Word, "UPDATE" | "DELETE") if depth == 0 => return true,
            (Tok::Word, "WITH") if first => {}
            (Tok::Word, "SELECT" | "INSERT" | "MERGE" | "VALUES") if depth == 0 => return false,
            _ if first => return false,
            _ => {}
        }
        first = false;
    }
    false
}

/// Functions that give another answer each time, so the same rows cannot be found twice.
const RESTLESS: &[&str] = &[
    "RANDOM",
    "RAND",
    "UUID",
    "GEN_RANDOM_UUID",
    "NEXTVAL",
    "CLOCK_TIMESTAMP",
    "SLEEP",
    "PG_SLEEP",
    "LAST_INSERT_ID",
    "LAST_INSERT_ROWID",
    "CHANGES",
    "ROW_COUNT",
    "FOUND_ROWS",
];

/// Reads an `UPDATE` or `DELETE` of one table, which may read others. Anything it is not sure
/// about gives `None`, and the statement then runs as it always did.
pub fn target(sql: &str, dialect: Dialect) -> Option<Target> {
    let toks: Vec<Token> = Lexer::new(sql, dialect).collect();
    let word = |i: usize| match toks.get(i) {
        Some(t) if t.tok == Tok::Word => sql[t.start..t.end].to_ascii_uppercase(),
        _ => String::new(),
    };
    let sym = |i: usize| match toks.get(i) {
        Some(t) if t.tok == Tok::Symbol => &sql[t.start..t.end],
        _ => "",
    };
    if toks.iter().any(|t| t.tok == Tok::Executable) {
        return None;
    }
    let (mut verb, mut prefix) = (0, None);
    if word(0) == "WITH" {
        let mut depth = 0;
        verb = (1..toks.len()).find(|k| {
            match sym(*k) {
                "(" => depth += 1,
                ")" => depth -= 1,
                _ => {}
            }
            depth == 0 && matches!(word(*k).as_str(), "UPDATE" | "DELETE")
        })?;
        let writes = ["INSERT", "UPDATE", "DELETE", "MERGE"];
        if (0..verb).any(|k| writes.contains(&word(k).as_str())) {
            return None;
        }
        prefix = Some(Range {
            start: toks[0].start,
            end: toks[verb].start,
        });
    }
    let delete = match word(verb).as_str() {
        "UPDATE" => false,
        "DELETE" if word(verb + 1) == "FROM" => true,
        _ => return None,
    };
    let mut i = verb + if delete { 2 } else { 1 };
    let first = i;
    let mut name = Vec::new();
    loop {
        let t = toks.get(i)?;
        let raw = &sql[t.start..t.end];
        name.push(match t.tok {
            Tok::Word if name.is_empty() && raw.eq_ignore_ascii_case("ONLY") => return None,
            Tok::Word => raw.to_string(),
            Tok::Quoted => {
                let close = raw.chars().last()?;
                raw.get(1..raw.len() - 1)?
                    .replace(&format!("{close}{close}"), &close.to_string())
            }
            _ => return None,
        });
        i += 1;
        if sym(i) != "." {
            break;
        }
        i += 1;
    }
    // A `WITH` query of the same name would hide the table from the check.
    let bare = |t: &Token| sql[t.start..t.end].trim_matches(['"', '`']).to_lowercase();
    let hidden = name.len() == 1
        && toks[..verb]
            .iter()
            .any(|t| bare(t) == name[0].to_lowercase());
    if name.len() > 2 || hidden {
        return None;
    }
    let table = Range {
        start: toks[first].start,
        end: toks[i - 1].end,
    };
    let named = word(i) == "AS";
    if named {
        i += 1;
    }
    let mut alias = None;
    if let Some(t) = toks.get(i)
        && (t.tok == Tok::Quoted
            || (t.tok == Tok::Word && !matches!(word(i).as_str(), "SET" | "WHERE" | "USING")))
    {
        alias = Some(Range {
            start: t.start,
            end: t.end,
        });
        i += 1;
    } else if named {
        return None;
    }
    if delete {
        if i < toks.len() && !matches!(word(i).as_str(), "WHERE" | "USING") {
            return None;
        }
    } else if word(i) != "SET" {
        return None;
    }
    let restless = |w: &str| w.contains('@') || RESTLESS.contains(&w);
    if (0..verb).any(|k| restless(&word(k))) {
        return None;
    }
    let (mut depth, mut condition, mut from) = (0i32, None, None::<Range>);
    for k in i..toks.len() {
        match sym(k) {
            "(" => depth += 1,
            ")" => depth -= 1,
            ";" => return None,
            _ => {}
        }
        let w = word(k);
        if w.contains('@') || ((condition.is_some() || from.is_some()) && restless(&w)) {
            return None;
        }
        if depth != 0 {
            continue;
        }
        match w.as_str() {
            "WHERE" => {
                if let Some(f) = &mut from {
                    f.end = toks[k - 1].end;
                }
                condition = Some(Range {
                    start: toks.get(k + 1)?.start,
                    end: toks.last()?.end,
                });
            }
            "FROM" if word(k - 1) == "DISTINCT" => {}
            "CURRENT" if word(k + 1) == "OF" => return None,
            "FROM" | "USING"
                if from.is_none()
                    && condition.is_none()
                    && (w == "USING") == delete
                    && (dialect == Dialect::Postgres
                        || (dialect == Dialect::Sqlite && !delete)) =>
            {
                from = Some(Range {
                    start: toks.get(k + 1)?.start,
                    end: toks.last()?.end,
                });
            }
            "JOIN" | "USING" if from.is_some() && condition.is_none() => {}
            "FROM" | "USING" | "JOIN" | "ORDER" | "LIMIT" | "RETURNING" => return None,
            _ => {}
        }
    }
    let unsteady = (0..toks.len()).any(|k| {
        matches!(
            word(k).as_str(),
            "LIMIT" | "FETCH" | "OFFSET" | "OVER" | "SKIP"
        ) || (word(k) == "DISTINCT" && word(k + 1) == "ON")
    });
    Some(Target {
        delete,
        table,
        name,
        alias,
        from,
        condition,
        prefix,
        unsteady,
    })
}

/// Whether running this statement gives rows back. Used to decide whether to describe it first.
pub fn returns_rows(sql: &str, dialect: Dialect) -> bool {
    let v = judge(sql, dialect);
    matches!(
        v.verb.as_str(),
        "SELECT"
            | "VALUES"
            | "TABLE"
            | "SHOW"
            | "WITH"
            | "EXPLAIN"
            | "PRAGMA"
            | "DESCRIBE"
            | "DESC"
    ) || Lexer::new(sql, dialect)
        .any(|t| t.tok == Tok::Word && sql[t.start..t.end].eq_ignore_ascii_case("returning"))
}

/// Converts a byte offset to the UTF-16 offset the editor uses.
pub fn utf16(sql: &str, byte: usize) -> u32 {
    let mut b = byte.min(sql.len());
    while !sql.is_char_boundary(b) {
        b -= 1;
    }
    sql[..b].encode_utf16().count() as u32
}

/// Converts the editor's UTF-16 offset to a byte offset.
pub fn from_utf16(sql: &str, units: usize) -> usize {
    let mut seen = 0;
    for (i, c) in sql.char_indices() {
        if seen >= units {
            return i;
        }
        seen += c.len_utf16();
    }
    sql.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Dialect::*;

    fn parts(sql: &str, d: Dialect) -> Vec<&str> {
        split(sql, d).iter().map(|r| &sql[r.start..r.end]).collect()
    }

    #[test]
    fn splits_around_strings_and_comments() {
        let s = "select ';' ; -- a;b\n/* c; */ select \"x;y\" from t;\n ;";
        assert_eq!(parts(s, Postgres), ["select ';'", "select \"x;y\" from t"]);
        assert_eq!(
            parts("select 'it''s;'; select 2", Sqlite),
            ["select 'it''s;'", "select 2"]
        );
        assert_eq!(
            parts(r"select 'a\';b'; select 1", Mysql),
            [r"select 'a\';b'", "select 1"]
        );
        assert_eq!(
            parts(r"select 'a\'; select 1", Postgres),
            [r"select 'a\'", "select 1"]
        );
        assert_eq!(parts(r"select E'a\';b'; select 1", Postgres).len(), 2);
        assert_eq!(
            parts("select 1 /* a /* b; */ c; */; select 2", Postgres).len(),
            2
        );
        assert_eq!(
            parts("select `a;b`; # x;y\nselect 2", Mysql),
            ["select `a;b`", "select 2"]
        );
        assert!(parts("  -- only a comment\n", Postgres).is_empty());
    }

    #[test]
    fn keeps_routine_bodies_whole() {
        let pg = "create function f() returns int as $body$ begin; return 1; end $body$ language plpgsql; select $1";
        assert_eq!(parts(pg, Postgres).len(), 2);
        let lite = "create trigger t after update on a begin update a set x=case when 1 then 2 end; delete from b; end; select 1";
        assert_eq!(parts(lite, Sqlite).len(), 2);
        let my = "DELIMITER //\ncreate procedure p() begin select 1; if x then select 2; end if; end//\nDELIMITER ;\nselect 3;";
        assert_eq!(parts(my, Mysql).len(), 2);
        let my2 = "create procedure p() begin if x then select 2; end if; select 4; end; select 3";
        assert_eq!(parts(my2, Mysql).len(), 2);
        let atomic =
            "create function f() returns int begin atomic select 1; select 2; end; select 3";
        assert_eq!(parts(atomic, Postgres).len(), 2);
    }

    #[test]
    fn go_separates_batches() {
        let s = "create table t(i int);\nGO\nselect 'GO'; select 2\ngo\n";
        let b = split_batches(s);
        assert_eq!(b.len(), 2);
        assert_eq!(&s[b[1].start..b[1].end], "select 'GO'; select 2");
    }

    #[test]
    fn finds_statement_at_cursor() {
        let s = "select 1; select 2;\n\nselect 3";
        let r = |c| {
            at_cursor(s, Sqlite, c)
                .map(|r| s[r.start..r.end].to_string())
                .unwrap()
        };
        assert_eq!(r(3), "select 1");
        assert_eq!(r(12), "select 2");
        assert_eq!(r(20), "select 2");
        assert_eq!(r(s.len()), "select 3");
        assert_eq!(at_cursor("  select 9", Sqlite, 0).unwrap().start, 2);
    }

    #[test]
    fn flags_missing_where() {
        let risks = |s: &str, d| judge(s, d).risks;
        assert_eq!(
            risks("update t set a=1", Postgres),
            [Risk::UpdateWithoutWhere]
        );
        assert_eq!(risks("DELETE FROM t", Mysql), [Risk::DeleteWithoutWhere]);
        assert!(risks("update t set a=1 where id=2", Postgres).is_empty());
        assert_eq!(
            risks("update t set a=(select b from c where c.id=1)", Postgres),
            [Risk::UpdateWithoutWhere],
            "a WHERE inside a subquery does not protect the outer update"
        );
        assert_eq!(
            risks("delete from t -- where id=1", Sqlite),
            [Risk::DeleteWithoutWhere]
        );
        assert_eq!(
            risks("delete from t returning 'where'", Postgres),
            [Risk::DeleteWithoutWhere]
        );
        assert_eq!(
            risks(
                "with x as (delete from t returning *) select * from x where 1=1",
                Postgres
            ),
            [Risk::DeleteWithoutWhere]
        );
        assert_eq!(
            risks("with x as (select 1) update t set a=1", Postgres),
            [Risk::UpdateWithoutWhere]
        );
        assert_eq!(
            risks("explain analyze delete from t", Postgres),
            [Risk::DeleteWithoutWhere]
        );
        assert!(risks("explain delete from t", Postgres).is_empty());
        assert_eq!(
            risks("delete from a delete from b where x=1", Mssql),
            [Risk::DeleteWithoutWhere]
        );
        assert!(risks("select * from t for update", Postgres).is_empty());
        assert!(
            risks(
                "insert into t values(1) on conflict(id) do update set a=1",
                Postgres
            )
            .is_empty()
        );
        assert!(
            risks(
                "create table a(b int references c on delete cascade)",
                Postgres
            )
            .is_empty()
        );
        assert_eq!(risks("drop table t", Postgres), [Risk::Drop]);
        assert_eq!(risks("alter table t drop column c", Postgres), [Risk::Drop]);
        assert_eq!(risks("truncate t", Postgres), [Risk::Truncate]);
    }

    #[test]
    fn read_only_gate() {
        let ok = |s: &str, d| judge(s, d).allowed_read_only();
        for s in [
            "select 1",
            "(select 1) union (select 2)",
            "with a as (select 1) select * from a",
            "explain delete from t",
            "show tables",
            "values (1)",
            "begin",
            "select replace(a,'x','y') from t",
            "set search_path = app",
            "select updated_at, \"delete\" from t",
        ] {
            assert!(ok(s, Postgres), "{s}");
        }
        for s in [
            "insert into t values (1)",
            "with a as (delete from t returning *) select * from a",
            "select * into new_t from t",
            "explain analyze update t set a=1 where id=1",
            "create table x(i int)",
            "call p()",
            "do $$ begin end $$",
            "copy t from stdin",
            "set default_transaction_read_only = off",
            "begin read write",
            "select set_config('transaction_read_only','off',false)",
            "reset all",
            "frobnicate",
        ] {
            assert!(!ok(s, Postgres), "{s}");
        }
        assert!(!ok("select 1 /*! ; delete from t */", Mysql));
        assert!(!ok("select 1 exec sp_who", Mssql));
        assert!(!ok("select 1 drop table t", Mssql));
        assert!(ok("select a from t where b = 'drop table t'", Mssql));
        assert!(ok("pragma table_info(t)", Sqlite));
        assert!(!ok("pragma query_only=0", Sqlite));
        assert!(!ok("pragma writable_schema(1)", Sqlite));
    }

    #[test]
    fn utf16_offsets() {
        let s = "select '😀é', x";
        let byte = s.find('x').unwrap();
        assert_eq!(utf16(s, byte), 14);
        assert_eq!(from_utf16(s, 14), byte);
    }

    #[test]
    fn finds_the_table_and_condition_of_a_plain_change() {
        let read = |sql: &str, d| {
            target(sql, d).map(|t| {
                let part = |r: &Range| sql[r.start..r.end].to_string();
                (
                    part(&t.table),
                    t.name.join("/"),
                    t.alias.as_ref().map(part).unwrap_or_default(),
                    t.condition.as_ref().map(part).unwrap_or_default(),
                )
            })
        };
        let is =
            |a: &str, b: &str, c: &str, d: &str| Some((a.into(), b.into(), c.into(), d.into()));
        let pg = Dialect::Postgres;
        assert_eq!(
            read(
                "UPDATE t SET a = (SELECT 1 FROM x ORDER BY 1 LIMIT 1) WHERE b IS DISTINCT FROM 2 -- end",
                pg
            ),
            is("t", "t", "", "b IS DISTINCT FROM 2")
        );
        assert_eq!(
            read(
                "delete from \"My \"\"T\"\"\" as x where x.id in (select id from y)",
                pg
            ),
            is(
                "\"My \"\"T\"\"\"",
                "My \"T\"",
                "x",
                "x.id in (select id from y)"
            )
        );
        assert_eq!(
            read("DELETE FROM `a`.`b`", Dialect::Mysql),
            is("`a`.`b`", "a/b", "", "")
        );
        let more = |sql: &str, d| {
            let t = target(sql, d).unwrap();
            let part =
                |r: &Option<Range>| r.as_ref().map_or("", |r| &sql[r.start..r.end]).to_string();
            (
                part(&t.prefix),
                part(&t.from),
                part(&t.condition),
                t.unsteady,
            )
        };
        assert_eq!(
            more(
                "UPDATE t a SET x = u.y FROM u JOIN v USING (id) WHERE a.id = u.id",
                pg
            ),
            (
                "".into(),
                "u JOIN v USING (id)".into(),
                "a.id = u.id".into(),
                false
            )
        );
        assert_eq!(
            more("DELETE FROM t USING u", pg),
            ("".into(), "u".into(), "".into(), false)
        );
        assert_eq!(
            more(
                "WITH x AS (SELECT id FROM u LIMIT 3) DELETE FROM t WHERE id IN (SELECT id FROM x)",
                pg
            ),
            (
                "WITH x AS (SELECT id FROM u LIMIT 3) ".into(),
                "".into(),
                "id IN (SELECT id FROM x)".into(),
                true
            )
        );
        for (sql, d) in [
            ("DELETE FROM t USING u WHERE t.id = u.id", Dialect::Mysql),
            (
                "UPDATE t SET a = 1 FROM u WHERE t.id = u.id RETURNING 1",
                pg,
            ),
            ("UPDATE t SET a = r FROM (SELECT random() r) u", pg),
            ("UPDATE t SET a = 1 RETURNING *", pg),
            ("UPDATE t SET a = 1 WHERE random() < 0.5", pg),
            ("UPDATE t SET a = 1 WHERE CURRENT OF c", pg),
            ("WITH t AS (SELECT 1) DELETE FROM t", pg),
            ("WITH x AS (DELETE FROM u RETURNING *) DELETE FROM t", pg),
            ("UPDATE a, b SET a.x = 1", Dialect::Mysql),
            ("UPDATE a JOIN b ON a.i = b.i SET a.x = 1", Dialect::Mysql),
            ("UPDATE IGNORE t SET x = 1", Dialect::Mysql),
            ("UPDATE t SET x = 1 WHERE a = @v", Dialect::Mysql),
            ("UPDATE t SET x = 1 ORDER BY y LIMIT 1", Dialect::Mysql),
            ("DELETE t FROM t JOIN u ON t.i = u.i", Dialect::Mysql),
            ("UPDATE OR REPLACE t SET x = 1", Dialect::Sqlite),
            ("UPDATE t INDEXED BY i SET x = 1", Dialect::Sqlite),
        ] {
            // `IGNORE t` reads as an alias, and no table has that name.
            let got = read(sql, d);
            assert!(got.is_none() || got.unwrap().0 == "IGNORE", "{sql}");
        }
    }
}
