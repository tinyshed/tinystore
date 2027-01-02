use std::fmt;
use std::time::Duration;

use serde::Serialize;

use super::asked::{Asked, Handed, Kept};
use super::bucket::{Bucket, Expiry};
use super::fresh::FreshBuilder;
use super::path::Key;
use super::scope::{Kind, Scope};
#[cfg(any(feature = "replication", feature = "async"))]
use super::value::Raw;
use super::value::Value;
use crate::engine::Home;
#[cfg(feature = "sql")]
use crate::engine::SharedFile;
use crate::outcomes::{self, Asking, Input, Step};
use crate::{Error, Result, Store, Transaction};

/// How long an answer is kept unless `keep` says.
pub(super) const KEEP: Duration = Duration::from_secs(24 * 60 * 60);

/// Answers being opened: their name and type, how long one is kept, and
/// whether they are encrypted.
#[must_use = "once's answers open with open()"]
pub struct OnceBuilder<V> {
    home: Home,
    name: String,
    keep: Duration,
    encrypted: bool,
    _value: std::marker::PhantomData<fn() -> V>,
}

impl Store {
    /// Functions run once a key, their answers kept in the store's kv.db: a
    /// request sent twice gets the first one's answer instead of doing its work
    /// again, as an idempotency key promises.
    pub fn once<V: Value>(&self, name: &str) -> OnceBuilder<V> {
        OnceBuilder::new(Home::Store(self.clone()), name)
    }
}

impl<V> OnceBuilder<V> {
    fn new(home: Home, name: &str) -> Self {
        OnceBuilder { home, name: name.to_owned(), keep: KEEP, encrypted: false, _value: std::marker::PhantomData }
    }

    /// Answers kept in a file another engine lends, a database's.
    #[cfg(feature = "sql")]
    pub(crate) fn in_file(shared: std::sync::Arc<SharedFile>, name: &str) -> Self {
        OnceBuilder::new(Home::Shared(shared), name)
    }
}

impl<V: Value> OnceBuilder<V> {
    /// How long an answer is kept from when it was made; a day unless said.
    /// After that, a run of its key runs again.
    pub fn keep(mut self, keep: Duration) -> Self {
        self.keep = keep;
        self
    }

    /// Keeps every answer sealed with the store's encryption key, as an
    /// encrypted bucket keeps its values, for answers nobody should read in
    /// the file: a statement, a grade book. A name keeps whether it is
    /// encrypted: it opens the same way every time.
    ///
    /// ```no_run
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// let books = store.once::<String>("grade-books").encrypted().open()?;
    /// let book = books.run("student-1", || Ok::<_, tinystore::Error>("grades of student 1".to_owned()))?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn encrypted(mut self) -> Self {
        self.encrypted = true;
        self
    }

    /// How long an answer is answered without making a new one, shorter than
    /// `keep`: past it, the kept answer is answered at once and one new one
    /// is made in the background, as [`crate::kv::Fresh`] says.
    pub fn fresh(self, fresh: Duration) -> FreshBuilder<V> {
        FreshBuilder::new(self, fresh)
    }

    pub fn open(self) -> Result<Once<V>> {
        self.open_with(None)
    }

    /// Opens the answers, stale past `fresh` when it is given.
    pub(super) fn open_with(self, fresh: Option<Duration>) -> Result<Once<V>> {
        Ok(Once { answers: answers(&self.home, &self.name, (self.keep, fresh), self.encrypted)?, fresh })
    }
}

/// Once's answers as rows, for the wire: a client runs the function, and the
/// store keeps what it answered under the key for `keep`, stale past `fresh`,
/// sealed when they are encrypted.
#[cfg(any(feature = "wire", feature = "replication"))]
pub(crate) fn rows(
    home: &Home,
    name: &str,
    (keep, fresh): (Option<Duration>, Option<Duration>),
    encrypted: bool,
) -> Result<Bucket<()>> {
    answers(home, name, (keep.unwrap_or(KEEP), fresh), encrypted)
}

/// The bucket that keeps once's answers of a name, each for `keep`, sealed
/// when they are encrypted. A `fresh` of zero would answer every kept answer
/// stale, and one as long as `keep` never would.
fn answers<T>(
    home: &Home,
    name: &str,
    (keep, fresh): (Duration, Option<Duration>),
    encrypted: bool,
) -> Result<Bucket<T>> {
    let refused = |why: &str| Err(Error::invalid(why.to_owned()).within(format!("kv once {name}")));
    if keep.is_zero() {
        return refused("a keep of zero");
    }
    match fresh {
        Some(fresh) if fresh.is_zero() => return refused("a fresh of zero"),
        Some(fresh) if fresh >= keep => return refused("a fresh as long as its keep or longer"),
        _ => {}
    }
    let kind = if encrypted { Kind::EncryptedOnce } else { Kind::Once };
    Bucket::of(Scope::open(home, name, kind)?, Expiry::Ttl(keep))
}

/// An answer with how old it is: `stale` once it is older than the `fresh`
/// its answers opened with, and never for answers opened without one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched<V> {
    pub value: V,
    pub age: Duration,
    pub stale: bool,
}

/// What a run on a copy found at its home: the answer kept there, or the run
/// handed to this node by its token, which its keep names.
#[cfg(feature = "replication")]
pub(crate) enum AtHome<V> {
    Kept(V),
    Yours(u64),
}

/// Functions run at most once a key, their answers kept: a charge, an import,
/// a webhook's effect, done once however often the request arrives.
pub struct Once<V> {
    pub(super) answers: Bucket<V>,
    /// Set for the answers a [`crate::kv::Fresh`] holds.
    pub(super) fresh: Option<Duration>,
}

impl<V: Value> Once<V> {
    /// The same answers seen from the branch `owner` names under these.
    pub fn under(&self, owner: impl Key) -> Once<V> {
        Once { answers: self.answers.under(owner), fresh: self.fresh }
    }

    /// A call on `key` with what it asks beside its function, run by its last
    /// step: `charges.key(&request).input(&body).run(|| charge(&body))`.
    pub fn key(&self, key: impl Key) -> OnceCall<'_, V> {
        OnceCall::new(self, None, key.text().into_owned())
    }

    /// [`Once::run`]'s answer with how old it is: no older than `keep`, and
    /// never stale, since these answers were opened without `fresh`.
    ///
    /// ```no_run
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// let charges = store.once::<String>("charges").open()?;
    /// let receipt = charges.fetch("key-7f", || Ok::<_, tinystore::Error>("receipt 1".to_owned()))?;
    /// println!("{} made {:?} ago", receipt.value, receipt.age);
    /// # Ok(())
    /// # }
    /// ```
    pub fn fetch<E: From<Error>>(&self, key: impl Key, work: impl FnOnce() -> Result<V, E>) -> Result<Fetched<V>, E> {
        self.key(key).fetch(work)
    }

    /// The answer kept under `key`, or `work`'s, which is then kept.
    ///
    /// While another run of the key is under way, in this process or through
    /// its server, this one waits for it and returns its answer. An error keeps
    /// nothing, so the next run runs again; an answer meant to be kept, a card
    /// declined, is a value rather than an error. An answer that could not be
    /// kept is still returned, to this caller and to those that waited for this
    /// run, and the failure logged.
    pub fn run<E: From<Error>>(&self, key: impl Key, work: impl FnOnce() -> Result<V, E>) -> Result<V, E> {
        self.fetch(key, work).map(|answer| answer.value)
    }

    /// The call of `key` made from `input`, as the runs of the file ask it.
    pub(crate) fn asked(&self, key: &str, input: Option<Input>) -> Asked {
        Asked { answers: self.answers.untyped(), key: key.to_owned(), fresh: self.fresh, input }
    }

    /// What the call came to, after it waited for as long as its key was
    /// another's: none on a copy that holds no answer, whose home holds the key.
    pub(super) fn settled(asked: &Asked) -> Result<Option<Step<Asked>>> {
        let asking = Asking::here(asked.input);
        #[cfg(feature = "replication")]
        if asked.answers.is_copy() {
            return outcomes::kept(asked, &asking);
        }
        outcomes::settle(asked, &asking).map(|(step, _)| Some(step))
    }

    /// The call's answer: the one it came to, or `work`'s, which is then kept.
    pub(super) fn finished<E: From<Error>>(
        &self,
        asked: &Asked,
        step: Option<Step<Asked>>,
        work: impl FnOnce() -> Result<V, E>,
    ) -> Result<Fetched<V>, E> {
        let mine = match step {
            Some(Step::Kept(kept) | Step::Old(kept, _)) => return Ok(self.fetched(asked, &kept)?),
            Some(Step::Told(raw)) => return Ok(made(super::bucket::decode(&raw)?)),
            Some(Step::Yours(mine)) => mine,
            #[cfg(feature = "replication")]
            None => return self.run_at_home(asked, work).map(made),
            _ => return Err(Error::internal("a run of once neither waited nor came to an end").into()),
        };
        let handed = asked.handed(mine, None);
        let answer = handed.inside(work).inspect_err(|_| handed.failed())?;
        self.keep(handed, &answer);
        Ok(made(answer))
    }

    /// Keeps `answer` and lets its key go.
    pub(super) fn keep(&self, handed: Handed, answer: &V) {
        match self.answers.encode(&handed.asked.key, answer) {
            Ok(raw) => handed.keep(Some(raw)),
            Err(error) => handed.not_encoded(&error),
        }
    }

    /// A kept answer, how old it is and whether it is stale.
    pub(crate) fn fetched(&self, asked: &Asked, kept: &Kept) -> Result<Fetched<V>> {
        let value = super::bucket::decode(&kept.raw);
        let value = value.map_err(|error| error.within(self.answers.scope.shown_key(&asked.key)))?;
        Ok(Fetched { value, age: kept.age, stale: kept.stale })
    }

    /// Removes every answer of this branch and of the branches under it, in
    /// one commit, so that the next run of each key runs again. A run under
    /// way meanwhile keeps its answer once it ends.
    pub fn clear(&self) -> Result<()> {
        self.answers.clear()
    }

    /// A run on a copy: its home holds the key, so that one run of it goes
    /// on across every node, and keeps what this one answered.
    #[cfg(feature = "replication")]
    fn run_at_home<E: From<Error>>(&self, asked: &Asked, work: impl FnOnce() -> Result<V, E>) -> Result<V, E> {
        let token = match self.claim_at_home(asked)? {
            AtHome::Kept(answer) => return Ok(answer),
            AtHome::Yours(token) => token,
        };
        let answer = work();
        let raw = match &answer {
            Ok(value) => Some(self.answers.encode(&asked.key, value)?),
            Err(_) => None,
        };
        self.keep_at_home(&asked.key, token, raw);
        answer
    }

    /// Claims the call's key at the home of the copy these answers are kept
    /// in, and waits for its answer.
    #[cfg(feature = "replication")]
    pub(crate) fn claim_at_home(&self, asked: &Asked) -> Result<AtHome<V>> {
        match self.answers.once_claim(&asked.key, asked.input)? {
            super::forward::Claimed::Kept(raw) => Ok(AtHome::Kept(super::bucket::decode(&raw)?)),
            super::forward::Claimed::Yours(token) => Ok(AtHome::Yours(token)),
        }
    }

    /// Keeps at the home what the run it handed over by `token` answered,
    /// none when its function failed, and lets the key go there; a keep that
    /// failed is logged, and the next run of the key runs again.
    #[cfg(feature = "replication")]
    pub(crate) fn keep_at_home(&self, key: &str, token: u64, raw: Option<Raw>) {
        if let Err(error) = self.answers.once_keep(key, token, raw) {
            tracing::warn!(
                target: "tinystore",
                %error,
                "a once answer was not kept at its home; the next run of its key runs again",
            );
        }
    }

    /// The bucket that keeps the answers, for the async API's calls.
    #[cfg(feature = "async")]
    pub(crate) fn answers(&self) -> &Bucket<V> {
        &self.answers
    }

    /// The answer a run could not keep, as the runs that waited for it get it.
    #[cfg(feature = "async")]
    pub(crate) fn unkept(&self, raw: &Raw) -> Result<V> {
        super::bucket::decode(raw)
    }

    /// The answer kept under `key`.
    pub fn get(&self, key: impl Key) -> Result<Option<V>> {
        let asked = self.asked(&key.text(), None);
        asked.kept()?.map(|kept| self.fetched(&asked, &kept)).transpose().map(|found| found.map(|found| found.value))
    }

    /// Seals again with the store's sealing key every answer of this branch,
    /// and of the branches under it, that an older key sealed, and says how
    /// many, as [`Bucket::reseal`] does an encrypted bucket's values; answers
    /// opened without `encrypted` are `Invalid`.
    pub fn reseal(&self) -> Result<u64> {
        self.answers.reseal()
    }

    /// Forgets the answer kept under `key`, so that the next run runs again;
    /// says whether there was one.
    pub fn delete(&self, key: impl Key) -> Result<bool> {
        self.answers.delete(key)
    }
}

/// A call of one key with what it asks beside its function:
/// `charges.key(&request).input(&body).run(|| charge(&body))`.
#[must_use = "a once's call does nothing until its run"]
pub struct OnceCall<'a, V> {
    once: &'a Once<V>,
    tx: Option<&'a Transaction<'a>>,
    key: String,
    input: Result<Option<Input>>,
}

impl<'a, V: Value> OnceCall<'a, V> {
    pub(super) fn new(once: &'a Once<V>, tx: Option<&'a Transaction<'a>>, key: String) -> Self {
        OnceCall { once, tx, key, input: Ok(None) }
    }

    /// What the answer is made from, a request's body: a digest of its JSON is
    /// kept beside the answer, never the body. A call of the key with another
    /// input is a `Conflict` while the answer is kept, and while the first is
    /// still running, so that a client that sends another request under an old
    /// key is told so. The order of a map's keys does not matter; an answer
    /// kept without an input answers any.
    ///
    /// ```no_run
    /// # #[derive(serde::Serialize)]
    /// # struct Order { item: String }
    /// # fn place(order: &Order) -> tinystore::Result<i64> { Ok(order.item.len() as i64) }
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// # let (key, order) = ("key-7f", Order { item: "lamp".into() });
    /// let answers = store.once::<i64>("orders").open()?;
    /// let id = answers.key(key).input(&order).run(|| place(&order))?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn input(mut self, input: &(impl Serialize + ?Sized)) -> Self {
        self.input =
            Input::of(input).map(Some).map_err(|error| error.within(self.once.answers.scope.shown_key(&self.key)));
        self
    }

    /// The answer kept under the key, or `work`'s, as [`Once::run`] gives it.
    pub fn run<E: From<Error>>(self, work: impl FnOnce() -> Result<V, E>) -> Result<V, E> {
        self.fetch(work).map(|answer| answer.value)
    }

    /// [`OnceCall::run`]'s answer with how old it is.
    pub fn fetch<E: From<Error>>(self, work: impl FnOnce() -> Result<V, E>) -> Result<Fetched<V>, E> {
        let asked = self.once.asked(&self.key, self.input?);
        if let Some(tx) = self.tx {
            return super::once_tx::run(tx, self.once, &asked, work);
        }
        let step = Once::<V>::settled(&asked)?;
        self.once.finished(&asked, step, work)
    }
}

impl<V> fmt::Debug for OnceCall<'_, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "OnceCall({})", self.once.answers.scope.shown_key(&self.key))
    }
}

impl<V> Clone for Once<V> {
    fn clone(&self) -> Self {
        Once { answers: self.answers.clone(), fresh: self.fresh }
    }
}

/// An answer just made, or one a run made could not keep.
pub(crate) fn made<V>(value: V) -> Fetched<V> {
    Fetched { value, age: Duration::ZERO, stale: false }
}

impl<V> fmt::Debug for Once<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Once({:?})", self.answers.scope)
    }
}

impl<V> fmt::Debug for OnceBuilder<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "OnceBuilder({})", self.name)
    }
}

#[cfg(test)]
#[path = "once_tests.rs"]
mod tests;
