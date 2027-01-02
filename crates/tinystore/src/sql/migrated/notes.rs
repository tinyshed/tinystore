//! What a comment beside a column says its values are, where SQLite's types
//! have no word for it:
//!
//! ```sql
//! create table files (
//!     id         integer primary key,
//!     settings   text not null,       -- json: Settings
//!     hidden     integer not null,    -- bool
//!     created_at integer not null     -- time
//! );
//! alter table files add column tags text; -- json
//! ```
//!
//! A note is a whole comment on the line its column's definition ends on, so
//! that prose beside a column, `-- time of the last edit`, says nothing.

use super::super::tokens::{Kind, Token, tokens};

/// What a column's values are to a program, beyond how SQLite keeps them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// `-- bool`: 0 or 1.
    Bool,
    /// `-- time`: unix milliseconds.
    Time,
    /// `-- json` or `-- json: Settings`: JSON text, and the name of the type
    /// it holds where the comment gives one.
    Json(Option<String>),
}

/// The notes of a schema's columns: each its table, its column and what the
/// comment says.
#[derive(Debug, Default)]
pub(super) struct Notes {
    pub(super) said: Vec<(String, String, Note)>,
    /// Comments that begin as a note and say none, as `-- json: a list of
    /// tags`: a table, a column and the comment.
    pub(super) unread: Vec<(String, String, String)>,
}

impl Notes {
    /// Takes the notes beside the columns of `create`, a statement that
    /// makes `table`.
    pub(super) fn take_created(&mut self, table: &str, create: &str) {
        for (column, comment) in beside_columns(create) {
            self.take(table, &column, comment);
        }
    }

    /// Takes the notes beside the columns a migration adds to a table that
    /// is there, and follows the tables and columns it renames and drops.
    /// SQLite keeps a table's own statement with its comments, and drops the
    /// one that ends an `alter table`.
    pub(super) fn follow(&mut self, migration: &str) {
        let all = tokens(migration);
        for (at, statement) in statements(&all) {
            let Some(change) = Change::of(statement) else { continue };
            self.apply(&change);
            if let Change::Adds { table, column } = &change
                && let Some(comment) = comment_beside(migration, &all, at)
            {
                self.take(table, column, comment);
            }
        }
    }

    pub(super) fn find(&self, table: &str, column: &str) -> Option<&Note> {
        // the newest, a column dropped and added again among them
        self.said.iter().rev().find(|(t, c, _)| same(t, table) && same(c, column)).map(|(_, _, note)| note)
    }

    fn take(&mut self, table: &str, column: &str, comment: &str) {
        match read(comment) {
            Read::Note(note) => self.said.push((table.to_owned(), column.to_owned(), note)),
            Read::Unclear => self.unread.push((table.to_owned(), column.to_owned(), comment.to_owned())),
            Read::Prose => {}
        }
    }

    fn apply(&mut self, change: &Change) {
        match change {
            Change::Adds { .. } => {}
            Change::DropsTable { table } => {
                self.said.retain(|(t, _, _)| !same(t, table));
                self.unread.retain(|(t, _, _)| !same(t, table));
            }
            Change::DropsColumn { table, column } => {
                self.said.retain(|(t, c, _)| !(same(t, table) && same(c, column)));
                self.unread.retain(|(t, c, _)| !(same(t, table) && same(c, column)));
            }
            Change::RenamesTable { table, to } => {
                let tables = self.said.iter_mut().map(|(t, _, _)| t).chain(self.unread.iter_mut().map(|(t, _, _)| t));
                tables.filter(|t| same(t, table)).for_each(|t| t.clone_from(to));
            }
            Change::RenamesColumn { table, column, to } => {
                let noted = self.said.iter_mut().map(|(t, c, _)| (t, c));
                let named = noted.chain(self.unread.iter_mut().map(|(t, c, _)| (t, c)));
                named.filter(|(t, c)| same(t, table) && same(c, column)).for_each(|(_, c)| c.clone_from(to));
            }
        }
    }
}

/// Whether two names are one to SQLite, which folds ASCII alone.
fn same(one: &str, other: &str) -> bool {
    one.eq_ignore_ascii_case(other)
}

enum Read {
    Note(Note),
    /// It begins as `json` does and names no type.
    Unclear,
    Prose,
}

fn read(comment: &str) -> Read {
    let inner = comment.strip_prefix("/*").map(|block| block.strip_suffix("*/").unwrap_or(block));
    let said = inner.unwrap_or_else(|| comment.trim_start_matches('-')).trim();
    match said {
        "bool" => return Read::Note(Note::Bool),
        "time" => return Read::Note(Note::Time),
        "json" => return Read::Note(Note::Json(None)),
        _ => {}
    }
    let Some(named) = said.strip_prefix("json:") else { return Read::Prose };
    let named = named.trim();
    let starts = named.starts_with(|first: char| first.is_ascii_alphabetic());
    if starts && named.chars().all(|each| each.is_ascii_alphanumeric() || each == '_') {
        return Read::Note(Note::Json(Some(named.to_owned())));
    }
    Read::Unclear
}

/// What a statement of a migration does to the columns there are.
enum Change {
    Adds { table: String, column: String },
    RenamesTable { table: String, to: String },
    RenamesColumn { table: String, column: String, to: String },
    DropsColumn { table: String, column: String },
    DropsTable { table: String },
}

impl Change {
    fn of(statement: &[Token<'_>]) -> Option<Change> {
        let words: Vec<&Token<'_>> = statement.iter().filter(|token| token.kind != Kind::Comment).collect();
        let (first, rest) = words.split_first()?;
        let (second, rest) = rest.split_first()?;
        if !second.is("table") {
            return None;
        }
        if first.is("drop") {
            let rest = if rest.first().is_some_and(|word| word.is("if")) { rest.get(2..)? } else { rest };
            return Some(Change::DropsTable { table: named(rest)?.0 });
        }
        if !first.is("alter") {
            return None;
        }
        let (table, rest) = named(rest)?;
        Change::of_an_alter(table, rest)
    }

    /// What follows `alter table files`.
    fn of_an_alter(table: String, rest: &[&Token<'_>]) -> Option<Change> {
        let (verb, rest) = rest.split_first()?;
        let name = |at: usize| rest.get(at).and_then(|token| token.name()).map(|name| name.into_owned());
        // `column` may be left out, and may be a column's own name in quotes
        let column = usize::from(rest.first().is_some_and(|word| word.is("column")));
        if verb.is("add") {
            return Some(Change::Adds { table, column: name(column)? });
        }
        if verb.is("drop") {
            return Some(Change::DropsColumn { table, column: name(column)? });
        }
        if !verb.is("rename") {
            return None;
        }
        if rest.first()?.is("to") {
            return Some(Change::RenamesTable { table, to: name(1)? });
        }
        Some(Change::RenamesColumn { table, column: name(column)?, to: name(column + 2)? })
    }
}

/// The table `words` begin with, its schema passed by, and what follows it.
fn named<'t, 'a>(words: &'t [&'t Token<'a>]) -> Option<(String, &'t [&'t Token<'a>])> {
    let qualified = words.get(1).is_some_and(|mark| mark.is("."));
    let at = if qualified { 2 } else { 0 };
    Some((words.get(at)?.name()?.into_owned(), &words[at + 1..]))
}

/// A migration's statements, each with the place of its last token, the `;`
/// that ends it. A trigger's body comes apart too, and none of its
/// statements changes a table's columns.
fn statements<'t, 'a>(all: &'t [Token<'a>]) -> Vec<(usize, &'t [Token<'a>])> {
    let mut found = Vec::new();
    let mut from = 0;
    for (at, token) in all.iter().enumerate() {
        if token.is(";") {
            found.push((at, &all[from..at]));
            from = at + 1;
        }
    }
    if from < all.len() {
        found.push((all.len() - 1, &all[from..]));
    }
    found
}

/// The comment on the line the statement that ends at `last` ends on.
fn comment_beside<'a>(text: &str, all: &[Token<'a>], last: usize) -> Option<&'a str> {
    let within = all[..=last].iter().rposition(|token| token.kind != Kind::Comment && !token.is(";"))?;
    let after = all[within + 1..].iter().take_while(|token| token.kind == Kind::Comment || token.is(";"));
    let on_its_line = after.take_while(|token| !text[all[within].ends()..token.at].contains('\n'));
    on_its_line.filter(|token| token.kind == Kind::Comment).map(|token| token.text).next()
}

/// Each comment of a `create table` that stands on the line a column's
/// definition ends on, with the column.
fn beside_columns(create: &str) -> Vec<(String, &str)> {
    let all = tokens(create);
    let mut found = Vec::new();
    let mut depth = 0;
    let mut column: Option<String> = None;
    // where the last token of a definition ends, its comma with it
    let mut ends = 0;
    let mut begins = false;
    for token in &all {
        if token.kind == Kind::Comment {
            let beside = !create[ends..token.at].contains('\n');
            found.extend(column.as_ref().filter(|_| beside).map(|column| (column.clone(), token.text)));
            continue;
        }
        if begins && depth == 1 && !token.is(")") {
            column = column_begun(token);
            begins = false;
        }
        match token.text {
            "(" => depth += 1,
            ")" => depth -= 1,
            _ => {}
        }
        begins |= depth == 1 && token.is_any(&[",", "("]);
        ends = token.ends();
    }
    found
}

/// The column a definition begins with its first token; none for a
/// constraint of the table.
fn column_begun(first: &Token<'_>) -> Option<String> {
    let constraint = first.is_any(&["constraint", "primary", "unique", "check", "foreign"]);
    if constraint { None } else { first.name().map(|name| name.into_owned()) }
}
