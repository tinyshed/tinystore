//! The objects of a bucket that no row names, a row each until they are
//! gone: one about to be written, whose file's commit takes the row out, so
//! that a crash before it leaves the object to the worker; and one whose last
//! file went, its row written by the commit that let it go.
//!
//! | Row                                 | Due                    | Then                        |
//! |-------------------------------------|------------------------|-----------------------------|
//! | an object about to be written       | a day after            | deleted, unless its file's commit came |
//! | an object a browser may write       | an hour past its link  | deleted: the slot took a copy |
//! | an object whose last file went      | after the set's `keep` | deleted                     |
//!
//! The worker marks a row before it asks the bucket, and a file's commit
//! takes no marked row: an upload that took a day finds its object leaving,
//! and fails rather than name it.

use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use rusqlite::params;

use super::Bucket;
use crate::blobs::change::Change;
use crate::blobs::engine::{Blobs, rows_of};
use crate::sqlite::own_work;
use crate::{Error, ErrorKind, Result};

const COMING: &str = "insert into _tinystore_blobs_leaving (key, set_id, due) values (?1, ?2, ?3)";
const BEGUN: &str = "update _tinystore_blobs_leaving set upload = ?2 where key = ?1";
const ARRIVED: &str = "delete from _tinystore_blobs_leaving where key = ?1 and taken = 0";
const DUE_NOW: &str = "update _tinystore_blobs_leaving set due = ?2 where key = ?1 and taken = 0";
const SELECT_DUE: &str = "select key, upload, tries from _tinystore_blobs_leaving
    where set_id = ?1 and due <= ?2 order by due limit cast(?3 as integer)";
const TAKE: &str = "update _tinystore_blobs_leaving set taken = 1 where key = ?1 and due <= ?2";
const GONE: &str = "delete from _tinystore_blobs_leaving where key = ?1";
const LATER: &str = "update _tinystore_blobs_leaving set due = ?2, tries = tries + 1 where key = ?1";
const COUNT: &str = "select s.name, (select count(*) from _tinystore_blobs_leaving as l where l.set_id = s.id)
    from _tinystore_blobs_sets as s where s.place is not null order by s.id";

/// How long an upload may take from its first byte to its commit.
const ARRIVES_WITHIN: Duration = Duration::from_secs(24 * 60 * 60);
/// Objects one turn of the worker deletes for a set: a turn a minute.
const A_TURN: usize = 200;
/// What a delete refused waits, doubling to six hours.
const FIRST_WAIT: Duration = Duration::from_secs(60);
const LAST_WAIT: Duration = Duration::from_secs(6 * 60 * 60);
/// The object that names the store a prefix belongs to, and the file of the
/// blobs' folder that holds this store's name, which no backup takes.
const OWNER: &str = ".tinystore-owner";
const OWNER_FILE: &str = "owner";

/// An object leaving: its key, the upload it is part way through, and the
/// deletes of it that failed.
type Leaving = (String, Option<String>, u32);

impl Change<'_, '_> {
    /// Takes the row of an object about to be written out, in the commit
    /// that names it.
    pub(in crate::blobs) fn arrived(&mut self, key: &str) -> Result<()> {
        let took = self
            .tx
            .prepare_cached(ARRIVED)
            .and_then(|mut arrived| arrived.execute([key]))
            .map_err(|error| crate::sqlite::sql_error("blobs: an object's arrival", error))?;
        if took == 1 {
            return Ok(());
        }
        Err(Error::new(ErrorKind::Lost, "its object, an upload of more than a day, which the bucket let go"))
    }
}

/// An object no file names yet, its row in the file: dropped, it leaves the
/// bucket at the worker's next turn rather than in a day.
pub(crate) struct Coming {
    blobs: Arc<Blobs>,
    pub(crate) key: String,
}

impl Coming {
    /// The object's key, its row left as it is: a commit took it out, or
    /// the object waits for a browser.
    pub(in crate::blobs) fn stays(mut self) -> String {
        std::mem::take(&mut self.key)
    }
}

impl Drop for Coming {
    /// A commit whose outcome is unknown says by the row which it was: there
    /// is none to move once the object arrived.
    fn drop(&mut self) {
        if self.key.is_empty() {
            return;
        }
        let (key, now) = (std::mem::take(&mut self.key), self.blobs.now());
        let moved = own_work(|| {
            self.blobs.file.write(0, move |tx| {
                let moved = tx.prepare_cached(DUE_NOW).and_then(|mut update| update.execute(params![key, now]));
                moved.map(drop).map_err(|error| crate::sqlite::sql_error("blobs: an object no file took", error))
            })
        });
        if let Err(error) = moved {
            tracing::debug!(target: "tinystore", %error, "blobs: an object no file took, deleted in a day");
        }
    }
}

impl Blobs {
    /// A key for an object about to be written, its row committed first and
    /// due at `due`, so that no crash leaves an object nothing knows of.
    pub(super) fn coming(self: &Arc<Self>, bucket: &Bucket, due: i64) -> Result<Coming> {
        self.owns(bucket)?;
        let key = bucket.new_key();
        let (row, set) = (key.clone(), bucket.set());
        own_work(|| {
            self.file.write(0, move |tx| {
                let coming = tx.prepare_cached(COMING).and_then(|mut insert| insert.execute(params![row, set, due]));
                coming.map(drop).map_err(|error| crate::sqlite::sql_error("blobs: an object about to come", error))
            })
        })?;
        Ok(Coming { blobs: Arc::clone(self), key })
    }

    /// Writes an upload's bytes as an object of their own, which its file's
    /// commit then names.
    pub(in crate::blobs) fn send(
        self: &Arc<Self>,
        bucket: &Bucket,
        body: (super::Body<'_>, u64, &[u8]),
    ) -> Result<Coming> {
        let due = self.now().saturating_add(crate::clock::millis(ARRIVES_WITHIN));
        let coming = self.coming(bucket, due)?;
        bucket.put(&coming.key, body, |upload| {
            let (key, upload) = (coming.key.clone(), upload.to_owned());
            own_work(|| {
                self.file.write(0, move |tx| {
                    tx.execute(BEGUN, params![key, upload])
                        .map(drop)
                        .map_err(|error| crate::sqlite::sql_error("blobs: an upload in parts", error))
                })
            })
        })?;
        Ok(coming)
    }

    /// Whether this store owns the bucket's prefix, whose first writer it is
    /// or which it adopts: asked of the bucket once, before the first object
    /// is written there or deleted.
    fn owns(&self, bucket: &Bucket) -> Result<bool> {
        let mut owned = bucket.owned.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(owned) = *owned {
            return Ok(owned);
        }
        let ours = self.owner()?;
        let marker = format!("{}{OWNER}", bucket.root);
        let theirs = if bucket.s3.adopt { None } else { bucket.text(&marker)? };
        let is_ours = match theirs {
            Some(theirs) => theirs == ours,
            None => {
                let sha256 = <sha2::Sha256 as sha2::Digest>::digest(&ours);
                bucket.put(&marker, (super::Body::Bytes(ours.as_bytes()), ours.len() as u64, &sha256), |_| Ok(()))?;
                true
            }
        };
        if !is_ours {
            let place = bucket.place();
            tracing::warn!(target: "tinystore", place, "blobs: another store owns this prefix of the bucket, so \
                this one deletes nothing in it: open the set with adopt when it takes that store's place");
        }
        *owned = Some(is_ours);
        Ok(is_ours)
    }

    /// The name this store owns a prefix by: drawn once, and kept in a file
    /// no backup takes, so that a backup opened elsewhere has another.
    fn owner(&self) -> Result<String> {
        let path = self.disk.dir().join(OWNER_FILE);
        let failed = |error| Error::io(format!("blobs: {}", path.display()), error);
        match std::fs::read_to_string(&path) {
            Ok(owner) if owner.len() == 32 => return Ok(owner),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(failed(error)),
        }
        let drawn = || crate::blobs::filling::drawn().unsigned_abs();
        let owner = format!("{:016x}{:016x}", drawn(), drawn());
        std::fs::write(&path, &owner)
            .and_then(|()| std::fs::File::options().write(true).open(&path)?.sync_all())
            .map_err(failed)?;
        Ok(owner)
    }

    /// Has the worker run a turn on a thread of the store's pool, unless one
    /// runs: a bucket that is slow holds up no other work of the store.
    pub(in crate::blobs) fn work_at_buckets(self: &Arc<Self>) {
        if self.buckets().is_empty() || self.leaving.swap(true, Ordering::AcqRel) {
            return;
        }
        let working = Working(Arc::clone(self));
        self.pool.run(Box::new(move || {
            working.0.leave_buckets();
        }));
    }

    /// One turn of the worker for each set this process opened with its
    /// bucket: its failure is logged once, and its recovery once.
    pub(in crate::blobs) fn leave_buckets(&self) -> usize {
        if self.kept.forked {
            return 0;
        }
        let mut deleted = 0;
        for bucket in self.buckets() {
            let turn = own_work(|| self.leave(&bucket));
            deleted += turn.as_ref().copied().unwrap_or(0);
            let failed = turn.is_err();
            if bucket.failing.swap(failed, Ordering::Relaxed) == failed {
                continue;
            }
            let place = bucket.place();
            match turn {
                Err(error) => {
                    tracing::warn!(target: "tinystore", place, %error, "blobs: objects no file names stay for now");
                }
                Ok(_) => tracing::info!(target: "tinystore", place, "blobs: the bucket takes deletes again"),
            }
        }
        deleted
    }

    /// Deletes a turn of the bucket's objects that are due; says how many.
    /// One the bucket refuses waits longer each time, and a bucket that does
    /// not answer ends the turn.
    fn leave(&self, bucket: &Bucket) -> Result<usize> {
        let (set, now) = (bucket.set(), self.now());
        let due = (SELECT_DUE, "blobs: the objects leaving");
        let due: Vec<Leaving> = self.file.read(|connection| {
            rows_of(connection, due, params![set, now, A_TURN as i64], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
        })?;
        if due.is_empty() || !self.owns(bucket)? {
            return Ok(0);
        }
        let mut deleted = 0;
        let mut refused = None;
        for (key, upload, tries) in due {
            if !self.took(&key, now)? {
                continue;
            }
            match bucket.let_go(&key, upload.as_deref()) {
                Ok(()) => {
                    self.end_leaving(&key, None)?;
                    deleted += 1;
                }
                Err(error) => {
                    let wait = FIRST_WAIT.saturating_mul(1 << tries.min(16)).min(LAST_WAIT);
                    self.end_leaving(&key, Some(now.saturating_add(crate::clock::millis(wait))))?;
                    if error.kind() == ErrorKind::Unavailable {
                        return Err(error);
                    }
                    refused.get_or_insert(error);
                }
            }
        }
        refused.map_or(Ok(deleted), Err)
    }

    /// Marks an object's row as the worker's, after which no commit takes it
    /// out; none when a commit did first.
    fn took(&self, key: &str, now: i64) -> Result<bool> {
        let key = key.to_owned();
        self.file.write(0, move |tx| {
            tx.execute(TAKE, params![key, now])
                .map(|taken| taken == 1)
                .map_err(|error| crate::sqlite::sql_error("blobs: an object leaving", error))
        })
    }

    /// Forgets an object that is gone, or has it wait until `later`.
    fn end_leaving(&self, key: &str, later: Option<i64>) -> Result<()> {
        let key = key.to_owned();
        self.file.write(0, move |tx| {
            let done = match later {
                Some(later) => tx.execute(LATER, params![key, later]),
                None => tx.execute(GONE, [&key]),
            };
            done.map(drop).map_err(|error| crate::sqlite::sql_error("blobs: an object leaving", error))
        })
    }

    /// The objects each set's bucket has that no file names, by the set.
    pub(in crate::blobs) fn objects_leaving(&self) -> Vec<(String, i64)> {
        let counted = (COUNT, "blobs: the objects leaving");
        self.file.read(|c| rows_of(c, counted, [], |row| Ok((row.get(0)?, row.get(1)?)))).unwrap_or_default()
    }

    /// The buckets this process has the keys of.
    fn buckets(&self) -> Vec<Arc<Bucket>> {
        crate::sync::lock(&self.buckets).values().cloned().collect()
    }
}

/// The worker's turn, under way until this is dropped, its job run or not.
struct Working(Arc<Blobs>);

impl Drop for Working {
    fn drop(&mut self) {
        self.0.leaving.store(false, Ordering::Release);
    }
}
