//! What a handler gets beside a job's value: the run, this call on the job,
//! and the answers it may return.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::answers::{self, Awaited, Waiting};
use super::claim::{Ended, How, Lease};
use super::engine::Jobs;
use super::state::QueueState;
use super::{steps, values};
use crate::clock::{from_unix_millis, millis};
use crate::limits::PROGRESS_BYTES;
use crate::{Error, Result, When, unix_millis};

/// A run's progress, as JSON, is at most this long: it lives in memory.
const MAX_PROGRESS: usize = PROGRESS_BYTES.bound as usize;

/// This call on a job: when it was due, which attempt it is, whether it was
/// told to stop, and the answers a handler returns to say what happens next.
pub struct Run {
    pub(crate) lease: Arc<Lease>,
    pub(crate) queue: Arc<QueueState>,
    pub(crate) jobs: Arc<Jobs>,
    deadline: Instant,
}

impl Run {
    pub(crate) fn new(lease: Arc<Lease>, queue: Arc<QueueState>, jobs: Arc<Jobs>) -> Run {
        let deadline = Instant::now() + queue.policy.timeout;
        Run { lease, queue, jobs, deadline }
    }

    /// The id the job was added under; none for a job added without one.
    pub fn id(&self) -> Option<&str> {
        self.lease.key.as_deref()
    }

    /// When the run was due, which is earlier than now when it started late: a
    /// handler that reads "the last day" counts it from here.
    pub fn at(&self) -> SystemTime {
        from_unix_millis(self.lease.at)
    }

    /// This run's number among the job's attempts, the first being 1.
    pub fn attempt(&self) -> u32 {
        u32::try_from(self.lease.attempt).unwrap_or(u32::MAX)
    }

    /// Whether this is the job's last attempt: a run that fails now fails its
    /// job for good.
    pub fn last_attempt(&self) -> bool {
        self.lease.last_attempt()
    }

    pub fn group(&self) -> Option<&str> {
        self.lease.group.as_deref()
    }

    /// Whether the run was told to stop: a cancel took its job, or it ran past
    /// its queue's timeout. A handler that checks it between pieces of work
    /// stops in time; what it did before stays done.
    pub fn stopped(&self) -> bool {
        self.lease.cancelled() || Instant::now() >= self.deadline
    }

    /// Shows how far the run got to `get` and `watch`: any JSON up to 4 KiB, a
    /// fraction or a count as the application likes. It lives in memory, and a
    /// run a restart ends starts again from nothing.
    pub fn set_progress(&self, progress: &impl Serialize) -> Result<()> {
        let value = serde_json::to_value(progress)
            .map_err(|error| Error::invalid("a progress JSON cannot write").with_source(error))?;
        let size = serde_json::to_vec(&value).map_or(0, |bytes| bytes.len());
        if size > MAX_PROGRESS {
            let refused =
                PROGRESS_BYTES.refuse(size as u64, format!("a progress of {size} bytes, past {MAX_PROGRESS}"));
            return Err(refused.within(self.describe()));
        }
        self.lease.set_progress(value);
        self.queue.watchers.changed();
        Ok(())
    }

    /// Runs `work` once for the job under `name` and keeps what it answered:
    /// the attempt after a retry, a lost worker or a restart gets the kept
    /// answer back without running `work` again. A step whose attempt ends
    /// before its answer is kept runs again, so what `work` does outside the
    /// store should bear doing twice.
    pub fn step<T, E>(&self, name: &str, work: impl FnOnce() -> Result<T, E>) -> Result<T, E>
    where
        T: Serialize + DeserializeOwned,
        E: From<Error>,
    {
        steps::run(self, name, work)
    }

    /// The answer given to the job under `name` by [`Queue::answer`], or
    /// `None` once `timeout` passed without one. While there is neither, it
    /// ends the run with an error the handler returns with `?`: no thread is
    /// held, the steps stay, no attempt is counted, and the job runs from its
    /// start again when the answer comes or the wait is over. So what comes
    /// before a wait runs twice unless it is a [`step`](Run::step).
    ///
    /// ```no_run
    /// # use std::time::Duration;
    /// # use tinystore::jobs::{Queue, Run};
    /// # fn pay(_: i64) -> tinystore::Result<()> { Ok(()) }
    /// # fn example(refunds: Queue<i64>) -> tinystore::Result<()> {
    /// refunds.work(|cents: i64, run: &Run| match run.wait_for("approval", Duration::from_hours(24 * 7))? {
    ///     Some(true) => pay(cents),
    ///     Some(false) | None => Ok(()), // refused, or nobody answered in a week
    /// })?;
    /// refunds.answer("refund:41", "approval", &true)?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// The timeout counts from the first time the job came to this wait, and
    /// `None` is no timeout. An answer that came before the wait is given at
    /// once. A handler that catches the error and returns something else has
    /// failed its attempt, and the job's error says so.
    ///
    /// [`Queue::answer`]: super::Queue::answer
    pub fn wait_for<T: DeserializeOwned>(&self, name: &str, timeout: impl Into<Option<Duration>>) -> Result<Option<T>> {
        let describe = || format!("{}: answer {name:?}", self.describe());
        let found = answers::awaited(&self.jobs, &self.lease, name).map_err(|error| error.within(describe()))?;
        self.awaited(name, timeout.into(), found).map_err(|error| error.within(describe()))
    }

    /// What a wait gives of what it found: the answer, none once it is over,
    /// or the error that ends the run, which is marked as one that waits.
    pub(crate) fn awaited<T: DeserializeOwned>(
        &self,
        name: &str,
        timeout: Option<Duration>,
        found: Awaited,
    ) -> Result<Option<T>> {
        match found {
            Awaited::Came(answer) => answers::answer_of(&answer).map(Some),
            Awaited::Over => Ok(None),
            Awaited::NotYet => {
                self.lease.wait(Waiting { name: name.to_owned(), timeout: timeout.map(millis) });
                Err(answers::ends_here(name))
            }
        }
    }

    /// The answer that ends the run to wait, once [`wait_for`](Run::wait_for)
    /// said the run ends: what a loop of the program's own settles a job it
    /// claimed with. A handler returns the error instead.
    pub fn waiting(&self) -> Option<Outcome> {
        self.lease.waiting().map(|waiting| Outcome(Answer::Wait(waiting)))
    }

    /// The answer that says the job is done, for a handler whose other
    /// branches answer `retry` or `fail`; a handler that answers nothing else
    /// returns `Ok(())` instead.
    #[must_use = "an answer does nothing unless the handler returns it"]
    pub fn done(&self) -> Outcome {
        Outcome(Answer::Done(None))
    }

    /// The answer that says the job is done, and what came of it: a result,
    /// JSON up to 1 MiB, which `get`, a watch and a list of done jobs show as
    /// the job's `result`. A job with an id is kept with it for an hour, or as
    /// long as the queue's `keep_done` or `dedupe` says. One without an id is
    /// gone at once.
    #[must_use = "an answer does nothing unless the handler returns it"]
    pub fn done_with(&self, result: &impl Serialize) -> Result<Outcome> {
        let encoded = serde_json::to_vec(result)
            .map_err(|error| Error::invalid("a result JSON cannot write").with_source(error))
            .and_then(|encoded| values::check_size(encoded.len(), "a result").map(|()| encoded));
        encoded.map(|encoded| Outcome(Answer::Done(Some(encoded)))).map_err(|error| error.within(self.describe()))
    }

    /// Runs the job again at `when`, the run counted as an attempt; past the
    /// queue's attempts it fails for good.
    #[must_use = "an answer does nothing unless the handler returns it"]
    pub fn retry(&self, when: impl Into<When>) -> Outcome {
        Outcome(Answer::Retry(when.into()))
    }

    /// Runs the job again at `when`, the run not counted: a provider that asks
    /// for a minute, a row that says later.
    #[must_use = "an answer does nothing unless the handler returns it"]
    pub fn snooze(&self, when: impl Into<When>) -> Outcome {
        Outcome(Answer::Snooze(when.into()))
    }

    /// Fails the job for good now, `reason` kept as its error.
    #[must_use = "an answer does nothing unless the handler returns it"]
    pub fn fail(&self, reason: impl fmt::Display) -> Outcome {
        Outcome(Answer::Fail(reason.to_string()))
    }

    pub(crate) fn describe(&self) -> String {
        described(&self.queue, &self.lease)
    }
}

/// A run's job as its errors name it: its queue, and its id when it has one.
pub(crate) fn described(queue: &QueueState, lease: &Lease) -> String {
    match &lease.key {
        Some(key) => format!("{}: id {key:?}", queue.describe()),
        None => queue.describe(),
    }
}

impl fmt::Debug for Run {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Run")
            .field("queue", &self.queue.name)
            .field("id", &self.lease.key)
            .field("attempt", &self.lease.attempt)
            .finish()
    }
}

/// A retry's or a snooze's time in unix milliseconds, `now` the store's.
fn due(when: When, now: i64) -> i64 {
    match when {
        When::After(span) => now.saturating_add(millis(span)),
        When::At(time) => unix_millis(time),
    }
}

/// What a handler answers about its job. `Ok(())` is done; the run's
/// `done_with`, `retry`, `snooze` and `fail` make the others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome(Answer);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Answer {
    /// Done, with its result as JSON.
    Done(Option<Vec<u8>>),
    /// An alert's check, and whether its condition holds.
    Checked(bool),
    Retry(When),
    Snooze(When),
    Fail(String),
    /// The run ended to wait for an answer.
    Wait(Waiting),
    /// A check's word on the run before: not done, with no attempt left, or
    /// not known, and why when it threw.
    NotDone,
    Unknown(Option<String>),
}

impl From<()> for Outcome {
    fn from((): ()) -> Outcome {
        Outcome(Answer::Done(None))
    }
}

impl Outcome {
    pub(crate) fn checked(holds: bool) -> Outcome {
        Outcome(Answer::Checked(holds))
    }

    pub(crate) fn fail_with(cause: String) -> Outcome {
        Outcome(Answer::Fail(cause))
    }

    pub(crate) fn done_before(result: Vec<u8>) -> Outcome {
        Outcome(Answer::Done(Some(result)))
    }

    pub(crate) fn not_done() -> Outcome {
        Outcome(Answer::NotDone)
    }

    pub(crate) fn unknown(cause: Option<String>) -> Outcome {
        Outcome(Answer::Unknown(cause))
    }

    /// The settlement this answer asks for at `now` of the job `lease` holds.
    /// One given though the run ended to wait, by a handler that caught what
    /// ended it, settles nothing: the attempt failed.
    pub(crate) fn settles(self, lease: &Lease, now: i64) -> How {
        match (lease.take_waiting(), &self.0) {
            (Some(waiting), answer) if !matches!(answer, Answer::Wait(_)) => {
                How::unanswered(answers::swallowed(&waiting.name))
            }
            _ => self.how(now),
        }
    }

    /// The settlement this answer asks for at `now`. A time no job may have
    /// is the handler's failure, its attempt counted.
    fn how(self, now: i64) -> How {
        let how = match self.0 {
            Answer::Done(result) => How::Done { result },
            Answer::Checked(holds) => How::Checked { holds },
            Answer::Retry(when) => How::Retry {
                at: Some(due(when, now)),
                cause: "the handler asked to retry".to_owned(),
                ended: Ended::Answered,
            },
            Answer::Snooze(when) => How::Snooze { at: due(when, now) },
            Answer::Fail(cause) => How::Fail { cause },
            Answer::Wait(waiting) => How::Wait(waiting),
            Answer::NotDone => How::NotDone,
            Answer::Unknown(cause) => How::Unknown { cause },
        };
        match how.outside_years() {
            Some(at) => {
                let cause = format!("the handler answered a time outside the years 1 to 9999, {at} in unix ms");
                How::Retry { at: None, cause, ended: Ended::Answered }
            }
            None => how,
        }
    }
}
