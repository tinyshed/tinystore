//! A snapshot: a copy of every engine's files in a directory of the store's
//! own, on the disk the data is on, all of them one moment of the store, so
//! that a row of one file that names what another holds is copied with what
//! it names. The engines open name their files and keep working; the files
//! of one no handle opened are copied as they lie, at the same moment, and a
//! file blobs keeps is linked once blobs.db is copied.
//!
//! ```text
//! data/.snapshot-1a2b3c/kv.db            kv's, named by kv
//! data/.snapshot-1a2b3c/sql/app.db       a database no handle opened, from its file
//! data/.snapshot-1a2b3c/blobs/objects/…  a link to each file blobs.db's copy names
//! data/.snapshot-1a2b3c/LOCK             held while the backup runs
//! ```

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;

use crate::engine::{Copied, Copying, Then};
use crate::sqlite::Source;
use crate::staging::{Staging, bytes_of, link_all};
use crate::{Error, Result, Store};

/// What a snapshot's directory starts with, which no engine's file does, and
/// a store's open removes once no backup holds it.
pub(super) const PREFIX: &str = crate::store::SNAPSHOT;

/// The engines' files a store's directory may hold besides those of `sql/`
/// and `blobs/`, by their names in it.
pub(super) const FILES: [(&str, &str); 5] = [
    ("kv.db", "kv"),
    ("jobs.db", "jobs"),
    ("records.db", "records"),
    ("metrics.db", "metrics"),
    ("search.db", "search"),
];

/// A copy of every engine's files, removed with its directory once dropped.
pub(super) struct Snapshot {
    staging: Staging,
    pub(super) files: Vec<Copied>,
}

impl Snapshot {
    pub(super) fn dir(&self) -> &Path {
        self.staging.dir()
    }
}

/// Copies every engine's files at one moment: those open name theirs, and
/// the files of those that are not are found as they lie.
pub(super) fn take(store: &Store) -> Result<Snapshot> {
    let (engines, claimed) = store.engines_open()?;
    let staging = Staging::in_store(store.dir())?;
    let mut copied_files = Vec::new();
    let copying = engines.iter().map(|engine| engine.snapshot()).collect::<Result<Vec<Copying<'_>>>>()?;
    let mut files = Vec::new();
    let mut at_the_moment = Vec::new();
    for engine in copying {
        files.extend(engine.files);
        at_the_moment.extend(engine.at_the_moment);
    }
    let named: HashSet<String> = files.iter().map(|(copied, _)| copied.name.clone()).collect();
    let unopened = Unopened { store: store.dir(), into: &staging, claimed: &claimed, named: &named };
    files.extend(unopened.databases()?);
    room_for(store, &files)?;
    let mut to_copy = Vec::with_capacity(files.len());
    for (copied, source) in files {
        to_copy.push((source, staging.place(&copied.name)?));
        copied_files.push(copied);
    }
    let then = crate::sqlite::copy_at_one_moment(store.gate(), &to_copy, || {
        at_the_moment.into_iter().map(|at_the_moment| at_the_moment()).collect::<Vec<Then<'_>>>()
    })?;
    for then in then {
        copied_files.extend(then(staging.dir())?);
    }
    // the bytes of a blobs no handle opened, beside blobs.db or a database's
    // file, which nothing removes while it is not open
    let folders: Vec<String> = copied_files.iter().filter_map(|copied| folder_of(&copied.name)).collect();
    for folder in folders.into_iter().filter(|folder| !claimed.contains(folder)) {
        copied_files.extend(unopened.objects(&folder)?);
    }
    Ok(Snapshot { staging, files: copied_files })
}

/// Refuses a snapshot that would leave the disk less free than the store
/// keeps, before a byte of it is copied: it lies on the disk of the store's
/// files, beside them. A copy holds every page of its file, those of its WAL
/// among them, so an SQLite file needs its size and its WAL's; a file blobs
/// keeps is linked, which needs no room.
fn room_for(store: &Store, files: &[(Copied, Source)]) -> Result<()> {
    let needs: u64 = files.iter().map(|(copied, _)| bytes_of(&store.dir().join(&copied.name))).sum();
    crate::space::room(store.dir(), store.keep_free(), needs).map_err(|error| error.within("its snapshot"))
}

/// blobs.db, by its path in the store's directory.
const BLOBS: &str = "blobs/blobs.db";

/// The folder of the bytes blobs keeps beside an SQLite file: `blobs` beside
/// blobs.db, `sql/app.blobs` beside a database's; none beside any other.
fn folder_of(file: &str) -> Option<String> {
    if file == BLOBS {
        return Some("blobs".to_owned());
    }
    file.strip_prefix("sql/").and_then(|name| name.strip_suffix(".db")).map(|name| format!("sql/{name}.blobs"))
}

/// The engines' files that no engine open holds, copied as they lie: an
/// SQLite file at the moment beside the others, and once blobs.db is copied,
/// each object of `blobs/objects` linked; uploads a process left are not
/// walked.
struct Unopened<'a> {
    store: &'a Path,
    into: &'a Staging,
    /// The names engines open hold, as they claimed them.
    claimed: &'a HashSet<String>,
    /// What the engines open name already.
    named: &'a HashSet<String>,
}

impl Unopened<'_> {
    /// The SQLite files that lie there unheld and unnamed.
    fn databases(&self) -> Result<Vec<(Copied, Source)>> {
        let mut names: Vec<(String, &'static str)> =
            FILES.iter().map(|&(name, engine)| (name.to_owned(), engine)).collect();
        for name in self.names_in("sql")? {
            if name.ends_with(".db") {
                names.push((format!("sql/{name}"), "sql"));
            }
        }
        if !self.claimed.contains("blobs") {
            names.push((BLOBS.to_owned(), "blobs"));
        }
        let unheld = |(name, _): &(String, &'static str)| {
            !self.claimed.contains(name) && !self.named.contains(name) && self.store.join(name).is_file()
        };
        let source = |(name, engine): (String, &'static str)| {
            let path = self.store.join(&name);
            (Copied { name, engine }, Source::unheld(path))
        };
        Ok(names.into_iter().filter(unheld).map(source).collect())
    }

    /// Links every file of the folder's `objects/`, which nothing removes
    /// while its blobs is not open, but one that opened meanwhile, which
    /// names it no more.
    fn objects(&self, folder: &str) -> Result<Vec<Copied>> {
        let objects = format!("{folder}/objects");
        let linked = link_all(&self.store.join(&objects), &self.into.dir().join(&objects))
            .map_err(|error| error.within(format!("snapshot {folder}")))?;
        Ok(linked.into_iter().map(|name| Copied { name: format!("{objects}/{name}"), engine: "blobs" }).collect())
    }

    /// The names in a folder of the store's, none when it is not there.
    fn names_in(&self, folder: &str) -> Result<Vec<String>> {
        let failed = |error: io::Error| Error::io(format!("snapshot {folder}"), error);
        let entries = match fs::read_dir(self.store.join(folder)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(failed(error)),
        };
        let mut names = Vec::new();
        for entry in entries {
            let name = entry.map_err(failed)?.file_name();
            names.push(
                name.into_string()
                    .map_err(|name| Error::invalid(format!("{folder}/{name:?}: a name that is no UTF-8")))?,
            );
        }
        names.sort();
        Ok(names)
    }
}
