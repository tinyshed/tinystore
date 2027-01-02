//! One call of once as the runs it shares with every caller ask it: what its
//! cell keeps, and how the run that is its own keeps what it answers.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::bucket::{Bucket, Put, Version, WriteOptions};
use super::cells::Cell;
use super::once::KEEP;
use super::scope::Scope;
use super::value::Raw;
use crate::clock::millis;
#[cfg(any(feature = "wire", feature = "replication"))]
use crate::outcomes::{self, Asking, End, Step, Waiter};
use crate::outcomes::{Input, Look, Mine, Runs, Shelf};
use crate::sync::lock;
use crate::{Error, ErrorKind, Result};

pub(crate) const BUILDS: &str = "tinystore_once_builds_total";
pub(crate) const FAILURES: &str = "tinystore_once_build_failures_total";
pub(crate) const STALE: &str = "tinystore_once_stale_total";

/// The runs of once's keys in one file: a key's path names it, and a run tells
/// those that waited the answer it could not keep.
pub(crate) type OnceRuns = Runs<Vec<u8>, Raw>;
/// What a caller that waits for a run of once is called with.
#[cfg(any(feature = "wire", feature = "replication"))]
pub(crate) type OnceWaiter = Waiter<Vec<u8>, Raw>;
/// How a wait for a run of once ended.
#[cfg(any(feature = "wire", feature = "replication"))]
pub(crate) type OnceEnd = End<Vec<u8>, Raw>;

/// A call of once on one key: the answers it is of, as rows, since what it
/// does is one for every type of answer.
#[derive(Clone)]
pub(crate) struct Asked {
    pub(crate) answers: Bucket<()>,
    pub(crate) key: String,
    /// Past it a kept answer is old, and served while the next is made.
    pub(crate) fresh: Option<Duration>,
    pub(crate) input: Option<Input>,
}

/// An answer kept under a key.
#[derive(Clone, Debug)]
pub(crate) struct Kept {
    pub(crate) raw: Raw,
    pub(crate) version: i64,
    pub(crate) age: Duration,
    /// Older than `fresh`.
    pub(crate) stale: bool,
    pub(super) input: Option<Input>,
}

impl Kept {
    /// An answer its run could not keep, as those that waited for it get it.
    #[cfg(any(feature = "wire", feature = "replication"))]
    fn told(raw: Raw) -> Kept {
        Kept { raw, version: 0, age: Duration::ZERO, stale: false, input: None }
    }

    fn of(cell: Cell, answers: &Bucket<()>, fresh: Option<Duration>) -> Result<Kept> {
        let age = age_of(cell.expires, answers.scope.now(), answers.kept_for().unwrap_or(KEEP));
        let (raw, input) = cell.raw.and_input()?;
        Ok(Kept { raw, version: cell.version, age, stale: fresh.is_some_and(|fresh| age >= fresh), input })
    }
}

/// How old a kept answer is at `now`. The store keeps when an answer ends
/// rather than when it was made, so its age is read back through `keep`: an
/// answer a handle of another `keep` wrote reads shifted by the difference,
/// within `[0, keep]`.
pub(super) fn age_of(expires: Option<i64>, now: i64, keep: Duration) -> Duration {
    let keep = millis(keep);
    let made = expires.map_or(now, |expires| expires.saturating_sub(keep));
    Duration::from_millis(now.saturating_sub(made).clamp(0, keep).unsigned_abs())
}

/// How long no build of a key starts in the background after one failed, so
/// that a source that is down is not asked by every call: a tenth of `fresh`,
/// a second at least and a minute at most.
pub(super) fn pause_after(fresh: Duration) -> Duration {
    (fresh / 10).clamp(Duration::from_secs(1), Duration::from_secs(60))
}

/// Counts one of once's own metrics under its answers' name: a branch and
/// nothing made while the store measures nothing.
fn counted(scope: &Scope, metric: &'static str) {
    scope.kv.probe().count(metric, &[("name", scope.name())], 1.0);
}

impl Asked {
    /// The answer kept under the key, whatever it is made from.
    pub(crate) fn kept(&self) -> Result<Option<Kept>> {
        let Some(cell) = self.answers.read_cell(&self.key)? else { return Ok(None) };
        self.kept_of(cell).map(Some)
    }

    /// The answer a cell read of the key keeps.
    pub(super) fn kept_of(&self, cell: Cell) -> Result<Kept> {
        Kept::of(cell, &self.answers, self.fresh).map_err(|error| error.within(self.shown()))
    }

    /// Refuses an answer made from another input than the call's, or a run
    /// that makes one: whoever sent the key with another request is told so,
    /// rather than given the first one's answer.
    pub(super) fn refuse_another(&self, made_from: Option<Input>) -> Result<()> {
        if self.runs().counts(self.input, made_from) {
            return Ok(());
        }
        let refused = crate::reasons::ONCE_OTHER_INPUT.error("the key was run with another input");
        Err(refused.within(self.shown()))
    }

    /// Whether the stale answer at `version` is still there, asked as the build
    /// in the background that replaces it starts, which may be a while after it
    /// was claimed: one deleted, cleared or ended since is made by whoever asks
    /// next.
    pub(crate) fn is_still_at(&self, version: i64) -> bool {
        self.kept().is_ok_and(|kept| kept.is_some_and(|kept| kept.version == version))
    }

    /// Counts a stale answer answered.
    pub(crate) fn stale_answered(&self) {
        counted(&self.answers.scope, STALE);
    }

    /// A run of the key that is this call's, behind the stale answer at
    /// `replaces` when it makes the next.
    pub(crate) fn handed(&self, mine: Mine<Vec<u8>, Raw>, replaces: Option<i64>) -> Handed {
        Handed { asked: self.clone(), mine, replaces }
    }
}

impl Shelf for Asked {
    type Path = Vec<u8>;
    type Told = Raw;
    type Answer = Kept;

    fn runs(&self) -> &Arc<OnceRuns> {
        self.answers.scope.kv.runs()
    }

    fn key(&self) -> Result<(i64, Vec<u8>)> {
        Ok((self.answers.scope.id, self.answers.scope.path(&self.key)?))
    }

    fn now(&self) -> i64 {
        self.answers.scope.now()
    }

    fn look(&self) -> Result<Look<Kept>> {
        let Some(kept) = self.kept()? else {
            let running = self.runs().input_of(&self.key()?);
            running.map_or(Ok(()), |made_from| self.refuse_another(made_from))?;
            return Ok(Look::Nothing);
        };
        self.refuse_another(kept.input)?;
        Ok(if kept.stale { Look::Old(kept) } else { Look::Good(kept) })
    }

    /// A build in the background that failed holds off the next for its
    /// pause; a run its caller waits for is never held off.
    fn failure(&self, behind: bool) -> Result<Option<Error>> {
        let paused = behind && self.answers.scope.kv.pauses().holds(&self.key()?, self.now());
        Ok(paused.then(|| Error::new(ErrorKind::Unavailable, "a build of it failed a moment ago")))
    }

    fn shown(&self) -> String {
        self.answers.scope.shown_key(&self.key)
    }
}

/// What a caller that waits through a callback starts with: a client of the
/// server, or a node for one of its own.
#[cfg(any(feature = "wire", feature = "replication"))]
pub(crate) enum Hand {
    /// The answer kept under the key.
    Kept(Kept),
    /// The answer kept, stale, and a new one for the client to make in the
    /// background: its answer replaces the kept one, its failure keeps it.
    Refresh(
        Kept,
        #[cfg_attr(
            not(feature = "wire"),
            expect(dead_code, reason = "a node's claim asks for no fresh, so never refreshes")
        )]
        Handed,
    ),
    /// The run is the client's: it runs its function and keeps what it answers.
    Yours(Handed),
    /// The waiter is called once the client is to go on.
    Wait,
}

#[cfg(any(feature = "wire", feature = "replication"))]
impl Asked {
    /// Starts a client's run of the key, or goes on with one once its wait
    /// ended: the answer kept, or the run handed over, or a wait that calls
    /// `waiter`. A stale answer never waits, and goes with the build of a new
    /// one when no run holds the key and none failed within its pause.
    pub(crate) fn hand(&self, ended: Option<OnceEnd>, waiter: OnceWaiter) -> Result<Hand> {
        if let Some(end) = ended
            && let Some(step) = outcomes::resume(self, end)?
        {
            return Ok(self.hand_of(step));
        }
        let asking = Asking { input: self.input, ..Asking::default() };
        let step = match outcomes::kept(self, &asking)? {
            Some(step) => step,
            None => outcomes::claim(self, &asking, waiter)?,
        };
        Ok(self.hand_of(step))
    }

    fn hand_of(&self, step: Step<Asked>) -> Hand {
        match step {
            Step::Kept(kept) => Hand::Kept(kept),
            Step::Told(raw) => Hand::Kept(Kept::told(Raw::clone(&raw))),
            Step::Yours(mine) => Hand::Yours(self.handed(mine, None)),
            Step::Wait(_) => Hand::Wait,
            Step::Old(kept, mine) => {
                self.stale_answered();
                match mine {
                    Some(mine) => {
                        let handed = self.handed(mine, Some(kept.version));
                        Hand::Refresh(kept, handed)
                    }
                    None => Hand::Kept(kept),
                }
            }
        }
    }
}

/// A run of a key that is a caller's: the blocking call's, an awaited one's or
/// a client's. Dropped, it lets the key go, and keeps nothing.
pub(crate) struct Handed {
    pub(super) asked: Asked,
    mine: Mine<Vec<u8>, Raw>,
    /// For a build in the background, the version of the stale answer it
    /// replaces: one deleted or cleared meanwhile keeps the build's answer out.
    replaces: Option<i64>,
}

impl Handed {
    /// The key it holds.
    pub(super) fn key(&self) -> Result<(i64, Vec<u8>)> {
        self.asked.key()
    }

    /// The call it is the run of.
    pub(crate) fn asked(&self) -> &Asked {
        &self.asked
    }

    /// Runs `work`, the run's function or a poll of it, on this thread.
    pub(crate) fn inside<R>(&self, work: impl FnOnce() -> R) -> R {
        self.mine.inside(work)
    }

    /// How the run's answer is written: a build in the background replaces a
    /// live answer, whose expiry a write would keep, and starts its `keep`
    /// again, while that answer is the one it was handed.
    fn options(&self) -> WriteOptions {
        match (self.replaces, self.asked.answers.kept_for()) {
            (Some(version), Some(keep)) => WriteOptions::default().ttl(keep).if_version(Version::new(version)),
            _ => WriteOptions::default(),
        }
    }

    /// Says that the run's function failed: nothing is kept, and a build in
    /// the background holds off the next for its pause.
    pub(crate) fn failed(&self) {
        let scope = &self.asked.answers.scope;
        counted(scope, BUILDS);
        counted(scope, FAILURES);
        if let (Some(_), Some(fresh), Ok(key)) = (self.replaces, self.asked.fresh, self.asked.key()) {
            let now = scope.now();
            scope.kv.pauses().hold(key, now.saturating_add(millis(pause_after(fresh))), now);
        }
    }

    /// Keeps what the run answered, or nothing when its function failed, and
    /// lets the key go. An answer that could not be kept goes to the runs that
    /// waited for this one, and the failure is logged.
    pub(crate) fn keep(mut self, answer: Option<Raw>) {
        let Some(raw) = answer else { return self.failed() };
        counted(&self.asked.answers.scope, BUILDS);
        let row = raw.clone().made_from(self.asked.input);
        if let Err(error) = self.asked.answers.put_raw(&self.asked.key, row, self.options(), Put::Always) {
            self.could_not_keep(&error, raw);
        }
    }

    /// Keeps `raw` without waiting, and lets the key go once its commit ended,
    /// so that no run of the key starts before the answer is there to read:
    /// `done` hears then.
    #[cfg(feature = "async")]
    pub(crate) fn keep_then(mut self, raw: Raw, done: impl FnOnce() + Send + 'static) {
        counted(&self.asked.answers.scope, BUILDS);
        let (answers, key) = (self.asked.answers.clone(), self.asked.key.clone());
        let row = raw.clone().made_from(self.asked.input);
        answers.put_raw_then(&key, (row, self.options(), Put::Always), move |kept| {
            if let Err(error) = kept {
                self.could_not_keep(&error, raw);
            }
            drop(self);
            done();
        });
    }

    /// Says that the run's answer could not be kept, unless a build in the
    /// background found its stale answer deleted, cleared or ended: then
    /// nobody is owed it, and it is no failure.
    fn could_not_keep(&mut self, error: &Error, raw: Raw) {
        if self.replaces.is_some() && error.kind() == ErrorKind::Conflict {
            return;
        }
        not_kept(error);
        self.mine.tell(raw);
    }

    /// Lets the key go, nothing kept, for an answer that does not encode.
    pub(crate) fn not_encoded(self, error: &Error) {
        counted(&self.asked.answers.scope, BUILDS);
        not_kept(error);
    }

    /// The row a transaction keeps the answer as, counted as a run's.
    pub(super) fn row(&self, raw: Raw) -> Raw {
        counted(&self.asked.answers.scope, BUILDS);
        raw.made_from(self.asked.input)
    }
}

impl fmt::Debug for Handed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Handed({})", self.asked.shown())
    }
}

/// Says that a run's answer was not kept: the callers that waited for it have
/// it, and the next run of its key runs again.
fn not_kept(error: &Error) {
    tracing::warn!(
        target: "tinystore",
        %error,
        "a once answer was not kept; the callers that waited have it, and the next run of its key runs again",
    );
}

/// The keys whose build in the background failed, each with the time, in unix
/// milliseconds of the store's clock, until which no other starts. Kept in
/// memory, and forgotten at a restart.
#[derive(Debug, Default)]
pub(crate) struct Pauses(Mutex<Paused>);

/// The keys paused, each with when its pause ends, and how many are kept
/// before those ended are swept out at the next: twice what the sweep before
/// left, so that a sweep's cost is paid by as many pauses as it looks at.
#[derive(Debug, Default)]
struct Paused {
    until: HashMap<(i64, Vec<u8>), i64>,
    swept_at: usize,
    #[cfg(test)]
    sweeps: usize,
}

/// The fewest pauses kept before those ended are swept out.
const PAUSES_SWEPT: usize = 1024;

impl Pauses {
    /// Whether a build of `key` is held off at `now`; a pause that ended goes.
    fn holds(&self, key: &(i64, Vec<u8>), now: i64) -> bool {
        let mut paused = lock(&self.0);
        let holds = paused.until.get(key).is_some_and(|until| *until > now);
        if !holds {
            paused.until.remove(key);
        }
        holds
    }

    /// Holds off the next build of `key` in the background until `until`.
    pub(super) fn hold(&self, key: (i64, Vec<u8>), until: i64, now: i64) {
        let mut paused = lock(&self.0);
        if paused.until.len() >= paused.swept_at.max(PAUSES_SWEPT) {
            paused.until.retain(|_, kept| *kept > now);
            paused.swept_at = 2 * paused.until.len();
            #[cfg(test)]
            {
                paused.sweeps += 1;
            }
        }
        paused.until.insert(key, until);
    }

    /// How many pauses are kept, and how many sweeps looked at them.
    #[cfg(test)]
    pub(super) fn kept(&self) -> (usize, usize) {
        let paused = lock(&self.0);
        (paused.until.len(), paused.sweeps)
    }
}
