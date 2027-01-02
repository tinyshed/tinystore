//! jobs' methods of the protocol, protocol/jobs.wire: handles on queues and
//! schedules, calls on their jobs, and workers whose handlers are a client's.
//! A value travels as its JSON, checked and kept as it came.
//!
//! A client's worker is a stream both ways. The server's loop claims the
//! queue's jobs as on any worker and hands each to the stream, which sends it
//! as a held job once one of the client's handlers is free; the client answers
//! each on the same stream. Every job the stream was handed is answered to the
//! loop once: by the client, by a cancel that took it, or by the stream's end.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use serde_json::value::RawValue;

use super::Link;
use super::codec::Message;
use super::protocol::{
    Empty, Failure, Handle, JobsAlert, JobsAlertOpen, JobsAnswer, JobsAnswerTo, JobsAwait, JobsAwaited, JobsCalendar,
    JobsCall, JobsChanged, JobsCounts, JobsGather, JobsGathered, JobsHeld, JobsId, JobsJob, JobsKept, JobsList, JobsOp,
    JobsPage, JobsPastRun, JobsQueueOpen, JobsQuiet, JobsRuns, JobsRunsPage, JobsScheduleOpen, JobsSettle, JobsStep,
    JobsTx, JobsTxResults, JobsWork, method,
};
use super::{Lent, Route};
#[cfg(feature = "sql")]
use crate::TxHandle;
use crate::clock::from_unix_millis;
use crate::engine::Home;
use crate::jobs::{
    Answers, Awaited, Change, Concurrency, Counts, Dedupe, Doubt, Ended, Filter, Gather, Gathered, Hand, Hears, How,
    Job, JobCall, Kind, Lease, PastRun, Queue, QueueBuilder, Quiet, Remote, RemoteWork, Report, Row, RunEnded,
    RunFilter, Seen, State, Subscription, Told, Waiting, Which, answer_json, awaited, begins, keep_encoded, kept,
    read_value, run_now_then, start_remote, status_of,
};
use crate::limits::{ANSWER_BYTES, PROGRESS_BYTES};
use crate::{Calendar, Error, ErrorKind, Store, Transaction, unix_millis};

/// A job's value as the wire carries it.
type Raw = Box<RawValue>;

use super::Answered;

/// A connection's workers, by stream.
type Works = Mutex<HashMap<u32, Arc<Work>>>;

/// A connection's watches, by stream.
type Watches = Mutex<HashMap<u32, Arc<Watching>>>;

/// A progress, as JSON, is at most this long: memory keeps it while its job
/// runs.
const MAX_PROGRESS: usize = PROGRESS_BYTES.bound as usize;
/// The handlers a client's worker runs at once at most.
const MAX_HANDLERS: u64 = 1024;

pub(crate) fn route(called: u16) -> Route {
    match called {
        method::JOBS_WORK => Route::Exchange,
        method::JOBS_WATCH => Route::Watch,
        method::JOBS_ADD
        | method::JOBS_SET
        | method::JOBS_UPDATE
        | method::JOBS_UPSERT
        | method::JOBS_GATHER
        | method::JOBS_CANCEL
        | method::JOBS_ANSWER
        | method::JOBS_SETTLE
        | method::JOBS_RUN_NOW => Route::Submit,
        _ => Route::Worker,
    }
}

/// What a connection opened, by handle, and its workers, by stream.
#[derive(Default)]
pub(crate) struct Handles {
    open: super::ByHandle<Opened>,
    works: Arc<Works>,
    watches: Arc<Watches>,
    /// The last run given: a run's number names its job on the connection, to
    /// its answer, a step and a keep.
    runs: Arc<AtomicU64>,
}

#[derive(Clone)]
struct Opened {
    queue: Queue<Raw>,
    /// The one job of a schedule or an alert is its repeat, which no call
    /// adds, sets or updates.
    kind: Kind,
}

/// Answers a call that runs to its end on this thread; a read connection's
/// is `read_only`.
pub(crate) fn call(
    store: &Store,
    handles: &Handles,
    lent: Lent<'_>,
    called: u16,
    body: &[u8],
    (max_body, read_only): (usize, bool),
) -> Answered {
    match called {
        method::JOBS_QUEUE_OPEN => {
            let open = JobsQueueOpen::decode(body)?;
            let queue =
                if read_only { queue_as_it_is(store, lent, &open)? } else { open_queue(store, handles, lent, open)? };
            handles.open(queue, Kind::Queue)
        }
        method::JOBS_SCHEDULE_OPEN => {
            handles.open(open_schedule(store, JobsScheduleOpen::decode(body)?)?, Kind::Schedule)
        }
        method::JOBS_ALERT_OPEN => handles.open(open_alert(store, handles, JobsAlertOpen::decode(body)?)?, Kind::Alert),
        method::JOBS_ALERT_GET => alert(handles, Handle::decode(body)?.handle),
        method::JOBS_GET => {
            let id = by_id(JobsId::decode(body)?, "a get")?;
            let job = handles.opened(id.handle)?.queue.get(&id.id)?;
            within(job.map_or_else(JobsJob::default, job_of).encode(), max_body)
        }
        method::JOBS_LIST => list(handles, JobsList::decode(body)?, max_body),
        method::JOBS_COUNTS => {
            let counts = handles.opened(Handle::decode(body)?.handle)?.queue.counts()?;
            let Counts { scheduled, waiting, running, failed, blocked, unknown } = counts;
            Ok(JobsCounts { scheduled, waiting, running, failed, blocked, unknown }.encode())
        }
        method::JOBS_RUNS => runs(handles, JobsRuns::decode(body)?, max_body),
        method::JOBS_AWAIT => await_answer(handles, &JobsAwait::decode(body)?, max_body),
        method::JOBS_TX => tx(store, handles, &JobsTx::decode(body)?),
        method::JOBS_STEP => step(handles, JobsStep::decode(body)?, max_body),
        method::JOBS_KEEP => keep(handles, JobsStep::decode(body)?),
        other => Err(Failure::unimplemented(format!("method {other:#06x}"))),
    }
}

/// Queues a job's write and returns; `done` gets its answer on the thread
/// that commits it, so that no thread of the session waits for a commit and
/// the writes in flight share one.
pub(crate) fn submit(handles: &Handles, called: u16, body: &[u8], done: impl FnOnce(Answered) + Send + 'static) {
    let change = match called {
        method::JOBS_RUN_NOW => return run_now(handles, body, done),
        method::JOBS_CANCEL => return cancel_then(handles, body, done),
        method::JOBS_GATHER => return gather_then(handles, body, done),
        method::JOBS_ANSWER => return answer_then(handles, body, done),
        method::JOBS_SETTLE => return settle_then(handles, body, done),
        method::JOBS_ADD => Change::Add,
        method::JOBS_SET => Change::Set,
        method::JOBS_UPSERT => Change::Upsert,
        _ => Change::Update,
    };
    let mut done = Some(done);
    let queued = JobsCall::decode(body).and_then(|call| {
        on_job(handles, call, None, |job, value| {
            let done = done.take().expect("a job's write is queued once");
            job.write_then(change, &value, move |changed| {
                let answer = |changed| match change {
                    Change::Set => Empty {}.encode(),
                    _ => JobsChanged { changed }.encode(),
                };
                done(changed.map(answer).map_err(Failure::from));
            });
            Ok(())
        })
    });
    if let (Err(failure), Some(done)) = (queued, done) {
        done(Err(failure));
    }
}

fn run_now(handles: &Handles, body: &[u8], done: impl FnOnce(Answered) + Send + 'static) {
    match Handle::decode(body).and_then(|asked| handles.opened(asked.handle)) {
        Ok(Opened { queue, kind: Kind::Schedule | Kind::Alert }) => {
            run_now_then(&queue, move |ran| done(ran.map(|()| Empty {}.encode()).map_err(Failure::from)));
        }
        Ok(_) => done(Err(Failure::invalid(
            "a run now is a schedule's or an alert's; a queue's job runs now with an update of delay 0",
        ))),
        Err(failure) => done(Err(failure)),
    }
}

fn cancel_then(handles: &Handles, body: &[u8], done: impl FnOnce(Answered) + Send + 'static) {
    let asked = JobsId::decode(body).and_then(|id| Ok((handles.opened(id.handle)?.queue, which_of(&id)?)));
    match asked {
        Ok((queue, which)) => queue.cancel_then(which, move |found| done(changed_of(found))),
        Err(failure) => done(Err(failure)),
    }
}

/// Answers a call made inside a database's transaction, on its stream: a
/// queue kept in the database's file adds, changes and reads its jobs in the
/// transaction.
#[cfg(feature = "sql")]
pub(crate) fn call_in(handles: &Handles, tx: &Transaction<'_>, called: u16, body: &[u8], max_body: usize) -> Answered {
    match called {
        method::JOBS_ADD | method::JOBS_SET | method::JOBS_UPDATE | method::JOBS_UPSERT => {
            let changed = write_op(
                handles,
                tx,
                &JobsOp { method: u64::from(called), call: Some(JobsCall::decode(body)?), id: None },
            )?;
            Ok(if called == method::JOBS_SET { Empty {}.encode() } else { JobsChanged { changed }.encode() })
        }
        method::JOBS_GATHER => {
            let (call, gather) = gather_of(JobsGather::decode(body)?)?;
            Ok(gathered_of(on_job(handles, call, Some(tx), |job, value| job.gather(&value, gather))?).encode())
        }
        method::JOBS_CANCEL => {
            let id = JobsId::decode(body)?;
            let changed = handles.opened(id.handle)?.queue.cancel_in(&which_of(&id)?, Some(tx))?;
            Ok(JobsChanged { changed }.encode())
        }
        method::JOBS_ANSWER => {
            let asked = JobsAnswerTo::decode(body)?;
            let (queue, answer) = (handles.queue(asked.handle)?, given_answer(asked.answer)?);
            let changed = queue.answer_in((&asked.id, &asked.name), answer, Some(tx))?;
            Ok(JobsChanged { changed }.encode())
        }
        method::JOBS_SETTLE => {
            let asked = JobsSettle::decode(body)?;
            let queue = handles.queue(asked.handle)?;
            let changed = queue.settle_in(&asked.id, told_of(asked.done, asked.result)?, Some(tx))?;
            Ok(JobsChanged { changed }.encode())
        }
        method::JOBS_GET => {
            let id = by_id(JobsId::decode(body)?, "a get")?;
            let job = handles.opened(id.handle)?.queue.in_tx(tx).get(&id.id)?;
            within(job.map_or_else(JobsJob::default, job_of).encode(), max_body)
        }
        other => Err(Failure::invalid(format!("method {other:#06x} is not a queue's call inside a transaction"))),
    }
}

/// Queues a gather and returns; `done` gets what it did on the thread that
/// commits it.
fn gather_then(handles: &Handles, body: &[u8], done: impl FnOnce(Answered) + Send + 'static) {
    let mut done = Some(done);
    let queued = JobsGather::decode(body).and_then(gather_of).and_then(|(call, gather)| {
        on_job(handles, call, None, |job, value| {
            let done = done.take().expect("a gather is queued once");
            job.gathering(&value, gather).submit(move |gathered| {
                done(gathered.map(|gathered| gathered_of(gathered).encode()).map_err(Failure::from));
            });
            Ok(())
        })
    });
    if let (Err(failure), Some(done)) = (queued, done) {
        done(Err(failure));
    }
}

/// Queues an answer given to a job and returns; `done` gets whether it is the
/// one the job gets, on the thread that commits it.
fn answer_then(handles: &Handles, body: &[u8], done: impl FnOnce(Answered) + Send + 'static) {
    let asked = JobsAnswerTo::decode(body).and_then(|asked| Ok((handles.queue(asked.handle)?, asked)));
    match asked {
        Ok((queue, asked)) => {
            let answer = json_text(&asked.answer, "an answer").and_then(|answer| answer_json(&answer));
            queue.answer_then((asked.id, asked.name), answer, move |taken| done(changed_of(taken)));
        }
        Err(failure) => done(Err(failure)),
    }
}

/// Queues what a person says of an unknown job and returns; `done` gets
/// whether the job was unknown.
fn settle_then(handles: &Handles, body: &[u8], done: impl FnOnce(Answered) + Send + 'static) {
    let asked = JobsSettle::decode(body).and_then(|asked| {
        let queue = handles.queue(asked.handle)?;
        Ok((queue, asked.id, told_of(asked.done, asked.result)?))
    });
    match asked {
        Ok((queue, id, told)) => queue.settle_then(id, told, move |settled| done(changed_of(settled))),
        Err(failure) => done(Err(failure)),
    }
}

fn changed_of(changed: crate::Result<bool>) -> Answered {
    changed.map(|changed| JobsChanged { changed }.encode()).map_err(Failure::from)
}

/// What a message says of an unknown job.
fn told_of(done: bool, result: Option<String>) -> Result<Told, Failure> {
    match (done, result) {
        (true, result) => Ok(Told::Done(Some(given_result(result.unwrap_or_else(|| "null".to_owned()))?))),
        (false, None) => Ok(Told::NotDone),
        (false, Some(_)) => Err(Failure::invalid("a job that is not done has no result")),
    }
}

/// A result's JSON, checked and kept as it came.
fn given_result(result: String) -> Result<Vec<u8>, Failure> {
    Ok(json_text(&result, "a result").and_then(|result| answer_json(&result))?)
}

#[cfg(feature = "sql")]
fn given_answer(answer: String) -> Result<Vec<u8>, Failure> {
    Ok(json_text(&answer, "an answer").and_then(|answer| answer_json(&answer))?)
}

fn json_text(text: &str, what: &str) -> crate::Result<Raw> {
    RawValue::from_string(text.to_owned()).map_err(|error| Error::invalid(format!("{what} that is not JSON: {error}")))
}

/// What a held job's run that comes to a wait finds.
fn await_answer(handles: &Handles, asked: &JobsAwait, max_body: usize) -> Answered {
    let (lease, queue) = handles.held(asked.run)?;
    let named = |error: Error| queue.fail(lease.key.as_deref(), error.within(format!("answer {:?}", asked.name)));
    let found = match awaited(&queue.jobs, &lease, &asked.name).map_err(named)? {
        Awaited::NotYet => JobsAwaited::default(),
        Awaited::Over => JobsAwaited { over: true, ..JobsAwaited::default() },
        Awaited::Came(answer) => {
            let answer = String::from_utf8(answer)
                .map_err(|_| named(Error::new(ErrorKind::Corrupt, "a kept answer that is not UTF-8")))?;
            JobsAwaited { found: true, answer: Some(answer), over: false }
        }
    };
    within(found.encode(), max_body)
}

/// A page of a queue's or a schedule's runs within the body agreed, as `list`
/// halves one past it.
fn runs(handles: &Handles, asked: JobsRuns, max_body: usize) -> Answered {
    let queue = handles.opened(asked.handle)?.queue;
    let mut filter = asked.id.map_or_else(RunFilter::default, RunFilter::id);
    if let Some(after) = asked.after {
        filter = filter.after(after);
    }
    let mut limit = asked.limit.map_or(100, |limit| usize::try_from(limit).unwrap_or(usize::MAX));
    loop {
        let page = queue.runs(&filter.clone().limit(limit))?;
        let shown = page.items.len();
        let encoded =
            JobsRunsPage { runs: page.items.into_iter().map(past_run_of).collect(), next: page.next }.encode();
        if encoded.len() <= max_body || shown <= 1 {
            return within(encoded, max_body);
        }
        limit = shown / 2;
    }
}

fn past_run_of(run: PastRun) -> JobsPastRun {
    JobsPastRun {
        id: run.id,
        at: unix_millis(run.at),
        attempt: u64::from(run.attempt),
        started_at: unix_millis(run.started_at),
        ended_at: run.ended_at.map(unix_millis),
        outcome: run.outcome.as_str().to_owned(),
        error: run.error,
        result: run.result.map(|result| result.to_string()),
    }
}

/// A gather's call and how it gathers, as its message gives them.
fn gather_of(asked: JobsGather) -> Result<(JobsCall, Gather), Failure> {
    let call = asked.call.ok_or_else(|| Failure::invalid("a gather takes its call: the id and the list"))?;
    let gather = Gather::settle(span(asked.settle));
    Ok((call, asked.max.map_or(gather, |max| gather.max(span(max)))))
}

fn gathered_of(gathered: Gathered) -> JobsGathered {
    JobsGathered { added: gathered.added, count: gathered.count, at: unix_millis(gathered.at) }
}

/// A job's add that a database's batch carries, for a queue kept in its
/// file: it commits with the batch's rows, or not at all.
#[cfg(feature = "sql")]
pub(crate) fn lend(handles: &Handles, body: &[u8]) -> Result<crate::sql::Write, Failure> {
    on_job(handles, JobsCall::decode(body)?, None, |job, value| Ok(job.adding(&value)))
}

/// A transaction's writes in one transaction of jobs.db, all of them or
/// none; one that fails names its place in `what`.
fn tx(store: &Store, handles: &Handles, asked: &JobsTx) -> Answered {
    let outcomes = store.tx(|tx| -> Result<Vec<JobsChanged>, Failure> {
        let mut outcomes = Vec::with_capacity(asked.writes.len());
        for (index, op) in asked.writes.iter().enumerate() {
            let changed = write_op(handles, tx.transaction(), op);
            outcomes
                .push(JobsChanged { changed: changed.map_err(|failure| failure.naming("write", index.to_string()))? });
        }
        Ok(outcomes)
    })?;
    Ok(JobsTxResults { outcomes }.encode())
}

/// One write of a transaction, and whether it changed anything.
fn write_op(handles: &Handles, tx: &Transaction<'_>, op: &JobsOp) -> Result<bool, Failure> {
    let called = u16::try_from(op.method).map_err(|_| Failure::invalid(format!("method {:#06x}", op.method)))?;
    match (called, &op.call, &op.id) {
        (method::JOBS_ADD, Some(call), _) => on_job(handles, call.clone(), Some(tx), |job, value| job.add(&value)),
        (method::JOBS_SET, Some(call), _) => {
            on_job(handles, call.clone(), Some(tx), |job, value| job.set(&value)).map(|()| true)
        }
        (method::JOBS_UPDATE, Some(call), _) => {
            on_job(handles, call.clone(), Some(tx), |job, value| job.update(&value))
        }
        (method::JOBS_UPSERT, Some(call), _) => {
            on_job(handles, call.clone(), Some(tx), |job, value| job.upsert(&value))
        }
        (method::JOBS_CANCEL, _, Some(id)) => {
            Ok(handles.opened(id.handle)?.queue.cancel_in(&which_of(id)?, Some(tx))?)
        }
        _ => Err(Failure::invalid(format!(
            "method {called:#06x} is not a write of a transaction, or lacks what it takes"
        ))),
    }
}

/// The job a cancel names: by its id, or, for a job without one, by the row
/// a page gave.
fn which_of(asked: &JobsId) -> Result<Which, Failure> {
    match (&asked.row, asked.id.is_empty()) {
        (None, _) => Ok(Which::Id(asked.id.clone())),
        (Some(row), true) => Ok(Which::Row(Row::parse(row)?)),
        (Some(_), false) => Err(Failure::invalid("a cancel names a job by its id or by its row, not both")),
    }
}

/// A call that takes a job by its id alone: a row names a job to a cancel.
fn by_id(asked: JobsId, call: &str) -> Result<JobsId, Failure> {
    match asked.row {
        None => Ok(asked),
        Some(_) => Err(Failure::invalid(format!("{call} takes a job by its id; a row names one to a cancel alone"))),
    }
}

/// A queue the store holds, for a connection that only reads: the options it
/// asks are the writers' to choose, and left to them.
fn queue_as_it_is(store: &Store, lent: Lent<'_>, open: &JobsQueueOpen) -> Result<Queue<Raw>, Failure> {
    let home = match open.database {
        Some(database) => Home::Shared(lent(database)?),
        None => Home::Store(store.clone()),
    };
    Ok(Queue::<Raw>::open_as_it_is(&home, &open.name)?)
}

fn open_queue(store: &Store, handles: &Handles, lent: Lent<'_>, open: JobsQueueOpen) -> Result<Queue<Raw>, Failure> {
    let mut builder = match open.database {
        Some(database) => QueueBuilder::<Raw>::in_file(lent(database)?, &open.name),
        None => store.queue::<Raw>(&open.name),
    };
    if let Some(attempts) = open.attempts {
        builder = builder.attempts(small(attempts, "attempts")?);
    }
    if let Some(backoff) = open.backoff {
        builder = builder.backoff(span(backoff.initial), span(backoff.max));
    }
    if let Some(timeout) = open.timeout {
        builder = builder.timeout(span(timeout));
    }
    if let Some(concurrency) = open.concurrency {
        let mut bound = match concurrency.total {
            Some(total) => Concurrency::total(small(total, "a concurrency")?),
            None => Concurrency::default(),
        };
        if let Some(group) = concurrency.group {
            bound = bound.group(small(group, "a group's concurrency")?);
        }
        builder = builder.concurrency(bound);
    }
    if let Some(rate) = open.rate {
        builder = builder.rate(small(rate.count, "a rate")?, span(rate.per));
    }
    if let Some(rate) = open.group_rate {
        builder = builder.group_rate(small(rate.count, "a group's rate")?, span(rate.per));
    }
    if let Some(dedupe) = dedupe_of(open.dedupe, open.dedupe_calendar.as_ref())? {
        builder = builder.dedupe(dedupe);
    }
    if let Some(keep) = open.keep {
        builder = builder.keep(span(keep));
    }
    if let Some(max_waiting) = open.max_waiting {
        builder = builder.max_waiting(max_waiting);
    }
    if let Some(quiet) = &open.quiet {
        builder = builder.quiet(quiet_of(quiet));
    }
    if let Some(failed_to) = open.failed_to {
        builder = builder.failed_to(&handles.queue(failed_to)?.retyped());
    }
    if let Some(span_of) = open.keep_done {
        builder = builder.keep_done(span(span_of));
    }
    if let Some(span_of) = open.keep_runs {
        builder = builder.keep_runs(span(span_of));
    }
    Ok(builder.open()?)
}

fn open_schedule(store: &Store, open: JobsScheduleOpen) -> Result<Queue<Raw>, Failure> {
    let mut builder = store.schedule(&open.name);
    builder = match repeat_of((open.every, open.cron, open.time_zone), "a schedule repeats")? {
        Repeats::Every(span) => builder.every(span),
        Repeats::Cron(cron, zone) => builder.cron(&cron, &zone),
    };
    if let Some(attempts) = open.attempts {
        builder = builder.attempts(small(attempts, "attempts")?);
    }
    if let Some(backoff) = open.backoff {
        builder = builder.backoff(span(backoff.initial), span(backoff.max));
    }
    if let Some(timeout) = open.timeout {
        builder = builder.timeout(span(timeout));
    }
    if let Some(span_of) = open.keep_runs {
        builder = builder.keep_runs(span(span_of));
    }
    Ok(builder.open()?.queue().retyped())
}

fn open_alert(store: &Store, handles: &Handles, open: JobsAlertOpen) -> Result<Queue<Raw>, Failure> {
    let mut builder = store.alert(&open.name).notify(&handles.opened(open.notify)?.queue.retyped());
    builder = match repeat_of((open.every, open.cron, open.time_zone), "an alert is checked")? {
        Repeats::Every(span) => builder.every(span),
        Repeats::Cron(cron, zone) => builder.cron(&cron, &zone),
    };
    if let Some(lasting) = open.r#for {
        builder = builder.held_for(span(lasting));
    }
    if let Some(attempts) = open.attempts {
        builder = builder.attempts(small(attempts, "attempts")?);
    }
    if let Some(backoff) = open.backoff {
        builder = builder.backoff(span(backoff.initial), span(backoff.max));
    }
    if let Some(timeout) = open.timeout {
        builder = builder.timeout(span(timeout));
    }
    Ok(builder.open()?.queue().retyped())
}

/// Where an alert stands.
fn alert(handles: &Handles, handle: u64) -> Answered {
    let opened = handles.opened(handle)?;
    if opened.kind != Kind::Alert {
        return Err(Failure::invalid(format!("handle {handle} names no alert this connection opened")));
    }
    let Some(status) = status_of(&opened.queue)? else {
        return Ok(JobsAlert::default().encode());
    };
    Ok(JobsAlert {
        found: true,
        state: status.state.as_str().to_owned(),
        since: status.since.map(unix_millis),
        checked_at: status.checked_at.map(unix_millis),
        next: Some(unix_millis(status.next)),
        error: status.error,
    }
    .encode())
}

/// When a schedule runs or an alert is checked.
enum Repeats {
    Every(Duration),
    /// A cron, and the time zone it reads, empty when none was given.
    Cron(String, String),
}

fn repeat_of(
    (every, cron, zone): (Option<u64>, Option<String>, Option<String>),
    what: &str,
) -> Result<Repeats, Failure> {
    match (every, cron, zone) {
        (Some(every), None, None) => Ok(Repeats::Every(span(every))),
        (None, Some(cron), zone) => Ok(Repeats::Cron(cron, zone.unwrap_or_default())),
        (None, None, _) => Err(Failure::invalid(format!("{what} by every or by cron"))),
        _ => Err(Failure::invalid(format!("{what} by every or by cron, not both; a time zone is a cron's"))),
    }
}

/// Runs an add, a set or an update on the job a call names, in `tx` when
/// there is one.
fn on_job<T>(
    handles: &Handles,
    call: JobsCall,
    tx: Option<&Transaction<'_>>,
    write: impl FnOnce(JobCall<'_, Raw>, Raw) -> crate::Result<T>,
) -> Result<T, Failure> {
    let opened = handles.opened(call.handle)?;
    if opened.kind != Kind::Queue {
        let kept = "the one job of a schedule or an alert is its repeat, which no call adds, sets or updates";
        return Err(Failure::invalid(kept));
    }
    let value = RawValue::from_string(call.value)
        .map_err(|error| Failure::invalid(format!("a value that is not JSON: {error}")))?;
    let mut job = JobCall::new(&opened.queue, tx);
    if let Some(id) = &call.id {
        job = job.id(id);
    }
    if let Some(at) = call.at {
        job = job.at(from_unix_millis(at));
    }
    if let Some(delay) = call.delay {
        job = job.delay(span(delay));
    }
    if let Some(group) = &call.group {
        job = job.group(group);
    }
    job = match (call.every, &call.cron, &call.time_zone) {
        (None, None, None) => job,
        (Some(every), None, None) => job.every(span(every)),
        (None, Some(cron), zone) => job.cron(cron, zone.as_deref().unwrap_or_default()),
        _ => return Err(Failure::invalid("a repeat by every or by cron, not both; a time zone is a cron's")),
    };
    if let Some(dedupe) = dedupe_of(call.dedupe, call.dedupe_calendar.as_ref())? {
        job = job.dedupe(dedupe);
    }
    if let Some(keep) = call.keep {
        job = job.keep(span(keep));
    }
    if let Some(ttl) = call.ttl {
        job = job.ttl(span(ttl));
    }
    if let Some(expires_at) = call.expires_at {
        job = job.expires_at(from_unix_millis(expires_at));
    }
    job = match (&call.quiet, call.no_quiet) {
        (None, false) => job,
        (Some(quiet), false) => job.quiet(quiet_of(quiet)),
        (None, true) => job.quiet(Quiet::none()),
        (Some(_), true) => return Err(Failure::invalid("a job's quiet hours or none, not both")),
    };
    Ok(write(job, value)?)
}

fn quiet_of(quiet: &JobsQuiet) -> Quiet {
    Quiet::hours(&quiet.from, &quiet.to, &quiet.time_zone)
}

/// A dedupe as a message gives it: a span, or a calendar in its place.
fn dedupe_of(span_of: Option<u64>, calendar: Option<&JobsCalendar>) -> Result<Option<Dedupe>, Failure> {
    match (span_of, calendar) {
        (None, None) => Ok(None),
        (Some(dedupe), None) => Ok(Some(Dedupe::from(span(dedupe)))),
        (None, Some(asked)) => {
            let (unit, zone) = Calendar::asked(Some(&asked.calendar), Some(&asked.time_zone))?
                .ok_or_else(|| Failure::invalid("a dedupe's calendar takes its unit and its time zone"))?;
            Ok(Some(Dedupe::calendar(unit, zone)))
        }
        (Some(_), Some(_)) => Err(Failure::invalid("a dedupe by a span or by a calendar, not both")),
    }
}

/// A page of jobs within the body agreed: a page past it is read again with
/// half its jobs. A walk's page has a job whose value no longer reads as its
/// failure in its place; any other fails on it.
fn list(handles: &Handles, list: JobsList, max_body: usize) -> Answered {
    let queue = handles.opened(list.handle)?.queue;
    let mut filter = Filter::prefix(list.prefix.unwrap_or_default());
    if let Some(state) = &list.state {
        filter = filter.state(State::listed(state)?);
    }
    if let Some(after) = list.after {
        filter = filter.after(after);
    }
    let mut limit = list.limit.map_or(100, |limit| usize::try_from(limit).unwrap_or(usize::MAX));
    loop {
        let page = queue.read_page(&filter.clone().limit(limit))?;
        let shown = page.jobs.len();
        let jobs = page.jobs.into_iter().map(|job| match job {
            Ok(job) => Ok(job_of(job)),
            Err(error) if list.walk => Ok(JobsJob { failure: Some(Failure::from(error)), ..JobsJob::default() }),
            Err(error) => Err(error),
        });
        let encoded = JobsPage { jobs: jobs.collect::<crate::Result<_>>()?, next: page.next }.encode();
        if encoded.len() <= max_body || shown <= 1 {
            return within(encoded, max_body);
        }
        limit = shown / 2;
    }
}

/// The answer a held job's run kept under a step's name.
fn step(handles: &Handles, step: JobsStep, max_body: usize) -> Answered {
    let (lease, queue) = handles.held(step.run)?;
    let named = |error: Error| queue.fail(lease.key.as_deref(), error.within(format!("step {:?}", step.name)));
    let answer = kept(&queue.jobs, &lease, &step.name).map_err(named)?;
    let answer = answer
        .map(String::from_utf8)
        .transpose()
        .map_err(|_| named(Error::new(ErrorKind::Corrupt, "a kept answer that is not UTF-8")))?;
    within(JobsKept { found: answer.is_some(), answer }.encode(), max_body)
}

/// Keeps a step's answer for a held job's run, while its attempt holds the job.
fn keep(handles: &Handles, step: JobsStep) -> Answered {
    let (lease, queue) = handles.held(step.run)?;
    let answer = step.answer.ok_or_else(|| Failure::invalid("a keep without its answer"))?;
    serde_json::from_str::<&RawValue>(&answer)
        .map_err(|error| Failure::invalid(format!("a step's answer that is not JSON: {error}")))?;
    keep_encoded(&queue.jobs, &lease, &step.name, answer.into_bytes())
        .map_err(|error| queue.fail(lease.key.as_deref(), error.within(format!("step {:?}", step.name))))?;
    Ok(Empty {}.encode())
}

fn job_of(job: Job<Raw>) -> JobsJob {
    JobsJob {
        found: true,
        id: job.id,
        value: Some(text_of(job.value)),
        state: job.state.as_str().to_owned(),
        at: Some(unix_millis(job.at)),
        attempt: u64::from(job.attempt),
        ahead: u64::from(job.ahead),
        ahead_at_least: job.ahead_at_least,
        progress: job.progress.map(|progress| progress.to_string()),
        error: job.error,
        group: job.group,
        repeat: job.repeat,
        started_at: job.last_run.map(|run| unix_millis(run.started_at)),
        ended_at: job.last_run.map(|run| unix_millis(run.ended_at)),
        row: job.row.map(|row| row.to_string()),
        failure: None,
        expires_at: job.expires_at.map(unix_millis),
        result: job.result.map(|result| result.to_string()),
        waits_for: job.waits_for,
        success_started_at: job.last_success.map(|run| unix_millis(run.started_at)),
        success_ended_at: job.last_success.map(|run| unix_millis(run.ended_at)),
    }
}

/// A client's worker: the loop on the server, and the stream that hands its
/// jobs to the client.
pub(crate) struct Work {
    number: u32,
    works: Weak<Works>,
    remote: Remote,
    stream: Arc<Stream>,
    /// The client's DATA bytes let go of since they were last granted back.
    released: Mutex<u64>,
}

/// Starts the worker a `jobs.work` asks for. Its stream sends nothing until
/// [`Work::begin`], once the stream's `RESPONSE` went out.
pub(crate) fn work(handles: &Handles, number: u32, body: &[u8], link: Link) -> Result<Arc<Work>, Failure> {
    let asked = JobsWork::decode(body)?;
    let queue = handles.opened(asked.handle)?.queue;
    let local = match asked.concurrency {
        None => u64::from(queue.state.policy.local()).min(MAX_HANDLERS),
        Some(0) => return Err(Failure::invalid("a worker of no handlers")),
        Some(handlers) if handlers > MAX_HANDLERS => {
            return Err(Failure::invalid(format!("a worker of {handlers} handlers, past {MAX_HANDLERS}")));
        }
        Some(handlers) => handlers,
    };
    let local = usize::try_from(local).unwrap_or(1);
    let doubt = match asked.check.as_deref() {
        None => Doubt::RunAgain,
        Some("ask") => Doubt::Ask,
        Some("unknown") => Doubt::Unknown,
        Some(other) => return Err(Failure::invalid(format!("a worker's check of {other:?}, not ask or unknown"))),
    };
    let answers = Answers::default();
    let stream = Arc::new_cyclic(|me| Stream {
        me: me.clone(),
        queue: queue.clone(),
        answers: answers.clone(),
        runs: Arc::clone(&handles.runs),
        local,
        state: Mutex::new(StreamState { credit: link.credit, ..StreamState::default() }),
        link,
    });
    let works = Arc::downgrade(&handles.works);
    let remote = start_remote(
        &queue.jobs,
        &queue.state,
        RemoteWork {
            local,
            until_idle: asked.until_idle,
            doubt,
            answers,
            hand: Arc::clone(&stream) as Arc<dyn Hand>,
            ended: on_loop_end(Arc::downgrade(&stream), Weak::clone(&works), number),
        },
    )?;
    let work = Arc::new(Work { number, works, remote, stream, released: Mutex::new(0) });
    handles.lock_works().insert(number, Arc::clone(&work));
    Ok(work)
}

/// What hears a worker's loop end by itself, once nothing was due or the
/// store closed: the stream ends then, unless the session ended it first, or
/// at its begin when it had not begun.
fn on_loop_end(stream: Weak<Stream>, works: Weak<Works>, number: u32) -> Ended {
    Box::new(move |ran| {
        let Some(ran) = stream.upgrade().and_then(|stream| stream.loop_ended(ran)) else {
            return;
        };
        let taken = works.upgrade().and_then(|works| locked(&works).remove(&number));
        if let Some(work) = taken {
            work.finish(ran);
        }
    })
}

impl Work {
    /// Lets the stream send what its worker hands it: its `RESPONSE` went out.
    /// A worker whose loop ended before, nothing being due, ends here.
    pub(crate) fn begin(&self) {
        let Some(ran) = self.stream.begin() else {
            return;
        };
        let taken = self.works.upgrade().and_then(|works| locked(&works).remove(&self.number));
        if let Some(work) = taken {
            work.finish(ran);
        }
    }

    /// Ends a worker whose loop ended by itself, already out of use, and its
    /// stream: `{}` once nothing was due, an error when the store closed or
    /// the loop failed.
    fn finish(&self, ran: crate::Result<usize>) {
        self.end();
        let last = match ran {
            Ok(_) if self.stream.queue.jobs.closed() => {
                Err(Failure::from(Error::closed(self.stream.queue.state.describe())))
            }
            Ok(_) => Ok(Empty {}.encode()),
            Err(error) => Err(Failure::from(error)),
        };
        (self.stream.link.finish)(last);
    }

    /// The client's item: an answer for a job it holds, a progress, or a stop.
    pub(crate) fn item(&self, body: &[u8]) -> Result<(), Failure> {
        let answer = JobsAnswer::decode(body)?;
        match answer.how.as_str() {
            "stop" => self.halt(),
            "progress" => self.stream.progress(answer.run, answer.progress)?,
            "not-done" => self.stream.not_done(answer.run),
            _ => {
                let run = answer.run;
                let how = how_of(answer, self.stream.queue.state.kind, self.stream.queue.jobs.now())?;
                self.stream.answer(run, how);
            }
        }
        Ok(())
    }

    /// Credit the client granted the stream for the server's DATA.
    pub(crate) fn grant(&self, credit: u32) {
        self.stream.lock().credit += u64::from(credit);
        self.stream.flush();
    }

    /// Takes no job more: the client asked to stop, or the server is closing.
    /// The jobs the client holds are still its to answer.
    pub(crate) fn halt(&self) {
        self.stream.lock().halted = true;
        self.remote.halt();
    }

    /// Ends the worker: the jobs the client holds unanswered fail their
    /// attempt, as a worker's that died, those never sent go back uncounted,
    /// and the loop writes what was answered. It waits for the loop, so it
    /// runs off the connection's own thread.
    pub(crate) fn end(&self) {
        for lease in self.stream.end() {
            let cause = "the client's worker ended with the job in hand".to_owned();
            self.stream.answers.answer(lease, Some(How::unanswered(cause)));
        }
        self.remote.stop();
    }

    /// Counts the bytes of the client's DATA let go of, and says what to grant
    /// back once half the stream's window has gone.
    pub(crate) fn release(&self, bytes: u64, window: u64) -> Option<u32> {
        let mut released = self.released.lock().unwrap_or_else(PoisonError::into_inner);
        *released += bytes;
        if *released < window / 2 {
            return None;
        }
        Some(u32::try_from(std::mem::take(&mut *released)).unwrap_or(u32::MAX))
    }
}

/// How a client's answer settles its job; a time given as a delay counts from
/// `now`, the server's clock. A time no job may have is refused, and settles
/// nothing, and so is a done of an alert that does not say whether its
/// condition holds.
fn how_of(answer: JobsAnswer, kind: Kind, now: i64) -> Result<How, Failure> {
    let at = match (answer.at, answer.delay) {
        (Some(_), Some(_)) => return Err(Failure::invalid("an answer's time given twice: at or delay, not both")),
        (at, None) => at,
        (None, Some(delay)) => Some(now.saturating_add(i64::try_from(delay).unwrap_or(i64::MAX))),
    };
    let how = match answer.how.as_str() {
        "done" => match (kind, answer.holds) {
            (Kind::Alert, Some(holds)) => How::Checked { holds },
            (Kind::Alert, None) => {
                return Err(Failure::invalid("an alert's check answers holds, whether its condition holds"));
            }
            (_, None) => How::Done { result: answer.result.map(given_result).transpose()? },
            (_, Some(_)) => return Err(Failure::invalid("holds is the answer of an alert's check alone")),
        },
        "retry" => How::Retry {
            at,
            cause: answer.error.unwrap_or_else(|| "its handler asked for a retry".to_owned()),
            ended: if answer.unanswered { RunEnded::Unanswered } else { RunEnded::Answered },
        },
        "snooze" => How::Snooze { at: at.ok_or_else(|| Failure::invalid("a snooze without its time"))? },
        "fail" => How::Fail { cause: answer.error.unwrap_or_else(|| "its handler failed it".to_owned()) },
        "wait" => How::Wait(Waiting {
            name: answer.name.ok_or_else(|| Failure::invalid("a wait without the name of its answer"))?,
            timeout: answer.timeout.map(|timeout| i64::try_from(timeout).unwrap_or(i64::MAX)),
        }),
        "unknown" => How::Unknown { cause: answer.error },
        "back" => How::GiveBack,
        other => {
            let known = "done, retry, snooze, fail, wait, not-done, unknown, back, progress or stop";
            return Err(Failure::invalid(format!("an answer of {other:?}, not {known}")));
        }
    };
    match how.outside_years() {
        Some(at) => Err(Failure::invalid(format!("an answer's time outside the years 1 to 9999, {at} in unix ms"))),
        None => Ok(how),
    }
}

/// A work stream's side of its worker: the jobs the loop hands it go out in
/// the order handed, no more unanswered at once than the client's handlers,
/// within the credit the client granted.
struct Stream {
    me: Weak<Stream>,
    queue: Queue<Raw>,
    answers: Answers,
    link: Link,
    runs: Arc<AtomicU64>,
    /// The client's handlers.
    local: usize,
    state: Mutex<StreamState>,
}

#[derive(Default)]
struct StreamState {
    /// The DATA bytes the client still takes.
    credit: u64,
    /// The jobs it holds by run, sent or waiting to be.
    held: HashMap<u64, Holding>,
    /// Held jobs in the order handed, waiting for a handler and credit.
    waiting: VecDeque<(u64, Vec<u8>)>,
    /// Notices of cancels, which go before the jobs waiting.
    notices: VecDeque<Vec<u8>>,
    /// Jobs sent and not yet answered.
    out: usize,
    /// Its `RESPONSE` went out, and DATA may follow.
    begun: bool,
    /// It sends no job more.
    halted: bool,
    /// It sends nothing more: its last frame comes.
    ended: bool,
    /// How the worker's loop ended, when it ended by itself before the stream
    /// began.
    ran: Option<crate::Result<usize>>,
}

struct Holding {
    lease: Arc<Lease>,
    sent: bool,
}

impl Hand for Stream {
    fn hand(&self, lease: Arc<Lease>) -> Result<(), Option<How>> {
        if lease.cancelled() {
            return Err(None);
        }
        if self.lock().halted {
            return Err(Some(How::GiveBack));
        }
        let (run, body) = self.held_job(&lease).map_err(Some)?;
        {
            let mut state = self.lock();
            if state.halted {
                return Err(Some(How::GiveBack));
            }
            state.held.insert(run, Holding { lease: Arc::clone(&lease), sent: false });
            state.waiting.push_back((run, body));
        }
        let me = self.me.clone();
        lease.when_cancelled(Box::new(move || {
            if let Some(stream) = me.upgrade() {
                stream.cancelled(run);
            }
        }));
        self.flush();
        Ok(())
    }

    fn close(&self) -> Vec<Arc<Lease>> {
        let mut state = self.lock();
        state.halted = true;
        let unsent: Vec<u64> = state.held.iter().filter(|(_, holding)| !holding.sent).map(|(run, _)| *run).collect();
        state.waiting.clear();
        unsent.into_iter().filter_map(|run| state.held.remove(&run)).map(|holding| holding.lease).collect()
    }
}

impl Stream {
    /// Lets the stream send: its `RESPONSE` went out. A loop that ended
    /// before gives how it ended.
    fn begin(&self) -> Option<crate::Result<usize>> {
        let ran = {
            let mut state = self.lock();
            state.begun = true;
            state.ran.take()
        };
        if ran.is_none() {
            self.flush();
        }
        ran
    }

    /// Hears that the worker's loop ended by itself, and gives that back when
    /// the stream has begun; one not yet begun keeps it for its begin.
    fn loop_ended(&self, ran: crate::Result<usize>) -> Option<crate::Result<usize>> {
        let mut state = self.lock();
        if state.begun {
            return Some(ran);
        }
        state.ran = Some(ran);
        None
    }

    /// The held job a lease goes out as, and its run; a value that cannot be
    /// read or sent says how to settle the job instead.
    fn held_job(&self, lease: &Lease) -> Result<(u64, Vec<u8>), How> {
        let value = match read_value::<Raw>(&self.queue.jobs, lease) {
            Ok(value) => value,
            Err(error) if error.kind() == ErrorKind::Invalid => return Err(How::Fail { cause: error.to_string() }),
            Err(error) => return Err(How::unstarted(error.to_string())),
        };
        let run = self.runs.fetch_add(1, Ordering::Relaxed) + 1;
        let held = JobsHeld {
            run,
            id: lease.key.clone(),
            value: Some(text_of(value)),
            at: lease.at,
            attempt: u64::try_from(lease.attempt).unwrap_or(0),
            group: lease.group.clone(),
            cancelled: false,
            last_attempt: lease.last_attempt(),
            ask: lease.asks(),
            spent: lease.spent(),
        };
        let body = held.encode();
        if body.len() > self.link.max_body {
            // another worker, whose client takes larger bodies, may run it
            let cause = format!("a job of {} bytes, past the {} its client takes", body.len(), self.link.max_body);
            return Err(How::unstarted(cause));
        }
        Ok((run, body))
    }

    /// Sends what waits while the client's credit takes it: the notices
    /// first, then the jobs in order while a handler is free. A job sent is
    /// the client's to answer; one a cancel took first goes nowhere.
    fn flush(&self) {
        let mut taken = Vec::new();
        let mut began = false;
        let mut state = self.lock();
        let now = self.queue.jobs.now();
        while state.begun && !state.ended {
            if let Some(size) = state.notices.front().map(|notice| notice.len() as u64) {
                if size > state.credit {
                    break;
                }
                state.credit -= size;
                if let Some(notice) = state.notices.pop_front() {
                    (self.link.send)(notice);
                }
                continue;
            }
            if state.halted || state.out >= self.local {
                break;
            }
            let Some((run, size)) = state.waiting.front().map(|(run, body)| (*run, body.len() as u64)) else {
                break;
            };
            let Some(holding) = state.held.get(&run) else {
                state.waiting.pop_front();
                continue;
            };
            if size > state.credit {
                break;
            }
            if !holding.lease.begin(now) {
                taken.extend(state.held.remove(&run).map(|holding| holding.lease));
                state.waiting.pop_front();
                continue;
            }
            if let Some((_, body)) = state.waiting.pop_front() {
                state.credit -= size;
                state.out += 1;
                if let Some(holding) = state.held.get_mut(&run) {
                    holding.sent = true;
                }
                (self.link.send)(body);
                began = true;
            }
        }
        drop(state);
        if began {
            self.queue.state.watchers.changed();
        }
        for lease in taken {
            self.answers.answer(lease, None);
        }
    }

    /// The client's answer for a job it was sent; one a cancel took first, or
    /// a run it never was sent, is dropped.
    fn answer(&self, run: u64, how: How) {
        let mut state = self.lock();
        let lease = match state.held.remove(&run) {
            Some(holding) if holding.sent => holding.lease,
            Some(unsent) => {
                state.held.insert(run, unsent);
                return;
            }
            None => return,
        };
        state.out -= 1;
        drop(state);
        self.answers.answer(lease, Some(how));
        self.flush();
    }

    /// The client's check found the last run of a job it was sent not done:
    /// with no attempt left the job fails, and else its handler runs now, the
    /// job still held.
    fn not_done(&self, run: u64) {
        let Some(lease) = self.held(run) else {
            return;
        };
        if lease.spent() {
            return self.answer(run, How::NotDone);
        }
        begins(&self.queue.jobs, &lease, self.queue.state.id);
    }

    /// What the handler of a job the client was sent reports of it; one that
    /// is not JSON, or past 4 KiB, fails the stream.
    fn progress(&self, run: u64, report: Option<String>) -> Result<(), Failure> {
        let report = report.ok_or_else(|| Failure::invalid("a progress without its report"))?;
        if report.len() > MAX_PROGRESS {
            let refused = format!("a progress of {} bytes, past {MAX_PROGRESS}", report.len());
            return Err(Failure::from(PROGRESS_BYTES.refuse(report.len() as u64, refused)));
        }
        let report = serde_json::from_str(&report)
            .map_err(|error| Failure::invalid(format!("a progress that is not JSON: {error}")))?;
        if let Some(holding) = self.lock().held.get(&run).filter(|holding| holding.sent) {
            holding.lease.set_progress(report);
        }
        self.queue.state.watchers.changed();
        Ok(())
    }

    /// Answers a job a cancel took for the client, and tells the client when it
    /// was sent the job, so that its handler stops: what the client says of it
    /// later settles nothing.
    fn cancelled(&self, run: u64) {
        let mut state = self.lock();
        let Some(holding) = state.held.remove(&run) else {
            return;
        };
        if holding.sent {
            state.out -= 1;
            state.notices.push_back(JobsHeld { run, cancelled: true, ..JobsHeld::default() }.encode());
        }
        drop(state);
        self.answers.answer(holding.lease, None);
        self.flush();
    }

    /// The job a run names, sent to the client and not yet answered.
    fn held(&self, run: u64) -> Option<Arc<Lease>> {
        self.lock().held.get(&run).filter(|holding| holding.sent).map(|holding| Arc::clone(&holding.lease))
    }

    /// Sends nothing more, and lets go of the jobs the client was sent and has
    /// not answered.
    fn end(&self) -> Vec<Arc<Lease>> {
        let mut state = self.lock();
        (state.halted, state.ended, state.out) = (true, true, 0);
        let sent: Vec<u64> = state.held.iter().filter(|(_, holding)| holding.sent).map(|(run, _)| *run).collect();
        sent.into_iter().filter_map(|run| state.held.remove(&run)).map(|holding| holding.lease).collect()
    }

    fn lock(&self) -> MutexGuard<'_, StreamState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Handles {
    fn open(&self, queue: Queue<Raw>, kind: Kind) -> Answered {
        Ok(Handle { handle: self.open.keep(Opened { queue, kind }) }.encode())
    }

    /// The queue a handle names, as this process holds it open now: a read
    /// connection's opened before the program's open takes that open's state.
    fn opened(&self, handle: u64) -> Result<Opened, Failure> {
        let opened = self.open.get(handle, || format!("handle {handle} names no queue this connection opened"))?;
        Ok(Opened { queue: opened.queue.as_open_now(), ..opened })
    }

    /// A queue alone, neither a schedule nor an alert.
    fn queue(&self, handle: u64) -> Result<Queue<Raw>, Failure> {
        match self.opened(handle)? {
            Opened { queue, kind: Kind::Queue } => Ok(queue),
            _ => Err(Failure::invalid(format!("handle {handle} names a schedule or an alert, not a queue"))),
        }
    }

    /// The job a run of this connection's workers holds, and its queue.
    fn held(&self, run: u64) -> Result<(Arc<Lease>, Queue<Raw>), Failure> {
        let works: Vec<Arc<Work>> = self.lock_works().values().cloned().collect();
        let found = works.iter().find_map(|work| work.stream.held(run).map(|lease| (lease, work.stream.queue.clone())));
        found.ok_or_else(|| {
            let ended = format!("run {run} holds no job: it was answered, a cancel took it, or its worker ended");
            Failure::from(Error::new(ErrorKind::Conflict, ended))
        })
    }

    /// The worker on a stream.
    pub(crate) fn work(&self, stream: u32) -> Option<Arc<Work>> {
        self.lock_works().get(&stream).cloned()
    }

    /// Takes the worker on a stream out of use, its stream's last frame to come.
    pub(crate) fn take_work(&self, stream: u32) -> Option<Arc<Work>> {
        self.lock_works().remove(&stream)
    }

    /// Takes every worker out of use: the connection ends.
    pub(crate) fn take_works(&self) -> Vec<Arc<Work>> {
        self.lock_works().drain().map(|(_, work)| work).collect()
    }

    /// Credit the client granted a stream for the server's DATA: a worker's or
    /// a watch's.
    pub(crate) fn grant(&self, stream: u32, credit: u32) {
        if let Some(work) = self.work(stream) {
            return work.grant(credit);
        }
        let watch = locked(&self.watches).get(&stream).cloned();
        if let Some(watch) = watch {
            watch.grant(credit);
        }
    }

    /// Takes the watch on a stream out of use, its stream's last frame to come.
    pub(crate) fn take_watch(&self, stream: u32) -> Option<Arc<Watching>> {
        locked(&self.watches).remove(&stream)
    }

    /// Takes every watch out of use: the connection ends, or the server closes.
    pub(crate) fn take_watches(&self) -> Vec<Arc<Watching>> {
        locked(&self.watches).drain().map(|(_, watch)| watch).collect()
    }

    /// Halts every worker: the server is closing.
    pub(crate) fn halt_works(&self) {
        let works: Vec<Arc<Work>> = self.lock_works().values().cloned().collect();
        for work in works {
            work.halt();
        }
    }

    fn lock_works(&self) -> MutexGuard<'_, HashMap<u32, Arc<Work>>> {
        locked(&self.works)
    }
}

fn locked<T>(by_stream: &Mutex<HashMap<u32, T>>) -> MutexGuard<'_, HashMap<u32, T>> {
    by_stream.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A client's watch of a job: the job as it is, then again each time it
/// changes, until it ends. Its reads run on the session's workers, one at a
/// time, and only the latest report waits when the client's credit is spent.
pub(crate) struct Watching {
    me: Weak<Watching>,
    number: u32,
    watches: Weak<Watches>,
    queue: Queue<Raw>,
    key: String,
    link: Link,
    /// The watcher's place among the queue's, given up when the watch ends.
    sub: Mutex<Option<Subscription>>,
    /// What the reads saw; one read runs at a time.
    seen: Mutex<Seen<Raw>>,
    state: Mutex<WatchState>,
}

#[derive(Default)]
struct WatchState {
    credit: u64,
    /// A read is queued or under way.
    reading: bool,
    /// A change came since the read under way began: another read follows.
    again: bool,
    /// The latest report, waiting for credit, and whether the watch ends with it.
    report: Option<(Vec<u8>, bool)>,
    begun: bool,
    ended: bool,
}

/// Starts the watch a `jobs.watch` asks for. It reads nothing until
/// [`Watching::begin`], once the stream's `RESPONSE` went out.
pub(crate) fn watch(handles: &Handles, number: u32, body: &[u8], link: Link) -> Result<Arc<Watching>, Failure> {
    let asked = by_id(JobsId::decode(body)?, "a watch")?;
    let queue = handles.opened(asked.handle)?.queue;
    let watching = Arc::new_cyclic(|me: &Weak<Watching>| {
        let waking = me.clone();
        let hears: Hears = Arc::new(move || {
            if let Some(watching) = waking.upgrade() {
                watching.wake();
            }
        });
        let sub = Subscription::new(&queue.state, &asked.id, hears);
        Watching {
            me: me.clone(),
            number,
            watches: Arc::downgrade(&handles.watches),
            queue,
            key: asked.id,
            sub: Mutex::new(Some(sub)),
            seen: Mutex::new(Seen::default()),
            state: Mutex::new(WatchState { credit: link.credit, ..WatchState::default() }),
            link,
        }
    });
    locked(&handles.watches).insert(number, Arc::clone(&watching));
    Ok(watching)
}

impl Watching {
    /// Reads the job a first time: the stream's `RESPONSE` went out.
    pub(crate) fn begin(&self) {
        self.lock().begun = true;
        self.wake();
    }

    /// Credit the client granted the stream for the server's DATA.
    pub(crate) fn grant(&self, credit: u32) {
        self.lock().credit += u64::from(credit);
        self.flush();
    }

    /// Ends the watch without a frame: the client cancelled it or left. Says
    /// whether it was still going.
    pub(crate) fn end(&self) -> bool {
        if std::mem::replace(&mut self.lock().ended, true) {
            return false;
        }
        drop(self.sub.lock().unwrap_or_else(PoisonError::into_inner).take());
        if let Some(watches) = self.watches.upgrade() {
            locked(&watches).remove(&self.number);
        }
        true
    }

    /// Ends the watch and its stream with `last`, unless it ended already.
    pub(crate) fn close(&self, last: Answered) {
        if self.end() {
            (self.link.finish)(last);
        }
    }

    /// Asks for a read, off this thread, since a change the queue committed
    /// may be one the client sees; one asked for while a read runs follows it.
    fn wake(&self) {
        let mut state = self.lock();
        if !state.begun || state.ended {
            return;
        }
        if std::mem::replace(&mut state.reading, true) {
            state.again = true;
            return;
        }
        drop(state);
        let me = self.me.clone();
        (self.link.spawn)(Box::new(move || {
            if let Some(watching) = me.upgrade() {
                watching.read();
            }
        }));
    }

    /// Reads the job again until no change came meanwhile, and sends what the
    /// client has not seen.
    fn read(&self) {
        loop {
            let read = {
                let sub = self.sub.lock().unwrap_or_else(PoisonError::into_inner);
                let Some(sub) = sub.as_ref() else {
                    return;
                };
                self.seen.lock().unwrap_or_else(PoisonError::into_inner).read(&self.queue, &self.key, sub)
            };
            match read {
                Ok(Report::Changed(job)) => {
                    let last = matches!(job.state, State::Done | State::Failed | State::Cancelled);
                    match within(job_of(*job).encode(), self.link.max_body) {
                        Ok(body) => {
                            self.lock().report = Some((body, last));
                            self.flush();
                        }
                        Err(failure) => return self.close(Err(failure)),
                    }
                }
                Ok(Report::Same) => {}
                Ok(Report::Over) => {
                    if self.lock().report.is_none() {
                        return self.close(Ok(Empty {}.encode()));
                    }
                }
                Err(error) => return self.close(Err(Failure::from(error))),
            }
            let mut state = self.lock();
            if !std::mem::replace(&mut state.again, false) || state.ended {
                state.reading = false;
                return;
            }
        }
    }

    /// Sends the latest report when the client's credit takes it, and ends
    /// the stream after the last.
    fn flush(&self) {
        let mut state = self.lock();
        if state.ended {
            return;
        }
        let Some((body, last)) = state.report.take() else {
            return;
        };
        if body.len() as u64 > state.credit {
            state.report = Some((body, last));
            return;
        }
        state.credit -= body.len() as u64;
        (self.link.send)(body);
        drop(state);
        if last {
            self.close(Ok(Empty {}.encode()));
        }
    }

    fn lock(&self) -> MutexGuard<'_, WatchState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// An answer within the body agreed: a larger one is `limit`.
fn within(encoded: Vec<u8>, max_body: usize) -> Answered {
    if encoded.len() > max_body {
        let refused = format!("an answer of {} bytes, past the {max_body} this connection agreed", encoded.len());
        let agreed = ANSWER_BYTES.at(max_body as u64);
        return Err(Failure::from(agreed.refuse(encoded.len() as u64, refused)));
    }
    Ok(encoded)
}

fn text_of(value: Raw) -> String {
    Box::<str>::from(value).into_string()
}

fn span(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn small(n: u64, what: &str) -> Result<u32, Failure> {
    u32::try_from(n).map_err(|_| Failure::invalid(format!("{what} of {n}, past {}", u32::MAX)))
}

#[cfg(test)]
#[path = "jobs_tests.rs"]
mod tests;
