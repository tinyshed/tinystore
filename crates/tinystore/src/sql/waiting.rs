//! What comes as commits make it, for a thread that waits: a live query's
//! changes and a log's entries. Each is read only once the one before it was
//! taken, so that a slow reader holds its place and nothing more.

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::{Error, ErrorKind, Result};

/// How long what is walked as an iterator waits at a time for the next.
const PATIENCE: Duration = Duration::from_secs(60);

/// What wakes a reader: there may be something to take, or the store closes.
/// It waits for nothing.
pub(crate) type Waker = Arc<dyn Fn() + Send + Sync>;

/// What gives its items as they come, to whoever waits on a thread, in a
/// future or over a connection, and waits for nothing itself.
pub(crate) trait Source: Send {
    type Item;

    /// The next item, when there is one; otherwise `waker` is called once
    /// there may be. `Closed` once the store closes.
    fn take(&mut self, waker: &Waker) -> Option<Result<Self::Item>>;
}

/// A source a thread waits on.
pub(crate) struct Waiting<S> {
    /// None once it ended.
    source: Option<S>,
    signal: Arc<Signal>,
    waker: Waker,
}

/// What a thread that waits sleeps on.
#[derive(Default)]
struct Signal {
    rung: Mutex<bool>,
    changed: Condvar,
}

impl Signal {
    fn ring(&self) {
        *self.rung.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_all();
    }

    /// Waits until it was rung, `until` at the latest; says whether it was.
    fn wait(&self, until: Option<Instant>) -> bool {
        let mut rung = self.rung.lock().unwrap_or_else(PoisonError::into_inner);
        while !std::mem::take(&mut *rung) {
            let Some(until) = until else {
                rung = self.changed.wait(rung).unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            rung = self.changed.wait_timeout(rung, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }
}

impl<S: Source> Waiting<S> {
    pub(crate) fn on(source: S) -> Waiting<S> {
        let signal = Arc::new(Signal::default());
        let woken = Arc::clone(&signal);
        Waiting { source: Some(source), signal, waker: Arc::new(move || woken.ring()) }
    }

    #[cfg(test)]
    pub(crate) fn source(&self) -> Option<&S> {
        self.source.as_ref()
    }

    /// The next item, waiting up to `wait` for it: none when nothing came in
    /// that time, and `Closed` once the store has closed.
    pub(crate) fn next_within(&mut self, wait: Duration) -> Result<Option<S::Item>> {
        // a wait past what an instant holds waits without end
        let until = Instant::now().checked_add(wait);
        let Some(source) = &mut self.source else {
            return Err(Error::closed("a reader that ended"));
        };
        loop {
            match source.take(&self.waker) {
                Some(Ok(item)) => return Ok(Some(item)),
                Some(Err(error)) => {
                    self.source = None;
                    return Err(error);
                }
                None if self.signal.wait(until) => {}
                None => return Ok(None),
            }
        }
    }

    /// The next item, as long as it takes; none once the store closed or a
    /// failure was given.
    pub(crate) fn next(&mut self) -> Option<Result<S::Item>> {
        while self.source.is_some() {
            match self.next_within(PATIENCE) {
                Ok(Some(item)) => return Some(Ok(item)),
                Ok(None) => {}
                Err(error) if error.kind() == ErrorKind::Closed => return None,
                Err(error) => return Some(Err(error)),
            }
        }
        None
    }
}
