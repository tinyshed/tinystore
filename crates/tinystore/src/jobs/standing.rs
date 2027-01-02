//! How a file's queues and schedules stand now, for a page a person watches:
//! the queues that hold a job, those with failures first, each with a few
//! seeks of its index, so that a page read again and again costs a store of
//! ten thousand queues no scan of their jobs.
//!
//! It is read from the file alone, beside whoever holds the store: a job a
//! worker runs is one its live lease names, where [`Queue::counts`] asks the
//! memory of the process whose workers run it.
//!
//! [`Queue::counts`]: super::Queue::counts

use std::time::{Duration, SystemTime};

use rusqlite::{Connection, params};

use super::doubt;
use super::engine::Jobs;
use super::read::LastRun;
use super::rows::{PARKED_FROM, due_of};
use crate::clock::from_unix_millis;
use crate::sqlite::{query_cached, sql_error};
use crate::{Result, Store};

/// The jobs of one state counted at most: past them the count says it is one
/// of at least so many.
const COUNTED: u64 = 1_000;
/// The queues, and the schedules, given at most.
pub const SHOWN: usize = 50;

/// How many jobs, exactly, or at least so many.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    pub count: u64,
    pub at_least: bool,
}

#[derive(Debug, Default)]
pub struct Standings {
    /// Those that hold a job or a failure, at most [`SHOWN`].
    pub queues: Vec<QueueStanding>,
    /// How many queues hold one.
    pub queues_with_jobs: u64,
    pub schedules: Vec<ScheduleStanding>,
    pub schedules_held: u64,
}

#[derive(Debug)]
pub struct QueueStanding {
    pub name: String,
    /// Due, and in no worker's hands.
    pub waiting: Counted,
    pub scheduled: Counted,
    pub failed: Counted,
    /// Jobs that wait for an answer.
    pub blocked: u64,
    /// Jobs whose last run ended without an answer, and not settled yet.
    pub unknown: u64,
    /// Jobs a live lease gives a worker.
    pub taken: u64,
    /// When the job that has waited longest was due.
    pub oldest_due: Option<SystemTime>,
    pub last_failure: Option<(SystemTime, String)>,
}

#[derive(Debug)]
pub struct ScheduleStanding {
    pub name: String,
    /// As the schedule keeps it: `@every 30s +6178ms`, `10 3 * * * Europe/Berlin`.
    pub repeat: Option<String>,
    pub next: Option<SystemTime>,
    /// A worker runs it now.
    pub taken: bool,
    pub last_run: Option<LastRun>,
    /// The last run that went well, however many failed since.
    pub last_success: Option<LastRun>,
    pub error: Option<String>,
}

const PICK_QUEUES: &str = "select id, name, jobs, count(*) over () from (
        select q.id, q.name, q.waiting as jobs,
            exists (select 1 from _tinystore_jobs_failed f
                where f.queue = q.id and (f.until is null or f.until > ?1)) as failing,
            (select min(j.next) from _tinystore_jobs j where j.queue = q.id) as soonest
        from _tinystore_jobs_queues q where q.kind = 'queue')
    where failing or soonest is not null
    order by failing desc, soonest is null, soonest, name limit cast(?2 as integer)";
const TAKEN: &str = "select queue, count(*) from _tinystore_jobs_leases where until > ?1 group by queue";
const LATER: &str = "select count(*) from (select 1 from _tinystore_jobs
    where queue = ?1 and next > ?2 and next < ?3 limit cast(?4 as integer))";
/// A job parked while its group is full is due too: see `rows`.
const DUE: &str = "select count(*) from (
    select 1 from _tinystore_jobs where queue = ?1 and next <= ?2
    union all select 1 from _tinystore_jobs where queue = ?1 and next >= ?3 limit cast(?4 as integer))";
const FAILED: &str = "select count(*) from (select 1 from _tinystore_jobs_failed
    where queue = ?1 and (until is null or until > ?2) limit cast(?3 as integer))";
const OLDEST_DUE: &str = "select next from _tinystore_jobs j where queue = ?1 and next <= ?2 and stands is not 2
    and not exists (select 1 from _tinystore_jobs_leases l where l.id = j.id and l.until > ?2)
    order by next limit 1";
const LAST_FAILURE: &str = "select failed, error from _tinystore_jobs_failed
    where queue = ?1 and (until is null or until > ?2) order by failed desc, id desc limit 1";
const SCHEDULES: &str = "select q.name, j.repeat, j.next, j.ran, j.took, j.error,
        exists (select 1 from _tinystore_jobs_leases l where l.id = j.id and l.until > ?1), count(*) over (),
        j.well, j.well_took
    from _tinystore_jobs_queues q left join _tinystore_jobs j on j.queue = q.id
    where q.kind = 'schedule'
    order by j.error is null, j.next is null, j.next, q.name limit cast(?2 as integer)";

/// How jobs.db's queues and schedules stand; none of them while the store has
/// no jobs.db.
pub(crate) fn standings(store: &Store) -> Result<Standings> {
    if !store.dir().join(super::engine::FILE).exists() {
        return Ok(Standings::default());
    }
    let jobs = Jobs::of(store)?;
    let now = jobs.now();
    jobs.file().read(|c| read(c, now))
}

/// How the queues kept in a database's file stand; none for a database no
/// queue was opened from.
#[cfg(feature = "sql")]
pub(crate) fn standings_in(database: &crate::sql::Database) -> Result<Standings> {
    const KEPT: &str = "select exists (select 1 from sqlite_schema where name = '_tinystore_jobs_queues')";
    let now = crate::unix_millis(database.now());
    database.file().read(|c| {
        let kept: bool = one(c, KEPT, params![])?;
        if kept { read(c, now) } else { Ok(Standings::default()) }
    })
}

fn read(c: &Connection, now: i64) -> Result<Standings> {
    let picked: Vec<(i64, String, i64, i64)> =
        query_cached(c, (PICK_QUEUES, WHAT), params![now, SHOWN as i64], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
    let taken: Vec<(i64, i64)> = query_cached(c, (TAKEN, WHAT), [now], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let taken_of = |id: i64| taken.iter().find(|(queue, _)| *queue == id).map_or(0, |(_, count)| count.unsigned_abs());
    let queues_with_jobs = picked.first().map_or(0, |(.., all)| all.unsigned_abs());
    let queues = picked
        .into_iter()
        .map(|(id, name, jobs, _)| queue(c, now, (id, name), (jobs.unsigned_abs(), taken_of(id))))
        .collect::<Result<_>>()?;
    let mut schedules_held = 0;
    let schedules = query_cached(c, (SCHEDULES, WHAT), params![now, SHOWN as i64], |row| {
        schedules_held = row.get::<_, i64>(7)?.unsigned_abs();
        Ok(ScheduleStanding {
            name: row.get(0)?,
            repeat: row.get(1)?,
            next: row.get::<_, Option<i64>>(2)?.map(|next| from_unix_millis(due_of(next))),
            taken: row.get(6)?,
            last_run: run_of(row.get(3)?, row.get(4)?),
            last_success: run_of(row.get(8)?, row.get(9)?),
            error: row.get(5)?,
        })
    })?;
    Ok(Standings { queues, queues_with_jobs, schedules, schedules_held })
}

/// A run from when it began and how long it took, in unix milliseconds.
fn run_of(ran: Option<i64>, took: Option<i64>) -> Option<LastRun> {
    let started_at = from_unix_millis(ran?);
    Some(LastRun { started_at, ended_at: started_at + Duration::from_millis(took.unwrap_or(0).unsigned_abs()) })
}

const WHAT: &str = "how the queues stand";

fn one<T: rusqlite::types::FromSql>(c: &Connection, sql: &str, given: impl rusqlite::Params) -> Result<T> {
    let read = c.prepare_cached(sql).and_then(|mut select| select.query_row(given, |row| row.get(0)));
    read.map_err(|error| sql_error(WHAT, error))
}

/// `jobs` is how many rows the queue has, which its triggers count, and
/// `taken` how many of them live leases hold.
fn queue(c: &Connection, now: i64, (id, name): (i64, String), (jobs, taken): (u64, u64)) -> Result<QueueStanding> {
    let most = COUNTED as i64 + 1;
    let count = |sql: &str, given: &[&dyn rusqlite::ToSql]| one::<i64>(c, sql, given).map(i64::unsigned_abs);
    let aside = doubt::aside(c, id, now)?;
    let set_aside = aside.unknown_later + aside.blocked;
    let later = count(LATER, params![id, now, PARKED_FROM, most])?;
    let due = |c| one::<i64>(c, DUE, params![id, now, PARKED_FROM, most]).map(i64::unsigned_abs);
    let (due, scheduled) = split(jobs, later, || due(c))?;
    let failure: Vec<(i64, String)> =
        query_cached(c, (LAST_FAILURE, WHAT), params![id, now], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let oldest: Vec<i64> = query_cached(c, (OLDEST_DUE, WHAT), params![id, now], |row| row.get(0))?;
    Ok(QueueStanding {
        name,
        waiting: Counted { count: due.count.saturating_sub(taken + aside.unknown_due), ..due },
        scheduled: Counted { count: scheduled.count.saturating_sub(set_aside), ..scheduled },
        failed: counted(count(FAILED, params![id, now, most])?),
        blocked: aside.blocked,
        unknown: aside.unknown_later + aside.unknown_due,
        taken,
        oldest_due: oldest.first().copied().map(from_unix_millis),
        last_failure: failure.into_iter().next().map(|(at, error)| (from_unix_millis(at), error)),
    })
}

/// A count that stopped one past [`COUNTED`].
fn counted(count: u64) -> Counted {
    Counted { count: count.min(COUNTED), at_least: count > COUNTED }
}

/// A queue's rows as those due and those due later, from how many there are:
/// both exact while either is within [`COUNTED`], however many the other is.
///
/// ```text
/// 1,000,000 jobs, 3 of them later   → 999,997 due, 3 later
/// 1,000,000 jobs, over 1,000 of each → at least 1,000 of both
/// ```
fn split(jobs: u64, later: u64, due: impl FnOnce() -> Result<u64>) -> Result<(Counted, Counted)> {
    let exact = |count| Counted { count, at_least: false };
    if later <= COUNTED {
        return Ok((exact(jobs.saturating_sub(later)), exact(later)));
    }
    let due = due()?;
    if due <= COUNTED {
        return Ok((exact(due), exact(jobs.saturating_sub(due))));
    }
    Ok((counted(due), counted(later)))
}

#[cfg(test)]
#[path = "standing_tests.rs"]
mod tests;
