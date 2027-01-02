//! What a queue's options say: how a job is retried, how long a run may take,
//! how many run and start, and how long what is done or failed is kept.

use std::time::Duration;

use super::call::LONGEST_SPAN;
use super::dedupe::Dedupe;
use super::quiet::Quiet;
use crate::clock::millis;
use crate::{Error, Result};

/// How many jobs run at once: in all, across every worker of the store, and
/// in each group. `Concurrency::total(8).group(2)` bounds both;
/// `Concurrency::default().group(2)` each group alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Concurrency {
    pub(crate) total: Option<u32>,
    pub(crate) group: Option<u32>,
}

impl Concurrency {
    pub fn total(jobs: u32) -> Concurrency {
        Concurrency { total: Some(jobs), group: None }
    }

    /// At most `jobs` of each group run at once, a group being what an add
    /// named; one customer's backlog cannot hold back the others.
    pub fn group(mut self, jobs: u32) -> Concurrency {
        self.group = Some(jobs);
        self
    }
}

impl From<u32> for Concurrency {
    fn from(jobs: u32) -> Concurrency {
        Concurrency::total(jobs)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Policy {
    pub(crate) attempts: u32,
    pub(crate) backoff: (Duration, Duration),
    pub(crate) timeout: Duration,
    pub(crate) concurrency: Concurrency,
    pub(crate) rate: Option<(u32, Duration)>,
    /// Jobs of each group started in a span.
    pub(crate) group_rate: Option<(u32, Duration)>,
    pub(crate) dedupe: Option<Dedupe>,
    pub(crate) keep: Duration,
    pub(crate) max_waiting: u64,
    /// The hours in which the queue's jobs do not run, which a job's own win over.
    pub(crate) quiet: Option<Quiet>,
    /// The queue of the same file a job that failed for good is added to.
    pub(crate) failed_to: Option<String>,
    /// How long a done job is kept to be read, its id free; none when the
    /// queue does not say, which keeps one with a result for an hour.
    pub(crate) keep_done: Option<Duration>,
    /// How long a run is kept, for a queue or a schedule that keeps its runs.
    pub(crate) runs: Option<Duration>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            attempts: 10,
            backoff: (Duration::from_secs(1), Duration::from_hours(1)),
            timeout: Duration::from_mins(1),
            concurrency: Concurrency::default(),
            rate: None,
            group_rate: None,
            dedupe: None,
            keep: Duration::from_hours(24 * 7),
            max_waiting: 10_000_000,
            quiet: None,
            failed_to: None,
            keep_done: None,
            runs: None,
        }
    }
}

impl Policy {
    pub(crate) fn check(&self) -> Result<()> {
        let (initial, max) = self.backoff;
        let rates = [self.rate, self.group_rate].into_iter().flatten().map(|(_, per)| per);
        let past_the_years = std::iter::once(self.timeout).chain(rates).find(|span| millis(*span) > LONGEST_SPAN);
        let refused = if self.attempts == 0 {
            Some("attempts of 0: the first run is one".to_owned())
        } else if initial.is_zero() || max < initial {
            Some(format!("a backoff from {initial:?} to {max:?}"))
        } else if self.timeout < Duration::from_millis(1) {
            Some(format!("a timeout of {:?}", self.timeout))
        } else if self.concurrency.total == Some(0) || self.concurrency.group == Some(0) {
            Some("a concurrency of 0, which would run nothing".to_owned())
        } else if [self.rate, self.group_rate]
            .into_iter()
            .flatten()
            .any(|(count, per)| count == 0 || per < Duration::from_millis(1))
        {
            Some("a rate of nothing a span".to_owned())
        } else if self.max_waiting == 0 {
            Some("a max_waiting of 0, which would refuse every add".to_owned())
        } else if [self.keep_done, self.runs].into_iter().flatten().any(|span| millis(span) > LONGEST_SPAN) {
            Some("done jobs or runs kept longer than the years 1 to 9999".to_owned())
        } else {
            past_the_years
                .map(|span| format!("a timeout or a rate's span of {span:?}, longer than the years 1 to 9999"))
        };
        if let Some(dedupe) = &self.dedupe {
            dedupe.check(true)?;
        }
        if let Some(quiet) = &self.quiet
            && quiet.checked()?.is_none()
        {
            return Err(Error::invalid("a queue's quiet hours are hours: Quiet::none() is a call's"));
        }
        refused.map_or(Ok(()), |why| Err(Error::invalid(why)))
    }

    /// The handlers a worker runs at once unless it says: the queue's total,
    /// or one, which is the one order a queue promises.
    pub(crate) fn local(&self) -> u32 {
        self.concurrency.total.unwrap_or(1)
    }

    /// Whether the queue bounds what runs or starts, so that a worker claims no
    /// job ahead for a handler still busy: the jobs it holds are the ones running.
    pub(crate) fn bounded(&self) -> bool {
        let limits = [self.concurrency.total.is_some(), self.concurrency.group.is_some()];
        limits.contains(&true) || self.rate.is_some() || self.group_rate.is_some()
    }
}
