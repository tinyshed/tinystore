//! What the queues keep no longer: failed jobs past their own `keep` or
//! their queue's, done ids past their `dedupe`, and the ids jobs left behind.

use rusqlite::params;

use super::engine::Jobs;
use super::rows;
use crate::clock::millis;
use crate::sqlite::sql_error;
use crate::{Result, Store};

use crate::engine::{BATCH, BATCHES, in_batches};

/// The failed jobs of a queue kept for its `keep`: those without one of
/// their own, as every release before wrote them.
const EXPIRE_FAILED: &str = "delete from _tinystore_jobs_failed where (queue, id) in (
        select queue, id from _tinystore_jobs_failed where queue = ?1 and failed <= ?2 and until is null
        order by failed limit cast(?3 as integer))
    returning spill";
/// Jobs past their term that no run holds, in the order of their terms.
const EXPIRED_JOBS: &str =
    "select j.queue, j.next, j.id, j.key from _tinystore_jobs j indexed by _tinystore_jobs_expiring
    where j.expires <= ?1
        and not exists (select 1 from _tinystore_jobs_leases l where l.id = j.id and l.until > ?1)
    order by j.expires limit cast(?2 as integer)";
/// The failed jobs of every queue kept for a keep of their own.
const EXPIRE_FAILED_OWN: &str = "delete from _tinystore_jobs_failed where (queue, id) in (
        select queue, id from _tinystore_jobs_failed where until <= ?1 order by until limit cast(?2 as integer))
    returning spill";
const EXPIRE_DONE: &str = "delete from _tinystore_jobs_done where (queue, key) in (
        select queue, key from _tinystore_jobs_done where until <= ?1 order by until limit cast(?2 as integer))
    returning spill, result_spill";
/// How many ids a slice of a queue's holds, in their order after a place,
/// and the last of them.
const KEYS_SLICE: &str = "select count(*), coalesce(max(key), '') from (
    select key from _tinystore_jobs_keys where queue = ?1 and key > ?2 order by key limit cast(?3 as integer))";
/// Removes the ids of a slice whose job has left the queue.
const DROP_KEYS_LEFT: &str = "delete from _tinystore_jobs_keys where queue = ?1 and key > ?2 and key <= ?3
    and not exists (select 1 from _tinystore_jobs j where j.queue = _tinystore_jobs_keys.queue
        and j.next = _tinystore_jobs_keys.next and j.id = _tinystore_jobs_keys.id)";

/// What one maintenance pass removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Maintenance {
    /// Failed jobs past their own `keep` or their queue's.
    pub failed: usize,
    /// Done jobs past the span they were kept for: their `dedupe`, their
    /// queue's `keep_done`, or a result's hour.
    pub done: usize,
    /// Runs past the span their queue or schedule keeps them for.
    pub runs: usize,
    /// Ids that jobs gone from the queue left behind.
    pub ids: usize,
    /// Jobs past their term, `ttl` or `expires_at`, that no run held.
    pub expired: usize,
}

/// Removes what the queues this process opened keep no longer, 10,000 rows a
/// transaction. The store runs it every minute; a store opened without
/// background work leaves it to the caller.
pub fn maintain(store: &Store) -> Result<Maintenance> {
    let jobs = Jobs::of(store)?;
    crate::sqlite::own_work(|| run(&jobs))
}

pub(crate) fn run(jobs: &Jobs) -> Result<Maintenance> {
    let _one_at_a_time = jobs.hold_maintenance();
    let now = jobs.now();
    let mut done = Maintenance::default();
    done.expired += expire_terms(jobs, now)?;
    if done.expired > 0 {
        jobs.open_queues().iter().for_each(|queue| queue.watchers.changed());
    }
    for queue in jobs.open_queues() {
        let (id, cutoff) = (queue.id, now - millis(queue.policy.keep));
        done.failed += batches(jobs, move |tx| expire(tx, EXPIRE_FAILED, params![id, cutoff, BATCH as i64]))?;
        done.ids += drop_keys_left(jobs, id, &queue.keys_after)?;
    }
    done.failed += batches(jobs, move |tx| expire(tx, EXPIRE_FAILED_OWN, params![now, BATCH as i64]))?;
    done.done += batches(jobs, move |tx| expire_done(tx, now))?;
    done.runs += batches(jobs, move |tx| super::runs::expire(tx, now, BATCH))?;
    jobs.file().sweep();
    Ok(done)
}

/// Deletes the jobs past their term that no run holds, telling the watchers
/// of a queue this process holds open that each was cancelled.
fn expire_terms(jobs: &Jobs, now: i64) -> Result<usize> {
    let queues: std::collections::HashMap<i64, std::sync::Arc<super::state::QueueState>> =
        jobs.open_queues().into_iter().map(|queue| (queue.id, queue)).collect();
    let queues = std::sync::Arc::new(queues);
    batches(jobs, move |tx| {
        let read = (EXPIRED_JOBS, "maintenance: jobs past their term");
        let ended: Vec<(i64, i64, i64, Option<String>)> =
            crate::sqlite::query_cached(tx, read, params![now, BATCH as i64], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?;
        for (queue, next, id, key) in &ended {
            rows::end_job(tx, *queue, (*next, *id))?;
            if let (Some(state), Some(key)) = (queues.get(queue), key) {
                state.watchers.cancelled(key, true);
            }
        }
        Ok(ended.len())
    })
}

/// Runs one batch a transaction until a batch removes fewer than a full one,
/// at most `BATCHES` times.
fn batches(
    jobs: &Jobs,
    batch: impl Fn(&crate::sqlite::Tx<'_>) -> Result<usize> + Clone + Send + 'static,
) -> Result<usize> {
    in_batches(|| jobs.file().write(0, batch.clone()))
}

/// Deletes one batch of rows and the values they spilled.
fn expire(c: &rusqlite::Connection, sql: &str, params: impl rusqlite::Params) -> Result<usize> {
    let spilled: Vec<Option<i64>> = crate::sqlite::query_cached(c, (sql, "maintenance"), params, |row| row.get(0))?;
    for spill in &spilled {
        rows::drop_spill(c, *spill)?;
    }
    Ok(spilled.len())
}

/// Deletes one batch of done jobs, and the values and results they spilled.
fn expire_done(c: &rusqlite::Connection, now: i64) -> Result<usize> {
    let read = (EXPIRE_DONE, "maintenance: done jobs");
    let spilled: Vec<(Option<i64>, Option<i64>)> =
        crate::sqlite::query_cached(c, read, params![now, BATCH as i64], |row| Ok((row.get(0)?, row.get(1)?)))?;
    for (value, result) in &spilled {
        rows::drop_spill(c, *value)?;
        rows::drop_spill(c, *result)?;
    }
    Ok(spilled.len())
}

/// Removes the ids that jobs gone from a queue left behind. It walks the
/// queue's ids in order from where the last call ended, and starts again from
/// the first once it has reached the last.
fn drop_keys_left(jobs: &Jobs, queue: i64, after: &std::sync::Mutex<String>) -> Result<usize> {
    let mut dropped = 0;
    for _ in 0..BATCHES {
        let from = after.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let (examined, last, removed) = jobs.file().write(0, move |tx| {
            let (examined, last): (i64, String) = tx
                .prepare_cached(KEYS_SLICE)
                .and_then(|mut select| {
                    select.query_row(params![queue, from, BATCH as i64], |row| Ok((row.get(0)?, row.get(1)?)))
                })
                .map_err(|error| sql_error("maintenance: ids", error))?;
            if examined == 0 {
                return Ok((0, last, 0));
            }
            let removed = tx
                .prepare_cached(DROP_KEYS_LEFT)
                .and_then(|mut delete| delete.execute(params![queue, from, last]))
                .map_err(|error| sql_error("maintenance: ids left behind", error))?;
            Ok((examined, last, removed))
        })?;
        dropped += removed;
        let finished = usize::try_from(examined).unwrap_or(0) < BATCH;
        *after.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = if finished { String::new() } else { last };
        if finished {
            break;
        }
    }
    Ok(dropped)
}
