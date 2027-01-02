//! A database copied whole: its file as it stands at one moment, and the
//! bytes of the files kept in it, which lie in a folder beside. A fork and
//! the copy from before a migration are both made so.
//!
//! ```text
//! data/.snapshot-1a2b3c/sql/app.db      every page, read at the moment
//! data/.snapshot-1a2b3c/sql/app.blobs/  a link to each file that copy names
//!                       │ named once whole and synced: the bytes first, the file last
//!                       ▼
//! data/local/trial.blobs/  data/local/trial.db
//! ```

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::durable::{rename_patiently, sync_directory};
use crate::engine::{Guest, Then};
use crate::sqlite::{Source, copy_one};
use crate::staging::{Staging, bytes_of, link_all};
use crate::{Error, Result, Store};

/// Where a database's file lies, and the bytes of its files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) file: PathBuf,
    pub(super) bytes: PathBuf,
}

impl Place {
    /// The database `name` in `folder` of the store's directory.
    pub(super) fn of(dir: &Path, folder: &str, name: &str) -> Place {
        let folder = dir.join(folder);
        Place { file: folder.join(format!("{name}.db")), bytes: folder.join(format!("{name}.blobs")) }
    }

    /// Removes the bytes and then the file with its journals: one cut short
    /// leaves the file, which says what it is.
    pub(super) fn remove(&self) -> Result<()> {
        gone(&self.bytes, |bytes| fs::remove_dir_all(bytes))?;
        for journal in ["-wal", "-shm", ""] {
            let mut file = self.file.as_os_str().to_owned();
            file.push(journal);
            gone(Path::new(&file), |file| crate::durable::patiently(|| fs::remove_file(file)))?;
        }
        Ok(())
    }
}

/// Runs a removal of `path`, which may not be there.
pub(super) fn gone(path: &Path, remove: impl FnOnce(&Path) -> io::Result<()>) -> Result<()> {
    match remove(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(Error::io(format!("remove {}", path.display()), error))
        }
        _ => Ok(()),
    }
}

/// A database's copy before it has its names: dropped, nothing of it stays.
pub(super) struct Staged {
    staging: Staging,
    place: Place,
}

/// The database to copy: its file in the store's directory, `sql/app.db`,
/// where its pages are read, and the engines kept in it while it is open.
pub(super) struct Copied<'c> {
    pub(super) name: &'c str,
    pub(super) folder: &'c str,
    pub(super) source: Source,
    pub(super) guests: &'c [Guest],
}

/// Copies a database as it stands at one moment, after asking whether the
/// disk has the room, the one the store keeps free left. Its commits go on
/// but for the moment itself.
pub(super) fn copy(store: &Store, copied: &Copied<'_>) -> Result<Staged> {
    let from = Place::of(store.dir(), copied.folder, copied.name);
    crate::space::room(store.dir(), store.keep_free(), bytes_of(&from.file))?;
    let staging = Staging::in_store(store.dir())?;
    let place = Place::of(staging.dir(), copied.folder, copied.name);
    staging.place(&format!("{}/{}.db", copied.folder, copied.name))?;
    let beside: Vec<_> = copied.guests.iter().filter_map(|guest| guest.beside_its_file()).collect();
    let opened = !beside.is_empty();
    let then = copy_one(store.gate(), &copied.source, &place.file, || {
        beside.into_iter().map(|at_the_moment| at_the_moment()).collect::<Vec<Then<'_>>>()
    })?;
    for then in then {
        then(staging.dir())?;
    }
    if !opened {
        // nothing removes the bytes of files nobody opened
        link_all(&from.bytes.join("objects"), &place.bytes.join("objects"))?;
    }
    Ok(Staged { staging, place })
}

impl Staged {
    /// The copy's own file, to write in before it is named.
    pub(super) fn file(&self) -> &Path {
        &self.place.file
    }

    /// Gives the copy its names, on the disk for good once this returns: the
    /// bytes first, so that no file ever names what is not there.
    pub(super) fn name(self, to: &Place) -> Result<()> {
        let renamed = |from: &Path, to: &Path| {
            rename_patiently(from, to).map_err(|error| Error::io(format!("name {}", to.display()), error))
        };
        if self.place.bytes.is_dir() {
            sync_folders(&self.place.bytes)?;
            renamed(&self.place.bytes, &to.bytes)?;
        }
        let folder = to.file.parent().unwrap_or(Path::new("."));
        sync(folder)?;
        renamed(&self.place.file, &to.file)?;
        drop(self.staging);
        sync(folder)
    }
}

fn sync(folder: &Path) -> Result<()> {
    sync_directory(folder).map_err(|error| Error::io(format!("sync {}", folder.display()), error))
}

/// Syncs a folder and those in it, whose names were just made.
fn sync_folders(folder: &Path) -> Result<()> {
    let mut left = vec![folder.to_owned()];
    while let Some(folder) = left.pop() {
        let failed = |error| Error::io(format!("sync {}", folder.display()), error);
        for entry in fs::read_dir(&folder).map_err(failed)? {
            let path = entry.map_err(failed)?.path();
            if path.is_dir() {
                left.push(path);
            }
        }
        sync(&folder)?;
    }
    Ok(())
}
