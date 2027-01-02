//! The runs of a schedule or a queue that keeps them: a row written in the
//! commit that claims the job, and closed in the one that settles it, so that
//! a run whose process died is among them, which an event its handler writes
//! would miss. A queue that keeps none writes nothing here.

use std::time::SystemTime;

use rusqlite::{Connection, params};
use serde_json::Value;

use super::claim::{DueRow, How, Lease, Settled};
use super::queue::Queue;
use super::read::PAGE_JOBS;
use super::rows::execute;
use super::state::QueueState;
use crate::clock::{from_unix_millis, millis};
use crate::sqlite::sql_error;
use crate::{Error, Page, Result};

/// The runs a page holds unless a call says.
const DEFAULT_PAGE: usize = 100;
/// The most bytes of results a page holds.
const PAGE_BYTES: usize = 4 << 20;

/// How a run ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RunOutcome {
    /// It has not ended.
    Running,
    #[default]
    Done,
    /// It was its job's last attempt, or `run.fail` ended it.
    Failed,
    /// It failed, and its job runs again.
    Retried,
    Snoozed,
    /// It ended to wait for an answer.
    Blocked,
    /// It ended without an answer, and nobody can say what it did.
    Unknown,
    /// Its process died, or its worker vanished.
    Died,
    Cancelled,
}

impl RunOutcome {
    const ALL: [RunOutcome; 9] = [
        RunOutcome::Running,
        RunOutcome::Done,
        RunOutcome::Failed,
        RunOutcome::Retried,
        RunOutcome::Snoozed,
        RunOutcome::Blocked,
        RunOutcome::Unknown,
        RunOutcome::Died,
        RunOutcome::Cancelled,
    ];

    /// Its word in every language.
    pub fn as_str(self) -> &'static str {
        match self {
            RunOutcome::Running => "running",
            RunOutcome::Done => "done",
            RunOutcome::Failed => "failed",
            RunOutcome::Retried => "retried",
            RunOutcome::Snoozed => "snoozed",
            RunOutcome::Blocked => "blocked",
            RunOutcome::Unknown => "unknown",
            RunOutcome::Died => "died",
            RunOutcome::Cancelled => "cancelled",
        }
    }
}

/// One run of a job, as its queue or its schedule keeps it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PastRun {
    /// The job's id; a schedule's is its name.
    pub id: Option<String>,
    /// When the run was due.
    pub at: SystemTime,
    /// Its number among its job's attempts, the first being 1.
    pub attempt: u32,
    pub started_at: SystemTime,
    /// None while it runs; for one whose process died, when its lease ended, up
    /// to half a minute after.
    pub ended_at: Option<SystemTime>,
    pub outcome: RunOutcome,
    pub error: Option<String>,
    /// What `run.done_with` answered.
    pub result: Option<Value>,
}

/// Which runs a page lists, the last started first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunFilter {
    id: Option<String>,
    limit: Option<usize>,
    after: Option<String>,
}

impl RunFilter {
    /// The runs of the job under `id` alone.
    pub fn id(id: impl Into<String>) -> RunFilter {
        RunFilter { id: Some(id.into()), ..RunFilter::default() }
    }

    /// Runs a page holds at most: 100 unless said, 1000 at most.
    pub fn limit(mut self, runs: usize) -> RunFilter {
        self.limit = Some(runs);
        self
    }

    /// Where the page before ended: its `next`.
    pub fn after(mut self, next: impl Into<String>) -> RunFilter {
        self.after = Some(next.into());
        self
    }
}

const OPEN_RUN: &str = "insert into _tinystore_jobs_runs (queue, job, key, at, attempt, started, outcome, until)
    values (?1, ?2, ?3, ?4, ?5, ?6, 'running', ?7)";
/// Closes a job's run under way: when it began, if a handler did, and how it ended.
const CLOSE_RUN: &str = "update _tinystore_jobs_runs
    set started = coalesce(?2, started), ended = ?3, outcome = ?4, error = ?5, result = ?6
    where job = ?1 and ended is null";
/// A job claimed and given back before a handler began it ran nothing.
const DROP_RUN: &str = "delete from _tinystore_jobs_runs where job = ?1 and ended is null";
/// The run of a lease that ended without a settlement, closed at its end.
const CLOSE_LOST: &str = "update _tinystore_jobs_runs
    set ended = (select l.until from _tinystore_jobs_leases l where l.id = ?1), outcome = 'died', error = ?2
    where job = ?1 and ended is null and exists (select 1 from _tinystore_jobs_leases l where l.id = ?1)";
/// Every run under way in a process that died: no run outlives its process.
const CLOSE_DEAD: &str = "update _tinystore_jobs_runs
    set ended = max(started, min(?1,
            coalesce((select l.until from _tinystore_jobs_leases l where l.id = _tinystore_jobs_runs.job), ?1))),
        outcome = 'died', error = ?2
    where ended is null";
const DIED: &str = "its process died or its worker vanished while it ran";

const PAGE: &str = "select id, key, at, attempt, started, ended, outcome, error, result from _tinystore_jobs_runs
    where queue = ?1 and id < ?2 order by id desc limit cast(?3 as integer)";
const PAGE_OF_ID: &str = "select id, key, at, attempt, started, ended, outcome, error, result from _tinystore_jobs_runs
    where queue = ?1 and key = ?4 and id < ?2 order by id desc limit cast(?3 as integer)";

/// Writes the run a claim starts, once the one a lease that ended left open
/// is closed.
pub(super) fn open(c: &Connection, queue: &QueueState, lease: &Lease, now: i64) -> Result<()> {
    let Some(keep) = queue.policy.runs else {
        return Ok(());
    };
    let until = now.saturating_add(millis(keep));
    let opened = params![queue.id, lease.id, lease.key, lease.at, lease.attempt, now, until];
    execute(c, OPEN_RUN, opened, "a run").map(drop)
}

/// Closes the run a claim finds left open by the lease it is about to take
/// over, which ended without a settlement.
pub(super) fn close_before(c: &Connection, queue: &QueueState, row: &DueRow) -> Result<()> {
    if queue.policy.runs.is_none() { Ok(()) } else { close_lost(c, row.id) }
}

/// Closes the run of `job` whose lease ended without a settlement, if it kept one.
pub(crate) fn close_lost(c: &Connection, job: i64) -> Result<()> {
    execute(c, CLOSE_LOST, params![job, DIED], "a run whose lease ended").map(drop)
}

/// Closes the runs of a process that died, before its leases go.
pub(crate) fn close_dead(c: &Connection, now: i64) -> Result<()> {
    execute(c, CLOSE_DEAD, params![now, DIED], "the runs of a process that died").map(drop)
}

pub(crate) fn close_cancelled(c: &Connection, job: i64, now: i64) -> Result<()> {
    let none = Option::<i64>::None;
    let closed = params![job, none, now, RunOutcome::Cancelled.as_str(), none, none];
    execute(c, CLOSE_RUN, closed, "a cancelled run").map(drop)
}

/// Closes the run a settlement ends.
pub(super) fn close(c: &Connection, lease: &Lease, (how, settled): (&How, &Settled), now: i64) -> Result<()> {
    if matches!(how, How::GiveBack) {
        return execute(c, DROP_RUN, [lease.id], "a run given back").map(drop);
    }
    let (began, _) = lease.last_run(now);
    let result = match how {
        How::Done { result } => result.as_deref(),
        _ => None,
    };
    let closed =
        params![lease.id, began, now, settled.outcome.as_str(), settled.failed.as_deref().or(how.cause()), result];
    execute(c, CLOSE_RUN, closed, "a run that ended").map(drop)
}

/// A page of a queue's runs as `filter` asks.
pub(crate) fn page(c: &Connection, queue: &QueueState, filter: &RunFilter) -> Result<Page<PastRun>> {
    let limit = filter.limit.unwrap_or(DEFAULT_PAGE);
    if limit == 0 || limit > PAGE_JOBS {
        return Err(Error::invalid(format!("a page of {limit} runs, not 1 to {PAGE_JOBS}")));
    }
    let after: i64 = match &filter.after {
        None => i64::MAX,
        Some(after) => after.parse().map_err(|_| {
            crate::reasons::PAGE_WRONG_CURSOR.error(format!("a cursor of {after:?}, which no page of runs gave"))
        })?,
    };
    let asked = limit as i64 + 1;
    let mut select = c
        .prepare_cached(if filter.id.is_some() { PAGE_OF_ID } else { PAGE })
        .map_err(|error| sql_error("a page of runs", error))?;
    let mut rows = match &filter.id {
        Some(id) => select.query(params![queue.id, after, asked, id]),
        None => select.query(params![queue.id, after, asked]),
    }
    .map_err(|error| sql_error("a page of runs", error))?;
    let (mut page, mut last, mut bytes) = (Page { items: Vec::new(), next: None }, after, 0);
    while let Some(row) = rows.next().map_err(|error| sql_error("a page of runs", error))? {
        let (number, run, size) = run_of(row).map_err(|error| sql_error("a run", error))?;
        bytes += size;
        if page.items.len() == limit || !page.items.is_empty() && bytes > PAGE_BYTES {
            page.next = Some(last.to_string());
            break;
        }
        last = number;
        page.items.push(run);
    }
    Ok(page)
}

/// A run as its row has it, with its number and the bytes of its result.
fn run_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<(i64, PastRun, usize)> {
    let word: String = row.get(6)?;
    let result: Option<Vec<u8>> = row.get(8)?;
    let size = result.as_ref().map_or(0, Vec::len);
    let run = PastRun {
        id: row.get(1)?,
        at: from_unix_millis(row.get(2)?),
        attempt: u32::try_from(row.get::<_, i64>(3)?).unwrap_or(u32::MAX),
        started_at: from_unix_millis(row.get(4)?),
        ended_at: row.get::<_, Option<i64>>(5)?.map(from_unix_millis),
        outcome: RunOutcome::ALL.into_iter().find(|outcome| outcome.as_str() == word).unwrap_or(RunOutcome::Died),
        error: row.get(7)?,
        result: result.and_then(|result| serde_json::from_slice(&result).ok()),
    };
    Ok((row.get(0)?, run, size))
}

const EXPIRE_RUNS: &str = "delete from _tinystore_jobs_runs where id in (
        select id from _tinystore_jobs_runs where until <= ?1 and ended is not null
        order by until limit cast(?2 as integer))";

/// Deletes one batch of the runs kept long enough, and says how many.
pub(super) fn expire(c: &Connection, now: i64, batch: usize) -> Result<usize> {
    execute(c, EXPIRE_RUNS, params![now, batch as i64], "maintenance: runs")
}

impl<V> Queue<V>
where
    V: serde::Serialize + serde::de::DeserializeOwned + Send + 'static,
{
    /// The runs the queue's jobs made, the last started first, a page at a
    /// time: when each started and ended, how, and why it failed, one whose
    /// process died among them. A queue opened without
    /// [`keep_runs`](super::QueueBuilder::keep_runs) keeps none.
    pub fn runs(&self, filter: &RunFilter) -> Result<Page<PastRun>> {
        self.jobs.file().read(|c| page(c, &self.state, filter)).map_err(|error| self.fail(None, error))
    }
}
