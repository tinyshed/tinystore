//! The tools `jobs_list` and `alerts_list`, and a queue's jobs as `tinystore
//! jobs list` reads them too, each as the JSON both answer with, how many are
//! in each state, as `tinystore jobs counts` reads them, and where each alert
//! stands, as `tinystore alerts` shows them.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use super::given::none_kept;
use super::store::{Arguments, MOST, Opener, count, opened, schema, text, with_database};
use super::tool::Tool;
use crate::Store;
use crate::jobs::{AlertState, Counts, Filter, Job, Page, Queue, Standing, State};

pub(super) fn tools(open: &Opener) -> Vec<Tool> {
    let (open, alerting) = (Arc::clone(open), Arc::clone(open));
    let takes = with_database(json!({
        "queue": text("the queue"),
        "prefix": text("the jobs whose ids start with it"),
        "state": text("scheduled, waiting, running, done or failed"),
        "limit": count("200 at most"),
        "after": text("the next of the page before, to read on"),
    }));
    let description = "A queue's jobs with their state, attempts and last error, as a list: those with ids in the \
                       order of their ids, then, with no prefix, those without as they run, then those without that \
                       failed; or, with state failed and no prefix, its failed jobs, the last failed first. When more \
                       jobs follow than one call answers, { jobs, next } instead: pass next as after to read them.";
    let alerts_are = "The program's alerts by name: whether each is clear, pending or firing, since when, when it was \
                      last checked, why that check failed when it did, and how long a check is overdue when no program \
                      runs it.";
    vec![
        Tool::reads("jobs_list", description, schema(takes, &["queue"]), move |given, _| {
            Ok(page(&open, &Arguments { tool: "jobs_list", given })?)
        }),
        Tool::reads("alerts_list", alerts_are, schema(json!({}), &[]), move |_, _| {
            let standing = alerts(&opened(&alerting)?)?;
            Ok(Value::Array(standing.iter().map(alert_json).collect()))
        }),
    ]
}

/// The alerts the store keeps, by name.
pub fn alerts(store: &Store) -> Result<Vec<Standing>, String> {
    crate::jobs::alerts(store).map_err(|error| error.to_string())
}

/// How long past its time a check waits before its alert counts as one no
/// program checks: a program that restarts, or a check a few seconds late,
/// is not that.
const UNCHECKED: Duration = Duration::from_secs(5 * 60);

/// Whether no program checks the alert: its check has been due for longer
/// than a restart takes.
pub fn unchecked(alert: &Standing) -> bool {
    alert.overdue.is_some_and(|late| late > UNCHECKED)
}

/// Whether the alert fires now, as far as anyone checks it.
pub fn fires(alert: &Standing) -> bool {
    alert.status.state == AlertState::Firing && !unchecked(alert)
}

/// An alert as JSON: its times whole and UTC, its spans in milliseconds.
pub fn alert_json(alert: &Standing) -> Value {
    let status = &alert.status;
    json!({
        "name": alert.name,
        "state": status.state.as_str(),
        "since": status.since.map(utc),
        "checkedAt": status.checked_at.map(utc),
        "next": utc(status.next),
        "overdue": alert.overdue.map(|late| late.as_millis() as u64),
        "error": status.error,
        "repeat": alert.repeat,
        "for": alert.held_for.as_millis() as u64,
        "notify": alert.notify,
    })
}

fn utc(at: SystemTime) -> String {
    jiff::Timestamp::try_from(at).map_or_else(|_| String::new(), |at| at.to_string())
}

fn page(open: &Opener, given: &Arguments) -> Result<Value, String> {
    let listing = Listing {
        queue: given.needed("queue")?,
        database: given.text("database"),
        prefix: given.text("prefix"),
        state: given.text("state"),
    };
    let page = listed(&opened(open)?, &listing, given.limit(MOST), given.text("after"))?;
    let jobs: Vec<Value> = page.jobs.iter().map(json).collect();
    Ok(match page.next {
        Some(next) => json!({ "jobs": jobs, "next": next }),
        None => Value::Array(jobs),
    })
}

/// The queue read, and which of its jobs.
#[derive(Debug)]
pub struct Listing<'a> {
    pub queue: &'a str,
    /// The database a program opened the queue from; jobs.db when none.
    pub database: Option<&'a str>,
    pub prefix: Option<&'a str>,
    /// A state's word, as `failed`.
    pub state: Option<&'a str>,
}

/// A page of the queue's jobs, `limit` of them at most, after the page that
/// ended at `after`.
pub fn listed(store: &Store, listing: &Listing, limit: usize, after: Option<&str>) -> Result<Page<Value>, String> {
    let opened = queue(store, listing.queue, listing.database)?;
    let mut filter = Filter::prefix(listing.prefix.unwrap_or_default()).limit(limit);
    if let Some(after) = after {
        filter = filter.after(after);
    }
    if let Some(state) = listing.state {
        filter = filter.state(match state {
            "scheduled" => State::Scheduled,
            "waiting" => State::Waiting,
            "running" => State::Running,
            "done" => State::Done,
            "failed" => State::Failed,
            other => return Err(format!("no state {other}: scheduled, waiting, running, done or failed")),
        });
    }
    opened.list(&filter).map_err(|error| error.to_string())
}

/// How many jobs the queue holds in each state, from one snapshot.
pub fn counted(store: &Store, queue_name: &str, database: Option<&str>) -> Result<Counts, String> {
    queue(store, queue_name, database)?.counts().map_err(|error| error.to_string())
}

/// The queue `name`, kept in the database a program opened it from, or in
/// jobs.db.
fn queue(store: &Store, name: &str, database: Option<&str>) -> Result<Queue<Value>, String> {
    let opened = match database {
        #[cfg(feature = "sql")]
        Some(database) => super::sql::opened(store, database)?.queue(name),
        #[cfg(not(feature = "sql"))]
        Some(database) => return Err(format!("database {database}: this program was built without sql's databases")),
        None if !store.dir().join("jobs.db").exists() => return Err(none_kept(store.dir(), "jobs.db", "queue")),
        None => store.queue::<Value>(name),
    };
    opened.open().map_err(|error| error.to_string())
}

/// A job as JSON: its time whole and UTC.
pub fn json(job: &Job<Value>) -> Value {
    json!({
        "id": job.id,
        "state": state_word(job.state),
        "at": utc(job.at),
        "attempt": job.attempt,
        "error": job.error,
        "group": job.group,
        "value": job.value,
    })
}

pub fn state_word(state: State) -> &'static str {
    match state {
        State::Scheduled => "scheduled",
        State::Waiting => "waiting",
        State::Running => "running",
        State::Done => "done",
        State::Failed => "failed",
        _ => "cancelled",
    }
}
