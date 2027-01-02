//! Who runs a key's function and who waits for it. A waiter is a callback
//! rather than a blocked thread, so that a client on an event loop waits
//! without holding one of the store's threads.
//!
//! A run holds its key until it ends, or until its time is over: a function
//! that hangs then gives its key and its place to the next, and what it
//! answers later is nobody's.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::{Asking, Input};
use crate::Error;
use crate::limits::WAITING_BUILDS;
use crate::sync::lock;

/// What names a key within its set.
pub(crate) trait Path: Clone + Eq + Hash {}

impl<P: Clone + Eq + Hash> Path for P {}

/// What a caller that waits is called with.
pub(crate) type Waiter<P, T> = Box<dyn FnOnce(End<P, T>) + Send>;

/// What the end of a run is to a caller that waited.
pub(crate) enum End<P: Path, T> {
    /// It is to look again: what the run kept, if anything, is there to read.
    Again,
    /// What the run told of its end.
    Told(Arc<T>),
    /// Its turn came among the runs of its set: the run is its own.
    Yours(Mine<P, T>),
}

/// Whether an answer made from the second input is one for a caller that asks
/// with the first, either none where nobody named it:
///
/// | Asked with | Made from | `once`, by [`unless_another`] | `getOrCreate`, by [`only_the_same`] |
/// |------------|-----------|-------------------------------|-------------------------------------|
/// | none       | any       | yes                           | yes                                 |
/// | A          | A         | yes                           | yes                                 |
/// | A          | B         | no                            | no                                  |
/// | A          | none      | yes                           | no                                  |
///
/// A key's work is done once, so an answer that does not say its input is the
/// key's all the same. A file can be made again, so one that does not say it
/// is made again rather than taken for what it may not be.
pub(crate) type Counts = fn(asked: Option<Input>, made_from: Option<Input>) -> bool;

#[cfg(feature = "kv")]
pub(crate) fn unless_another(asked: Option<Input>, made_from: Option<Input>) -> bool {
    asked.is_none() || made_from.is_none() || asked == made_from
}

#[cfg(feature = "blobs")]
pub(crate) fn only_the_same(asked: Option<Input>, made_from: Option<Input>) -> bool {
    asked.is_none() || asked == made_from
}

/// How many functions of one set run at once, every caller's counted, and how
/// many more may wait for their turn; any number when none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bound {
    pub(crate) concurrency: usize,
    pub(crate) max_waiting: Option<usize>,
}

/// How a caller's claim of a key came out.
pub(crate) enum Claim<P: Path, T> {
    Yours(Mine<P, T>),
    /// Another run holds the key, or with [`Queued`] the run waits its turn.
    Waiting(Option<Queued<P, T>>),
    /// The caller is inside the key's own run, and would wait for itself.
    Itself,
    /// As many runs wait as may.
    Full(Error),
}

/// A key: its set's number and its path in it.
type Key<P> = (i64, P);

/// The keys whose function runs now, and those whose run waits its turn.
pub(crate) struct Runs<P: Path, T> {
    table: Mutex<Table<P, T>>,
    counts: Counts,
}

struct Table<P: Path, T> {
    /// The run of each key, running or waiting its turn.
    held: HashMap<Key<P>, Run<P, T>>,
    sets: HashMap<i64, Set<P, T>>,
    /// No run's time is over before this, unix milliseconds, so that a claim
    /// looks at every run only when one may be.
    over_from: i64,
}

struct Run<P: Path, T> {
    number: u64,
    input: Option<Input>,
    /// Until when it holds its key, unix milliseconds.
    until: i64,
    waiters: Vec<(Option<Input>, Waiter<P, T>)>,
}

/// The runs of one set: those under way, each with until when it has its
/// place, and those that wait for one, the first come first.
struct Set<P: Path, T> {
    running: HashMap<u64, i64>,
    turns: VecDeque<Turn<P, T>>,
}

struct Turn<P: Path, T> {
    number: u64,
    key: Key<P>,
    concurrency: usize,
    lasts: Option<i64>,
    waiter: Waiter<P, T>,
}

/// Waiters to call once the table's lock is let go, each with its end.
type Calls<P, T> = Vec<(Waiter<P, T>, End<P, T>)>;

/// Numbers every run of the process, so that one names itself among all.
static NUMBERS: AtomicU64 = AtomicU64::new(1);

thread_local! {
    /// The runs whose function this thread runs, or polls, now.
    static INSIDE: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

/// The runs whose function the caller is in.
pub(crate) fn inside_now() -> Vec<u64> {
    INSIDE.with(|inside| inside.borrow().clone())
}

impl<P: Path, T> Runs<P, T> {
    pub(crate) fn new(counts: Counts) -> Arc<Runs<P, T>> {
        Arc::new(Runs {
            table: Mutex::new(Table { held: HashMap::new(), sets: HashMap::new(), over_from: i64::MAX }),
            counts,
        })
    }

    /// Whether an answer made from `made_from` is one for a call asking with
    /// `asked`.
    pub(crate) fn counts(&self, asked: Option<Input>, made_from: Option<Input>) -> bool {
        (self.counts)(asked, made_from)
    }

    /// Claims `key`, or keeps `waiter` for the end of the run that holds it,
    /// or for this run's turn among its set's.
    pub(crate) fn claim(self: &Arc<Self>, key: Key<P>, asking: &Asking, now: i64, waiter: Waiter<P, T>) -> Claim<P, T> {
        let mut calls = Vec::new();
        let claimed = {
            let mut table = lock(&self.table);
            self.end_lapsed(&mut table, now, &mut calls);
            match table.held.get_mut(&key) {
                Some(run) if asking.inside.contains(&run.number) => Claim::Itself,
                Some(run) => {
                    run.waiters.push((asking.input, waiter));
                    Claim::Waiting(None)
                }
                None => self.start_or_queue(&mut table, key, asking, waiter),
            }
        };
        call(calls);
        claimed
    }

    fn start_or_queue(
        self: &Arc<Self>,
        table: &mut Table<P, T>,
        key: Key<P>,
        asking: &Asking,
        waiter: Waiter<P, T>,
    ) -> Claim<P, T> {
        let set = table.sets.entry(key.0).or_insert_with(Set::new);
        let Some(bound) = asking.bound.filter(|bound| set.running.len() >= bound.concurrency) else {
            return Claim::Yours(self.hold(table, key, asking));
        };
        if let Some(most) = bound.max_waiting.filter(|most| set.turns.len() >= *most) {
            let why = format!("{} runs at once and {most} waiting, as many as may", bound.concurrency);
            return Claim::Full(WAITING_BUILDS.at(most as u64).refuse(most as u64 + 1, why));
        }
        let number = NUMBERS.fetch_add(1, Ordering::Relaxed);
        let (concurrency, lasts) = (bound.concurrency, asking.lasts);
        set.turns.push_back(Turn { number, key: key.clone(), concurrency, lasts, waiter });
        let run = Run { number, input: asking.input, until: i64::MAX, waiters: Vec::new() };
        table.held.insert(key.clone(), run);
        Claim::Waiting(Some(Queued { runs: Arc::clone(self), key, number }))
    }

    /// Claims `key` for a caller that waits for nothing: none while a run
    /// holds it, or its set has no room for one now.
    pub(crate) fn claim_free(self: &Arc<Self>, key: Key<P>, asking: &Asking, now: i64) -> Option<Mine<P, T>> {
        let mut calls = Vec::new();
        let claimed = {
            let mut table = lock(&self.table);
            self.end_lapsed(&mut table, now, &mut calls);
            let running = table.sets.get(&key.0).map_or(0, |set| set.running.len());
            let room = asking.bound.is_none_or(|bound| running < bound.concurrency);
            (room && !table.held.contains_key(&key)).then(|| self.hold(&mut table, key, asking))
        };
        call(calls);
        claimed.inspect(|mine| mine.start(now))
    }

    fn hold(self: &Arc<Self>, table: &mut Table<P, T>, key: Key<P>, asking: &Asking) -> Mine<P, T> {
        let number = NUMBERS.fetch_add(1, Ordering::Relaxed);
        table.sets.entry(key.0).or_insert_with(Set::new).running.insert(number, i64::MAX);
        let run = Run { number, input: asking.input, until: i64::MAX, waiters: Vec::new() };
        table.held.insert(key.clone(), run);
        Mine { runs: Arc::clone(self), key, number, lasts: asking.lasts, told: None }
    }

    /// Whether a run holds `key` at `now`.
    pub(crate) fn is_held(&self, key: &Key<P>, now: i64) -> bool {
        lock(&self.table).held.get(key).is_some_and(|run| run.until > now)
    }

    /// What the run that holds `key` is made from; none when none holds it.
    #[cfg(feature = "kv")]
    pub(crate) fn input_of(&self, key: &Key<P>) -> Option<Option<Input>> {
        lock(&self.table).held.get(key).map(|run| run.input)
    }

    /// Whether the run that holds `key` at `now` is `number`.
    #[cfg(any(feature = "blobs", test))]
    pub(crate) fn is_held_by(&self, key: &Key<P>, number: u64, now: i64) -> bool {
        lock(&self.table).held.get(key).is_some_and(|run| run.number == number && run.until > now)
    }

    /// Ends the run of `key`: it keeps nothing, and those that waited for it,
    /// and it for its turn, look again.
    #[cfg(feature = "blobs")]
    pub(crate) fn end(&self, key: &Key<P>) {
        let mut calls = Vec::new();
        lock(&self.table).end(key, &mut calls);
        call(calls);
    }

    /// Ends the run of every key `ended` names, as [`Runs::end`] does one.
    #[cfg(feature = "blobs")]
    pub(crate) fn end_each(&self, ended: impl Fn(&Key<P>) -> bool) {
        let mut calls = Vec::new();
        {
            let mut table = lock(&self.table);
            let keys: Vec<Key<P>> = table.held.keys().filter(|key| ended(key)).cloned().collect();
            for key in keys {
                table.end(&key, &mut calls);
            }
        }
        call(calls);
    }

    /// Ends the runs whose time is over at `now`, whose places go to those
    /// that wait for one: what a claim does, and the store in the background
    /// for the calls that wait while none comes.
    #[cfg(any(feature = "blobs", test))]
    pub(crate) fn end_over(self: &Arc<Self>, now: i64) {
        let mut calls = Vec::new();
        self.end_lapsed(&mut lock(&self.table), now, &mut calls);
        call(calls);
    }

    fn end_lapsed(self: &Arc<Self>, table: &mut Table<P, T>, now: i64, calls: &mut Calls<P, T>) {
        if now < table.over_from {
            return;
        }
        let over: Vec<Key<P>> =
            table.held.iter().filter(|(_, run)| run.until <= now).map(|(key, _)| key.clone()).collect();
        for key in &over {
            table.end(key, calls);
        }
        let sets: Vec<i64> = table.sets.iter().filter(|(_, set)| set.holds_over(now)).map(|(set, _)| *set).collect();
        for set in sets {
            if let Some(set) = table.sets.get_mut(&set) {
                set.running.retain(|_, until| *until > now);
            }
            self.give_places(table, set, calls);
        }
        let held = table.held.values().map(|run| run.until);
        let places = table.sets.values().flat_map(|set| set.running.values().copied());
        table.over_from = held.chain(places).min().unwrap_or(i64::MAX);
    }

    /// Gives the free places of a set to the runs that wait for one.
    fn give_places(self: &Arc<Self>, table: &mut Table<P, T>, set: i64, calls: &mut Calls<P, T>) {
        let Some(runs) = table.sets.get_mut(&set) else { return };
        while runs.turns.front().is_some_and(|turn| runs.running.len() < turn.concurrency) {
            let Some(Turn { number, key, lasts, waiter, .. }) = runs.turns.pop_front() else { break };
            runs.running.insert(number, i64::MAX);
            let mine = Mine { runs: Arc::clone(self), key, number, lasts, told: None };
            calls.push((waiter, End::Yours(mine)));
        }
        if runs.running.is_empty() && runs.turns.is_empty() {
            table.sets.remove(&set);
        }
    }

    /// How many keys a run holds, and how many callers wait for one of them.
    #[cfg(test)]
    pub(crate) fn under_way(&self) -> (usize, usize) {
        let table = lock(&self.table);
        (table.held.len(), table.held.values().map(|run| run.waiters.len()).sum())
    }

    /// How many runs of `set` wait their turn.
    #[cfg(test)]
    pub(crate) fn turns(&self, set: i64) -> usize {
        lock(&self.table).sets.get(&set).map_or(0, |set| set.turns.len())
    }
}

impl<P: Path, T> Table<P, T> {
    /// Ends the run of `key`, its turn too when it waits for one; its place
    /// stays its own while its function goes on.
    fn end(&mut self, key: &Key<P>, calls: &mut Calls<P, T>) {
        let Some(run) = self.held.remove(key) else { return };
        calls.extend(run.waiters.into_iter().map(|(_, waiter)| (waiter, End::Again)));
        if let Some(turn) = self.sets.get_mut(&key.0).and_then(|set| set.take_turn(run.number)) {
            calls.push((turn.waiter, End::Again));
        }
    }
}

impl<P: Path, T> Set<P, T> {
    fn new() -> Set<P, T> {
        Set { running: HashMap::new(), turns: VecDeque::new() }
    }

    fn holds_over(&self, now: i64) -> bool {
        self.running.values().any(|until| *until <= now)
    }

    fn take_turn(&mut self, number: u64) -> Option<Turn<P, T>> {
        let at = self.turns.iter().position(|turn| turn.number == number)?;
        self.turns.remove(at)
    }
}

fn call<P: Path, T>(calls: Calls<P, T>) {
    for (waiter, end) in calls {
        waiter(end);
    }
}

impl<P: Path, T> fmt::Debug for Runs<P, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Runs({} under way)", lock(&self.table).held.len())
    }
}

/// A run that is the caller's; dropped, a panic's unwinding included, it lets
/// its key and its place go and calls everyone who waited for it.
pub(crate) struct Mine<P: Path, T> {
    runs: Arc<Runs<P, T>>,
    key: Key<P>,
    number: u64,
    lasts: Option<i64>,
    told: Option<T>,
}

impl<P: Path, T> Mine<P, T> {
    /// Counts the run's time from `now`, as its function starts.
    pub(super) fn start(&self, now: i64) {
        let Some(lasts) = self.lasts else { return };
        let until = now.saturating_add(lasts);
        let mut table = lock(&self.runs.table);
        table.over_from = table.over_from.min(until);
        if let Some(run) = table.held.get_mut(&self.key).filter(|run| run.number == self.number) {
            run.until = until;
        }
        if let Some(place) = table.sets.get_mut(&self.key.0).and_then(|set| set.running.get_mut(&self.number)) {
            *place = until;
        }
    }

    #[cfg(any(feature = "blobs", test))]
    pub(crate) fn number(&self) -> u64 {
        self.number
    }

    /// Tells those that waited for the run what it came to, as it ends: what
    /// it kept they read, so this is what it could not keep, or its failure.
    /// One that asked with an input it does not answer looks again.
    pub(crate) fn tell(&mut self, told: T) {
        self.told = Some(told);
    }

    /// Runs `work`, the run's function or a poll of it, on this thread: a call
    /// of its key made inside is refused rather than wait for itself. A task
    /// has no thread of its own, so the mark lasts one poll.
    pub(crate) fn inside<R>(&self, work: impl FnOnce() -> R) -> R {
        INSIDE.with(|inside| inside.borrow_mut().push(self.number));
        let _out = Outside;
        work()
    }
}

/// Takes a run's mark off its thread as its function returns or unwinds.
struct Outside;

impl Drop for Outside {
    fn drop(&mut self) {
        INSIDE.with(|inside| inside.borrow_mut().pop());
    }
}

impl<P: Path, T> Drop for Mine<P, T> {
    fn drop(&mut self) {
        let mut calls = Vec::new();
        {
            let mut table = lock(&self.runs.table);
            let told = self.told.take().map(Arc::new);
            if table.held.get(&self.key).is_some_and(|run| run.number == self.number)
                && let Some(run) = table.held.remove(&self.key)
            {
                let end = |asked| match &told {
                    Some(told) if self.runs.counts(asked, run.input) => End::Told(Arc::clone(told)),
                    _ => End::Again,
                };
                calls.extend(run.waiters.into_iter().map(|(asked, waiter)| (waiter, end(asked))));
            }
            if let Some(set) = table.sets.get_mut(&self.key.0) {
                set.running.remove(&self.number);
            }
            self.runs.give_places(&mut table, self.key.0, &mut calls);
        }
        call(calls);
    }
}

impl<P: Path, T> fmt::Debug for Mine<P, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Mine({})", self.number)
    }
}

/// A run that waits its turn; dropped before it came, the run leaves the line
/// and its key goes, and whoever waited for it looks again.
pub(crate) struct Queued<P: Path, T> {
    runs: Arc<Runs<P, T>>,
    key: Key<P>,
    number: u64,
}

impl<P: Path, T> Drop for Queued<P, T> {
    fn drop(&mut self) {
        let mut calls = Vec::new();
        {
            let mut table = lock(&self.runs.table);
            let waits =
                table.sets.get(&self.key.0).is_some_and(|set| set.turns.iter().any(|turn| turn.number == self.number));
            if waits {
                table.end(&self.key, &mut calls);
                self.runs.give_places(&mut table, self.key.0, &mut calls);
            }
        }
        call(calls);
    }
}

impl<P: Path, T> fmt::Debug for Queued<P, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Queued({})", self.number)
    }
}
