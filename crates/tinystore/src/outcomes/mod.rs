//! Functions whose outcome is kept: of the callers that ask for one key, one
//! runs the function, the others wait for its end, and what came of it
//! answers whoever asks next. kv's `once` and blobs' `getOrCreate` both stand
//! on it. An engine says where its outcomes lie, a [`Shelf`]: a cell of kv, or
//! a file's row and its bytes. Everything that decides is here.
//!
//! | What a call finds under its key                 | What it gets                                                |
//! |-------------------------------------------------|-------------------------------------------------------------|
//! | an answer that is good                          | it, at once                                                 |
//! | an old one, and it is served old ones           | it, at once, and the run that makes the next, when it may   |
//! | a failure kept till later                       | that failure                                                |
//! | another run of the key                          | what that run came to, once it ends                         |
//! | nothing, and room for a run                     | the run                                                     |
//! | nothing, its set's runs at their bound          | the run once one ends, or `limit` when too many wait        |
//!
//! Who runs is kept in memory: a store's directory is one process's, and every
//! client of its server asks there. What a run keeps is its engine's to write.

mod builds;
mod input;
mod runs;

use std::sync::Arc;

pub(crate) use builds::Builds;
#[cfg(feature = "blobs")]
pub(crate) use builds::Stop;
#[cfg(all(test, feature = "kv"))]
pub(crate) use builds::{MOST_BUILDS, THREAD};
pub(crate) use input::Input;
#[cfg(feature = "blobs")]
pub(crate) use runs::only_the_same;
#[cfg(feature = "kv")]
pub(crate) use runs::unless_another;
pub(crate) use runs::{Bound, Claim, End, Mine, Queued, Runs, Waiter, inside_now};

use crate::{Error, Result};

/// Where an engine keeps what came of one key, as one call asks for it.
pub(crate) trait Shelf {
    type Path: runs::Path + Send + 'static;
    /// What the callers that waited for a run are told when they cannot read
    /// it: an answer that was not kept, or a failure.
    type Told: Send + Sync + 'static;
    /// A kept answer, as the call is given it.
    type Answer;

    fn runs(&self) -> &Arc<Runs<Self::Path, Self::Told>>;

    /// The key: its set's number, which a [`Bound`] counts by, and its path.
    fn key(&self) -> Result<(i64, Self::Path)>;

    /// The store's clock, unix milliseconds.
    fn now(&self) -> i64;

    /// What is kept under the key, as this call may take it.
    fn look(&self) -> Result<Look<Self::Answer>>;

    /// The failure kept under the key that a run may not repeat yet: a run
    /// whose caller waits for it, or one `behind` an old answer.
    fn failure(&self, behind: bool) -> Result<Option<Error>>;

    /// The key as an error names it: `kv once charges: key "7f"`.
    fn shown(&self) -> String;
}

/// What a shelf holds for a call.
pub(crate) enum Look<A> {
    Nothing,
    Good(A),
    /// An answer to be made again: the call is served it, and a run `behind`
    /// it makes the next.
    Old(A),
}

/// What a call brings: what its answer is made from, and what bounds its run.
#[derive(Clone, Debug, Default)]
pub(crate) struct Asking {
    pub(crate) input: Option<Input>,
    pub(crate) bound: Option<Bound>,
    /// How long a run holds its key from its start, in milliseconds; as long
    /// as it runs when none.
    pub(crate) lasts: Option<i64>,
    /// The runs whose function this call is made in, which it may not wait for.
    pub(crate) inside: Vec<u64>,
}

impl Asking {
    /// A call made on this thread, which says what function it is made in.
    pub(crate) fn here(input: Option<Input>) -> Asking {
        Asking { input, inside: inside_now(), ..Asking::default() }
    }

    /// The same call, polled on this thread now.
    #[cfg(feature = "async")]
    pub(crate) fn here_now(&self) -> Asking {
        Asking { inside: inside_now(), ..self.clone() }
    }
}

/// A run of `S`'s key that is the caller's.
pub(crate) type MineOf<S> = Mine<<S as Shelf>::Path, <S as Shelf>::Told>;

/// What a call came to, or waits for.
pub(crate) enum Step<S: Shelf> {
    Kept(S::Answer),
    /// An old answer, and the run that makes the next when this call starts it.
    Old(S::Answer, Option<MineOf<S>>),
    /// What the run it waited for came to, which the shelf does not hold.
    Told(Arc<S::Told>),
    /// The run is the caller's: it runs its function, and what it keeps, or
    /// tells, answers the others.
    Yours(MineOf<S>),
    /// The waiter is called once the call may go on. A call that stops
    /// waiting for its turn drops what this holds.
    Wait(Option<Queued<S::Path, S::Told>>),
}

/// What is kept for the call, with no wait: a good answer, or an old one it is
/// served, or a failure not to be repeated yet; none when it is to run or wait.
pub(crate) fn kept<S: Shelf>(shelf: &S, asking: &Asking) -> Result<Option<Step<S>>> {
    match shelf.look()? {
        Look::Good(answer) => Ok(Some(Step::Kept(answer))),
        Look::Old(answer) => behind(shelf, asking, answer).map(Some),
        Look::Nothing => match shelf.failure(false)? {
            Some(failure) => Err(failure),
            None => Ok(None),
        },
    }
}

/// An old answer, with the run that makes the next: none while another run
/// holds the key, a failure holds it off, or its set has no room for one now.
/// The shelf is read again under the claim, since a run that ended between the
/// two made a good one.
pub(crate) fn behind<S: Shelf>(shelf: &S, asking: &Asking, old: S::Answer) -> Result<Step<S>> {
    let key = shelf.key()?;
    if shelf.runs().is_held(&key, shelf.now()) || shelf.failure(true)?.is_some() {
        return Ok(Step::Old(old, None));
    }
    let Some(mine) = shelf.runs().claim_free(key, asking, shelf.now()) else {
        return Ok(Step::Old(old, None));
    };
    Ok(match shelf.look()? {
        Look::Good(answer) => Step::Kept(answer),
        Look::Old(answer) => Step::Old(answer, Some(mine)),
        // gone since, a delete's or a clear's: whoever asks next makes it
        Look::Nothing => Step::Old(old, None),
    })
}

/// Claims the key for a call that found nothing kept: the run is its own, or
/// it waits, `waiter` called as it may go on.
pub(crate) fn claim<S: Shelf>(shelf: &S, asking: &Asking, waiter: Waiter<S::Path, S::Told>) -> Result<Step<S>> {
    match shelf.runs().claim(shelf.key()?, asking, shelf.now(), waiter) {
        Claim::Yours(mine) => confirm(shelf, mine),
        Claim::Waiting(queued) => Ok(Step::Wait(queued)),
        Claim::Itself => {
            let nested = "a run of a key inside its own run would wait for itself";
            Err(crate::reasons::ONCE_NESTED_RUN.error(nested).within(shelf.shown()))
        }
        Claim::Full(refused) => Err(refused.within(shelf.shown())),
    }
}

/// Starts a run its caller claimed, unless one that ended since it looked left
/// an answer or a failure: then the key goes, and what was left is the call's.
pub(crate) fn confirm<S: Shelf>(shelf: &S, mine: MineOf<S>) -> Result<Step<S>> {
    match shelf.look()? {
        Look::Good(answer) => Ok(Step::Kept(answer)),
        Look::Old(answer) => Ok(Step::Old(answer, None)),
        Look::Nothing => match shelf.failure(false)? {
            Some(failure) => Err(failure),
            None => {
                mine.start(shelf.now());
                Ok(Step::Yours(mine))
            }
        },
    }
}

/// Where a call goes on once its waiter was called; none when it asks again.
pub(crate) fn resume<S: Shelf>(shelf: &S, end: End<S::Path, S::Told>) -> Result<Option<Step<S>>> {
    match end {
        End::Again => Ok(None),
        End::Told(told) => Ok(Some(Step::Told(told))),
        End::Yours(mine) => confirm(shelf, mine).map(Some),
    }
}

/// Asks, and waits on this thread for as long as the key is another's: what
/// the call came to, never [`Step::Wait`], and whether it waited.
pub(crate) fn settle<S: Shelf>(shelf: &S, asking: &Asking) -> Result<(Step<S>, bool)> {
    let mut waited = false;
    loop {
        if let Some(step) = kept(shelf, asking)? {
            return Ok((step, waited));
        }
        crate::polled::may_wait(|| format!("{}: a run", shelf.shown()))?;
        let (told, ended) = std::sync::mpsc::channel();
        let waiter: Waiter<S::Path, S::Told> = Box::new(move |end| {
            let _ = told.send(end);
        });
        let step = claim(shelf, asking, waiter)?;
        let Step::Wait(_queued) = step else { return Ok((step, waited)) };
        waited = true;
        // a waiter dropped uncalled, as the store closes, is a look again
        if let Some(step) = resume(shelf, ended.recv().unwrap_or(End::Again))? {
            return Ok((step, waited));
        }
    }
}

#[cfg(test)]
#[path = "outcomes_tests.rs"]
mod tests;
