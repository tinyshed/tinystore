use std::fmt;
use std::future::{Future, poll_fn};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;

use super::named;
use super::once::{Run, keep};
use crate::aio::outcomes::{Build, Spawn};
use crate::aio::run;
use crate::kv::{Fetched, Handed, Key, Value, WriteOptions};
use crate::outcomes::{Input, Shelf, Step};
use crate::pool::Pool;
use crate::{Error, Result};

/// Answers being opened with `fresh`, as [`crate::kv::FreshBuilder`] are,
/// and where their builds in the background run.
#[must_use = "once's answers open with open()"]
pub struct FreshBuilder<V> {
    builder: crate::kv::FreshBuilder<V>,
    pool: Arc<Pool>,
    spawn: Option<Spawn>,
}

impl<V: Value> FreshBuilder<V> {
    pub(super) fn new(builder: crate::kv::FreshBuilder<V>, pool: Arc<Pool>) -> Self {
        FreshBuilder { builder, pool, spawn: None }
    }

    /// How long an answer is kept from when it was made; a day unless said.
    pub fn keep(self, keep: Duration) -> Self {
        FreshBuilder { builder: self.builder.keep(keep), ..self }
    }

    /// Keeps every answer sealed with the store's encryption key, as
    /// [`crate::kv::OnceBuilder::encrypted`] says.
    pub fn encrypted(self) -> Self {
        FreshBuilder { builder: self.builder.encrypted(), ..self }
    }

    /// Where a build in the background runs: `.spawn(|build| { tokio::spawn(build); })`.
    /// A build dropped before its end keeps nothing and lets its key go.
    pub fn spawn(self, spawn: impl Fn(Build) + Send + Sync + 'static) -> Self {
        FreshBuilder { spawn: Some(Arc::new(spawn)), ..self }
    }

    /// Opens the answers: a plain call, made once at start. Without `spawn`
    /// it is `Invalid`, since a stale answer would have nowhere to be made.
    pub fn open(self) -> Result<Fresh<V>> {
        let once = self.builder.open()?;
        let Some(spawn) = self.spawn else {
            let shown = once.once().answers().scope.shown();
            return Err(Error::invalid("awaited answers opened with fresh and no spawn").within(shown));
        };
        Ok(Fresh { once, pool: self.pool, spawn })
    }
}

/// Once's answers opened with `fresh`, awaited: the same answers and terms
/// as [`crate::kv::Fresh`], whose builds in the background run where `spawn`
/// puts them.
///
/// ```no_run
/// # use std::time::Duration;
/// # async fn book(user: u64) -> tinystore::Result<String> { Ok(user.to_string()) }
/// # async fn example(store: tinystore::aio::Store) -> tinystore::Result<()> {
/// let books = store
///     .once::<String>("cabinet-books")
///     .fresh(Duration::from_mins(10))
///     .keep(Duration::from_hours(12))
///     .spawn(|build| drop(tokio::spawn(build)))
///     .open()?;
/// let answer = books.fetch(7, || book(7)).await?; // at once, stale or not, once one is kept
/// # Ok(())
/// # }
/// ```
pub struct Fresh<V> {
    once: crate::kv::Fresh<V>,
    pool: Arc<Pool>,
    spawn: Spawn,
}

impl<V: Value> Fresh<V> {
    /// The answer kept under `key`, with how old it is, or the answer of the
    /// future `work` gives once none is kept, as [`crate::kv::Fresh::fetch`]
    /// gives it. A kept answer older than `fresh` is answered at once,
    /// `stale`, and `work`'s future, given to `spawn`, makes the new one,
    /// unless a build of the key is under way or failed within its pause.
    pub fn fetch<K, E, W, F>(
        &self,
        key: K,
        work: W,
    ) -> impl Future<Output = Result<Fetched<V>, E>> + Send + use<K, V, E, W, F>
    where
        K: Key,
        E: From<Error> + Send + 'static,
        W: FnOnce() -> F + Send + 'static,
        F: Future<Output = Result<V, E>> + Send + 'static,
    {
        self.key(key).fetch(work)
    }

    /// A call on `key` with what it asks beside its function, as
    /// [`crate::kv::Fresh::key`] makes one.
    pub fn key(&self, key: impl Key) -> FreshCall<'_, V> {
        FreshCall { fresh: self, key: key.text().into_owned(), input: Ok(None) }
    }

    /// [`Fresh::fetch`]'s value alone.
    pub fn run<K, E, W, F>(&self, key: K, work: W) -> impl Future<Output = Result<V, E>> + Send + use<K, V, E, W, F>
    where
        K: Key,
        E: From<Error> + Send + 'static,
        W: FnOnce() -> F + Send + 'static,
        F: Future<Output = Result<V, E>> + Send + 'static,
    {
        let answer = self.fetch(key, work);
        async move { answer.await.map(|answer| answer.value) }
    }

    /// The answer kept under `key`, stale or not.
    pub fn get(&self, key: impl Key) -> impl Future<Output = Result<Option<V>>> + Send + 'static {
        let (once, key) = (self.once.clone(), key.text().into_owned());
        let what = named(self.once.once().answers().scope.shown_key(&key), "a get");
        run::point(&self.pool, what, move || once.get(&*key))
    }

    /// Forgets the answer kept under `key`; says whether there was one.
    pub fn delete(&self, key: impl Key) -> impl Future<Output = Result<bool>> + Send + 'static {
        let (answers, key) = (self.once.once().answers().clone(), key.text().into_owned());
        let what = named(answers.scope.shown_key(&key), "a delete");
        run::write(&self.pool, what, move |answer| {
            answers.remove_then(&key, WriteOptions::default(), move |found| answer.send(found));
        })
    }

    /// Removes every answer of this branch and of the branches under it, in
    /// one commit, as [`crate::kv::Fresh::clear`] does.
    pub fn clear(&self) -> impl Future<Output = Result<()>> + Send + 'static {
        let answers = self.once.once().answers().clone();
        let what = named(answers.scope.shown_branch(), "a clear");
        run::write(&self.pool, what, move |answer| answers.clear_then(move |cleared| answer.send(cleared)))
    }

    /// Seals again every answer an older key sealed, as
    /// [`crate::kv::Once::reseal`] does.
    pub fn reseal(&self) -> impl Future<Output = Result<u64>> + Send + 'static {
        let answers = self.once.once().answers().clone();
        let what = named(answers.scope.shown_branch(), "a reseal");
        run::blocking(&self.pool, None, what, move || answers.reseal())
    }

    /// The same answers seen from the branch `owner` names under these.
    pub fn under(&self, owner: impl Key) -> Fresh<V> {
        Fresh { once: self.once.under(owner), pool: Arc::clone(&self.pool), spawn: Arc::clone(&self.spawn) }
    }

    /// The same answers, for their blocking calls.
    pub fn blocking(&self) -> &crate::kv::Fresh<V> {
        &self.once
    }
}

/// A call of one key with what it asks beside its function, as
/// [`crate::kv::FreshCall`] is.
#[must_use = "a once's call does nothing until its run is awaited"]
pub struct FreshCall<'a, V> {
    fresh: &'a Fresh<V>,
    key: String,
    input: Result<Option<Input>>,
}

impl<V: Value> FreshCall<'_, V> {
    /// What the answer is made from, as [`crate::kv::OnceCall::input`] says:
    /// another input under a kept key is a `Conflict`.
    pub fn input(mut self, input: &(impl Serialize + ?Sized)) -> Self {
        let shown = || self.fresh.once.once().answers().scope.shown_key(&self.key);
        self.input = Input::of(input).map(Some).map_err(|error| error.within(shown()));
        self
    }

    /// [`FreshCall::fetch`]'s value alone.
    pub fn run<E, W, F>(self, work: W) -> impl Future<Output = Result<V, E>> + Send + use<V, E, W, F>
    where
        E: From<Error> + Send + 'static,
        W: FnOnce() -> F + Send + 'static,
        F: Future<Output = Result<V, E>> + Send + 'static,
    {
        let answer = self.fetch(work);
        async move { answer.await.map(|answer| answer.value) }
    }

    /// The answer kept under the key, or the one `work`'s future makes, as
    /// [`Fresh::fetch`] gives it.
    pub fn fetch<E, W, F>(self, work: W) -> impl Future<Output = Result<Fetched<V>, E>> + Send + use<V, E, W, F>
    where
        E: From<Error> + Send + 'static,
        W: FnOnce() -> F + Send + 'static,
        F: Future<Output = Result<V, E>> + Send + 'static,
    {
        let run = self.input.map(|input| Run::new(self.fresh.once.once(), &self.fresh.pool, (&self.key, input)));
        let spawn = Arc::clone(&self.fresh.spawn);
        async move {
            let run = run?;
            match run.settled().await? {
                Some(Step::Old(kept, mine)) => {
                    let answer = run.once().fetched(run.asked(), &kept)?;
                    run.asked().stale_answered();
                    if let Some(mine) = mine {
                        let handed = run.asked().handed(mine, Some(kept.version));
                        refresh(&run, &spawn, (handed, kept.version), work);
                    }
                    Ok(answer)
                }
                step => run.finished(step, work).await,
            }
        }
    }
}

impl<V> fmt::Debug for FreshCall<'_, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FreshCall({:?}, {:?})", self.fresh, self.key)
    }
}

/// Gives `spawn` the build `handed` makes behind a stale answer. It keeps its
/// answer, or, failed, keeps the stale one and holds off the next; dropped
/// before its end, or its stale answer deleted or cleared meanwhile, it keeps
/// nothing and lets the key go.
fn refresh<V, E, W, F>(run: &Run<V>, spawn: &Spawn, (handed, replaces): (Handed, i64), work: W)
where
    V: Value,
    E: Send + 'static,
    W: FnOnce() -> F + Send + 'static,
    F: Future<Output = Result<V, E>> + Send + 'static,
{
    let (once, pool) = (run.once().clone(), Arc::clone(run.pool()));
    spawn(Box::pin(async move {
        let what = named(handed.asked().shown(), "a stale answer read again");
        let asked = handed.asked().clone();
        if !run::point(&pool, what, move || Ok(asked.is_still_at(replaces))).await.unwrap_or(false) {
            return;
        }
        let mut function = pin!(failed_if_it_panics(&handed, work));
        let polled =
            poll_fn(|context| failed_if_it_panics(&handed, || handed.inside(|| function.as_mut().poll(context))));
        match polled.await {
            Ok(answer) => keep(&once, &pool, handed, &answer).await,
            Err(_) => handed.failed(),
        }
    }));
}

/// Runs a step of a build in the background: one that panics failed, and
/// holds off the next build for its pause, as a blocking build's panic does,
/// before the panic goes on to the runtime that polls it.
fn failed_if_it_panics<T>(handed: &Handed, step: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(step)).unwrap_or_else(|panic| {
        handed.failed();
        resume_unwind(panic)
    })
}

impl<V> Clone for Fresh<V> {
    fn clone(&self) -> Self {
        Fresh { once: self.once.clone(), pool: Arc::clone(&self.pool), spawn: Arc::clone(&self.spawn) }
    }
}

impl<V> fmt::Debug for Fresh<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.once, f)
    }
}

impl<V> fmt::Debug for FreshBuilder<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.builder, f)
    }
}

#[cfg(test)]
#[path = "fresh_tests.rs"]
mod tests;
