//! One write's statements in its transaction: what the path holds, the
//! condition checked against it, the row written, and the names a content
//! gains and loses. A content left without names goes: an inline one here,
//! a file's after the commit.

use rusqlite::{OptionalExtension, Params, params};

use super::engine::{Blobs, rows_of};
use super::filling::{FORGET_FAILURES, FORGET_FAILURES_UNDER};
use super::info::{FileInfo, matches, meta_of};
use super::paths::Folder;
use crate::outcomes::Input;
use crate::sqlite::{Tx, sql_error};
use crate::{Error, ErrorKind, Result};

/// Whether a marked clear hid a file aliased `f`: its revision is the mark's
/// or older, under the mark's folder.
macro_rules! hidden {
    () => {
        "exists (select 1 from _tinystore_blobs_cleared as c where c.set_id = f.set_id and f.revision <= c.revision
            and substr(f.path, 1, length(c.prefix)) = c.prefix)"
    };
}
pub(crate) use hidden;

/// The bytes a write names: new ones, kept inline or in their file, the ones
/// another file names, which a copy shares, or the ones a hold did.
pub(crate) struct Content {
    pub(crate) id: i64,
    pub(crate) size: i64,
    pub(crate) sha256: Vec<u8>,
    pub(crate) place: Place,
}

pub(crate) enum Place {
    Inline(Vec<u8>),
    File,
    Shared,
    /// The name a hold's bytes had from it, which its file takes over.
    Held,
    /// An object of the set's bucket, `hashed` once the store saw its bytes.
    #[cfg(feature = "s3")]
    Remote {
        set: i64,
        key: String,
        hashed: bool,
    },
}

/// A file's row as a write makes it.
pub(crate) struct Version {
    pub(crate) content: Content,
    pub(crate) content_type: String,
    pub(crate) meta: Option<String>,
    pub(crate) modified: i64,
    pub(crate) expires: Option<i64>,
    /// What a getOrCreate made it from, when its call said so.
    pub(crate) input: Option<Input>,
}

impl Version {
    pub(crate) fn info(&self, folder: &Folder, path: &str) -> Result<FileInfo> {
        Ok(FileInfo {
            path: folder.relative(path).to_owned(),
            size: u64::try_from(self.content.size).unwrap_or(0),
            etag: super::info::etag_of(&self.content.sha256),
            content_type: self.content_type.clone(),
            last_modified: Blobs::time(self.modified),
            expires: self.expires.map(Blobs::time),
            meta: meta_of(self.meta.as_deref())?,
        })
    }
}

/// A path's row as a write finds it, hidden when a marked clear hid it.
pub(crate) struct Current {
    pub(crate) content: i64,
    pub(crate) size: i64,
    pub(crate) sha256: Vec<u8>,
    pub(crate) content_type: String,
    pub(crate) expires: Option<i64>,
    pub(crate) meta: Option<String>,
    pub(crate) input: Option<Vec<u8>>,
    hidden: bool,
}

impl Current {
    pub(crate) fn live(&self, now: i64) -> bool {
        !self.hidden && self.expires.is_none_or(|expires| expires > now)
    }
}

/// What a file already at the path does to a write that names no ETag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum WhenThere {
    /// `put` and an upload's `commit` write the path.
    #[default]
    Replace,
    /// `create` writes nothing, and says so.
    Skip,
    /// `copy` and `rename` never replace a file by surprise.
    Conflict,
}

/// A write's condition on what the path holds.
#[derive(Clone, Debug, Default)]
pub(crate) struct Condition {
    /// The ETag of the file the write may replace, and that file only.
    pub(crate) if_match: Option<String>,
    pub(crate) when_there: WhenThere,
    /// The run of a getOrCreate the write lands, by its number: it writes only
    /// while that run holds the path (BLOB-22).
    pub(crate) fill: Option<u64>,
}

/// Refuses a write that names an ETag the path's live file does not have.
pub(super) fn holds_etag(etag: &str, existing: Option<&Current>, now: i64) -> Result<()> {
    match existing.filter(|current| current.live(now)) {
        Some(current) if matches(etag, &current.sha256) => Ok(()),
        _ => Err(Error::new(ErrorKind::Conflict, "the path holds no file with the ETag given")),
    }
}

impl Condition {
    /// Whether the write goes ahead against what the path holds.
    fn holds(&self, existing: Option<&Current>, now: i64) -> Result<bool> {
        if let Some(etag) = &self.if_match {
            return holds_etag(etag, existing, now).map(|()| true);
        }
        let live = existing.filter(|current| current.live(now));
        match (live, self.when_there) {
            (None, _) | (Some(_), WhenThere::Replace) => Ok(true),
            (Some(_), WhenThere::Skip) => Ok(false),
            (Some(_), WhenThere::Conflict) => Err(Error::new(ErrorKind::Conflict, "the path holds a file")),
        }
    }
}

const SELECT_CURRENT: &str = concat!(
    "select f.content, f.size, f.sha256, f.type, f.expires, f.meta, f.input, ",
    hidden!(),
    " from _tinystore_blobs_files as f where f.set_id = ?1 and f.path = ?2"
);
const INSERT_CONTENT: &str =
    "insert into _tinystore_blobs_contents (id, names, size, sha256, inline) values (?1, 1, ?2, ?3, ?4)";
#[cfg(feature = "s3")]
const INSERT_REMOTE: &str =
    "insert into _tinystore_blobs_contents (id, names, size, sha256, inline, key, set_id, hashed)
    values (?1, 1, ?2, ?3, 0, ?4, ?5, ?6)";
/// Has the object of a content without names leave its set's bucket, once the
/// set's `keep` is over.
const LEAVES: &str = "insert into _tinystore_blobs_leaving (key, set_id, due)
    select ?1, id, ?3 + coalesce(keep, 0) from _tinystore_blobs_sets where id = ?2";
const INSERT_BODY: &str = "insert into _tinystore_blobs_bodies (id, bytes) values (?1, ?2)";
const NAME_CONTENT: &str = "update _tinystore_blobs_contents set names = names + 1 where id = ?1 returning names";
const UPSERT_FILE: &str =
    "insert into _tinystore_blobs_files (set_id, path, revision, content, size, sha256, type, modified, expires, meta,
        input)
    values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
    on conflict (set_id, path) do update set revision = excluded.revision, content = excluded.content,
        size = excluded.size, sha256 = excluded.sha256, type = excluded.type, modified = excluded.modified,
        expires = excluded.expires, meta = excluded.meta, input = excluded.input, used = null, rank = null";
const DELETE_FILE: &str = "delete from _tinystore_blobs_files where set_id = ?1 and path = ?2 returning content";
const UNNAME_CONTENT: &str =
    "update _tinystore_blobs_contents set names = names - ?2 where id = ?1 returning names, inline, key, set_id";
const DROP_CONTENT: &str = "delete from _tinystore_blobs_contents where id = ?1";
const DROP_BODY: &str = "delete from _tinystore_blobs_bodies where id = ?1";

/// One write's transaction, and the files of the contents it left without
/// names, which go once it commits.
pub(crate) struct Change<'t, 'c> {
    pub(super) tx: &'t Tx<'c>,
    pub(super) blobs: &'t Blobs,
    /// The store's clock in the transaction, unix milliseconds.
    pub(crate) now: i64,
    pub(crate) freed: Vec<i64>,
}

impl<'t, 'c> Change<'t, 'c> {
    pub(crate) fn new(tx: &'t Tx<'c>, blobs: &'t Blobs) -> Self {
        Change { tx, blobs, now: blobs.now(), freed: Vec::new() }
    }

    pub(crate) fn current(&self, set: i64, path: &str) -> Result<Option<Current>> {
        self.tx
            .prepare_cached(SELECT_CURRENT)
            .and_then(|mut statement| {
                statement
                    .query_row(params![set, path], |row| {
                        Ok(Current {
                            content: row.get(0)?,
                            size: row.get(1)?,
                            sha256: row.get(2)?,
                            content_type: row.get(3)?,
                            expires: row.get(4)?,
                            meta: row.get(5)?,
                            input: row.get(6)?,
                            hidden: row.get(7)?,
                        })
                    })
                    .optional()
            })
            .map_err(|error| sql_error("blobs: a file's row", error))
    }

    /// Writes `version` at the path when `condition` holds against what it
    /// holds, and takes a name from the content it named; says whether it
    /// wrote.
    pub(crate) fn write(&mut self, set: i64, path: &str, version: &Version, condition: &Condition) -> Result<bool> {
        let key = (set, path.to_owned());
        // a run that lost its path writes nothing, even where no file is
        if condition.fill.is_some_and(|run| !self.blobs.fills.is_held_by(&key, run, self.now)) {
            return Ok(false);
        }
        let existing = self.current(set, path)?;
        if !condition.holds(existing.as_ref(), self.now)? {
            return Ok(false);
        }
        self.forget_failures(set, path)?;
        if condition.fill.is_none() {
            self.blobs.fills.end(&key);
        }
        let revision = self.blobs.next_revision(self.tx)?;
        self.name(&version.content)?;
        let content = &version.content;
        self.execute(
            UPSERT_FILE,
            params![
                set,
                path,
                revision,
                content.id,
                content.size,
                content.sha256,
                version.content_type,
                version.modified,
                version.expires,
                version.meta,
                version.input.as_ref().map(Input::bytes)
            ],
        )?;
        if let Some(existing) = existing {
            self.release(existing.content, 1)?;
        }
        Ok(true)
    }

    /// Gives a content the name a write makes: new bytes are written, the
    /// body with them when inline, and a shared content counts one more.
    pub(super) fn name(&mut self, content: &Content) -> Result<()> {
        match &content.place {
            Place::Held => Ok(()),
            Place::Shared => {
                let names: Option<i64> = self
                    .tx
                    .prepare_cached(NAME_CONTENT)
                    .and_then(|mut statement| statement.query_row([content.id], |row| row.get(0)).optional())
                    .map_err(|error| sql_error("blobs: name a content", error))?;
                names
                    .map(drop)
                    .ok_or_else(|| Error::corrupt(format!("content {}, which a file names, is missing", content.id)))
            }
            Place::Inline(body) => {
                self.execute(INSERT_CONTENT, params![content.id, content.size, content.sha256, true])?;
                self.execute(INSERT_BODY, params![content.id, body])
            }
            #[cfg(feature = "s3")]
            Place::Remote { set, key, hashed } => {
                self.arrived(key)?;
                self.execute(INSERT_REMOTE, params![content.id, content.size, content.sha256, key, set, hashed])
            }
            Place::File => self.execute(INSERT_CONTENT, params![content.id, content.size, content.sha256, false]),
        }
    }

    /// Deletes a path's row, whatever it holds, and takes a name from its
    /// content; says whether there was one.
    pub(crate) fn remove(&mut self, set: i64, path: &str) -> Result<bool> {
        self.forget_failures(set, path)?;
        self.blobs.fills.end(&(set, path.to_owned()));
        let content: Option<i64> = self
            .tx
            .prepare_cached(DELETE_FILE)
            .and_then(|mut statement| statement.query_row(params![set, path], |row| row.get(0)).optional())
            .map_err(|error| sql_error("blobs: delete a file's row", error))?;
        match content {
            Some(id) => self.release(id, 1).map(|()| true),
            None => Ok(false),
        }
    }

    /// Takes `count` names from a content: one left without names goes, an
    /// inline one here with its bytes, a file's once the write has committed.
    pub(crate) fn release(&mut self, id: i64, count: i64) -> Result<()> {
        let left: Option<(i64, bool, Option<String>, Option<i64>)> = self
            .tx
            .prepare_cached(UNNAME_CONTENT)
            .and_then(|mut statement| {
                statement
                    .query_row(params![id, count], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
                    .optional()
            })
            .map_err(|error| sql_error("blobs: unname a content", error))?;
        match left {
            None => Err(Error::corrupt(format!("content {id}, which a file named, is missing"))),
            Some((names, ..)) if names < 0 => Err(Error::corrupt(format!("content {id} lost more names than it had"))),
            Some((names, ..)) if names > 0 => Ok(()),
            Some((_, _, Some(key), set)) => {
                self.execute(LEAVES, params![key, set, self.now])?;
                self.execute(DROP_CONTENT, [id])
            }
            Some((_, false, ..)) => {
                self.freed.push(id);
                Ok(())
            }
            Some((_, true, ..)) => {
                self.execute(DROP_BODY, [id])?;
                self.execute(DROP_CONTENT, [id])
            }
        }
    }

    /// Takes a name from the content of each file a batch deleted, a
    /// statement a content however many of its files the batch held.
    pub(crate) fn release_all(&mut self, mut contents: Vec<i64>) -> Result<()> {
        contents.sort_unstable();
        for run in contents.chunk_by(|a, b| a == b) {
            self.release(run[0], i64::try_from(run.len()).unwrap_or(i64::MAX))?;
        }
        Ok(())
    }

    /// Runs a delete that returns the content of each file it deleted.
    pub(crate) fn deleted(&self, sql: &str, parameters: impl Params) -> Result<Vec<i64>> {
        rows_of(self.tx, (sql, "blobs: delete files"), parameters, |row| row.get(0))
    }

    pub(crate) fn execute(&self, sql: &str, parameters: impl Params) -> Result<()> {
        self.tx
            .prepare_cached(sql)
            .and_then(|mut statement| statement.execute(parameters))
            .map(drop)
            .map_err(|error| sql_error("blobs: a write", error))
    }

    pub(crate) fn next_revision(&self) -> Result<i64> {
        self.blobs.next_revision(self.tx)
    }

    /// Forgets the failures a getOrCreate of the path keeps: a write or a
    /// delete says that what it is made of changed.
    fn forget_failures(&self, set: i64, path: &str) -> Result<()> {
        self.execute(FORGET_FAILURES, params![set, path])
    }

    /// Ends the runs on the paths a clear of `[from, to)` reaches, as a delete
    /// of each does: what they make lands nowhere, and the calls that waited
    /// look again. A rollback after it leaves them to run once more.
    pub(crate) fn end_runs_under(&self, set: i64, from: &str, to: &str) -> Result<()> {
        self.execute(FORGET_FAILURES_UNDER, params![set, from, to])?;
        self.blobs.fills.end_each(|(of, path)| *of == set && (from..to).contains(&path.as_str()));
        Ok(())
    }
}
