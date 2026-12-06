//! A walk: long work read a part at a time on the store's pool, while the
//! program takes the parts read before, so that memory holds a few parts and
//! not the work.
//!
//! ```text
//! reader: [part 3, being read] → [part 2][part 1], waiting → program: part 0
//! ```
//!
//! What is read, and how one snapshot of it ends, is its [`Reads`]: sql's is
//! a statement's rows. The walk owns what every such read would otherwise
//! write again: the parts waiting, [`AHEAD`] of the program at most; one
//! snapshot after another, the next begun only once the program made room;
//! the program's end, which waits or takes with a wake; and how a walk ends,
//! its store closed under it among the ways.
//!
//! A reader takes turns. Once a snapshot ended with more to read, it goes to
//! the back of the pool's queue rather than read on on its thread, so that a
//! long walk holds no thread against the calls that came after it.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use crate::pool::Pool;
use crate::{Error, Result};

/// The parts a walk keeps read ahead of its program: one for the program to
/// take while the next is read.
pub(crate) const AHEAD: usize = 2;

/// How long a reader waiting for room sleeps before it reads the store's
/// clock again: a test's clock moves without waking it.
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// What a walk reads, a snapshot at a time.
pub(crate) trait Reads: Sized + Send + Sync + 'static {
    /// What the program takes: a few are held at once.
    type Part: Send + 'static;
    /// Where the walk stands between two snapshots, and what it keeps there.
    type Carried: Send + 'static;
    /// An end that is no walk's: what the work turned out to be instead.
    type Other: Send + 'static;

    /// Where a walk stands before its first snapshot.
    fn begin(&self) -> Self::Carried;

    /// Reads one snapshot from where `carried` stands, queuing its parts
    /// through `out`, and moves `carried` to where the next one goes on when
    /// it ends with more to read.
    fn snapshot(&self, carried: &mut Self::Carried, out: &Out<'_, Self>) -> Result<Cut<Self::Other>>;

    /// The store's time, which a snapshot's deadline is read against.
    fn now(&self) -> SystemTime;

    /// A snapshot's error, named as the walk's call names its errors.
    fn failed(&self, error: Error) -> Error;

    /// What the walk ends with when its store closed before its reader ran.
    fn closed(&self) -> Error;
}

/// How one snapshot of a walk ended.
pub(crate) enum Cut<O> {
    /// It read to the end of the work.
    Done,
    /// Its time passed with more to read: the next goes on from what it
    /// carried.
    Again,
    /// The program dropped the walk.
    Left,
    Other(O),
}

/// How a walk ended, after its parts.
#[derive(Debug)]
pub(crate) enum End<O> {
    Done,
    Failed(Error),
    Other(O),
}

/// What a taker finds.
pub(crate) enum Taken<P, O> {
    Part(P),
    End(End<O>),
    /// Nothing yet: the reader calls back once a part or the end comes.
    Pending,
}

/// What a taker of the walk of `R` finds.
pub(crate) type TakenOf<R> = Taken<<R as Reads>::Part, <R as Reads>::Other>;

/// A walk's first answer, as [`Walk::first`] finds it.
#[cfg(feature = "wire")]
pub(crate) enum First<P, O> {
    Whole(Option<P>),
    End(End<O>),
    Parts,
}

/// The program's end of a walk: the parts as they are read. Dropped, it
/// stops the reader, which gives its reader of the file back.
pub(crate) struct Walk<R: Reads> {
    shared: Arc<Shared<R>>,
}

/// The reading end of a walk, which runs it: on this thread, or on the pool.
pub(crate) struct Reader<R: Reads> {
    shared: Arc<Shared<R>>,
    /// Where it reads from; none once it handed that on to the reader after
    /// it.
    carried: Option<R::Carried>,
    /// Whether it ran: one the pool dropped unrun, as its store closed, ends
    /// the walk as closed rather than leave its program waiting for ever.
    ran: bool,
}

/// A snapshot's way to the walk it reads for.
pub(crate) struct Out<'w, R: Reads> {
    shared: &'w Shared<R>,
}

struct Shared<R: Reads> {
    pool: Arc<Pool>,
    state: Mutex<State<R>>,
    changed: Condvar,
    left: AtomicBool,
    reads: R,
}

type Wake = Arc<dyn Fn() + Send + Sync>;

struct State<R: Reads> {
    parts: VecDeque<R::Part>,
    end: Option<End<R::Other>>,
    /// Where the walk reads on once the program takes a part: a snapshot
    /// ended, and found no room to begin the next.
    resume: Option<R::Carried>,
    /// Called once a part or the end comes: an awaited walk's waker, or the
    /// wire's sending.
    wake: Option<Wake>,
    taken_end: bool,
}

impl<R: Reads> Walk<R> {
    /// A walk of what `reads` reads and its reader, which runs nothing yet.
    pub(crate) fn of(reads: R, pool: Arc<Pool>) -> (Walk<R>, Reader<R>) {
        let carried = reads.begin();
        let state = State { parts: VecDeque::new(), end: None, resume: None, wake: None, taken_end: false };
        let (changed, left) = (Condvar::new(), AtomicBool::new(false));
        let shared = Arc::new(Shared { pool, state: Mutex::new(state), changed, left, reads });
        let reader = Reader { shared: Arc::clone(&shared), carried: Some(carried), ran: false };
        (Walk { shared }, reader)
    }

    /// The next part or the end, waiting for them.
    pub(crate) fn wait(&self) -> TakenOf<R> {
        let mut state = self.shared.lock();
        loop {
            match self.shared.take(&mut state, |_| true) {
                (Taken::Pending, _) => {}
                (taken, reader) => {
                    drop(state);
                    if let Some(reader) = reader {
                        reader.spawn();
                    }
                    return taken;
                }
            }
            state = self.shared.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// The next part when `takes` takes it, told whether another part or the
    /// end follows it, or the end; `Pending` otherwise, and `wake` is called
    /// once that may have changed. Taken, its `last` says whether it was the
    /// walk's last part.
    #[cfg(any(feature = "wire", feature = "async"))]
    pub(crate) fn take(&self, takes: impl Fn(&R::Part, bool) -> bool, wake: Wake) -> (TakenOf<R>, bool) {
        let mut state = self.shared.lock();
        let followed = state.parts.len() >= 2 || state.end.is_some();
        let (taken, reader) = self.shared.take(&mut state, |part| takes(part, followed));
        if matches!(taken, Taken::Pending) {
            state.wake = Some(wake);
        }
        let last = state.parts.is_empty() && matches!(state.end, Some(End::Done));
        drop(state);
        if let Some(reader) = reader {
            reader.spawn();
        }
        (taken, last)
    }

    /// What the walk's first answer is, once it is known: its parts whole, in
    /// one part or none, when it read them all; how it failed, before any
    /// part; or that its parts go one after another.
    #[cfg(feature = "wire")]
    pub(crate) fn first(&self) -> Option<First<R::Part, R::Other>> {
        let mut state = self.shared.lock();
        match (state.parts.len(), &state.end) {
            (0 | 1, Some(End::Done)) => {
                state.taken_end = true;
                Some(First::Whole(state.parts.pop_front()))
            }
            (0, Some(_)) => {
                state.taken_end = true;
                state.end.take().map(First::End)
            }
            (parts, _) if parts >= AHEAD => Some(First::Parts),
            (_, Some(_)) => Some(First::Parts),
            _ => None,
        }
    }

    /// The parts read ahead of the program, waiting to be taken.
    #[cfg(test)]
    pub(crate) fn queued(&self) -> usize {
        self.shared.lock().parts.len()
    }

    /// Whether a snapshot ended where the walk reads on once a part is taken.
    #[cfg(test)]
    pub(crate) fn resuming(&self) -> bool {
        self.shared.lock().resume.is_some()
    }

    /// Whether the walk read its last part, or failed.
    #[cfg(test)]
    pub(crate) fn ended(&self) -> bool {
        let state = self.shared.lock();
        state.end.is_some() || state.taken_end
    }

    /// Calls `wake` each time a part or the end comes, until another is given.
    #[cfg(feature = "wire")]
    pub(crate) fn on_change(&self, wake: Wake) {
        self.shared.lock().wake = Some(wake);
    }
}

impl<R: Reads> Drop for Walk<R> {
    fn drop(&mut self) {
        self.shared.left.store(true, Ordering::SeqCst);
        let mut state = self.shared.lock();
        state.wake = None;
        let parts = std::mem::take(&mut state.parts);
        drop(state);
        drop(parts);
        self.shared.changed.notify_all();
    }
}

impl<R: Reads> Reader<R> {
    /// Runs the walk on the store's pool.
    pub(crate) fn spawn(self) {
        let pool = Arc::clone(&self.shared.pool);
        pool.run(Box::new(move || self.run()));
    }

    /// Reads one snapshot of the walk on this thread. With more to read, the
    /// reader after it takes its turn on the pool at once when the program
    /// has room for a part, or at the program's next take.
    pub(crate) fn run(mut self) {
        self.ran = true;
        let shared = Arc::clone(&self.shared);
        let Some(mut carried) = self.carried.take() else { return };
        let ended = match shared.reads.snapshot(&mut carried, &Out { shared: &shared }) {
            Ok(Cut::Left) => return,
            Ok(Cut::Again) => {
                let mut state = shared.lock();
                if state.parts.len() >= AHEAD {
                    state.resume = Some(carried);
                    return;
                }
                drop(state);
                return Reader { shared, carried: Some(carried), ran: false }.spawn();
            }
            Ok(Cut::Done) => End::Done,
            Ok(Cut::Other(other)) => End::Other(other),
            Err(error) => End::Failed(shared.reads.failed(error)),
        };
        shared.end(ended);
    }
}

impl<R: Reads> Drop for Reader<R> {
    fn drop(&mut self) {
        if !self.ran {
            self.shared.end(End::Failed(self.shared.reads.closed()));
        }
    }
}

impl<R: Reads> Out<'_, R> {
    /// Queues a part once there is room, waiting no later than `deadline`;
    /// past it the part goes in anyway, and the snapshot is its reader's to
    /// end.
    pub(crate) fn push(&self, part: R::Part, deadline: SystemTime) {
        let shared = self.shared;
        let mut state = shared.lock();
        while state.parts.len() >= AHEAD && !shared.left() {
            let Ok(left) = deadline.duration_since(shared.reads.now()) else {
                break;
            };
            let waited = shared.changed.wait_timeout(state, left.min(LOOK_AGAIN));
            state = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        if shared.left() {
            return;
        }
        state.parts.push_back(part);
        shared.woken(state);
    }

    /// Whether the program dropped the walk: its reader stops at its next
    /// look.
    pub(crate) fn left(&self) -> bool {
        self.shared.left()
    }
}

impl<R: Reads> Shared<R> {
    fn lock(&self) -> MutexGuard<'_, State<R>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn end(&self, ended: End<R::Other>) {
        let mut state = self.lock();
        state.end = Some(ended);
        self.woken(state);
    }

    /// Wakes whoever waits for a part, outside the lock: the wire sends from
    /// its waking.
    fn woken(&self, state: MutexGuard<'_, State<R>>) {
        let wake = state.wake.clone();
        drop(state);
        self.changed.notify_all();
        if let Some(wake) = wake {
            wake();
        }
    }

    fn left(&self) -> bool {
        self.left.load(Ordering::SeqCst)
    }

    /// Takes the next part when `takes` takes it, or the end once the parts
    /// are taken; and, once there is room where a snapshot ended, the reader
    /// that reads on, which its caller spawns outside the lock.
    fn take(
        self: &Arc<Self>,
        state: &mut State<R>,
        takes: impl Fn(&R::Part) -> bool,
    ) -> (TakenOf<R>, Option<Reader<R>>) {
        if let Some(part) = state.parts.front() {
            if !takes(part) {
                return (Taken::Pending, None);
            }
            let part = state.parts.pop_front().map_or(Taken::Pending, Taken::Part);
            self.changed.notify_all();
            let carried = if state.parts.len() < AHEAD { state.resume.take() } else { None };
            let reader = carried.map(|carried| Reader { shared: Arc::clone(self), carried: Some(carried), ran: false });
            return (part, reader);
        }
        if state.taken_end {
            return (Taken::End(End::Done), None);
        }
        match state.end.take() {
            Some(end) => {
                state.taken_end = true;
                (Taken::End(end), None)
            }
            None => (Taken::Pending, None),
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
