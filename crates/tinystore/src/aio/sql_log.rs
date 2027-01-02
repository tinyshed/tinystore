//! A log whose calls are awaited: its appends share commits as the blocking
//! ones do, and its tail is a `Stream` that waits on no thread; and a table's
//! changes, the same.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use futures_core::Stream;
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::super::run;
use super::super::waiting::Awaited;
use super::Database;
use crate::pool::Pool;
use crate::sql::{
    self, Entry, Folded, LogCall, LogPage, Reset, TableChangePage, TableTailed, Tailed, Tailing, TxLog, entries_of,
    tailed_of,
};
use crate::transaction::sealed::Sealed;
use crate::{Error, Key, Result, Transaction, TxHandle};

impl Database {
    /// A log of values by key, as [`sql::Database::log`] opens one: its calls
    /// awaited, and its tail a stream.
    ///
    /// ```no_run
    /// # #[derive(serde::Serialize, serde::Deserialize)] struct Edit { by: i64 }
    /// # mod futures {
    /// #     pub trait StreamExt: futures_core::Stream + Unpin + Sized {
    /// #         async fn next(&mut self) -> Option<Self::Item> {
    /// #             std::future::poll_fn(|cx| std::pin::Pin::new(&mut *self).poll_next(cx)).await
    /// #         }
    /// #     }
    /// #     impl<S: futures_core::Stream + Unpin> StreamExt for S {}
    /// # }
    /// # use futures::StreamExt;
    /// # async fn example(db: tinystore::aio::sql::Database, page: i64) -> tinystore::Result<()> {
    /// let edits = db.log::<Edit>("edits").open()?;
    /// let seq = edits.append(page, &Edit { by: 42 }).await?;
    /// let mut tail = edits.tail(page, seq)?;
    /// while let Some(each) = tail.next().await {
    ///     let each = each?; // an entry, or a reset
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn log<V>(&self, name: &str) -> LogBuilder<V> {
        LogBuilder { builder: self.blocking().log(name), pool: Arc::clone(&self.pool) }
    }

    /// Drops the log `name`, as [`sql::Database::drop_log`] does.
    pub fn drop_log(&self, name: &str) -> impl Future<Output = Result<bool>> + Send + 'static + use<> {
        let dropped = write(&self.pool, self.blocking(), Ok(LogCall::Drop { log: name.to_owned() }));
        async move { dropped.await.map(|dropped| dropped > 0) }
    }

    /// What is written of `table`'s rows, kept, as
    /// [`sql::Database::changes`] opens it: its calls awaited, and its tail a
    /// stream.
    pub fn changes(&self, table: &str) -> TableChangesBuilder {
        TableChangesBuilder { builder: self.blocking().changes(table), pool: Arc::clone(&self.pool) }
    }

    /// Takes the triggers of [`Database::changes`] off `table`, as
    /// [`sql::Database::drop_changes`] does.
    pub fn drop_changes(&self, table: &str) -> impl Future<Output = Result<bool>> + Send + 'static + use<> {
        let dropped = write(&self.pool, self.blocking(), Ok(LogCall::DropChanges { table: table.to_owned() }));
        async move { dropped.await.map(|dropped| dropped > 0) }
    }
}

/// Queues a write of a log in the next shared commit.
fn write(
    pool: &Arc<Pool>,
    db: &sql::Database,
    call: Result<LogCall>,
) -> impl Future<Output = Result<u64>> + Send + 'static + use<> {
    let (db, what) = (db.clone(), format!("{db:?}: a log's write"));
    run::write(pool, what, move |answer| match call {
        Ok(call) => db.write_log_then(call, move |wrote| answer.send(wrote)),
        Err(error) => answer.send(Err(error)),
    })
}

/// How an awaited log opens, with the blocking builder's options.
#[derive(Debug)]
#[must_use = "a log opens with `open`"]
pub struct LogBuilder<V> {
    builder: sql::LogBuilder<V>,
    pool: Arc<Pool>,
}

impl<V> LogBuilder<V> {
    /// How long an entry is kept, as [`sql::LogBuilder::keep`] takes it.
    pub fn keep(self, keep: Duration) -> Self {
        LogBuilder { builder: self.builder.keep(keep), pool: self.pool }
    }

    /// Opens the log, a plain call, which writes only the first time.
    pub fn open(self) -> Result<Log<V>> {
        Ok(Log { log: self.builder.open()?, pool: self.pool })
    }
}

/// A log whose calls are awaited, the same one as [`sql::Log`].
pub struct Log<V> {
    log: sql::Log<V>,
    pool: Arc<Pool>,
}

impl<V> Log<V> {
    pub fn name(&self) -> &str {
        self.log.name()
    }

    /// The same log for blocking code.
    pub fn blocking(&self) -> &sql::Log<V> {
        &self.log
    }
}

impl<V: Serialize> Log<V> {
    /// Appends `value` under `key` and gives its number, as
    /// [`sql::Log::append`] does.
    pub fn append<K: Key>(&self, key: K, value: &V) -> impl Future<Output = Result<u64>> + Send + 'static + use<V, K> {
        write(&self.pool, self.log.database(), self.log.appending(&key, value, None))
    }

    /// Appends only while the key's newest entry is the one numbered `seq`,
    /// as [`sql::Log::append_if_seq`] does.
    pub fn append_if_seq<K: Key>(
        &self,
        key: K,
        value: &V,
        seq: u64,
    ) -> impl Future<Output = Result<u64>> + Send + 'static + use<V, K> {
        write(&self.pool, self.log.database(), self.log.appending(&key, value, Some(seq)))
    }
}

impl<V> Log<V> {
    /// Deletes every entry of `key` and its state, as [`sql::Log::delete`]
    /// does.
    pub fn delete<K: Key>(&self, key: K) -> impl Future<Output = Result<bool>> + Send + 'static + use<V, K> {
        let deleted = write(&self.pool, self.log.database(), Ok(self.log.deleting(&key)));
        async move { deleted.await.map(|deleted| deleted > 0) }
    }
}

impl<V: DeserializeOwned + Send + 'static> Log<V> {
    /// A page of the entries after the number `after`, as
    /// [`sql::Log::list`] reads one.
    pub fn list<K: Key>(
        &self,
        key: K,
        limit: usize,
        after: u64,
    ) -> impl Future<Output = Result<LogPage<V>>> + Send + 'static + use<V, K> {
        let (log, key) = (self.log.clone(), key.text().into_owned());
        run::read(&self.pool, format!("{:?}: a page", self.log), move || log.list(&key, limit, after))
    }

    /// The entries after the number `after` and then each as its commit makes
    /// it, as [`sql::Log::tail`] gives them: a plain call, which reads
    /// nothing until the stream is polled.
    pub fn tail(&self, key: impl Key, after: u64) -> Result<Tail<V>> {
        let reader = self.log.database().log_reader(self.log.name(), &key.text(), after)?;
        Ok(Tail(Awaited::on(&self.pool, (reader, "a log's tail"), entries_of::<V>)))
    }

    /// Puts what `work` makes of a key's entries in their place, as
    /// [`sql::Log::compact`] does, `work` awaited and no thread held while it
    /// runs. Its future dropped before the last write leaves the log as it
    /// was.
    pub async fn compact<F, E>(
        &self,
        key: impl Key,
        mut work: impl FnMut(Option<V>, Vec<Entry<V>>) -> F,
    ) -> Result<Reset<V>, E>
    where
        V: Serialize,
        F: Future<Output = Result<V, E>>,
        E: From<Error>,
    {
        let (log, key) = (self.log.clone(), key.text().into_owned());
        let what = || format!("{:?}: a compaction", self.log);
        let began = run::read(&self.pool, what(), move || {
            let mut folding = log.folding(&key)?;
            let given = folding.next()?;
            Ok((folding, given))
        });
        let (mut folding, mut given) = began.await?;
        while let Some((state, entries)) = given {
            folding.made(work(state, entries).await?);
            (folding, given) = run::read(&self.pool, what(), move || {
                let given = folding.next()?;
                Ok((folding, given))
            })
            .await?;
        }
        match folding.finished()? {
            Folded::Nothing(stands) => Ok(stands),
            Folded::Made(call, made) => {
                write(&self.pool, self.log.database(), Ok(call)).await?;
                Ok(made)
            }
        }
    }
}

/// A key's entries as commits append them, a [`Stream`] that waits on no
/// thread and ends when the store closes.
pub struct Tail<V>(Awaited<Tailing, Tailed<V>>);

impl<V: Send + 'static> Stream for Tail<V> {
    type Item = Result<Tailed<V>>;

    fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Pin::new(&mut self.get_mut().0).poll_next(context)
    }
}

impl<V> Sealed for Log<V> {}

impl<V: Serialize> TxHandle for Log<V> {
    type InTx<'h>
        = TxLog<'h, V>
    where
        Self: 'h;

    fn in_tx<'h>(&'h self, tx: &'h Transaction<'h>) -> TxLog<'h, V> {
        self.log.in_tx(tx)
    }
}

/// How a table's awaited changes open.
#[derive(Debug)]
#[must_use = "a table's changes open with `open`"]
pub struct TableChangesBuilder {
    builder: sql::TableChangesBuilder,
    pool: Arc<Pool>,
}

impl TableChangesBuilder {
    /// How long a change is kept, as [`sql::TableChangesBuilder::keep`]
    /// takes it.
    pub fn keep(self, keep: Duration) -> Self {
        TableChangesBuilder { builder: self.builder.keep(keep), pool: self.pool }
    }

    /// Follows the table, a plain call, which writes only the first time.
    pub fn open(self) -> Result<TableChanges> {
        Ok(TableChanges { changes: self.builder.open()?, pool: self.pool })
    }
}

/// A table's changes whose calls are awaited, the same as
/// [`sql::TableChanges`].
#[derive(Clone)]
pub struct TableChanges {
    changes: sql::TableChanges,
    pool: Arc<Pool>,
}

impl TableChanges {
    pub fn table(&self) -> &str {
        self.changes.table()
    }

    /// A page of the changes after the number `after`, as
    /// [`sql::TableChanges::list`] reads one.
    pub fn list(
        &self,
        limit: usize,
        after: u64,
    ) -> impl Future<Output = Result<TableChangePage>> + Send + 'static + use<> {
        let changes = self.changes.clone();
        run::read(&self.pool, format!("{:?}: a page", self.changes), move || changes.list(limit, after))
    }

    /// The changes after the number `after` and then each as its commit makes
    /// it, as [`sql::TableChanges::tail`] gives them.
    pub fn tail(&self, after: u64) -> Result<TableTail> {
        Ok(TableTail(Awaited::on(&self.pool, (self.changes.reader(after)?, "a table's changes"), tailed_of)))
    }
}

/// A table's changes as commits make them, a [`Stream`] that waits on no
/// thread and ends when the store closes.
pub struct TableTail(Awaited<Tailing, TableTailed>);

impl Stream for TableTail {
    type Item = Result<TableTailed>;

    fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Pin::new(&mut self.get_mut().0).poll_next(context)
    }
}

impl<V> Clone for Log<V> {
    fn clone(&self) -> Self {
        Log { log: self.log.clone(), pool: Arc::clone(&self.pool) }
    }
}

impl<V> fmt::Debug for Log<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.log.fmt(f)
    }
}

impl<V> fmt::Debug for Tail<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tail")
    }
}

impl fmt::Debug for TableChanges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.changes.fmt(f)
    }
}

impl fmt::Debug for TableTail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TableTail")
    }
}
