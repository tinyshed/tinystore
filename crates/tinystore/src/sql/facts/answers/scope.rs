//! What the expressions of a select see: the columns of its sources, by
//! name, what is known of each, and what its conditions say of it.

use std::collections::{BTreeMap, BTreeSet};

use super::declared::Declared;
use super::expr::Expr;

/// Whether a column of an answer may be null: the first is a promise, the
/// last says why a null may come, and the middle one is everything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Nulls {
    Never,
    /// The statement does not tell.
    Unknown,
    May(Why),
}

/// What makes a null of an answer's column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// A table's column takes it.
    Column,
    /// An outer join finds no row.
    Join,
    /// `sum` or `max` over no rows, or a column beside them.
    NoRows,
    /// No row of a group passes an aggregate's `filter`.
    Filter,
    /// A query that gives a value finds no row.
    Subquery,
    /// No `when` matches, and the `case` has no `else`.
    Case,
    /// `nullif` finds its two values equal.
    Equal,
    /// The statement says `null`.
    Written,
}

impl Nulls {
    /// Of two that either may make null, the one that says more.
    pub(super) fn or(self, other: Nulls) -> Nulls {
        match (self, other) {
            (Nulls::May(_), _) | (Nulls::Unknown, Nulls::Never | Nulls::Unknown) => self,
            _ => other,
        }
    }

    pub(super) fn softened(self) -> Nulls {
        if self == Nulls::Never { self } else { Nulls::Unknown }
    }
}

/// What is known of a column a query answers, or reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Column {
    /// None for an expression with no alias, which nothing names.
    pub(crate) name: Option<String>,
    pub(crate) nulls: Nulls,
    /// An integer, or a real that is no infinity: two add up to no null.
    pub(super) finite: bool,
    /// The table whose column it is, and the column.
    pub(crate) from: Option<(String, String)>,
    /// The type that table declares for it.
    pub(super) declared: Option<String>,
}

impl Column {
    pub(super) fn unknown(name: Option<String>) -> Column {
        Column { name, nulls: Nulls::Unknown, finite: false, from: None, declared: None }
    }

    pub(super) fn of_a_table(table: &str, declared: &Declared) -> Column {
        let nulls = match (declared.not_null, declared.key) {
            (true, _) => Nulls::Never,
            // an ordinary table's key takes a null, which no program means
            (false, true) => Nulls::Unknown,
            (false, false) => Nulls::May(Why::Column),
        };
        Column {
            name: Some(declared.name.clone()),
            nulls,
            finite: declared.finite,
            from: Some((table.to_owned(), declared.name.clone())),
            declared: declared.declared.clone(),
        }
    }

    /// Either of two columns, as a union gives them: the first names it.
    pub(super) fn either(self, other: &Column) -> Column {
        Column { nulls: self.nulls.or(other.nulls), finite: self.finite && other.finite, ..self }
    }
}

/// A column of one source of one select: the select's number, the source's
/// place in it and the column's name in small letters.
pub(super) type Key = (usize, usize, String);

/// What the conditions around an expression say of its columns.
#[derive(Clone, Debug, Default)]
pub(super) struct Beliefs {
    /// Never null where the expression counts.
    pub(super) known: BTreeSet<Key>,
    /// Named in a condition this does not follow, which may keep their
    /// nulls out.
    pub(super) murky: BTreeSet<Key>,
}

/// A select's sources as its expressions see them.
pub(super) struct Scope<'a> {
    pub(super) number: usize,
    pub(super) sources: Vec<Seen>,
    /// Its columns' aliases, which its conditions may name.
    pub(super) aliases: BTreeMap<String, &'a Expr>,
    /// It makes one row of all it reads, and of nothing when it reads none.
    pub(super) makes_one: Option<Nulls>,
    pub(super) parent: Option<&'a Scope<'a>>,
}

pub(super) struct Seen {
    /// What a column names it by: its alias, or its table's name.
    pub(super) name: Option<String>,
    pub(super) columns: Vec<Column>,
    pub(super) rowid: Option<Column>,
    /// It has columns it does not list, as a function's arguments.
    pub(super) hides: bool,
    pub(super) outer: bool,
    /// The columns `*` leaves out, listed before with another source's.
    pub(super) shared: Vec<String>,
}

impl Seen {
    pub(super) fn shares(&self, name: &str) -> bool {
        self.shared.iter().any(|shared| shared.eq_ignore_ascii_case(name))
    }
}

impl<'a> Scope<'a> {
    /// The column `name` of this select's own sources.
    pub(super) fn column(&self, table: Option<&str>, name: &str) -> Option<(Key, Column)> {
        let named = |seen: &Seen| {
            table.is_none_or(|table| seen.name.as_ref().is_some_and(|name| name.eq_ignore_ascii_case(table)))
        };
        let sources = || self.sources.iter().enumerate().filter(|(_, seen)| named(seen));
        let key = |at: usize| (self.number, at, name.to_ascii_lowercase());
        let listed = sources().find_map(|(at, seen)| {
            let column = seen.columns.iter().find(|column| is_named(column, name))?;
            Some((key(at), column.clone()))
        });
        listed
            .or_else(|| {
                let rowid = ["rowid", "_rowid_", "oid"].iter().any(|word| name.eq_ignore_ascii_case(word));
                let of_its_rowid = |(at, seen): (usize, &Seen)| Some((key(at), seen.rowid.clone()?));
                rowid.then(|| sources().find_map(of_its_rowid)).flatten()
            })
            .or_else(|| {
                let (at, _) = sources().find(|(_, seen)| seen.hides)?;
                Some((key(at), Column::unknown(Some(name.to_owned()))))
            })
    }

    /// The column `name` of the nearest select that has it, and the select.
    pub(super) fn find(&self, table: Option<&str>, name: &str) -> Option<(&Scope<'a>, Key, Column)> {
        let mut next = Some(self);
        while let Some(here) = next {
            if let Some((key, column)) = here.column(table, name) {
                return Some((here, key, column));
            }
            next = here.parent;
        }
        None
    }
}

/// A source's column as its select's expressions read it: null also where a
/// join finds no row of its source, and never where the select's conditions
/// keep nulls out.
pub(super) fn read_through(scope: &Scope<'_>, key: &Key, column: Column, beliefs: &Beliefs) -> Column {
    let of_its_source = |known: &BTreeSet<Key>| known.iter().any(|(number, at, _)| (*number, *at) == (key.0, key.1));
    let outer = scope.sources[key.1].outer && !of_its_source(&beliefs.known);
    // a column two sources share is either's, as the kind of their join says
    let shared = scope.sources.iter().any(|seen| seen.shares(&key.2));
    let murky = shared || beliefs.murky.contains(key) || outer && of_its_source(&beliefs.murky);
    let joined = if outer { Nulls::May(Why::Join) } else { Nulls::Never };
    let held = match column.nulls.or(joined) {
        _ if beliefs.known.contains(key) => Nulls::Never,
        Nulls::May(_) if murky => Nulls::Unknown,
        held => held,
    };
    Column { nulls: held.or(scope.makes_one.unwrap_or(Nulls::Never)), ..column }
}

pub(super) fn is_named(column: &Column, name: &str) -> bool {
    column.name.as_ref().is_some_and(|own| own.eq_ignore_ascii_case(name))
}

pub(super) fn names_match(one: &Column, other: &Column) -> bool {
    other.name.as_ref().is_some_and(|name| is_named(one, name))
}
