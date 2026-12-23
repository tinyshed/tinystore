//! A storage walked a stretch at a time, each stretch answered from what its
//! row keeps of it or, where that is not enough, from its bytes.
//!
//! ```text
//! a stream's rows    [block][block][block][block][head row]
//! a count of a range        └ whole inside it: their own counts ┘
//!                    └ the range cuts it: its times, read ┘
//! ```
//!
//! A [`Source`] is a storage, written once: its stretches in an order, what
//! each row says of its stretch, and how the stretch's bytes are copied. A
//! [`Fold`] is a call: what it makes of a stretch, from the row or from the
//! bytes, and how stretches join into its answer. [`run`] owns what is
//! between: a snapshot ends once it copied its room of bytes or held its
//! time, and the next goes on after the last stretch taken; the bytes are
//! decoded after their snapshot ended; what is held is reserved of the
//! store's memory; and what was read is counted, so that a test holds a call
//! to what it costs.

use std::sync::Arc;
use std::time::{Duration, Instant};

use rusqlite::Connection;

use crate::memory::PATIENCE;
use crate::sqlite::File;
use crate::{Memory, Reservation, Result};

/// A storage a walk reads.
pub(crate) trait Source {
    /// Where a stretch lies in the order the source gives them, which the
    /// next snapshot goes on after.
    type Place: Clone;
    /// What a stretch's row says of it, read with no byte of the stretch.
    type Kept;
    /// A stretch's bytes, copied out of the file and not yet decoded.
    type Piece: Weighs;

    fn file(&self) -> &File;

    /// Gives `each` the stretches after `from`, in their order, inside one
    /// snapshot, while it says to go on.
    fn scan(
        &self,
        snapshot: &Connection,
        from: Option<&Self::Place>,
        each: &mut dyn FnMut(Stretch<'_, Self>) -> Result<bool>,
    ) -> Result<()>;
}

/// One stretch as its source gives it.
pub(crate) struct Stretch<'a, S: Source + ?Sized> {
    pub(crate) place: S::Place,
    pub(crate) kept: S::Kept,
    /// Copies the stretch's bytes, given what its row keeps of it: called
    /// only where that does not answer.
    pub(crate) read: &'a mut dyn FnMut(S::Kept) -> Result<S::Piece>,
}

/// What a piece holds of the store's memory.
pub(crate) trait Weighs {
    fn bytes(&self) -> usize;
}

/// What a call makes of a source's stretches.
pub(crate) trait Fold<S: Source> {
    /// What one stretch comes to.
    type State;
    type Answer;

    /// A stretch's state from what its row keeps, when that is exactly what
    /// its bytes would give; none, and the walk reads the stretch.
    fn kept(&self, kept: &S::Kept) -> Option<Self::State>;

    /// A stretch's state from its bytes, decoded outside the snapshot.
    fn fold(&self, piece: S::Piece) -> Result<Self::State>;

    /// Joins a stretch's state into the answer, in the order of the places,
    /// growing `keeps` by what the answer holds more.
    fn join(&mut self, state: Self::State, keeps: &mut Keeps<'_>) -> Result<()>;

    fn finish(self) -> Result<Self::Answer>;
}

/// What a fold holds of the store's memory between its stretches, beside
/// the walk's room: one reservation a walk, so that a walk that alone passes
/// the store's memory is refused as that, and not as one to try again.
pub(crate) struct Keeps<'a> {
    held: &'a mut Reservation,
    /// What the reservation holds that is not the fold's.
    beside: u64,
    #[cfg_attr(
        not(feature = "metrics"),
        expect(dead_code, reason = "metrics' aggregate alone holds an answer between stretches")
    )]
    what: &'a str,
}

impl Keeps<'_> {
    /// Holds `bytes` more, now or not at all.
    #[cfg_attr(
        not(feature = "metrics"),
        expect(dead_code, reason = "metrics' aggregate alone holds an answer between stretches")
    )]
    pub(crate) fn grow(&mut self, bytes: u64) -> Result<()> {
        self.held.grow(bytes, self.what)
    }

    /// Holds `to` bytes of what it held, the rest given back.
    #[cfg_attr(
        not(feature = "metrics"),
        expect(dead_code, reason = "metrics' aggregate alone holds an answer between stretches")
    )]
    pub(crate) fn shrink(&mut self, to: u64) {
        self.held.shrink(self.beside.saturating_add(to));
    }

    fn bytes(&self) -> u64 {
        self.held.bytes().saturating_sub(self.beside)
    }
}

/// What one snapshot of a walk may take.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Room {
    /// The bytes it copies before it ends; one stretch may pass them.
    pub(crate) bytes: usize,
    /// How long it holds its snapshot before it ends.
    pub(crate) time: Duration,
    /// What the walk's caller holds for it already, as the series a call
    /// found: the walk reserves it with its room, so that one reservation
    /// is all the call holds.
    pub(crate) beside: u64,
}

impl Room {
    /// The room of a snapshot that takes its source whole, whose caller cut
    /// it so that it fits: the store's memory alone refuses it.
    #[cfg_attr(not(feature = "records"), expect(dead_code, reason = "records' rows alone move while they are walked"))]
    pub(crate) const WHOLE: Room = Room { bytes: usize::MAX, time: Duration::MAX, beside: 0 };
}

/// What a walk read of its storage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counted {
    /// The stretches answered from their rows.
    pub(crate) kept: usize,
    /// The stretches whose bytes were copied, and those bytes.
    pub(crate) read: usize,
    pub(crate) bytes: usize,
    pub(crate) snapshots: usize,
}

impl std::ops::AddAssign for Counted {
    fn add_assign(&mut self, more: Counted) {
        self.kept += more.kept;
        self.read += more.read;
        self.bytes += more.bytes;
        self.snapshots += more.snapshots;
    }
}

/// Runs a fold that answers once over a source, and says what it read.
/// `what` names the call in an error of the store's memory or of a cancel.
///
/// A snapshot after the first goes on from the last stretch's place, so a
/// source whose stretches move while it is walked, as records' blocks do in
/// a merge, runs in one snapshot, [`run_in_one`].
#[cfg_attr(
    not(any(feature = "metrics", test)),
    expect(dead_code, reason = "metrics' series alone stay where they are")
)]
pub(crate) fn run<S: Source, F: Fold<S>>(
    source: &S,
    mut fold: F,
    room: Room,
    memory: &Arc<Memory>,
    what: &str,
) -> Result<(F::Answer, Counted)> {
    let mut walk = Walk::reserved(room, memory, what)?;
    while walk.snapshot(source, &mut fold)? {}
    Ok((fold.finish()?, walk.counted))
}

/// Runs a fold over a source in one snapshot, or not at all: none where the
/// source holds more than its room, and then nothing was joined.
#[cfg_attr(not(feature = "records"), expect(dead_code, reason = "records' rows alone move while they are walked"))]
pub(crate) fn run_in_one<S: Source, F: Fold<S>>(
    source: &S,
    mut fold: F,
    room: Room,
    memory: &Arc<Memory>,
    what: &str,
) -> Result<Option<(F::Answer, Counted)>> {
    let mut walk = Walk::reserved(room, memory, what)?;
    let (taken, more) = walk.take(source, &fold)?;
    if more {
        return Ok(None);
    }
    walk.join(taken, &mut fold)?;
    Ok(Some((fold.finish()?, walk.counted)))
}

/// A walk under way: where it stands, and what it holds of the store's memory.
struct Walk<'w, P> {
    from: Option<P>,
    room: Room,
    /// The room and what the caller holds beside it.
    base: u64,
    held: Reservation,
    /// What the fold keeps of the reservation, the room and its pieces beside it.
    kept: u64,
    counted: Counted,
    what: &'w str,
}

impl<'w, P> Walk<'w, P> {
    fn reserved(room: Room, memory: &Arc<Memory>, what: &'w str) -> Result<Walk<'w, P>> {
        let base = room.bytes.min(share(memory)) as u64 + room.beside;
        let held = memory.reserve_for_read(base, what, PATIENCE)?;
        let room = if room.bytes == usize::MAX { room } else { Room { bytes: room.bytes.min(share(memory)), ..room } };
        Ok(Walk { from: None, room, base, held, kept: 0, counted: Counted::default(), what })
    }

    /// Takes the stretches of the next snapshot and joins them; says whether
    /// more follow.
    fn snapshot<S: Source<Place = P>, F: Fold<S>>(&mut self, source: &S, fold: &mut F) -> Result<bool> {
        let (taken, more) = self.take(source, fold)?;
        self.join(taken, fold)?;
        Ok(more)
    }

    /// The stretches one snapshot takes, and whether more follow them.
    fn take<S: Source<Place = P>, F: Fold<S>>(&mut self, source: &S, fold: &F) -> Result<(Vec<Taken<S, F>>, bool)> {
        crate::cancel::check(|| self.what.to_owned())?;
        let mut taken: Vec<Taken<S, F>> = Vec::new();
        let (mut more, mut bytes, began) = (false, 0, Instant::now());
        let (room, kept, what) = (self.room, self.kept, self.what);
        let mut last = None;
        let held = &mut self.held;
        let from = self.from.as_ref();
        source.file().read(|snapshot| {
            source.scan(snapshot, from, &mut |stretch| {
                // a snapshot takes one stretch at least, so that a walk always goes on
                if !taken.is_empty() && (bytes >= room.bytes || began.elapsed() >= room.time) {
                    more = true;
                    return Ok(false);
                }
                taken.push(match fold.kept(&stretch.kept) {
                    Some(state) => Taken::Kept(state),
                    None => {
                        let piece = (stretch.read)(stretch.kept)?;
                        bytes += piece.bytes();
                        // one stretch past the room is the store's memory to refuse
                        held.grow((bytes as u64 + room.beside + kept).saturating_sub(held.bytes()), what)?;
                        Taken::Read(piece)
                    }
                });
                last = Some(stretch.place);
                Ok(true)
            })
        })?;
        self.from = last.or(self.from.take());
        self.counted.snapshots += 1;
        self.counted.bytes += bytes;
        Ok((taken, more))
    }

    /// Joins what a snapshot took, decoded now that it ended.
    fn join<S: Source<Place = P>, F: Fold<S>>(&mut self, taken: Vec<Taken<S, F>>, fold: &mut F) -> Result<()> {
        for taken in taken {
            let state = match taken {
                Taken::Kept(state) => {
                    self.counted.kept += 1;
                    state
                }
                Taken::Read(piece) => {
                    self.counted.read += 1;
                    fold.fold(piece)?
                }
            };
            let mut keeps = Keeps { beside: self.held.bytes() - self.kept, held: &mut self.held, what: self.what };
            fold.join(state, &mut keeps)?;
            self.kept = keeps.bytes();
        }
        self.held.shrink(self.base + self.kept);
        Ok(())
    }
}

/// The most one snapshot's room takes of a store's memory, a quarter: a
/// store given less memory than a walk's room still answers, a snapshot at a
/// time, and four walks hold their rooms at once.
pub(crate) fn share(memory: &Memory) -> usize {
    usize::try_from(memory.limit() / 4).unwrap_or(usize::MAX).max(1)
}

/// A stretch as one snapshot took it, to be joined once the snapshot ended.
enum Taken<S: Source, F: Fold<S>> {
    Kept(F::State),
    Read(S::Piece),
}

#[cfg(test)]
#[path = "fold_tests.rs"]
mod tests;
