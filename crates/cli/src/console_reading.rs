//! What the console's page shows, read beside whoever holds the store and
//! kept for a few seconds, so that ten people who watch it cost what one does.
//!
//! Every part is bounded: a queue's jobs are counted to a thousand, fifty
//! queues are shown, a part that takes three seconds is stopped. What was cut
//! says so. A part that fails says why, and the others still show.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};
use tinystore::client::{Counted, QueueStanding, SHOWN, ScheduleStanding, Standings};
use tinystore::mcp::jobs::{alert_json, alerts, unchecked};
use tinystore::records::{Event, Level};
use tinystore::{CancellationToken, ErrorKind, Store};

use crate::window::utc;
use crate::{client, on_disk};

/// How long a reading is answered again, or ten times as long as it took.
const FRESH: Duration = Duration::from_secs(5);
/// How long a part's reads take at most.
const PATIENCE: Duration = Duration::from_secs(3);
/// The databases whose queues are read.
const DATABASES: usize = 20;
const ERRORS: usize = 20;
const ERRORS_SINCE: Duration = Duration::from_secs(24 * 60 * 60);
/// The characters of a text shown; an error may hold a page of a trace.
const SHOWN_TEXT: usize = 500;

pub(crate) struct Reading {
    dir: PathBuf,
    kept: Mutex<Option<(Instant, Arc<str>)>>,
    holder: Mutex<Option<((u64, SystemTime), Value)>>,
}

type Part = Result<Value, String>;

impl Reading {
    pub(crate) fn of(dir: PathBuf) -> Reading {
        Reading { dir, kept: Mutex::default(), holder: Mutex::default() }
    }

    /// The page's JSON, read now unless it was a moment ago: who asks while
    /// it is read waits for it, and takes the same.
    pub(crate) fn now(&self) -> Arc<str> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let began = Instant::now();
        if let Some((_, reading)) = kept.as_ref().filter(|(until, _)| began < *until) {
            return Arc::clone(reading);
        }
        let reading: Arc<str> = self.read().to_string().into();
        *kept = Some((Instant::now() + FRESH.max(began.elapsed() * 10), Arc::clone(&reading)));
        reading
    }

    fn read(&self) -> Value {
        let store = Store::open_beside(&self.dir).map_err(|error| error.to_string());
        let part = |read: &dyn Fn(&Store) -> Part| -> Value {
            let read = store
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|store| CancellationToken::timeout(PATIENCE).run(|| read(store)));
            read.unwrap_or_else(|error| json!({ "error": cut(&error) }))
        };
        let (queues, schedules) = self.jobs(&store);
        json!({
            "dir": self.dir.display().to_string(),
            "at": utc(SystemTime::now()),
            "version": env!("CARGO_PKG_VERSION"),
            "holder": self.holder(),
            "alerts": part(&standing_alerts),
            "queues": queues,
            "schedules": schedules,
            "errors": part(&last_errors),
            "files": part(&|store| self.files(store)),
        })
    }

    /// Who holds the store: dialled once for each server that `SERVE` names,
    /// since a connection keeps a sidecar no one else uses from ending.
    fn holder(&self) -> Value {
        let found = match client::found(&self.dir) {
            Ok(Some(found)) => found,
            Ok(None) => return Value::Null,
            Err(why) => return json!({ "gone": why }),
        };
        let mut known = self.holder.lock().unwrap_or_else(PoisonError::into_inner);
        let serves = (found.pid, found.since);
        if let Some((_, holder)) = known.as_ref().filter(|(known, _)| *known == serves) {
            return holder.clone();
        }
        match found.connect() {
            Ok(connection) => {
                let (pid, since, embedded) = (found.pid, utc(found.since), found.embedded);
                let holder = json!({ "server": connection.server, "pid": pid, "since": since, "embedded": embedded });
                *known = Some((serves, holder.clone()));
                holder
            }
            Err(why) => json!({ "gone": why }),
        }
    }

    /// The queues and the schedules, of jobs.db and of the first databases.
    fn jobs(&self, store: &Result<Store, String>) -> (Value, Value) {
        let databases = on_disk::databases(&self.dir);
        let (mut queues, mut schedules) = (Vec::new(), Vec::new());
        let (mut queues_held, mut schedules_held, mut failed) = (0, 0, None);
        let read = |database: Option<&String>| -> Result<Standings, String> {
            let store = store.as_ref().map_err(Clone::clone)?;
            CancellationToken::timeout(PATIENCE).run(|| match database {
                None => tinystore::client::jobs_standing(store).map_err(|error| error.to_string()),
                Some(name) => tinystore::mcp::sql::opened(store, name)
                    .and_then(|db| tinystore::client::jobs_standing_in(&db).map_err(|error| error.to_string())),
            })
        };
        for database in std::iter::once(None).chain(databases.iter().take(DATABASES).map(Some)) {
            match read(database) {
                Ok(stood) => {
                    (queues_held, schedules_held) =
                        (queues_held + stood.queues_with_jobs, schedules_held + stood.schedules_held);
                    queues.extend(stood.queues.iter().map(|queue| queue_json(queue, database)));
                    schedules.extend(stood.schedules.iter().map(|schedule| schedule_json(schedule, database)));
                }
                Err(error) => failed = failed.or(Some(error)),
            }
        }
        let unread = databases.len().saturating_sub(DATABASES);
        let part = |items: Vec<Value>, held: u64, what: &str| {
            if let Some(error) = &failed {
                return json!({ "error": cut(error) });
            }
            let mut said = Vec::new();
            if items.len() < usize::try_from(held).unwrap_or(usize::MAX) {
                said.push(format!("{} of {held} {what}, {SHOWN} of a file at most.", items.len()));
            }
            if unread > 0 {
                said.push(format!("{DATABASES} of {} databases read.", databases.len()));
            }
            json!({ "items": items, "total": held, "cut": (!said.is_empty()).then(|| said.join(" ")) })
        };
        (part(queues, queues_held, "queues, the failing first"), part(schedules, schedules_held, "schedules"))
    }

    /// What each engine's file weighs. The blobs' bytes are what their sets
    /// count: a walk of their folder at each refresh is a store's worth of
    /// `stat`s.
    fn files(&self, store: &Store) -> Part {
        let held = tinystore::client::file_sets_weigh(store).map_err(|error| error.to_string())?;
        let files = on_disk::with_blobs(&self.dir, |rows| rows.map(|rows| rows + held));
        let bytes: u64 = files.iter().map(|file| file.bytes).sum();
        let items: Vec<Value> = files.iter().map(|file| json!({ "name": file.name, "bytes": file.bytes })).collect();
        Ok(json!({ "items": items, "bytes": bytes }))
    }
}

fn standing_alerts(store: &Store) -> Part {
    let standing = alerts(store)?.into_iter().map(|alert| {
        let mut shown = alert_json(&alert);
        shown["unchecked"] = json!(unchecked(&alert));
        shown["error"] = json!(alert.status.error.as_deref().map(cut));
        shown
    });
    Ok(json!({ "items": standing.collect::<Vec<_>>() }))
}

fn last_errors(store: &Store) -> Part {
    let events = match store.all_events() {
        Ok(events) => events,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(json!({ "items": [] })),
        Err(error) => return Err(error.to_string()),
    };
    let since = SystemTime::now().checked_sub(ERRORS_SINCE).unwrap_or(SystemTime::UNIX_EPOCH);
    let page = events.list().min_level(Level::ERROR).newest().from(since).limit(ERRORS).page();
    let page = page.map_err(|error| error.to_string())?;
    let more =
        page.next.is_some().then(|| format!("The last {ERRORS}; tinystore logs --level error reads the others."));
    Ok(json!({ "items": page.items.iter().map(error_json).collect::<Vec<_>>(), "cut": more }))
}

fn error_json(event: &Event) -> Value {
    let fields: Vec<String> =
        event.context.iter().chain(event.fields.iter()).map(|(key, json)| format!("{key}={json}")).collect();
    json!({
        "time": utc(event.at),
        "stream": event.stream,
        "text": cut(event.message.as_deref().unwrap_or(&event.name)),
        "fields": cut(&fields.join(" ")),
    })
}

fn queue_json(queue: &QueueStanding, database: Option<&String>) -> Value {
    let counted = |Counted { count, at_least }: Counted| json!({ "count": count, "atLeast": at_least });
    json!({
        "name": queue.name,
        "database": database,
        "waiting": counted(queue.waiting),
        "scheduled": counted(queue.scheduled),
        "failed": counted(queue.failed),
        "blocked": queue.blocked,
        "unknown": queue.unknown,
        "taken": queue.taken,
        "oldest": queue.oldest_due.map(utc),
        "lastFailed": queue.last_failure.as_ref().map(|(at, _)| utc(*at)),
        "lastError": queue.last_failure.as_ref().map(|(_, error)| cut(error)),
    })
}

fn schedule_json(schedule: &ScheduleStanding, database: Option<&String>) -> Value {
    let late = schedule.next.and_then(|next| SystemTime::now().duration_since(next).ok());
    json!({
        "name": schedule.name,
        "database": database,
        // the phase a span's times fall at within it is the store's own affair
        "repeat": schedule.repeat.as_deref().map(|repeat| repeat.split(" +").next().unwrap_or(repeat)),
        "next": schedule.next.map(utc),
        "late": !schedule.taken && late.is_some_and(|late| late > Duration::from_secs(60)),
        "taken": schedule.taken,
        "ran": schedule.last_run.map(|run| utc(run.started_at)),
        "tookMs": schedule.last_run.and_then(|run| run.ended_at.duration_since(run.started_at).ok()).map(|took| took.as_millis() as u64),
        "lastSuccess": schedule.last_success.map(|run| utc(run.started_at)),
        "error": schedule.error.as_deref().map(cut),
    })
}

/// A text at a length a page shows, `…` where it was cut.
fn cut(text: &str) -> String {
    match text.char_indices().nth(SHOWN_TEXT) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}
