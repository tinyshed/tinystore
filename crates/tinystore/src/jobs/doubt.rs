//! A run that ended without an answer: a throw, a lease lost with its
//! process, a worker that went away. Nobody knows then whether its work was
//! done, and a remote that takes no request id would do it twice. A worker
//! with a check asks it before the job runs again:
//!
//! | the check says         | the job                                                       |
//! |------------------------|---------------------------------------------------------------|
//! | done                   | is done, with the check's result                              |
//! | not done               | runs, or fails for good when no attempt is left               |
//! | unknown, or it throws  | stays unknown, asked again later and later, until it is told  |
//!
//! An unknown job holds its id, so that nothing adds it a second time, and no
//! place of its group or its queue: nothing of it runs, and a person who has
//! to look may take days.

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::Value;

use super::claim::{self, Claiming, DueRow, HeldRow, Lease, Moved, Settled, backoff};
use super::engine::Jobs;
use super::policy::Policy;
use super::rows;
use super::runs::RunOutcome;
use super::state::QueueState;
use super::values;
use crate::clock::millis;
use crate::{Error, Result};

/// What is known of a job's last run, as its row keeps it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Stands {
    /// It answered, or the job never ran.
    #[default]
    Known,
    /// It ended without an answer.
    Unanswered,
    /// A check could not say what it did, or there is none to ask.
    Unknown,
    /// It ended to wait for an answer, which its job waits for.
    Blocked,
}

impl FromSql for Stands {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value {
            ValueRef::Null => Ok(Stands::Known),
            ValueRef::Integer(1) => Ok(Stands::Unanswered),
            ValueRef::Integer(2) => Ok(Stands::Unknown),
            ValueRef::Integer(3) => Ok(Stands::Blocked),
            ValueRef::Integer(other) => Err(FromSqlError::OutOfRange(other)),
            _ => Err(FromSqlError::InvalidType),
        }
    }
}

impl Stands {
    /// As its row keeps it, which `column_result` reads back.
    pub(super) fn kept(self) -> Option<i64> {
        match self {
            Stands::Known => None,
            Stands::Unanswered => Some(1),
            Stands::Unknown => Some(2),
            Stands::Blocked => Some(3),
        }
    }
}

/// What a worker does with a job whose last run ended without an answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Doubt {
    /// Runs it again: at least once is enough for it.
    #[default]
    RunAgain,
    /// Leaves it unknown at once: nobody can be asked.
    Unknown,
    /// Asks its check first.
    Ask,
}

/// What a check found of the run that ended without an answer, or what a
/// person says of a job in the state unknown, to [`Queue::settle`].
///
/// [`Queue::settle`]: super::Queue::settle
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// The work was done, with this as the job's result; `Value::Null` is one
    /// too. [`Found::done`] makes it of anything JSON writes.
    Done(Value),
    /// The work was not done: the job runs, or fails for good when no attempt
    /// is left.
    NotDone,
    /// Nobody can say: the job stays unknown.
    Unknown,
}

impl Found {
    /// The work was done, and `result` is the job's, as `run.done_with` keeps
    /// one; a result JSON cannot write is `invalid`.
    pub fn done(result: impl Serialize) -> Result<Found> {
        serde_json::to_value(result)
            .map(Found::Done)
            .map_err(|error| Error::invalid("a result JSON cannot write").with_source(error))
    }

    /// What a person says of an unknown job: one that stays unknown is told
    /// nothing, and is refused.
    pub(crate) fn told(self) -> Result<Told> {
        match self {
            Found::Done(result) => Ok(Told::Done(Some(values::encode(&result)?))),
            Found::NotDone => Ok(Told::NotDone),
            Found::Unknown => Err(Error::invalid("a job is settled as done or as not done: unknown is what it is")),
        }
    }
}

/// What an unknown job is told, its result as JSON.
#[derive(Clone, Debug)]
pub(crate) enum Told {
    Done(Option<Vec<u8>>),
    NotDone,
}

/// The cause a job without an error of its own is shown with while nobody
/// knows what its last run did.
pub(crate) const NO_ANSWER: &str = "its last run ended without an answer: whether its work was done is not known";
const DEAD_CHECK: &str = "its check ended without an answer each time: its process died or its worker vanished";

/// What a claim does with a due job whose last run ended without an answer.
pub(super) enum Claims {
    /// It is the worker's: to run, or to ask its check of.
    Lease,
    /// It stays unknown, and no lease is left of it.
    LeftUnknown,
}

/// Whether the claim leases the job it just took a lease of, whose attempt is
/// `attempt`, or leaves it unknown: with nobody to ask, and once its check
/// ended with its process past the job's attempts, so that one that kills its
/// process does not kill every one that comes after.
pub(super) fn claims(c: &Connection, claiming: &Claiming<'_>, row: &DueRow, attempt: i64) -> Result<Claims> {
    let (queue, attempts) = (claiming.queue, i64::from(claiming.queue.policy.attempts));
    let check_died = match row.stands {
        Stands::Unknown => attempt > row.attempt + 1,
        _ => attempt > attempts + 1,
    };
    let cause = match claiming.doubt {
        Doubt::RunAgain => return Ok(Claims::Lease),
        Doubt::Ask if check_died => Some(DEAD_CHECK),
        Doubt::Ask => return Ok(Claims::Lease),
        Doubt::Unknown => None,
    };
    rows::drop_lease(c, row.id)?;
    let held = claim::held(c, queue, row.place())?;
    let runs = if row.stands == Stands::Unknown { row.attempt } else { (attempt - 1).min(attempts) };
    let to = Moved {
        next: claiming.now.saturating_add(longest_wait(&queue.policy)),
        at: row.at,
        attempt: runs,
        error: Some(cause.map(str::to_owned).or(held.error).unwrap_or_else(|| NO_ANSWER.to_owned())),
        stands: Stands::Unknown,
        asked: held.asked,
        gathered: true,
        ..Moved::default()
    };
    claim::move_job(c, queue, row.place(), &to)?;
    Ok(Claims::LeftUnknown)
}

/// Moves an unknown job a worker without a check came to out of its way: it
/// runs nothing of it, and a worker that has one may ask meanwhile.
pub(super) fn step_over(c: &Connection, claiming: &Claiming<'_>, row: &DueRow) -> Result<()> {
    let later = claiming.now.saturating_add(longest_wait(&claiming.queue.policy));
    rows::move_to(c, claiming.queue.id, row.place(), later)
}

/// The longest an unknown job waits between two askings: its queue's most
/// backoff, and a minute at least.
fn longest_wait(policy: &Policy) -> i64 {
    millis(policy.backoff.1).clamp(60_000, super::call::LONGEST_SPAN)
}

/// Leaves a job unknown as its run or its check ends: asked again after a
/// backoff that grows with each asking, or, with nobody to ask, as late as a
/// backoff gets. Its error is `cause`, or the one its run left.
pub(super) fn leave_unknown(
    c: &Connection,
    queue: &QueueState,
    lease: &Lease,
    held: &HeldRow,
    (cause, now): (Option<&str>, i64),
) -> Result<Settled> {
    let was_asked = lease.asks();
    let asked = held.asked + i64::from(was_asked);
    let wait = match lease.doubt {
        Doubt::Ask => backoff(&queue.policy, asked.max(1), lease.id),
        _ => longest_wait(&queue.policy),
    };
    let due = now.saturating_add(wait);
    let to = Moved {
        next: due,
        at: lease.at,
        // a check is no run, and the lease it was asked under counts none
        attempt: (lease.attempt - i64::from(was_asked)).min(i64::from(queue.policy.attempts)),
        error: Some(cause.map(claim::bounded).or_else(|| held.error.clone()).unwrap_or_else(|| NO_ANSWER.to_owned())),
        ran: if was_asked { (None, None) } else { lease.last_run(now) },
        stands: Stands::Unknown,
        asked,
        gathered: true,
        ..Moved::default()
    };
    claim::move_job(c, queue, lease.place(), &to)?;
    Ok(Settled { due: Some(due), outcome: RunOutcome::Unknown, ..Settled::default() })
}

/// What a person's word did to an unknown job: nothing when it is not
/// unknown, or its check is being asked.
pub(super) fn settle(
    c: &Connection,
    queue: &QueueState,
    key: &str,
    (told, now): (&Told, i64),
) -> Result<Option<Settled>> {
    let Some(there) = super::write::living(c, queue, key, now)? else {
        return Ok(None);
    };
    if there.stands != Stands::Unknown || rows::lease_held(c, there.id, now)? {
        return Ok(None);
    }
    rows::drop_lease(c, there.id)?;
    let lease = Lease::of_row(&there, key);
    let held = claim::held(c, queue, lease.place())?;
    let settled = match told {
        Told::Done(result) => claim::done(c, queue, &lease, &held, (result.as_deref(), now))?,
        Told::NotDone => claim::not_done(c, queue, &lease, &held, now)?,
    };
    Ok(Some(settled))
}

/// Makes an unknown job due at once, its last run known to have done nothing.
pub(super) fn run_again_now(
    c: &Connection,
    queue: &QueueState,
    lease: &Lease,
    held: &HeldRow,
    now: i64,
) -> Result<Settled> {
    // what a gather added since runs with it, no earlier than it settles
    let at = held.taken.and(held.again).map_or(now, |again| again.max(now));
    let due = claim::hold(queue, held.quiet.as_deref(), at);
    let to = Moved { next: due, at: lease.at, attempt: lease.attempt, error: held.error.clone(), ..Moved::default() };
    claim::move_job(c, queue, lease.place(), &to)?;
    Ok(Settled { due: Some(due), ..Settled::default() })
}

/// An unknown job's run begins, its check having found the one before not
/// done: from here a process that dies counts the attempt, as any run's does.
const BEGINS: &str = "update _tinystore_jobs set stands = 1 where queue = ?1 and next = ?2 and id = ?3 and stands = 2
    and exists (select 1 from _tinystore_jobs_leases where id = ?3 and attempt = ?4)";

/// Says that the run of a job that was unknown begins, without waiting: a
/// process that dies before it is written has its check asked once more.
pub(crate) fn begins(jobs: &Jobs, lease: &Lease, queue: i64) {
    if lease.stood != Stands::Unknown {
        return;
    }
    let (next, id, attempt) = (lease.next, lease.id, lease.attempt);
    let write = move |tx: &crate::sqlite::Tx<'_>| {
        rows::execute(tx, BEGINS, params![queue, next, id, attempt], "the run of a job that was unknown").map(drop)
    };
    jobs.file().submit(0, write, drop);
}

const COUNT_ASIDE: &str = "select stands, next > ?2, count(*) from _tinystore_jobs
    where queue = ?1 and stands >= 2 and next < ?3 group by 1, 2";

/// The jobs of a queue no claim runs until something comes, by whether their
/// next time has.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Aside {
    pub(crate) unknown_later: u64,
    pub(crate) unknown_due: u64,
    /// Blocked ones whose wait is not over; the others wait for a handler.
    pub(crate) blocked: u64,
}

pub(crate) fn aside(c: &Connection, queue: i64, now: i64) -> Result<Aside> {
    let read = (COUNT_ASIDE, "the unknown and the blocked jobs");
    let counted: Vec<(Stands, bool, i64)> =
        crate::sqlite::query_cached(c, read, params![queue, now, rows::PARKED_FROM], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
    let mut aside = Aside::default();
    for (stands, later, count) in counted {
        let count = count.unsigned_abs();
        match (stands, later) {
            (Stands::Unknown, true) => aside.unknown_later = count,
            (Stands::Unknown, false) => aside.unknown_due = count,
            (Stands::Blocked, true) => aside.blocked = count,
            _ => {}
        }
    }
    Ok(aside)
}
