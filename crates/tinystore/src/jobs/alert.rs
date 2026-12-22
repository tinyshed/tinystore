//! Alerts: a condition the program checks on a repeat, and a job added when
//! it has held long enough, and one more when it no longer does.
//!
//! An alert is a schedule whose one job keeps what the checks found as its
//! value, so that the state, the job that tells of it and the end of the run
//! that decided it are one commit:
//!
//! ```text
//! {"for":300000,"notify":"alerts","since":1791547200000,"firing":true}
//! ```

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use jiff::Timestamp;
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de, ser};
use serde_json::{Map, Value};

use super::claim::{self, Lease};
use super::queue::Queue;
use super::repeat::Repeat;
use super::rows::{self, NewJob, Own};
use super::run::{Outcome, Run};
use super::schedule::{ScheduleBuilder, refuse_on_a_copy, register};
use super::state::{Kind, QueueState};
use super::values::{self, Kept};
use super::work::Worker;
use crate::clock::{from_unix_millis, millis};
use crate::engine::Home;
use crate::{Error, ErrorKind, Result, Store};

/// How much sooner than its `held_for` an alert fires: two checks of a
/// schedule start a few milliseconds nearer or further apart than its span,
/// and one a moment short of five minutes would wait for the next.
const SLACK: i64 = 1000;

/// What an alert's job says, in every language the same JSON:
///
/// ```json
/// {"alert":"lms-slow","firing":true,"since":"2026-12-22T14:05:00.012Z","at":"2026-12-22T14:10:00.009Z"}
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// The alert's name.
    pub alert: String,
    /// The condition holds, rather than no longer does.
    pub firing: bool,
    /// When a check first found the condition; the job that says it cleared
    /// names the same time, so that the two are a pair.
    pub since: SystemTime,
    /// When the check that decided it began.
    pub at: SystemTime,
}

impl Serialize for Notice {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let mut fields = to.serialize_struct("Notice", 4)?;
        fields.serialize_field("alert", &self.alert)?;
        fields.serialize_field("firing", &self.firing)?;
        fields.serialize_field("since", &utc::<S::Error>(self.since)?)?;
        fields.serialize_field("at", &utc::<S::Error>(self.at)?)?;
        fields.end()
    }
}

impl<'de> Deserialize<'de> for Notice {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Notice, D::Error> {
        let mut fields = Map::deserialize(from)?;
        Ok(Notice {
            alert: field(&mut fields, "alert")?,
            firing: field(&mut fields, "firing")?,
            since: time(&field::<String, _>(&mut fields, "since")?)?,
            at: time(&field::<String, _>(&mut fields, "at")?)?,
        })
    }
}

/// A time as the notice's JSON has it, `2026-12-22T14:05:00.012Z`.
fn utc<E: ser::Error>(at: SystemTime) -> Result<String, E> {
    Timestamp::from_millisecond(crate::clock::unix_millis(at)).map(|at| at.to_string()).map_err(E::custom)
}

fn time<E: de::Error>(text: &str) -> Result<SystemTime, E> {
    text.parse::<Timestamp>().map(SystemTime::from).map_err(E::custom)
}

/// A field of an object read whole; one it does not have reads as null.
fn field<T: DeserializeOwned, E: de::Error>(fields: &mut Map<String, Value>, name: &'static str) -> Result<T, E> {
    let value = fields.remove(name).unwrap_or_default();
    serde_json::from_value(value).map_err(|error| E::custom(format_args!("{name}: {error}")))
}

/// Where an alert stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AlertState {
    /// The last check found nothing.
    Clear,
    /// The condition holds, and not for long enough yet.
    Pending,
    Firing,
}

impl AlertState {
    /// Its word in every language: `clear`, `pending` or `firing`.
    pub fn as_str(self) -> &'static str {
        match self {
            AlertState::Clear => "clear",
            AlertState::Pending => "pending",
            AlertState::Firing => "firing",
        }
    }
}

/// An alert as its last check left it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AlertStatus {
    pub state: AlertState,
    /// When a check first found the condition that holds now.
    pub since: Option<SystemTime>,
    /// When the last check began, one that failed among them.
    pub checked_at: Option<SystemTime>,
    /// When the next check is due.
    pub next: SystemTime,
    /// Why the last check failed, when it did: the state is of the check
    /// before it.
    pub error: Option<String>,
}

/// What an alert's row keeps as its value.
///
/// ```json
/// {"for":300000,"notify":"ops","since":null,"firing":false}
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Watched {
    /// How long the condition holds before the alert fires, in milliseconds.
    lasting: i64,
    /// The queue its jobs go to.
    notify: String,
    /// When a check first found the condition, unix milliseconds.
    since: Option<i64>,
    firing: bool,
}

impl Serialize for Watched {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let mut fields = to.serialize_struct("Watched", 4)?;
        fields.serialize_field("for", &self.lasting)?;
        fields.serialize_field("notify", &self.notify)?;
        fields.serialize_field("since", &self.since)?;
        fields.serialize_field("firing", &self.firing)?;
        fields.end()
    }
}

impl<'de> Deserialize<'de> for Watched {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Watched, D::Error> {
        let mut fields = Map::deserialize(from)?;
        Ok(Watched {
            lasting: field(&mut fields, "for")?,
            notify: field(&mut fields, "notify")?,
            since: field(&mut fields, "since")?,
            firing: field(&mut fields, "firing")?,
        })
    }
}

impl Watched {
    fn state(&self) -> AlertState {
        match self.since {
            _ if self.firing => AlertState::Firing,
            Some(_) => AlertState::Pending,
            None => AlertState::Clear,
        }
    }

    /// Takes in what a check that began at `began` found, and says the notice
    /// it makes, if it makes one.
    fn judge(&mut self, name: &str, holds: bool, began: i64) -> Option<Notice> {
        let notice = |firing: bool, since: i64| Notice {
            alert: name.to_owned(),
            firing,
            since: from_unix_millis(since),
            at: from_unix_millis(began),
        };
        if !holds {
            let (fired, since) = (std::mem::take(&mut self.firing), self.since.take()?);
            return fired.then(|| notice(false, since));
        }
        // a clock set back never counts as time the condition held
        let since = self.since.map_or(began, |since| since.min(began));
        self.since = Some(since);
        let fires = !self.firing && began.saturating_add(SLACK) >= since.saturating_add(self.lasting);
        self.firing |= fires;
        fires.then(|| notice(true, since))
    }
}

impl Store {
    /// An alert: a condition of the program's own, checked on a repeat. Once
    /// it has held for as long as the alert asks, one [`Notice`] goes to the
    /// queue, and one more once it no longer holds.
    ///
    /// ```no_run
    /// # use std::time::Duration;
    /// # use tinystore::jobs::Notice;
    /// # fn waiting() -> tinystore::Result<u64> { Ok(0) }
    /// # fn tell(_: &str) -> tinystore::Result<()> { Ok(()) }
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// let notices = store.queue::<Notice>("notices").open()?;
    /// store
    ///     .alert("queue-long")
    ///     .every(Duration::from_secs(60))
    ///     .held_for(Duration::from_secs(5 * 60))
    ///     .notify(&notices)
    ///     .work(|_run| Ok::<_, tinystore::Error>(waiting()? > 1000))?;
    /// notices.work(|notice: Notice, _run| {
    ///     tell(&format!("{} {}", notice.alert, if notice.firing { "fires" } else { "cleared" }))
    /// })?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn alert(&self, name: &str) -> AlertBuilder {
        AlertBuilder { schedule: self.schedule(name), lasting: Duration::ZERO, notify: None }
    }
}

/// An alert being opened: its name, when it is checked, how long its
/// condition holds before it fires and the queue it tells.
#[must_use = "an alert opens with work() or open()"]
pub struct AlertBuilder {
    schedule: ScheduleBuilder,
    lasting: Duration,
    notify: Option<Queue<Notice>>,
}

impl fmt::Debug for AlertBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AlertBuilder").field("schedule", &self.schedule).field("held_for", &self.lasting).finish()
    }
}

impl AlertBuilder {
    /// Checks every `span`, as [`ScheduleBuilder::every`] runs.
    pub fn every(mut self, span: Duration) -> Self {
        self.schedule = self.schedule.every(span);
        self
    }

    /// Checks by a five-field cron expression on the wall clock of `zone`, as
    /// [`ScheduleBuilder::cron`] runs.
    pub fn cron(mut self, expr: &str, zone: &str) -> Self {
        self.schedule = self.schedule.cron(expr, zone);
        self
    }

    /// How long the condition holds, each check of it finding it so, before
    /// the alert fires: the first check that finds it fires without one. Time
    /// the program was down counts, when the check after it finds the
    /// condition still.
    pub fn held_for(mut self, lasting: Duration) -> Self {
        self.lasting = lasting;
        self
    }

    /// The queue its jobs go to, `store.queue::<Notice>(…)`: one queue may
    /// take the notices of many alerts. A queue kept in a database is
    /// `invalid`, since its jobs commit in another file than the alert.
    pub fn notify(mut self, queue: &Queue<Notice>) -> Self {
        self.notify = Some(queue.clone());
        self
    }

    /// Tries a check gets before it is left for the next, the first counted:
    /// 10. A check that fails says nothing of the condition, and the alert
    /// stays as it was.
    pub fn attempts(mut self, attempts: u32) -> Self {
        self.schedule = self.schedule.attempts(attempts);
        self
    }

    pub fn backoff(mut self, initial: Duration, max: Duration) -> Self {
        self.schedule = self.schedule.backoff(initial, max);
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.schedule = self.schedule.timeout(timeout);
        self
    }

    /// Opens the alert and runs `check` at each of its times on a worker of
    /// the store's: whether the condition holds now.
    pub fn work<F, E>(self, check: F) -> Result<Alert>
    where
        F: Fn(&Run) -> std::result::Result<bool, E> + Send + Sync + 'static,
        E: fmt::Display,
    {
        let mut alert = self.open()?;
        alert.worker = Some(alert.queue.work(move |_: Watched, run: &Run| check(run).map(Outcome::checked))?);
        Ok(alert)
    }

    /// Opens the alert without checking it: for a program that reads where it
    /// is, or a test that checks it with `run_due`. Its repeat, its
    /// `held_for` and its queue replace the ones kept, and what its checks
    /// found stays: one that fires goes on firing, and says so to nobody
    /// again.
    pub fn open(self) -> Result<Alert> {
        let name = self.schedule.name.clone();
        self.opened().map_err(|error| error.within(QueueState::described(None, Kind::Alert, &name)))
    }

    fn opened(self) -> Result<Alert> {
        let ScheduleBuilder { store, name, repeat, policy } = self.schedule;
        let repeat = repeat.ok_or_else(|| Error::invalid("an alert needs every or cron"))?.of(&name)?;
        let notify = self.notify.ok_or_else(|| Error::invalid("an alert needs notify, the queue it tells"))?;
        let queue = Queue::<Watched>::open(&Home::Store(store), &name, Kind::Alert, policy)?;
        if !Arc::ptr_eq(&queue.jobs, &notify.jobs) || notify.state.kind != Kind::Queue {
            return Err(Error::invalid(format!("it tells a queue of its own store's jobs.db, not {notify:?}")));
        }
        refuse_on_a_copy(&queue)?;
        keep_alert(&queue, &repeat, millis(self.lasting), &notify.state)?;
        Ok(Alert { queue, worker: None })
    }
}

/// A condition the program checks, and the worker checking it when it was
/// opened with one.
pub struct Alert {
    queue: Queue<Watched>,
    worker: Option<Worker>,
}

impl Alert {
    #[cfg(any(feature = "wire", feature = "async"))]
    pub(crate) fn queue(&self) -> &Queue<Watched> {
        &self.queue
    }

    /// Where the alert stands; none once a cancel took it.
    pub fn get(&self) -> Result<Option<AlertStatus>> {
        status_of(&self.queue)
    }

    /// Checks the condition if a check is due, as `Queue::run_due` runs what
    /// is due.
    pub fn run_due<F, E>(&self, check: F) -> Result<usize>
    where
        F: Fn(&Run) -> std::result::Result<bool, E> + Sync,
        E: fmt::Display,
    {
        self.queue.run_due(|_: Watched, run: &Run| check(run).map(Outcome::checked))
    }

    /// Checks once as soon as a worker is free, its later times as they were,
    /// as [`Schedule::run_now`](super::Schedule::run_now) does.
    pub fn run_now(&self) -> Result<()> {
        super::schedule::run_now(&self.queue)
    }

    /// Stops the alert's worker, as `Worker::stop` does; where the alert
    /// stands is kept.
    pub fn stop(&self) {
        if let Some(worker) = &self.worker {
            worker.stop();
        }
    }

    /// Forgets the alert and where it stood, until the program opens it
    /// again: one that fires says nothing more.
    pub fn cancel(&self) -> Result<bool> {
        self.queue.cancel(&self.queue.state.name)
    }
}

impl fmt::Debug for Alert {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.queue.state.describe())
    }
}

/// Where the alert `queue` keeps stands.
pub(crate) fn status_of<V>(queue: &Queue<V>) -> Result<Option<AlertStatus>> {
    let found = queue.jobs.file().read(|c| kept(c, queue.jobs.now(), Some(&queue.state.name)));
    let found = found.map_err(|error| error.within(queue.state.describe()))?;
    Ok(found.into_iter().next().map(|alert| alert.status()))
}

/// An alert the store keeps, as a program beside its holder reads it.
#[cfg(feature = "mcp")]
#[derive(Clone, Debug)]
pub struct Standing {
    pub name: String,
    pub status: AlertStatus,
    /// How long its check has been due, when no worker has taken it.
    pub overdue: Option<Duration>,
    /// Its repeat as the schedule keeps it, `@every 1m +6178ms`.
    pub repeat: String,
    pub held_for: Duration,
    pub notify: String,
}

/// The alerts a store keeps, by name; none while it has no jobs.db.
#[cfg(feature = "mcp")]
pub(crate) fn alerts(store: &Store) -> Result<Vec<Standing>> {
    if !store.dir().join(super::engine::FILE).exists() {
        return Ok(Vec::new());
    }
    let jobs = super::engine::Jobs::of(store)?;
    let now = jobs.now();
    let kept = jobs.file().read(|c| kept(c, now, None))?;
    let standing = |alert: KeptAlert| Standing {
        status: alert.status(),
        overdue: u64::try_from(now - alert.next)
            .ok()
            .filter(|late| *late > 0 && !alert.taken)
            .map(Duration::from_millis),
        repeat: alert.repeat,
        held_for: Duration::from_millis(alert.watched.lasting.unsigned_abs()),
        notify: alert.watched.notify,
        name: alert.name,
    };
    Ok(kept.into_iter().map(standing).collect())
}

/// An alert as its row has it.
struct KeptAlert {
    #[cfg_attr(not(feature = "mcp"), expect(dead_code, reason = "a program reads its own alert by its name"))]
    name: String,
    watched: Watched,
    next: i64,
    ran: Option<i64>,
    error: Option<String>,
    #[cfg_attr(not(feature = "mcp"), expect(dead_code, reason = "a program knows its own alert's repeat"))]
    repeat: String,
    /// A worker checks it now.
    #[cfg_attr(not(feature = "mcp"), expect(dead_code, reason = "only a reader beside asks who checks it"))]
    taken: bool,
}

impl KeptAlert {
    fn status(&self) -> AlertStatus {
        AlertStatus {
            state: self.watched.state(),
            since: self.watched.since.map(from_unix_millis),
            checked_at: self.ran.map(from_unix_millis),
            next: from_unix_millis(self.next),
            error: self.error.clone(),
        }
    }
}

const KEPT: &str = "select q.name, j.value, j.next, j.ran, j.error, j.repeat,
        exists (select 1 from _tinystore_jobs_leases l where l.id = j.id and l.until > ?1)
    from _tinystore_jobs_queues q join _tinystore_jobs j on j.queue = q.id
    where q.kind = 'alert' and (?2 is null or q.name = ?2) order by q.name";

/// The alert `name`, or every one.
fn kept(c: &Connection, now: i64, name: Option<&str>) -> Result<Vec<KeptAlert>> {
    let rows: Vec<(Vec<u8>, KeptAlert)> =
        crate::sqlite::query_cached(c, (KEPT, "jobs: its alerts"), rusqlite::params![now, name], |row| {
            let alert = KeptAlert {
                name: row.get(0)?,
                watched: Watched::default(),
                next: rows::due_of(row.get(2)?),
                ran: row.get(3)?,
                error: row.get(4)?,
                repeat: row.get(5)?,
                taken: row.get(6)?,
            };
            Ok((row.get(1)?, alert))
        })?;
    rows.into_iter().map(|(value, alert)| Ok(KeptAlert { watched: values::decode(&value)?, ..alert })).collect()
}

/// Keeps the alert's one job as the code says, what its checks found left as
/// it was.
fn keep_alert(queue: &Queue<Watched>, repeat: &Repeat, lasting: i64, notify: &Arc<QueueState>) -> Result<()> {
    let now = queue.jobs.now();
    let next = repeat.next(now).ok_or_else(|| Error::invalid("the repeat never runs again"))?;
    let (text, state) = (repeat.text(), Arc::clone(&queue.state));
    let asked = Watched { lasting, notify: notify.name.clone(), since: None, firing: false };
    queue.state.tell(notify);
    let due = queue.jobs.file().write(0, move |tx| {
        let there = rows::job_by_key(tx, state.id, &state.name)?;
        let Some(there) = there else {
            return register(tx, &state, (now, next), &text, &Kept::of(values::encode(&asked)?));
        };
        let place = (there.next, there.id);
        let held: Watched = values::decode(&rows::value_of(tx, state.id, place)?)?;
        let value = Kept::of(values::encode(&Watched { since: held.since, firing: held.firing, ..asked })?);
        // an open with the repeat kept writes the value alone, which a check under way reads as it ends
        rows::set_value(tx, state.id, place, &value)?;
        register(tx, &state, (now, next), &text, &value)
    })?;
    queue.state.wake(due);
    Ok(())
}

/// What a check that ended wrote of its alert.
pub(super) enum Checked {
    /// The state it found, and the queue and time of the job it added.
    Kept(Option<(Arc<QueueState>, i64)>),
    /// Nothing: the queue it would tell takes no job now, as the text says.
    Full(String),
}

/// Keeps what a check found, and adds the job that tells of it, in the write
/// that ends the check's run. A queue that takes no job more keeps the alert
/// as it was, so that its job comes later and is not lost.
pub(super) fn checked(c: &Connection, queue: &QueueState, lease: &Lease, holds: bool, now: i64) -> Result<Checked> {
    let place = (lease.next, lease.id);
    let mut watched: Watched = values::decode(&rows::value_of(c, queue.id, place)?)?;
    let before = watched.clone();
    let began = lease.last_run(now).0.unwrap_or(now);
    let notice = watched.judge(&queue.name, holds, began);
    let mut added = None;
    if let Some(notice) = notice {
        let told = queue.told().ok_or_else(|| Error::internal("an alert open without the queue it tells"))?;
        match rows::check_room(c, told.id, told.policy.max_waiting) {
            Err(full) if full.kind() == ErrorKind::Limit => {
                return Ok(Checked::Full(full.within(told.describe()).to_string()));
            }
            room => room?,
        }
        let at = claim::hold(&told, None, now);
        rows::insert(c, &notice_job(told.id, rows::next_id(c)?, at, &Kept::of(values::encode(&notice)?)))?;
        added = Some((told, at));
    }
    if watched != before {
        rows::set_value(c, queue.id, place, &Kept::of(values::encode(&watched)?))?;
    }
    Ok(Checked::Kept(added))
}

fn notice_job(queue: i64, id: i64, at: i64, value: &Kept) -> NewJob<'_> {
    NewJob {
        queue,
        id,
        key: None,
        at,
        repeat: None,
        group: None,
        error: None,
        own: Own::default(),
        latest: None,
        value,
    }
}

#[cfg(test)]
#[path = "alert_tests.rs"]
mod tests;
