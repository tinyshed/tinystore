use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime};

use super::allowance::Allowance;
use super::buffer::{Buffer, Change, Live};
use super::path::Key;
use super::scope::{Kind, Scope};
#[cfg(feature = "replication")]
use super::turns;
use super::turns::{Done, Turn, Waiting};
use crate::clock::from_unix_millis;
use crate::engine::Home;
use crate::polled;
use crate::{Error, Result, Store, When, cancel, reasons, sqlite, unix_millis, unix_nanos};

/// How often a rate limit's times reach kv.db, and so what a crash forgets.
const FLUSH: Duration = Duration::from_secs(1);

/// A rate limit being opened: its name, its rate and its burst.
#[must_use = "a rate limit opens with open()"]
pub struct RateLimitBuilder {
    store: Store,
    name: String,
    rate: Option<(u64, Duration)>,
    burst: Option<u64>,
}

impl Store {
    /// Requests let through at a steady rate a key, with room for a burst, in
    /// the store's kv.db: `store.rate_limit("api").rate(100, Duration::from_secs(1))`.
    pub fn rate_limit(&self, name: &str) -> RateLimitBuilder {
        RateLimitBuilder { store: self.clone(), name: name.to_owned(), rate: None, burst: None }
    }
}

impl RateLimitBuilder {
    /// Lets `count` requests a key through every `per`.
    pub fn rate(mut self, count: u64, per: Duration) -> Self {
        self.rate = Some((count, per));
        self
    }

    /// How many requests may pass at once before the rate holds the next; the
    /// rate's count unless said.
    pub fn burst(mut self, burst: u64) -> Self {
        self.burst = Some(burst);
        self
    }

    pub fn open(self) -> Result<RateLimit> {
        let (interval, burst) =
            check_rate(self.rate, self.burst).map_err(|error| error.within(format!("kv rate limit {}", self.name)))?;
        let scope = Scope::open(&Home::Store(self.store.clone()), &self.name, Kind::RateLimit)?;
        let buffer =
            scope.kv.buffer(scope.id, Some(FLUSH), &scope.shown()).map_err(|error| error.within(scope.shown()))?;
        let buffer = buffer.ok_or_else(|| Error::internal("a rate limit without its memory").within(scope.shown()))?;
        Ok(RateLimit { scope, buffer, interval, burst })
    }
}

/// Requests let through at a steady rate a key, with room for a burst.
///
/// It is the generic cell rate algorithm: a key holds one time, when its next
/// request is due, so no window has an edge that lets twice the rate through,
/// and a key costs one number.
///
/// ```text
/// rate(3, 3 s), burst 3: three pass at once, and the fourth may pass 1 s later
/// ```
///
/// The times live in memory and reach kv.db every second and at close: a
/// crash forgets at most the last second, which lets at most one burst more
/// through. A key whose time has come is as one never seen.
///
/// A service that answers `429` says when to come back, and `pause` tells
/// every caller that shares the key:
///
/// ```no_run
/// # use std::time::Duration;
/// # fn main() -> tinystore::Result<()> {
/// # let store = tinystore::Store::open("data", Default::default())?;
/// let api = store.rate_limit("remote").rate(20, Duration::from_secs(1)).open()?;
/// if api.allow("account-1")?.ok {
///     // the service answered 429, retry-after: 60
///     api.pause("account-1", Duration::from_secs(60))?;
/// }
/// assert!(!api.allow("account-1")?.ok); // until then, whoever asks
/// # Ok(())
/// # }
/// ```
///
/// A caller that would sleep until `retry_at` waits for its turn instead,
/// `api.key("account-1").wait(Duration::from_secs(10)).allow()`: who came
/// first goes first.
pub struct RateLimit {
    pub(crate) scope: Scope,
    pub(crate) buffer: Arc<Buffer>,
    /// The nanoseconds one request takes of the rate.
    interval: i64,
    burst: i64,
}

impl RateLimit {
    /// The same rate limit seen from the branch `owner` names under this one,
    /// whose keys are counted apart.
    pub fn under(&self, owner: impl Key) -> RateLimit {
        RateLimit { scope: self.scope.under(owner), ..self.clone() }
    }

    /// Asks for one request of `key`.
    pub fn allow(&self, key: impl Key) -> Result<Allowance> {
        self.allow_n(key, 1)
    }

    /// Asks for `n` requests of `key` at once: all of them pass or none does.
    /// More than the burst never passes, and is `Invalid`.
    pub fn allow_n(&self, key: impl Key, n: u64) -> Result<Allowance> {
        let key = key.text();
        #[cfg(feature = "replication")]
        if self.scope.kv.file().is_copy() {
            return super::forward::allowance(&self.pass_on(&key, &super::forward::Call::Allow(n))?);
        }
        let (path, n) = self.asked(&key, n)?;
        let passes = match self.scope.kv.turns().ahead(self.scope.id, &path) {
            Some(ahead) => self.behind(&path, ahead, n),
            None => self.take(&path, n),
        };
        passes.map_err(|error| error.within(self.scope.shown_key(&key)))
    }

    /// A key, for an `allow` that waits for its turn.
    pub fn key(&self, key: impl Key) -> RateLimitKey<'_> {
        RateLimitKey { limit: self, key: key.text().into_owned(), wait: Duration::ZERO }
    }

    /// The path of `key` and the requests asked of it, refused when they can
    /// never pass.
    fn asked(&self, key: &str, n: u64) -> Result<(Vec<u8>, i64)> {
        let refused = |message: String| Error::invalid(message).within(self.scope.shown_key(key));
        if n == 0 {
            return Err(refused("no requests at once: ask for one at least".to_owned()));
        }
        let asked = i64::try_from(n).ok().filter(|&n| n <= self.burst);
        let asked = asked.ok_or_else(|| refused(format!("{n} requests at once, past a burst of {}", self.burst)))?;
        Ok((self.scope.path(key)?, asked))
    }

    /// Takes `n` requests of the key at `path` if they pass now, whoever waits
    /// for them.
    pub(super) fn take(&self, path: &[u8], n: i64) -> Result<Allowance> {
        let now = self.scope.kv.clock().now();
        let step = |live: Option<Live>| {
            let (allowance, next) = self.answer(Due::of(live), now, n);
            let change = if allowance.ok { Change::Set(Due { at: next, paused: None }.kept()) } else { Change::Leave };
            Ok((change, allowance))
        };
        self.buffer.step(&self.scope.kv, path, unix_millis(now), step)
    }

    /// The refusal of `n` requests that came after those in line, which take
    /// `ahead` nanoseconds of the rate first.
    fn behind(&self, path: &[u8], ahead: i64, n: i64) -> Result<Allowance> {
        let (due, now) = self.due(path)?;
        Ok(Allowance::refused_until(self.turn(due, now, ahead, n)))
    }

    /// When the next request of the key at `path` is due, and the time now.
    pub(super) fn due(&self, path: &[u8]) -> Result<(Due, SystemTime)> {
        let now = self.scope.kv.clock().now();
        Ok((Due::of(self.buffer.get(&self.scope.kv, path, unix_millis(now))?), now))
    }

    /// Gives back `n` requests of the key at `path` that passed for a caller
    /// gone before it heard so. A key paused meanwhile keeps its pause as it
    /// is.
    pub(super) fn give_back(&self, path: &[u8], n: i64) {
        let now = self.scope.kv.clock().now();
        let step = |live: Option<Live>| {
            let due = Due::of(live);
            let at = due.at.saturating_sub(self.cost(n));
            let change = match due.paused {
                None if live.is_some() && at > unix_nanos(now) => Change::Set(Due { at, paused: None }.kept()),
                None if live.is_some() => Change::Remove,
                _ => Change::Leave,
            };
            Ok((change, ()))
        };
        // a step that fails leaves them used, as a caller that took them would
        if self.buffer.step(&self.scope.kv, path, unix_millis(now), step).is_ok() {
            self.scope.kv.turns().changed(&self.scope.kv, path, self.scope.id);
        }
    }

    /// Asks for `n` requests of `key` and waits for its turn, `wait` at most,
    /// on no thread of the store's: `done` is given the answer, a refusal
    /// too, unless what this returns was dropped first. On a copy a thread
    /// waits for the home's answers.
    pub(crate) fn wait_turn(&self, key: &str, n: u64, wait: Duration, done: Done) -> Option<Waiting> {
        let (path, asked) = match self.may_wait(key, n) {
            Ok(asked) => asked,
            Err(refused) => {
                done(Err(refused));
                return None;
            }
        };
        let now = self.scope.kv.clock().now();
        let until = now.checked_add(wait).unwrap_or_else(|| from_unix_millis(i64::MAX));
        #[cfg(feature = "replication")]
        if self.scope.kv.file().is_copy() {
            return Some(turns::wait_at_home(self.clone(), key.to_owned(), (n, until), done));
        }
        let shown = self.scope.shown_key(key);
        let named = Box::new(move |turn: Result<Turn>| done(turn.map_err(|error| error.within(shown))));
        Some(self.scope.kv.turns().join(self, path, (asked, until), named))
    }

    /// What a wait for `n` requests of `key` asks, refused inside a transaction.
    fn may_wait(&self, key: &str, n: u64) -> Result<(Vec<u8>, i64)> {
        if sqlite::in_a_transaction() {
            let why = "a wait for a turn inside a transaction would keep its writer meanwhile";
            return Err(reasons::TX_SLOW_CALL.error(why).within(self.scope.shown_key(key)));
        }
        self.asked(key, n)
    }

    /// Whether one request of `key` would pass now, using nothing.
    pub fn peek(&self, key: impl Key) -> Result<Allowance> {
        let key = key.text();
        let path = self.scope.path(&key)?;
        let stands = match self.scope.kv.turns().ahead(self.scope.id, &path) {
            Some(ahead) => self.behind(&path, ahead, 1),
            None => self.due(&path).map(|(due, now)| self.answer(due, now, 1).0),
        };
        stands.map_err(|error| error.within(self.scope.shown_key(&key)))
    }

    /// Lets no request of `key` through before `until`, a time or a span from
    /// now, whoever asks: what a service that answered `429` asked for. As it
    /// ends one request passes, and the next ones at the rate.
    ///
    /// A pause only grows: a shorter one changes nothing, and `reset` ends it.
    /// It is on disk when this returns, where the limit's own times wait for
    /// the next flush. Its end is kept in whole milliseconds, rounded up.
    pub fn pause(&self, key: impl Key, until: impl Into<When>) -> Result<()> {
        let (key, until) = (key.text(), in_whole_millis(until.into()));
        #[cfg(feature = "replication")]
        if self.scope.kv.file().is_copy() {
            return self.pass_on(&key, &super::forward::Call::Pause(until)).map(drop);
        }
        let named = |error: Error| error.within(self.scope.shown_key(&key));
        let path = self.scope.path(&key)?;
        let now = self.scope.kv.clock().now();
        let pause = self.pause_until(until, now).map_err(named)?;
        // the write below waits for its commit, so a poll leaves the whole call to the pool
        polled::may_wait(|| "a pause, on disk as it returns".to_owned()).map_err(named)?;
        let step = |live: Option<Live>| {
            let longer = Due::of(live).paused_longer(pause).filter(|_| from_unix_millis(pause.until) > now);
            Ok((longer.map_or(Change::Leave, |due| Change::Set(due.kept())), ()))
        };
        self.buffer.step(&self.scope.kv, &path, unix_millis(now), step).map_err(named)?;
        // those in line hear of it now, not as their turn would have come
        self.scope.kv.turns().changed(&self.scope.kv, &path, self.scope.id);
        // after a pause that changed nothing too: the longer one it found may still be on its way to the disk
        self.buffer.write_now(&self.scope.kv, &path).map_err(named)
    }

    /// The pause `until` asks for, and when this limit's next request is due
    /// so that one passes as it ends: a whole burst later, less the one.
    fn pause_until(&self, until: When, now: SystemTime) -> Result<Pause> {
        let ends = match until {
            When::After(span) => now.checked_add(span),
            When::At(time) => Some(time),
        };
        let due = ends.and_then(|ends| {
            let until = millis_after(unix_nanos(ends));
            let due = until.checked_mul(NANOS_A_MILLI)?.checked_add((self.burst - 1) * self.interval)?;
            Some(Pause { until, due })
        });
        due.ok_or_else(|| Error::invalid("a pause past the year 2262, which is past what a time holds"))
    }

    /// Forgets `key`'s requests and ends its pause, so that its next one has
    /// the whole burst.
    pub fn reset(&self, key: impl Key) -> Result<()> {
        let key = key.text();
        #[cfg(feature = "replication")]
        if self.scope.kv.file().is_copy() {
            return self.pass_on(&key, &super::forward::Call::Reset).map(drop);
        }
        let path = self.scope.path(&key)?;
        let now = unix_millis(self.scope.kv.clock().now());
        let named = |error: Error| error.within(self.scope.shown_key(&key));
        let step = |live: Option<Live>| {
            let paused = Due::of(live).paused.is_some_and(|until| until > now);
            if paused {
                // its end is written below, which a poll leaves to the pool
                polled::may_wait(|| "a pause's end, on disk as it returns".to_owned())?;
            }
            Ok((if live.is_some() { Change::Remove } else { Change::Leave }, paused))
        };
        let paused = self.buffer.step(&self.scope.kv, &path, now, step).map_err(named)?;
        self.scope.kv.turns().changed(&self.scope.kv, &path, self.scope.id);
        // a pause is on disk, and one that came back after a crash would hold the key for as long as it had left
        if paused { self.buffer.write_now(&self.scope.kv, &path).map_err(named) } else { Ok(()) }
    }

    /// Whether the rate limit's file is a copy, whose `allow`, `pause` and
    /// `reset` pass on to its home and wait for its answer.
    #[cfg(feature = "async")]
    pub(crate) fn on_a_copy(&self) -> bool {
        #[cfg(feature = "replication")]
        return self.scope.kv.file().is_copy();
        #[cfg(not(feature = "replication"))]
        false
    }

    /// Passes a call on `key` to the home of the copy the rate limit's file is:
    /// one limit for every node, decided where its file is written.
    #[cfg(feature = "replication")]
    fn pass_on(&self, key: &str, call: &super::forward::Call) -> Result<Vec<u8>> {
        let handle = super::forward::Handle::RateLimit {
            name: self.scope.name().to_owned(),
            interval: self.interval,
            burst: self.burst,
        };
        self.scope.pass_on(&handle, key, call)
    }

    /// What `n` requests are answered: the algorithm's answer, and none before
    /// the key's pause ends, whatever rate and burst it was paused at.
    fn answer(&self, due: Due, now: SystemTime, n: i64) -> (Allowance, i64) {
        let (allowance, next) = self.decide(due.at, now, n);
        match due.paused.map(from_unix_millis).filter(|&until| until > now) {
            Some(until) => {
                let retry_at = allowance.retry_at.max(Some(until));
                (Allowance { ok: false, left: 0, retry_at, windows: Vec::new() }, due.at)
            }
            None => (allowance, next),
        }
    }

    /// When `n` requests pass that come after others which take `ahead`
    /// nanoseconds of the rate first, now at the earliest and no earlier than
    /// the key's pause ends.
    pub(super) fn turn(&self, due: Due, now: SystemTime, ahead: i64, n: i64) -> SystemTime {
        let nanos = unix_nanos(now);
        let taken = due.at.max(nanos).saturating_add(ahead).saturating_add(self.cost(n));
        let left = taken.saturating_sub(self.cost(self.burst)).saturating_sub(nanos);
        let passes = now + Duration::from_nanos(u64::try_from(left).unwrap_or(0));
        due.paused.map_or(passes, |until| passes.max(from_unix_millis(until)))
    }

    /// The nanoseconds of the rate that `n` requests take.
    pub(super) fn cost(&self, n: i64) -> i64 {
        n * self.interval
    }

    /// The algorithm: `due` is when the key's next request is due, in unix
    /// nanoseconds, 0 for a key never seen or long quiet. Requests pass when,
    /// taken, they leave the key due no later than a burst from now.
    ///
    /// ```text
    /// interval 10 ms, burst 3, now 0, due 0:     next 10 ms ≤ 30 ms → ok, 2 left
    ///                          now 0, due 30 ms: next 40 ms > 30 ms → retry at 10 ms
    /// ```
    fn decide(&self, due: i64, now: SystemTime, n: i64) -> (Allowance, i64) {
        let nanos = unix_nanos(now);
        let start = due.max(nanos);
        // `due` is what the file holds, and a damaged one may be any number
        let (next, limit) = (start.saturating_add(n * self.interval), nanos + self.burst * self.interval);
        if next > limit {
            let wait = Duration::from_nanos((next - limit).unsigned_abs());
            // `due` past the limit, a rate changed between opens or a clock moved back, leaves none.
            let left = ((limit - start).max(0) / self.interval).unsigned_abs();
            return (Allowance { ok: false, left, retry_at: Some(now + wait), windows: Vec::new() }, due);
        }
        let left = ((limit - next) / self.interval).unsigned_abs();
        (Allowance { ok: true, left, retry_at: None, windows: Vec::new() }, next)
    }
}

/// A key of a rate limit, for an `allow` that waits for its turn.
#[must_use = "a key is asked with allow() or allow_n()"]
pub struct RateLimitKey<'a> {
    limit: &'a RateLimit,
    key: String,
    wait: Duration,
}

impl RateLimitKey<'_> {
    /// How long the call waits for its turn; not at all unless said. Who came
    /// first goes first, whichever process of the store it came from, and an
    /// `allow` that does not wait is refused while others do. One whose turn
    /// cannot come within the wait, as when the key is paused for longer, is
    /// refused at once, its `retry_at` saying when to come back.
    ///
    /// ```no_run
    /// # use std::time::Duration;
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// let api = store.rate_limit("remote").rate(20, Duration::from_secs(1)).open()?;
    /// if api.key("account-1").wait(Duration::from_secs(10)).allow()?.ok {
    ///     // call the service
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// A [`CancellationToken`](crate::CancellationToken) around the call ends
    /// the wait, and a caller gone uses nothing. Inside a transaction, which
    /// would keep its writer meanwhile, a wait is `Invalid`. On a node that
    /// copies kv.db those who wait ask its home again as their turns come, in
    /// no promised order.
    pub fn wait(mut self, wait: Duration) -> Self {
        self.wait = wait;
        self
    }

    /// Asks for one request of the key.
    pub fn allow(self) -> Result<Allowance> {
        self.allow_n(1)
    }

    /// Asks for `n` requests of the key at once: all of them pass or none
    /// does. More than the burst never passes, and is `Invalid`.
    pub fn allow_n(self, n: u64) -> Result<Allowance> {
        if self.wait.is_zero() {
            return self.limit.allow_n(&*self.key, n);
        }
        let waits = || format!("{}: a wait for its turn", self.limit.scope.shown_key(&self.key));
        polled::may_wait(waits)?;
        cancel::check(waits)?;
        let (told, answers) = mpsc::channel();
        let cancelled = told.clone();
        let _given = cancel::on_cancel(move || drop(cancelled.send(None)));
        let done = Box::new(move |turn| drop(told.send(Some(turn))));
        let _waiting = self.limit.wait_turn(&self.key, n, self.wait, done);
        loop {
            // a token's timeout wakes nobody, so the wait ends with it
            let answered = match cancel::deadline() {
                Some(at) => answers.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => answers.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match answered {
                Ok(Some(turn)) => return turn.and_then(Turn::take),
                Ok(None) | Err(RecvTimeoutError::Timeout) => cancel::check(waits)?,
                Err(RecvTimeoutError::Disconnected) => return Err(reasons::STORE_CLOSED.error(waits())),
            }
        }
    }

    /// The limit, the key and the wait of a call the async API makes.
    #[cfg(feature = "async")]
    pub(crate) fn into_parts(self) -> (RateLimit, String, Duration) {
        (self.limit.clone(), self.key, self.wait)
    }
}

impl fmt::Debug for RateLimitKey<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.limit.scope.shown_key(&self.key))
    }
}

impl Clone for RateLimit {
    fn clone(&self) -> Self {
        RateLimit {
            scope: self.scope.clone(),
            buffer: Arc::clone(&self.buffer),
            interval: self.interval,
            burst: self.burst,
        }
    }
}

impl fmt::Debug for RateLimit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RateLimit({:?})", self.scope)
    }
}

impl fmt::Debug for RateLimitBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RateLimitBuilder({})", self.name)
    }
}

/// The nanoseconds a request takes and the burst, refused when they are no
/// rate, or a burst would pass what a time holds.
fn check_rate(rate: Option<(u64, Duration)>, burst: Option<u64>) -> Result<(i64, i64)> {
    let Some((count, per)) = rate else {
        return Err(Error::invalid("a rate limit needs a rate: .rate(100, Duration::from_secs(1))"));
    };
    let per_nanos = i64::try_from(per.as_nanos()).unwrap_or(i64::MAX);
    let count_most = i64::try_from(count).unwrap_or(i64::MAX);
    if count == 0 || per.is_zero() {
        return Err(Error::invalid("a rate of at least one request every positive span"));
    }
    if per_nanos < count_most {
        return Err(Error::invalid(format!("a rate of {count} every {per:?} is past one a nanosecond")));
    }
    let interval = per_nanos / count_most;
    let burst = i64::try_from(burst.unwrap_or(count)).unwrap_or(i64::MAX);
    if burst < 1 {
        return Err(Error::invalid("a burst of 0"));
    }
    if burst > i64::MAX / 4 / interval {
        return Err(Error::invalid(format!("a burst of {burst} at {interval} ns a request is past what a time holds")));
    }
    Ok((interval, burst))
}

const NANOS_A_MILLI: i64 = 1_000_000;

/// A pause's end as a counter and a message keep it: no earlier than asked.
fn in_whole_millis(until: When) -> When {
    match until {
        When::At(time) => When::At(from_unix_millis(millis_after(unix_nanos(time)))),
        When::After(span) => When::After(span),
    }
}

/// A pause asked of a limit: its end in unix milliseconds, and when the key's
/// next request is due for it in unix nanoseconds.
#[derive(Clone, Copy, Debug)]
struct Pause {
    until: i64,
    due: i64,
}

/// What a key's counter holds of a rate limit: when its next request is due,
/// in unix nanoseconds, 0 for a key never seen or long quiet, and until when
/// it is paused, in unix milliseconds.
///
/// The counter's value is the due time, and its expiry that time in whole
/// milliseconds. A pause moves the due time far enough that one request passes
/// as it ends, which is all a release without pauses needs to read. That
/// distance is the limit's burst, so that a limit opened with another rate or
/// burst could not tell the pause's end from the due time alone: the counter
/// outlives its due time by as long as the pause ends before it, and a
/// millisecond.
///
/// ```text
/// due 14:05:19                          expires 14:05:19
/// due 14:05:19, paused until 14:05:00   expires 14:05:38.001
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Due {
    at: i64,
    paused: Option<i64>,
}

impl Due {
    /// Reads a counter. One a damaged file holds may be any two numbers.
    fn of(live: Option<Live>) -> Due {
        let Some(Live { value: at, expires }) = live else {
            return Due { at: 0, paused: None };
        };
        let due = millis_after(at);
        let outlives = expires.map_or(0, |expires| expires.saturating_sub(due));
        Due { at, paused: (outlives > 0).then(|| due.saturating_sub(outlives - 1)) }
    }

    fn kept(self) -> Live {
        let due = millis_after(self.at);
        let expires = self.paused.map_or(due, |until| due + (due - until) + 1);
        Live { value: self.at, expires: Some(expires) }
    }

    /// This key paused for `pause`; none when it is paused as long already.
    fn paused_longer(self, pause: Pause) -> Option<Due> {
        let grows = self.paused.is_none_or(|until| until < pause.until);
        grows.then(|| Due { at: self.at.max(pause.due), paused: Some(pause.until) })
    }
}

/// A time in unix nanoseconds as an expiry: the first millisecond at or after it.
fn millis_after(nanos: i64) -> i64 {
    nanos.div_euclid(NANOS_A_MILLI) + i64::from(nanos.rem_euclid(NANOS_A_MILLI) != 0)
}

#[cfg(test)]
#[path = "rate_limit_tests.rs"]
mod tests;
