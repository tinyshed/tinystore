//! A row type of each table, printed in the language a program is written
//! in, as that language's formatter leaves it. The same migrations print the
//! same text, so that a diff shows what a migration changed.

mod go;
mod names;
mod python;
mod rust;
mod typescript;

use std::collections::BTreeSet;
use std::path::Path;

use tinystore::sql::migrated::{Note, Table, TableColumn};

use super::source::Language;
pub(super) use names::pascal;

/// What is printed, and what it is called.
pub(super) struct Asked<'a> {
    pub(super) tables: &'a [Table],
    /// The database's name in a type's letters, `App`.
    pub(super) database: String,
    /// Where the types a `-- json: Settings` names are imported from.
    pub(super) import: Option<&'a str>,
    /// The file it is written to, whose folder names a Go package.
    pub(super) out: Option<&'a Path>,
}

/// A table under the name of its type.
struct Typed<'a> {
    table: &'a Table,
    name: String,
}

/// The source that holds a row type of each of `asked`'s tables.
pub(super) fn print(language: Language, asked: &Asked<'_>) -> Result<String, String> {
    let taken = match language {
        Language::TypeScript => typescript::TAKEN,
        Language::Python => python::TAKEN,
        Language::Go => go::TAKEN,
        Language::Rust => rust::TAKEN,
    };
    let held = held(asked.tables);
    if let Some(name) = held.iter().next()
        && asked.import.is_none()
        && language != Language::Go
    {
        return Err(format!("a comment beside a column says json: {name}, and --import says where {name} is"));
    }
    let mut used: BTreeSet<String> = taken.iter().map(|name| (*name).to_owned()).collect();
    used.extend(held.iter().cloned());
    if language == Language::TypeScript {
        used.insert(asked.database.clone());
    }
    let typed: Vec<Typed<'_>> =
        asked.tables.iter().map(|table| Typed { table, name: names::free(pascal(&table.name), &mut used) }).collect();
    Ok(match language {
        Language::TypeScript => typescript::print(asked, &typed, &held),
        Language::Python => python::print(asked, &typed, &held),
        Language::Go => go::print(asked, &typed),
        Language::Rust => rust::print(asked, &typed, &held),
    })
}

/// The types the notes name, as `-- json: Settings` does.
fn held(tables: &[Table]) -> BTreeSet<String> {
    let columns = tables.iter().flat_map(|table| &table.columns);
    let named = columns.filter_map(|column| match &column.note {
        Some(Note::Json(Some(name))) => Some(name.clone()),
        _ => None,
    });
    named.collect()
}

/// Whether any column of `typed` is as `is` says: what an import is for.
fn any(typed: &[Typed<'_>], is: impl Fn(&TableColumn) -> bool) -> bool {
    typed.iter().flat_map(|typed| &typed.table.columns).any(is)
}

/// What a type's comment says it is a row of.
fn row_of(table: &Table) -> String {
    format!(
        "A row of {} `{}`",
        if table.view { "the view" } else { "the table" },
        table.name.replace(['\n', '\r'], " ")
    )
}

#[cfg(test)]
#[path = "print_tests.rs"]
mod tests;
