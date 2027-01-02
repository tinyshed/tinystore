use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::allowance::Allowance;
use super::buffer::{Buffer, Change, Live};
use super::path::Key;
use super::scope::{Kind, Scope};
use crate::clock::from_unix_millis;
use crate::engine::Home;
use crate::polled;
use crate::{Error, Result, Store, When, unix_millis, unix_nanos};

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
        let shown = || self.scope.shown_key(&key);
        if n == 0 {
            return Err(Error::invalid("no requests at once: ask for one at least").within(shown()));
        }
        let asked = i64::try_from(n).ok().filter(|&n| n <= self.burst).ok_or_else(|| {
            Error::invalid(format!("{n} requests at once, past a burst of {}", self.burst)).within(shown())
        })?;
        let path = self.scope.path(&key)?;
        let now = self.scope.kv.clock().now();
        let step = |live: Option<Live>| {
            let (allowance, next) = self.answer(Due::of(live), now, asked);
            let change = if allowance.ok { Change::Set(Due { at: next, paused: None }.kept()) } else { Change::Leave };
            Ok((change, allowance))
        };
        self.buffer.step(&self.scope.kv, &path, unix_millis(now), step).map_err(|error| error.within(shown()))
    }

    /// Whether one request of `key` would pass now, using nothing.
    pub fn peek(&self, key: impl Key) -> Result<Allowance> {
        let key = key.text();
        let path = self.scope.path(&key)?;
        let now = self.scope.kv.clock().now();
        let live = self.buffer.get(&self.scope.kv, &path, unix_millis(now));
        let live = live.map_err(|error| error.within(self.scope.shown_key(&key)))?;
        Ok(self.answer(Due::of(live), now, 1).0)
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
struct Due {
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
