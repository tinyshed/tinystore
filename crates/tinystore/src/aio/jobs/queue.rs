use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};
use std::time::{Duration, SystemTime};

use futures_core::Stream;
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::run::Run;
use crate::jobs::{
    self, Change, Concurrency, Counts, Dedupe, Failed, Filter, Found, Gather, Gathered, Job, JobRef, Lease, Outcome,
    PastRun, Quiet, RunFilter, Took,
};
use crate::pool::Pool;
use crate::{ErrorKind, Page, Result, Transaction, TxHandle};

/// A queue being opened, as [`jobs::QueueBuilder`]: its name, its type, and
/// how it treats its jobs.
#[must_use = "a queue opens with open()"]
pub struct QueueBuilder<V> {
    builder: jobs::QueueBuilder<V>,
    pool: Arc<Pool>,
}

impl<V> fmt::Debug for QueueBuilder<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.builder, f)
    }
}

impl<V> QueueBuilder<V>
where
    V: Serialize + DeserializeOwned + Send + 'static,
{
    pub(crate) fn new(builder: jobs::QueueBuilder<V>, pool: Arc<Pool>) -> Self {
        QueueBuilder { builder, pool }
    }

    fn with(self, option: impl FnOnce(jobs::QueueBuilder<V>) -> jobs::QueueBuilder<V>) -> Self {
        QueueBuilder { builder: option(self.builder), pool: self.pool }
    }

    /// Runs a job gets before it fails for good, the first counted: 10.
    pub fn attempts(self, attempts: u32) -> Self {
        self.with(|builder| builder.attempts(attempts))
    }

    /// The wait before a retry: `initial`, doubling each time up to `max`, a
    /// tenth longer or shorter by the job: 1 s to 1 h.
    pub fn backoff(self, initial: Duration, max: Duration) -> Self {
        self.with(|builder| builder.backoff(initial, max))
    }

    /// How long one run may take before it is told to stop: a minute.
    pub fn timeout(self, timeout: Duration) -> Self {
        self.with(|builder| builder.timeout(timeout))
    }

    /// Jobs running at once across every worker of the store, `8`, or in all
    /// and in each group, `Concurrency::total(8).group(2)`. Without it each
    /// worker runs one at a time.
    pub fn concurrency(self, concurrency: impl Into<Concurrency>) -> Self {
        let concurrency = concurrency.into();
        self.with(|builder| builder.concurrency(concurrency))
    }

    /// Jobs started in any span of `per`: 30 a second, as an API's limit asks.
    /// It counts starts, retries among them, and lives in memory.
    pub fn rate(self, count: u32, per: Duration) -> Self {
        self.with(|builder| builder.rate(count, per))
    }

    /// Jobs of each group started in any span of `per`, beside the queue's
    /// `rate`: each account's own limit at a provider; see
    /// [`jobs::QueueBuilder::group_rate`].
    pub fn group_rate(self, count: u32, per: Duration) -> Self {
        self.with(|builder| builder.group_rate(count, per))
    }

    /// How long a done job keeps its id taken, so that adding it again adds
    /// nothing: a span, or a local calendar's day, week or month; see
    /// [`jobs::QueueBuilder::dedupe`].
    pub fn dedupe(self, dedupe: impl Into<Dedupe>) -> Self {
        self.with(|builder| builder.dedupe(dedupe))
    }

    /// How long a failed job stays, with its error, to be found and started
    /// again: a week; `Duration::ZERO` keeps it not at all.
    pub fn keep(self, span: Duration) -> Self {
        self.with(|builder| builder.keep(span))
    }

    /// The queue a job that failed for good is added to, in the commit that
    /// fails it; see [`jobs::QueueBuilder::failed_to`].
    pub fn failed_to(self, queue: &Queue<Failed<V>>) -> Self {
        self.with(|builder| builder.failed_to(&queue.queue))
    }

    /// How long a done job with an id is kept to be read, with its result: an
    /// hour for one with a result, unless this or `dedupe` says; see
    /// [`jobs::QueueBuilder::keep_done`].
    pub fn keep_done(self, span: Duration) -> Self {
        self.with(|builder| builder.keep_done(span))
    }

    /// Keeps each run of the queue's jobs for `span`, which [`Queue::runs`]
    /// reads; see [`jobs::QueueBuilder::keep_runs`].
    pub fn keep_runs(self, span: Duration) -> Self {
        self.with(|builder| builder.keep_runs(span))
    }

    /// The hours in which the queue's jobs do not run; see [`jobs::QueueBuilder::quiet`].
    pub fn quiet(self, quiet: Quiet) -> Self {
        self.with(|builder| builder.quiet(quiet))
    }

    /// Jobs that may wait; an add past it is a `limit`: ten million.
    pub fn max_waiting(self, jobs: u64) -> Self {
        self.with(|builder| builder.max_waiting(jobs))
    }

    /// Opens the queue, a plain call made once at start: the first open of
    /// the engine migrates jobs.db and gives back what a dead process held.
    pub fn open(self) -> Result<Queue<V>> {
        Ok(Queue { queue: self.builder.open()?, pool: self.pool })
    }
}

/// Jobs of one type in the order of their time, as [`jobs::Queue`], its
/// calls that wait awaited. A handle is cheap to clone and to keep.
pub struct Queue<V> {
    pub(super) queue: jobs::Queue<V>,
    pub(super) pool: Arc<Pool>,
}

impl<V> Clone for Queue<V> {
    fn clone(&self) -> Self {
        Queue { queue: self.queue.clone(), pool: Arc::clone(&self.pool) }
    }
}

impl<V> fmt::Debug for Queue<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.queue, f)
    }
}

impl<V> From<jobs::Queue<V>> for Queue<V> {
    /// The same queue, its calls awaited.
    fn from(queue: jobs::Queue<V>) -> Queue<V> {
        let pool = super::pool_of(&queue);
        Queue { queue, pool }
    }
}

impl<V> Queue<V> {
    /// The same queue, for its blocking calls.
    pub fn blocking(&self) -> &jobs::Queue<V> {
        &self.queue
    }
}

impl<V> Queue<V>
where
    V: Serialize + DeserializeOwned + Send + 'static,
{
    /// Adds a job that runs as soon as a worker is free, and answers once it
    /// is on disk; adds from many callers share a commit. Its write is queued
    /// at jobs.db's writer at the first poll, so a future polled once commits
    /// whether or not it is still awaited.
    pub fn add(&self, value: &V) -> impl Future<Output = Result<bool>> + Send + 'static {
        self.call().add(value)
    }

    /// Makes the job under `id` this value, due now, whatever it was; see
    /// [`JobCall::set`].
    pub fn set(&self, id: impl AsRef<str>, value: &V) -> impl Future<Output = Result<()>> + Send + 'static {
        self.id(id).set(value)
    }

    /// Gives the job under `id` this value when it is not running, the steps
    /// kept for the old one dropped with it, and says whether it did; see
    /// [`JobCall::update`].
    pub fn update(&self, id: impl AsRef<str>, value: &V) -> impl Future<Output = Result<bool>> + Send + 'static {
        self.id(id).update(value)
    }

    /// Adds the job under `id`, or brings the one there to this value, its
    /// time, attempts and steps as they were; see [`JobCall::upsert`].
    pub fn upsert(&self, id: impl AsRef<str>, value: &V) -> impl Future<Output = Result<bool>> + Send + 'static {
        self.id(id).upsert(value)
    }

    /// Gathers `items`, a list, into the job under `id`, which runs `settle`
    /// after the last gather and never later than `max` after the first; see
    /// [`jobs::JobCall::gather`].
    pub fn gather(
        &self,
        id: impl AsRef<str>,
        items: &V,
        gather: Gather,
    ) -> impl Future<Output = Result<Gathered>> + Send + 'static {
        self.id(id).gather(items, gather)
    }

    /// Takes a job, whatever its state, and says whether it was there: the
    /// job under an id, or a job a page gave, as [`jobs::Queue::cancel`]
    /// does. A running one's handler is told to stop: `run.stopped()` turns
    /// true, and what it returns settles nothing. A repeating job stops.
    pub fn cancel(&self, job: impl JobRef) -> impl Future<Output = Result<bool>> + Send + 'static {
        let (queue, which) = (self.queue.clone(), job.which());
        let what = match &which {
            Some(which) => format!("{queue:?}: {}: a cancel", which.describe()),
            None => format!("{queue:?}: a cancel"),
        };
        crate::aio::run::write(&self.pool, what, move |answer| match which {
            Some(which) => queue.cancel_then(which, move |found| answer.send(found)),
            None => answer.send(Ok(false)),
        })
    }

    /// Gives the job under `id` the answer `name`, which its run waits for with
    /// [`Run::wait_for`], and answers whether it is the one the job gets: the
    /// first counts. A job that is gone is `not_found`; see
    /// [`jobs::Queue::answer`].
    pub fn answer(
        &self,
        id: impl AsRef<str>,
        name: &str,
        answer: &impl Serialize,
    ) -> impl Future<Output = Result<bool>> + Send + 'static {
        let (queue, id, name) = (self.queue.clone(), id.as_ref().to_owned(), name.to_owned());
        let (what, encoded) = (format!("{queue:?}: id {id:?}: an answer"), jobs::answer_json(answer));
        crate::aio::run::write(&self.pool, what, move |answer| {
            queue.answer_then((id, name), encoded, move |taken| answer.send(taken));
        })
    }

    /// Settles the job under `id` whose state is unknown, as done or as not
    /// done, and answers whether it was unknown; see [`jobs::Queue::settle`].
    pub fn settle(&self, id: impl AsRef<str>, found: Found) -> impl Future<Output = Result<bool>> + Send + 'static {
        let (queue, id) = (self.queue.clone(), id.as_ref().to_owned());
        let (what, told) = (format!("{queue:?}: id {id:?}: a settlement"), found.told());
        crate::aio::run::write(&self.pool, what, move |answer| match told {
            Ok(told) => queue.settle_then(id, told, move |settled| answer.send(settled)),
            Err(error) => answer.send(Err(queue.fail(Some(&id), error))),
        })
    }

    /// The runs the queue's jobs made, the last started first, a page read on
    /// the store's pool; see [`jobs::Queue::runs`].
    pub fn runs(&self, filter: &RunFilter) -> impl Future<Output = Result<Page<PastRun>>> + Send + 'static {
        let (queue, filter) = (self.queue.clone(), filter.clone());
        crate::aio::run::read(&self.pool, format!("{queue:?}: its runs"), move || queue.runs(&filter))
    }

    /// How many jobs the queue holds in each state, from one snapshot, read on
    /// the store's pool; see [`jobs::Queue::counts`].
    pub fn counts(&self) -> impl Future<Output = Result<Counts>> + Send + 'static {
        let queue = self.queue.clone();
        crate::aio::run::read(&self.pool, format!("{queue:?}: a count"), move || queue.counts())
    }

    /// Where the job under `id` is, as [`jobs::Queue::get`] says; none for an
    /// id with no job. It reads on the store's pool, since it counts up to
    /// 10,000 jobs ahead of a waiting one.
    pub fn get(&self, id: impl AsRef<str>) -> impl Future<Output = Result<Option<Job<V>>>> + Send + 'static {
        let (queue, id) = (self.queue.clone(), id.as_ref().to_owned());
        crate::aio::run::read(&self.pool, format!("{queue:?}: id {id:?}: a get"), move || queue.get(&id))
    }

    /// A page of the queue's jobs, read on the store's pool; see [`Filter`].
    pub fn list(&self, filter: &Filter) -> impl Future<Output = Result<Page<Job<V>>>> + Send + 'static {
        let (queue, filter) = (self.queue.clone(), filter.clone());
        crate::aio::run::read(&self.pool, format!("{queue:?}: a list"), move || queue.list(&filter))
    }

    /// A page for a walk, read on the store's pool: a job whose value no
    /// longer reads is its error in its place.
    fn walked(&self, filter: &Filter) -> Reading<V> {
        let (queue, filter) = (self.queue.clone(), filter.clone());
        let page = move || queue.read_page(&filter).map(|page| (page.jobs, page.next));
        Box::pin(crate::aio::run::read(&self.pool, format!("{:?}: a list", self.queue), page))
    }

    /// Every job `filter` names, a page at a time, each page read on the
    /// store's pool once the one before is used up and nothing held between
    /// pages; a job written during the walk may or may not be met.
    pub fn all(&self, filter: Filter) -> All<V> {
        All { queue: self.clone(), filter: Some(filter), page: VecDeque::new(), reading: None }
    }

    /// A call on the job with this id; see [`JobCall`].
    pub fn id(&self, id: impl AsRef<str>) -> JobCall<'_, V> {
        JobCall { call: self.queue.id(id), queue: self }
    }

    pub fn at(&self, time: SystemTime) -> JobCall<'_, V> {
        JobCall { call: self.queue.at(time), queue: self }
    }

    pub fn delay(&self, span: Duration) -> JobCall<'_, V> {
        JobCall { call: self.queue.delay(span), queue: self }
    }

    pub fn group(&self, group: impl AsRef<str>) -> JobCall<'_, V> {
        JobCall { call: self.queue.group(group), queue: self }
    }

    pub fn keep(&self, span: Duration) -> JobCall<'_, V> {
        JobCall { call: self.queue.keep(span), queue: self }
    }

    fn call(&self) -> JobCall<'_, V> {
        JobCall { call: jobs::JobCall::new(&self.queue, None), queue: self }
    }

    /// Takes the next due job for a loop of the program's own, which settles
    /// it with [`Claimed::settle`]; none when nothing is due, never waiting
    /// for a job. Its lease is a write at jobs.db's writer, and a value kept
    /// in a row of its own is read after the commit, in the poll when a
    /// reader is idle. Dropped once its write was queued and before it
    /// answered, it gives the job back as a stopping worker does, due at once
    /// and its attempt not counted.
    pub fn claim(&self) -> impl Future<Output = Result<Option<Claimed<V>>>> + Send + 'static {
        let queue = self.clone();
        async move {
            loop {
                let (run, unhanded) = match queue.claim_one().await? {
                    Taken::Job(run, unhanded) => (run, unhanded),
                    Taken::More => continue,
                    Taken::Nothing => return Ok(None),
                };
                let value = run.value::<V>().await;
                // the claim's own from here: settled below, handed over, or left to its lease
                unhanded.handed();
                let value = match value {
                    Ok(value) => value,
                    Err(error) if error.kind() == ErrorKind::Invalid => {
                        Claimed { value: (), run }.settle(Outcome::fail_with(error.to_string())).await?;
                        continue;
                    }
                    Err(error) => return Err(queue.queue.fail(run.id(), error)),
                };
                if run.begin() {
                    return Ok(Some(Claimed { value, run }));
                }
                // a cancel took it as it was claimed
            }
        }
    }

    /// One claim's write, the job it takes held by what gives it back unless
    /// the claim hands it over.
    fn claim_one(&self) -> impl Future<Output = Result<Taken>> + Send + 'static + use<V> {
        let (claiming, giving, what) = (self.queue.clone(), self.clone(), format!("{:?}: a claim", self.queue));
        crate::aio::run::write(&self.pool, what, move |answer| {
            claiming.claim_then(move |took| answer.send(took.map(|took| Taken::of(&giving, took))));
        })
    }
}

/// What one claim's write took: a job, held until the claim hands it over;
/// none yet, though another claim may find one; or none.
enum Taken {
    Job(Run, Unhanded),
    More,
    Nothing,
}

impl Taken {
    fn of<V>(queue: &Queue<V>, took: Took) -> Taken {
        match took {
            Took::Job(lease) => {
                let run = Run::of(queue, lease);
                let unhanded = Unhanded::of(&run);
                Taken::Job(run, unhanded)
            }
            Took::More => Taken::More,
            Took::Nothing => Taken::Nothing,
        }
    }
}

/// Gives a claimed job back unless the claim says it handed it over, as a
/// stopping worker gives back one it had not begun (JOB-11): its claim's
/// future dropped first, before the answer came or after, lets the answer
/// go, and this with it.
struct Unhanded(Option<(Arc<Lease>, jobs::Settling, Arc<Pool>)>);

impl Unhanded {
    fn of(run: &Run) -> Unhanded {
        let back = jobs::Settling::given_back(&run.run);
        Unhanded(Some((Arc::clone(&run.run.lease), back, Arc::clone(&run.pool))))
    }

    fn handed(mut self) {
        self.0 = None;
    }
}

impl Drop for Unhanded {
    /// A job a cancel took settles nothing, as a worker's does not. The drop
    /// runs on the program's executor, or on the thread that answered the
    /// claim, so the give back's commit is led on the pool.
    fn drop(&mut self) {
        let Some((lease, back, pool)) = self.0.take() else { return };
        if !lease.cancelled() {
            crate::polled::leading_on(&crate::aio::run::lead_on(&pool), || back.submit(drop));
        }
    }
}

impl<V> crate::transaction::sealed::Sealed for Queue<V> {}

impl<V> TxHandle for Queue<V>
where
    V: Serialize + DeserializeOwned + Send + 'static,
{
    type InTx<'t>
        = jobs::TxQueue<'t, V>
    where
        Self: 't;

    /// The blocking [`jobs::TxQueue`]'s calls, inside a transaction's closure,
    /// which runs on the store's pool and must not wait for the program's
    /// awaits.
    fn in_tx<'t>(&'t self, tx: &'t Transaction<'t>) -> jobs::TxQueue<'t, V> {
        self.queue.in_tx(tx)
    }
}

/// A call on one job with what it asks beside its value, run by its last
/// step, as [`jobs::JobCall`]: `later.id(&key).at(nine_am).add(&draft).await`.
#[must_use = "a job's call runs at its last step: add, set or update"]
pub struct JobCall<'a, V> {
    call: jobs::JobCall<'a, V>,
    queue: &'a Queue<V>,
}

impl<V> fmt::Debug for JobCall<'_, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.call, f)
    }
}

impl<'a, V> JobCall<'a, V>
where
    V: Serialize + DeserializeOwned + Send + 'static,
{
    fn with(self, step: impl FnOnce(jobs::JobCall<'a, V>) -> jobs::JobCall<'a, V>) -> Self {
        JobCall { call: step(self.call), queue: self.queue }
    }

    /// The job's id, 1 to 1024 bytes of text: what finds it again, and what
    /// adds it once however many times its caller asks.
    pub fn id(self, id: impl AsRef<str>) -> Self {
        self.with(|call| call.id(id))
    }

    /// Runs the job at `time`; a time in the past runs it now.
    pub fn at(self, time: SystemTime) -> Self {
        self.with(|call| call.at(time))
    }

    /// Runs the job `span` from now.
    pub fn delay(self, span: Duration) -> Self {
        self.with(|call| call.delay(span))
    }

    /// The group whose running jobs the queue's concurrency bounds.
    pub fn group(self, group: impl AsRef<str>) -> Self {
        self.with(|call| call.group(group))
    }

    /// How long this job holds its id once done; see [`jobs::JobCall::dedupe`].
    pub fn dedupe(self, dedupe: impl Into<Dedupe>) -> Self {
        self.with(|call| call.dedupe(dedupe))
    }

    /// How long this job is kept once it failed for good; see [`jobs::JobCall::keep`].
    pub fn keep(self, span: Duration) -> Self {
        self.with(|call| call.keep(span))
    }

    /// The job leaves its queue `span` after its last write unless written
    /// again; see [`jobs::JobCall::ttl`].
    pub fn ttl(self, span: Duration) -> Self {
        self.with(|call| call.ttl(span))
    }

    /// The hours in which this job does not run, in the place of its queue's;
    /// see [`jobs::JobCall::quiet`].
    pub fn quiet(self, quiet: Quiet) -> Self {
        self.with(|call| call.quiet(quiet))
    }

    /// The job leaves its queue at `time`; see [`jobs::JobCall::expires_at`].
    pub fn expires_at(self, time: SystemTime) -> Self {
        self.with(|call| call.expires_at(time))
    }

    /// Repeats the job every `span`; see [`jobs::JobCall::every`].
    pub fn every(self, span: Duration) -> Self {
        self.with(|call| call.every(span))
    }

    /// Repeats the job by a five-field cron expression on the wall clock of
    /// `zone`, an IANA name, `"UTC"` among them.
    pub fn cron(self, expr: &str, zone: &str) -> Self {
        self.with(|call| call.cron(expr, zone))
    }

    /// Adds the job unless its id is taken, and says whether it added one;
    /// see [`jobs::JobCall::add`]. The call is checked and its value encoded
    /// now, and its write queued at the first poll: polled once, it commits
    /// whether or not it is still awaited.
    #[expect(clippy::should_implement_trait, reason = "a queue's add puts a job in it, as BullMQ's does: no sum")]
    pub fn add(self, value: &V) -> impl Future<Output = Result<bool>> + Send + 'static {
        self.write(Change::Add, "an add", value)
    }

    /// Makes the id's job this value at this time, whatever it was; see
    /// [`jobs::JobCall::set`].
    pub fn set(self, value: &V) -> impl Future<Output = Result<()>> + Send + 'static {
        let written = self.write(Change::Set, "a set", value);
        async move { written.await.map(drop) }
    }

    /// Changes the id's job when it is not running, the steps kept for the old
    /// value dropped with it, and says whether it did; see
    /// [`jobs::JobCall::update`].
    pub fn update(self, value: &V) -> impl Future<Output = Result<bool>> + Send + 'static {
        self.write(Change::Update, "an update", value)
    }

    /// Adds the job when its id is free, or brings the one there to this
    /// call, and says whether it added or changed anything; see
    /// [`jobs::JobCall::upsert`].
    pub fn upsert(self, value: &V) -> impl Future<Output = Result<bool>> + Send + 'static {
        self.write(Change::Upsert, "an upsert", value)
    }

    /// Gathers `items` into the id's job, and says what it did; see
    /// [`jobs::JobCall::gather`]. Checked now, queued at the first poll.
    pub fn gather(self, items: &V, gather: Gather) -> impl Future<Output = Result<Gathered>> + Send + 'static {
        let what = format!("{:?}: a gather", self.queue.queue);
        let writing = self.call.gathering(items, gather);
        crate::aio::run::write(&self.queue.pool, what, move |answer| {
            writing.submit(move |written| answer.send(written))
        })
    }

    /// The blocking call, which the job's add for a database's batch is made
    /// from.
    #[cfg(feature = "sql")]
    pub(crate) fn into_blocking(self) -> jobs::JobCall<'a, V> {
        self.call
    }

    fn write(self, change: Change, what: &str, value: &V) -> impl Future<Output = Result<bool>> + Send + 'static {
        let what = format!("{:?}: {what}", self.queue.queue);
        let writing = self.call.writing(change, value);
        crate::aio::run::write(&self.queue.pool, what, move |answer| {
            writing.submit(move |written| answer.send(written))
        })
    }
}

/// A job a program claimed for a loop of its own: its value, its run, and
/// the lease it settles.
pub struct Claimed<V> {
    pub value: V,
    run: Run,
}

impl<V> Claimed<V> {
    pub fn run(&self) -> &Run {
        &self.run
    }

    /// Settles the job by `outcome`, as a handler's answer does: `()` for done,
    /// or one of the run's answers. Its write is queued at jobs.db's writer at
    /// the first poll, and the job is let go as it commits, whether or not the
    /// future is still awaited. A job whose lease ended and that another
    /// claim, a change or a cancel took since is a `conflict`.
    pub fn settle(self, outcome: impl Into<Outcome>) -> impl Future<Output = Result<()>> + Send + 'static {
        let settling = jobs::Settling::of(&self.run.run, outcome.into());
        let (pool, what) = (Arc::clone(&self.run.pool), format!("{}: a settlement", self.run.run.describe()));
        async move {
            crate::aio::run::write(&pool, what, move |answer| settling.submit(move |settled| answer.send(settled)))
                .await
        }
    }
}

impl<V: fmt::Debug> fmt::Debug for Claimed<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Claimed").field("value", &self.value).field("run", &self.run).finish()
    }
}

/// Every job a filter names, a page at a time: a [`Stream`] whose next page
/// is read on the store's pool once the last one is used up. Dropped, it
/// stops, and so does a page under way. A job whose value no longer reads is
/// its error, and the walk goes on past it.
pub struct All<V> {
    queue: Queue<V>,
    /// The filter of the next page; none once the last page was read.
    filter: Option<Filter>,
    page: VecDeque<Result<Job<V>>>,
    /// The page under way, and the filter it was asked with.
    reading: Option<(Filter, Reading<V>)>,
}

/// A page read on the store's pool: each job, or the error of one whose value
/// no longer reads, and where the next page starts.
type Reading<V> = Pin<Box<dyn Future<Output = Result<(Vec<Result<Job<V>>>, Option<String>)>> + Send>>;

/// No field is pinned: the page under way is boxed.
impl<V> Unpin for All<V> {}

impl<V> Stream for All<V>
where
    V: Serialize + DeserializeOwned + Send + 'static,
{
    type Item = Result<Job<V>>;

    fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let all = self.get_mut();
        loop {
            if let Some(job) = all.page.pop_front() {
                return Poll::Ready(Some(job));
            }
            let (filter, reading) = match &mut all.reading {
                Some(reading) => reading,
                None => {
                    let Some(filter) = all.filter.take() else {
                        return Poll::Ready(None);
                    };
                    let reading = all.queue.walked(&filter);
                    all.reading.insert((filter, reading))
                }
            };
            let page = ready!(reading.as_mut().poll(context));
            let filter = filter.clone();
            all.reading = None;
            match page {
                Ok((jobs, next)) => {
                    all.filter = next.map(|next| filter.after(next));
                    all.page.extend(jobs);
                }
                Err(error) => return Poll::Ready(Some(Err(error))),
            }
        }
    }
}

impl<V> fmt::Debug for All<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("All").field("queue", &self.queue).finish()
    }
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
