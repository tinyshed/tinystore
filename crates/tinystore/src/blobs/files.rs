//! A set of files by path, as a program opens it: `store.files("avatars")`,
//! or `db.files("packages")` in a database's file.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use super::cache::{Asked, Counted, Kind, WhenFull};
use super::change::{Change, Condition, Content, Place, Version, WhenThere, hidden};
use super::engine::Blobs;
use super::info::{FileInfo, FileRow, OCTETS, file_columns, meta_text};
use super::paths::Folder;
use super::read::StoredFile;
use super::slot::Slot;
use super::upload::Upload;
use super::uses::{Seen, ceiled};
#[cfg(feature = "async")]
use crate::memory::Waiting;
use crate::outcomes::{Bound, Input};
use crate::sqlite::{Tx, sql_error};
use crate::{Error, Key, Result, Store};

const SET_EXPIRES: &str = "update _tinystore_blobs_files set expires = ?3 where set_id = ?1 and path = ?2";
/// A content type's bytes at most.
const MAX_TYPE: usize = 256;
/// Meta's names and values together, at most.
const MAX_META: usize = 2 << 10;

/// What opens a set of files: its name, the term and the bound of the files
/// written in it, the bound of its folders, and the ceiling of them all.
#[derive(Debug)]
pub struct FilesBuilder<'s> {
    home: Home<'s>,
    name: String,
    ttl: Option<Duration>,
    idle: Option<Duration>,
    max_file_size: Option<u64>,
    max_folder_size: Option<u64>,
    ceiling: Asked,
    builds: Option<Builds>,
    #[cfg(feature = "s3")]
    s3: Option<super::S3>,
    /// Its reads record no use and its open writes no ceiling: a connection
    /// that only reads, and the command line's look from outside.
    observing: bool,
}

/// How many builds of a set of files run at once, a `get_or_create`'s
/// functions whoever calls them, and how many more wait for their turn.
///
/// ```no_run
/// # fn main() -> tinystore::Result<()> {
/// # let store = tinystore::Store::open("data", Default::default())?;
/// use tinystore::blobs::Builds;
///
/// // two at once and twenty waiting: a call that would make the 21st wait fails at once
/// let pdfs = store.files("pdfs").builds(Builds { concurrency: 2, max_waiting: Some(20) }).open()?;
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Builds {
    /// At least one.
    pub concurrency: usize,
    /// How many more builds wait for their turn, not how many callers of one
    /// file: those join its build. Any number when none; zero lets none wait.
    pub max_waiting: Option<usize>,
}

/// Where a set of files opens: in blobs.db, or in a database's file.
#[derive(Debug)]
enum Home<'s> {
    Store(&'s Store),
    #[cfg(feature = "sql")]
    Database(Arc<crate::engine::SharedFile>),
}

impl<'s> FilesBuilder<'s> {
    pub(crate) fn new(store: &'s Store, name: &str) -> Self {
        FilesBuilder::at(Home::Store(store), name)
    }

    /// The set of files `name` kept in a database's file.
    #[cfg(feature = "sql")]
    pub(crate) fn in_file(shared: Arc<crate::engine::SharedFile>, name: &str) -> FilesBuilder<'static> {
        FilesBuilder::at(Home::Database(shared), name)
    }

    fn at(home: Home<'s>, name: &str) -> Self {
        let name = name.to_owned();
        FilesBuilder {
            home,
            name,
            ttl: None,
            idle: None,
            max_file_size: None,
            max_folder_size: None,
            ceiling: Asked::default(),
            builds: None,
            #[cfg(feature = "s3")]
            s3: None,
            observing: false,
        }
    }

    /// The term of every file written without its own, counted from its
    /// write; not a ceiling.
    pub fn ttl(mut self, ttl: Duration) -> Self {
        self.ttl = Some(ttl);
        self
    }

    /// The term of every file written without its own, counted from its last
    /// `get` or `head`, as a bucket's `idle` counts a key's; `ttl` and `idle`
    /// exclude each other.
    pub fn idle(mut self, idle: Duration) -> Self {
        self.idle = Some(idle);
        self
    }

    /// The largest file a write may leave: one past it is refused and leaves
    /// nothing, and nothing stored is ever removed to make room.
    pub fn max_file_size(mut self, bytes: u64) -> Self {
        self.max_file_size = Some(bytes);
        self
    }

    /// The most each folder directly in the set may hold, its files and its
    /// reservations together: a write through this handle that grows one past
    /// it fails `limit` and removes nothing. `42/2026/a.pdf` counts toward
    /// `42`; a file of no folder counts toward none.
    ///
    /// It is the handle's, as `max_file_size` is, so that two plans' folders
    /// are bounded by two handles, and one opened without it bounds none.
    pub fn max_folder_size(mut self, bytes: u64) -> Self {
        self.max_folder_size = Some(bytes);
        self
    }

    /// The most the set's files may hold together: a write past it removes
    /// the files used least recently until the set fits. The set keeps it, so
    /// that it holds for every handle; an open with another fails `conflict`,
    /// and [`Files::set_max_size`] changes it.
    pub fn max_size(mut self, bytes: u64) -> Self {
        self.ceiling.max_size = Some(bytes);
        self
    }

    /// What a write past `max_size` does: evicts, or with
    /// [`WhenFull::Refuse`] fails `limit` and removes nothing. Kept with the
    /// ceiling.
    pub fn when_full(mut self, when_full: WhenFull) -> Self {
        self.ceiling.when_full = Some(when_full);
        self
    }

    /// How many functions of [`FileCall::get_or_create`] the set runs at once
    /// for this handle's calls, those of every handle and client counted. A
    /// call past it waits for its turn, and one past `max_waiting` fails
    /// `limit` at once. A call that waits for another's run of its path is no
    /// build of its own, and counts for nothing.
    ///
    /// It is the handle's, as `max_folder_size` is.
    pub fn builds(mut self, builds: Builds) -> Self {
        self.builds = Some(builds);
        self
    }

    /// Keeps the files' bytes in a bucket of S3, their rows here as ever: a
    /// list, a ceiling, a copy and a transaction ask the bucket nothing. The
    /// set keeps which bucket, never its keys, which each process that reads
    /// or writes the bytes gives at an open. A set that holds files on this
    /// disk takes no bucket, and one of another bucket is a `conflict`.
    #[cfg(feature = "s3")]
    pub fn s3(mut self, bucket: super::S3) -> Self {
        self.s3 = Some(bucket);
        self
    }

    /// Opens the set for a look from outside: its reads record no use, and
    /// its open writes no ceiling.
    #[cfg(any(feature = "wire", feature = "client"))]
    pub(crate) fn observing(mut self) -> Self {
        self.observing = true;
        self
    }

    pub fn open(self) -> Result<Files> {
        check_name(&self.name)?;
        if self.ttl.is_some() && self.idle.is_some() {
            return Err(Error::invalid("ttl and idle exclude each other: a term from the write, or from the last use")
                .within(format!("files {}", self.name)));
        }
        if self.builds.is_some_and(|builds| builds.concurrency == 0) {
            return Err(Error::invalid("builds of no concurrency, which none would run under")
                .within(format!("files {}", self.name)));
        }
        let (blobs, beside) = match &self.home {
            Home::Store(store) => (Blobs::of(store)?, store.is_beside()),
            #[cfg(feature = "sql")]
            Home::Database(shared) => (Blobs::in_file(shared)?, false),
        };
        let set = blobs.set_id(&self.name)?;
        let observing = self.observing || beside;
        let far = blobs.is_far(set)?;
        #[cfg_attr(not(feature = "s3"), expect(unused_mut, reason = "an open with a bucket alone moves its bytes"))]
        let mut files = Files {
            blobs,
            name: Arc::from(self.name),
            set,
            folder: Folder::default(),
            refused: None,
            ttl: self.ttl,
            max_file_size: self.max_file_size,
            max_folder_size: self.max_folder_size,
            policy: Arc::new(Policy { idle: self.idle, observing, builds: self.builds }),
            far,
        };
        self.ceiling.settle(&files, !observing).map_err(|error| error.within(files.describe()))?;
        #[cfg(feature = "s3")]
        if let Some(bucket) = self.s3 {
            #[cfg(feature = "replication")]
            let observing = observing || files.is_copy();
            files.settle_bucket(bucket, !observing).map_err(|error| error.within(files.describe()))?;
            files.far = true;
        }
        Ok(files)
    }
}

/// A set of files by path, or a folder of it: bytes written whole and
/// replaced whole, each with a type, an ETag and a few strings of the
/// program's.
#[derive(Clone)]
pub struct Files {
    pub(crate) blobs: Arc<Blobs>,
    pub(super) name: Arc<str>,
    pub(crate) set: i64,
    pub(crate) folder: Folder,
    /// A folder that is not one, refused by the first call that uses it.
    refused: Option<Arc<Error>>,
    ttl: Option<Duration>,
    pub(crate) max_file_size: Option<u64>,
    pub(super) max_folder_size: Option<u64>,
    policy: Arc<Policy>,
    /// Whether its bytes lie in a bucket, as its row said when it opened.
    pub(super) far: bool,
}

/// What the uses a set's reads record follow, shared by every folder of one
/// open: its `idle`, whether it only looks, and the bound of its builds. A read also records a use on
/// a set that keeps a ceiling, which its lookup reads in the set's row.
#[derive(Debug)]
struct Policy {
    idle: Option<Duration>,
    observing: bool,
    builds: Option<Builds>,
}

impl fmt::Debug for Files {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Files({}, {:?})", self.name, self.folder.prefix())
    }
}

impl Files {
    /// The folder in this one that `segment` names: `folder("users").folder(42)`
    /// is `users/42`, and its files' paths are its segments and then theirs.
    pub fn folder(&self, segment: impl Key) -> Files {
        let mut folder = self.clone();
        if folder.refused.is_none() {
            match self.folder.folder(&segment.text()) {
                Ok(inner) => folder.folder = inner,
                Err(error) => folder.refused = Some(Arc::new(self.fail(self.folder.prefix(), error))),
            }
        }
        folder
    }

    /// A call on one path, its options before its verb:
    /// `files.key("a.md").if_match(&etag).put(&text)`.
    pub fn key(&self, path: &str) -> FileCall<'_> {
        FileCall::new(self, path, Options::default())
    }

    /// Writes the file and replaces whatever the path held, at the moment it
    /// returns.
    pub fn put(&self, path: &str, bytes: impl AsRef<[u8]>) -> Result<FileInfo> {
        self.key(path).put(bytes)
    }

    /// Writes the file only when the path holds none; says whether it did.
    pub fn create(&self, path: &str, bytes: impl AsRef<[u8]>) -> Result<bool> {
        self.key(path).create(bytes)
    }

    /// A file written a piece at a time, which appears at its `commit`.
    pub fn upload(&self, path: &str) -> Result<Upload> {
        self.key(path).upload()
    }

    /// The file at the path and the bytes it reads, which stay what they were
    /// now through a replace, a delete or an expiry; none when there is none.
    ///
    /// On a set with `idle` it renews the file's term, and on a set with a
    /// ceiling it moves the file up the eviction's order.
    pub fn get(&self, path: &str) -> Result<Option<StoredFile>> {
        let whole = self.whole(path)?;
        self.get_whole(&whole)
    }

    /// The file at a whole path, as [`Files::get`] finds it, its read a use.
    pub(crate) fn get_whole(&self, whole: &str) -> Result<Option<StoredFile>> {
        let opened = (|| {
            let Some((mut file, seen)) = StoredFile::open(self, whole)? else { return Ok(None) };
            if let Some(until) = self.used(whole, &seen)? {
                file.renewed(Blobs::time(until));
            }
            Ok(Some(file))
        })();
        opened.map_err(|error| self.fail(whole, error))
    }

    /// What the file at the path carries, none of its bytes. A use, as a
    /// `get` is: a conditional request answered `304` used the file.
    pub fn head(&self, path: &str) -> Result<Option<FileInfo>> {
        let whole = self.whole(path)?;
        let found = (|| {
            let Some((mut info, seen)) = self.head_seen(&whole)? else { return Ok(None) };
            if let Some(until) = self.used(&whole, &seen)? {
                info.expires = Some(Blobs::time(until));
            }
            Ok(Some(info))
        })();
        found.map_err(|error| self.fail(&whole, error))
    }

    /// An address that reads the file from its bucket, as [`FileCall::link`]
    /// makes one.
    #[cfg(feature = "s3")]
    pub fn link(&self, path: &str, lasts: Duration) -> Result<Option<String>> {
        self.key(path).link(lasts)
    }

    /// Removes the file at the path; nothing to remove is not an error.
    pub fn delete(&self, path: &str) -> Result<()> {
        self.key(path).delete()
    }

    /// Writes the file at `from` at `to` too, sharing its bytes: no byte is
    /// copied, and the two are two files from then on. A file at `to` is a
    /// conflict: `key(to).if_match(etag).copy_from(from)` replaces the version
    /// it names.
    pub fn copy(&self, from: &str, to: &str) -> Result<FileInfo> {
        self.key(to).copy_from(from)
    }

    /// Moves the file at `from` to `to` in one write, as `copy` writes it.
    pub fn rename(&self, from: &str, to: &str) -> Result<FileInfo> {
        self.key(to).rename_from(from)
    }

    /// Makes the file at the path expire `after` from now; says whether there
    /// was one.
    pub fn expire(&self, path: &str, after: Duration) -> Result<bool> {
        let whole = self.whole(path)?;
        self.expire_after(&whole, after).map_err(|error| self.fail(&whole, error))
    }

    /// A call on the path with `options` given whole, as a write another node
    /// passed on asks it, and as an awaited call makes it in its first poll.
    #[cfg(any(feature = "replication", feature = "async"))]
    pub(crate) fn call(&self, path: &str, options: Options) -> FileCall<'_> {
        FileCall::new(self, path, options)
    }

    /// Whether the set's bytes lie in a bucket.
    #[cfg(all(feature = "s3", feature = "async"))]
    pub(crate) fn is_in_a_bucket(&self) -> bool {
        self.far
    }

    /// Whether the set's file is a copy, whose home takes its writes.
    #[cfg(feature = "replication")]
    pub(crate) fn is_copy(&self) -> bool {
        self.blobs.file.is_copy()
    }

    /// Passes a call on a copy of blobs' file to its home, and says whether
    /// it wrote or found a file.
    #[cfg(feature = "replication")]
    pub(crate) fn pass_on(&self, call: &super::forward::Call<'_>) -> Result<bool> {
        // an idle set's write gives its file the term a ttl would; its reads renew it here
        let ttl = self.ttl.or(self.policy.idle);
        let set = super::forward::Set {
            name: &self.name,
            ttl,
            max_file_size: self.max_file_size,
            max_folder_size: self.max_folder_size,
        };
        super::forward::pass_on(&self.blobs.store()?, &set, call)
    }

    /// What the file at a whole path carries now, read here: a write passed
    /// on answers once this copy holds it.
    #[cfg(feature = "replication")]
    pub(crate) fn head_here(&self, whole: &str) -> Result<Option<FileInfo>> {
        self.head_of(whole)
    }

    pub(crate) fn whole(&self, path: &str) -> Result<String> {
        self.usable()?;
        self.folder.path(path).map_err(|error| self.fail(&format!("{}{path}", self.folder.prefix()), error))
    }

    /// Why a folder is not one, refused at the first call that uses it.
    pub(crate) fn usable(&self) -> Result<()> {
        self.refused.as_ref().map_or(Ok(()), |refused| Err(refused.duplicate()))
    }

    /// An error said of the files and the path it is about:
    /// `files avatars: "users/42/1.png": conflict`.
    pub(crate) fn fail(&self, path: &str, error: Error) -> Error {
        error.within(format!("{path:?}")).within(format!("files {}", self.name))
    }

    pub(crate) fn describe(&self) -> String {
        format!("files {}", self.name)
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn expiry(&self, ttl: Option<Duration>, now: i64) -> Option<i64> {
        ttl.or(self.ttl).or(self.policy.idle).map(|ttl| now.saturating_add(crate::clock::millis(ttl)))
    }

    /// Whether a read of a row it `seen` records the use it makes: on a set
    /// with `idle` or a ceiling, unless the handle only looks.
    pub(super) fn records_uses(&self, seen: &Seen) -> bool {
        !self.policy.observing && (self.policy.idle.is_some() || seen.ceiled)
    }

    pub(super) fn idle(&self) -> Option<Duration> {
        self.policy.idle
    }

    /// How many of the set's builds run and wait at once for this handle.
    pub(super) fn builds(&self) -> Option<Bound> {
        self.policy.builds.map(|Builds { concurrency, max_waiting }| Bound { concurrency, max_waiting })
    }

    /// Whose evictions a write counts.
    pub(super) fn counted(&self) -> Counted {
        Counted { set: self.set, name: Arc::clone(&self.name) }
    }

    #[cfg(feature = "replication")]
    fn head_of(&self, whole: &str) -> Result<Option<FileInfo>> {
        self.blobs.file.read(|connection| self.head_on(connection, whole))
    }

    /// What the file at a whole path carries, and what its read saw of its
    /// row, which a use it records is bound to.
    fn head_seen(&self, whole: &str) -> Result<Option<(FileInfo, Seen)>> {
        const SELECT_SEEN: &str = concat!(
            "select ",
            file_columns!(),
            ", f.revision, f.used, ",
            ceiled!(),
            " from _tinystore_blobs_files as f where f.set_id = ?1 and f.path = ?2
                and (f.expires is null or f.expires > ?3) and not ",
            hidden!()
        );
        let now = self.blobs.now();
        let row = self.blobs.file.read(|connection| {
            connection
                .prepare_cached(SELECT_SEEN)
                .and_then(|mut statement| {
                    let seen =
                        |row: &rusqlite::Row<'_>| Ok((FileRow::read(row)?, (row.get(7)?, row.get(8)?, row.get(9)?)));
                    statement.query_row(params![self.set, whole, now], seen).optional()
                })
                .map_err(|error| sql_error("blobs: a file's head", error))
        })?;
        row.map(|(row, (revision, used, ceiled)): (FileRow, (i64, Option<i64>, bool))| {
            let seen = Seen { revision, modified: row.modified, used, expires: row.expires, ceiled };
            Ok((row.info(&self.folder)?, seen))
        })
        .transpose()
    }

    /// What the file at a whole path carries, as `connection` reads it.
    #[cfg(any(feature = "replication", feature = "sql"))]
    pub(super) fn head_on(&self, connection: &rusqlite::Connection, whole: &str) -> Result<Option<FileInfo>> {
        const SELECT_HEAD: &str = concat!(
            "select ",
            file_columns!(),
            " from _tinystore_blobs_files as f where f.set_id = ?1 and f.path = ?2 and (f.expires is null or f.expires > ?3) and not ",
            hidden!()
        );
        let now = self.blobs.now();
        let row = connection
            .prepare_cached(SELECT_HEAD)
            .and_then(|mut statement| statement.query_row(params![self.set, whole, now], FileRow::read).optional())
            .map_err(|error| sql_error("blobs: a file's head", error))?;
        row.map(|row| row.info(&self.folder)).transpose()
    }

    /// Publishes new bytes at the path when `condition` holds against what it
    /// holds; says what it wrote, or nothing when a `create` found a file.
    pub(crate) fn publish(
        &self,
        whole: &str,
        options: &Options,
        content: Content,
        condition: Condition,
    ) -> Result<Option<FileInfo>> {
        let (bytes, publication) = self.publication(whole, options, content, condition);
        let (info, freed) = self.blobs.file.write(bytes, publication)?;
        self.blobs.remove_freed(&freed);
        self.count_written(info.as_ref());
        Ok(info)
    }

    /// What a publication of `content` at the path writes in its transaction,
    /// and the bytes it adds to the commit.
    pub(super) fn publication(
        &self,
        whole: &str,
        options: &Options,
        content: Content,
        condition: Condition,
    ) -> (usize, Writing<Option<FileInfo>>) {
        let bytes = match &content.place {
            Place::Inline(body) => body.len(),
            _ => 0,
        };
        if let Some(slot) = options.slot {
            return (bytes, self.landing(whole, slot, content));
        }
        let blobs = Arc::clone(&self.blobs);
        let files = self.clone();
        let (path, content_type, meta, ttl) =
            (whole.to_owned(), options.content_type(), meta_text(&options.meta), options.ttl);
        let input = options.fill.and_then(|landing| landing.input);
        let publication = move |tx: &Tx<'_>| {
            let mut change = Change::new(tx, &blobs);
            let before = change.before(&files, &path)?;
            let expires = files.expiry(ttl, change.now);
            let version = Version { content, content_type, meta, modified: change.now, expires, input };
            if !change.write(files.set, &path, &version, &condition)? {
                return Ok((None, Vec::new()));
            }
            change.fit(&files, (&path, version.content.size), Kind::File, before)?;
            Ok((Some(version.info(&files.folder, &path)?), change.freed))
        };
        (bytes, Box::new(publication))
    }

    pub(super) fn count_written(&self, info: Option<&FileInfo>) {
        if let Some(info) = info {
            self.blobs.probe.count("tinystore_blobs_written_total", &[], 1.0);
            self.blobs.probe.count("tinystore_blobs_written_bytes_total", &[], info.size as f64);
        }
    }

    /// Removes the files of the contents a write left without names, once it
    /// committed: an unlink, which waits while a snapshot links files.
    #[cfg(feature = "async")]
    pub(crate) fn remove_freed(&self, freed: &[i64]) {
        self.blobs.remove_freed(freed);
    }

    fn copy_to(&self, from: &str, to: &str, options: &Options, rename: bool) -> Result<FileInfo> {
        refuse_onto_itself(from, to)?;
        #[cfg(feature = "replication")]
        if self.is_copy() {
            self.pass_on(&super::forward::Call::Copy { from, to, options, rename })?;
            return self.head_of(to)?.ok_or_else(|| Error::internal("a copy its home wrote that this copy lacks"));
        }
        let (info, freed) = self.blobs.file.write(0, self.copying(from, to, options, rename))?;
        self.blobs.remove_freed(&freed);
        Ok(info)
    }

    /// What a copy or a rename writes in its transaction.
    fn copying(&self, from: &str, to: &str, options: &Options, rename: bool) -> Writing<FileInfo> {
        let blobs = Arc::clone(&self.blobs);
        let files = self.clone();
        let (from, to, options) = (from.to_owned(), to.to_owned(), options.clone());
        let condition = Condition { if_match: options.if_match.clone(), when_there: WhenThere::Conflict, fill: None };
        Box::new(move |tx| {
            let mut change = Change::new(tx, &blobs);
            let before = change.before(&files, &to)?;
            let source =
                change.current(files.set, &from)?.filter(|current| current.live(change.now)).ok_or_else(|| {
                    Error::not_found(format!("no file at {from:?} to {}", if rename { "rename" } else { "copy" }))
                })?;
            let version = Version {
                content: Content { id: source.content, size: source.size, sha256: source.sha256, place: Place::Shared },
                content_type: options.content_type.clone().unwrap_or(source.content_type),
                meta: if options.meta_given { meta_text(&options.meta) } else { source.meta },
                modified: change.now,
                expires: files.expiry(options.ttl, change.now),
                // the same bytes are made from the same input wherever they lie
                input: source.input.as_deref().map(Input::kept).transpose()?,
            };
            change.write(files.set, &to, &version, &condition)?;
            if rename {
                change.remove(files.set, &from)?;
            }
            change.fit(&files, (&to, version.content.size), Kind::File, before)?;
            Ok((version.info(&files.folder, &to)?, change.freed))
        })
    }

    fn delete_at(&self, whole: &str, if_match: Option<String>) -> Result<()> {
        #[cfg(feature = "replication")]
        if self.is_copy() {
            return self
                .pass_on(&super::forward::Call::Delete { path: whole, if_match: if_match.as_deref() })
                .map(drop);
        }
        let ((), freed) = self.blobs.file.write(0, self.deleting(whole, if_match))?;
        self.blobs.remove_freed(&freed);
        Ok(())
    }

    /// What a delete writes in its transaction.
    fn deleting(&self, whole: &str, if_match: Option<String>) -> Writing<()> {
        let blobs = Arc::clone(&self.blobs);
        let (set, path) = (self.set, whole.to_owned());
        Box::new(move |tx| {
            let mut change = Change::new(tx, &blobs);
            if let Some(etag) = &if_match {
                super::change::holds_etag(etag, change.current(set, &path)?.as_ref(), change.now)?;
            }
            change.remove(set, &path)?;
            Ok(((), change.freed))
        })
    }

    fn expire_after(&self, whole: &str, after: Duration) -> Result<bool> {
        #[cfg(feature = "replication")]
        if self.is_copy() {
            return self.pass_on(&super::forward::Call::Expire { path: whole, after });
        }
        self.blobs.file.write(0, self.expiring(whole, after)).map(|(expired, _)| expired)
    }

    /// What an expiry writes in its transaction; it frees nothing.
    fn expiring(&self, whole: &str, after: Duration) -> Writing<bool> {
        let blobs = Arc::clone(&self.blobs);
        let (set, path) = (self.set, whole.to_owned());
        let after = crate::clock::millis(after);
        Box::new(move |tx| {
            let change = Change::new(tx, &blobs);
            if !change.current(set, &path)?.is_some_and(|current| current.live(change.now)) {
                return Ok((false, Vec::new()));
            }
            let expires = change.now.saturating_add(after);
            change.execute(SET_EXPIRES, params![set, path, expires])?;
            Ok((true, Vec::new()))
        })
    }

    /// [`Files::expire`] for an awaited write, submitted: `done` is given its
    /// answer once its commit ends, on the thread that answers the commit.
    #[cfg(feature = "async")]
    pub(crate) fn expire_then(&self, path: &str, after: Duration, done: impl Done<bool>) {
        let whole = match self.whole(path) {
            Ok(whole) => whole,
            Err(error) => return done(Err(error)),
        };
        let expiring = self.expiring(&whole, after);
        let files = self.clone();
        self.blobs.file.submit(0, expiring, move |expired| done(expired.map_err(|error| files.fail(&whole, error))));
    }
}

/// What a write submitted for an awaited call is given once its commit
/// ends: its answer, and what it freed, whose files the caller removes off
/// the thread that answers the commit, since the commits behind this one
/// wait for that thread.
#[cfg(feature = "async")]
pub(crate) trait Done<T>: FnOnce(Result<(T, Freed)>) + Send + 'static {}

#[cfg(feature = "async")]
impl<T, F: FnOnce(Result<(T, Freed)>) + Send + 'static> Done<T> for F {}

/// The contents a write left without names, whose files go once it commits.
pub(crate) type Freed = Vec<i64>;

/// What a write of blobs.db runs in its transaction: its answer, and what it
/// freed.
pub(super) type Writing<T> = Box<dyn FnOnce(&Tx<'_>) -> Result<(T, Freed)> + Send>;

fn refuse_onto_itself(from: &str, to: &str) -> Result<()> {
    if from == to {
        return Err(Error::invalid("a copy or a rename onto its own path"));
    }
    Ok(())
}

/// A write's options, as a [`FileCall`] gathers them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Options {
    pub(crate) content_type: Option<String>,
    pub(crate) meta: BTreeMap<String, String>,
    pub(crate) meta_given: bool,
    pub(crate) ttl: Option<Duration>,
    pub(crate) if_match: Option<String>,
    /// How long the body is, as a `Content-Length` says it.
    pub(crate) size: Option<u64>,
    /// How long a getOrCreate's run holds its path.
    pub(crate) timeout: Option<Duration>,
    /// What a getOrCreate's file is made from.
    pub(crate) input: Option<Input>,
    /// A getOrCreate takes an old file while a new one is made.
    pub(crate) serve_stale: bool,
    /// How long a getOrCreate's failure answers the calls of its input.
    pub(crate) backoff: Option<Duration>,
    /// Why an option is not one, refused by the call's verb.
    pub(crate) refused: Option<Arc<Error>>,
    /// The run of a getOrCreate a write lands.
    pub(crate) fill: Option<Landing>,
    /// What a browser saves a link's file as.
    #[cfg(feature = "s3")]
    pub(crate) download: Option<String>,
    /// The hold a write's bytes land in, by its id, rather than the path.
    pub(crate) slot: Option<i64>,
}

/// The run of a getOrCreate a write lands: its number, and what it makes the
/// file from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Landing {
    pub(crate) run: u64,
    pub(crate) input: Option<Input>,
}

impl Options {
    /// A write's condition: `when_there` with its ETag, or for a run of a
    /// getOrCreate its path still held, and empty unless the run has an input:
    /// then the file there is the old one it makes again, since a write of the
    /// path since would have ended the run.
    pub(super) fn condition(&self, when_there: WhenThere) -> Condition {
        let when_there = match self.fill {
            Some(Landing { input: None, .. }) => WhenThere::Skip,
            Some(_) => WhenThere::Replace,
            None => when_there,
        };
        Condition { if_match: self.if_match.clone(), when_there, fill: self.fill.map(|landing| landing.run) }
    }

    pub(super) fn content_type(&self) -> String {
        self.content_type.clone().unwrap_or_else(|| OCTETS.to_owned())
    }

    pub(super) fn check(&self) -> Result<()> {
        if let Some(refused) = &self.refused {
            return Err(refused.duplicate());
        }
        if self.content_type.as_ref().is_some_and(|content_type| content_type.len() > MAX_TYPE) {
            return Err(Error::invalid(format!("a content type over {MAX_TYPE} bytes")));
        }
        let meta: usize = self.meta.iter().map(|(name, value)| name.len() + value.len()).sum();
        if meta > MAX_META {
            return Err(Error::invalid(format!("meta of {meta} bytes, over 2 KiB")));
        }
        Ok(())
    }
}

/// One path and the options of a call on it, which ends in its verb.
#[derive(Debug)]
#[must_use = "a call does nothing until its verb"]
pub struct FileCall<'f> {
    files: &'f Files,
    path: String,
    options: Options,
    /// The database's transaction the call runs in, when it runs in one.
    #[cfg(feature = "sql")]
    tx: Option<&'f crate::Transaction<'f>>,
}

impl<'f> FileCall<'f> {
    fn new(files: &'f Files, path: &str, options: Options) -> Self {
        #[cfg(feature = "sql")]
        return FileCall { files, path: path.to_owned(), options, tx: None };
        #[cfg(not(feature = "sql"))]
        FileCall { files, path: path.to_owned(), options }
    }

    /// A call inside a database's transaction.
    #[cfg(feature = "sql")]
    pub(super) fn inside(files: &'f Files, tx: &'f crate::Transaction<'f>, path: &str) -> Self {
        FileCall { tx: Some(tx), ..FileCall::new(files, path, Options::default()) }
    }

    pub fn content_type(mut self, content_type: impl Into<String>) -> Self {
        self.options.content_type = Some(content_type.into());
        self
    }

    /// A string of the program's the file carries, such as the name it was
    /// uploaded as.
    pub fn meta(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.options.meta.insert(name.into(), value.into());
        self.options.meta_given = true;
        self
    }

    /// The file's own term, from its write.
    pub fn ttl(mut self, ttl: Duration) -> Self {
        self.options.ttl = Some(ttl);
        self
    }

    /// Writes only over the file with this ETag: one that changed, expired or
    /// went since is a conflict, and nothing is written.
    pub fn if_match(mut self, etag: impl Into<String>) -> Self {
        self.options.if_match = Some(etag.into());
        self
    }

    /// The name a browser saves the file under when it follows the call's
    /// [`link`](Self::link), rather than show it.
    #[cfg(feature = "s3")]
    pub fn download(mut self, name: impl Into<String>) -> Self {
        self.options.download = Some(name.into());
        self
    }

    /// An address that reads the file from its bucket for `lasts`, 7 days at
    /// most, whoever has it, under its own type; none when no file is there.
    /// It counts as a use of the file. A set on this disk is `invalid`.
    #[cfg(feature = "s3")]
    pub fn link(self, lasts: Duration) -> Result<Option<String>> {
        let whole = self.files.whole(&self.path)?;
        let link = self.files.read_link(&whole, lasts, self.options.download.as_deref());
        link.map_err(|error| self.files.fail(&whole, error))
    }

    /// How long the body is; one longer or shorter is refused and leaves
    /// nothing.
    pub fn size(mut self, bytes: u64) -> Self {
        self.options.size = Some(bytes);
        self
    }

    /// How long a `get_or_create` holds the path while its function runs: 10
    /// minutes unless said. A function still running then has lost the path,
    /// and another call may run its own.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.options.timeout = Some(timeout);
        self
    }

    /// What a `get_or_create` makes the file from: its source, its style, the
    /// version of the code that makes it. A digest of its JSON is kept beside
    /// the file, never the input, and a call with another input makes the file
    /// again, over the one there. So is a file made from nothing the store
    /// knows: one put by hand, one made without an input, and one of a release
    /// before inputs were kept. The order of a map's keys does not matter.
    ///
    /// ```no_run
    /// # fn latex(pages: &[&str]) -> tinystore::Result<Vec<u8>> { Ok(pages.concat().into()) }
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// # let (pages, style) = (["one"], "book");
    /// let pdfs = store.files("pdfs").open()?;
    /// let pdf = pdfs.key("book/42.pdf").input(&(pages, style, 30)).get_or_create(|| latex(&pages))?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn input(mut self, input: &(impl Serialize + ?Sized)) -> Self {
        match Input::of(input) {
            Ok(input) => self.options.input = Some(input),
            Err(error) => self.options.refused = Some(Arc::new(error)),
        }
        self
    }

    /// How long after a failed `get_or_create` its input is not built again:
    /// until then each call of the path with it fails with the kept error, and
    /// its function does not run, in this process or after a restart. Unless said, the next
    /// call runs its own. A write or a delete of the path forgets the failure.
    pub fn backoff(mut self, backoff: Duration) -> Self {
        self.options.backoff = Some(backoff);
        self
    }

    /// Has the `get_or_create` give the file there at once when it was made
    /// from another input, [`stale`](StoredFile::stale), while one call's
    /// function makes the new one in the background. It needs an
    /// [`input`](Self::input), without which no file is old.
    pub fn serve_stale(self) -> StaleCall<'f> {
        StaleCall { call: self.serving_stale() }
    }

    /// The input by its digest, as a client sent it.
    #[cfg(feature = "wire")]
    pub(crate) fn made_from(mut self, input: Input) -> Self {
        self.options.input = Some(input);
        self
    }

    pub(crate) fn serving_stale(mut self) -> Self {
        self.options.serve_stale = true;
        self
    }

    /// The file at the path, or, on a miss, the one `work` makes, written
    /// with the call's type and meta unless what it gives says its own.
    ///
    /// ```no_run
    /// # fn convert(doc: &str) -> tinystore::Result<Vec<u8>> { Ok(doc.as_bytes().to_vec()) }
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// # let (hash, doc) = ("7f3a", "lecture");
    /// let pages = store.files("pages").open()?;
    /// let page = pages.key(&format!("{hash}.pdf")).content_type("application/pdf").get_or_create(|| convert(doc))?;
    /// assert_eq!(page.info().content_type, "application/pdf");
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// While one call runs `work`, every other `get_or_create` of the path,
    /// in this process or through its server, waits for it and gets the file
    /// it wrote (BLOB-21). The call holds the path for its
    /// [`timeout`](Self::timeout), and what `work` gives lands only while it
    /// still does (BLOB-22). A put of the path meanwhile wins, and the calls
    /// get the put's file, unless they have an [`input`](Self::input), which
    /// the put's file is not known to be made from; a delete drops what `work`
    /// gave, and one of the calls runs it again, so `work` may run more than
    /// once. A failure of `work` is the answer of every call that waited for
    /// it, an error of the store's as it is and any other `conflict` with its
    /// text, and the next call runs it again, unless
    /// [`backoff`](Self::backoff) keeps the failure.
    ///
    /// `work` is told to stop once its time is over, the store closes, or a
    /// token around the call is cancelled: its reads of the store then fail
    /// `Cancelled`, and [`CancellationToken::current`](crate::CancellationToken::current)
    /// says so to a `work` that looks, as one that waits for another program:
    ///
    /// ```no_run
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// # let pages = store.files("pages").open()?;
    /// use std::process::Command;
    /// use tinystore::{CancellationToken, Error};
    ///
    /// pages.key("book.pdf").get_or_create(|| {
    ///     let stop = CancellationToken::current();
    ///     let mut latex = Command::new("latexmk").spawn().map_err(|error| Error::io("latexmk", error))?;
    ///     while latex.try_wait().is_ok_and(|ended| ended.is_none()) {
    ///         if stop.is_cancelled() {
    ///             let _ = latex.kill();
    ///         }
    ///         std::thread::sleep(std::time::Duration::from_millis(50));
    ///     }
    ///     std::fs::read("book.pdf").map_err(|error| Error::io("the page", error))
    /// })?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// Inside a database's transaction, or on a node's copy of blobs.db, it
    /// is `Invalid`; so is a call of the path inside its own `work`.
    pub fn get_or_create<T, E>(
        self,
        work: impl FnMut() -> std::result::Result<T, E>,
    ) -> std::result::Result<StoredFile, E>
    where
        T: Into<super::Fill>,
        E: From<Error> + fmt::Display + 'static,
    {
        super::filling::get_or_create(&self.to_get_or_create()?, work, |_, _| {})
    }

    /// The getOrCreate as the runs of its file ask it, its options checked, or
    /// why it may not run here: inside a transaction its function would hold
    /// the writer, and a copy's runs are its home's.
    pub(crate) fn to_get_or_create(&self) -> Result<super::filling::Asked> {
        let whole = self.checked()?;
        if self.options.serve_stale && self.options.input.is_none() {
            let refused = Error::invalid("a getOrCreate served stale files and given no input, without which none is");
            return Err(self.files.fail(&whole, refused));
        }
        #[cfg(feature = "sql")]
        if self.tx.is_some() {
            let refused = "a getOrCreate inside a transaction, whose function would hold its writer";
            return Err(self.files.fail(&whole, crate::reasons::TX_SLOW_CALL.error(refused)));
        }
        #[cfg(feature = "replication")]
        if self.files.is_copy() {
            let refused = Error::invalid("a getOrCreate on a node's copy of blobs.db: call it at the file's home");
            return Err(self.files.fail(&whole, refused));
        }
        let (files, options) = (self.files.clone(), self.options.clone());
        Ok(super::filling::Asked { files, whole, options, found: Arc::default() })
    }

    /// The write lands the run of a getOrCreate, only while it holds the path.
    #[cfg(feature = "wire")]
    pub(crate) fn filling(mut self, landing: Landing) -> Self {
        self.options.fill = Some(landing);
        self
    }

    /// The bytes land in the hold `id` of the path, as a client names it.
    #[cfg(feature = "wire")]
    pub(crate) fn landing_in(mut self, id: i64) -> Self {
        self.options.slot = Some(id);
        self
    }

    pub fn put(self, bytes: impl AsRef<[u8]>) -> Result<FileInfo> {
        let condition = self.options.condition(WhenThere::Replace);
        self.write_all(bytes.as_ref(), condition)?.ok_or_else(|| Error::internal("a put that wrote nothing"))
    }

    /// Writes only when the path holds no file; says whether it did.
    pub fn create(self, bytes: impl AsRef<[u8]>) -> Result<bool> {
        let condition = self.options.condition(WhenThere::Skip);
        self.write_all(bytes.as_ref(), condition).map(|info| info.is_some())
    }

    /// A file written a piece at a time, which appears at its `commit`.
    pub fn upload(self) -> Result<Upload> {
        let whole = self.checked()?;
        #[cfg(feature = "sql")]
        if self.tx.is_some() {
            let refused = Error::invalid("an upload inside a transaction: put its bytes, which commit with it");
            return Err(self.files.fail(&whole, refused));
        }
        Upload::start(self.files.clone(), whole, self.options)
    }

    /// Holds the place of a file of `size` bytes for `hold`, before a byte of
    /// it is here: it counts toward the set's `max_size` and the folder's
    /// `max_folder_size` from this commit on, so that of the files reserved
    /// at once those that succeed fit together.
    ///
    /// ```no_run
    /// # use std::time::Duration;
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// # let (space, body) = ("42", vec![0; 512]);
    /// let files = store.files("spaces").max_folder_size(5 << 30).open()?;
    /// let hold = Duration::from_secs(15 * 60);
    /// let slot = files.folder(space).key("report.pdf").content_type("application/pdf").reserve(512, hold)?;
    /// slot.put(&body)?; // no reader sees it yet
    /// let report = slot.commit()?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// The call's type, meta and ttl are the file's, its ttl counted from the
    /// commit. A path holds one reservation at a time, a second is a
    /// `conflict`; a file at the path stays until the commit replaces it, and
    /// both count until then. Inside a database's transaction the place is
    /// held once it commits.
    pub fn reserve(self, size: u64, hold: Duration) -> Result<Slot> {
        let whole = self.checked()?;
        #[cfg(feature = "sql")]
        if let Some(tx) = self.tx {
            let reserved = self
                .files
                .reserving(&whole, &self.options, size, hold)
                .and_then(|reserving| super::tx::on_file(tx, self.files, |sql| reserving(sql).map(|(slot, _)| slot)));
            return reserved.map_err(|error| self.files.fail(&whole, error));
        }
        self.files.reserve(&whole, &self.options, size, hold).map_err(|error| self.files.fail(&whole, error))
    }

    /// [`FileCall::reserve`] for an awaited write, submitted as
    /// [`FileCall::delete_then`] is.
    #[cfg(feature = "async")]
    pub(crate) fn reserve_then(self, size: u64, hold: Duration, done: impl Done<Slot>) {
        let whole = match self.checked() {
            Ok(whole) => whole,
            Err(error) => return done(Err(error)),
        };
        let files = self.files.clone();
        match self.files.reserving(&whole, &self.options, size, hold) {
            Ok(reserving) => self.files.blobs.file.submit(0, reserving, move |reserved| {
                done(reserved.map_err(|error| files.fail(&whole, error)));
            }),
            Err(error) => done(Err(files.fail(&whole, error))),
        }
    }

    pub fn delete(self) -> Result<()> {
        let whole = self.files.whole(&self.path)?;
        #[cfg(feature = "sql")]
        if let Some(tx) = self.tx {
            let deleting = self.files.deleting(&whole, self.options.if_match);
            let deleted = super::tx::on_file(tx, self.files, |sql| deleting(sql).map(drop));
            return deleted.map_err(|error| self.files.fail(&whole, error));
        }
        self.files.delete_at(&whole, self.options.if_match).map_err(|error| self.files.fail(&whole, error))
    }

    /// Writes the file at `from` here too, sharing its bytes.
    pub fn copy_from(self, from: &str) -> Result<FileInfo> {
        self.copied(from, false)
    }

    /// Moves the file at `from` here in one write.
    pub fn rename_from(self, from: &str) -> Result<FileInfo> {
        self.copied(from, true)
    }

    fn copied(self, from: &str, rename: bool) -> Result<FileInfo> {
        let (source, target) = (self.files.whole(from)?, self.checked()?);
        #[cfg(feature = "sql")]
        if let Some(tx) = self.tx {
            let copied = refuse_onto_itself(&source, &target).and_then(|()| {
                let copying = self.files.copying(&source, &target, &self.options, rename);
                super::tx::on_file(tx, self.files, |sql| copying(sql).map(|(info, _)| info))
            });
            return copied.map_err(|error| self.files.fail(&target, error));
        }
        self.files.copy_to(&source, &target, &self.options, rename).map_err(|error| self.files.fail(&target, error))
    }

    /// The whole path, its options checked, as each verb that writes bytes or
    /// a row checks them first.
    fn checked(&self) -> Result<String> {
        let whole = self.files.whole(&self.path)?;
        self.options.check().map_err(|error| self.files.fail(&whole, error))?;
        Ok(whole)
    }

    /// The files, the path and the options: what an awaited call owns until
    /// its first poll makes the call again with [`Files::call`].
    #[cfg(feature = "async")]
    pub(crate) fn into_parts(self) -> (&'f Files, String, Options) {
        (self.files, self.path, self.options)
    }

    /// [`FileCall::upload`] waiting on no thread for the memory an upload
    /// holds: `done` is given the upload once that memory fits, on whichever
    /// thread gives memory back, or here when it fits now, and a path or an
    /// option that is not one here at once. What this returns takes the
    /// waiter out of line when it is dropped unanswered.
    #[cfg(feature = "async")]
    pub(crate) fn upload_then(self, done: impl FnOnce(Result<Upload>) + Send + 'static) -> Option<Waiting> {
        let whole = match self.checked() {
            Ok(whole) => whole,
            Err(error) => {
                done(Err(error));
                return None;
            }
        };
        let (files, options) = (self.files.clone(), self.options);
        Some(Upload::reserve_then(self.files, move |reserved| {
            let reserved = reserved.map_err(|error| files.fail(&whole, error));
            done(reserved.and_then(|reserved| Upload::reserved(files, whole, options, reserved)));
        }))
    }

    /// [`FileCall::delete`] for an awaited write, submitted: `done` is given
    /// its answer once its commit ends, on the thread that answers the commit.
    #[cfg(feature = "async")]
    pub(crate) fn delete_then(self, done: impl Done<()>) {
        let whole = match self.files.whole(&self.path) {
            Ok(whole) => whole,
            Err(error) => return done(Err(error)),
        };
        let deleting = self.files.deleting(&whole, self.options.if_match);
        let files = self.files.clone();
        self.files
            .blobs
            .file
            .submit(0, deleting, move |deleted| done(deleted.map_err(|error| files.fail(&whole, error))));
    }

    /// [`FileCall::copy_from`], or with `rename` [`FileCall::rename_from`],
    /// for an awaited write, submitted as [`FileCall::delete_then`] is.
    #[cfg(feature = "async")]
    pub(crate) fn copied_then(self, from: &str, rename: bool, done: impl Done<FileInfo>) {
        let wholes = self.files.whole(from).and_then(|source| Ok((source, self.checked()?)));
        let (source, target) = match wholes {
            Ok(wholes) => wholes,
            Err(error) => return done(Err(error)),
        };
        if let Err(error) = refuse_onto_itself(&source, &target) {
            return done(Err(self.files.fail(&target, error)));
        }
        let copying = self.files.copying(&source, &target, &self.options, rename);
        let files = self.files.clone();
        self.files
            .blobs
            .file
            .submit(0, copying, move |copied| done(copied.map_err(|error| files.fail(&target, error))));
    }

    /// Writes the whole file, or with `create` only where no file is; says
    /// what it wrote, nothing when a create found a file. The wire's put, a
    /// put another node passed on, and an awaited put of a large file, on the
    /// store's pool.
    #[cfg(any(feature = "wire", feature = "replication", feature = "async"))]
    pub(crate) fn written(self, bytes: &[u8], create: bool) -> Result<Option<FileInfo>> {
        let when_there = if create { WhenThere::Skip } else { WhenThere::Replace };
        let condition = self.options.condition(when_there);
        self.write_all(bytes, condition)
    }

    fn write_all(self, bytes: &[u8], condition: Condition) -> Result<Option<FileInfo>> {
        let whole = self.checked()?;
        #[cfg(feature = "sql")]
        if let Some(tx) = self.tx {
            let written = super::tx::write_in(tx, self.files, (&whole, &self.options), bytes, condition);
            return written.map_err(|error| self.files.fail(&whole, error));
        }
        let mut upload = Upload::start(self.files.clone(), whole, self.options)?;
        upload.take(bytes)?;
        upload.finish(condition)
    }
}

/// A `get_or_create` served the old file while the new one is made, which
/// [`FileCall::serve_stale`] begins.
#[derive(Debug)]
#[must_use = "a call does nothing until its verb"]
pub struct StaleCall<'f> {
    call: FileCall<'f>,
}

impl StaleCall<'_> {
    /// The file at the path made from the call's input; or the one made from
    /// another, at once and [`stale`](StoredFile::stale), while `work` makes
    /// the new one on a thread the store keeps for it, unless another call's
    /// does, a failure of it is kept, or the set's builds are at their bound;
    /// or, when no file is there, the one `work` makes, as
    /// [`FileCall::get_or_create`] makes it. A build in the background that
    /// fails leaves the old file, and no caller sees its error.
    ///
    /// ```no_run
    /// # use std::time::Duration;
    /// # fn latex(pages: &[String]) -> tinystore::Result<Vec<u8>> { Ok(pages.concat().into()) }
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// # let pages = vec!["one".to_owned()];
    /// let pdfs = store.files("pdfs").open()?;
    /// let call = pdfs.key("book/42.pdf").input(&pages).backoff(Duration::from_mins(10));
    /// let pdf = call.serve_stale().get_or_create(move || latex(&pages))?;
    /// println!("{}", if pdf.stale() { "the last one, while the new one is made" } else { "the new one" });
    /// # Ok(())
    /// # }
    /// ```
    pub fn get_or_create<T, E>(
        self,
        work: impl FnMut() -> std::result::Result<T, E> + Send + 'static,
    ) -> std::result::Result<StoredFile, E>
    where
        T: Into<super::Fill>,
        E: From<Error> + fmt::Display + 'static,
    {
        super::filling::get_or_create(&self.call.to_get_or_create()?, work, super::filling::make_behind)
    }
}

/// A set's name, as a file's is: short and plain.
fn check_name(name: &str) -> Result<()> {
    crate::text::check_name("a set's", name)
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
