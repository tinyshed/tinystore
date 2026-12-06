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

/// Runs a fold that answers once over a source, and says what it read.
/// `what` names the call in an error of the store's memory or of a cancel.
pub(crate) fn run<S: Source, F: Fold<S>>(
    source: &S,
    mut fold: F,
    room: Room,
    memory: &Arc<Memory>,
    what: &str,
) -> Result<(F::Answer, Counted)> {
    let mut counted = Counted::default();
    let room = Room { bytes: room.bytes.min(share(memory)), ..room };
    let base = room.bytes as u64 + room.beside;
    let mut held = memory.reserve_for_read(base, what, PATIENCE)?;
    // what the fold keeps of the reservation, the room and its pieces beside it
    let mut kept = 0;
    let mut from: Option<S::Place> = None;
    loop {
        crate::cancel::check(|| what.to_owned())?;
        let mut taken: Vec<Taken<S, F>> = Vec::new();
        let (mut more, mut bytes, began) = (false, 0, Instant::now());
        let mut last = None;
        source.file().read(|snapshot| {
            source.scan(snapshot, from.as_ref(), &mut |stretch| {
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
        from = last.or(from);
        counted.snapshots += 1;
        counted.bytes += bytes;
        for taken in taken {
            let state = match taken {
                Taken::Kept(state) => {
                    counted.kept += 1;
                    state
                }
                Taken::Read(piece) => {
                    counted.read += 1;
                    fold.fold(piece)?
                }
            };
            let mut keeps = Keeps { beside: held.bytes() - kept, held: &mut held, what };
            fold.join(state, &mut keeps)?;
            kept = keeps.bytes();
        }
        held.shrink(base + kept);
        if !more {
            return Ok((fold.finish()?, counted));
        }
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
