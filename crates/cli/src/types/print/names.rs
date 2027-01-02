//! A table's and a column's name as a type's and a field's.

use std::collections::BTreeSet;

/// A name in a type's letters.
///
/// ```text
/// user_files → UserFiles     userFiles → UserFiles     2fa-codes → T2faCodes
/// ```
pub(in super::super) fn pascal(name: &str) -> String {
    let mut out = String::new();
    for word in name.split(|each: char| !each.is_alphanumeric()).filter(|word| !word.is_empty()) {
        let mut letters = word.chars();
        out.extend(letters.next().into_iter().flat_map(char::to_uppercase));
        out.push_str(letters.as_str());
    }
    if out.starts_with(|first: char| !first.is_alphabetic()) || out.is_empty() {
        out.insert(0, 'T');
    }
    out
}

/// `name`, or the first of `nameRow`, `nameRow2`… that is not `used` yet.
pub(super) fn free(name: String, used: &mut BTreeSet<String>) -> String {
    let others = std::iter::once(format!("{name}Row")).chain((2..).map(|at| format!("{name}Row{at}")));
    let found = std::iter::once(name.clone()).chain(others).find(|name| !used.contains(name)).unwrap_or(name);
    used.insert(found.clone());
    found
}

/// Whether `name` may stand as a name in all four languages' letters.
pub(super) fn is_plain(name: &str) -> bool {
    let begins = name.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_');
    begins && name.chars().all(|each| each.is_ascii_alphanumeric() || each == '_')
}

/// A name in small letters and underscores, as Rust and Python name a field.
pub(super) fn snake(name: &str) -> String {
    let plain: String = name.chars().map(|each| if each.is_ascii_alphanumeric() { each } else { '_' }).collect();
    let snake = super::super::source::snake(&plain);
    if snake.starts_with(|first: char| first.is_ascii_digit()) { format!("_{snake}") } else { snake }
}
