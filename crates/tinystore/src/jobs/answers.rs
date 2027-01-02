//! An answer a job waits for: a person's yes, a provider's webhook. A run
//! that comes to `wait_for` and finds none ends, its job blocked and its
//! steps kept, so that no worker and no thread is held for the days it may
//! take, and the job runs from its start again once the answer comes or the
//! wait is over:
//!
//! ```text
//! run 1    step charge …, wait approval       → blocked, no handler, no thread
//! answer   approval: {"approved": true}       → waiting
//! run 2    step charge: kept, wait approval: {"approved": true} → done
//! ```
//!
//! The answer's row, under the job and its name, holds the deadline the first
//! wait set and then the answer. A handler sees one outcome of a wait however
//! often it runs again: an answer is taken while there is none and the
//! deadline has not passed, and refused after.

use rusqlite::{Connection, OptionalExtension, params};
use serde::de::DeserializeOwned;

use super::claim::{self, HeldRow, Lease, Moved, Settled};
use super::doubt::Stands;
use super::engine::Jobs;
use super::rows::{self, execute};
use super::runs::RunOutcome;
use super::state::QueueState;
use super::{steps, write};
use crate::sqlite::sql_error;
use crate::{Error, ErrorKind, Result};

/// When a job that waits without an end is due: the last time a job may have.
const NEVER: i64 = super::call::LATEST;

const FIND: &str = "select answer, until from _tinystore_jobs_answers where job = ?1 and name = ?2";
const KEEP: &str = "insert into _tinystore_jobs_answers (job, name, until, answer, at) values (?1, ?2, null, ?3, ?4)
    on conflict (job, name) do update set answer = excluded.answer, at = excluded.at
    where answer is null and (until is null or until > excluded.at)";
/// The first wait sets the deadline, and a later attempt's wait keeps it.
const BEGIN_WAIT: &str = "insert into _tinystore_jobs_answers (job, name, until, answer, at)
    values (?1, ?2, ?3, null, ?4)
    on conflict (job, name) do nothing";

/// What a run that comes to a wait finds.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Awaited {
    /// The answer, as JSON.
    Came(Vec<u8>),
    /// The wait is over, and no answer came.
    Over,
    /// None yet: the run ends, and its job waits.
    NotYet,
}

/// A wait a run ended for: the answer's name, and how long the job waits for
/// it at most, in milliseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Waiting {
    pub(crate) name: String,
    pub(crate) timeout: Option<i64>,
}

/// Looks for the answer a job's run waits for under `name`.
pub(crate) fn awaited(jobs: &Jobs, lease: &Lease, name: &str) -> Result<Awaited> {
    steps::check_name(name, "an answer's")?;
    let now = jobs.now();
    jobs.file().read(|c| find(c, lease.id, name, now))
}

fn find(c: &Connection, job: i64, name: &str, now: i64) -> Result<Awaited> {
    let found: Option<(Option<Vec<u8>>, Option<i64>)> = c
        .prepare_cached(FIND)
        .and_then(|mut select| select.query_row(params![job, name], |row| Ok((row.get(0)?, row.get(1)?))).optional())
        .map_err(|error| sql_error("the answer a job waits for", error))?;
    Ok(match found {
        Some((Some(answer), _)) => Awaited::Came(answer),
        Some((None, Some(until))) if until <= now => Awaited::Over,
        _ => Awaited::NotYet,
    })
}

/// An answer read as the type its handler waits for.
pub(crate) fn answer_of<T: DeserializeOwned>(answer: &[u8]) -> Result<T> {
    serde_json::from_slice(answer).map_err(|error| {
        let what = format!("an answer that does not read as {}", std::any::type_name::<T>());
        Error::invalid(what).with_source(error)
    })
}

/// What a wait without its answer ends the run with.
pub(crate) fn ends_here(name: &str) -> Error {
    let why = format!("the run ends here and its job waits for the answer {name:?}");
    crate::reasons::JOBS_CAUGHT_WAIT.error(why)
}

/// The cause of a run that went on past the end of its wait, whose handler
/// caught what ended it.
pub(crate) fn swallowed(name: &str) -> String {
    format!("the handler caught what its wait for the answer {name:?} ended it with, and went on: let it through")
}

/// Blocks a job whose run ended to wait for an answer, until it comes or the
/// wait is over; one that came while the run ended has the job run at once.
pub(super) fn block(
    c: &Connection,
    queue: &QueueState,
    lease: &Lease,
    (held, waiting): (&HeldRow, &Waiting),
    now: i64,
) -> Result<Settled> {
    let until = waiting.timeout.map(|timeout| now.saturating_add(timeout).min(NEVER));
    execute(c, BEGIN_WAIT, params![lease.id, waiting.name, until, now], "a job's wait for an answer")?;
    let (next, stands) = match find(c, lease.id, &waiting.name, now)? {
        Awaited::NotYet => (deadline(c, lease.id, &waiting.name)?.unwrap_or(NEVER), Stands::Blocked),
        Awaited::Came(_) | Awaited::Over => (claim::hold(queue, held.quiet.as_deref(), now), Stands::Known),
    };
    let to = Moved {
        next,
        at: lease.at,
        attempt: held.attempt,
        error: held.error.clone(),
        ran: lease.last_run(now),
        stands,
        waits: (stands == Stands::Blocked).then(|| waiting.name.clone()),
        ..Moved::default()
    };
    claim::move_job(c, queue, lease.place(), &to)?;
    Ok(Settled { due: Some(next), outcome: RunOutcome::Blocked, ..Settled::default() })
}

/// When the wait for `name` is over; none for one without an end.
fn deadline(c: &Connection, job: i64, name: &str) -> Result<Option<i64>> {
    c.prepare_cached(FIND)
        .and_then(|mut select| select.query_row(params![job, name], |row| row.get(1)))
        .map_err(|error| sql_error("a job's wait for an answer", error))
}

/// What an answer did.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Answered {
    /// Whether it is the one the job gets: no other came before it, and its
    /// wait was not over.
    pub(crate) taken: bool,
    /// When the job it unblocked is due.
    pub(crate) due: Option<i64>,
}

/// Keeps the answer `name` of the job under `key`, and has a job that waits
/// for it run at once. A job that is gone, done or failed, is `not_found`.
pub(crate) fn answer(
    c: &Connection,
    queue: &QueueState,
    (key, name): (&str, &str),
    (answer, now): (&[u8], i64),
) -> Result<Answered> {
    let Some(there) = write::living(c, queue, key, now)? else {
        let why = format!("no job is there to take the answer {name:?}: it is done, failed, cancelled or never was");
        return Err(Error::new(ErrorKind::NotFound, why));
    };
    if execute(c, KEEP, params![there.id, name, answer, now], "an answer")? == 0 {
        return Ok(Answered { taken: false, due: None });
    }
    let waits_for_it = there.stands == Stands::Blocked && there.waits.as_deref() == Some(name);
    if !waits_for_it || rows::lease_held(c, there.id, now)? {
        return Ok(Answered { taken: true, due: None });
    }
    let due = claim::hold(queue, there.quiet.as_deref(), now);
    rows::unblock(c, queue.id, key, &there, due)?;
    Ok(Answered { taken: true, due: Some(due) })
}
