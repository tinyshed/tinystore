//! The SQL a program's source holds: each statement given to a database as
//! text, and the type its rows read into where the source says it beside
//! the call. What it cannot read for sure, a text put together as the program
//! runs or a type it does not find, it says nothing of: a statement is
//! counted as built at run time, and a type is not compared.

mod files;
mod go;
mod lex;
mod python;
mod rust;
mod typescript;

use std::path::{Path, PathBuf};

use lex::{Kind, Token};

pub(super) use files::{Files, under};
pub(super) use go::snake;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Language {
    TypeScript,
    Python,
    Go,
    Rust,
}

impl Language {
    /// The language a file is written in, by its extension.
    pub(super) fn of(path: &Path) -> Option<Language> {
        match path.extension()?.to_str()? {
            "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs" => Some(Language::TypeScript),
            "py" => Some(Language::Python),
            "go" => Some(Language::Go),
            "rs" => Some(Language::Rust),
            _ => None,
        }
    }
}

/// What a source holds of SQL.
#[derive(Debug, Default)]
pub(super) struct Found {
    pub(super) statements: Vec<Statement>,
    /// The calls whose text is put together as the program runs.
    pub(super) built: usize,
}

#[derive(Debug)]
pub(super) struct Statement {
    pub(super) line: usize,
    pub(super) text: String,
    /// It holds what may be a value or a piece of SQL: a text SQLite does
    /// not read may be the program's own doing, and is no finding.
    pub(super) unsure: bool,
    pub(super) reads: Reads,
}

/// What a statement's rows read into.
#[derive(Clone, Debug)]
pub(super) enum Reads {
    /// The source does not say, or not where this finds it.
    Unsaid,
    /// A type whose fields are columns by their names.
    Row(Vec<Field>),
    /// One value, a scalar's.
    Value(Field),
    /// A tuple, whose places are columns in their order.
    Places(Vec<Field>),
}

/// A field of a row's type.
#[derive(Clone, Debug)]
pub(super) struct Field {
    /// The column it reads.
    pub(super) column: String,
    /// As the source writes it: `width: number`.
    pub(super) written: String,
    pub(super) file: PathBuf,
    pub(super) line: usize,
    /// Its type takes no null, for sure.
    pub(super) refuses_null: bool,
    /// Its type takes no text, for sure: nor does the SDK read the text into
    /// it, as Python's, Go's and Rust's read JSON into a list or a struct.
    pub(super) refuses_text: bool,
    /// The row may come without it.
    pub(super) optional: bool,
}

/// The statements of the source at `path`.
pub(super) fn statements(files: &mut Files, path: &Path) -> Found {
    match Language::of(path) {
        Some(Language::TypeScript) => typescript::statements(files, path),
        Some(Language::Python) => python::statements(files, path),
        Some(Language::Go) => go::statements(files, path),
        Some(Language::Rust) => rust::statements(files, path),
        None => Found::default(),
    }
}

/// The calls that take a statement, in every language: Go's begin with a
/// capital.
const CALLS: [&str; 10] =
    ["all", "one", "scalar", "each", "exec", "live", "columns", "describe", "statement", "explain"];

/// The words a statement begins with that reads or writes rows, or makes
/// what others read.
const BEGINS: [&str; 10] =
    ["select", "with", "values", "insert", "replace", "update", "delete", "create", "drop", "alter"];

/// Whether `text` is a statement, and no command line or sentence another
/// library's `exec` was given.
fn is_sql(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().filter(|word| !word.starts_with("--")).take(3).collect();
    let Some(first) = words.first() else { return false };
    BEGINS.iter().any(|begins| first.eq_ignore_ascii_case(begins)) && words.len() > 1
}

/// A call's text as it is read: the SQL, and whether all of it is sure.
#[derive(Debug, Default)]
struct Sql {
    text: String,
    unsure: bool,
}

impl Sql {
    fn doubted(self, doubt: bool) -> Sql {
        Sql { unsure: self.unsure || doubt, ..self }
    }
}

impl Found {
    /// Takes the statement a call was given in `token`; one that is not read,
    /// `None`, is built as the program runs.
    fn take(&mut self, token: &Token, sql: Option<Sql>, reads: impl FnOnce() -> Reads) {
        let Some(Sql { text, unsure }) = sql else {
            self.built += 1;
            return;
        };
        if !is_sql(&text) {
            return;
        }
        let before = text.len() - text.trim_start().len();
        let line = token.line + text[..before].matches('\n').count();
        self.statements.push(Statement { line, text, unsure, reads: reads() });
    }
}

/// Whether the call at `at` is made on what a program calls its database, or
/// a transaction of it: `db.all`, `appDb.exec`, `tx.one`. Another library's
/// `exec` may take text that begins as SQL does.
fn on_a_database(tokens: &[Token], at: usize) -> bool {
    let Some(receiver) = at.checked_sub(2).map(|before| tokens[before].text.to_ascii_lowercase()) else { return false };
    ["db", "tx", "database", "reader"].iter().any(|name| receiver.ends_with(name))
}

/// The place after the bracket that closes the one at `open`.
fn after_brackets(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        if token.kind == Kind::Mark {
            match token.text.as_str() {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth -= 1,
                _ => {}
            }
        }
        if depth == 0 {
            return Some(at + 1);
        }
    }
    None
}

/// `tokens` cut at each `mark` that stands in no bracket, a generic's
/// `<…>` counted as one.
fn split_at<'t>(tokens: &'t [Token], mark: &str) -> Vec<&'t [Token]> {
    let mut parts = Vec::new();
    let (mut depth, mut from) = (0, 0);
    for (at, token) in tokens.iter().enumerate() {
        if depth == 0 && token.is(mark) {
            parts.push(&tokens[from..at]);
            from = at + 1;
        }
        if token.kind == Kind::Mark {
            match token.text.as_str() {
                "(" | "[" | "{" | "<" => depth += 1,
                ")" | "]" | "}" | ">" => depth -= 1,
                _ => {}
            }
        }
    }
    parts.push(&tokens[from..]);
    parts
}

/// The place after the `>` that closes the `<` at `open`.
fn after_generic(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        depth += i32::from(token.is("<")) - i32::from(token.is(">"));
        if depth == 0 {
            return Some(at + 1);
        }
        // what opens no type: a comparison
        if token.is(";") && !tokens[open..at].iter().any(|before| before.is("{")) {
            return None;
        }
    }
    None
}

/// `tokens` as the source spaces them, on one line, for a finding:
/// `width: number`.
fn written(tokens: &[Token]) -> String {
    let mut text = String::new();
    let mut ended = None;
    for token in tokens {
        if ended.is_some_and(|ended| token.at > ended) {
            text.push(' ');
        }
        match token.said() {
            Some(said) => text.push_str(&format!("{said:?}")),
            None => text.push_str(&token.text),
        }
        ended = Some(token.at + token.length);
    }
    text
}

/// The string constant `name` is given in `tokens`, `const NOTES = '…'` or
/// Python's `NOTES = "…"`, when it is given one text and no other.
fn constant<'t>(tokens: &'t [Token], name: &str) -> Option<&'t Token> {
    let mut given = tokens
        .windows(3)
        .filter(|three| three[0].is(name) && (three[1].is("=") || three[1].is(":=")) && three[2].kind == Kind::Text);
    let only = given.next()?;
    let assigned = |two: &&[Token]| two[0].is(name) && (two[1].is("=") || two[1].is(":="));
    let once = given.next().is_none() && tokens.windows(2).filter(assigned).count() == 1;
    once.then(|| &only[2])
}

/// The texts of a source that make a table, for a check of the repository
/// against itself.
#[cfg(test)]
pub(super) fn made_in(files: &mut Files, path: &Path) -> Vec<String> {
    let Some(tokens) = files.tokens(path) else { return Vec::new() };
    let said = tokens.iter().filter_map(Token::said);
    let makes = |text: &String| ["create table", "alter table"].iter().any(|verb| text.to_lowercase().contains(verb));
    said.filter(makes).collect()
}

#[cfg(test)]
#[path = "lex_tests.rs"]
mod lex_tests;
