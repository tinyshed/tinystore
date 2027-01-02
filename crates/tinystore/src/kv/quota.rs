use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use super::allowance::{Allowance, Window as WindowUse};
use super::bucket::Work;
use super::cells;
use super::engine::{Revision, next_version};
use super::path::Key;
use super::scope::{Kind, Scope};
use super::value::Raw;
use crate::calendar::{Calendar, LocalUnit};
use crate::clock::{from_unix_millis, millis};
use crate::engine::Home;
use crate::sqlite::Tx;
use crate::{Error, Result, Store, unix_millis};

/// The windows one quota counts.
const MOST_WINDOWS: usize = 8;

/// The most a key's row of windows adds to a commit.
const ROW: usize = 2 << 10;

/// A quota being opened: its name and its windows.
#[must_use = "a quota opens with open()"]
pub struct QuotaBuilder {
    store: Store,
    name: String,
    windows: Vec<Window>,
}

impl Store {
    /// Uses a key may make in windows that each reset on their own, in the
    /// store's kv.db: `store.quota("ai").window("daily", 100, DAY)`.
    pub fn quota(&self, name: &str) -> QuotaBuilder {
        QuotaBuilder { store: self.clone(), name: name.to_owned(), windows: Vec::new() }
    }
}

impl QuotaBuilder {
    /// Lets a key use up to `limit` every `span` from its first use. A name is
    /// a lowercase letter, then up to 31 of them, digits and '_'; a quota has
    /// one to eight windows.
    pub fn window(mut self, name: &str, limit: u64, span: Duration) -> Self {
        self.windows.push(Window { name: name.to_owned(), limit, lasts: Lasts::Span(millis(span)) });
        self
    }

    /// Lets a key use up to `limit` every local day, week or month in `zone`,
    /// an IANA name: every key's window resets at the same local midnight,
    /// `.calendar("daily", 1000, Calendar::Day, "Europe/Moscow")`. A day is 23
    /// or 25 hours on the days the clock moves, and a week begins on Monday.
    /// It is named and counted among the quota's windows as
    /// [`window`](QuotaBuilder::window)'s are.
    pub fn calendar(mut self, name: &str, limit: u64, unit: Calendar, zone: &str) -> Self {
        let lasts = Lasts::Calendar(LocalUnit::new(unit, zone));
        self.windows.push(Window { name: name.to_owned(), limit, lasts });
        self
    }

    /// The builder with a window another node passed on.
    #[cfg(feature = "replication")]
    pub(crate) fn passed(mut self, window: Window) -> Self {
        self.windows.push(window);
        self
    }

    pub fn open(self) -> Result<Quota> {
        check_windows(&self.windows).map_err(|error| error.within(format!("kv quota {}", self.name)))?;
        let least = self.windows.iter().map(|window| window.limit).min().unwrap_or(0);
        let scope = Scope::open(&Home::Store(self.store.clone()), &self.name, Kind::Quota)?;
        Ok(Quota { scope, windows: self.windows.into(), least })
    }
}

/// Uses a key may make in each of its windows, such as 100 messages every five
/// hours and 300 a week, counted by one `allow`.
///
/// A window starts at a key's first use after the last one ended and lasts its
/// span, so each key resets on its own:
///
/// ```text
/// window("session", 100, 5 h): first use 13:42 → resets at 18:42;
///                              a use at 19:07 starts the next, which resets at 00:07
/// ```
///
/// A window of a calendar is the local day, week or month itself, and resets
/// for every key as it ends.
///
/// An `allow` counts in every window or in none, in one durable write: two
/// quotas asked one after the other would leave the first counted when the
/// second refused.
pub struct Quota {
    pub(crate) scope: Scope,
    windows: Arc<[Window]>,
    /// The smallest limit, past which a use never passes.
    least: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct Window {
    pub(crate) name: String,
    pub(crate) limit: u64,
    pub(crate) lasts: Lasts,
}

/// How long a window lasts.
#[derive(Clone, Debug)]
pub(crate) enum Lasts {
    /// Milliseconds from a key's first use.
    Span(i64),
    /// The local day, week or month the use is in.
    Calendar(LocalUnit),
}

/// What a use does that one of its windows has no room for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Past {
    Refused,
    Counted,
}

/// What a key's row keeps: each window's use and when it resets, in unix
/// milliseconds, by the window's name.
type Held = BTreeMap<String, (u64, i64)>;

/// The windows a use was counted in: when each resets, in unix milliseconds,
/// by its name.
pub(crate) type Counted = BTreeMap<String, i64>;

impl Quota {
    /// The same quota seen from the branch `owner` names under this one, whose
    /// keys are counted apart.
    pub fn under(&self, owner: impl Key) -> Quota {
        Quota { scope: self.scope.under(owner), windows: Arc::clone(&self.windows), least: self.least }
    }

    /// Uses one of each of `key`'s windows, or none when one has no room left.
    /// `retry_at` is when the windows that refused reset.
    pub fn allow(&self, key: impl Key) -> Result<Allowance> {
        self.allow_n(key, 1)
    }

    /// Uses `n` of each of `key`'s windows at once, or none when one has no
    /// room for `n`. More than a window's limit never passes, and is `Invalid`.
    pub fn allow_n(&self, key: impl Key, n: u64) -> Result<Allowance> {
        let key = key.text();
        #[cfg(feature = "replication")]
        if self.scope.kv.file().is_copy() {
            return super::forward::allowance(&self.pass_on(&key, &super::forward::Call::Allow(n))?);
        }
        self.scope.write(&key, ROW, self.allow_work(&key, n)?)
    }

    /// `allow_n` without waiting: `done` gets the allowance once its commit ends.
    #[cfg(any(feature = "wire", feature = "async"))]
    pub(crate) fn allow_n_then(&self, key: &str, n: u64, done: impl FnOnce(Result<Allowance>) + Send + 'static) {
        #[cfg(feature = "replication")]
        if self.scope.kv.file().is_copy() {
            let (quota, key) = (self.clone(), key.to_owned());
            std::thread::spawn(move || done(quota.allow_n(key, n)));
            return;
        }
        self.scope.submit_made(key, ROW, self.allow_work(key, n), done);
    }

    fn allow_work(&self, key: &str, n: u64) -> Result<impl Work<Allowance> + use<>> {
        if n == 0 {
            return Err(Error::invalid("none at once: ask for one at least").within(self.scope.shown_key(key)));
        }
        if n > self.least {
            let message = format!("{n} at once, past the smallest window's limit of {}", self.least);
            return Err(Error::invalid(message).within(self.scope.shown_key(key)));
        }
        self.count_work(key, n, Past::Refused)
    }

    /// Counts `n` uses in each of `key`'s windows, past their limits too: a
    /// cost known once the work is done, and spent whatever was left. The
    /// answer is how the key stands after it, its `ok` whether one use more
    /// would pass: past a limit the next `allow` is refused until that window
    /// resets. `n` may be 0, which counts nothing.
    ///
    /// ```no_run
    /// # fn call_the_model() -> u64 { 250 }
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// use tinystore::Calendar;
    ///
    /// let tokens = store.quota("tokens").calendar("daily", 1000, Calendar::Day, "Europe/Moscow").open()?;
    /// if tokens.peek("team-1")?.ok {
    ///     let used = call_the_model();
    ///     tokens.charge("team-1", used)?;
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn charge(&self, key: impl Key, n: u64) -> Result<Allowance> {
        let key = key.text();
        #[cfg(feature = "replication")]
        if self.scope.kv.file().is_copy() {
            return super::forward::allowance(&self.pass_on(&key, &super::forward::Call::Charge(n))?);
        }
        self.scope.write(&key, ROW, self.count_work(&key, n, Past::Counted)?)
    }

    /// `charge` without waiting: `done` gets how the key stands once its
    /// commit ends.
    #[cfg(any(feature = "wire", feature = "async"))]
    pub(crate) fn charge_then(&self, key: &str, n: u64, done: impl FnOnce(Result<Allowance>) + Send + 'static) {
        #[cfg(feature = "replication")]
        if self.scope.kv.file().is_copy() {
            let (quota, key) = (self.clone(), key.to_owned());
            std::thread::spawn(move || done(quota.charge(key, n)));
            return;
        }
        self.scope.submit_made(key, ROW, self.count_work(key, n, Past::Counted), done);
    }

    /// Counts `n` uses of `key` in every window; those past a limit are
    /// counted or refused as `past` says, and a refused use writes nothing.
    fn count_work(&self, key: &str, n: u64, past: Past) -> Result<impl Work<Allowance> + use<>> {
        let now = self.scope.now();
        let (id, path, windows) = (self.scope.id, self.scope.path(key)?, Arc::clone(&self.windows));
        Ok(move |tx: &Tx<'_>, revision: &Revision| {
            let (held, spill) = held(tx, id, &path, now)?;
            let mut standing = standing(&windows, &held, now)?;
            let full = without_room(&standing, n.max(1));
            if n == 0 || (past == Past::Refused && !full.is_empty()) {
                return Ok(answer(&standing, &full));
            }
            standing.iter_mut().for_each(|window| window.count(n));
            keep(tx, revision, (id, &path), &next(&standing), spill)?;
            let full = match past {
                Past::Refused => Vec::new(),
                Past::Counted => without_room(&standing, 1),
            };
            Ok(answer(&standing, &full))
        })
    }

    /// `key`'s windows, using nothing: `ok` says whether one more use would
    /// pass now.
    pub fn peek(&self, key: impl Key) -> Result<Allowance> {
        let key = key.text();
        let (id, path, now) = (self.scope.id, self.scope.path(&key)?, self.scope.now());
        let (held, _) = self.scope.read(&key, |connection| held(connection, id, &path, now))?;
        let standing = standing(&self.windows, &held, now).map_err(|error| error.within(self.scope.shown_key(&key)))?;
        Ok(answer(&standing, &without_room(&standing, 1)))
    }

    /// Gives one use back to each of `key`'s windows as they are now: one
    /// counted before a window reset is taken from the new window's uses,
    /// where there are any. `refund_n` takes the answer it gives back.
    pub fn refund(&self, key: impl Key) -> Result<()> {
        self.refund_n(key, 1, None)
    }

    /// Gives `n` uses back, never below nothing. Given `of`, the answer of the
    /// `allow` or the `charge` that counted them, it gives them to the windows
    /// they were counted in, and leaves alone one that reset since; with
    /// `None`, to the windows as they are now.
    ///
    /// ```no_run
    /// # fn call_the_model() -> u64 { 250 }
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// # let tokens = store.quota("tokens").window("daily", 1000, std::time::Duration::from_secs(86_400)).open()?;
    /// let held = tokens.allow_n("team-1", 400)?; // the most the call may cost
    /// if held.ok {
    ///     let used = call_the_model();
    ///     tokens.refund_n("team-1", 400 - used, &held)?;
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn refund_n<'a>(&self, key: impl Key, n: u64, of: impl Into<Option<&'a Allowance>>) -> Result<()> {
        let counted = self.counted_in(of.into())?;
        self.refund_counted(&key.text(), n, counted)
    }

    /// Gives `n` uses back to the windows `counted` names, or to all of them.
    pub(super) fn refund_counted(&self, key: &str, n: u64, counted: Option<Counted>) -> Result<()> {
        #[cfg(feature = "replication")]
        if self.scope.kv.file().is_copy() {
            return self.pass_on(key, &super::forward::Call::Refund { n, counted }).map(drop);
        }
        self.scope.write(key, ROW, self.refund_work(key, n, counted)?)
    }

    /// `refund_n` without waiting for its commit.
    #[cfg(any(feature = "wire", feature = "async"))]
    pub(crate) fn refund_n_then(
        &self,
        key: &str,
        (n, of): (u64, Option<&Allowance>),
        done: impl FnOnce(Result<()>) + Send + 'static,
    ) {
        #[cfg(feature = "replication")]
        if self.scope.kv.file().is_copy() {
            let (quota, key, of) = (self.clone(), key.to_owned(), of.cloned());
            std::thread::spawn(move || done(quota.refund_n(key, n, of.as_ref())));
            return;
        }
        let work = self.counted_in(of).and_then(|counted| self.refund_work(key, n, counted));
        self.scope.submit_made(key, ROW, work, done);
    }

    /// The windows an answer's uses were counted in, as `refund_n` takes it.
    fn counted_in(&self, of: Option<&Allowance>) -> Result<Option<Counted>> {
        let Some(answer) = of else { return Ok(None) };
        if answer.windows.is_empty() {
            let message = "a refund of an answer without windows: give it what the quota's allow or charge answered";
            return Err(Error::invalid(message).within(self.scope.shown()));
        }
        let started = answer.windows.iter().filter_map(|window| Some((window.name.clone(), window.resets_at?)));
        Ok(Some(started.map(|(name, resets)| (name, unix_millis(resets))).collect()))
    }

    fn refund_work(&self, key: &str, n: u64, counted: Option<Counted>) -> Result<impl Work<()> + use<>> {
        let now = self.scope.now();
        let (id, path) = (self.scope.id, self.scope.path(key)?);
        Ok(move |tx: &Tx<'_>, revision: &Revision| {
            let (held, spill) = held(tx, id, &path, now)?;
            let gets_back = |name: &str, resets: i64| match &counted {
                // by the time the answer shows, which holds a window that never ends at the last one there is
                Some(counted) => counted.get(name) == Some(&unix_millis(from_unix_millis(resets))),
                None => true,
            };
            let next: Held = held
                .into_iter()
                .filter(|(_, (_, resets))| *resets > now)
                .map(|(name, (used, resets))| {
                    let n = if gets_back(&name, resets) { n } else { 0 };
                    (name, (used.saturating_sub(n), resets))
                })
                .collect();
            if next.is_empty() {
                return Ok(());
            }
            keep(tx, revision, (id, &path), &next, spill)
        })
    }

    /// Forgets `key`'s windows, so that its next use starts each anew.
    pub fn reset(&self, key: impl Key) -> Result<()> {
        let key = key.text();
        #[cfg(feature = "replication")]
        if self.scope.kv.file().is_copy() {
            return self.pass_on(&key, &super::forward::Call::Reset).map(drop);
        }
        self.scope.write(&key, 0, self.reset_work(&key)?)
    }

    /// `reset` without waiting for its commit.
    #[cfg(any(feature = "wire", feature = "async"))]
    pub(crate) fn reset_then(&self, key: &str, done: impl FnOnce(Result<()>) + Send + 'static) {
        #[cfg(feature = "replication")]
        if self.scope.kv.file().is_copy() {
            let (quota, key) = (self.clone(), key.to_owned());
            std::thread::spawn(move || done(quota.reset(key)));
            return;
        }
        self.scope.submit_made(key, 0, self.reset_work(key), done);
    }

    /// Passes a call on `key` to the home of the copy the quota's file is.
    #[cfg(feature = "replication")]
    fn pass_on(&self, key: &str, call: &super::forward::Call) -> Result<Vec<u8>> {
        let handle =
            super::forward::Handle::Quota { name: self.scope.name().to_owned(), windows: self.windows.to_vec() };
        self.scope.pass_on(&handle, key, call)
    }

    fn reset_work(&self, key: &str) -> Result<impl Work<()> + use<>> {
        let now = self.scope.now();
        let (id, path) = (self.scope.id, self.scope.path(key)?);
        Ok(move |tx: &Tx<'_>, _: &Revision| match cells::current(tx, id, &path, now)? {
            Some(current) => cells::remove(tx, id, &path, current.spill),
            None => Ok(()),
        })
    }
}

impl Clone for Quota {
    fn clone(&self) -> Self {
        Quota { scope: self.scope.clone(), windows: Arc::clone(&self.windows), least: self.least }
    }
}

impl fmt::Debug for Quota {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Quota({:?})", self.scope)
    }
}

impl fmt::Debug for QuotaBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "QuotaBuilder({})", self.name)
    }
}

/// A window as a key stands in it: what it used, and when it resets, 0 for a
/// span not started.
struct Standing<'a> {
    window: &'a Window,
    used: u64,
    resets: i64,
    /// When the window resets that a use starts now.
    would_reset: i64,
}

impl Standing<'_> {
    fn has_room_for(&self, n: u64) -> bool {
        self.used.checked_add(n).is_some_and(|total| total <= self.window.limit)
    }

    /// Counts `n` uses, a window not started starting now.
    fn count(&mut self, n: u64) {
        self.used = self.used.saturating_add(n);
        if self.resets == 0 {
            self.resets = self.would_reset;
        }
    }

    fn left(&self) -> u64 {
        self.window.limit.saturating_sub(self.used)
    }
}

/// The algorithm: where a key stands in each window at `now`, a window whose
/// reset has come being one not started. Uses pass when every window has room
/// for them, and are then counted in each.
///
/// ```text
/// session 100 a 5 h, weekly 300 a 7 d; used 37 and 300 → weekly refuses: nothing
/// is counted, and retry_at is weekly's reset
/// ```
fn standing<'a>(windows: &'a [Window], held: &Held, now: i64) -> Result<Vec<Standing<'a>>> {
    windows.iter().map(|window| stands(window, held.get(&window.name).copied(), now)).collect()
}

fn stands<'a>(window: &'a Window, held: Option<(u64, i64)>, now: i64) -> Result<Standing<'a>> {
    let running = held.filter(|(_, resets)| *resets > now);
    Ok(match &window.lasts {
        Lasts::Span(span) => {
            let (used, resets) = running.unwrap_or((0, 0));
            Standing { window, used, resets, would_reset: now.saturating_add(*span) }
        }
        Lasts::Calendar(unit) => {
            let ends = unit.end_of(now)?;
            // one that resets later than this unit ends was counted when the window was another, a span
            // or a longer unit, and would keep its uses past the midnight they are promised to go at
            let (used, resets) = running.filter(|(_, resets)| *resets <= ends).unwrap_or((0, ends));
            Standing { window, used, resets, would_reset: ends }
        }
    })
}

/// When each window resets that has no room for `n` uses more.
fn without_room(standing: &[Standing<'_>], n: u64) -> Vec<i64> {
    standing.iter().filter(|window| !window.has_room_for(n)).map(|window| window.resets).collect()
}

/// How a key stands, its uses refused by the windows `full` names the resets of.
fn answer(standing: &[Standing<'_>], full: &[i64]) -> Allowance {
    Allowance {
        ok: full.is_empty(),
        left: standing.iter().map(Standing::left).min().unwrap_or(0),
        retry_at: full.iter().copied().max().map(from_unix_millis),
        windows: standing.iter().map(shown).collect(),
    }
}

fn shown(standing: &Standing<'_>) -> WindowUse {
    WindowUse {
        name: standing.window.name.clone(),
        used: standing.used,
        limit: standing.window.limit,
        left: standing.left(),
        resets_at: (standing.resets != 0).then(|| from_unix_millis(standing.resets)),
    }
}

/// What a key's row keeps once its windows stand so.
fn next(standing: &[Standing<'_>]) -> Held {
    standing.iter().map(|window| (window.window.name.clone(), (window.used, window.resets))).collect()
}

/// What a key's row keeps of its windows, nothing for a key not used or one
/// whose windows all ended, and the row its value spilled to, which a write
/// replaces.
fn held(connection: &rusqlite::Connection, id: i64, path: &[u8], now: i64) -> Result<(Held, Option<i64>)> {
    let spill = cells::current(connection, id, path, now)?.and_then(|current| current.spill);
    let Some(cell) = cells::live(connection, id, path, now)? else {
        return Ok((Held::new(), spill));
    };
    let Raw::Bytes(bytes) = cell.raw else {
        return Err(Error::corrupt("a quota's row is not the windows it wrote"));
    };
    let held =
        serde_json::from_slice(&bytes).map_err(|_| Error::corrupt("a quota's row is not the windows it wrote"))?;
    Ok((held, spill))
}

/// Writes a key's windows, the row expiring as the last of them resets.
fn keep(tx: &Tx<'_>, revision: &Revision, (id, path): (i64, &[u8]), next: &Held, spill: Option<i64>) -> Result<()> {
    let row = serde_json::to_vec(next).map_err(|error| Error::internal(format!("a quota's row: {error}")))?;
    let expires = next.values().map(|(_, resets)| *resets).max();
    let version = next_version(revision, tx)?;
    cells::put(tx, id, path, (version, expires), &Raw::Bytes(row), spill)
}

fn check_windows(windows: &[Window]) -> Result<()> {
    if windows.is_empty() || windows.len() > MOST_WINDOWS {
        return Err(Error::invalid(format!("{} windows, not one to {MOST_WINDOWS}", windows.len())));
    }
    for (index, window) in windows.iter().enumerate() {
        check_window(window)?;
        if windows[..index].iter().any(|before| before.name == window.name) {
            return Err(Error::invalid(format!("two windows named {:?}", window.name)));
        }
    }
    Ok(())
}

fn check_window(window: &Window) -> Result<()> {
    let bytes = window.name.as_bytes();
    let named = bytes.first().is_some_and(u8::is_ascii_lowercase)
        && bytes.len() <= 32
        && bytes.iter().all(|&byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
    if !named {
        return Err(Error::invalid(format!(
            "a window's name is a lowercase letter, then up to 31 of them, digits and '_', not {:?}",
            window.name
        )));
    }
    let named = |error: Error| error.within(format!("window {:?}", window.name));
    if window.limit == 0 {
        return Err(named(Error::invalid("a limit of 0, which lets nothing through")));
    }
    match &window.lasts {
        Lasts::Span(span) if *span < 1 => Err(named(Error::invalid("a span shorter than a millisecond"))),
        Lasts::Span(_) => Ok(()),
        Lasts::Calendar(unit) => unit.check().map_err(named),
    }
}

#[cfg(test)]
#[path = "quota_tests.rs"]
mod tests;
