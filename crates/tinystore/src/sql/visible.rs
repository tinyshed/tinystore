//! Rows that somebody may see. A table's rule says it once, as a condition on
//! its rows, and a handle that has one reads nothing until it is told who
//! asks: [`VisibleTable::for_viewer`], or [`VisibleTable::unscoped`].
//!
//! The rule is part of the query, as a deleted column's condition is, and not
//! one of its conditions: every statement the builder writes asks it in a
//! group of its own, where the table has its own name.

use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, Mutex};

use super::query::{Parts, Query, Table};
use super::statement::Sql;
use crate::sync::lock;
use crate::{Transaction, TxHandle};

/// A table some of whose rows only some may see, from [`Table::visible`]. It
/// has no calls of its own: [`VisibleTable::for_viewer`] gives the table as
/// somebody sees it, and [`VisibleTable::unscoped`] every row, so a query that
/// forgot to say who asks does not compile.
pub struct VisibleTable<'r, T, W: ?Sized> {
    table: Table<'r, T>,
    rule: Rule<W>,
}

impl<'r, T> Table<'r, T> {
    /// Says which rows somebody may see: a condition on the table's rows,
    /// written for who asks. Every query and write of the handle that
    /// [`VisibleTable::for_viewer`] gives keeps to it, and so does a join or
    /// an include of that handle. SQL written by hand is not rewritten.
    ///
    /// ```no_run
    /// # use tinystore::sql;
    /// # #[derive(serde::Serialize, serde::Deserialize)] struct Page { id: i64, title: String }
    /// # fn main() -> tinystore::Result<()> {
    /// # let db = tinystore::Store::open("data", Default::default())?.database("app").open()?;
    /// struct Viewer {
    ///     editor: bool,
    /// }
    ///
    /// let pages = db.table::<Page>("pages").deleted("deleted_at").visible(|who: &Viewer| match who.editor {
    ///     true => "1", // every row
    ///     false => "opens_at is null or opens_at <= unixepoch()",
    /// });
    /// let viewer = Viewer { editor: false };
    /// pages.for_viewer(&viewer).filter(sql::eq("book", &1)).all()?;
    /// pages.unscoped().count()?; // a job's, said out loud
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// It comes last, after [`Table::deleted`] and the rest, since without a
    /// viewer the table has no calls. The rule names the table's columns
    /// plainly, or by the table's own name, `pages.book`, where a subquery of
    /// its own needs it. One that gives no SQL is `Invalid` at every call,
    /// and never every row: a rule that shows every row says `1`.
    #[must_use]
    pub fn visible<W, S>(self, rule: impl Fn(&W) -> S + Send + Sync + 'static) -> VisibleTable<'r, T, W>
    where
        W: ?Sized,
        S: Into<Sql>,
    {
        self.has_a_rule();
        VisibleTable { table: self, rule: Rule::new(rule) }
    }
}

impl<'r, T, W: ?Sized> VisibleTable<'r, T, W> {
    /// The table an awaited handle's rule stands over, inside a transaction.
    #[cfg(feature = "async")]
    pub(crate) fn of(table: Table<'r, T>, rule: &Rule<W>) -> Self {
        VisibleTable { table, rule: rule.clone() }
    }

    pub fn name(&self) -> &str {
        self.table.name()
    }

    /// The table as `who` sees it. A row they may not see is not there: no
    /// query finds or counts it, and an update, a delete, a restore, a purge
    /// and an upsert's update leave it as it is. An insert is not asked about:
    /// it changes no row that is there, and gives back the row it wrote, one
    /// `who` may not see among them.
    ///
    /// The rule is asked here, once: a handle kept for later keeps its answer,
    /// a time in it too, so make one for each request.
    #[must_use]
    pub fn for_viewer(&self, who: &W) -> Table<'r, T> {
        self.table.changed(|parts| parts.keep_to(self.rule.asked(who)))
    }

    /// The table with every row, whoever may see it: a job's, an export's, an
    /// administrator's.
    #[must_use]
    pub fn unscoped(&self) -> Table<'r, T> {
        self.table.clone()
    }
}

impl<T, W: ?Sized> Clone for VisibleTable<'_, T, W> {
    fn clone(&self) -> Self {
        VisibleTable { table: self.table.clone(), rule: self.rule.clone() }
    }
}

impl<T, W: ?Sized> fmt::Debug for VisibleTable<'_, T, W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VisibleTable({})", self.name())
    }
}

/// The table inside a transaction of its database, with everything it was
/// opened with: its deleted column, its version, its history and its rule.
impl<T> TxHandle for Table<'_, T> {
    type InTx<'t>
        = Table<'t, T>
    where
        Self: 't;

    fn in_tx<'t>(&'t self, tx: &'t Transaction<'t>) -> Table<'t, T> {
        self.inside(tx)
    }
}

impl<T> crate::transaction::sealed::Sealed for Table<'_, T> {}

impl<T, W: ?Sized> TxHandle for VisibleTable<'_, T, W> {
    type InTx<'t>
        = VisibleTable<'t, T, W>
    where
        Self: 't;

    fn in_tx<'t>(&'t self, tx: &'t Transaction<'t>) -> VisibleTable<'t, T, W> {
        VisibleTable { table: self.table.inside(tx), rule: self.rule.clone() }
    }
}

impl<T, W: ?Sized> crate::transaction::sealed::Sealed for VisibleTable<'_, T, W> {}

/// A table's rule of who sees its rows: the condition for a viewer.
pub(crate) struct Rule<W: ?Sized>(Arc<dyn Fn(&W) -> Sql + Send + Sync>);

impl<W: ?Sized> Rule<W> {
    pub(crate) fn new<S: Into<Sql>>(rule: impl Fn(&W) -> S + Send + Sync + 'static) -> Rule<W> {
        Rule(Arc::new(move |who| rule(who).into()))
    }

    pub(crate) fn asked(&self, who: &W) -> Sql {
        (self.0)(who)
    }
}

impl<W: ?Sized> Clone for Rule<W> {
    fn clone(&self) -> Self {
        Rule(Arc::clone(&self.0))
    }
}

/// The tables of a database that a handle gave a rule, by their names: a join
/// that names one alone would read every row of it, and is refused.
#[derive(Debug, Default)]
pub(crate) struct Ruled(Mutex<HashSet<String>>);

impl Ruled {
    pub(crate) fn add(&self, table: &str) {
        lock(&self.0).insert(known_as(table));
    }

    pub(crate) fn has(&self, table: &str) -> bool {
        lock(&self.0).contains(&known_as(table))
    }
}

/// A table's name as SQLite finds it: whatever its case, `main.` before it or not.
fn known_as(table: &str) -> String {
    own_name(table).to_ascii_lowercase()
}

/// A table's name without the schema before it.
pub(super) fn own_name(table: &str) -> &str {
    table.rsplit('.').next().unwrap_or(table)
}

/// What a query joins: a table by its name, `"users as u"`, or a table's
/// handle, `&pages.for_viewer(&viewer)`, whose join reads the rows the handle
/// shows and no other.
#[derive(Clone, Debug)]
pub struct Joined {
    parts: Parts,
    by_name: bool,
}

impl Joined {
    /// The table's parts, or why it cannot be joined, `ruled` being the
    /// tables that have a rule.
    pub(super) fn parts(self, ruled: Option<&Ruled>) -> Result<Parts, String> {
        if let Some(why) = self.parts.why_refused() {
            return Err(why.to_owned());
        }
        let table = self.parts.table();
        if self.by_name && ruled.is_some_and(|ruled| ruled.has(table)) {
            return Err(format!(
                "a join of {table} by its name, which would read the rows its rule hides: join its handle, for somebody"
            ));
        }
        if !self.parts.is_a_table_alone() {
            return Err(format!("a join of {table} with a query's steps: say them in the query that joins it"));
        }
        Ok(self.parts)
    }
}

impl From<&str> for Joined {
    fn from(table: &str) -> Joined {
        Joined { parts: Parts::of_table(table), by_name: true }
    }
}

impl From<&String> for Joined {
    fn from(table: &String) -> Joined {
        Joined::from(table.as_str())
    }
}

impl<T> From<&Query<'_, T>> for Joined {
    fn from(table: &Query<'_, T>) -> Joined {
        Joined::handle(table.parts())
    }
}

impl<T> From<&Table<'_, T>> for Joined {
    fn from(table: &Table<'_, T>) -> Joined {
        Joined::handle(table.parts())
    }
}

impl Joined {
    pub(crate) fn handle(parts: &Parts) -> Joined {
        Joined { parts: parts.clone(), by_name: false }
    }
}

#[cfg(test)]
#[path = "visible_tests.rs"]
mod tests;
