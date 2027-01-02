//! TypeScript: an interface a table, and the interface of them all that
//! `store.database<App>` takes.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use tinystore::sql::migrated::{Holds, Note, TableColumn};

use super::names::is_plain;
use super::{Asked, Typed, row_of};

/// The names the file uses for what is not its own.
pub(super) const TAKEN: &[&str] = &["Date", "Uint8Array"];

const HEAD: &str =
    "// Written by `tinystore types` from the migrations: change those and run it again, never this file.\n";

pub(super) fn print(asked: &Asked<'_>, typed: &[Typed<'_>], held: &BTreeSet<String>) -> String {
    let mut out = HEAD.to_owned();
    if let Some(module) = asked.import.filter(|_| !held.is_empty()) {
        let _ = write!(out, "\n{}\n", import(held, module));
    }
    for typed in typed {
        let noted = noted(typed);
        let reads = if noted.is_empty() {
            String::new()
        } else {
            format!(", as its handle reads it with `types: {}`", types_name(typed))
        };
        let _ = write!(out, "\n/** {}{reads}. */\nexport interface {} {{\n", comment(&row_of(typed.table)), typed.name);
        for column in &typed.table.columns {
            let _ = writeln!(out, "\t{}: {}", key(&column.name), type_of(column));
        }
        out.push_str("}\n");
        if !noted.is_empty() {
            let _ = write!(out, "\nexport const {} = {{\n", types_name(typed));
            for (column, word) in noted {
                let _ = writeln!(out, "\t{}: '{word}',", key(&column.name));
            }
            out.push_str("} as const\n");
        }
    }
    let database = &asked.database;
    let _ = write!(
        out,
        "\n/** The tables of the database, for `store.database<{database}>(…)`. */\nexport interface {database} {{\n"
    );
    for typed in typed {
        let types =
            if noted(typed).is_empty() { String::new() } else { format!("; types: typeof {}", types_name(typed)) };
        let _ = writeln!(out, "\t{}: {{ row: {}{types} }}", key(&typed.table.name), typed.name);
    }
    out.push_str("}\n");
    out
}

fn import(held: &BTreeSet<String>, module: &str) -> String {
    let names: Vec<&str> = held.iter().map(String::as_str).collect();
    let line = format!("import type {{ {} }} from {}", names.join(", "), quoted(module));
    if line.len() <= 100 {
        return line;
    }
    format!("import type {{\n\t{},\n}} from {}", names.join(",\n\t"), quoted(module))
}

/// The columns a handle reads otherwise than SQLite keeps them, each with the
/// word its `types` takes.
fn noted<'a>(typed: &'a Typed<'_>) -> Vec<(&'a TableColumn, &'static str)> {
    let noted = typed.table.columns.iter().filter_map(|column| {
        let word = match column.note.as_ref()? {
            Note::Bool => "bool",
            Note::Time => "time",
            Note::Json(_) => "json",
        };
        Some((column, word))
    });
    noted.collect()
}

/// `files` is `filesTypes`, beside its `Files`.
fn types_name(typed: &Typed<'_>) -> String {
    let mut letters = typed.name.chars();
    let first: String = letters.next().into_iter().flat_map(char::to_lowercase).collect();
    format!("{first}{}Types", letters.as_str())
}

fn type_of(column: &TableColumn) -> String {
    let plain = match (&column.note, column.holds) {
        (Some(Note::Bool), _) => "boolean",
        (Some(Note::Time), _) => "Date",
        (Some(Note::Json(Some(name))), _) => name,
        // null is one of what it may be
        (Some(Note::Json(None)), _) | (None, Holds::Any) => return "unknown".to_owned(),
        (None, Holds::Integer | Holds::Real) => "number",
        (None, Holds::Text) => "string",
        (None, Holds::Blob) => "Uint8Array",
        (None, Holds::Numeric) => "number | string",
    };
    if column.nullable() { format!("{plain} | null") } else { plain.to_owned() }
}

/// A property's name, in quotes where it is no plain one.
fn key(name: &str) -> String {
    if is_plain(name) { name.to_owned() } else { quoted(name) }
}

fn quoted(text: &str) -> String {
    let escaped = text.replace('\\', "\\\\").replace('\'', "\\'").replace('\n', "\\n").replace('\r', "\\r");
    format!("'{escaped}'")
}

/// A text inside a comment, which it cannot end.
fn comment(text: &str) -> String {
    text.replace("*/", "* /")
}
