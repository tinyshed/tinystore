//! Claims and settlements: a claim leases due jobs to a worker, and a
//! settlement ends a lease by what its handler answered. A lease is its
//! attempt: a settlement names the attempt it claimed, and one whose lease
//! ended and whose job another claim has taken since changes nothing.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};

use super::alert::{self, Checked};
use super::answers::{self, Waiting};
use super::call::{LONGEST_SPAN, in_years};
use super::dedupe::Dedupe;
use super::doubt::{self, Claims, Doubt, Stands};
use super::failures::{self, Added, Failure};
use super::gather;
use super::policy::Policy;
use super::quiet::Hours;
use super::repeat::Repeat;
use super::rows::{self, PARKED_BY, execute};
use super::runs::{self, RunOutcome};
use super::state::QueueState;
use super::values::Kept;
use crate::sqlite::{query_cached, sql_error};
use crate::text::fnv1a;
use crate::{Error, ErrorKind, Result};

/// Jobs one claim takes at most, and jobs of full groups it parks at most,
/// so that a backlog holds the writer briefly.
pub(crate) const CLAIM_BATCH: usize = 1000;
const PARK_AT_MOST: usize = 1000;

/// A failure as a job keeps it: its text, at most this long.
const MAX_ERROR: usize = 4096;

const CLAIM_JOBS: &str = "select next, id, key, at, attempt, value, spill, grp, expires, taken, quiet, stands
    from _tinystore_jobs j
    where queue = ?1 and next <= ?2
        and not exists (select 1 from _tinystore_jobs_leases l where l.id = j.id and l.until > ?2)
    order by next, id limit cast(?3 as integer)";
/// A lease's attempt counts the attempt a lease that ended without a
/// settlement held, so that a job whose process died each time fails for good.
///
/// What a write here changes is read back by a select of its own rather than
/// by `returning`, which costs a statement a microsecond more, a claim and
/// its settlement three.
const TAKE_LEASE: &str =
    "insert into _tinystore_jobs_leases (id, queue, next, attempt, until) values (?1, ?2, ?3, ?4, ?5)
    on conflict (id) do update set next = excluded.next, until = excluded.until,
        attempt = max(_tinystore_jobs_leases.attempt, excluded.attempt - 1) + 1";
const LEASE_ATTEMPT: &str = "select attempt from _tinystore_jobs_leases where id = ?1";
/// A claim of a job a gather came to while a run whose lease ended held it:
/// this run reads the whole list, so nothing of it is cut off at its end, nor
/// run once more for the gather's `again`.
const FORGET_GATHERED: &str =
    "update _tinystore_jobs set again = null, taken = null where queue = ?1 and next = ?2 and id = ?3";
const LIVE_LEASES: &str = "select count(*) from _tinystore_jobs_leases where queue = ?1 and until > ?2";
const RUNNING_IN_GROUPS: &str = "select j.grp, count(*) from _tinystore_jobs_leases l
        join _tinystore_jobs j on j.queue = l.queue and j.next = l.next and j.id = l.id
    where l.queue = ?1 and l.until > ?2 and j.grp is not null
    group by j.grp";
const NEXT_DUE: &str = "select next from _tinystore_jobs j where queue = ?1 and next < 576460752303423488
        and not exists (select 1 from _tinystore_jobs_leases l where l.id = j.id and l.until > ?2)
    order by next, id limit 1";
const EARLIEST_LEASE: &str = "select min(until) from _tinystore_jobs_leases where queue = ?1 and until > ?2";

/// A settlement drops its lease only where its claim left it: a claim that
/// parks a row moves its lease along, and a write that changes a row no live
/// lease holds ends the lease first, so a lease found there finds its row
/// there too. One whose row moved since writes nothing, not even the drop of
/// its lease, and is lost.
const DROP_LEASE: &str = "delete from _tinystore_jobs_leases where id = ?1 and attempt = ?2 and next = ?3";
const DROP_ANY_LEASE: &str = "delete from _tinystore_jobs_leases where id = ?1";
const EXTEND_LEASE: &str = "update _tinystore_jobs_leases set until = ?3 where id = ?1 and attempt = ?2 and next = ?4";
const JOB_HELD: &str = "select again, repeat, error, attempt, dedupe, keep, expires, taken, quiet, coalesce(asked, 0)
    from _tinystore_jobs
    where queue = ?1 and next = ?2 and id = ?3";
const JOB_SPILL: &str = "select spill from _tinystore_jobs where queue = ?1 and next = ?2 and id = ?3";
/// The spill and the dedupe of a job whose end deletes it: one that neither
/// repeats nor was asked to run again.
const DONE_SPILL: &str = "select spill, dedupe from _tinystore_jobs where queue = ?1 and next = ?2 and id = ?3
    and again is null and repeat is null";
/// A gather's latest time stays only for the list gathered while the job ran,
/// whose run `again` asked; the run that took the list before ends it, and
/// the count of the items it took goes with it. All three stay, ?10, while a
/// check may still say that the run that took the list did its work.
const MOVE_JOB: &str = "update _tinystore_jobs set next = ?4, at = ?5, attempt = ?6, error = ?7,
        ran = coalesce(?8, ran), took = coalesce(?9, took),
        latest = case when again is null then null else latest end,
        again = case when ?10 then again end, taken = case when ?10 then taken end,
        stands = ?11, waits = ?12, asked = ?13, well = coalesce(?14, well), well_took = coalesce(?15, well_took)
    where queue = ?1 and next = ?2 and id = ?3";
/// A job failed for good, kept until ?9 when it has a keep of its own, and
/// for its queue's when that is null.
const FAIL_JOB: &str = "insert into _tinystore_jobs_failed (queue, id, key, at, attempt, failed, error, value, spill,
        ran, took, grp, until)
    select queue, id, key, at, ?4, ?5, ?6, value, spill, coalesce(?7, ran), coalesce(?8, took), grp, ?9
    from _tinystore_jobs where queue = ?1 and next = ?2 and id = ?3";
const KEEP_DONE: &str =
    "insert into _tinystore_jobs_done (queue, key, until, at, attempt, value, spill, ran, took, grp,
        holds, result, result_spill)
    select queue, key, ?4, at, ?5, value, spill, coalesce(?6, ran), coalesce(?7, took), grp, ?8, ?9, ?10
    from _tinystore_jobs where queue = ?1 and next = ?2 and id = ?3";
const DROP_JOB_ROW: &str = "delete from _tinystore_jobs where queue = ?1 and next = ?2 and id = ?3";

/// A job in a worker's hands: where its row is, the attempt that is its token,
/// and what memory knows of its run.
#[derive(Debug)]
pub(crate) struct Lease {
    pub(crate) next: i64,
    pub(crate) id: i64,
    pub(crate) attempt: i64,
    pub(crate) at: i64,
    pub(crate) key: Option<String>,
    pub(crate) spill: Option<i64>,
    pub(crate) group: Option<String>,
    /// The value when the row held it; a spilled one is read outside the writer.
    pub(crate) inline: Option<Vec<u8>>,
    /// What its row said of its last run as it was claimed.
    pub(crate) stood: Stands,
    /// Its last run ended without an answer: nobody knows what it did.
    unsure: bool,
    /// What its worker does about that.
    pub(crate) doubt: Doubt,
    /// Whether this is its last attempt, or past it: its check's alone.
    last: bool,
    spent: bool,
    state: Mutex<LeaseState>,
    on_cancel: CancelHook,
}

/// What a cancel of the job tells whoever runs it beyond this process's
/// threads: a client's worker, whose handler stops on it.
#[derive(Default)]
struct CancelHook(Mutex<Option<Box<dyn FnOnce() + Send>>>);

impl std::fmt::Debug for CancelHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CancelHook")
    }
}

#[derive(Debug, Default)]
struct LeaseState {
    until: i64,
    /// When a handler began the job; none until one did.
    began: Option<i64>,
    settled: bool,
    /// Another claim, or a cancel, took the job after the lease ended.
    lost: bool,
    cancelled: bool,
    progress: Option<serde_json::Value>,
    /// The answer its run ended to wait for.
    waiting: Option<Waiting>,
}

/// Where a job's row lies, its next and its number, and its id, whose row
/// follows it when it moves.
type Place<'a> = (i64, i64, Option<&'a str>);

impl Lease {
    /// The job of a row no worker holds, as the settlement of a person's word
    /// on it takes one.
    pub(super) fn of_row(row: &rows::Row, key: &str) -> Lease {
        Lease {
            next: row.next,
            id: row.id,
            attempt: row.attempt,
            at: row.at,
            key: Some(key.to_owned()),
            spill: row.spill,
            group: None,
            inline: None,
            stood: row.stands,
            unsure: false,
            doubt: Doubt::RunAgain,
            last: false,
            spent: false,
            state: Mutex::default(),
            on_cancel: CancelHook::default(),
        }
    }

    pub(crate) fn until(&self) -> i64 {
        self.lock().until
    }

    pub(super) fn place(&self) -> Place<'_> {
        (self.next, self.id, self.key.as_deref())
    }

    /// Whether its worker asks its check before it runs the job: its last run
    /// ended without an answer.
    pub(crate) fn asks(&self) -> bool {
        self.unsure && self.doubt == Doubt::Ask
    }

    /// Whether the job fails for good when this run fails.
    pub(crate) fn last_attempt(&self) -> bool {
        self.last
    }

    /// Whether its attempts are all made, and only its check is left to ask.
    pub(crate) fn spent(&self) -> bool {
        self.spent
    }

    /// Marks that the run ended to wait for an answer.
    pub(crate) fn wait(&self, waiting: Waiting) {
        self.lock().waiting = Some(waiting);
    }

    /// The answer the run ended to wait for.
    pub(crate) fn waiting(&self) -> Option<Waiting> {
        self.lock().waiting.clone()
    }

    /// [`waiting`](Lease::waiting), for the one settlement that reads it.
    pub(crate) fn take_waiting(&self) -> Option<Waiting> {
        self.lock().waiting.take()
    }

    /// Says a handler began the job at `now`; false when a cancel took it first,
    /// and nothing may start it.
    pub(crate) fn begin(&self, now: i64) -> bool {
        let mut state = self.lock();
        if state.cancelled {
            return false;
        }
        state.began = Some(now);
        true
    }

    /// Whether a handler runs the job at `now`, rather than a worker keeping it
    /// for a handler still busy, or its lease having ended.
    pub(crate) fn running(&self, now: i64) -> bool {
        let state = self.lock();
        state.began.is_some() && !state.settled && state.until > now
    }

    pub(crate) fn started(&self) -> bool {
        self.lock().began.is_some()
    }

    /// Marks the lease of a job a cancel took: it settles nothing, and what
    /// runs it is told.
    pub(crate) fn cancel(&self) {
        let mut state = self.lock();
        (state.settled, state.lost, state.cancelled) = (true, true, true);
        drop(state);
        let hook = self.on_cancel.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(hook) = hook {
            hook();
        }
    }

    /// Calls `hook` when a cancel takes the job, at once when one has.
    #[cfg(feature = "wire")]
    pub(crate) fn when_cancelled(&self, hook: Box<dyn FnOnce() + Send>) {
        if self.cancelled() {
            return hook();
        }
        *self.on_cancel.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(hook);
        // a cancel between the check and the hook's keeping finds no hook
        if self.cancelled()
            && let Some(hook) = self.on_cancel.0.lock().unwrap_or_else(PoisonError::into_inner).take()
        {
            hook();
        }
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.lock().cancelled
    }

    pub(crate) fn settled(&self) -> bool {
        self.lock().settled
    }

    pub(crate) fn progress(&self) -> Option<serde_json::Value> {
        self.lock().progress.clone()
    }

    pub(crate) fn set_progress(&self, progress: serde_json::Value) {
        self.lock().progress = Some(progress);
    }

    /// The run a settlement at `now` records: when it began and how long it
    /// took; none when nothing began it.
    pub(crate) fn last_run(&self, now: i64) -> (Option<i64>, Option<i64>) {
        let began = self.lock().began;
        (began, began.map(|began| (now - began).max(0)))
    }

    /// Applies what a written settlement changed.
    pub(crate) fn apply(&self, settled: &Settled, extension: bool) {
        let mut state = self.lock();
        if let Some(until) = settled.until {
            state.until = until;
        }
        if settled.lost {
            (state.settled, state.lost) = (true, true);
        } else if !extension {
            state.settled = true;
        }
    }

    fn lock(&self) -> MutexGuard<'_, LeaseState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One claim: the queue it takes from, when, until when it leases, and how
/// many jobs it takes at most.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Claiming<'a> {
    pub(crate) queue: &'a QueueState,
    pub(crate) now: i64,
    pub(crate) until: i64,
    pub(crate) limit: usize,
    /// What its worker does with a job whose last run ended without an answer.
    pub(crate) doubt: Doubt,
}

/// What a claim leased, the jobs whose attempts had all ended without a
/// settlement, which it leased no more, and whether it stopped at its bound of
/// jobs parked with more due ones to look at.
#[derive(Debug, Default)]
pub(crate) struct Claimed {
    pub(crate) leases: Vec<Lease>,
    /// The jobs it ended rather than leased: their attempts all spent, their
    /// term come, or what their last run did unknown.
    pub(crate) abandoned: Vec<i64>,
    /// Of the abandoned, those failed for good: the others repeat, or a set
    /// asked them to run again, and wait for that time.
    pub(crate) failed: usize,
    /// The queue the failed ones were added to, and when the last is due.
    pub(crate) told: Option<Added>,
    pub(crate) more: bool,
}

/// Leases up to the claim's limit of due jobs, leaving the values they spilled
/// for their workers to read outside the writer.
///
/// A job whose attempts all ended without a settlement, its process dead or
/// its worker gone each time, fails for good instead of running again.
///
/// A queue with a total takes no more than its room, the writer counting the
/// live leases so that no two claims both see the last place free; one with a
/// rate no more than the rate lets start.
pub(crate) fn claim(c: &Connection, claiming: Claiming<'_>) -> Result<Claimed> {
    if claiming.queue.rests {
        return Ok(Claimed::default());
    }
    let room = room(c, &claiming)?;
    let limit = match &claiming.queue.rate {
        Some(rate) => rate.take(claiming.now, room),
        None => room,
    };
    if limit == 0 {
        return Ok(Claimed::default());
    }
    let claiming = Claiming { limit, ..claiming };
    let grouped = claiming.queue.policy.concurrency.group.is_some() || claiming.queue.group_rates.is_some();
    let claimed = if grouped { by_group(c, claiming) } else { in_order(c, claiming) };
    if let Some(rate) = &claiming.queue.rate {
        rate.give_back(limit - claimed.as_ref().map_or(0, |claimed| claimed.leases.len()));
    }
    claimed
}

/// How many jobs the claim may lease: its limit, and for a queue with a total
/// no more than the places its live leases leave.
fn room(c: &Connection, claiming: &Claiming<'_>) -> Result<usize> {
    let Some(total) = claiming.queue.policy.concurrency.total else {
        return Ok(claiming.limit);
    };
    let held: i64 = c
        .prepare_cached(LIVE_LEASES)
        .and_then(|mut select| select.query_row(params![claiming.queue.id, claiming.now], |row| row.get(0)))
        .map_err(|error| sql_error("a claim: the jobs running", error))?;
    let free = i64::from(total).saturating_sub(held).max(0);
    Ok(claiming.limit.min(usize::try_from(free).unwrap_or(0)))
}

/// Leases the first due jobs in the order of their time.
fn in_order(c: &Connection, claiming: Claiming<'_>) -> Result<Claimed> {
    let mut claimed = Claimed::default();
    for row in due(c, &claiming, claiming.limit)? {
        claimed.lease(c, &claiming, row)?;
    }
    Ok(claimed)
}

/// Leases due jobs in the order of their time, as `in_order` does, and moves
/// out of the way those of a group that may start none: parked while its
/// places are taken, or set to its turn under its group rate, counting what
/// it leases. Past `PARK_AT_MOST` moved it stops, with more due jobs to look
/// at.
fn by_group(c: &Connection, claiming: Claiming<'_>) -> Result<Claimed> {
    let mut running = running_by_group(c, &claiming)?;
    let mut claimed = Claimed::default();
    let (mut moved, mut counted) = (0, Vec::new());
    let walked = walk_by_group(c, &claiming, (&mut claimed, &mut counted), (&mut running, &mut moved));
    match walked {
        Ok(()) => Ok(claimed),
        Err(error) => {
            given_back(&claiming, &counted);
            Err(error)
        }
    }
}

/// Uncounts a start of each group of `counted`, whose jobs a claim did not
/// lease after all.
fn given_back(claiming: &Claiming<'_>, counted: &[String]) {
    if let Some(rates) = &claiming.queue.group_rates {
        counted.iter().for_each(|group| rates.give_back(group));
    }
}

/// `by_group`'s walk over the due jobs, the groups whose starts it counted
/// kept in `counted`, so that a claim that fails gives them back.
fn walk_by_group(
    c: &Connection,
    claiming: &Claiming<'_>,
    (claimed, counted): (&mut Claimed, &mut Vec<String>),
    (running, moved): (&mut HashMap<String, i64>, &mut usize),
) -> Result<()> {
    let bound = i64::from(claiming.queue.policy.concurrency.group.unwrap_or(u32::MAX));
    while claimed.leases.len() < claiming.limit {
        let asked = claiming.limit - claimed.leases.len();
        let due_now = due(c, claiming, asked)?;
        let found = due_now.len();
        for row in due_now {
            let full = row.group.as_ref().is_some_and(|group| running.get(group).copied().unwrap_or(0) >= bound);
            let to = match (&row.group, &claiming.queue.group_rates) {
                _ if full => Some(row.next + PARKED_BY),
                (Some(group), Some(rates)) => match rates.take(group, claiming.now) {
                    Ok(()) => {
                        counted.push(group.clone());
                        None
                    }
                    Err(turn) => Some(turn),
                },
                _ => None,
            };
            let rated = to.is_none() && row.group.is_some() && claiming.queue.group_rates.is_some();
            if let Some(to) = to {
                if *moved == PARK_AT_MOST {
                    claimed.more = true;
                    return Ok(());
                }
                *moved += 1;
                rows::move_to(c, claiming.queue.id, (row.next, row.id, row.key.as_deref()), to)?;
                continue;
            }
            let leased = claimed.lease_in_group(c, claiming, row, running)?;
            if rated && !leased {
                let group = counted.pop();
                given_back(claiming, group.as_slice());
            }
        }
        if found < asked {
            break;
        }
    }
    Ok(())
}

fn running_by_group(c: &Connection, claiming: &Claiming<'_>) -> Result<HashMap<String, i64>> {
    let read = (RUNNING_IN_GROUPS, "a claim: the jobs each group runs");
    query_cached(c, read, params![claiming.queue.id, claiming.now], |row| Ok((row.get(0)?, row.get(1)?)))
}

/// A due job as a claim reads it.
#[derive(Debug)]
pub(super) struct DueRow {
    next: i64,
    pub(super) id: i64,
    key: Option<String>,
    pub(super) at: i64,
    pub(super) attempt: i64,
    value: Option<Vec<u8>>,
    spill: Option<i64>,
    group: Option<String>,
    expires: Option<i64>,
    /// The leading items of its list a run whose lease ended read, once a
    /// gather came while that run held it.
    taken: Option<i64>,
    /// Its own quiet hours, as it keeps them.
    quiet: Option<String>,
    /// What is known of its last run.
    pub(super) stands: Stands,
}

impl DueRow {
    pub(super) fn place(&self) -> Place<'_> {
        (self.next, self.id, self.key.as_deref())
    }
}

/// Up to `limit` due jobs no live lease holds, in the order of their time.
fn due(c: &Connection, claiming: &Claiming<'_>, limit: usize) -> Result<Vec<DueRow>> {
    let read = (CLAIM_JOBS, "a claim: the jobs due");
    query_cached(c, read, params![claiming.queue.id, claiming.now, limit as i64], |row| {
        Ok(DueRow {
            next: row.get(0)?,
            id: row.get(1)?,
            key: row.get(2)?,
            at: row.get(3)?,
            attempt: row.get(4)?,
            value: row.get(5)?,
            spill: row.get(6)?,
            group: row.get(7)?,
            expires: row.get(8)?,
            taken: row.get(9)?,
            quiet: row.get(10)?,
            stands: row.get(11)?,
        })
    })
}

impl Claimed {
    /// Leases a due row, or fails it for good when this would be an attempt
    /// past the queue's attempts, in which case a job of its group may take the
    /// place it no longer wants. Says whether it leased.
    ///
    /// A job whose last run ended without an answer is leased for its worker's
    /// check, past its attempts too, or stays unknown with no check to ask.
    fn lease(&mut self, c: &Connection, claiming: &Claiming<'_>, row: DueRow) -> Result<bool> {
        let queue = claiming.queue;
        if self.passed_over(c, claiming, &row)? {
            return Ok(false);
        }
        let attempt = take_lease(c, claiming, &row)?;
        // a lease there before ended without a settlement, and counted its attempt
        let unsure = matches!(row.stands, Stands::Unanswered | Stands::Unknown) || attempt > row.attempt + 1;
        if unsure && matches!(doubt::claims(c, claiming, &row, attempt)?, Claims::LeftUnknown) {
            self.let_go(c, queue, &row)?;
            return Ok(false);
        }
        let asks = unsure && claiming.doubt == Doubt::Ask;
        if attempt > i64::from(queue.policy.attempts) && !asks {
            if let Abandoned::Failed(told) = abandon(c, claiming, &row, attempt - 1)? {
                self.failed += 1;
                self.told = told.or(self.told.take());
            }
            self.let_go(c, queue, &row)?;
            return Ok(false);
        }
        if row.taken.is_some() && !asks {
            execute(c, FORGET_GATHERED, params![queue.id, row.next, row.id], "a claim: what a gather counted")?;
        }
        let lease = leased(claiming, row, (attempt, unsure))?;
        runs::open(c, queue, &lease, claiming.now)?;
        self.leases.push(lease);
        Ok(true)
    }

    /// Whether a due row is not to be leased now: its term came, and it ends;
    /// its quiet hours hold it; or it is unknown, and this worker has no check.
    fn passed_over(&mut self, c: &Connection, claiming: &Claiming<'_>, row: &DueRow) -> Result<bool> {
        if row.expires.is_some_and(|expires| expires <= claiming.now) {
            end_term(c, claiming.queue, row.place())?;
            self.abandoned.push(row.id);
            return Ok(true);
        }
        if self.held_quiet(c, claiming, row)? {
            return Ok(true);
        }
        let unknown = row.stands == Stands::Unknown && claiming.doubt != Doubt::Ask;
        if unknown {
            doubt::step_over(c, claiming, row)?;
            self.more = true;
        }
        Ok(unknown)
    }

    /// Counts a due job the claim ended or left unknown, whose group's place
    /// goes to the next job of it.
    fn let_go(&mut self, c: &Connection, queue: &QueueState, row: &DueRow) -> Result<()> {
        self.abandoned.push(row.id);
        match (&row.group, queue.policy.concurrency.group) {
            (Some(group), Some(_)) => rows::unpark_one(c, queue.id, group),
            _ => Ok(()),
        }
    }

    /// Moves a due row whose quiet hours the claim falls in to their end, and
    /// says whether it did: a job a worker reaches late, after a backlog, a
    /// full group or the hours given to a queue that held it already, runs
    /// at their end, never inside them. One whose term comes first ends. A
    /// claim moves at most its limit of them, and finds the rest at its next.
    fn held_quiet(&mut self, c: &Connection, claiming: &Claiming<'_>, row: &DueRow) -> Result<bool> {
        let queue = claiming.queue;
        let held = hold(queue, row.quiet.as_deref(), claiming.now);
        if held <= claiming.now {
            return Ok(false);
        }
        let place = (row.next, row.id, row.key.as_deref());
        if row.expires.is_some_and(|expires| held >= expires) {
            end_term(c, queue, place)?;
            self.abandoned.push(row.id);
        } else {
            rows::move_to(c, queue.id, place, held)?;
        }
        self.more = true;
        Ok(true)
    }

    /// Leases a due job of a group, counting it among the group's running
    /// jobs, and says whether it leased it.
    fn lease_in_group(
        &mut self,
        c: &Connection,
        claiming: &Claiming<'_>,
        row: DueRow,
        running: &mut HashMap<String, i64>,
    ) -> Result<bool> {
        let group = row.group.clone();
        let leased = self.lease(c, claiming, row)?;
        if leased && let Some(group) = group {
            *running.entry(group).or_default() += 1;
        }
        Ok(leased)
    }
}

/// Takes a due job's lease, over one that ended without a settlement, whose
/// run it closes, and answers its attempt.
fn take_lease(c: &Connection, claiming: &Claiming<'_>, row: &DueRow) -> Result<i64> {
    runs::close_before(c, claiming.queue, row)?;
    let lease = params![row.id, claiming.queue.id, row.next, row.attempt + 1, claiming.until];
    execute(c, TAKE_LEASE, lease, "a claim: a job's lease")?;
    c.prepare_cached(LEASE_ATTEMPT)
        .and_then(|mut select| select.query_row([row.id], |found| found.get(0)))
        .map_err(|error| sql_error("a claim: a job's lease", error))
}

/// The lease of the due job `row`, whose check is asked of the items the run
/// it asks about read, and not of those gathered since.
fn leased(claiming: &Claiming<'_>, row: DueRow, (attempt, unsure): (i64, bool)) -> Result<Lease> {
    let attempts = i64::from(claiming.queue.policy.attempts);
    let asks = unsure && claiming.doubt == Doubt::Ask;
    let inline = match (row.value, row.taken) {
        (Some(list), Some(taken)) if asks => Some(gather::split(&list, taken.unsigned_abs())?.0),
        (value, _) => value,
    };
    Ok(Lease {
        next: row.next,
        id: row.id,
        attempt,
        at: row.at,
        key: row.key,
        spill: row.spill,
        group: row.group,
        inline,
        stood: row.stands,
        unsure,
        doubt: claiming.doubt,
        last: attempt >= attempts,
        spent: attempt > attempts,
        state: Mutex::new(LeaseState { until: claiming.until, ..LeaseState::default() }),
        on_cancel: CancelHook::default(),
    })
}

/// What became of a job whose every attempt ended without a settlement.
enum Abandoned {
    /// It repeats, or a set asked it to run again, and waits for that time.
    GoesOn,
    /// It failed for good, with the job that tells of it where its queue has
    /// one.
    Failed(Option<Added>),
}

/// Ends a job whose every attempt ended without a settlement, as a run that
/// failed ends: one that repeats, or that a set asked to run again, waits for
/// that time, and any other fails for good.
fn abandon(c: &Connection, claiming: &Claiming<'_>, row: &DueRow, attempts: i64) -> Result<Abandoned> {
    let cause = format!(
        "each of its {attempts} attempts ended without a settlement: its process died or its worker vanished while \
         it ran"
    );
    let (queue, place) = (claiming.queue, row.place());
    execute(c, DROP_ANY_LEASE, [row.id], "an abandoned job's lease")?;
    let held = held(c, queue, place)?;
    if let Some(next) = next_run(queue, row.at, &held, claiming.now) {
        run_again(c, queue, (place, &held), (next, Some(cause), false), (None, None))?;
        return Ok(Abandoned::GoesOn);
    }
    let ending = Ending { attempts, cause: &cause, ran: (None, None), now: claiming.now, forked: false };
    failed_for_good(c, queue, (place, &held), &ending).map(Abandoned::Failed)
}

/// How a job that failed for good ended: its attempts, why, its last run
/// and when.
struct Ending<'a> {
    attempts: i64,
    cause: &'a str,
    ran: (Option<i64>, Option<i64>),
    now: i64,
    /// Whether a job made of what was gathered while it ran lives on under its id.
    forked: bool,
}

/// Keeps a job that failed for good for its own keep or its queue's, or,
/// for a keep of zero, deletes it at once and tells its watchers it failed,
/// since a watcher that finds a job gone takes it for done otherwise. Every
/// failure goes through here, and adds the job that tells of it to the queue
/// its own sends them to.
fn failed_for_good(
    c: &Connection,
    queue: &QueueState,
    (place, held): (Place<'_>, &HeldRow),
    ending: &Ending<'_>,
) -> Result<Option<Added>> {
    let (next, id, key) = place;
    let told = tell_of_failure(c, queue, place, ending)?;
    let keep = held.keep.unwrap_or_else(|| crate::clock::millis(queue.policy.keep));
    if keep == 0 {
        let spilled: Option<i64> = c
            .prepare_cached(JOB_SPILL)
            .and_then(|mut select| select.query_row(params![queue.id, next, id], |row| row.get(0)))
            .map_err(|error| sql_error("a job failed for good", error))?;
        execute(c, DROP_JOB_ROW, params![queue.id, next, id], "a job failed for good")?;
        rows::drop_spill(c, spilled)?;
        if let Some(key) = key
            && !ending.forked
        {
            queue.watchers.failed(key, ending.cause);
        }
        return Ok(told);
    }
    // a failure kept under the id before, that of a job forked from, gives way
    if let Some(key) = key {
        rows::drop_failed(c, queue.id, key)?;
    }
    let until = held.keep.map(|keep| ending.now.saturating_add(keep));
    let (ran, took) = ending.ran;
    let failed = params![queue.id, next, id, ending.attempts, ending.now, ending.cause, ran, took, until];
    execute(c, FAIL_JOB, failed, "a job failed for good")?;
    execute(c, DROP_JOB_ROW, params![queue.id, next, id], "a job failed for good")?;
    Ok(told)
}

/// Adds the job that tells of a failure, its value read before the failed
/// job's row goes.
fn tell_of_failure(
    c: &Connection,
    queue: &QueueState,
    (next, id, key): Place<'_>,
    ending: &Ending<'_>,
) -> Result<Option<Added>> {
    if queue.policy.failed_to.is_none() {
        return Ok(None);
    }
    let value = rows::value_of(c, queue.id, (next, id))?;
    let failure = Failure { key, value: &value, error: ending.cause, attempts: ending.attempts };
    failures::tell(c, queue, &failure, ending.now)
}

/// When the queue next needs a claim: its first due job no live lease holds,
/// or the first live lease's end; none when neither is. For a queue whose total
/// is taken, the first live lease's end alone, since only that or a
/// settlement, which wakes the workers itself, makes room.
pub(crate) fn next_claim(c: &Connection, claiming: &Claiming<'_>) -> Result<Option<i64>> {
    if claiming.queue.rests {
        return Ok(None);
    }
    let full = claiming.queue.policy.concurrency.total.is_some() && room(c, &Claiming { limit: 1, ..*claiming })? == 0;
    let earliest_lease: Option<i64> = c
        .prepare_cached(EARLIEST_LEASE)
        .and_then(|mut select| select.query_row(params![claiming.queue.id, claiming.now], |row| row.get(0)))
        .map_err(|error| sql_error("a claim: the next lease to end", error))?;
    if full {
        return Ok(earliest_lease);
    }
    let due: Option<i64> = c
        .prepare_cached(NEXT_DUE)
        .and_then(|mut select| select.query_row(params![claiming.queue.id, claiming.now], |row| row.get(0)).optional())
        .map_err(|error| sql_error("a claim: the next job due", error))?;
    Ok(match (due, earliest_lease) {
        (Some(due), Some(lease)) => Some(due.min(lease)),
        (due, lease) => due.or(lease),
    })
}

/// How a settlement ends a lease.
#[derive(Clone, Debug)]
pub(crate) enum How {
    /// Done, with the result its run answered, as JSON.
    Done {
        result: Option<Vec<u8>>,
    },
    /// An alert's check answered whether its condition holds: done, and what
    /// it found is kept in the same write.
    Checked {
        holds: bool,
    },
    /// An attempt failed: again at `at`, or after the queue's backoff, and past
    /// its attempts it fails for good.
    Retry {
        at: Option<i64>,
        cause: String,
        ended: Ended,
    },
    Fail {
        cause: String,
    },
    /// Its check found its last run not done, with no attempt left.
    NotDone,
    /// Its check could not say what its last run did, and why when it threw.
    Unknown {
        cause: Option<String>,
    },
    /// The run ended to wait for an answer, the attempt not counted.
    Wait(Waiting),
    /// Not yet: again at `at`, the attempt not counted.
    Snooze {
        at: i64,
    },
    /// A worker that stopped before it ran the job: due at once, the attempt
    /// not counted.
    GiveBack,
    Extend {
        until: i64,
    },
}

/// What a failed attempt says of the work it was to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// Its handler answered: not done, and again later.
    Answered,
    /// It threw, or went away: nobody knows.
    Unanswered,
    /// No handler began it: what was known of the run before holds.
    Unstarted,
}

impl How {
    /// An attempt that ended without an answer, again after the backoff.
    pub(crate) fn unanswered(cause: impl Into<String>) -> How {
        How::Retry { at: None, cause: cause.into(), ended: Ended::Unanswered }
    }

    /// An attempt no handler began, again after the backoff.
    pub(crate) fn unstarted(cause: impl Into<String>) -> How {
        How::Retry { at: None, cause: cause.into(), ended: Ended::Unstarted }
    }

    /// Why the run failed, when it did.
    pub(super) fn cause(&self) -> Option<&str> {
        match self {
            How::Retry { cause, .. } | How::Fail { cause } | How::Unknown { cause: Some(cause) } => Some(cause),
            _ => None,
        }
    }

    /// The time a retry or a snooze asks for when no job may have it: one
    /// outside the years 1 to 9999, past which a job's time reads as parked.
    pub(crate) fn outside_years(&self) -> Option<i64> {
        match self {
            How::Retry { at: Some(at), .. } | How::Snooze { at } if !in_years(*at) => Some(*at),
            _ => None,
        }
    }
}

/// What a settlement changed that memory follows once it commits.
#[derive(Debug, Default)]
pub(crate) struct Settled {
    pub(crate) failed: Option<String>,
    /// When it is due again.
    pub(crate) due: Option<i64>,
    /// The lease was no longer the settlement's: nothing was written.
    pub(crate) lost: bool,
    pub(crate) until: Option<i64>,
    /// A job an alert's check, or a failure, added to another queue.
    pub(crate) added: Option<Added>,
    pub(crate) outcome: RunOutcome,
}

/// Writes one settlement. A lease that is no longer this worker's writes
/// nothing and answers `lost`.
pub(crate) fn settle(c: &Connection, queue: &QueueState, lease: &Lease, how: &How, now: i64) -> Result<Settled> {
    match write(c, queue, lease, how, now) {
        Err(error) if error.kind() == ErrorKind::Conflict => Ok(Settled { lost: true, ..Settled::default() }),
        settled => settled,
    }
}

fn write(c: &Connection, queue: &QueueState, lease: &Lease, how: &How, now: i64) -> Result<Settled> {
    if let How::Extend { until } = how {
        changed_one(c, EXTEND_LEASE, params![lease.id, lease.attempt, until, lease.next])?;
        return Ok(Settled { until: Some(*until), ..Settled::default() });
    }
    let settled = end_run(c, queue, lease, how, now)?;
    if queue.policy.runs.is_some() {
        runs::close(c, lease, (how, &settled), now)?;
    }
    Ok(settled)
}

/// Drops the lease and does to its job what its run's end says.
fn end_run(c: &Connection, queue: &QueueState, lease: &Lease, how: &How, now: i64) -> Result<Settled> {
    changed_one(c, DROP_LEASE, params![lease.id, lease.attempt, lease.next])?;
    if !matches!(how, How::GiveBack)
        && let (Some(group), Some(_)) = (&lease.group, queue.policy.concurrency.group)
    {
        rows::unpark_one(c, queue.id, group)?;
    }
    if let How::Done { result } = how
        && let Some(settled) = done_alone(c, queue, lease, result.as_deref())?
    {
        return Ok(settled);
    }
    let held = held(c, queue, lease.place())?;
    if let Some(settled) = superseded(c, queue, lease, (&held, how), now)? {
        return Ok(settled);
    }
    match how {
        How::Done { result } => done(c, queue, lease, &held, (result.as_deref(), now)),
        How::Checked { holds } => match alert::checked(c, queue, lease, *holds, now)? {
            Checked::Kept(added) => Ok(Settled { added, ..done(c, queue, lease, &held, (None, now))? }),
            Checked::Full(cause) => retry(c, queue, lease, &held, (None, &cause, Ended::Answered), now),
        },
        How::Retry { at, cause, ended } => retry(c, queue, lease, &held, (*at, cause, *ended), now),
        How::Fail { cause } => fail(c, queue, lease, &held, cause, now),
        How::NotDone => not_done(c, queue, lease, &held, now),
        How::Unknown { cause } => doubt::leave_unknown(c, queue, lease, &held, (cause.as_deref(), now)),
        How::Wait(waiting) => answers::block(c, queue, lease, (&held, waiting), now),
        How::Snooze { at } => snooze(c, queue, lease, (&held, *at), now),
        How::GiveBack => give_back(c, queue, lease, &held, now),
        How::Extend { .. } => unreachable!("an extension returned above"),
    }
}

/// Moves a job to the time its handler asked, its attempt not counted.
fn snooze(c: &Connection, queue: &QueueState, lease: &Lease, (held, at): (&HeldRow, i64), now: i64) -> Result<Settled> {
    let at = hold(queue, held.quiet.as_deref(), at);
    if past_term(held, at) {
        end_term(c, queue, lease.place())?;
        return Ok(Settled { outcome: RunOutcome::Snoozed, ..Settled::default() });
    }
    let ran = lease.last_run(now);
    let to =
        Moved { next: at, at: lease.at, attempt: held.attempt, error: held.error.clone(), ran, ..Moved::default() };
    move_job(c, queue, lease.place(), &to)?;
    Ok(Settled { due: Some(at), outcome: RunOutcome::Snoozed, ..Settled::default() })
}

/// Gives back a job no handler began, due at its own time. What was not known
/// of its last run is not known still, and a lease that ended before this one
/// counts the attempt it held.
fn give_back(c: &Connection, queue: &QueueState, lease: &Lease, held: &HeldRow, now: i64) -> Result<Settled> {
    let stands = match lease.stood {
        Stands::Unknown => Stands::Unknown,
        _ if lease.unsure => Stands::Unanswered,
        _ => Stands::Known,
    };
    let counted = if stands == Stands::Unanswered { lease.attempt - 1 } else { held.attempt };
    let to = Moved {
        next: lease.next,
        at: lease.at,
        attempt: counted,
        error: held.error.clone(),
        stands,
        asked: held.asked,
        gathered: stands != Stands::Known,
        ..Moved::default()
    };
    move_job(c, queue, lease.place(), &to)?;
    Ok(Settled { due: Some(now), ..Settled::default() })
}

/// Starts the run a set asked for while the job ran, where the run under way
/// would otherwise go on: after a retry, a snooze or a give back. Going on, it
/// would read the set's value, its steps answering with what they kept for
/// the value before, and run at its own time rather than the set's. A done
/// or a fail ends the run, and starts the set's by itself.
fn superseded(
    c: &Connection,
    queue: &QueueState,
    lease: &Lease,
    (held, how): (&HeldRow, &How),
    now: i64,
) -> Result<Option<Settled>> {
    let error = match how {
        How::Retry { .. } | How::Unknown { .. } if held.taken.is_some() => return Ok(None),
        // a check not asked yet is still to be, of what the run before it read
        How::GiveBack if held.taken.is_some() && lease.asks() => return Ok(None),
        How::Retry { cause, .. } => Some(bounded(cause)),
        How::Unknown { cause } => cause.as_deref().map(bounded),
        How::Snooze { .. } | How::GiveBack | How::Wait(_) => None,
        How::Done { .. } | How::Checked { .. } | How::Fail { .. } | How::NotDone | How::Extend { .. } => {
            return Ok(None);
        }
    };
    match (held.again, next_run(queue, lease.at, held, now)) {
        (Some(_), Some(next)) => {
            let outcome = match how {
                How::Retry { .. } => RunOutcome::Retried,
                How::Unknown { .. } => RunOutcome::Unknown,
                _ => RunOutcome::Snoozed,
            };
            let again = run_again(c, queue, (lease.place(), held), (next, error, false), lease.last_run(now))?;
            Ok(Some(Settled { outcome, ..again }))
        }
        _ => Ok(None),
    }
}

/// Deletes a done job that neither repeats nor was asked to run again,
/// reading nothing more first; none for a job that moves to its next time
/// instead, or one that its dedupe, its queue's, its `keep_done` or its result
/// may keep.
fn done_alone(c: &Connection, queue: &QueueState, lease: &Lease, result: Option<&[u8]>) -> Result<Option<Settled>> {
    let place = params![queue.id, lease.next, lease.id];
    let found: Option<(Option<i64>, Option<String>)> = c
        .prepare_cached(DONE_SPILL)
        .and_then(|mut select| select.query_row(place, |row| Ok((row.get(0)?, row.get(1)?))).optional())
        .map_err(|error| sql_error("a done job", error))?;
    let Some((spilled, dedupe)) = found else {
        return Ok(None);
    };
    let spans = dedupe.is_some() || queue.policy.dedupe.is_some() || queue.policy.keep_done.is_some();
    if lease.key.is_some() && (spans || result.is_some()) {
        return Ok(None);
    }
    execute(c, DROP_JOB_ROW, place, "a done job")?;
    rows::drop_spill(c, spilled)?;
    gone_done(queue, lease, result);
    Ok(Some(Settled::default()))
}

/// Tells the watchers of a done job nothing keeps what it answered, inside
/// the write that deletes it: they find it gone, and its result with it.
fn gone_done(queue: &QueueState, lease: &Lease, result: Option<&[u8]>) {
    if let (Some(key), Some(result)) = (&lease.key, result) {
        queue.watchers.done(key, result);
    }
}

/// What a settlement needs of the job's row.
#[derive(Debug)]
pub(super) struct HeldRow {
    pub(super) again: Option<i64>,
    repeat: Option<String>,
    pub(super) error: Option<String>,
    pub(super) attempt: i64,
    /// The job's own dedupe, as it keeps it.
    dedupe: Option<String>,
    /// The job's own keep, in milliseconds.
    keep: Option<i64>,
    /// When it leaves its queue unless written again.
    expires: Option<i64>,
    /// The leading items of its list the run read, once a gather came while it ran.
    pub(super) taken: Option<i64>,
    /// Its own quiet hours, as it keeps them.
    pub(super) quiet: Option<String>,
    /// How often its check could not say what its last run did.
    pub(super) asked: i64,
}

pub(super) fn held(c: &Connection, queue: &QueueState, (next, id, _): Place<'_>) -> Result<HeldRow> {
    c.prepare_cached(JOB_HELD)
        .and_then(|mut select| {
            select
                .query_row(params![queue.id, next, id], |row| {
                    Ok(HeldRow {
                        again: row.get(0)?,
                        repeat: row.get(1)?,
                        error: row.get(2)?,
                        attempt: row.get(3)?,
                        dedupe: row.get(4)?,
                        keep: row.get(5)?,
                        expires: row.get(6)?,
                        taken: row.get(7)?,
                        quiet: row.get(8)?,
                        asked: row.get(9)?,
                    })
                })
                .optional()
        })
        .map_err(|error| sql_error("a settled job's row", error))?
        .ok_or_else(lost)
}

/// Deletes a done job, or moves one that repeats, or that a set asked to run
/// again, to its next time; a job with an id that [`kept_done`] keeps leaves
/// its value, its last run and its result behind with its id.
pub(super) fn done(
    c: &Connection,
    queue: &QueueState,
    lease: &Lease,
    held: &HeldRow,
    (result, now): (Option<&[u8]>, i64),
) -> Result<Settled> {
    if let Some(taken) = held.taken.filter(|taken| *taken > 0) {
        let (_, gathered) = gather::split(&rows::value_of(c, queue.id, (lease.next, lease.id))?, taken as u64)?;
        rows::set_value(c, queue.id, (lease.next, lease.id), &Kept::of(gathered))?;
    }
    if let Some(next) = next_run(queue, lease.at, held, now) {
        return run_again(c, queue, (lease.place(), held), (next, None, true), lease.last_run(now));
    }
    if let (Some(span), Some(key)) = (kept_done(queue, held, (result.is_some(), now))?, &lease.key) {
        rows::drop_done(c, queue.id, key)?;
        keep_done(c, queue, lease, &span, (result, now))?;
        execute(c, DROP_JOB_ROW, params![queue.id, lease.next, lease.id], "a done job")?;
        return Ok(Settled::default());
    }
    let place = params![queue.id, lease.next, lease.id];
    let spilled: Option<i64> = c
        .prepare_cached(JOB_SPILL)
        .and_then(|mut select| select.query_row(place, |row| row.get(0)))
        .map_err(|error| sql_error("a done job", error))?;
    execute(c, DROP_JOB_ROW, place, "a done job")?;
    rows::drop_spill(c, spilled)?;
    gone_done(queue, lease, result);
    Ok(Settled::default())
}

/// How long a done job is kept to be read, and how long its id is taken, when
/// that is less.
struct KeptDone {
    until: i64,
    holds: Option<i64>,
}

/// How long a done job that ended with a result is kept when neither its queue
/// nor its dedupe says: whoever added it reads the result a moment later, and
/// would find the job gone without a word.
const RESULT_KEPT: Duration = Duration::from_hours(1);

/// How long a job done at `now` is kept: the longer of its dedupe, its own or
/// its queue's, which holds its id, and its queue's `keep_done`, which does
/// not. One that ended with a result and has neither is kept for
/// [`RESULT_KEPT`], its id free. None for any other, and for a span of zero.
fn kept_done(queue: &QueueState, held: &HeldRow, (answered, now): (bool, i64)) -> Result<Option<KeptDone>> {
    let dedupe = match &held.dedupe {
        Some(text) => Some(Dedupe::parse(text)?),
        None => queue.policy.dedupe.clone(),
    };
    let holds = dedupe.map(|dedupe| dedupe.until(now)).transpose()?.filter(|until| *until > now);
    let unsaid = (answered && holds.is_none()).then_some(RESULT_KEPT);
    let shown = queue.policy.keep_done.or(unsaid).map(|span| now.saturating_add(crate::clock::millis(span)));
    let shown = shown.filter(|until| *until > now);
    Ok(match (holds, shown) {
        (None, None) => None,
        (Some(holds), None) => Some(KeptDone { until: holds, holds: None }),
        (Some(holds), Some(shown)) if holds >= shown => Some(KeptDone { until: holds, holds: None }),
        (holds, Some(shown)) => Some(KeptDone { until: shown, holds: Some(holds.unwrap_or(now)) }),
    })
}

/// Keeps a done job under its id with its value, its last run and its result.
fn keep_done(
    c: &Connection,
    queue: &QueueState,
    lease: &Lease,
    kept: &KeptDone,
    (result, now): (Option<&[u8]>, i64),
) -> Result<()> {
    let (ran, took) = lease.last_run(now);
    let result = result.map(|result| Kept::of(result.to_vec()));
    let spilled = match &result {
        Some(result @ Kept::Spilled(_)) => rows::spill(c, rows::next_id(c)?, result)?,
        _ => None,
    };
    let inline = result.as_ref().and_then(Kept::inline);
    let place = (queue.id, lease.next, lease.id);
    let keep = params![place.0, place.1, place.2, kept.until, lease.attempt, ran, took, kept.holds, inline, spilled];
    execute(c, KEEP_DONE, keep, "a done job's id").map(drop)
}

/// Moves the job to its next attempt's time, or fails it past its attempts.
/// One whose run ended without an answer stays unknown with nobody to ask,
/// and is never failed before its check, when its worker has one: its work
/// may have been done.
fn retry(
    c: &Connection,
    queue: &QueueState,
    lease: &Lease,
    held: &HeldRow,
    (at, cause, ended): (Option<i64>, &str, Ended),
    now: i64,
) -> Result<Settled> {
    let unsure = match ended {
        Ended::Answered => false,
        Ended::Unanswered => true,
        Ended::Unstarted => lease.unsure,
    };
    if unsure && lease.doubt == Doubt::Unknown {
        return doubt::leave_unknown(c, queue, lease, held, (Some(cause), now));
    }
    let asked_first = unsure && lease.doubt == Doubt::Ask;
    if lease.last && !asked_first {
        return fail(c, queue, lease, held, cause, now);
    }
    let waited = at.unwrap_or_else(|| now.saturating_add(backoff(&queue.policy, lease.attempt, lease.id)));
    let due = match (held.taken, held.again) {
        // the check is asked of what the run read, and what came since waits for its word
        (Some(_), _) if asked_first => waited,
        // what a gather appended while it ran is retried with it, no earlier than
        // its settle; the steps answered for the shorter list run again on the whole
        (Some(_), Some(again)) => {
            rows::drop_steps(c, lease.id)?;
            waited.max(again)
        }
        _ => next_run(queue, lease.at, held, now).map_or(waited, |next| waited.min(next)),
    };
    let due = hold(queue, held.quiet.as_deref(), due);
    if past_term(held, due) {
        end_term(c, queue, lease.place())?;
        return Ok(Settled { outcome: RunOutcome::Retried, ..Settled::default() });
    }
    let to = Moved {
        next: due,
        at: lease.at,
        attempt: lease.attempt,
        error: Some(bounded(cause)),
        ran: lease.last_run(now),
        stands: if unsure { Stands::Unanswered } else { Stands::Known },
        gathered: asked_first,
        ..Moved::default()
    };
    move_job(c, queue, lease.place(), &to)?;
    Ok(Settled { due: Some(due), outcome: RunOutcome::Retried, ..Settled::default() })
}

/// What a job whose last run is known to have done nothing does next: it
/// runs again at once, or fails for good when no attempt is left.
pub(super) fn not_done(c: &Connection, queue: &QueueState, lease: &Lease, held: &HeldRow, now: i64) -> Result<Settled> {
    let made = lease.attempt - i64::from(lease.spent);
    if made < i64::from(queue.policy.attempts) {
        return doubt::run_again_now(c, queue, lease, held, now);
    }
    let cause = held.error.clone().unwrap_or_else(|| doubt::NO_ANSWER.to_owned());
    fail(c, queue, lease, held, &cause, now)
}

/// Keeps the job as failed for good. A job that repeats, or that a set asked
/// to run again, waits for that time instead, its error kept.
fn fail(c: &Connection, queue: &QueueState, lease: &Lease, held: &HeldRow, cause: &str, now: i64) -> Result<Settled> {
    let cause = bounded(cause);
    if let (Some(taken), Some(again)) = (held.taken, held.again) {
        return fail_gathered(c, queue, lease, (held, taken, again), (&cause, now));
    }
    if let Some(next) = next_run(queue, lease.at, held, now) {
        let again = run_again(c, queue, (lease.place(), held), (next, Some(cause), false), lease.last_run(now))?;
        return Ok(Settled { outcome: RunOutcome::Failed, ..again });
    }
    let ending = ending(lease, &cause, now, false);
    let added = failed_for_good(c, queue, (lease.place(), held), &ending)?;
    Ok(Settled { failed: Some(cause), added, outcome: RunOutcome::Failed, ..Settled::default() })
}

/// How a run that failed its job for good ended; a check that found it not
/// done was no attempt, and made no run.
fn ending<'a>(lease: &Lease, cause: &'a str, now: i64, forked: bool) -> Ending<'a> {
    let ran = if lease.spent { (None, None) } else { lease.last_run(now) };
    Ending { attempts: lease.attempt - i64::from(lease.spent), cause, ran, now, forked }
}

/// Fails for good a run a gather came during: the failed job keeps the items
/// the run read, and what was gathered since becomes a job of its own under
/// the id, due at its settle time, as an add after a failure would make it,
/// the failure's error shown until its first run ends.
fn fail_gathered(
    c: &Connection,
    queue: &QueueState,
    lease: &Lease,
    (held, taken, again): (&HeldRow, i64, i64),
    (cause, now): (&str, i64),
) -> Result<Settled> {
    let place = (lease.next, lease.id);
    let (read, gathered) = gather::split(&rows::value_of(c, queue.id, place)?, taken as u64)?;
    rows::set_value(c, queue.id, place, &Kept::of(read))?;
    rows::fork(
        c,
        queue.id,
        place,
        (hold(queue, held.quiet.as_deref(), again), rows::next_id(c)?),
        (&Kept::of(gathered), cause),
    )?;
    let added = failed_for_good(c, queue, (lease.place(), held), &ending(lease, cause, now, true))?;
    Ok(Settled {
        failed: Some(cause.to_owned()),
        due: Some(hold(queue, held.quiet.as_deref(), again)),
        added,
        outcome: RunOutcome::Failed,
        ..Settled::default()
    })
}

/// `at`, or the end of the job's quiet hours, its own as it keeps them or its
/// queue's, when it falls inside them. A job and a queue without any pay one
/// check each.
pub(super) fn hold(queue: &QueueState, kept: Option<&str>, at: i64) -> i64 {
    let hours = match (kept, &queue.policy.quiet) {
        (None, None) => return at,
        (Some(kept), _) => Hours::parse(kept),
        (None, Some(quiet)) => quiet.checked(),
    };
    match hours {
        Ok(hours) => hours.map_or(at, |hours| hours.hold(at)),
        Err(error) => {
            tracing::error!(target: "tinystore", %error, "a job's quiet hours do not read");
            at
        }
    }
}

/// When a settled job, whose run was for `at`, runs again without a retry: the
/// earlier of its repeat's next time, after `at` and after now, and the time a
/// set asked of it, held by its quiet hours.
fn next_run(queue: &QueueState, at: i64, held: &HeldRow, now: i64) -> Option<i64> {
    let repeated = held.repeat.as_deref().and_then(|text| match Repeat::parse(text) {
        Ok(repeat) => repeat.next(at.max(now)),
        Err(error) => {
            tracing::error!(target: "tinystore", %error, "a repeating job's repeat does not read");
            None
        }
    });
    let next = match (repeated, held.again) {
        (Some(repeated), Some(again)) => Some(repeated.min(again)),
        (repeated, again) => repeated.or(again),
    };
    next.map(|next| hold(queue, held.quiet.as_deref(), next))
}

/// Where a settlement moves a job's row: its next time and the time it runs
/// for, the attempts counted, its error, and the run it records, none for a
/// job given back, which keeps the one before.
#[derive(Default)]
pub(super) struct Moved {
    pub(super) next: i64,
    pub(super) at: i64,
    pub(super) attempt: i64,
    pub(super) error: Option<String>,
    pub(super) ran: (Option<i64>, Option<i64>),
    /// What is known of the run that ended.
    pub(super) stands: Stands,
    /// The answer it waits for.
    pub(super) waits: Option<String>,
    /// How often its check could not say.
    pub(super) asked: i64,
    /// Whether the run went well, which a job that repeats remembers.
    pub(super) well: bool,
    /// Whether what a gather added since the run read its list stays apart:
    /// its check may yet say that the run did its work.
    pub(super) gathered: bool,
}

pub(super) fn move_job(c: &Connection, queue: &QueueState, (next, id, key): Place<'_>, to: &Moved) -> Result<()> {
    let (ran, took) = to.ran;
    let (well, well_took) = if to.well { to.ran } else { (None, None) };
    let asked = (to.asked > 0).then_some(to.asked);
    let moved = params![
        queue.id,
        next,
        id,
        to.next,
        to.at,
        to.attempt,
        to.error,
        ran,
        took,
        to.gathered,
        to.stands.kept(),
        to.waits,
        asked,
        well,
        well_took
    ];
    execute(c, MOVE_JOB, moved, "a settled job")?;
    match key {
        Some(key) => rows::follow(c, queue.id, key, next, to.next),
        None => Ok(()),
    }
}

/// The wait after attempt `attempt` failed: the initial span, doubling, never
/// past the most, and a tenth longer or shorter by the job, so that the jobs
/// one outage failed do not return in the same second:
///
/// ```text
/// 1 s to 1 h: 1 s, 2 s, 4 s … 34 m 8 s, 1 h, 1 h … each ± 10 %
/// ```
///
/// A most past the longest span a job's time may move by is that span.
pub(crate) fn backoff(policy: &Policy, attempt: i64, id: i64) -> i64 {
    let (initial, most) = (crate::clock::millis(policy.backoff.0), crate::clock::millis(policy.backoff.1));
    let (initial, most) = (initial.min(LONGEST_SPAN), most.min(LONGEST_SPAN));
    let mut wait = initial;
    for _ in 1..attempt {
        if wait >= most {
            break;
        }
        wait = wait.saturating_mul(2);
    }
    let wait = wait.min(most);
    let spread = wait / 5 + 1;
    let jitter = i64::try_from(mix(id, attempt) % u64::try_from(spread).unwrap_or(1)).unwrap_or(0) - wait / 10;
    (wait + jitter).max(1)
}

/// Whether a job's run at `at` would start at or after its term, which no
/// run does.
fn past_term(held: &HeldRow, at: i64) -> bool {
    held.expires.is_some_and(|expires| at >= expires)
}

/// Ends a job whose term came before its next run: it leaves its queue as a
/// cancelled job does, its id free whatever its dedupe, and its watchers
/// told it was cancelled.
fn end_term(c: &Connection, queue: &QueueState, (next, id, key): Place<'_>) -> Result<()> {
    rows::end_job(c, queue.id, (next, id))?;
    if let Some(key) = key {
        queue.watchers.cancelled(key, true);
    }
    Ok(())
}

/// Moves a job that repeats to its next run: its steps gone, its attempts
/// from none, and the error its last run ended with, when it failed, or that
/// it went well; `ran` is the run it records, none for a run no handler began. A next run at or
/// after the job's term ends it instead: a repeat ends at its term.
fn run_again(
    c: &Connection,
    queue: &QueueState,
    (place, held): (Place<'_>, &HeldRow),
    (next, error, well): (i64, Option<String>, bool),
    ran: (Option<i64>, Option<i64>),
) -> Result<Settled> {
    if past_term(held, next) {
        end_term(c, queue, place)?;
        return Ok(Settled::default());
    }
    rows::drop_steps(c, place.1)?;
    let to = Moved { next, at: next, attempt: 0, error, ran, well, ..Moved::default() };
    move_job(c, queue, place, &to)?;
    Ok(Settled { due: Some(next), ..Settled::default() })
}

/// A number that varies with the job and its attempt, for the jitter.
fn mix(id: i64, attempt: i64) -> u64 {
    fnv1a(id.to_le_bytes().into_iter().chain(attempt.to_le_bytes()))
}

/// A failure as a job keeps it: its first `MAX_ERROR` bytes, cut on a
/// character, and `…` where more followed.
pub(super) fn bounded(cause: &str) -> String {
    if cause.len() <= MAX_ERROR {
        return cause.to_owned();
    }
    let mut end = MAX_ERROR;
    while !cause.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &cause[..end])
}

fn changed_one(c: &Connection, sql: &str, params: impl rusqlite::Params) -> Result<()> {
    let changed = c
        .prepare_cached(sql)
        .and_then(|mut statement| statement.execute(params))
        .map_err(|error| sql_error("a settlement: the job's lease", error))?;
    if changed == 0 {
        return Err(lost());
    }
    Ok(())
}

fn lost() -> Error {
    Error::new(ErrorKind::Conflict, "the job's lease ended and another claim or a change took it")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    // contract: JOB-07
    #[test]
    fn a_retry_waits_longer_each_time_within_a_tenth_either_way() {
        let policy = Policy { backoff: (Duration::from_secs(1), Duration::from_secs(60)), ..Policy::default() };
        let waits: Vec<i64> = (1..=8).map(|attempt| backoff(&policy, attempt, 42)).collect();
        for (attempt, wait) in (1..).zip(&waits) {
            let expected = (1000i64 << (attempt - 1)).min(60_000);
            assert!((expected * 9 / 10..=expected * 11 / 10 + 1).contains(wait), "attempt {attempt}: {wait}");
        }
        assert_ne!(backoff(&policy, 3, 42), backoff(&policy, 3, 43), "two jobs, two waits");
    }

    // contract: JOB-07
    #[test]
    fn a_backoff_with_no_most_waits_no_longer_than_a_job_may_and_never_overflows() {
        let policy = Policy { backoff: (Duration::from_secs(1), Duration::MAX), ..Policy::default() };
        for id in 0..100 {
            let wait = backoff(&policy, 100, id);
            assert!((1..=LONGEST_SPAN + LONGEST_SPAN / 10 + 1).contains(&wait), "job {id}: {wait}");
        }
    }

    #[test]
    fn a_kept_error_is_bounded_on_a_character() {
        let long = "é".repeat(MAX_ERROR);
        let kept = bounded(&long);
        assert!(kept.len() <= MAX_ERROR + '…'.len_utf8());
        assert!(kept.ends_with('…'));
    }
}
