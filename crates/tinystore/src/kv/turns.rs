//! The lines at rate limits: the calls that wait for their turn of a key,
//! served in the order they came.
//!
//! One process holds a store's file, so every caller that waits is known
//! here, and a line lives in memory alone. Nobody in line has used anything:
//! a request is taken from the limit as its turn comes, so a cancel leaves
//! nothing to undo, and a pause set meanwhile holds whoever still waits.
//!
//! ```text
//! rate 1/s, burst 1, asked at once:   a passes now, b in 1 s, c in 2 s
//! b cancels:                          c passes in 1 s
//! a pause of a minute, c waits 10 s:  c is refused now, told when to come back
//! ```
//!
//! A line holds no thread. An alarm of the store's timer rings as its first
//! turn comes, and the store's pool serves it. One thread serves a line at a
//! time, and takes the requests outside the lines' lock, since that may read
//! kv.db; what changes meanwhile, a cancel or a new caller, marks the line to
//! be looked at again.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(feature = "replication")]
use std::sync::mpsc;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime};

use super::allowance::Allowance;
use super::engine::Kv;
use super::rate_limit::{Due, RateLimit};
#[cfg(feature = "replication")]
use crate::ErrorKind;
use crate::pool::Pool;
use crate::sync::lock;
use crate::timer::{Rang, Set};
use crate::{Error, Result, reasons};

/// The longest an alarm is set for, so that a clock that jumps is met.
const LONGEST_SLEEP: Duration = Duration::from_secs(60);

/// A key of a rate limit: the limit's id and the key's path under it.
type Place = (i64, Vec<u8>);

/// Who waits for an answer, called once, on whichever thread has it.
pub(super) type Done = Box<dyn FnOnce(Result<Turn>) + Send>;

/// Every line of a kv engine.
#[derive(Default)]
pub(crate) struct Turns {
    lines: Mutex<Lines>,
    /// How many lines there are, read without their lock by a call that
    /// waits for nothing.
    count: AtomicUsize,
}

#[derive(Default)]
struct Lines {
    by_key: HashMap<Place, Line>,
    last_id: u64,
    closed: bool,
}

#[derive(Default)]
struct Line {
    waiters: VecDeque<Waiter>,
    /// A thread serves the line now.
    served: bool,
    /// The line changed while a thread served it.
    changed: bool,
    alarm: Option<Set>,
}

struct Waiter {
    id: u64,
    limit: RateLimit,
    n: i64,
    /// Past it the caller waits no more.
    until: SystemTime,
    done: Done,
}

/// What a call that waited is answered. Dropped before its caller took it, a
/// request that passed goes back to the limit.
pub(crate) struct Turn {
    answer: Option<Allowance>,
    /// The requests that passed: the limit, the key's path and how many.
    passed: Option<(RateLimit, Vec<u8>, i64)>,
}

impl Turn {
    fn of(answer: Allowance, passed: Option<(RateLimit, Vec<u8>, i64)>) -> Turn {
        Turn { answer: Some(answer), passed }
    }

    /// The answer, its caller there to take it.
    pub(crate) fn take(mut self) -> Result<Allowance> {
        self.passed = None;
        self.answer.take().ok_or_else(|| Error::internal("a turn taken twice"))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if let Some((limit, path, n)) = self.passed.take() {
            limit.give_back(&path, n);
        }
    }
}

/// A caller's place in line, left when this is dropped.
#[derive(Debug)]
pub(crate) enum Waiting {
    InLine {
        kv: Weak<Kv>,
        place: Place,
        id: u64,
    },
    /// On a copy: a thread asks the file's home, until this is dropped.
    #[cfg(feature = "replication")]
    AtHome {
        _stop: mpsc::Sender<()>,
    },
}

impl Drop for Waiting {
    fn drop(&mut self) {
        match self {
            Waiting::InLine { kv, place, id } => {
                if let Some(kv) = kv.upgrade() {
                    kv.turns().leave(&kv, place, *id);
                }
            }
            #[cfg(feature = "replication")]
            Waiting::AtHome { .. } => {}
        }
    }
}

impl Turns {
    /// Puts a caller at the end of its key's line, and has the line served on
    /// the store's pool: `done` is given its answer there, `until` the longest
    /// it waits.
    pub(super) fn join(&self, limit: &RateLimit, path: Vec<u8>, (n, until): (i64, SystemTime), done: Done) -> Waiting {
        let place = (limit.scope.id, path);
        let kv = Arc::downgrade(&limit.scope.kv);
        let mut lines = lock(&self.lines);
        lines.last_id += 1;
        let id = lines.last_id;
        if lines.closed {
            drop(lines);
            done(Err(closed(limit)));
            return Waiting::InLine { kv, place, id };
        }
        let line = lines.by_key.entry(place.clone()).or_default();
        line.waiters.push_back(Waiter { id, limit: limit.clone(), n, until, done });
        line.changed = true;
        self.counted(&lines);
        drop(lines);
        serve_soon(&limit.scope.kv, place.clone());
        Waiting::InLine { kv, place, id }
    }

    /// The nanoseconds of the rate that the callers in the key's line take
    /// before one that comes now; none when nobody waits.
    pub(super) fn ahead(&self, id: i64, path: &[u8]) -> Option<i64> {
        if self.count.load(Ordering::SeqCst) == 0 {
            return None;
        }
        let lines = lock(&self.lines);
        let line = lines.by_key.get(&(id, path.to_vec()))?;
        Some(line.waiters.iter().fold(0, |sum: i64, waiter| sum.saturating_add(waiter.cost())))
    }

    /// Lets the first of a key's line pass, each as its turn has come, then
    /// sets the alarm for the next one's.
    pub(super) fn serve(&self, place: &Place) {
        if !self.start(place) {
            return;
        }
        while let Some((id, limit, n)) = self.first(place) {
            let asked = limit.take(&place.1, n).and_then(|answer| Ok((answer, limit.due(&place.1)?)));
            match asked {
                Ok((answer, _)) if answer.ok => {
                    let turn = Turn::of(answer, Some((limit, place.1.clone(), n)));
                    self.answer(place, id, Ok(turn));
                }
                Ok((_, standing)) => {
                    if self.rest(place, &limit, standing) {
                        return;
                    }
                }
                Err(error) => self.answer(place, id, Err(error)),
            }
        }
    }

    /// Takes a line to serve it; false where there is none, or another thread
    /// serves it, which looks at it again.
    fn start(&self, place: &Place) -> bool {
        let mut lines = lock(&self.lines);
        let Some(line) = lines.by_key.get_mut(place) else { return false };
        line.changed = true;
        !std::mem::replace(&mut line.served, true)
    }

    /// The first in line; a line with nobody in it ends here.
    fn first(&self, place: &Place) -> Option<(u64, RateLimit, i64)> {
        let mut lines = lock(&self.lines);
        let line = lines.by_key.get_mut(place)?;
        line.changed = false;
        if let Some(first) = line.waiters.front() {
            return Some((first.id, first.limit.clone(), first.n));
        }
        if let Some(alarm) = lines.by_key.remove(place).and_then(|line| line.alarm) {
            alarm.cancel();
        }
        self.counted(&lines);
        None
    }

    /// Answers a caller, if it is still in line; a turn it left behind is
    /// dropped, and so given back.
    fn answer(&self, place: &Place, id: u64, answer: Result<Turn>) {
        let waiter = lock(&self.lines).by_key.get_mut(place).and_then(|line| line.without(id));
        match waiter {
            Some(waiter) => (waiter.done)(answer),
            None => drop(answer),
        }
    }

    /// Leaves the line until its first turn comes, and refuses at once those
    /// whose turn comes past their wait. False when the line changed since
    /// its first was looked at, or has nobody left: it is to be looked at
    /// again.
    fn rest(&self, place: &Place, limit: &RateLimit, (due, now): (Due, SystemTime)) -> bool {
        let mut late = Vec::new();
        let mut lines = lock(&self.lines);
        let Some(line) = lines.by_key.get_mut(place).filter(|line| !line.changed) else { return false };
        let (mut ahead, mut next) = (0_i64, None);
        for waiter in std::mem::take(&mut line.waiters) {
            let turn = waiter.limit.turn(due, now, ahead, waiter.n);
            if turn > waiter.until {
                late.push((waiter.done, turn));
                continue;
            }
            next.get_or_insert(turn);
            ahead = ahead.saturating_add(waiter.cost());
            line.waiters.push_back(waiter);
        }
        if let Some(turn) = next {
            line.served = false;
            if let Some(before) = line.alarm.take() {
                before.cancel();
            }
            line.alarm = alarm(limit, place, turn);
        }
        drop(lines);
        for (done, turn) in late {
            done(Ok(Turn::of(Allowance::refused_until(turn), None)));
        }
        next.is_some()
    }

    /// Takes a caller out of its line, and has those behind it looked at:
    /// their turns come sooner.
    fn leave(&self, kv: &Arc<Kv>, place: &Place, id: u64) {
        let left = lock(&self.lines).by_key.get_mut(place).and_then(|line| line.without(id));
        if left.is_some() {
            serve_soon(kv, place.clone());
        }
    }

    /// Has the line of a key looked at again, its pause set or its requests
    /// forgotten.
    pub(super) fn changed(&self, kv: &Arc<Kv>, path: &[u8], id: i64) {
        if self.count.load(Ordering::SeqCst) > 0 {
            serve_soon(kv, (id, path.to_vec()));
        }
    }

    /// Has every line looked at again: the store's clock was moved.
    pub(super) fn clock_moved(&self) {
        let firsts: Vec<(Place, Arc<Kv>)> = {
            let lines = lock(&self.lines);
            let first = |(place, line): (&Place, &Line)| {
                line.waiters.front().map(|waiter| (place.clone(), Arc::clone(&waiter.limit.scope.kv)))
            };
            lines.by_key.iter().filter_map(first).collect()
        };
        for (place, kv) in firsts {
            serve_soon(&kv, place);
        }
    }

    /// Answers everybody in line that the store closed, and takes nobody more.
    pub(super) fn close(&self) {
        let ended = {
            let mut lines = lock(&self.lines);
            lines.closed = true;
            let ended = std::mem::take(&mut lines.by_key);
            self.counted(&lines);
            ended
        };
        for waiter in ended.into_values().flat_map(|line| line.waiters) {
            (waiter.done)(Err(closed(&waiter.limit)));
        }
    }

    fn counted(&self, lines: &Lines) {
        self.count.store(lines.by_key.len(), Ordering::SeqCst);
    }

    #[cfg(test)]
    pub(crate) fn waiting(&self) -> usize {
        lock(&self.lines).by_key.values().map(|line| line.waiters.len()).sum()
    }
}

impl Line {
    fn without(&mut self, id: u64) -> Option<Waiter> {
        let at = self.waiters.iter().position(|waiter| waiter.id == id)?;
        self.changed = true;
        self.waiters.remove(at)
    }
}

impl Waiter {
    /// The nanoseconds of the rate its requests take.
    fn cost(&self) -> i64 {
        self.limit.cost(self.n)
    }
}

fn closed(limit: &RateLimit) -> Error {
    reasons::STORE_CLOSED.error(limit.scope.shown())
}

/// Serves a line on the store's pool: from an alarm, which must not block, or
/// a caller that leaves, whose thread may be an executor's.
pub(super) fn serve_soon(kv: &Arc<Kv>, place: Place) {
    // a store that closed answered every line
    let Ok(pool) = kv.store().and_then(|store| Pool::of(&store)) else { return };
    let kv = Arc::clone(kv);
    pool.run(Box::new(move || kv.turns().serve(&place)));
}

/// Has the line served as `turn` comes by the store's clock.
fn alarm(limit: &RateLimit, place: &Place, turn: SystemTime) -> Option<Set> {
    let store = limit.scope.kv.store().ok()?;
    let left = turn.duration_since(store.now()).unwrap_or_default().min(LONGEST_SLEEP);
    let (kv, place) = (Arc::downgrade(&limit.scope.kv), place.clone());
    Some(store.timer().at(Instant::now() + left, move |rang| {
        if let Some(kv) = kv.upgrade().filter(|_| rang == Rang::Due) {
            serve_soon(&kv, place);
        }
    }))
}

/// A wait on a copy: a thread of its own asks the file's home each time the
/// answer before said to come back, until `until`. The home knows the lines of
/// its own callers alone, so those who wait on copies pass in no promised
/// order.
#[cfg(feature = "replication")]
pub(super) fn wait_at_home(limit: RateLimit, key: String, (n, until): (u64, SystemTime), done: Done) -> Waiting {
    let (stop, stopped) = mpsc::channel();
    std::thread::spawn(move || {
        let answered = ask_home(&limit, &key, (n, until), &stopped);
        done(answered.map(|answer| Turn::of(answer, None)));
    });
    Waiting::AtHome { _stop: stop }
}

#[cfg(feature = "replication")]
fn ask_home(
    limit: &RateLimit,
    key: &str,
    (n, until): (u64, SystemTime),
    stopped: &mpsc::Receiver<()>,
) -> Result<Allowance> {
    loop {
        let answer = limit.allow_n(key, n)?;
        let Some(again) = answer.retry_at.filter(|at| !answer.ok && *at <= until) else {
            return Ok(answer);
        };
        let left = again.duration_since(limit.scope.kv.clock().now()).unwrap_or_default();
        if stopped.recv_timeout(left.max(Duration::from_millis(1))) != Err(mpsc::RecvTimeoutError::Timeout) {
            return Err(Error::new(ErrorKind::Cancelled, "its caller waits no more").within(limit.scope.shown_key(key)));
        }
    }
}

impl fmt::Debug for Turns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Turns({} lines)", self.count.load(Ordering::SeqCst))
    }
}

#[cfg(test)]
#[path = "turns_tests.rs"]
mod tests;
