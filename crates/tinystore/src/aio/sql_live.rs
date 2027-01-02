//! A live query whose calls are awaited: its reads on the store's pool, and
//! its changes a `Stream` that waits on no thread.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use futures_core::Stream;
use serde::de::DeserializeOwned;

use super::super::run;
use super::super::waiting::Awaited;
use super::{Database, Query};
use crate::Result;
use crate::pool::Pool;
use crate::sql::{self, Change, Moved, Seen, Sql, Subscription};

impl Database {
    /// A query whose answer can be asked about later, as
    /// [`sql::Database::live`] makes one: its calls awaited, and its changes
    /// a stream.
    ///
    /// ```no_run
    /// # use tinystore::sql;
    /// # #[derive(serde::Deserialize)] struct Page { id: i64, title: String }
    /// # mod futures {
    /// #     pub trait StreamExt: futures_core::Stream + Unpin + Sized {
    /// #         async fn next(&mut self) -> Option<Self::Item> {
    /// #             std::future::poll_fn(|cx| std::pin::Pin::new(&mut *self).poll_next(cx)).await
    /// #         }
    /// #     }
    /// #     impl<S: futures_core::Stream + Unpin> StreamExt for S {}
    /// # }
    /// # use futures::StreamExt;
    /// # async fn example(db: tinystore::aio::sql::Database, space: i64) -> tinystore::Result<()> {
    /// let tree = db.live::<Page>(sql!("select id, title from pages where space = ? order by id", space));
    /// let seen = tree.read().await?;
    /// let mut changes = tree.changes().key(["id"]).since(&seen.tag).open()?;
    /// while let Some(change) = changes.next().await {
    ///     let change = change?; // added, changed, gone
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn live<T>(&self, statement: impl Into<Sql>) -> Live<T> {
        Live { live: self.db.live(statement), pool: Arc::clone(&self.pool) }
    }
}

impl<T> Query<T> {
    /// The query as one whose answer can be asked about later, as
    /// [`sql::Query::live`] makes it: a plain call, which runs nothing.
    pub fn live(&self) -> Result<Live<T>> {
        let live = self.parts.live(&self.database.db)?;
        Ok(Live { live, pool: Arc::clone(&self.database.pool) })
    }
}

/// A query whose answer can be asked about later, the same one as
/// [`sql::Live`], its calls awaited.
pub struct Live<T> {
    live: sql::Live<T>,
    pool: Arc<Pool>,
}

impl<T> Live<T> {
    /// Whether the answer is still the one `tag` is of, as
    /// [`sql::Live::is_current`] says.
    pub fn is_current(&self, tag: &str) -> impl Future<Output = Result<bool>> + Send + 'static + use<T>
    where
        T: 'static,
    {
        let (live, tag) = (self.live.clone(), tag.to_owned());
        run::read(&self.pool, format!("{:?}", self.live), move || live.is_current(&tag))
    }

    /// The changes of the answer, as [`sql::Live::changes`] gives them.
    pub fn changes(&self) -> ChangesBuilder<T> {
        ChangesBuilder { builder: self.live.changes(), pool: Arc::clone(&self.pool) }
    }
}

impl<T: DeserializeOwned + Send + 'static> Live<T> {
    /// The answer as it stands, its rows and its tag.
    pub fn read(&self) -> impl Future<Output = Result<Seen<T>>> + Send + 'static + use<T> {
        let live = self.live.clone();
        run::read(&self.pool, format!("{:?}", self.live), move || live.read())
    }
}

/// How awaited changes open, with the blocking builder's options.
#[derive(Debug)]
#[must_use = "changes open with `open`"]
pub struct ChangesBuilder<T> {
    builder: sql::ChangesBuilder<T>,
    pool: Arc<Pool>,
}

impl<T: DeserializeOwned + Send + 'static> ChangesBuilder<T> {
    /// The columns that name one row, as [`sql::ChangesBuilder::key`] takes them.
    pub fn key<I: IntoIterator<Item = S>, S: Into<String>>(self, columns: I) -> Self {
        ChangesBuilder { builder: self.builder.key(columns), pool: self.pool }
    }

    /// The tag of the answer you hold already, as [`sql::ChangesBuilder::since`] takes it.
    pub fn since(self, tag: &str) -> Self {
        ChangesBuilder { builder: self.builder.since(tag), pool: self.pool }
    }

    /// Opens the changes: a plain call, which runs nothing.
    pub fn open(self) -> Result<Changes<T>> {
        let (subscription, nested) = self.builder.subscribe()?;
        let decode = move |moved: Moved| moved.decode(&nested).map(|change| vec![change]);
        Ok(Changes(Awaited::on(&self.pool, (subscription, "a live query's changes"), decode)))
    }
}

/// The changes of a live query's answer as commits make them, a [`Stream`]
/// that waits on no thread: each is compared and decoded on the store's
/// pool, once the one before it was taken. It ends when the store closes.
pub struct Changes<T>(Awaited<Subscription, Change<T>>);

impl<T: DeserializeOwned + Send + 'static> Stream for Changes<T> {
    type Item = Result<Change<T>>;

    fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Pin::new(&mut self.get_mut().0).poll_next(context)
    }
}

/// So that [`sql::Tx::expect_same`] takes it in an awaited transaction.
impl<T> AsRef<sql::Live<T>> for Live<T> {
    fn as_ref(&self) -> &sql::Live<T> {
        &self.live
    }
}

impl<T> Clone for Live<T> {
    fn clone(&self) -> Self {
        Live { live: self.live.clone(), pool: Arc::clone(&self.pool) }
    }
}

impl<T> fmt::Debug for Live<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.live.fmt(f)
    }
}

impl<T> fmt::Debug for Changes<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Changes")
    }
}
