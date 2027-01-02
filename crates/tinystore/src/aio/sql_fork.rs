//! A database copied under a name of its own, and thrown away, awaited.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use super::Database;
use crate::Result;
use crate::aio::run;
use crate::pool::Pool;
use crate::sql;

/// A fork about to be made, from [`Database::fork`], with the blocking
/// builder's options.
#[derive(Debug)]
#[must_use = "a fork is made with `open`"]
pub struct ForkBuilder {
    builder: sql::ForkBuilder,
    what: String,
    pool: Arc<Pool>,
}

impl Database {
    /// Copies this database whole, as it stands at one moment, and opens the
    /// copy under `name`, as [`sql::Database::fork`] does.
    ///
    /// ```no_run
    /// # async fn example(db: tinystore::aio::sql::Database) -> tinystore::Result<()> {
    /// let trial = db.fork("app-trial").ttl(std::time::Duration::from_secs(2 * 60 * 60)).open().await?;
    /// trial.exec("delete from orders where paid = 0").await?;
    /// trial.drop().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn fork(&self, name: &str) -> ForkBuilder {
        ForkBuilder { builder: self.db.fork(name), what: self.what("a fork"), pool: Arc::clone(&self.pool) }
    }

    /// Removes this fork at once, its files with it, as
    /// [`sql::Database::drop`] does. Once polled it runs to its end.
    pub fn drop(&self) -> impl Future<Output = Result<()>> + Send + 'static + use<> {
        let db = self.db.clone();
        run::blocking(&self.pool, None, self.what("a drop"), move || db.drop())
    }
}

impl ForkBuilder {
    /// How long the fork is kept, as [`sql::ForkBuilder::ttl`] says.
    pub fn ttl(self, ttl: Duration) -> Self {
        ForkBuilder { builder: self.builder.ttl(ttl), ..self }
    }

    /// Whether backups take the fork, as [`sql::ForkBuilder::backup`] says.
    pub fn backup(self, backup: bool) -> Self {
        ForkBuilder { builder: self.builder.backup(backup), ..self }
    }

    /// Whether the fork's queues run their jobs, as
    /// [`sql::ForkBuilder::run_jobs`] says.
    pub fn run_jobs(self, run_jobs: bool) -> Self {
        ForkBuilder { builder: self.builder.run_jobs(run_jobs), ..self }
    }

    /// Makes the fork and opens it, on the store's pool. Once polled it runs
    /// to its end, and a fork nobody awaits any more stays until its `ttl`.
    pub fn open(self) -> impl Future<Output = Result<Database>> + Send + 'static {
        let (builder, pool) = (self.builder, Arc::clone(&self.pool));
        run::blocking(&self.pool, None, self.what, move || builder.open().map(|db| Database { db, pool }))
    }
}
