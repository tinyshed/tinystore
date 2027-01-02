use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime};

use super::named;
use crate::aio::oneshot::Answer;
use crate::aio::{Store, run};
use crate::cancel::{self, Captured};
use crate::kv::{
    Cell, CellPage, Core, Decode, Decoded, Entry, Key, PAGE_KEYS, Proposed, Put, Raw, Stamp, TxBucket, Value, Version,
    WriteOptions, decoded, kept, typed,
};
use crate::pool::Pool;
use crate::race::Race;
use crate::transaction::sealed::Sealed;
use crate::{Page, Result, Transaction, TxHandle};

/// A bucket being opened, as [`crate::kv::BucketBuilder`] is: its name, its
/// type, how its keys expire, whether its values are encrypted.
#[must_use = "a bucket opens with open()"]
pub struct BucketBuilder<V> {
    builder: crate::kv::BucketBuilder<V>,
    pool: Arc<Pool>,
}

impl Store {
    /// A bucket of values of type `V` by key, in the store's kv.db, whose
    /// calls are awaited.
    pub fn bucket<V: Value>(&self, name: &str) -> BucketBuilder<V> {
        BucketBuilder::new(self.blocking().bucket(name), Arc::clone(self.pool()))
    }
}

impl<V: Value> BucketBuilder<V> {
    pub(crate) fn new(builder: crate::kv::BucketBuilder<V>, pool: Arc<Pool>) -> Self {
        BucketBuilder { builder, pool }
    }

    /// Keys expire this long after they are written, unless a write says
    /// otherwise.
    pub fn ttl(self, ttl: Duration) -> Self {
        BucketBuilder { builder: self.builder.ttl(ttl), ..self }
    }

    /// Keys expire this long after they were last read or written.
    pub fn idle(self, idle: Duration) -> Self {
        BucketBuilder { builder: self.builder.idle(idle), ..self }
    }

    /// Keeps every value sealed with the store's encryption key, as
    /// [`crate::kv::BucketBuilder::encrypted`] does.
    pub fn encrypted(self) -> Self {
        BucketBuilder { builder: self.builder.encrypted(), ..self }
    }

    /// Opens the bucket: a plain call, made once at start, since the engine's
    /// first handle may migrate kv.db.
    pub fn open(self) -> Result<Bucket<V>> {
        Ok(Bucket { bucket: self.builder.open()?, pool: self.pool })
    }
}

/// Values of one type by key, their calls awaited: the same bucket as
/// [`crate::kv::Bucket`], cheap to clone and to keep.
pub struct Bucket<V> {
    bucket: crate::kv::Bucket<V>,
    pool: Arc<Pool>,
}

impl<V: Value> Bucket<V> {
    /// Writes `value` under `key`, as [`crate::kv::Bucket::set`] does. The
    /// value is encoded when the call is made.
    pub fn set(&self, key: impl Key, value: &V) -> impl Future<Output = Result<()>> + Send + 'static {
        let written = self.put(key.text().into_owned(), value, Put::Always);
        async move { written.await.map(drop) }
    }

    /// Writes `value` only when `key` is not there, and says whether it did.
    pub fn create(&self, key: impl Key, value: &V) -> impl Future<Output = Result<bool>> + Send + 'static {
        let written = self.put(key.text().into_owned(), value, Put::OnlyNew);
        async move { written.await.map(|stamp| stamp.written) }
    }

    /// Writes what `change` makes of the value under `key` without losing a
    /// write made meanwhile, as [`crate::kv::Bucket::update`] does: another
    /// write that came first has it wait a moment, on no thread, read again and
    /// call `change` again, so `change` must change nothing else. It answers
    /// the value written, or the one there when `change` returns `None`.
    ///
    /// Each read runs as `get`'s, `change` in the poll on the thread that
    /// polls the future, and each write is queued as `set`'s. Once polled,
    /// the try submitted commits whether or not the future is still awaited;
    /// a try after a conflict is made only while it is polled.
    pub fn update(
        &self,
        key: impl Key,
        change: impl FnMut(Option<V>) -> Option<V> + Send + 'static,
    ) -> impl Future<Output = Result<Option<V>>> + Send + 'static {
        let (bucket, pool, key) = (self.bucket.clone(), Arc::clone(&self.pool), key.text().into_owned());
        updated(bucket, pool, cancel::captured(), key, change)
    }

    /// A call on `key` with what it asks beside its value, run by its last
    /// step: `sessions.key(&token).if_version(seen).set(&next).await`.
    pub fn key(&self, key: impl Key) -> KeyCall<'_, V> {
        KeyCall { call: self.bucket.key(key), pool: &self.pool }
    }

    /// The value under `key`. A key of an idle bucket read in its last
    /// minute is renewed before the read answers: that read runs on the
    /// store's pool, where it may wait for the writer.
    pub fn get(&self, key: impl Key) -> impl Future<Output = Result<Option<V>>> + Send + 'static {
        let entry = self.read(key.text().into_owned(), "a get");
        async move { Ok(entry.await?.map(|entry| entry.value)) }
    }

    /// The value with its version and expiry, read as `get` reads it.
    pub fn entry(&self, key: impl Key) -> impl Future<Output = Result<Option<Entry<V>>>> + Send + 'static {
        self.read(key.text().into_owned(), "an entry")
    }

    /// Whether `key` is there, read as `get` reads it.
    pub fn has(&self, key: impl Key) -> impl Future<Output = Result<bool>> + Send + 'static {
        has(&self.bucket, &self.pool, key.text().into_owned())
    }

    /// Reads `key` and removes it in one commit: of two callers taking the
    /// same key, one gets the value. A value that no longer reads as the
    /// bucket's type is `Corrupt`, and stays.
    pub fn take(&self, key: impl Key) -> impl Future<Output = Result<Option<V>>> + Send + 'static {
        taken(take(&self.bucket, &self.pool, key.text().into_owned(), WriteOptions::default(), decoded::<V>))
    }

    /// Removes `key` and says whether a live key was there.
    pub fn delete(&self, key: impl Key) -> impl Future<Output = Result<bool>> + Send + 'static {
        remove(&self.bucket, &self.pool, key.text().into_owned(), WriteOptions::default())
    }

    /// Gives a live key a new expiry, `ttl` from now, keeping its value and
    /// version; says whether the key was there.
    pub fn expire(&self, key: impl Key, ttl: Duration) -> impl Future<Output = Result<bool>> + Send + 'static {
        expire(&self.bucket, &self.pool, key.text().into_owned(), WriteOptions::default().ttl(ttl))
    }

    /// Removes every key of this branch and of the branches under it, at once
    /// for every reader, however many there are.
    pub fn clear(&self) -> impl Future<Output = Result<()>> + Send + 'static {
        clear(&self.bucket, &self.pool)
    }

    /// Seals again with the store's sealing key what an older key sealed, as
    /// [`crate::kv::Bucket::reseal`] does, on the store's pool: its batches
    /// commit one after another, and once polled it runs to its end.
    pub fn reseal(&self) -> impl Future<Output = Result<u64>> + Send + 'static {
        reseal(&self.bucket, &self.pool)
    }

    /// One page of this branch's own keys, after `after` when it continues
    /// another, as [`crate::kv::Bucket::list`] reads it.
    pub fn list(
        &self,
        limit: usize,
        after: Option<&str>,
    ) -> impl Future<Output = Result<Page<Entry<V>>>> + Send + 'static {
        let bucket = self.bucket.clone();
        let cells = page(&self.bucket, &self.pool, limit, after.map(str::to_owned));
        async move { bucket.page_of(cells.await?) }
    }

    /// How many keys `all` would walk now, as [`crate::kv::Bucket::count`]
    /// counts them.
    pub fn count(&self) -> impl Future<Output = Result<u64>> + Send + 'static {
        count(&self.bucket, &self.pool)
    }

    /// Every key of this branch, a page at a time, as a `Stream`. No
    /// snapshot is held between pages, so a slow loop keeps no reader, and a
    /// key written meanwhile may or may not be met. Dropped, it stops the
    /// page under way and reads no more.
    pub fn all(&self) -> All<V> {
        All {
            bucket: self.clone(),
            tokens: cancel::captured(),
            page: Vec::new().into_iter(),
            next: None,
            done: false,
            reading: None,
        }
    }

    /// The same bucket seen from the branch `owner` names under this one:
    /// `sessions.under(user_id).clear().await` signs a user out everywhere.
    pub fn under(&self, owner: impl Key) -> Bucket<V> {
        Bucket { bucket: self.bucket.under(owner), pool: Arc::clone(&self.pool) }
    }

    /// The same bucket, for its blocking calls.
    pub fn blocking(&self) -> &crate::kv::Bucket<V> {
        &self.bucket
    }

    fn put(&self, key: String, value: &V, put: Put) -> impl Future<Output = Result<Stamp>> + Send + 'static {
        write(&self.bucket, &self.pool, key, value, (WriteOptions::default(), put))
    }

    /// A key's entry, its row read on the pool and its value decoded where
    /// the future is polled.
    fn read(&self, key: String, verb: &'static str) -> impl Future<Output = Result<Option<Entry<V>>>> + Send + 'static {
        let bucket = self.bucket.clone();
        let read = cell(&self.bucket, &self.pool, key.clone(), verb);
        async move { read.await?.map(|cell| bucket.entry_of(&key, cell)).transpose() }
    }
}

impl Bucket<()> {
    /// Adds `key` to a bucket of keys alone, a set, and says whether it was
    /// new: `seen.add(event_id).await` is false for an event already handled.
    pub fn add(&self, key: impl Key) -> impl Future<Output = Result<bool>> + Send + 'static {
        self.create(key, &())
    }
}

impl<V: Value> From<crate::kv::Bucket<V>> for Bucket<V> {
    /// The same bucket, its calls awaited.
    fn from(bucket: crate::kv::Bucket<V>) -> Bucket<V> {
        let pool = bucket.scope.pool();
        Bucket { bucket, pool }
    }
}

impl<V> Clone for Bucket<V> {
    fn clone(&self) -> Self {
        Bucket { bucket: self.bucket.clone(), pool: Arc::clone(&self.pool) }
    }
}

impl<V> fmt::Debug for Bucket<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.bucket, f)
    }
}

impl<V> fmt::Debug for BucketBuilder<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.builder, f)
    }
}

impl<V> Sealed for Bucket<V> {}

/// A bucket whose calls are awaited joins a transaction as the blocking one
/// does: `tx.with(&stock)` inside `store.tx`'s closure gives its blocking
/// calls there.
impl<V: Value> TxHandle for Bucket<V> {
    type InTx<'h>
        = TxBucket<'h, V>
    where
        Self: 'h;

    fn in_tx<'h>(&'h self, tx: &'h Transaction<'h>) -> TxBucket<'h, V> {
        self.bucket.in_tx(tx)
    }
}

/// A call on one key with what it asks beside its value, run by its last
/// step, awaited: `sessions.key(&token).if_version(seen).set(&next).await`.
#[must_use = "a key's call runs at its last step: set, create, take, delete or expire"]
pub struct KeyCall<'a, V> {
    call: crate::kv::KeyCall<'a, V>,
    pool: &'a Arc<Pool>,
}

impl<V: Value> KeyCall<'_, V> {
    /// The key expires `ttl` from now, for `set`, `create` and `expire`.
    pub fn ttl(self, ttl: Duration) -> Self {
        KeyCall { call: self.call.ttl(ttl), ..self }
    }

    /// The key expires at `time`, for `set`, `create` and `expire`.
    pub fn expires_at(self, time: SystemTime) -> Self {
        KeyCall { call: self.call.expires_at(time), ..self }
    }

    /// The call applies only to a live key still at `version`: a key written,
    /// expired or deleted since is a `Conflict`.
    pub fn if_version(self, version: Version) -> Self {
        KeyCall { call: self.call.if_version(version), ..self }
    }

    pub fn set(self, value: &V) -> impl Future<Output = Result<()>> + Send + 'static {
        let written = self.put(value, Put::Always);
        async move { written.await.map(drop) }
    }

    /// Writes only when the key is not there, and says whether it did.
    pub fn create(self, value: &V) -> impl Future<Output = Result<bool>> + Send + 'static {
        let written = self.put(value, Put::OnlyNew);
        async move { written.await.map(|stamp| stamp.written) }
    }

    pub fn take(self) -> impl Future<Output = Result<Option<V>>> + Send + 'static {
        let refused = self.call.refuse_expiry("take");
        let (pool, (bucket, key, options)) = (self.pool, self.call.into_parts());
        let taking = refused.map(|()| taken(take(bucket, pool, key, options, decoded::<V>)));
        async move { taking?.await }
    }

    /// Removes the key and says whether a live key was there.
    pub fn delete(self) -> impl Future<Output = Result<bool>> + Send + 'static {
        let refused = self.call.refuse_expiry("delete");
        let (pool, (bucket, key, options)) = (self.pool, self.call.into_parts());
        let removed = refused.map(|()| remove(bucket, pool, key, options));
        async move { removed?.await }
    }

    /// Gives a live key the expiry `ttl` or `expires_at` named, keeping its
    /// value and version, and says whether it was there.
    pub fn expire(self) -> impl Future<Output = Result<bool>> + Send + 'static {
        let (bucket, key, options) = self.call.into_parts();
        expire(bucket, self.pool, key, options)
    }

    fn put(self, value: &V, put: Put) -> impl Future<Output = Result<Stamp>> + Send + 'static {
        let (bucket, key, options) = self.call.into_parts();
        write(bucket, self.pool, key, value, (options, put))
    }
}

impl<V> fmt::Debug for KeyCall<'_, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.call, f)
    }
}

/// A write of `value` under `key`, encoded now, as `put` says.
fn write<V: Value>(
    bucket: &crate::kv::Bucket<V>,
    pool: &Arc<Pool>,
    key: String,
    value: &V,
    write: (WriteOptions, Put),
) -> impl Future<Output = Result<Stamp>> + Send + 'static {
    let written = bucket.encode(&key, value).map(|raw| put(bucket, pool, key, (raw, write.0, write.1)));
    async move { written?.await }
}

/// Tries an update until its write is kept or `change` writes nothing: each
/// read as a get's under the tokens of the call that made it, `change` where
/// the future is polled, and each write queued as a set's.
async fn updated<V: Value>(
    bucket: crate::kv::Bucket<V>,
    pool: Arc<Pool>,
    tokens: Captured,
    key: String,
    mut change: impl FnMut(Option<V>) -> Option<V> + Send,
) -> Result<Option<V>> {
    let mut race = Race::default();
    loop {
        let found = tokens.run(None, || cell(&bucket, &pool, key.clone(), "an update")).await?;
        let (value, write) = match bucket.proposed(&key, found, &mut change)? {
            Proposed::Unchanged(current) => return Ok(current),
            Proposed::Write(value, write) => (value, write),
        };
        if kept(put(&bucket, &pool, key.clone(), write).await)? {
            return Ok(Some(value));
        }
        let timer = Arc::clone(bucket.scope.kv.store()?.timer());
        if !run::next_try(&mut race, timer, named(bucket.scope.shown_key(&key), "an update")).await? {
            return Err(bucket.raced(&key));
        }
    }
}

/// A take's value, of the type its bucket decoded it as.
async fn taken<V: Value>(taking: impl Future<Output = Result<Option<Decoded>>> + Send + 'static) -> Result<Option<V>> {
    taking.await?.map(typed).transpose()
}

// What follows is a bucket's calls whatever the type of its values: rows in,
// rows out, each compiled once, with the typed calls above a thin face over
// them. A type of value a program keeps adds its encoding and no copy of these.

/// A key's row, read on the pool as a get reads it.
fn cell(
    bucket: &Core,
    pool: &Arc<Pool>,
    key: String,
    verb: &'static str,
) -> impl Future<Output = Result<Option<Cell>>> + Send + 'static + use<> {
    let bucket = bucket.clone();
    let what = named(bucket.scope.shown_key(&key), verb);
    run::point(pool, what, move || bucket.read_cell(&key))
}

fn has(bucket: &Core, pool: &Arc<Pool>, key: String) -> impl Future<Output = Result<bool>> + Send + 'static + use<> {
    let bucket = bucket.clone();
    let what = named(bucket.scope.shown_key(&key), "a has");
    run::point(pool, what, move || bucket.has(&key))
}

/// The cells of one page of a branch's own keys.
fn page(
    bucket: &Core,
    pool: &Arc<Pool>,
    limit: usize,
    after: Option<String>,
) -> impl Future<Output = Result<CellPage>> + Send + 'static + use<> {
    let bucket = bucket.clone();
    let what = named(bucket.scope.shown_branch(), "a page");
    run::read(pool, what, move || bucket.page(limit, after.as_deref()))
}

fn count(bucket: &Core, pool: &Arc<Pool>) -> impl Future<Output = Result<u64>> + Send + 'static + use<> {
    let bucket = bucket.clone();
    let what = named(bucket.scope.shown_branch(), "a count");
    run::read(pool, what, move || bucket.count())
}

fn clear(bucket: &Core, pool: &Arc<Pool>) -> impl Future<Output = Result<()>> + Send + 'static + use<> {
    let bucket = bucket.clone();
    let what = named(bucket.scope.shown_branch(), "a clear");
    run::write(pool, what, move |answer| bucket.clear_then(move |cleared| answer.send(cleared)))
}

fn reseal(bucket: &Core, pool: &Arc<Pool>) -> impl Future<Output = Result<u64>> + Send + 'static + use<> {
    let bucket = bucket.clone();
    let what = named(bucket.scope.shown_branch(), "a reseal");
    run::blocking(pool, None, what, move || bucket.reseal())
}

/// A write of a row under `key`, queued on the file's writer.
fn put(
    bucket: &Core,
    pool: &Arc<Pool>,
    key: String,
    write: (Raw, WriteOptions, Put),
) -> impl Future<Output = Result<Stamp>> + Send + 'static + use<> {
    let bucket = bucket.clone();
    let what = named(bucket.scope.shown_key(&key), "a write");
    let submit = move |answer: Answer<Stamp>| bucket.put_raw_then(&key, write, move |stamp| answer.send(stamp));
    run::write(pool, what, submit)
}

/// A take of `key` with `options`: the value `decode` reads inside its write.
fn take(
    bucket: &Core,
    pool: &Arc<Pool>,
    key: String,
    options: WriteOptions,
    decode: Decode,
) -> impl Future<Output = Result<Option<Decoded>>> + Send + 'static + use<> {
    let bucket = bucket.clone();
    let what = named(bucket.scope.shown_key(&key), "a take");
    run::write(pool, what, move |answer| bucket.take_then(&key, options, decode, move |taken| answer.send(taken)))
}

fn remove(
    bucket: &Core,
    pool: &Arc<Pool>,
    key: String,
    options: WriteOptions,
) -> impl Future<Output = Result<bool>> + Send + 'static + use<> {
    let bucket = bucket.clone();
    let what = named(bucket.scope.shown_key(&key), "a delete");
    run::write(pool, what, move |answer| bucket.remove_then(&key, options, move |found| answer.send(found)))
}

fn expire(
    bucket: &Core,
    pool: &Arc<Pool>,
    key: String,
    options: WriteOptions,
) -> impl Future<Output = Result<bool>> + Send + 'static + use<> {
    let bucket = bucket.clone();
    let what = named(bucket.scope.shown_key(&key), "an expire");
    run::write(pool, what, move |answer| bucket.expire_then(&key, options, move |found| answer.send(found)))
}

/// Every key of a branch, a page at a time: a `Stream` of entries, which
/// ends once the last page is read, or after the error that stopped it, a
/// store closed included.
pub struct All<V> {
    bucket: Bucket<V>,
    /// The tokens around the call that made the stream, which reach each
    /// page's read on the pool.
    tokens: Captured,
    page: std::vec::IntoIter<Entry<V>>,
    next: Option<String>,
    done: bool,
    /// The page read under way, which the stream's drop stops.
    reading: Option<PageRead<V>>,
}

type PageRead<V> = Pin<Box<dyn Future<Output = Result<Page<Entry<V>>>> + Send>>;

// No field is pinned: the page under way is boxed.
impl<V> Unpin for All<V> {}

impl<V: Value> futures_core::Stream for All<V> {
    type Item = Result<Entry<V>>;

    fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let all = self.get_mut();
        loop {
            if let Some(entry) = all.page.next() {
                return Poll::Ready(Some(Ok(entry)));
            }
            if all.done {
                return Poll::Ready(None);
            }
            let (bucket, tokens, after) = (&all.bucket, &all.tokens, all.next.as_deref());
            let reading =
                all.reading.get_or_insert_with(|| Box::pin(tokens.run(None, || bucket.list(PAGE_KEYS, after))));
            let Poll::Ready(read) = reading.as_mut().poll(context) else {
                return Poll::Pending;
            };
            all.reading = None;
            match read {
                Ok(page) => {
                    all.done = page.next.is_none();
                    all.next = page.next;
                    all.page = page.items.into_iter();
                }
                Err(error) => {
                    all.done = true;
                    return Poll::Ready(Some(Err(error)));
                }
            }
        }
    }
}

impl<V> fmt::Debug for All<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "All({:?})", self.bucket)
    }
}

#[cfg(test)]
#[path = "bucket_tests.rs"]
mod tests;
