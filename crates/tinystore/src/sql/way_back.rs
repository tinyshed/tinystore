//! The way back from a migration: a copy of the database kept from before an
//! open applies what shipped, the newest so many of them, and the database
//! taken back to the newest.
//!
//! ```text
//! data/sql/app.db                 applied 0001 to 0004
//! data/sql/app.before-0004        as it was before 0004 was applied
//! data/sql/app.before-0004.blobs  the bytes of its files then, linked
//! data/sql/app.before-0002        the one before that
//! ```
//!
//! `tinystore migrate --take-back` says what is lost and asks. The library
//! gives it what it says, and promises a program nothing of this module.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use rusqlite::Connection;

use super::applying::Applying;
use super::copies::{self, Copied, Place, gone};
use super::database::Database;
use super::engine::{described, folder_of};
use crate::engine::Guest;
use crate::sqlite::{File, query_cached, quote_ident, read_copy, sql_error};
use crate::staging::link_all;
use crate::{Error, Result, Store};

/// The copies an open keeps of one database.
pub(super) struct KeptCopies<'k> {
    pub(super) store: &'k Store,
    pub(super) name: &'k str,
    pub(super) backup: bool,
    /// How many are kept, the newest.
    pub(super) most: usize,
}

impl KeptCopies<'_> {
    /// Keeps the database as it stands, its writer held by the caller, before
    /// the migration numbered `version`; older copies past the newest go, and
    /// so do those of a history the database was since taken back from.
    pub(super) fn keep(&self, version: u32, (file, guests): (&File, &[Guest]), applying: &Applying) -> Result<()> {
        let kept = || -> Result<()> {
            let folder = folder_of(self.backup);
            let source = file.source()?.writer_held();
            let copy = copies::copy(self.store, &Copied { name: self.name, folder, source, guests })?;
            let place = place_of(self.store.dir(), folder, self.name, version);
            place.remove()?;
            copy.name(&place)?;
            self.drop_others(version)
        };
        let doing = format!("copying the database before migration {version:04}");
        applying.telling(&doing, kept).map_err(|error| error.within(doing))
    }

    fn drop_others(&self, newest: u32) -> Result<()> {
        let all = all_of(self.store.dir(), folder_of(self.backup), self.name);
        let (older, undone): (Vec<_>, Vec<_>) = all.into_iter().partition(|(version, _)| *version <= newest);
        older.iter().rev().skip(self.most.max(1)).chain(&undone).try_for_each(|(_, place)| place.remove())
    }
}

/// Where the copy of `name` from before the migration `version` lies.
fn place_of(dir: &Path, folder: &str, name: &str, version: u32) -> Place {
    let file = dir.join(folder).join(format!("{name}{BEFORE}{version:04}"));
    let mut bytes = file.as_os_str().to_owned();
    bytes.push(".blobs");
    Place { file, bytes: PathBuf::from(bytes) }
}

const BEFORE: &str = ".before-";

/// The copies kept of `name`, each with the migration it is from before, in
/// their order.
fn all_of(dir: &Path, folder: &str, name: &str) -> Vec<(u32, Place)> {
    let start = format!("{name}{BEFORE}");
    let entries = fs::read_dir(dir.join(folder)).into_iter().flatten().flatten();
    let version = |entry: fs::DirEntry| entry.file_name().to_str()?.strip_prefix(&start)?.parse::<u32>().ok();
    let mut versions: Vec<u32> = entries.filter_map(version).collect();
    versions.sort_unstable();
    versions.into_iter().map(|version| (version, place_of(dir, folder, name, version))).collect()
}

/// The newest copy a database may be taken back to, and what taking it back
/// loses.
#[derive(Debug)]
pub struct WayBack {
    database: Database,
    place: Place,
    before_drafts: PathBuf,
    /// When the copy was made, which nothing written since is in.
    pub made: SystemTime,
    /// The migrations it takes back, by name, the first applied first.
    pub undone: Vec<String>,
    /// How many rows each table holds and held, where telling is quick.
    pub tables: Vec<Rows>,
    /// The copies older than this one, which stay.
    pub older: usize,
}

/// How many rows a table holds now and held in the copy: none where it is
/// not there, or where counting them takes long.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rows {
    pub table: String,
    pub now: Option<u64>,
    pub then: Option<u64>,
}

/// How long every table's rows may take to count together.
const COUNTED_WITHIN: Duration = Duration::from_secs(2);

const APPLIED: &str = "select name from _tinystore_migrations where history = 'migrations' order by version";
const TABLES: &str = "select name from sqlite_schema where type = 'table' and rootpage > 0
    and name not glob 'sqlite_*' and name not glob '_tinystore_*' order by name";

impl WayBack {
    /// The way back of the database `name`, which this store holds alone; a
    /// database with no copy to go back to is `NotFound`.
    pub fn of(store: &Store, name: &str, backup: bool) -> Result<WayBack> {
        let found = || -> Result<WayBack> {
            let folder = folder_of(backup);
            refuse_a_node(store.dir(), folder, name)?;
            let database = store.database(name).backup(backup).open()?;
            let applied: Vec<String> = database.file().read(|connection| names(connection, APPLIED))?;
            let mut kept = all_of(store.dir(), folder, name);
            // one from before a migration the file has not applied is of a history it was taken back from
            kept.retain(|(version, _)| *version as usize <= applied.len());
            let Some((_, place)) = kept.pop() else {
                return Err(Error::not_found(
                    "no copy from before a migration: a database opened with migration_copies keeps them",
                ));
            };
            let held = read_copy(&place.file, |connection| Ok(names(connection, APPLIED)))??;
            let made = fs::metadata(&place.file).and_then(|file| file.modified());
            Ok(WayBack {
                made: made.map_err(|error| Error::io(place.file.display().to_string(), error))?,
                undone: applied.into_iter().skip(held.len()).collect(),
                tables: counted(&database, &place.file)?,
                older: kept.len(),
                before_drafts: store.dir().join(folder).join(format!("{name}.before-drafts")),
                database,
                place,
            })
        };
        found().map_err(|error| error.within(described(name)))
    }

    /// Takes the database back to the copy, which goes: the migrations
    /// undone, and all that was written since.
    pub fn take(self) -> Result<()> {
        let taken = || -> Result<()> {
            let bytes = self.database.file().path().with_extension("blobs");
            // put back first: what the rows then name is there, and what they do not, the files' next open removes
            link_back(&self.place.bytes, &bytes)?;
            self.database.file().take_back(&self.place.file)?;
            gone(&self.before_drafts, |copy| fs::remove_file(copy))?;
            self.place.remove()
        };
        taken().map_err(|error| error.within(self.database.shown()))
    }
}

/// Puts back the bytes of files the database dropped since the copy at
/// `kept`; those it still has stay as they are.
fn link_back(kept: &Path, now: &Path) -> Result<()> {
    if !kept.is_dir() {
        return Ok(());
    }
    let missing = kept.with_extension("missing");
    gone(&missing, |folder| fs::remove_dir_all(folder))?;
    for object in link_all(&kept.join("objects"), &missing)? {
        let (from, to) = (missing.join(&object), now.join("objects").join(&object));
        if to.exists() {
            continue;
        }
        let failed = |error| Error::io(format!("put back {}", to.display()), error);
        fs::create_dir_all(to.parent().unwrap_or(now)).map_err(failed)?;
        fs::rename(&from, &to).map_err(failed)?;
    }
    gone(&missing, |folder| fs::remove_dir_all(folder))
}

/// Refuses a database a node logs or copies: written back past the log, its
/// copies would not follow.
fn refuse_a_node(dir: &Path, folder: &str, name: &str) -> Result<()> {
    if !dir.join("log").join(folder).join(format!("{name}.db")).exists() {
        return Ok(());
    }
    Err(crate::reasons::SQL_WAY_BACK_ON_NODE
        .error("a way back in a file a node keeps, whose copies would not follow it back"))
}

/// The rows of each table of the program's now and in `copy`, those that can
/// be counted in the time there is.
fn counted(database: &Database, copy: &Path) -> Result<Vec<Rows>> {
    let until = Instant::now() + COUNTED_WITHIN;
    let now = database.file().read(|connection| counts(connection, until))?;
    let then = read_copy(copy, |connection| Ok(counts(connection, until)))??;
    let mut tables: Vec<Rows> = Vec::new();
    for (table, now) in now {
        let then = then.iter().find(|(held, _)| *held == table).and_then(|(_, rows)| *rows);
        tables.push(Rows { table, now, then });
    }
    let dropped = then.into_iter().filter(|(held, _)| !tables.iter().any(|rows| rows.table == *held));
    let dropped: Vec<Rows> = dropped.map(|(table, then)| Rows { table, now: None, then }).collect();
    tables.extend(dropped);
    Ok(tables)
}

/// Each table's rows, none for those left once `until` has come: a count
/// reads a whole index, so it stops inside one too.
fn counts(connection: &Connection, until: Instant) -> Result<Vec<(String, Option<u64>)>> {
    let tables = names(connection, TABLES)?;
    let count = |table: String| -> Result<(String, Option<u64>)> {
        if Instant::now() >= until {
            return Ok((table, None));
        }
        let text = format!("select count(*) from {}", quote_ident(&table));
        let counted = within(connection, until, || connection.query_row(&text, [], |row| row.get::<_, i64>(0)));
        match counted {
            Ok(rows) => Ok((table, Some(rows.unsigned_abs()))),
            Err(error) if error.sqlite_error_code() == Some(rusqlite::ErrorCode::OperationInterrupted) => {
                Ok((table, None))
            }
            Err(error) => Err(sql_error(format!("count the rows of {table}"), error)),
        }
    };
    tables.into_iter().map(count).collect()
}

/// Runs `read`, interrupted once `until` has come.
fn within<T>(connection: &Connection, until: Instant, read: impl FnOnce() -> T) -> T {
    let (stop, done) = (connection.get_interrupt_handle(), std::sync::mpsc::channel::<()>());
    std::thread::scope(|scope| {
        let (ended, ends) = done;
        scope.spawn(move || {
            let left = until.saturating_duration_since(Instant::now());
            if ends.recv_timeout(left) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                stop.interrupt();
            }
        });
        let _ended = ended;
        read()
    })
}

fn names(connection: &Connection, select: &str) -> Result<Vec<String>> {
    query_cached(connection, (select, "its names"), [], |row| row.get(0))
}

#[cfg(test)]
#[path = "way_back_tests.rs"]
mod tests;
