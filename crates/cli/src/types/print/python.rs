//! Python: a dataclass a table, or a TypedDict where a column's name is no
//! name of Python's.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use tinystore::sql::migrated::{Holds, Note, TableColumn};

use super::names::is_plain;
use super::{Asked, Typed, any, row_of};

pub(super) const TAKEN: &[&str] = &["Any", "TypedDict", "None", "True", "False"];

const HEAD: &str =
    "\"\"\"Written by `tinystore types` from the migrations: change those and run it again, never this file.\"\"\"\n";

const KEYWORDS: [&str; 35] = [
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
    "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal",
    "not", "or", "pass", "raise", "return", "try", "while", "with", "yield",
];

pub(super) fn print(asked: &Asked<'_>, typed: &[Typed<'_>], held: &BTreeSet<String>) -> String {
    let mut imports = Vec::new();
    if typed.iter().any(is_a_dataclass) {
        imports.push("from dataclasses import dataclass".to_owned());
    }
    if any(typed, |column| column.note == Some(Note::Time)) {
        imports.push("from datetime import datetime".to_owned());
    }
    let of_any = any(typed, |column| type_of(column) == "Any");
    let typing: Vec<&str> = [("Any", of_any), ("TypedDict", !typed.iter().all(is_a_dataclass))]
        .into_iter()
        .filter_map(|(name, used)| used.then_some(name))
        .collect();
    if !typing.is_empty() {
        imports.push(format!("from typing import {}", typing.join(", ")));
    }
    let mut out = HEAD.to_owned();
    if !imports.is_empty() {
        let _ = write!(out, "\n{}\n", imports.join("\n"));
    }
    if let Some(module) = asked.import.filter(|_| !held.is_empty()) {
        let _ = write!(out, "\n{}\n", import(held, module));
    }
    for typed in typed {
        out.push_str("\n\n");
        if is_a_dataclass(typed) { dataclass(&mut out, typed) } else { typed_dict(&mut out, typed) }
    }
    out
}

fn import(held: &BTreeSet<String>, module: &str) -> String {
    let names: Vec<&str> = held.iter().map(String::as_str).collect();
    let line = format!("from {module} import {}", names.join(", "));
    if line.len() <= 88 {
        return line;
    }
    format!("from {module} import (\n    {},\n)", names.join(",\n    "))
}

fn is_a_dataclass(typed: &Typed<'_>) -> bool {
    let named = |column: &TableColumn| is_plain(&column.name) && !KEYWORDS.contains(&column.name.as_str());
    typed.table.columns.iter().all(named)
}

fn dataclass(out: &mut String, typed: &Typed<'_>) {
    let _ = write!(out, "@dataclass\nclass {}:\n    \"\"\"{}.\"\"\"\n\n", typed.name, said(typed));
    for column in &typed.table.columns {
        let _ = writeln!(out, "    {}: {}", column.name, type_of(column));
    }
}

/// A TypedDict made by a call, which takes any text for a field's name.
fn typed_dict(out: &mut String, typed: &Typed<'_>) {
    let _ = write!(out, "{} = TypedDict(\n    \"{}\",\n    {{\n", typed.name, typed.name);
    for column in &typed.table.columns {
        let name = column.name.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
        let _ = writeln!(out, "        \"{name}\": {},", type_of(column));
    }
    let _ = write!(out, "    }},\n)\n\"\"\"{}.\"\"\"\n", said(typed));
}

fn said(typed: &Typed<'_>) -> String {
    row_of(typed.table).replace('`', "``").replace('\\', "\\\\").replace('"', "'")
}

fn type_of(column: &TableColumn) -> String {
    let plain = match (&column.note, column.holds) {
        (Some(Note::Bool), _) => "bool",
        (Some(Note::Time), _) => "datetime",
        (Some(Note::Json(Some(name))), _) => name,
        (Some(Note::Json(None)), _) | (None, Holds::Any) => return "Any".to_owned(),
        (None, Holds::Integer) => "int",
        (None, Holds::Real) => "float",
        (None, Holds::Text) => "str",
        (None, Holds::Blob) => "bytes",
        (None, Holds::Numeric) => "int | float | str",
    };
    if column.nullable() { format!("{plain} | None") } else { plain.to_owned() }
}
