use std::time::Duration;

use serde::de::DeserializeOwned;

use super::database::{Done, reads};
use super::engine::Base;
use super::rows::{Held, Rows};
use super::run::{self, Wanted, Writer};
use super::statement::Sql;
use crate::{Result, Transaction, TxHandle};

/// How long a transaction holds the writer at most: past it, it rolls back.
pub(crate) const BOUND: Duration = Duration::from_millis(HELD.bound);
/// [`BOUND`] as a refusal names it, in milliseconds.
pub(crate) use crate::limits::TRANSACTION_MILLIS as HELD;

/// A database's transaction, from [`Database::tx`](super::Database::tx): its
/// reads see its writes, and a call that fails leaves it as it was before the
/// call.
#[derive(Clone, Copy)]
pub struct Tx<'t> {
    transaction: &'t Transaction<'t>,
    base: &'t Base,
}

impl<'t> Tx<'t> {
    pub(crate) fn new(transaction: &'t Transaction<'t>, base: &'t Base) -> Self {
        Tx { transaction, base }
    }

    reads!();

    pub fn exec(&self, statement: impl Into<Sql>) -> Result<Done> {
        let statement = statement.into();
        let ran = self.transaction.call(|raw| run::exec(&Writer::new(raw, &self.base.commits), &statement));
        ran.map_err(|error| self.base.failed(&statement, error))
    }

    /// The calls of a bucket, a queue or a table opened from this database,
    /// inside the transaction: what they write commits with the rows or not at
    /// all. A table comes with all it was opened with, its deleted column and
    /// its rule among them, which [`Tx::table`] would have to be told again.
    ///
    /// ```no_run
    /// # #[derive(serde::Serialize, serde::Deserialize)]
    /// # struct Email { order: i64 }
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// let db = store.database("app").open()?;
    /// let emails = db.queue::<Email>("emails").open()?;
    /// db.tx(|tx| -> tinystore::Result<()> {
    ///     let order: i64 = tx.scalar(tinystore::sql!("insert into orders (total) values (?) returning id", 70))?;
    ///     tx.with(&emails).add(&Email { order })?; // sent only if the order is there
    ///     Ok(())
    /// })?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn with<'h, H: TxHandle>(&'h self, handle: &'h H) -> H::InTx<'h> {
        handle.in_tx(self.transaction)
    }

    /// The database it is a transaction of.
    pub(super) fn base(&self) -> &'t Base {
        self.base
    }

    /// The transaction itself, for the wire's calls of other engines in it.
    pub(crate) fn transaction(&self) -> &'t Transaction<'t> {
        self.transaction
    }

    /// The database as an error names it: `sql app`.
    pub(crate) fn shown(&self) -> String {
        self.base.describe()
    }

    /// The store's clock, as the database reads it.
    pub(crate) fn now(&self) -> std::time::SystemTime {
        self.base.now()
    }

    pub(crate) fn clock(&self) -> std::sync::Arc<dyn crate::Clock> {
        self.base.clock()
    }

    fn rows(&self, statement: &Sql, wanted: Wanted) -> Result<Rows> {
        let held = Held::of(&self.base.memory);
        self.transaction.call(|raw| run::write(&Writer::new(raw, &self.base.commits), statement, wanted, held))
    }
}

impl std::fmt::Debug for Tx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tx({})", self.base.name)
    }
}
