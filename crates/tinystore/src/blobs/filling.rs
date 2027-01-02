//! `get_or_create`: a file made once on a miss. Who runs the function and who
//! waits is [`outcomes`]'s to decide, as it is for kv's `once`; here is where
//! a file lies, what it was made from and the failures kept of its path.
//!
//! A run's result lands only while the run still holds its path (BLOB-22): a
//! write or a delete of the path ends the run in its own transaction, before
//! the one that would land, and a run past its `timeout` holds it no more.
//! The store's directory is one process's, its `LOCK`'s, so a run is in this
//! process's memory and nothing of it is written.
//!
//! | How the run ended                 | What the calls that waited for it do           |
//! |-----------------------------------|------------------------------------------------|
//! | its file landed                   | read it                                        |
//! | its function gave `cache(false)`  | get the same bytes, which are written nowhere  |
//! | a put, a delete or a clear did it | look again: a file, another run, or theirs     |
//! | its function or its write failed  | fail with that error; the next call runs again |
//!
//! With an input, a file counts for a call only when it was made from that
//! input: one of another input, one put by hand and one of a release before
//! inputs were kept are made again, over the file there.

use std::collections::BTreeMap;
use std::fmt;
use std::hash::{BuildHasher, Hasher};
use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};

use super::change::Change;
use super::engine::Blobs;
use super::files::{Files, Landing, Options};
use super::info::{FileInfo, etag_of};
use super::read::{PIECE, StoredFile};
use super::upload::Upload;
use crate::clock::{from_unix_millis, millis};
use crate::memory::{PATIENCE, Reservation};
use crate::outcomes::{self, Asking, Builds, Input, Look, Mine, Runs, Shelf, Step, Stop};
use crate::sqlite::{own_work, sql_error};
use crate::sync::lock;
use crate::{CancellationToken, Error, ErrorKind, Result, Store};

/// How long a run holds its path unless `timeout` says: a function still
/// running then has lost it.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// How often the runs past their timeout are ended for the calls that wait
/// for a place while no call comes, which ends them too.
pub(crate) const ENDED_EVERY: Duration = Duration::from_secs(10);

const SELECT_FAILURE: &str = "select kind, message, until from _tinystore_blobs_failures
    where set_id = ?1 and path = ?2 and input = ?3 and until > ?4";
const KEEP_FAILURE: &str = "insert into _tinystore_blobs_failures (set_id, path, input, kind, message, until)
    values (?1, ?2, ?3, ?4, ?5, ?6)
    on conflict (set_id, path, input) do update set
        kind = excluded.kind, message = excluded.message, until = excluded.until";
const PURGE_FAILURES: &str = "delete from _tinystore_blobs_failures where until <= ?1";
pub(super) const FORGET_FAILURES: &str = "delete from _tinystore_blobs_failures where set_id = ?1 and path = ?2";
pub(super) const FORGET_FAILURES_UNDER: &str =
    "delete from _tinystore_blobs_failures where set_id = ?1 and path >= ?2 and path < ?3";

/// What a `get_or_create`'s function gives: the file's bytes, whole, as a
/// reader or in a file of this machine, and the type and the meta it is
/// written with when the call gave none.
///
/// ```no_run
/// # fn main() -> tinystore::Result<()> {
/// # let store = tinystore::Store::open("data", Default::default())?;
/// use tinystore::blobs::Fill;
///
/// let pages = store.files("pages").open()?;
/// let page = pages.key("7f3a.pdf").get_or_create(|| {
///     let pdf = std::fs::File::open("/tmp/7f3a.pdf").map_err(|error| tinystore::Error::io("the page", error))?;
///     Ok::<_, tinystore::Error>(Fill::reader(pdf).content_type("application/pdf")) // streamed, never whole in memory
/// })?;
/// # Ok(())
/// # }
/// ```
pub struct Fill {
    body: Body,
    content_type: Option<String>,
    meta: BTreeMap<String, String>,
    cache: bool,
}

enum Body {
    Bytes(Vec<u8>),
    Reader(Box<dyn Read + Send>),
    Path(PathBuf),
}

impl Fill {
    pub fn bytes(bytes: impl Into<Vec<u8>>) -> Fill {
        Fill::of(Body::Bytes(bytes.into()))
    }

    /// Bytes read to their end as they are written, a piece at a time.
    pub fn reader(reader: impl Read + Send + 'static) -> Fill {
        Fill::of(Body::Reader(Box::new(reader)))
    }

    /// The bytes of a file of this machine, read as they are written.
    pub fn file(path: impl Into<PathBuf>) -> Fill {
        Fill::of(Body::Path(path.into()))
    }

    /// The file's type, in place of the call's.
    pub fn content_type(mut self, content_type: impl Into<String>) -> Self {
        self.content_type = Some(content_type.into());
        self
    }

    /// A string of the program's the file carries; any given here take the
    /// place of the call's.
    pub fn meta(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.meta.insert(name.into(), value.into());
        self
    }

    /// Whether the file is kept at its path: `cache(false)` gives it to this
    /// call and to those that waited for it, and writes it nowhere: an older
    /// file at the path stays, and the next call runs its function again. For a
    /// stand-in made while what makes the real one is down. Its bytes lie in the store's memory until the last
    /// of those calls lets its file go.
    ///
    /// ```no_run
    /// # fn latex(source: &str) -> tinystore::Result<Vec<u8>> { Ok(source.into()) }
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// use tinystore::blobs::Fill;
    ///
    /// let pages = store.files("pages").open()?;
    /// let page = pages.key("7f3a.pdf").get_or_create(|| {
    ///     Ok::<_, tinystore::Error>(match latex("lecture") {
    ///         Ok(pdf) => Fill::bytes(pdf),
    ///         Err(_) => Fill::bytes("being made").cache(false),
    ///     })
    /// })?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn cache(mut self, cache: bool) -> Self {
        self.cache = cache;
        self
    }

    fn of(body: Body) -> Fill {
        Fill { body, content_type: None, meta: BTreeMap::new(), cache: true }
    }
}

impl fmt::Debug for Fill {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let body = match &self.body {
            Body::Bytes(bytes) => format!("{} bytes", bytes.len()),
            Body::Reader(_) => "a reader".to_owned(),
            Body::Path(path) => format!("{}", path.display()),
        };
        write!(f, "Fill({body})")
    }
}

impl From<Vec<u8>> for Fill {
    fn from(bytes: Vec<u8>) -> Fill {
        Fill::bytes(bytes)
    }
}

impl From<&[u8]> for Fill {
    fn from(bytes: &[u8]) -> Fill {
        Fill::bytes(bytes)
    }
}

impl From<String> for Fill {
    fn from(text: String) -> Fill {
        Fill::bytes(text)
    }
}

impl From<&str> for Fill {
    fn from(text: &str) -> Fill {
        Fill::bytes(text)
    }
}

/// What one `get_or_create` call came to, as the store's own metrics count it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Outcome {
    /// The file was there.
    Hit,
    /// An old file was there, served while a new one is to be made.
    Stale,
    /// It joined a run another call held, and read what that run wrote.
    Wait,
    /// It ran the function.
    Run,
    Failed,
}

impl Outcome {
    fn as_str(self) -> &'static str {
        match self {
            Outcome::Hit => "hit",
            Outcome::Stale => "stale",
            Outcome::Wait => "wait",
            Outcome::Run => "run",
            Outcome::Failed => "failed",
        }
    }

    /// Counts the call under its set.
    pub(crate) fn count(self, files: &Files) {
        let labels = [("set", files.name()), ("outcome", self.as_str())];
        files.blobs.probe.count("tinystore_files_get_or_create_total", &labels, 1.0);
    }
}

/// The runs of `get_or_create` under way in one file, by their whole path.
pub(crate) type Fills = Runs<String, Ending>;
/// How a wait for one ended.
#[cfg(feature = "wire")]
pub(crate) type FillEnd = outcomes::End<String, Ending>;
/// What a call that waits for one is called with.
#[cfg(feature = "wire")]
pub(crate) type FillWaiter = outcomes::Waiter<String, Ending>;

/// What a run tells the calls that waited for it, which no file says.
pub(crate) enum Ending {
    Failed(Error),
    Given(Arc<Given>),
}

/// A file a run made and wrote nowhere, in memory until the last call it was
/// given to lets it go.
pub(crate) struct Given {
    pub(super) info: FileInfo,
    pub(super) sha256: Vec<u8>,
    pub(super) bytes: Vec<u8>,
    _reserved: Reservation,
}

/// A call of `get_or_create` on one path, as the runs of its file ask it.
#[derive(Clone, Debug)]
pub(crate) struct Asked {
    pub(crate) files: Files,
    /// The whole path, its folder's segments among it.
    pub(crate) whole: String,
    pub(crate) options: Options,
    /// What the last look at the path found, which a run's log line says.
    pub(crate) found: Arc<Mutex<Found>>,
}

/// What lay at a path that a run makes a file for.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) enum Found {
    /// Never made, or gone: expired, evicted or deleted.
    #[default]
    Nothing,
    OfAnotherInput,
    /// Put by hand, or made by a call that gave no input.
    WithoutInput,
}

impl Found {
    fn why(self) -> &'static str {
        match self {
            Found::Nothing => "no file is there",
            Found::OfAnotherInput => "the one there was made from another input",
            Found::WithoutInput => "the one there was made without an input",
        }
    }
}

impl Asked {
    /// What the call brings beside its path: its input, its `timeout` and the
    /// bound of its set.
    pub(crate) fn asking(&self) -> Asking {
        Asking { bound: self.files.builds(), lasts: Some(millis(self.timeout())), ..Asking::here(self.options.input) }
    }

    /// How long a run of the call holds its path.
    pub(crate) fn timeout(&self) -> Duration {
        self.options.timeout.unwrap_or(TIMEOUT)
    }

    /// The run of the path that is this call's, its function one the call
    /// does not wait for on this thread.
    pub(crate) fn filling(&self, mine: Mine<String, Ending>) -> Filling {
        self.started(mine, Stop::after)
    }

    /// The run of the path that is this call's, its function run here and
    /// told to stop by the call's own tokens too.
    fn filling_here(&self, mine: Mine<String, Ending>) -> Filling {
        self.started(mine, Stop::with_its_caller)
    }

    fn started(&self, mine: Mine<String, Ending>, stop: impl Fn(Result<Store>, Duration) -> Stop) -> Filling {
        let why = lock(&self.found).why();
        tracing::debug!(target: "tinystore", set = self.files.name(), path = %self.whole, why, "blobs: a file is built");
        let stop = stop(self.files.blobs.store(), self.timeout());
        Filling { asked: self.clone(), mine, stop }
    }

    /// What the run the call waited for told it: the file made and not kept,
    /// or the failure.
    pub(crate) fn told(&self, ending: &Ending) -> Result<StoredFile> {
        match ending {
            Ending::Failed(error) => Err(error.duplicate()),
            Ending::Given(given) => Ok(StoredFile::given(given, &self.files, &self.whole)),
        }
    }

    /// The key of the failures kept of the call's input.
    fn failures_of(&self) -> (i64, &str, &[u8]) {
        (self.files.set, &self.whole, self.options.input.as_ref().map_or(&[], Input::bytes))
    }
}

impl Shelf for Asked {
    type Path = String;
    type Told = Ending;
    type Answer = StoredFile;

    fn runs(&self) -> &Arc<Fills> {
        &self.files.blobs.fills
    }

    fn key(&self) -> Result<(i64, String)> {
        Ok((self.files.set, self.whole.clone()))
    }

    fn now(&self) -> i64 {
        self.files.blobs.now()
    }

    fn look(&self) -> Result<Look<StoredFile>> {
        let file = self.files.get_whole(&self.whole)?;
        *lock(&self.found) = match &file {
            None => Found::Nothing,
            Some(file) if file.made_from.is_none() => Found::WithoutInput,
            Some(_) => Found::OfAnotherInput,
        };
        let Some(file) = file else { return Ok(Look::Nothing) };
        if self.runs().counts(self.options.input, file.made_from) {
            return Ok(Look::Good(file));
        }
        Ok(if self.options.serve_stale { Look::Old(file.served_stale()) } else { Look::Nothing })
    }

    /// The failure a run of this input kept, until its `backoff` is over.
    fn failure(&self, _behind: bool) -> Result<Option<Error>> {
        let ((set, path, input), now) = (self.failures_of(), self.now());
        let kept: Option<(String, String, i64)> = self
            .files
            .blobs
            .file
            .read(|connection| {
                connection
                    .prepare_cached(SELECT_FAILURE)
                    .and_then(|mut select| {
                        let read = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?, row.get(2)?));
                        select.query_row(params![set, path, input, now], read).optional()
                    })
                    .map_err(|error| sql_error("blobs: a path's failure", error))
            })
            .map_err(|error| error.within(self.shown()))?;
        Ok(kept.map(|(kind, message, until)| {
            let kind = ErrorKind::named(&kind).unwrap_or(ErrorKind::Conflict);
            Error::new(kind, message).naming("retryAt", until.to_string())
        }))
    }

    fn shown(&self) -> String {
        format!("{}: {:?}", self.files.describe(), self.whole)
    }
}

/// A run a call holds its path for; dropping it ends the run, and the calls
/// that waited for it look again, or get what it told.
pub(crate) struct Filling {
    asked: Asked,
    mine: Mine<String, Ending>,
    stop: Stop,
}

impl Filling {
    #[cfg(any(feature = "wire", feature = "async"))]
    pub(crate) fn asked(&self) -> &Asked {
        &self.asked
    }

    /// Runs `work`, the call's function or a poll of it, on this thread, under
    /// the token that tells it to stop.
    pub(crate) fn inside<R>(&self, work: impl FnOnce() -> R) -> R {
        self.mine.inside(|| self.stop.token().run(work))
    }

    /// What tells the function to stop, its time over or its store closing.
    pub(crate) fn stop(&self) -> &CancellationToken {
        self.stop.token()
    }

    /// What the write of its file carries: its number, which the write checks
    /// still holds the path, and what the file is made from.
    pub(crate) fn landing(&self) -> Landing {
        Landing { run: self.mine.number(), input: self.asked.options.input }
    }

    /// Ends the run with what its function gave: writes the file, unless the
    /// run lost its path, or hands out the one it is not to keep. None when a
    /// look at the path says what came of it. A failure is every waiting
    /// call's too.
    pub(crate) fn finish(mut self, fill: Fill) -> Result<Option<StoredFile>> {
        let finished = self.options_of(&fill).and_then(|options| {
            if fill.cache {
                return self.write(fill.body, options).map(|()| None);
            }
            let given = self.hold(fill.body, &options)?;
            Ok(Some(self.give(given)))
        });
        finished.inspect_err(|error| self.fail(error.duplicate()))
    }

    /// The call's options, the function's type and meta in the place of its
    /// own.
    fn options_of(&self, fill: &Fill) -> Result<Options> {
        let mut options = Options { fill: Some(self.landing()), ..self.asked.options.clone() };
        if let Some(content_type) = &fill.content_type {
            options.content_type = Some(content_type.clone());
        }
        if !fill.meta.is_empty() {
            options.meta = fill.meta.clone();
            options.meta_given = true;
        }
        options.check().map_err(|error| error.within(self.asked.shown()))?;
        Ok(options)
    }

    fn write(&self, body: Body, options: Options) -> Result<()> {
        let mut upload = Upload::start(self.asked.files.clone(), self.asked.whole.clone(), options)?;
        match body {
            Body::Bytes(bytes) => upload.take(&bytes)?,
            Body::Reader(reader) => pour(reader, |piece| upload.take(piece))?,
            Body::Path(path) => pour(self.open(&path)?, |piece| upload.take(piece))?,
        }
        upload.publish(true).map(drop)
    }

    /// Takes the bytes of a file not to be kept into the store's memory.
    fn hold(&self, body: Body, options: &Options) -> Result<Given> {
        const WHAT: &str = "blobs: a file given out and not kept";
        let blobs = &self.asked.files.blobs;
        let named = |error: Error| error.within(self.asked.shown());
        let mut reserved = blobs.memory.reserve(0, WHAT, PATIENCE).map_err(named)?;
        let mut bytes = Vec::new();
        let mut take = |piece: &[u8]| {
            reserved.grow(piece.len() as u64, WHAT).map_err(named)?;
            bytes.extend_from_slice(piece);
            Ok(())
        };
        match body {
            Body::Bytes(whole) => take(&whole)?,
            Body::Reader(reader) => pour(reader, take)?,
            Body::Path(path) => pour(self.open(&path)?, take)?,
        }
        let sha256 = Sha256::digest(&bytes).to_vec();
        let info = FileInfo {
            path: self.asked.files.folder.relative(&self.asked.whole).to_owned(),
            size: bytes.len() as u64,
            etag: etag_of(&sha256),
            content_type: options.content_type(),
            last_modified: from_unix_millis(blobs.now()),
            expires: None,
            meta: options.meta.clone(),
        };
        Ok(Given { info, sha256, bytes, _reserved: reserved })
    }

    fn open(&self, path: &std::path::Path) -> Result<std::fs::File> {
        std::fs::File::open(path)
            .map_err(|error| Error::io(format!("blobs: open {}", path.display()), error).within(self.asked.shown()))
    }

    /// Gives a file not to be kept to the calls that wait, as the run ends,
    /// and to this one.
    fn give(&mut self, given: Given) -> StoredFile {
        let given = Arc::new(given);
        self.mine.tell(Ending::Given(Arc::clone(&given)));
        StoredFile::given(&given, &self.asked.files, &self.asked.whole)
    }

    /// Gives the calls that wait what a client's function made and did not
    /// keep; says what it carries.
    #[cfg(feature = "wire")]
    pub(crate) fn given(
        &mut self,
        bytes: Vec<u8>,
        content_type: Option<String>,
        meta: BTreeMap<String, String>,
    ) -> Result<FileInfo> {
        let fill = Fill { content_type, meta, ..Fill::bytes(Vec::new()) };
        let options = self.options_of(&fill)?;
        let given = self.hold(Body::Bytes(bytes), &options)?;
        Ok(self.give(given).info().clone())
    }

    /// Ends the run with `failure`, which every call that waited for it gets,
    /// and every call of its input until the call's `backoff` is over.
    pub(crate) fn fail(&mut self, failure: Error) {
        // a caller that gave up, or a store that closed, says nothing of the file
        let lasting = !matches!(failure.kind(), ErrorKind::Cancelled | ErrorKind::Closed);
        if let Some(after) = self.asked.options.backoff.filter(|_| lasting)
            && let Err(error) = self.keep_failure(&failure, after)
        {
            tracing::warn!(
                target: "tinystore",
                %error,
                "a getOrCreate's failure was not kept; the next call of its path runs its function again",
            );
        }
        self.mine.tell(Ending::Failed(failure));
    }

    fn keep_failure(&self, failure: &Error, after: Duration) -> Result<()> {
        let blobs = Arc::clone(&self.asked.files.blobs);
        let (set, path, input) = self.asked.failures_of();
        let (key, input, run) = ((set, path.to_owned()), input.to_vec(), self.mine.number());
        let (kind, message) = (failure.kind().as_str(), failure.what().to_owned());
        self.asked.files.blobs.file.write(message.len(), move |tx| {
            let change = Change::new(tx, &blobs);
            // a write or a delete of the path meanwhile says that the failure is past
            if !blobs.fills.is_held_by(&key, run, change.now) {
                return Ok(());
            }
            let until = change.now.saturating_add(millis(after));
            change.execute(KEEP_FAILURE, params![key.0, key.1, input, kind, message, until])
        })
    }
}

impl fmt::Debug for Filling {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Filling({})", self.asked.shown())
    }
}

/// Gives `take` every byte `reader` has, a piece at a time.
fn pour(mut reader: impl Read, mut take: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let mut piece = vec![0; PIECE];
    loop {
        match reader.read(&mut piece) {
            Ok(0) => return Ok(()),
            Ok(read) => take(&piece[..read])?,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(Error::io("blobs: read what a getOrCreate's function gave", error)),
        }
    }
}

impl Blobs {
    /// Deletes the failures whose `backoff` is over, which no call reads.
    pub(super) fn forget_failures_over(self: &Arc<Self>) -> Result<()> {
        let blobs = Arc::clone(self);
        own_work(|| {
            self.file.write(0, move |tx| {
                let change = Change::new(tx, &blobs);
                change.execute(PURGE_FAILURES, params![change.now])
            })
        })
    }
}

/// The file at the path, or the one `work` makes, written once while the
/// calls of the path wait for it: the blocking `get_or_create`. An old file
/// served with a run `behind` it hands that run and `work` on.
pub(super) fn get_or_create<T, E, W>(
    asked: &Asked,
    mut work: W,
    behind: impl FnOnce(Filling, W),
) -> std::result::Result<StoredFile, E>
where
    T: Into<Fill>,
    E: From<Error> + fmt::Display + 'static,
    W: FnMut() -> std::result::Result<T, E>,
{
    let asking = asked.asking();
    let mut outcome = Outcome::Hit;
    let answered = loop {
        let mine = match outcomes::settle(asked, &asking) {
            Err(error) => break Err(E::from(error)),
            Ok((step, waited)) => {
                outcome = outcome.max(if waited { Outcome::Wait } else { Outcome::Hit });
                match step {
                    Step::Kept(file) => break Ok(file),
                    Step::Told(ending) => break asked.told(&ending).map_err(E::from),
                    Step::Yours(mine) => mine,
                    Step::Old(file, mine) => {
                        outcome = Outcome::Stale;
                        if let Some(mine) = mine {
                            behind(asked.filling(mine), work);
                        }
                        break Ok(file);
                    }
                    Step::Wait(_) => continue,
                }
            }
        };
        outcome = Outcome::Run;
        let mut filling = asked.filling_here(mine);
        let fill = match filling.inside(&mut work) {
            Ok(fill) => fill.into(),
            // one told to stop says nothing of the file: the calls that wait look again
            Err(error) if filling.stop().is_cancelled() => break Err(error),
            Err(error) => {
                filling.fail(failure_of(&error).within(asked.shown()));
                break Err(error);
            }
        };
        match filling.finish(fill) {
            Ok(Some(given)) => break Ok(given),
            // landed, or lost to a write or its timeout: either way the path says now
            Ok(None) => {}
            Err(error) => break Err(E::from(error)),
        }
    };
    if answered.is_err() {
        outcome = Outcome::Failed;
    }
    outcome.count(&asked.files);
    answered
}

/// Makes the file after an old one on the store's build threads, while the old
/// one is served: its failure is no caller's, and keeps the old file.
pub(super) fn make_behind<T, E>(
    mut filling: Filling,
    mut work: impl FnMut() -> std::result::Result<T, E> + Send + 'static,
) where
    T: Into<Fill>,
    E: fmt::Display + 'static,
{
    let Ok(builds) = filling.asked.files.blobs.store().and_then(|store| Builds::of(&store)) else { return };
    builds.run(Box::new(move || {
        let files = filling.asked.files.clone();
        let made = match catch_unwind(AssertUnwindSafe(|| filling.inside(&mut work))) {
            Ok(Ok(fill)) => filling.finish(fill.into()).map(drop).is_ok(),
            Ok(Err(_)) if filling.stop().is_cancelled() => false,
            Ok(Err(error)) => {
                filling.fail(failure_of(&error).within(filling.asked.shown()));
                false
            }
            Err(_) => {
                filling.fail(panicked().within(filling.asked.shown()));
                false
            }
        };
        (if made { Outcome::Run } else { Outcome::Failed }).count(&files);
    }));
}

/// What the calls that waited for a run whose function panicked get.
pub(crate) fn panicked() -> Error {
    Error::new(ErrorKind::Conflict, "the function that makes the file panicked")
}

/// What the calls that waited for a run whose function failed with `error`
/// get: the store's own error as it is, any other `conflict`, its text
/// kept: the call may run the function itself by calling again, and no
/// client's link resends a conflict as it resends an `unavailable`.
pub(crate) fn failure_of<E: fmt::Display + 'static>(error: &E) -> Error {
    match (error as &dyn std::any::Any).downcast_ref::<Error>() {
        Some(error) => error.duplicate(),
        None => Error::new(ErrorKind::Conflict, format!("the function that makes the file failed: {error}")),
    }
}

/// 63 bits for a hold's id that no earlier call gave, as records' event
/// ids draw theirs: SipHash of a count under keys std draws from the system.
pub(super) fn drawn() -> i64 {
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    i64::try_from(hasher.finish() >> 1).unwrap_or_default()
}

#[cfg(test)]
#[path = "filling_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "inputs_tests.rs"]
mod inputs_tests;
