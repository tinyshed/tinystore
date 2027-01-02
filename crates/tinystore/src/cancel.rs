//! Stopping the reads a call makes, from outside the thread that makes them.
//!
//! [`CancellationToken::run`] puts its token in the scope of the thread that
//! runs the call, and every read the call makes on that thread looks at it:
//!
//! | where the read is              | what stops it                                                   |
//! |--------------------------------|-----------------------------------------------------------------|
//! | before it takes a reader       | the read looks at the tokens first                              |
//! | waiting for a reader or memory | `cancel` wakes the thread, which leaves the line                |
//! | in a statement                 | `cancel` interrupts the reader; a timeout, the progress handler |
//! | decoding what it read          | metrics looks between series, records before each page          |
//!
//! A reader's progress handler reads the tokens of the thread that steps its
//! statement, which is the thread whose call it is, every [`STEPS`] of
//! SQLite's steps.
//!
//! SQLite's interrupt stops whatever its connection runs at that moment, so a
//! read gives its reader to the tokens only from its first statement to its
//! last, and a token interrupts under the lock the read takes back its reader
//! with: an interrupt never reaches the next read the reader serves. One that
//! lands after the read's last statement is lost harmlessly, since SQLite
//! clears it when a statement starts while none of the connection runs, as
//! the reader's next one does. For the same reason one that lands just before
//! a statement starts is lost to that statement, which the progress handler
//! then stops at its first look.

use std::cell::RefCell;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::sync::lock;
#[cfg(feature = "store")]
use crate::{Error, ErrorKind, Result};

/// How many of SQLite's steps a reader runs between two looks at its call's
/// tokens: a look reads a thread-local, and a thousand steps take
/// microseconds.
#[cfg(feature = "store")]
pub(crate) const STEPS: std::ffi::c_int = 1000;

/// Stops the reads of a call from another thread, at once or after a
/// timeout: a read under way stops, gives its reader back and fails
/// `Cancelled`, and one that has not started fails before it takes one.
///
/// The token stops what [`run`](CancellationToken::run) runs, on its thread:
///
/// ```no_run
/// # use std::time::Duration;
/// # fn main() -> tinystore::Result<()> {
/// # let store = tinystore::Store::open("data", Default::default())?;
/// # let db = store.database("app").open()?;
/// use tinystore::CancellationToken;
///
/// let token = CancellationToken::new();
/// let counting = std::thread::spawn({
///     let (db, token) = (db.clone(), token.clone());
///     move || token.run(|| db.scalar::<i64>("select count(*) from events"))
/// });
/// token.cancel(); // the visitor left: the count stops with `Cancelled`, its reader back
///
/// let timed = CancellationToken::timeout(Duration::from_secs(2));
/// let total: i64 = timed.run(|| db.scalar("select count(*) from events"))?;
/// # Ok(())
/// # }
/// ```
///
/// Only reads stop: a write runs to its end, and so does a read inside a
/// transaction, which its own bound stops. Clones share the token.
///
/// A program built with `mcp` and no store has no reads to stop: there the
/// token is what an MCP tool's handler asks
/// [`is_cancelled`](CancellationToken::is_cancelled).
#[derive(Clone)]
pub struct CancellationToken {
    inner: Arc<Inner>,
}

struct Inner {
    cancelled: AtomicBool,
    /// When the token stops by itself, and the timeout that said so.
    timeout: Option<(Instant, Duration)>,
    /// What stops the reads under the token now: a reader to interrupt, a
    /// thread waiting for one to wake.
    stops: Mutex<Stops>,
}

#[derive(Default)]
struct Stops {
    #[cfg(feature = "store")]
    next: u64,
    each: Vec<(u64, Stop)>,
}

/// What one read under way does when its token is cancelled. It runs under
/// the token's lock, so it must not take the token's lock nor wait.
type Stop = Arc<dyn Fn() + Send + Sync>;

thread_local! {
    /// The tokens of the call this thread runs, the innermost last.
    static SCOPE: RefCell<Vec<Arc<Inner>>> = const { RefCell::new(Vec::new()) };
}

impl CancellationToken {
    pub fn new() -> Self {
        Self::stopping_at(None)
    }

    /// A token that stops its reads once `after` has passed since it was
    /// made, or earlier when it is cancelled.
    ///
    /// A timeout is read as a statement runs and as a read waits; a statement
    /// SQLite runs as one step, as a `count(*)` of a whole table, finishes that
    /// step first, where `cancel` stops it at once.
    pub fn timeout(after: Duration) -> Self {
        Self::stopping_at(Instant::now().checked_add(after).map(|at| (at, after)))
    }

    fn stopping_at(timeout: Option<(Instant, Duration)>) -> Self {
        let inner = Inner { cancelled: AtomicBool::new(false), timeout, stops: Mutex::default() };
        Self { inner: Arc::new(inner) }
    }

    /// Stops the reads under the token now and from now on.
    pub fn cancel(&self) {
        if self.inner.cancelled.swap(true, Ordering::SeqCst) {
            return;
        }
        let stops = lock(&self.inner.stops);
        for (_, stop) in &stops.each {
            stop();
        }
    }

    /// Whether the token was cancelled or its timeout passed.
    pub fn is_cancelled(&self) -> bool {
        self.inner.stopped()
    }

    /// Runs `call` on this thread with the token over every read it makes:
    /// once the token is cancelled, each read under way fails `Cancelled` and
    /// each one after it fails before it starts. Tokens nest: a read stops
    /// when any token around it does.
    pub fn run<T>(&self, call: impl FnOnce() -> T) -> T {
        let _scope = Scope::enter(Arc::clone(&self.inner));
        call()
    }

    /// The token of the call this thread runs, the innermost, for work that
    /// stops by itself, as the function that builds a file: one nobody cancels
    /// outside of any. Code it calls on another thread takes the token along.
    ///
    /// ```
    /// use tinystore::CancellationToken;
    ///
    /// let token = CancellationToken::new();
    /// token.cancel();
    /// assert!(token.run(|| CancellationToken::current().is_cancelled()));
    /// assert!(!CancellationToken::current().is_cancelled());
    /// ```
    pub fn current() -> CancellationToken {
        let innermost = SCOPE.with(|scope| scope.try_borrow().ok().and_then(|scope| scope.last().map(Arc::clone)));
        innermost.map_or_else(CancellationToken::new, |inner| CancellationToken { inner })
    }

    /// Runs `stop` when the token is cancelled, until what this returns is
    /// dropped; not as its timeout passes, which wakes nobody.
    #[cfg(all(feature = "async", feature = "blobs"))]
    pub(crate) fn when_cancelled(&self, stop: impl Fn() + Send + Sync + 'static) -> Given {
        let id = self.inner.add(Arc::new(stop));
        Given { stops: vec![(Arc::clone(&self.inner), id)] }
    }

    /// Whether `other` is a clone of this token.
    #[cfg(any(feature = "wire", feature = "mcp"))]
    fn same(&self, other: &CancellationToken) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

impl Default for CancellationToken {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for CancellationToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("CancellationToken");
        debug.field("cancelled", &self.inner.cancelled.load(Ordering::SeqCst));
        if let Some((_, after)) = self.inner.timeout {
            debug.field("timeout", &after);
        }
        debug.finish()
    }
}

/// The tokens of the calls under way, by the id a cancel names a call with: a
/// wire stream's number, an MCP request's id.
#[cfg(any(feature = "wire", feature = "mcp"))]
pub(crate) struct Tokens<K> {
    by_id: Mutex<std::collections::HashMap<K, CancellationToken>>,
}

#[cfg(any(feature = "wire", feature = "mcp"))]
impl<K: Eq + std::hash::Hash> Tokens<K> {
    /// A token for the call `id`, in place of any it had.
    pub(crate) fn start(&self, id: K) -> CancellationToken {
        let token = CancellationToken::new();
        lock(&self.by_id).insert(id, token.clone());
        token
    }

    /// Whether a call of `id` is under way.
    #[cfg(feature = "mcp")]
    pub(crate) fn holds(&self, id: &K) -> bool {
        lock(&self.by_id).contains_key(id)
    }

    /// Cancels the call `id`; nothing when none is under way.
    pub(crate) fn cancel(&self, id: &K) {
        if let Some(token) = lock(&self.by_id).get(id) {
            token.cancel();
        }
    }

    /// Lets the call `id` go, unless a call that took its id since put its
    /// own token there. A cancel looks under the same lock: it reached the
    /// token before, or finds nothing after.
    pub(crate) fn finish(&self, id: &K, token: &CancellationToken) {
        let mut by_id = lock(&self.by_id);
        if by_id.get(id).is_some_and(|kept| kept.same(token)) {
            by_id.remove(id);
        }
    }

    /// Cancels every call under way and lets them go, as a connection's end
    /// or a server's does.
    pub(crate) fn cancel_all(&self) {
        let tokens: Vec<CancellationToken> = lock(&self.by_id).drain().map(|(_, token)| token).collect();
        tokens.iter().for_each(CancellationToken::cancel);
    }
}

#[cfg(any(feature = "wire", feature = "mcp"))]
impl<K> Default for Tokens<K> {
    fn default() -> Self {
        Tokens { by_id: Mutex::default() }
    }
}

impl Inner {
    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst) || self.timeout.is_some_and(|(at, _)| Instant::now() >= at)
    }
}

#[cfg(feature = "store")]
impl Inner {
    /// Why `what` stops, when the token has stopped.
    fn refusal(&self, what: impl FnOnce() -> String) -> Option<Error> {
        if self.cancelled.load(Ordering::SeqCst) {
            return Some(Error::new(ErrorKind::Cancelled, what()));
        }
        let (at, after) = self.timeout?;
        let past = Instant::now() >= at;
        past.then(|| Error::new(ErrorKind::Cancelled, format!("{} past its timeout of {after:?}", what())))
    }

    fn add(&self, stop: Stop) -> u64 {
        let mut stops = lock(&self.stops);
        let id = stops.next;
        stops.next += 1;
        stops.each.push((id, stop));
        id
    }

    fn remove(&self, id: u64) {
        lock(&self.stops).each.retain(|(kept, _)| *kept != id);
    }
}

/// This thread's call under a token, until it is dropped.
struct Scope;

impl Scope {
    fn enter(inner: Arc<Inner>) -> Scope {
        SCOPE.with(|scope| scope.borrow_mut().push(inner));
        Scope
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        SCOPE.with(|scope| scope.borrow_mut().pop());
    }
}

/// What a read under way gave the tokens of its call, taken back when it is
/// dropped: from then on a cancel no longer reaches it.
#[cfg(feature = "store")]
pub(crate) struct Given {
    stops: Vec<(Arc<Inner>, u64)>,
}

#[cfg(feature = "store")]
impl Drop for Given {
    fn drop(&mut self) {
        for (inner, id) in &self.stops {
            inner.remove(*id);
        }
    }
}

/// The tokens of this thread's call, carried to the thread that runs a read
/// of it: an awaited read runs on the store's pool, and records reads pages
/// ahead on threads of its own, and a token the program put around the call
/// must stop the read there.
#[cfg(any(all(feature = "async", feature = "store"), feature = "records"))]
#[derive(Clone, Default)]
pub(crate) struct Captured(Vec<Arc<Inner>>);

/// This thread's tokens, to enter again on another.
#[cfg(any(all(feature = "async", feature = "store"), feature = "records"))]
pub(crate) fn captured() -> Captured {
    Captured(SCOPE.with(|scope| scope.try_borrow().map(|scope| scope.clone()).unwrap_or_default()))
}

#[cfg(any(all(feature = "async", feature = "store"), feature = "records"))]
impl Captured {
    /// Runs `call` on this thread under the captured tokens, and `own`
    /// innermost: the token of the awaited call itself, which its future's
    /// drop cancels.
    pub(crate) fn run<T>(&self, own: Option<&CancellationToken>, call: impl FnOnce() -> T) -> T {
        let tokens = self.0.iter().cloned().chain(own.map(|token| Arc::clone(&token.inner)));
        let _scopes: Vec<Scope> = tokens.map(Scope::enter).collect();
        call()
    }
}

#[cfg(any(all(feature = "async", feature = "store"), feature = "records"))]
impl fmt::Debug for Captured {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Captured({} tokens)", self.0.len())
    }
}

/// Whether this thread's call runs under a token.
#[cfg(feature = "store")]
pub(crate) fn in_scope() -> bool {
    SCOPE.with(|scope| scope.try_borrow().is_ok_and(|scope| !scope.is_empty()))
}

/// Whether a token of this thread's call has stopped: what a reader's
/// progress handler asks as SQLite steps, and true interrupts the statement.
#[cfg(feature = "store")]
pub(crate) fn stopped() -> bool {
    SCOPE.with(|scope| scope.try_borrow().is_ok_and(|scope| scope.iter().any(|inner| inner.stopped())))
}

/// Fails `what` as `Cancelled` when a token of this thread's call has
/// stopped; `what` is built only then.
#[cfg(feature = "store")]
pub(crate) fn check(what: impl FnOnce() -> String) -> Result<()> {
    let refused = SCOPE.with(|scope| {
        let scope = scope.try_borrow().ok()?;
        let stopped = scope.iter().find(|inner| inner.stopped())?;
        stopped.refusal(what)
    });
    refused.map_or(Ok(()), Err)
}

/// The soonest a token of this thread's call times out, which a read that
/// waits wakes at.
#[cfg(feature = "store")]
pub(crate) fn deadline() -> Option<Instant> {
    SCOPE.with(|scope| {
        let scope = scope.try_borrow().ok()?;
        scope.iter().filter_map(|inner| inner.timeout.map(|(at, _)| at)).min()
    })
}

/// Has every token of this thread's call run `stop` when it is cancelled,
/// until what this returns is dropped; none when the call has no token.
#[cfg(feature = "store")]
pub(crate) fn on_cancel(stop: impl Fn() + Send + Sync + 'static) -> Option<Given> {
    let scope: Vec<Arc<Inner>> = SCOPE.with(|scope| scope.try_borrow().map(|scope| scope.clone()).unwrap_or_default());
    if scope.is_empty() {
        return None;
    }
    let stop: Stop = Arc::new(stop);
    let stops = scope.into_iter().map(|inner| (Arc::clone(&inner), inner.add(Arc::clone(&stop)))).collect();
    Some(Given { stops })
}

/// A failure of `what` the call's own token caused, said as the token's:
/// SQLite's interrupt reads `interrupted`, where the caller wants to know it
/// was its cancel or its timeout.
#[cfg(feature = "store")]
pub(crate) fn named(error: Error, what: impl FnOnce() -> String) -> Error {
    if error.kind() != ErrorKind::Cancelled {
        return error;
    }
    check(what).err().unwrap_or(error)
}

#[cfg(all(test, feature = "store"))]
#[path = "cancel_tests.rs"]
mod tests;
