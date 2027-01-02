//! What SQLite's own functions answer, as far as nulls go. A store adds none
//! to them. Each is held to what SQLite answers by a test that calls it.

/// When a function answers null.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gives {
    /// Never, whatever it is given.
    Never,
    /// Where an argument is null, and only there.
    Strict,
    /// Where an argument is null, and for values this cannot see: a date
    /// that does not read, a path that finds nothing.
    StrictOrMore,
    /// Where every argument is null: `coalesce`.
    Coalesce,
    /// `iif`, a `case` of one or more conditions.
    Case,
    /// `nullif`: where its two arguments are equal.
    NullIf,
    /// Not known.
    Unknown,
}

const NEVER: [&str; 23] = [
    "changes",
    "char",
    "concat",
    "count",
    "cume_dist",
    "dense_rank",
    "hex",
    "json_array",
    "json_group_array",
    "json_group_object",
    "json_object",
    "last_insert_rowid",
    "ntile",
    "percent_rank",
    "quote",
    "random",
    "rank",
    "row_number",
    "sqlite_source_id",
    "sqlite_version",
    "total_changes",
    "typeof",
    "zeroblob",
];
const STRICT: [&str; 12] =
    ["abs", "glob", "instr", "length", "like", "lower", "ltrim", "octet_length", "round", "rtrim", "trim", "upper"];
const STRICT_OR_MORE: [&str; 16] = [
    "date",
    "datetime",
    "julianday",
    "json",
    "json_extract",
    "json_type",
    "json_array_length",
    "jsonb_extract",
    "strftime",
    "substr",
    "substring",
    "time",
    "timediff",
    "unhex",
    "unicode",
    "unixepoch",
];
/// Those that answer an integer, or a real that is no infinity, whatever
/// they are given.
const FINITE: [&str; 12] = [
    "changes",
    "count",
    "cume_dist",
    "dense_rank",
    "instr",
    "last_insert_rowid",
    "length",
    "ntile",
    "octet_length",
    "percent_rank",
    "rank",
    "row_number",
];
/// Those that make one value of a group's rows. `min` and `max` of several
/// arguments are not.
const AGGREGATES: [&str; 11] = [
    "avg",
    "count",
    "group_concat",
    "json_group_array",
    "json_group_object",
    "jsonb_group_array",
    "jsonb_group_object",
    "max",
    "min",
    "string_agg",
    "sum",
];

/// What a function that is no aggregate, or one that answers never null,
/// gives of `arguments` arguments.
pub(super) fn gives(name: &str, arguments: usize) -> Gives {
    match name {
        _ if NEVER.contains(&name) => Gives::Never,
        _ if STRICT.contains(&name) => Gives::Strict,
        "min" | "max" if arguments > 1 => Gives::Strict,
        "coalesce" | "ifnull" => Gives::Coalesce,
        "iif" | "if" => Gives::Case,
        "nullif" => Gives::NullIf,
        // of no date, now: the one they always read
        "date" | "datetime" | "julianday" | "time" | "unixepoch" if arguments == 0 => Gives::Never,
        _ if STRICT_OR_MORE.contains(&name) => Gives::StrictOrMore,
        _ => Gives::Unknown,
    }
}

pub(super) fn is_finite(name: &str) -> bool {
    FINITE.contains(&name)
}

pub(super) fn aggregates(name: &str, arguments: usize) -> bool {
    let of_a_row = matches!(name, "min" | "max") && arguments > 1;
    !of_a_row && (name == "total" || AGGREGATES.contains(&name))
}
