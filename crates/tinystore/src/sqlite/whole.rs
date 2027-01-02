//! A database's file copied as one file rather than a page at a time, so that
//! a disk that shares blocks between files gives the copy at once and writes
//! none of it again.
//!
//! A reader holds the moment while the file is copied under it:
//!
//! ```text
//! frames 1 … M of the WAL     what the reader's moment is of; none of them changes while it reads
//! the file                    checkpoints may write pages into it meanwhile, each of a frame up to M
//! the copy: file, frames 1…M  SQLite recovers it: a page copied before, after or during its
//!                             checkpoint is read from its frame
//! ```
//!
//! It stands on two rules of SQLite's WAL (sqlite.org/wal.html,
//! sqlite.org/walformat.html): a checkpoint stops at the frame a reader began
//! at, and a writer starts the WAL over only when all of it is in the file
//! and no reader uses it. So frames up to M stay as they are while the reader
//! holds them, and pages past M never reach the file. Where all of the WAL is
//! in the file already, the reader holds the file alone: no checkpoint
//! writes it, the WAL may start over, and the file is the moment without it.
//!
//! On Unix a process that closes any descriptor of a file loses every lock
//! it holds on it, SQLite's own among them (sqlite.org/howtocorrupt.html,
//! 2.2). So the file is read there through one descriptor that its `File`
//! keeps for as long as its connections, and not by its path.

use std::fs;
use std::io::{self, Read as _};
use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::Connection;

use super::capture::wal_of;
use super::given::own;

/// Says how many frames the WAL holds and how many of them are in the file,
/// and checkpoints none.
const WHERE: &str = own!("pragma wal_checkpoint(noop)");
const PAGE_SIZE: &str = "pragma page_size";

/// Where a WAL stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Standing {
    frames: u64,
    in_the_file: u64,
    /// The WAL's own number, another each time it starts over.
    salts: [u8; 8],
}

impl Standing {
    /// Where the WAL beside `path` stands, as `connection`, which is in no
    /// transaction, finds it.
    pub(super) fn of(path: &Path, connection: &Connection) -> rusqlite::Result<Standing> {
        let counted = |row: &rusqlite::Row<'_>| Ok((row.get::<_, i64>(1)?, row.get::<_, i64>(2)?));
        let (frames, in_the_file) = connection.query_row(WHERE, [], counted)?;
        // -1 for a file without a WAL
        let (frames, in_the_file) = (u64::try_from(frames).unwrap_or(0), u64::try_from(in_the_file).unwrap_or(0));
        Ok(Standing { frames, in_the_file, salts: salts_of(path).unwrap_or_default() })
    }

    /// Whether nothing was committed between this look and `after`, so that a
    /// read begun between them is of what both saw.
    pub(super) fn is_still(&self, after: &Standing) -> bool {
        (self.frames, self.salts) == (after.frames, after.salts)
    }

    /// The frames a copy of the file needs beside it: none when the file
    /// holds them all.
    pub(super) fn needed(&self) -> u64 {
        if self.in_the_file == self.frames { 0 } else { self.frames }
    }
}

/// The bytes of a WAL's header that name its generation.
fn salts_of(path: &Path) -> io::Result<[u8; 8]> {
    let mut header = [0; 24];
    fs::File::open(wal_of(path))?.read_exact(&mut header)?;
    Ok(header[16..].try_into().expect("8 of its 24 bytes"))
}

/// The one descriptor a file's bytes are read through on Unix, opened by the
/// first copy; elsewhere a lock is its handle's, and the path does.
#[derive(Clone, Debug, Default)]
pub(crate) struct Descriptor(Arc<Mutex<Option<fs::File>>>);

impl Descriptor {
    /// Never closed: for a file this process may have open through a `File`
    /// that whoever copies it does not know.
    pub(super) fn kept_for_good() -> Descriptor {
        let descriptor = Descriptor::default();
        std::mem::forget(descriptor.clone());
        descriptor
    }

    /// Lets the file go, once no connection of this process is on it.
    pub(super) fn close(&self) {
        crate::sync::lock(&self.0).take();
    }

    /// Copies the file at `path` to `target`, sharing its blocks where the
    /// disk does.
    #[cfg(unix)]
    fn copy(&self, path: &Path, target: &Path) -> io::Result<()> {
        use std::io::Seek as _;

        let mut kept = crate::sync::lock(&self.0);
        if kept.is_none() {
            *kept = Some(fs::File::open(path)?);
        }
        let mut file = kept.as_ref().expect("opened just above");
        file.rewind()?;
        io::copy(&mut file, &mut fs::File::create_new(target)?).map(drop)
    }

    #[cfg(not(unix))]
    fn copy(&self, path: &Path, target: &Path) -> io::Result<()> {
        fs::copy(path, target).map(drop)
    }
}

/// Copies the file at `path` to `target`, which is not there yet, with the
/// first `frames` of its WAL beside it, while `reader` holds the moment they
/// are of.
pub(super) fn copy(
    (path, descriptor): (&Path, &Descriptor),
    target: &Path,
    (frames, reader): (u64, &Connection),
) -> io::Result<()> {
    descriptor.copy(path, target)?;
    if frames == 0 {
        return Ok(());
    }
    let page: u64 = reader.query_row(PAGE_SIZE, [], |row| row.get::<_, u32>(0)).map_err(io::Error::other)?.into();
    let bytes = HEADER + frames * (FRAME_HEADER + page);
    let mut wal = fs::File::open(wal_of(path))?.take(bytes);
    let copied = io::copy(&mut wal, &mut fs::File::create_new(wal_of(target))?)?;
    if copied == bytes { Ok(()) } else { Err(io::Error::other("its WAL is shorter than its frames")) }
}

const HEADER: u64 = 32;
const FRAME_HEADER: u64 = 24;

/// Whether the copy at `connection` holds the `frames` it was given beside
/// it, as SQLite recovered them.
pub(super) fn recovered(connection: &Connection, frames: u64) -> rusqlite::Result<bool> {
    connection
        .query_row(WHERE, [], |row| row.get::<_, i64>(1))
        .map(|found| found == i64::try_from(frames).unwrap_or(-1))
}
