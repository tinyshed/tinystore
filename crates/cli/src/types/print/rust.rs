//! Rust: a struct a table, which serde reads and writes.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use tinystore::sql::migrated::{Holds, Note, TableColumn};

use super::names::{self, snake};
use super::{Asked, Typed, any, row_of};

pub(super) const TAKEN: &[&str] = &[
    "Box",
    "Clone",
    "Debug",
    "Deserialize",
    "None",
    "Option",
    "Self",
    "Serialize",
    "Some",
    "String",
    "SystemTime",
    "Vec",
];

const HEAD: &str =
    "// Written by `tinystore types` from the migrations: change those and run it again, never this file.\n";

/// The words that stand as a field's name only after `r#`.
const KEYWORDS: [&str; 46] = [
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "do", "dyn", "else", "enum",
    "extern", "false", "final", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "macro", "match", "mod", "move",
    "mut", "override", "priv", "pub", "ref", "return", "static", "struct", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "where", "while",
];
/// The words no `r#` makes a name.
const NO_NAMES: [&str; 5] = ["_", "crate", "self", "super", "virtual"];

pub(super) fn print(asked: &Asked<'_>, typed: &[Typed<'_>], held: &BTreeSet<String>) -> String {
    let mut out = HEAD.to_owned();
    if any(typed, |column| column.note == Some(Note::Time)) {
        out.push_str("\nuse std::time::SystemTime;\n");
    }
    out.push_str("\nuse serde::{Deserialize, Serialize};\n");
    if let Some(module) = asked.import.filter(|_| !held.is_empty()) {
        let _ = write!(out, "\n{}\n", import(held, module));
    }
    for typed in typed {
        let _ = write!(
            out,
            "\n/// {}.\n#[derive(Clone, Debug, Deserialize, Serialize)]\npub struct {} {{\n",
            row_of(typed.table),
            typed.name
        );
        let mut used = BTreeSet::new();
        for column in &typed.table.columns {
            let (renamed, name) = field(&column.name, &mut used);
            if renamed {
                let _ = writeln!(out, "    #[serde(rename = {:?})]", column.name);
            }
            let _ = writeln!(out, "    pub {name}: {},", type_of(column));
        }
        out.push_str("}\n");
    }
    out
}

/// The names of a module, as rustfmt fills its lines of 100 with them.
fn import(held: &BTreeSet<String>, module: &str) -> String {
    let names: Vec<&str> = held.iter().map(String::as_str).collect();
    if let [name] = names[..] {
        return format!("use {module}::{name};");
    }
    let line = format!("use {module}::{{{}}};", names.join(", "));
    if line.len() <= 100 {
        return line;
    }
    let mut lines = vec![String::new()];
    for name in names {
        let last = lines.last_mut().expect("one line at least");
        if !last.is_empty() && last.len() + name.len() + 2 > 96 {
            lines.push(format!("{name},"));
        } else {
            let space = if last.is_empty() { "" } else { " " };
            *last = format!("{last}{space}{name},");
        }
    }
    format!("use {module}::{{\n    {}\n}};", lines.join("\n    "))
}

/// The field a column is, and whether serde must be told the column's name.
fn field(column: &str, used: &mut BTreeSet<String>) -> (bool, String) {
    let plain = snake(column);
    let plain = if NO_NAMES.contains(&plain.as_str()) || plain.is_empty() { format!("{plain}_") } else { plain };
    let name = if used.contains(&plain) { names::free(format!("{plain}_"), used).to_ascii_lowercase() } else { plain };
    used.insert(name.clone());
    let renamed = name != column;
    (renamed, if KEYWORDS.contains(&name.as_str()) { format!("r#{name}") } else { name })
}

fn type_of(column: &TableColumn) -> String {
    let plain = match (&column.note, column.holds) {
        (Some(Note::Bool), _) => "bool",
        (Some(Note::Time), _) => "SystemTime",
        (Some(Note::Json(Some(name))), _) => name,
        (Some(Note::Json(None)), _) | (None, Holds::Any | Holds::Numeric) => "serde_json::Value",
        (None, Holds::Integer) => "i64",
        (None, Holds::Real) => "f64",
        (None, Holds::Text) => "String",
        (None, Holds::Blob) => "Vec<u8>",
    };
    if column.nullable() { format!("Option<{plain}>") } else { plain.to_owned() }
}
