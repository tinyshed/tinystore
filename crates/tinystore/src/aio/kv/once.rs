use std::fmt;
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;

use super::fresh::FreshBuilder;
use super::named;
use crate::aio::outcomes::Call;
use crate::aio::{Store, run};
use crate::cancel;
use crate::kv::{Asked, Fetched, Handed, Key, Value, WriteOptions, made};
use crate::outcomes::{Asking, Input, Step};
use crate::pool::Pool;
use crate::{Error, Result};

/// Answers being opened, as [`crate::kv::OnceBuilder`] are: their name and
/// type, and how long one is kept.
#[must_use = "once's answers open with open()"]
pub struct OnceBuilder<V> {
    builder: crate::kv::OnceBuilder<V>,
    pool: Arc<Pool>,
}

impl Store {
    /// Functions run once a key, their answers kept in the store's kv.db, as
    /// [`crate::Store::once`] keeps them, the functions here async.
    pub fn once<V: Value>(&self, name: &str) -> OnceBuilder<V> {
        OnceBuilder { builder: self.blocking().once(name), pool: Arc::clone(self.pool()) }
    }
}

impl<V> OnceBuilder<V> {
    /// The answers `builder` opens, their calls run on `pool`.
    #[cfg(feature = "sql")]
    pub(crate) fn new(builder: crate::kv::OnceBuilder<V>, pool: Arc<Pool>) -> Self {
        OnceBuilder { builder, pool }
    }
}

impl<V: Value> OnceBuilder<V> {
    /// How long an answer is kept from when it was made; a day unless said.
    pub fn keep(self, keep: Duration) -> Self {
        OnceBuilder { builder: self.builder.keep(keep), ..self }
    }

    /// Keeps every answer sealed with the store's encryption key, as
    /// [`crate::kv::OnceBuilder::encrypted`] says.
    pub fn encrypted(self) -> Self {
        OnceBuilder { builder: self.builder.encrypted(), ..self }
    }

    /// How long an answer is answered without making a new one, shorter than
    /// `keep`, as [`crate::kv::OnceBuilder::fresh`] says; awaited answers
    /// opened so also take where their builds in the background run.
    pub fn fresh(self, fresh: Duration) -> FreshBuilder<V> {
        FreshBuilder::new(self.builder.fresh(fresh), self.pool)
    }

    /// Opens the answers: a plain call, made once at start.
    pub fn open(self) -> Result<Once<V>> {
        Ok(Once { once: self.builder.open()?, pool: self.pool })
    }
}

/// Functions run at most once a key, their answers kept, the functions
/// async: the same answers as [`crate::kv::Once`], whose runs and those of
/// the blocking API wait for one another.
pub struct Once<V> {
    once: crate::kv::Once<V>,
    pool: Arc<Pool>,
}

impl<V: Value> Once<V> {
    /// The answer kept under `key`, or the answer of the future `work`
    /// gives, which is then kept, as [`crate::kv::Once::run`] keeps it:
    ///
    /// ```no_run
    /// # async fn charge(order: &str) -> tinystore::Result<String> { Ok(order.to_owned()) }
    /// # async fn example(store: tinystore::aio::Store) -> tinystore::Result<()> {
    /// let charges = store.once::<String>("charges").open()?;
    /// let order = "order-7".to_owned();
    /// let receipt = charges.run("key-7f", || charge(&order)).await?; // charged once, however often it is sent
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// While another run of the key is under way, in this process or through
    /// its server, this one waits for it with no thread held, and returns its
    /// answer. On a node that copies kv.db, the run claims its key at the
    /// file's home, which waits for the run under way there, and this run
    /// waits for the home's answer on a thread of its own.
    ///
    /// `work` is called once the key is claimed, and its future is polled
    /// inside this one's. The future is `Send`, and `'static` when `key`,
    /// `work` and its future are, as `tokio::spawn` asks.
    ///
    /// Dropped while it waits, the run leaves and nothing changes; while its
    /// function runs, the key is let go and nothing is kept, so the next run
    /// runs again; once the function answered, its answer is kept all the
    /// same and the key let go after it. A run of a key inside its own run,
    /// awaited or blocking, is `Invalid`.
    pub fn run<K, E, W, F>(&self, key: K, work: W) -> impl Future<Output = Result<V, E>> + Send + use<K, V, E, W, F>
    where
        K: Key,
        E: From<Error> + Send,
        W: FnOnce() -> F + Send,
        F: Future<Output = Result<V, E>> + Send,
    {
        let answer = self.fetch(key, work);
        async move { answer.await.map(|answer| answer.value) }
    }

    /// [`Once::run`]'s answer with how old it is, as
    /// [`crate::kv::Once::fetch`] gives it.
    pub fn fetch<K, E, W, F>(
        &self,
        key: K,
        work: W,
    ) -> impl Future<Output = Result<Fetched<V>, E>> + Send + use<K, V, E, W, F>
    where
        K: Key,
        E: From<Error> + Send,
        W: FnOnce() -> F + Send,
        F: Future<Output = Result<V, E>> + Send,
    {
        self.key(key).fetch(work)
    }

    /// A call on `key` with what it asks beside its function, as
    /// [`crate::kv::Once::key`] makes one:
    /// `charges.key(&request).input(&body).run(|| charge(&body)).await`.
    pub fn key(&self, key: impl Key) -> OnceCall<'_, V> {
        OnceCall { once: self, key: key.text().into_owned(), input: Ok(None) }
    }

    /// The answer kept under `key`.
    pub fn get(&self, key: impl Key) -> impl Future<Output = Result<Option<V>>> + Send + 'static {
        let (once, key) = (self.once.clone(), key.text().into_owned());
        let what = named(once.answers().scope.shown_key(&key), "a get");
        run::point(&self.pool, what, move || once.get(&*key))
    }

    /// Forgets the answer kept under `key`, so that the next run runs again;
    /// says whether there was one.
    pub fn delete(&self, key: impl Key) -> impl Future<Output = Result<bool>> + Send + 'static {
        let (answers, key) = (self.once.answers().clone(), key.text().into_owned());
        let what = named(answers.scope.shown_key(&key), "a delete");
        run::write(&self.pool, what, move |answer| {
            answers.remove_then(&key, WriteOptions::default(), move |found| answer.send(found));
        })
    }

    /// Removes every answer of this branch and of the branches under it, in
    /// one commit, as [`crate::kv::Once::clear`] does.
    pub fn clear(&self) -> impl Future<Output = Result<()>> + Send + 'static {
        let answers = self.once.answers().clone();
        let what = named(answers.scope.shown_branch(), "a clear");
        run::write(&self.pool, what, move |answer| answers.clear_then(move |cleared| answer.send(cleared)))
    }

    /// Seals again every answer an older key sealed, as
    /// [`crate::kv::Once::reseal`] does.
    pub fn reseal(&self) -> impl Future<Output = Result<u64>> + Send + 'static {
        let answers = self.once.answers().clone();
        let what = named(answers.scope.shown_branch(), "a reseal");
        run::blocking(&self.pool, None, what, move || answers.reseal())
    }

    /// The same answers seen from the branch `owner` names under these.
    pub fn under(&self, owner: impl Key) -> Once<V> {
        Once { once: self.once.under(owner), pool: Arc::clone(&self.pool) }
    }

    /// The same answers, for their blocking calls.
    pub fn blocking(&self) -> &crate::kv::Once<V> {
        &self.once
    }
}

/// A call of one key with what it asks beside its function, as
/// [`crate::kv::OnceCall`] is.
#[must_use = "a once's call does nothing until its run is awaited"]
pub struct OnceCall<'a, V> {
    once: &'a Once<V>,
    key: String,
    input: Result<Option<Input>>,
}

impl<V: Value> OnceCall<'_, V> {
    /// What the answer is made from, as [`crate::kv::OnceCall::input`] says:
    /// another input under a kept key is a `Conflict`.
    pub fn input(mut self, input: &(impl Serialize + ?Sized)) -> Self {
        let shown = || self.once.once.answers().scope.shown_key(&self.key);
        self.input = Input::of(input).map(Some).map_err(|error| error.within(shown()));
        self
    }

    /// The answer kept under the key, or the one the future `work` gives
    /// makes, as [`Once::run`] gives it.
    pub fn run<E, W, F>(self, work: W) -> impl Future<Output = Result<V, E>> + Send + use<V, E, W, F>
    where
        E: From<Error> + Send,
        W: FnOnce() -> F + Send,
        F: Future<Output = Result<V, E>> + Send,
    {
        let answer = self.fetch(work);
        async move { answer.await.map(|answer| answer.value) }
    }

    /// [`OnceCall::run`]'s answer with how old it is.
    pub fn fetch<E, W, F>(self, work: W) -> impl Future<Output = Result<Fetched<V>, E>> + Send + use<V, E, W, F>
    where
        E: From<Error> + Send,
        W: FnOnce() -> F + Send,
        F: Future<Output = Result<V, E>> + Send,
    {
        let run = self.input.map(|input| Run::new(&self.once.once, &self.once.pool, (&self.key, input)));
        async move {
            let run = run?;
            let step = run.settled().await?;
            run.finished(step, work).await
        }
    }
}

impl<V> fmt::Debug for OnceCall<'_, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "OnceCall({:?}, {:?})", self.once, self.key)
    }
}

/// One run of a key: what its steps share.
pub(super) struct Run<V> {
    once: crate::kv::Once<V>,
    call: Call<Asked>,
}

impl<V: Value> Run<V> {
    /// A run made on this thread: what function it is made in, and the tokens
    /// around it, are this thread's, and its steps run on the pool's.
    pub(super) fn new(once: &crate::kv::Once<V>, pool: &Arc<Pool>, (key, input): (&str, Option<Input>)) -> Run<V> {
        let (shelf, pool) = (once.asked(key, input), Arc::clone(pool));
        let call = Call { shelf, asking: Asking::here(input), pool, tokens: cancel::captured() };
        Run { once: once.clone(), call }
    }

    /// What the run came to, after it waited for as long as its key was
    /// another's: none on a copy that holds no answer, whose home holds the
    /// key.
    pub(super) async fn settled(&self) -> Result<Option<Step<Asked>>> {
        #[cfg(feature = "replication")]
        if self.once.answers().is_copy() {
            return self.call.kept().await;
        }
        self.call.settle().await.map(|(step, _)| Some(step))
    }

    /// The run's answer: the one it came to, or the one the future `work`
    /// gives makes, which is then kept.
    pub(super) async fn finished<E, W, F>(self, step: Option<Step<Asked>>, work: W) -> Result<Fetched<V>, E>
    where
        E: From<Error>,
        W: FnOnce() -> F,
        F: Future<Output = Result<V, E>>,
    {
        let mine = match step {
            Some(Step::Kept(kept) | Step::Old(kept, _)) => return Ok(self.once.fetched(&self.call.shelf, &kept)?),
            Some(Step::Told(raw)) => return Ok(made(self.once.unkept(&raw)?)),
            Some(Step::Yours(mine)) => mine,
            #[cfg(feature = "replication")]
            None => return self.at_home(work).await.map(made),
            _ => return Err(Error::internal("a run of once neither waited nor came to an end").into()),
        };
        let handed = self.call.shelf.handed(mine, None);
        let mut function = pin!(work());
        match poll_fn(|context| handed.inside(|| function.as_mut().poll(context))).await {
            Ok(answer) => {
                keep(&self.once, &self.call.pool, handed, &answer).await;
                Ok(made(answer))
            }
            Err(error) => {
                handed.failed();
                Err(error)
            }
        }
    }

    pub(super) fn once(&self) -> &crate::kv::Once<V> {
        &self.once
    }

    pub(super) fn pool(&self) -> &Arc<Pool> {
        &self.call.pool
    }

    pub(super) fn asked(&self) -> &Asked {
        &self.call.shelf
    }

    #[cfg(feature = "replication")]
    fn shown_key(&self) -> String {
        self.once.answers().scope.shown_key(&self.call.shelf.key)
    }
}

/// Keeps `answer` under the key `handed` holds, and lets the key go once it is
/// kept. A keep queued commits whether or not the run's future is still
/// awaited; one that failed is logged, and the run still returns its answer,
/// as a blocking run does.
pub(super) fn keep<V: Value>(
    once: &crate::kv::Once<V>,
    pool: &Arc<Pool>,
    handed: Handed,
    answer: &V,
) -> impl Future<Output = ()> + Send + 'static {
    let key = handed.asked().key.clone();
    let kept = match once.answers().encode(&key, answer) {
        Ok(raw) => {
            let what = named(once.answers().scope.shown_key(&key), "a keep");
            Some(run::write(pool, what, move |done| handed.keep_then(raw, move || done.send(Ok(())))))
        }
        Err(error) => {
            handed.not_encoded(&error);
            None
        }
    };
    async move {
        if let Some(kept) = kept {
            let _ = kept.await;
        }
    }
}

/// A run on a node that copies kv.db: its home holds the key, so that one run
/// of it goes on across every node, and keeps what this one answered. Each
/// call to the home blocks on its answer, so it runs on a thread of its own:
/// a claim waits there for the run under way, up to 25 s, and sixteen such
/// claims would hold every thread of the store's pool.
#[cfg(feature = "replication")]
impl<V: Value> Run<V> {
    async fn at_home<E, W, F>(self, work: W) -> Result<V, E>
    where
        E: From<Error>,
        W: FnOnce() -> F,
        F: Future<Output = Result<V, E>>,
    {
        let held = match self.claim_at_home().await? {
            AtHome::Kept(answer) => return Ok(answer),
            AtHome::Held(held) => held,
        };
        let answer = work().await;
        let raw = match &answer {
            Ok(value) => Some(self.once.answers().encode(&self.call.shelf.key, value)?),
            Err(_) => None,
        };
        held.keep(named(self.shown_key(), "a keep at home"), raw).await;
        answer
    }

    /// Claims the key at the home. A run the home handed over once this
    /// future was gone goes back to it, nothing kept, as the claim it came in
    /// drops.
    fn claim_at_home(&self) -> impl Future<Output = Result<AtHome<V>>> + Send + 'static {
        let what = named(self.shown_key(), "a run claimed at home");
        let (once, asked) = (self.once.clone(), self.call.shelf.clone());
        run::passed_on(what, move || {
            let held = |token| HeldAtHome { once: Some(once.clone()), key: asked.key.clone(), token };
            once.claim_at_home(&asked).map(|claimed| match claimed {
                crate::kv::AtHome::Kept(answer) => AtHome::Kept(answer),
                crate::kv::AtHome::Yours(token) => AtHome::Held(held(token)),
            })
        })
    }
}

/// What a run on a copy found at its home: the answer kept there, or the run
/// handed to this node.
#[cfg(feature = "replication")]
enum AtHome<V: Value> {
    Kept(V),
    Held(HeldAtHome<V>),
}

/// A run its home handed to this node: given back with nothing kept, from a
/// thread of its own, should it be dropped before it keeps an answer.
#[cfg(feature = "replication")]
struct HeldAtHome<V: Value> {
    /// None once kept.
    once: Option<crate::kv::Once<V>>,
    key: String,
    token: u64,
}

#[cfg(feature = "replication")]
impl<V: Value> HeldAtHome<V> {
    /// Keeps `raw` at the home, none when the run's function failed; once
    /// polled, the keep runs to its end.
    fn keep(mut self, what: String, raw: Option<crate::kv::Raw>) -> impl Future<Output = ()> + Send + 'static {
        let (once, key, token) = (self.once.take(), self.key.clone(), self.token);
        let kept = run::passed_on(what, move || {
            if let Some(once) = once {
                once.keep_at_home(&key, token, raw);
            }
            Ok(())
        });
        async move {
            let _ = kept.await;
        }
    }
}

#[cfg(feature = "replication")]
impl<V: Value> Drop for HeldAtHome<V> {
    fn drop(&mut self) {
        if let Some(once) = self.once.take() {
            let (key, token) = (std::mem::take(&mut self.key), self.token);
            if let Err(error) = run::own_thread(move || once.keep_at_home(&key, token, None)) {
                tracing::warn!(
                    target: "tinystore",
                    %error,
                    "a once run abandoned on a copy could not give its key back to the home, which holds it meanwhile",
                );
            }
        }
    }
}

impl<V> crate::transaction::sealed::Sealed for Once<V> {}

/// Awaited answers join a transaction as the blocking ones do:
/// `tx.with(&answers)` gives their blocking calls there.
impl<V: Value> crate::TxHandle for Once<V> {
    type InTx<'h>
        = crate::kv::TxOnce<'h, V>
    where
        Self: 'h;

    fn in_tx<'h>(&'h self, tx: &'h crate::Transaction<'h>) -> crate::kv::TxOnce<'h, V> {
        self.once.in_tx(tx)
    }
}

impl<V: Value> From<crate::kv::Once<V>> for Once<V> {
    /// The same answers, their calls awaited.
    fn from(once: crate::kv::Once<V>) -> Once<V> {
        let pool = once.answers().scope.pool();
        Once { once, pool }
    }
}

impl<V> Clone for Once<V> {
    fn clone(&self) -> Self {
        Once { once: self.once.clone(), pool: Arc::clone(&self.pool) }
    }
}

impl<V> fmt::Debug for Once<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.once, f)
    }
}

impl<V> fmt::Debug for OnceBuilder<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.builder, f)
    }
}

#[cfg(test)]
#[path = "once_tests.rs"]
mod tests;
