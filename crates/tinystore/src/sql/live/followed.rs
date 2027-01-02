//! One statement with its values, followed for every subscription of it: run
//! again once a commit wrote what it reads, one run for all of them, and
//! only while one of them waits for what comes next.
//!
//! ```text
//! commit ─ stale ─ 10 ms ─ run ─ a new answer ─ each subscription that waits takes it
//!    └─ more commits meanwhile are the same run's
//! ```
//!
//! A subscription that does not ask, a browser slower than the writers,
//! causes no run, and the answer itself is let go of once nobody waits for it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use super::tag::Tagged;
use crate::pool::Pool;
use crate::sql::database::Database;
use crate::sql::facts::{Facts, Following, Tables};
use crate::sql::rows::Held;
use crate::sql::run::{self, Read, Wanted};
use crate::sql::statement::Sql;
use crate::sql::waiting::Waker;
use crate::sync::lock;
use crate::timer::Rang;
use crate::{CancellationToken, Error, Result};

/// How long after a commit a run waits for the commits right behind it, so
/// that a burst of them is one change.
const GATHER: Duration = Duration::from_millis(10);

/// A database's followed statements.
#[derive(Default)]
pub(crate) struct Hub {
    followed: Mutex<HashMap<Asked, Weak<Followed>>>,
    following: Following,
    closed: AtomicBool,
}

/// What tells two followed statements apart: the text, and the values.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Asked(String, Vec<u8>);

pub(crate) struct Followed {
    db: Database,
    statement: Sql,
    asked: Asked,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// When a commit first wrote what the last run read, or may have.
    stale: Option<Instant>,
    /// A run is queued or under way.
    running: bool,
    /// The runs that ended, each another answer or a failure.
    runs: u64,
    /// The last run's answer, while a subscription waits for it.
    answer: Option<Arc<Tagged>>,
    failed: Option<Error>,
    /// The tables whose commits may move the answer; none until a run finds
    /// them, and again once the schema may have changed.
    reads: Option<Tables>,
    /// A run is as long away from the one before it as that took, so that a
    /// slow statement takes half a thread at most.
    not_before: Option<Instant>,
    /// Each subscription that waits: the run it saw last, and what wakes it.
    waiting: HashMap<u64, (u64, Waker)>,
    /// Stops the run under way, once the last that waited for it left.
    stop: Option<CancellationToken>,
    closed: bool,
}

impl Hub {
    /// The statement followed for every subscription of it.
    pub(crate) fn follow(self: &Arc<Self>, db: &Database, statement: &Sql) -> Result<Arc<Followed>> {
        let asked = Asked(statement.text().to_owned(), super::tag::values_as_bytes(statement.values()));
        // before anybody can find the statement, so that its first run misses no commit
        self.listen_for(db)?;
        let mut followed = lock(&self.followed);
        let held = followed.get(&asked).and_then(Weak::upgrade);
        if held.is_some() || self.closed.load(Ordering::SeqCst) {
            drop(followed);
            self.following.end();
            return held.ok_or_else(|| Error::closed("the store closed"));
        }
        let (db, statement) = (db.clone(), statement.clone());
        let new = Arc::new(Followed { db, statement, asked: asked.clone(), state: Mutex::default() });
        followed.insert(asked, Arc::downgrade(&new));
        Ok(new)
    }

    /// Listens to the file's commits for one more statement.
    fn listen_for(self: &Arc<Self>, db: &Database) -> Result<()> {
        let hub = Arc::downgrade(self);
        self.following.begin(db, move |wrote| {
            if let Some(hub) = hub.upgrade() {
                hub.told(wrote);
            }
        })
    }

    fn all(&self) -> Vec<Arc<Followed>> {
        lock(&self.followed).values().filter_map(Weak::upgrade).collect()
    }

    fn told(&self, wrote: &Tables) {
        self.all().iter().for_each(|followed| followed.told(wrote));
    }

    /// Ends every subscription: the store closes.
    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.all().iter().for_each(|followed| followed.close());
    }

    fn leave(&self, asked: &Asked) {
        let mut followed = lock(&self.followed);
        // another of the same statement may be there by now
        if followed.get(asked).is_some_and(|held| held.strong_count() == 0) {
            followed.remove(asked);
        }
        drop(followed);
        self.following.end();
    }
}

impl Followed {
    /// The answer of a run after `seen`, and its number, or why it failed;
    /// none yet when there is none, and `waker` is called once there is.
    pub(crate) fn after(
        self: &Arc<Self>,
        subscription: u64,
        seen: u64,
        waker: &Waker,
    ) -> Option<Result<(Arc<Tagged>, u64)>> {
        let mut state = lock(&self.state);
        if state.closed {
            return Some(Err(Error::closed("the store closed")));
        }
        if state.runs > seen {
            if let Some(answer) = state.answer.clone() {
                let run = state.runs;
                state.leave(subscription);
                return Some(Ok((answer, run)));
            }
            if let Some(error) = state.failed.as_ref().map(Error::duplicate) {
                state.leave(subscription);
                return Some(Err(error));
            }
        }
        state.waiting.insert(subscription, (seen, Arc::clone(waker)));
        if state.runs == 0 || state.runs > seen || state.stale.is_some() {
            self.run_soon(&mut state);
        }
        None
    }

    /// Lets go of a subscription that waits no more, and stops the run under
    /// way when nobody else waits for it.
    pub(crate) fn leave(&self, subscription: u64) {
        let mut state = lock(&self.state);
        state.leave(subscription);
        let stop = if state.waiting.is_empty() { state.stop.take() } else { None };
        drop(state);
        if let Some(stop) = stop {
            stop.cancel();
        }
    }

    fn told(self: &Arc<Self>, wrote: &Tables) {
        let mut state = lock(&self.state);
        if state.reads.as_ref().is_some_and(|reads| !reads.touched_by(wrote)) {
            return;
        }
        if *wrote == Tables::Every {
            state.reads = None;
        }
        state.stale.get_or_insert_with(Instant::now);
        // an answer nobody took yet is taken first, and what comes after it asked for then
        if state.waiting.values().any(|(seen, _)| *seen == state.runs) {
            self.run_soon(&mut state);
        }
    }

    /// Queues a run, unless one is: now, or, after a commit, once those right
    /// behind it had their time.
    fn run_soon(self: &Arc<Self>, state: &mut State) {
        if std::mem::replace(&mut state.running, true) {
            return;
        }
        let gathered = state.stale.map(|stale| stale + GATHER);
        let due = gathered.max(state.not_before).filter(|due| *due > Instant::now());
        let followed = Arc::downgrade(self);
        let run = move || {
            if let Some(followed) = followed.upgrade() {
                followed.run();
            }
        };
        let Ok(store) = self.db.store() else { return };
        let Ok(pool) = Pool::of(&store) else { return };
        match due {
            None => pool.run(Box::new(run)),
            Some(due) => {
                store.timer().at(due, move |rang| {
                    if rang == Rang::Due {
                        pool.run(Box::new(run));
                    }
                });
            }
        }
    }

    fn run(self: &Arc<Self>) {
        let Some((stop, known)) = self.begun() else { return };
        let started = Instant::now();
        let read = stop.run(|| self.read(known));
        if stop.is_cancelled() {
            return self.stopped(started);
        }
        let wakers = self.ended(read, started);
        wakers.iter().for_each(|wake| wake());
    }

    /// Begins a run, and gives what stops it and the tables the answer comes
    /// from, when they are known; none when whoever asked for it left.
    fn begun(&self) -> Option<(CancellationToken, Option<Tables>)> {
        let mut state = lock(&self.state);
        if state.waiting.is_empty() {
            state.running = false;
            return None;
        }
        let stop = CancellationToken::new();
        (state.stale, state.stop) = (None, Some(stop.clone()));
        Some((stop, state.reads.clone()))
    }

    /// Ends a run that answered nothing, since nobody waited for it: another
    /// runs for who came to wait since.
    fn stopped(self: &Arc<Self>, started: Instant) {
        let mut state = lock(&self.state);
        (state.running, state.stop) = (false, None);
        state.stale.get_or_insert(started);
        if !state.waiting.is_empty() {
            self.run_soon(&mut state);
        }
    }

    /// Keeps what a run read, and gives whom to wake for it.
    fn ended(&self, read: Result<(Tagged, Tables)>, started: Instant) -> Vec<Waker> {
        let mut state = lock(&self.state);
        (state.running, state.stop) = (false, None);
        state.runs += 1;
        state.not_before = Some(Instant::now() + started.elapsed());
        (state.answer, state.failed) = match read {
            Ok((answer, reads)) => {
                // a commit told meanwhile may have changed the schema: the next run finds them again
                if state.stale.is_none() {
                    state.reads = Some(reads);
                }
                (Some(Arc::new(answer)), None)
            }
            Err(error) => {
                state.reads = None;
                (None, Some(error))
            }
        };
        state.waiting.values().map(|(_, waker)| Arc::clone(waker)).collect()
    }

    /// The answer as the file holds it now, and the tables it comes from,
    /// found in the same snapshot unless they are `known`.
    fn read(&self, known: Option<Tables>) -> Result<(Tagged, Tables)> {
        let held = Held::of(self.db.memory());
        let read = self.db.file().read(|connection| {
            let reads = match known {
                Some(reads) => reads,
                None => Facts::of(connection, self.statement.text())?.answers_from(connection)?,
            };
            match run::read(connection, &self.statement, Wanted::All, held)? {
                Read::Rows(answer) => Ok((answer, reads)),
                Read::Writes => Err(crate::reasons::SQL_WRITE_IN_READ.error(super::WRITES)),
            }
        });
        read.map_err(self.db.failed_by(&self.statement))
    }

    fn close(&self) {
        let mut state = lock(&self.state);
        state.closed = true;
        let wakers: Vec<Waker> = state.waiting.drain().map(|(_, (_, waker))| waker).collect();
        drop(state);
        wakers.iter().for_each(|wake| wake());
    }

    #[cfg(test)]
    pub(super) fn runs(&self) -> u64 {
        lock(&self.state).runs
    }
}

impl State {
    /// Forgets a subscription's wait, and the last run's outcome with the
    /// last of those that wait to take it.
    fn leave(&mut self, subscription: u64) {
        self.waiting.remove(&subscription);
        if !self.waiting.values().any(|(seen, _)| *seen < self.runs) {
            (self.answer, self.failed) = (None, None);
        }
    }
}

impl Drop for Followed {
    fn drop(&mut self) {
        self.db.base().live.leave(&self.asked);
    }
}
