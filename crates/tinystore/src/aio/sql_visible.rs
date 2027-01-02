//! Rows that somebody may see, their table's calls awaited, and a table taken
//! into a transaction, whose calls block as every call in one does.

use std::fmt;

use super::{Query, Table};
use crate::sql::{self, Joined, Rule, Sql};
use crate::{Transaction, TxHandle};

/// A table some of whose rows only some may see, as [`sql::VisibleTable`] is
/// one: it has no calls until it is told who asks.
pub struct VisibleTable<T, W: ?Sized> {
    table: Table<T>,
    rule: Rule<W>,
}

impl<T> Table<T> {
    /// Says which rows somebody may see, as [`sql::Table::visible`] does; it
    /// comes last, after [`Table::deleted`] and the rest.
    #[must_use]
    pub fn visible<W, S>(self, rule: impl Fn(&W) -> S + Send + Sync + 'static) -> VisibleTable<T, W>
    where
        W: ?Sized,
        S: Into<Sql>,
    {
        self.query.database.db.ruled().add(self.name());
        VisibleTable { table: self, rule: Rule::new(rule) }
    }
}

impl<T, W: ?Sized> VisibleTable<T, W> {
    pub fn name(&self) -> &str {
        self.table.name()
    }

    /// The table as `who` sees it, as [`sql::VisibleTable::for_viewer`] gives
    /// it: the rule is asked here, once.
    #[must_use]
    pub fn for_viewer(&self, who: &W) -> Table<T> {
        Table { query: self.table.query.with(|parts| parts.keep_to(self.rule.asked(who))) }
    }

    /// The table with every row, whoever may see it.
    #[must_use]
    pub fn unscoped(&self) -> Table<T> {
        self.table.clone()
    }
}

impl<T, W: ?Sized> Clone for VisibleTable<T, W> {
    fn clone(&self) -> Self {
        VisibleTable { table: self.table.clone(), rule: self.rule.clone() }
    }
}

impl<T, W: ?Sized> fmt::Debug for VisibleTable<T, W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VisibleTable({})", self.name())
    }
}

impl<T> TxHandle for Table<T> {
    type InTx<'t>
        = sql::Table<'t, T>
    where
        Self: 't;

    fn in_tx<'t>(&'t self, tx: &'t Transaction<'t>) -> sql::Table<'t, T> {
        sql::Table::of_parts(&self.query.database.db, &self.query.parts, tx)
    }
}

impl<T> crate::transaction::sealed::Sealed for Table<T> {}

impl<T, W: ?Sized> TxHandle for VisibleTable<T, W> {
    type InTx<'t>
        = sql::VisibleTable<'t, T, W>
    where
        Self: 't;

    fn in_tx<'t>(&'t self, tx: &'t Transaction<'t>) -> sql::VisibleTable<'t, T, W> {
        sql::VisibleTable::of(self.table.in_tx(tx), &self.rule)
    }
}

impl<T, W: ?Sized> crate::transaction::sealed::Sealed for VisibleTable<T, W> {}

impl<T> From<&Query<T>> for Joined {
    fn from(table: &Query<T>) -> Joined {
        Joined::handle(&table.parts)
    }
}

impl<T> From<&Table<T>> for Joined {
    fn from(table: &Table<T>) -> Joined {
        Joined::handle(&table.query.parts)
    }
}
