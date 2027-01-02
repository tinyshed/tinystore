//! Once's answers opened with `fresh`: an answer kept is answered at once
//! while a new one is made, and kept when the new one fails.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

use serde::Serialize;

use super::asked::{Asked, Handed, Kept};
use super::once::{Fetched, Once, OnceBuilder};
use super::path::Key;
use super::value::{Raw, Value};
use crate::outcomes::{Builds, Input, Mine, Step};
use crate::{Error, Result};

/// A stale answer, and the run that makes the next when it is the call's.
type Stale = (Kept, Option<Mine<Vec<u8>, Raw>>);

/// Answers being opened with `fresh`: their name and type, how long one is
/// answered without making a new one, and how long one is kept at all.
#[must_use = "once's answers open with open()"]
pub struct FreshBuilder<V> {
    once: OnceBuilder<V>,
    fresh: Duration,
}

impl<V: Value> FreshBuilder<V> {
    pub(super) fn new(once: OnceBuilder<V>, fresh: Duration) -> Self {
        FreshBuilder { once, fresh }
    }

    /// How long an answer is kept from when it was made; a day unless said.
    pub fn keep(self, keep: Duration) -> Self {
        FreshBuilder { once: self.once.keep(keep), ..self }
    }

    /// Keeps every answer sealed with the store's encryption key, as
    /// [`OnceBuilder::encrypted`] says.
    pub fn encrypted(self) -> Self {
        FreshBuilder { once: self.once.encrypted(), ..self }
    }

    /// Opens the answers; a `fresh` of zero, or as long as `keep` or longer,
    /// is `Invalid`.
    pub fn open(self) -> Result<Fresh<V>> {
        Ok(Fresh { once: self.once.open_with(Some(self.fresh))? })
    }
}

/// Once's answers, each answered as it is while younger than `fresh`, then
/// answered at once while one new answer is made in the background, until
/// `keep` ends:
///
/// ```no_run
/// # use std::time::Duration;
/// # fn book(user: u64) -> tinystore::Result<String> { Ok(user.to_string()) }
/// # fn main() -> tinystore::Result<()> {
/// # let store = tinystore::Store::open("data", Default::default())?;
/// let (fresh, keep) = (Duration::from_mins(10), Duration::from_hours(12));
/// let books = store.once::<String>("cabinet-books").fresh(fresh).keep(keep).open()?;
/// let user = 7;
/// let answer = books.fetch(user, move || book(user))?;
/// println!("{} made {:?} ago, stale: {}", answer.value, answer.age, answer.stale);
/// # Ok(())
/// # }
/// ```
///
/// | The kept answer            | What the caller gets | What is built                                |
/// |----------------------------|----------------------|----------------------------------------------|
/// | younger than `fresh`       | it, at once          | nothing                                      |
/// | between `fresh` and `keep` | it at once, stale    | one new answer in the background             |
/// | past `keep`, or none       | the new answer       | one, which every caller of the key waits for |
///
/// A build in the background runs on a thread the store keeps for them, four
/// at most at once and none of those its other calls run on, so its function
/// is `Send + 'static`; its answer replaces the kept one and starts both
/// terms again, and its error keeps the kept one until `keep` ends, while no
/// other build of its key starts for a tenth of `fresh`, a second at least
/// and a minute at most. One build of a key runs at a time across every
/// client of the store; on a node that copies kv.db, one a node.
pub struct Fresh<V> {
    once: Once<V>,
}

impl<V: Value> Fresh<V> {
    /// The answer kept under `key`, with how old it is, or `work`'s once
    /// none is kept, which is then kept, as [`Once::run`] keeps it. A kept
    /// answer older than `fresh` is answered at once, `stale`, and `work`
    /// makes the new one in the background, unless a build of the key is
    /// under way or failed within its pause.
    pub fn fetch<E, W>(&self, key: impl Key, work: W) -> Result<Fetched<V>, E>
    where
        E: From<Error> + Send + 'static,
        W: FnOnce() -> Result<V, E> + Send + 'static,
    {
        self.key(key).fetch(work)
    }

    /// A call on `key` with what it asks beside its function, run by its last
    /// step: `books.key(user).input(&term).fetch(move || book(user, term))`.
    pub fn key(&self, key: impl Key) -> FreshCall<'_, V> {
        FreshCall { fresh: self, key: key.text().into_owned(), input: Ok(None) }
    }

    /// [`Fresh::fetch`]'s value alone.
    pub fn run<E, W>(&self, key: impl Key, work: W) -> Result<V, E>
    where
        E: From<Error> + Send + 'static,
        W: FnOnce() -> Result<V, E> + Send + 'static,
    {
        self.fetch(key, work).map(|answer| answer.value)
    }

    /// The answer kept under `key`, stale or not.
    pub fn get(&self, key: impl Key) -> Result<Option<V>> {
        self.once.get(key)
    }

    /// Forgets the answer kept under `key`, so that the next run runs again;
    /// says whether there was one. A build of it in the background under way
    /// meanwhile keeps nothing.
    pub fn delete(&self, key: impl Key) -> Result<bool> {
        self.once.delete(key)
    }

    /// Removes every answer of this branch and of the branches under it, in
    /// one commit. A build in the background under way meanwhile keeps
    /// nothing; a run of a key that had none keeps its answer once it ends.
    pub fn clear(&self) -> Result<()> {
        self.once.clear()
    }

    /// Seals again with the store's sealing key every answer an older key
    /// sealed, as [`Once::reseal`] does.
    pub fn reseal(&self) -> Result<u64> {
        self.once.reseal()
    }

    /// The same answers seen from the branch `owner` names under these.
    pub fn under(&self, owner: impl Key) -> Fresh<V> {
        Fresh { once: self.once.under(owner) }
    }

    /// The answers, for the async API.
    #[cfg(feature = "async")]
    pub(crate) fn once(&self) -> &Once<V> {
        &self.once
    }

    /// The stale answer, while `work` makes the next when the call was handed
    /// the run behind it.
    fn served<E, W>(&self, asked: &Asked, (kept, mine): Stale, work: W) -> Result<Fetched<V>>
    where
        E: Send + 'static,
        W: FnOnce() -> Result<V, E> + Send + 'static,
    {
        let answer = self.once.fetched(asked, &kept)?;
        asked.stale_answered();
        if let Some(mine) = mine {
            self.refresh(asked.handed(mine, Some(kept.version)), kept.version, work);
        }
        Ok(answer)
    }

    /// Starts `work` on the store's build threads, where it makes the answer
    /// after the stale one it is `handed` behind, at the version `replaces`.
    fn refresh<E, W>(&self, handed: Handed, replaces: i64, work: W)
    where
        E: Send + 'static,
        W: FnOnce() -> Result<V, E> + Send + 'static,
    {
        let once = self.once.clone();
        // a store that closed lets the key go as the build drops unrun
        if let Ok(builds) = self.once.answers.scope.kv.store().and_then(|store| Builds::of(&store)) {
            builds.run(Box::new(move || {
                if !handed.asked().is_still_at(replaces) {
                    return;
                }
                match catch_unwind(AssertUnwindSafe(|| handed.inside(work))) {
                    Ok(Ok(answer)) => once.keep(handed, &answer),
                    _ => handed.failed(),
                }
            }));
        }
    }
}

/// A call of one key with what it asks beside its function, as
/// [`OnceCall`](super::OnceCall) is one of answers opened without `fresh`.
#[must_use = "a once's call does nothing until its run"]
pub struct FreshCall<'a, V> {
    fresh: &'a Fresh<V>,
    key: String,
    input: Result<Option<Input>>,
}

impl<V: Value> FreshCall<'_, V> {
    /// What the answer is made from, as [`OnceCall::input`](super::OnceCall::input)
    /// says: another input under a kept key is a `Conflict`.
    pub fn input(mut self, input: &(impl Serialize + ?Sized)) -> Self {
        let shown = || self.fresh.once.answers.scope.shown_key(&self.key);
        self.input = Input::of(input).map(Some).map_err(|error| error.within(shown()));
        self
    }

    /// [`FreshCall::fetch`]'s value alone.
    pub fn run<E, W>(self, work: W) -> Result<V, E>
    where
        E: From<Error> + Send + 'static,
        W: FnOnce() -> Result<V, E> + Send + 'static,
    {
        self.fetch(work).map(|answer| answer.value)
    }

    /// The answer kept under the key, or `work`'s, as [`Fresh::fetch`] gives
    /// it.
    pub fn fetch<E, W>(self, work: W) -> Result<Fetched<V>, E>
    where
        E: From<Error> + Send + 'static,
        W: FnOnce() -> Result<V, E> + Send + 'static,
    {
        let once = &self.fresh.once;
        let asked = once.asked(&self.key, self.input?);
        match Once::<V>::settled(&asked)? {
            Some(Step::Old(kept, mine)) => self.fresh.served(&asked, (kept, mine), work).map_err(E::from),
            step => once.finished(&asked, step, work),
        }
    }
}

impl<V> fmt::Debug for FreshCall<'_, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FreshCall({})", self.fresh.once.answers.scope.shown_key(&self.key))
    }
}

impl<V> Clone for Fresh<V> {
    fn clone(&self) -> Self {
        Fresh { once: self.once.clone() }
    }
}

impl<V> fmt::Debug for Fresh<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fresh({:?})", self.once)
    }
}

impl<V> fmt::Debug for FreshBuilder<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fresh{:?}", self.once)
    }
}

#[cfg(test)]
#[path = "fresh_tests.rs"]
mod tests;
