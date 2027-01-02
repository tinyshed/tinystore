//! A queue as this process knows it, shared by every handle on it: its id and
//! options, its alarm and rate, and the jobs its leases hold.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::alarm::Alarm;
use super::claim::Lease;
use super::policy::Policy;
use super::rate::{GroupRates, RateLog};
use super::watch::Watchers;
use crate::sync::lock;

/// What a name is: a queue of jobs, or the one repeating job of a schedule or
/// of an alert.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Queue,
    Schedule,
    Alert,
}

impl Kind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Kind::Queue => "queue",
            Kind::Schedule => "schedule",
            Kind::Alert => "alert",
        }
    }
}

/// A kind as the file keeps it, in a sentence: `a queue`, `an alert`.
pub(crate) fn a_kind(stored: &str) -> String {
    format!("{} {stored}", if stored.starts_with('a') { "an" } else { "a" })
}

/// A repeated event is logged at most once in this long, with how many there
/// were since.
const QUIET: Duration = Duration::from_secs(10 * 60);

#[derive(Debug)]
pub(crate) struct QueueState {
    pub(crate) id: i64,
    pub(crate) name: String,
    pub(crate) kind: Kind,
    pub(crate) policy: Policy,
    /// The engine whose file the queue is kept in, when it is not jobs.db.
    lent_by: Option<String>,
    pub(crate) alarm: Alarm,
    pub(crate) rate: Option<RateLog>,
    pub(crate) group_rates: Option<GroupRates>,
    pub(crate) watchers: Watchers,
    /// The jobs this process's leases hold, by job id: running, or claimed for
    /// a handler still busy with the one before.
    held: Mutex<HashMap<i64, Arc<Lease>>>,
    /// Where maintenance's walk over the keys jobs left behind goes on.
    pub(crate) keys_after: Mutex<String>,
    pub(crate) failures: Quiet,
    pub(crate) panics: Quiet,
    pub(crate) lost: Quiet,
    pub(crate) writes: Quiet,
    /// The queue an alert tells, as its last open here asked.
    told: Mutex<Option<Arc<QueueState>>>,
    /// Whether its workers take nothing: it lies in a fork, whose jobs were
    /// copied and run where they were added.
    pub(crate) rests: bool,
}

impl QueueState {
    /// Wakes the queue's workers for a job due at `at`, and its watchers.
    pub(crate) fn wake(&self, at: i64) {
        self.alarm.lower(at);
        self.watchers.changed();
    }

    pub(crate) fn new(id: i64, name: &str, kind: Kind, policy: Policy, lent_by: Option<String>) -> QueueState {
        QueueState {
            id,
            name: name.to_owned(),
            kind,
            rate: policy.rate.map(|(count, per)| RateLog::new(count, per)),
            group_rates: policy.group_rate.map(|(count, per)| GroupRates::new(count, per)),
            policy,
            lent_by,
            alarm: Alarm::new(),
            watchers: Watchers::default(),
            held: Mutex::new(HashMap::new()),
            keys_after: Mutex::new(String::new()),
            failures: Quiet::new("jobs failed for good"),
            panics: Quiet::new("a handler panicked"),
            lost: Quiet::new("a worker lost the lease of a job it ran"),
            writes: Quiet::new("a worker's write failed, and it tries again"),
            told: Mutex::default(),
            rests: false,
        }
    }

    /// The queue with its workers taking nothing, when `rests`.
    pub(crate) fn resting(self, rests: bool) -> QueueState {
        QueueState { rests, ..self }
    }

    /// Has an alert tell `queue` from its next check on.
    pub(crate) fn tell(&self, queue: &Arc<QueueState>) {
        *lock(&self.told) = Some(Arc::clone(queue));
    }

    pub(crate) fn told(&self) -> Option<Arc<QueueState>> {
        lock(&self.told).clone()
    }

    /// What an error about this queue says first: `jobs queue emails`.
    pub(crate) fn describe(&self) -> String {
        QueueState::described(self.lent_by.as_deref(), self.kind, &self.name)
    }

    /// The queue without the file that keeps it, for an error of that file's
    /// own, which names the file first: `jobs queue emails`.
    #[cfg(feature = "sql")]
    pub(crate) fn describe_alone(&self) -> String {
        QueueState::described(None, self.kind, &self.name)
    }

    /// A queue as an error names it: `jobs queue emails`, or `sql app: jobs
    /// queue emails` for one kept in a database's file.
    pub(crate) fn described(lent_by: Option<&str>, kind: Kind, name: &str) -> String {
        match lent_by {
            Some(owner) => format!("{owner}: jobs {} {name}", kind.as_str()),
            None => format!("jobs {} {name}", kind.as_str()),
        }
    }

    pub(crate) fn hold(&self, lease: &Arc<Lease>) {
        lock(&self.held).insert(lease.id, Arc::clone(lease));
    }

    /// Lets go of a lease, unless another of the same job took its place.
    pub(crate) fn release(&self, lease: &Lease) {
        let mut held = lock(&self.held);
        if held.get(&lease.id).is_some_and(|kept| std::ptr::eq(kept.as_ref(), lease)) {
            held.remove(&lease.id);
        }
    }

    pub(crate) fn held(&self, id: i64) -> Option<Arc<Lease>> {
        lock(&self.held).get(&id).cloned()
    }

    /// The running jobs whose rows lie before a place in the order the queue
    /// runs them: the rows before a job, less these, wait before it. A lease
    /// that has ended runs nothing, though its holder never settled it.
    pub(crate) fn running_before(&self, next: i64, id: i64, now: i64) -> usize {
        lock(&self.held).values().filter(|lease| (lease.next, lease.id) < (next, id) && lease.running(now)).count()
    }

    /// Wakes the workers of a queue that bounds what runs once a settlement
    /// gave a place back, since a claim that found none waits for that.
    pub(crate) fn room_made(&self, now: i64) {
        if self.policy.bounded() {
            self.alarm.lower(now);
        }
    }
}

/// One kind of event of one queue, logged at most once a quiet period with how
/// many happened since, so that a million failures are not a million lines:
///
/// ```text
/// 00:00  a job failed for good   → warn count=1
/// 00:01…00:09 1,204 more         → counted
/// 00:10  one more                → warn count=1205
/// ```
#[derive(Debug)]
pub(crate) struct Quiet {
    message: &'static str,
    state: Mutex<(usize, Option<Instant>)>,
}

impl Quiet {
    fn new(message: &'static str) -> Quiet {
        Quiet { message, state: Mutex::new((0, None)) }
    }

    pub(crate) fn observe(&self, queue: &str, last: &str) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.0 += 1;
        if state.1.is_some_and(|logged| logged.elapsed() < QUIET) {
            return;
        }
        let count = state.0;
        *state = (0, Some(Instant::now()));
        drop(state);
        tracing::warn!(target: "tinystore", queue, count, last, "{}", self.message);
    }
}
