//! A place held for a file whose bytes come later: `reserve` counts its size
//! toward its set's ceiling and its folder's bound at once, its bytes land in
//! it, and `commit` turns it into the file by writing rows alone, so that a
//! database's transaction commits the file with its own rows and never waits
//! for a body.
//!
//! ```text
//! reserve ──► put, again at will ──► commit ──► the file
//!    │                                  ▲
//!    └── cancel, a clear of its folder, or `hold` over: the place is free
//! ```
//!
//! A hold is a row of `_tinystore_blobs_holds`, and the bytes landed in it a
//! content it names, so that they outlive a restart as a file's do. Its id is
//! drawn at random: a slot whose hold ended reaches no later hold of its path.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rusqlite::{OptionalExtension, params};

use super::change::{Change, Condition, Content, Place, Version};
use super::engine::{Blobs, rows_of};
#[cfg(feature = "async")]
use super::files::Done;
use super::files::{Files, Options, Writing};
use super::info::{FileInfo, meta_of, meta_text};
use super::upload::{Upload, past_its_bound};
use crate::limits::FILE_BYTES;
use crate::sqlite::sql_error;
use crate::{Error, ErrorKind, Result};

const INSERT_HOLD: &str = "insert into _tinystore_blobs_holds (set_id, path, id, size, type, meta, ttl, until)
    values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";
const SELECT_HOLD: &str = "select id, size, type, meta, ttl, until, content from _tinystore_blobs_holds
    where set_id = ?1 and path = ?2 and until > ?3";
const LAND: &str = "update _tinystore_blobs_holds set content = ?3 where set_id = ?1 and path = ?2";
const DROP_HOLD: &str = "delete from _tinystore_blobs_holds where set_id = ?1 and path = ?2 and id = ?3";
const CANCEL: &str = "delete from _tinystore_blobs_holds where set_id = ?1 and path = ?2 and id = ?3 returning content";
const END_OVER: &str = "delete from _tinystore_blobs_holds where set_id = ?1 and until <= ?2 returning content";
const END_UNDER: &str =
    "delete from _tinystore_blobs_holds where set_id = ?1 and path >= ?2 and path < ?3 returning content";
/// The holds of every set that ran out, a batch of them, for maintenance.
const PURGE_OVER: &str = "delete from _tinystore_blobs_holds where (set_id, path) in (
    select set_id, path from _tinystore_blobs_holds where until <= ?1 limit cast(?2 as integer)
) returning content";
const SELECT_CONTENT: &str = "select size, sha256 from _tinystore_blobs_contents where id = ?1";

/// A live hold, as its row keeps it.
#[derive(Clone, Debug)]
struct Hold {
    id: i64,
    size: i64,
    content_type: String,
    meta: Option<String>,
    ttl: Option<i64>,
    until: i64,
    content: Option<i64>,
}

impl Hold {
    /// The live hold of a path, as `connection` reads it.
    fn at(connection: &rusqlite::Connection, set: i64, path: &str, now: i64) -> Result<Option<Hold>> {
        connection
            .prepare_cached(SELECT_HOLD)
            .and_then(|mut statement| {
                statement
                    .query_row(params![set, path, now], |row| {
                        Ok(Hold {
                            id: row.get(0)?,
                            size: row.get(1)?,
                            content_type: row.get(2)?,
                            meta: row.get(3)?,
                            ttl: row.get(4)?,
                            until: row.get(5)?,
                            content: row.get(6)?,
                        })
                    })
                    .optional()
            })
            .map_err(|error| sql_error("blobs: a reservation", error))
    }

    /// The file this hold becomes with `content`, written now.
    fn version(self, files: &Files, content: Content, now: i64) -> Version {
        let ttl = self.ttl.map(|ttl| Duration::from_millis(ttl.unsigned_abs()));
        Version {
            content,
            content_type: self.content_type,
            meta: self.meta,
            modified: now,
            expires: files.expiry(ttl, now),
            input: None,
        }
    }
}

impl Change<'_, '_> {
    /// The live hold `id` of a path; `lost` once it is not there.
    fn hold(&self, set: i64, path: &str, id: i64) -> Result<Hold> {
        Hold::at(self.tx, set, path, self.now)?.filter(|hold| hold.id == id).ok_or_else(over)
    }

    /// Ends the set's holds that ran out, so that their place is the next
    /// write's without waiting for maintenance; says whether there were any.
    pub(super) fn end_holds_over(&mut self, set: i64) -> Result<bool> {
        let now = self.now;
        self.end_holds(END_OVER, params![set, now]).map(|ended| ended > 0)
    }

    /// Ends the holds on the paths in `[from, to)`, as a clear of them does.
    pub(super) fn end_holds_under(&mut self, set: i64, from: &str, to: &str) -> Result<()> {
        self.end_holds(END_UNDER, params![set, from, to]).map(drop)
    }

    /// Runs a delete that returns the content of each hold it ended, and
    /// takes that hold's name from it; says how many ended.
    fn end_holds(&mut self, sql: &str, parameters: impl rusqlite::Params) -> Result<usize> {
        let ended: Vec<Option<i64>> = rows_of(self.tx, (sql, "blobs: end reservations"), parameters, |row| row.get(0))?;
        let count = ended.len();
        self.release_all(ended.into_iter().flatten().collect())?;
        Ok(count)
    }
}

impl Blobs {
    /// Ends the holds of every set that ran out, a batch a commit.
    pub(super) fn end_reservations(self: &Arc<Self>) -> Result<usize> {
        crate::engine::in_batches(|| {
            let blobs = Arc::clone(self);
            let (ended, freed) = self.file.write(0, move |tx| {
                let mut change = Change::new(tx, &blobs);
                let (now, batch) = (change.now, crate::engine::BATCH as i64);
                let ended = change.end_holds(PURGE_OVER, params![now, batch])?;
                Ok((ended, change.freed))
            })?;
            self.remove_freed(&freed);
            Ok(ended)
        })
    }
}

impl Files {
    /// The place held at `path`, as the program finds it again after a
    /// restart; none when none is held or its hold ran out.
    pub fn slot(&self, path: &str) -> Result<Option<Slot>> {
        let whole = self.whole(path)?;
        let now = self.blobs.now();
        let held = self.blobs.file.read(|connection| Hold::at(connection, self.set, &whole, now));
        held.and_then(|hold| hold.map(|hold| Slot::of(self, &whole, hold)).transpose())
            .map_err(|error| self.fail(&whole, error))
    }

    /// Refuses, on a node's copy of blobs.db, what only the file's home does:
    /// its bytes would lie where the home's commit cannot name them.
    pub(super) fn refuse_a_slot_on_a_copy(&self) -> Result<()> {
        #[cfg(feature = "replication")]
        if self.is_copy() {
            return Err(Error::invalid(
                "a reservation on a node's copy of blobs.db: make it and commit it at the file's home",
            ));
        }
        Ok(())
    }

    /// What a `reserve` writes in its transaction.
    pub(super) fn reserving(&self, whole: &str, options: &Options, size: u64, hold: Duration) -> Result<Writing<Slot>> {
        self.refuse_a_slot_on_a_copy()?;
        if options.if_match.is_some() {
            return Err(Error::invalid("a reservation with if_match: its commit replaces what the path holds"));
        }
        if hold.is_zero() {
            return Err(Error::invalid("a reservation held for no time"));
        }
        if let Some(most) = self.max_file_size.filter(|most| size > *most) {
            return Err(past_its_bound(size, most));
        }
        let size = i64::try_from(size).map_err(|_| FILE_BYTES.refuse(size, "a file past 2⁶³ bytes"))?;
        self.blobs.room(size.unsigned_abs())?;
        let (blobs, files, path) = (Arc::clone(&self.blobs), self.clone(), whole.to_owned());
        let (content_type, meta) = (options.content_type(), meta_text(&options.meta));
        let (ttl, hold) = (options.ttl.map(crate::clock::millis), crate::clock::millis(hold).max(1));
        Ok(Box::new(move |tx| {
            let mut change = Change::new(tx, &blobs);
            change.end_holds_over(files.set)?;
            if Hold::at(tx, files.set, &path, change.now)?.is_some() {
                return Err(Error::new(ErrorKind::Conflict, "the path is reserved: slot(path) finds it"));
            }
            let before = change.before(&files, &path)?;
            before.takes(size)?;
            let id = super::filling::drawn() & MOST_ID;
            let until = change.now.saturating_add(hold);
            let held = Hold { id, size, content_type, meta, ttl, until, content: None };
            change
                .execute(INSERT_HOLD, params![files.set, path, id, size, held.content_type, held.meta, ttl, until])?;
            change.fit(&files, (&path, size), super::cache::Kind::Hold, before)?;
            Ok((Slot::of(&files, &path, held)?, change.freed))
        }))
    }

    /// What the bytes of a slot write in their transaction: their content,
    /// which the hold `id` names, and the one it named before let go. Says
    /// what the commit publishes.
    pub(super) fn landing(&self, whole: &str, id: i64, content: Content) -> Writing<Option<FileInfo>> {
        let (blobs, files, path) = (Arc::clone(&self.blobs), self.clone(), whole.to_owned());
        Box::new(move |tx| {
            let mut change = Change::new(tx, &blobs);
            let hold = change.hold(files.set, &path, id)?;
            if hold.size != content.size {
                let (size, promised) = (content.size, hold.size);
                return Err(Error::invalid(format!("a body of {size} bytes, where the slot holds {promised}")));
            }
            let landed = hold.content;
            change.name(&content)?;
            change.execute(LAND, params![files.set, path, content.id])?;
            if let Some(landed) = landed {
                change.release(landed, 1)?;
            }
            let info = hold.version(&files, content, change.now).info(&files.folder, &path)?;
            Ok((Some(info), change.freed))
        })
    }

    /// What a slot's `commit` writes in its transaction: its hold ended, and
    /// the file its bytes are, under the name the hold gave them.
    fn committing(&self, whole: &str, id: i64) -> Writing<FileInfo> {
        let (blobs, files, path) = (Arc::clone(&self.blobs), self.clone(), whole.to_owned());
        Box::new(move |tx| {
            let mut change = Change::new(tx, &blobs);
            let hold = change.hold(files.set, &path, id)?;
            let content = hold
                .content
                .ok_or_else(|| Error::invalid(format!("a commit of a slot whose {} bytes were not put", hold.size)))?;
            let content = change.landed(content)?;
            // first, so that the file takes the place its hold gives back
            change.execute(DROP_HOLD, params![files.set, path, id])?;
            let version = hold.version(&files, content, change.now);
            change.write(files.set, &path, &version, &Condition::default())?;
            Ok((version.info(&files.folder, &path)?, change.freed))
        })
    }

    /// What a slot's `cancel` writes in its transaction; a hold that ended
    /// already leaves nothing to end.
    fn cancelling(&self, whole: &str, id: i64) -> Writing<()> {
        let (blobs, set, path) = (Arc::clone(&self.blobs), self.set, whole.to_owned());
        Box::new(move |tx| {
            let mut change = Change::new(tx, &blobs);
            change.end_holds(CANCEL, params![set, path, id])?;
            Ok(((), change.freed))
        })
    }

    /// Runs what a slot's call writes, in a commit of its own.
    fn write_slot<T: Send + 'static>(&self, writing: Writing<T>) -> Result<T> {
        self.refuse_a_slot_on_a_copy()?;
        let (answer, freed) = self.blobs.file.write(0, writing)?;
        self.blobs.remove_freed(&freed);
        Ok(answer)
    }

    pub(super) fn reserve(&self, whole: &str, options: &Options, size: u64, hold: Duration) -> Result<Slot> {
        self.reserving(whole, options, size, hold).and_then(|reserving| self.write_slot(reserving))
    }
}

/// What a call of a hold that ended answers.
pub(super) fn over() -> Error {
    Error::new(ErrorKind::Lost, "the reservation, which ran out, was cancelled or was committed")
}

/// The largest id a hold takes: JavaScript reads a whole number as a double.
const MOST_ID: i64 = (1 << 53) - 1;

impl Change<'_, '_> {
    /// The content a hold names, as the file its commit writes names it.
    fn landed(&self, id: i64) -> Result<Content> {
        let (size, sha256) = self
            .tx
            .prepare_cached(SELECT_CONTENT)
            .and_then(|mut statement| statement.query_row([id], |row| Ok((row.get(0)?, row.get(1)?))).optional())
            .map_err(|error| sql_error("blobs: a slot's bytes", error))?
            .ok_or_else(|| Error::corrupt(format!("content {id}, which a reservation names, is missing")))?;
        Ok(Content { id, size, sha256, place: Place::Held })
    }
}

/// A place held for a file, as [`FileCall::reserve`](super::FileCall::reserve)
/// takes it: its bytes go in with `put` or `upload`, again at will, and
/// `commit` makes them the file. Another handle finds it by its path with
/// [`Files::slot`], after a restart too, until its hold runs out.
#[derive(Clone)]
pub struct Slot {
    at: HoldAt,
    size: u64,
    content_type: String,
    meta: BTreeMap<String, String>,
    expires: SystemTime,
}

impl fmt::Debug for Slot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Slot({:?}, {} bytes)", self.at.whole, self.size)
    }
}

impl Slot {
    fn of(files: &Files, whole: &str, hold: Hold) -> Result<Slot> {
        Ok(Slot {
            at: HoldAt { files: files.clone(), whole: whole.to_owned(), id: hold.id },
            size: hold.size.unsigned_abs(),
            content_type: hold.content_type,
            meta: meta_of(hold.meta.as_deref())?,
            expires: Blobs::time(hold.until),
        })
    }

    /// The file's path, relative to the folder it was reserved in.
    pub fn path(&self) -> &str {
        self.at.files.folder.relative(&self.at.whole)
    }

    /// The bytes it holds the place of, which its body is exactly.
    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn content_type(&self) -> &str {
        &self.content_type
    }

    pub fn meta(&self) -> &BTreeMap<String, String> {
        &self.meta
    }

    /// When its hold runs out: from then on its place is anyone's, and its
    /// `put` and `commit` fail `lost`.
    pub fn expires(&self) -> SystemTime {
        self.expires
    }

    /// Lands the file's bytes in the place held, over any put before; no
    /// reader sees them until the commit. Says what the commit publishes.
    pub fn put(&self, bytes: impl AsRef<[u8]>) -> Result<FileInfo> {
        let mut upload = self.upload()?;
        upload.take(bytes.as_ref())?;
        upload.commit()
    }

    /// The file's bytes a piece at a time: they land in the place held at the
    /// upload's `commit`, and the slot's own `commit` publishes them.
    pub fn upload(&self) -> Result<Upload> {
        Upload::start(self.at.files.clone(), self.at.whole.clone(), self.options())
    }

    /// An address a browser puts the file's bytes to, straight into the
    /// set's bucket, until the hold ends: `fetch(link, { method: 'PUT', body })`
    /// with a body of the slot's size. The slot's [`check`](Self::check) lands
    /// them. What the link writes after that changes nothing.
    #[cfg(feature = "s3")]
    pub fn link(&self) -> Result<String> {
        self.at.link()
    }

    /// Whether the slot's bytes are there: those sent to its
    /// [`link`](Self::link) land in it here, a copy the link reaches no more.
    /// A `commit` outside a transaction does it itself; one inside needs it
    /// before, since no transaction waits for a bucket.
    #[cfg(feature = "s3")]
    pub fn check(&self) -> Result<bool> {
        self.at.check()
    }

    /// Makes the bytes put the file, replacing what the path holds, in rows
    /// alone. It never fails for room, since its place was held; without
    /// bytes it is `invalid` and keeps the hold.
    pub fn commit(&self) -> Result<FileInfo> {
        self.at.commit()
    }

    /// Gives the place back and lets the bytes put go; a hold that ended
    /// already is not an error.
    pub fn cancel(&self) -> Result<()> {
        self.at.cancel()
    }

    /// Which hold it is, as an awaited call and the wire end it.
    #[cfg(any(feature = "async", feature = "wire"))]
    pub(crate) fn at(&self) -> &HoldAt {
        &self.at
    }

    /// What its upload writes with: the hold it lands in, and its size.
    pub(crate) fn options(&self) -> Options {
        Options { slot: Some(self.at.id), size: Some(self.size), ..Options::default() }
    }
}

/// Which hold a call ends: its files, its path and its id, all a commit and a
/// cancel need of it.
#[derive(Clone, Debug)]
pub(crate) struct HoldAt {
    pub(crate) files: Files,
    whole: String,
    pub(crate) id: i64,
}

impl HoldAt {
    /// The hold `id` of a path of `files`, as a client names it.
    #[cfg(feature = "wire")]
    pub(crate) fn new(files: &Files, path: &str, id: i64) -> Result<HoldAt> {
        Ok(HoldAt { whole: files.whole(path)?, files: files.clone(), id })
    }

    pub(crate) fn commit(&self) -> Result<FileInfo> {
        // what a browser sent to the slot's link lands first
        #[cfg(feature = "s3")]
        self.ended(self.files.land_what_came(&self.whole, self.id))?;
        self.ended(self.files.write_slot(self.committing()))
    }

    pub(crate) fn cancel(&self) -> Result<()> {
        self.ended(self.files.write_slot(self.cancelling()))
    }

    #[cfg(feature = "s3")]
    pub(crate) fn link(&self) -> Result<String> {
        self.ended(self.files.slot_link(&self.whole, self.id))
    }

    #[cfg(feature = "s3")]
    pub(crate) fn check(&self) -> Result<bool> {
        self.ended(self.files.slot_check(&self.whole, self.id))
    }

    /// [`HoldAt::commit`] inside a database's transaction. The contents it
    /// leaves without names are maintenance's to remove, as a delete's are.
    #[cfg(feature = "sql")]
    pub(crate) fn commit_in(&self, tx: &crate::Transaction<'_>) -> Result<FileInfo> {
        self.written_in(tx, self.committing())
    }

    #[cfg(feature = "sql")]
    pub(crate) fn cancel_in(&self, tx: &crate::Transaction<'_>) -> Result<()> {
        self.written_in(tx, self.cancelling())
    }

    #[cfg(feature = "sql")]
    fn written_in<T>(&self, tx: &crate::Transaction<'_>, writing: Writing<T>) -> Result<T> {
        self.ended(super::tx::on_file(tx, &self.files, |sql| writing(sql).map(|(done, _)| done)))
    }

    /// [`HoldAt::commit`] for an awaited write, submitted: `done` is given its
    /// answer once its commit ends, on the thread that answers the commit.
    #[cfg(feature = "async")]
    pub(crate) fn commit_then(&self, done: impl Done<FileInfo>) {
        self.submit(self.committing(), done);
    }

    /// [`HoldAt::cancel`], submitted as [`HoldAt::commit_then`] is.
    #[cfg(feature = "async")]
    pub(crate) fn cancel_then(&self, done: impl Done<()>) {
        self.submit(self.cancelling(), done);
    }

    #[cfg(feature = "async")]
    fn submit<T: Send + 'static>(&self, writing: Writing<T>, done: impl Done<T>) {
        let at = self.clone();
        self.files.blobs.file.submit(0, writing, move |written| done(at.ended(written)));
    }

    fn committing(&self) -> Writing<FileInfo> {
        self.files.committing(&self.whole, self.id)
    }

    fn cancelling(&self) -> Writing<()> {
        self.files.cancelling(&self.whole, self.id)
    }

    /// A call's outcome, its failure said of the files and the path.
    fn ended<T>(&self, outcome: Result<T>) -> Result<T> {
        outcome.map_err(|error| self.files.fail(&self.whole, error))
    }
}

/// A slot's calls inside a transaction of the database its files were opened
/// from: `tx.with(&slot).commit()` publishes the file with the transaction's
/// rows, or neither.
#[cfg(feature = "sql")]
#[derive(Debug)]
pub struct TxSlot<'a> {
    slot: &'a Slot,
    tx: &'a crate::Transaction<'a>,
}

#[cfg(feature = "sql")]
impl crate::transaction::sealed::Sealed for Slot {}

#[cfg(feature = "sql")]
impl crate::TxHandle for Slot {
    type InTx<'h> = TxSlot<'h>;

    fn in_tx<'h>(&'h self, tx: &'h crate::Transaction<'h>) -> TxSlot<'h> {
        TxSlot { slot: self, tx }
    }
}

#[cfg(feature = "sql")]
impl TxSlot<'_> {
    /// Makes the bytes put the file once the transaction commits.
    pub fn commit(&self) -> Result<FileInfo> {
        self.slot.at.commit_in(self.tx)
    }

    /// Gives the place back once the transaction commits.
    pub fn cancel(&self) -> Result<()> {
        self.slot.at.cancel_in(self.tx)
    }
}

#[cfg(test)]
#[path = "slot_tests.rs"]
mod tests;
