//! A write made at the version it read, an update of a key or of a config,
//! made again when another write came first.
//!
//! Of the callers that race on one key, one wins each commit and the others
//! try again. Tried again at once they stay in step: each commit has one
//! winner among all of them, and a caller of twenty loses ten times or more.
//! So each waits first, for a time chance picks from a window that doubles
//! with every try it lost: soon few enough try at once that most of them win.
//!
//! Nobody waits for a turn. A caller that took one could hold it while its
//! function updates the same key, and a turn says nothing to another process.
//!
//! Every SDK has the same, by the same numbers: `sdk/js/src/race.ts`,
//! `sdk/python/src/tinystore/_race.py` and `sdk/go/internal/core/race.go`.

use std::hash::{BuildHasher, RandomState};
use std::time::{Duration, Instant};

use crate::Result;

/// How long a write may go on losing. One caller wins each commit, so the
/// last of a thousand at once on a disk that takes 20 ms a commit wins within
/// it; one still losing then is among more writes than the file can take.
const PATIENCE: Duration = Duration::from_secs(30);

/// The tries it has however long they take, so that a slow function of the
/// program's is not given up on after one or two.
pub(crate) const LEAST_TRIES: u32 = 8;

/// The window doubles from 2 ms this many times at most, to 128 ms: a longer
/// one leaves the file idle between tries, and a shorter one has hundreds of
/// callers try many times each.
const DOUBLINGS: u32 = 7;

/// The tries one write has lost, and since when.
#[derive(Debug, Default)]
pub(crate) struct Race {
    lost: u32,
    since: Option<Instant>,
}

impl Race {
    /// Waits before the next try of a write that lost one; false once it
    /// gives up. A token of this thread's call that stopped meanwhile fails
    /// `what` as `Cancelled`.
    pub(crate) fn wait(&mut self, what: impl FnOnce() -> String) -> Result<bool> {
        let Some(pause) = self.pause() else { return Ok(false) };
        std::thread::sleep(pause);
        #[cfg(feature = "store")]
        crate::cancel::check(what)?;
        #[cfg(not(feature = "store"))]
        drop(what);
        Ok(true)
    }

    /// How long to wait after one more try lost; none once it gives up.
    pub(crate) fn pause(&mut self) -> Option<Duration> {
        let since = *self.since.get_or_insert_with(Instant::now);
        self.lost += 1;
        if self.lost >= LEAST_TRIES && since.elapsed() >= patience() {
            return None;
        }
        let window = Duration::from_millis(1 << self.lost.min(DOUBLINGS));
        // each `RandomState` hashes with keys of its own: chance enough to part callers
        Some(window.mul_f64(RandomState::new().hash_one(self.lost) as f64 / u64::MAX as f64))
    }
}

#[cfg(not(test))]
fn patience() -> Duration {
    PATIENCE
}

#[cfg(test)]
thread_local! {
    static PATIENCE_HERE: std::cell::Cell<Duration> = const { std::cell::Cell::new(PATIENCE) };
}

#[cfg(test)]
fn patience() -> Duration {
    PATIENCE_HERE.get()
}

/// Has every race of this thread give up after its least tries, so that a
/// test of one never won takes no half a minute. A test has a thread of its own.
#[cfg(all(test, feature = "kv"))]
pub(crate) fn give_up_early() {
    PATIENCE_HERE.set(Duration::ZERO);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_race_waits_within_a_window_that_doubles_and_gives_up_past_its_patience_alone() {
        let mut race = Race::default();
        for lost in 1..=100 {
            let window = Duration::from_millis(1 << lost.min(DOUBLINGS));
            let pause = race.pause().expect("its patience is not over");
            assert!(pause <= window, "{pause:?} after {lost} tries lost");
        }
        race.since = Instant::now().checked_sub(PATIENCE);
        assert_eq!(race.pause(), None, "it lost for as long as it may");
    }

    #[test]
    fn a_race_whose_tries_are_slow_has_its_least_tries_all_the_same() {
        let mut race = Race { lost: 0, since: Instant::now().checked_sub(PATIENCE) };
        let waited = std::iter::from_fn(|| race.pause()).count();
        assert_eq!(waited as u32 + 1, LEAST_TRIES);
    }
}
