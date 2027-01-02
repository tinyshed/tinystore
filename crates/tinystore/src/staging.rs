//! Where a copy of the store's files is made before it has its name: a
//! directory of its own in the store's, on the disk the data is on, so that a
//! file's bytes are linked rather than copied and a name is given by a
//! rename. It goes once its maker drops it, and one a process that died left
//! goes at the store's next open.
//!
//! ```text
//! data/.snapshot-1a2b3c/sql/app.db       a database's copy
//! data/.snapshot-1a2b3c/sql/app.blobs/   a link to each file that copy names
//! data/.snapshot-1a2b3c/LOCK             held while the copy is made
//! ```

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use crate::store::{SNAPSHOT, take_lock};
use crate::{Error, Result, unix_nanos};

/// A directory copies are made in, removed with all it still holds once
/// dropped.
pub(crate) struct Staging {
    dir: PathBuf,
    /// A store that opens meanwhile, a holder that came back, leaves the
    /// directory while its `LOCK` is held.
    lock: Option<fs::File>,
}

impl Staging {
    pub(crate) fn in_store(store: &Path) -> Result<Staging> {
        static MADE: AtomicU64 = AtomicU64::new(0);
        let stamp = unix_nanos(SystemTime::now());
        let dir = store.join(format!("{SNAPSHOT}{stamp:x}-{:x}", MADE.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&dir).map_err(|error| Error::io(format!("snapshot {}", dir.display()), error))?;
        let mut staging = Staging { dir, lock: None };
        staging.lock = Some(take_lock(&staging.dir)?);
        Ok(staging)
    }

    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where `name`, a path in the store's directory, goes in this one, the
    /// folder that holds it made.
    pub(crate) fn place(&self, name: &str) -> Result<PathBuf> {
        let target = self.dir.join(name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| Error::io(format!("snapshot {name}"), error))?;
        }
        Ok(target)
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        // let go first, as Windows removes no directory with a file open; a
        // store that opens then may remove it before this does
        drop(self.lock.take());
        if let Err(error) = fs::remove_dir_all(&self.dir)
            && error.kind() != io::ErrorKind::NotFound
        {
            let dir = self.dir.display();
            tracing::warn!(target: "tinystore", %error, %dir, "a copy of the store's files is left in its directory");
        }
    }
}

/// Links every file under `from` at its path under `to`, and gives their
/// paths there, `/` between the parts; none when `from` is not there. A file
/// removed meanwhile is left out: whoever removed it names it no more.
pub(crate) fn link_all(from: &Path, to: &Path) -> Result<Vec<String>> {
    let mut linked = Vec::new();
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        for (name, is_folder) in names_in(&from.join(&folder))? {
            let path = if folder.is_empty() { name } else { format!("{folder}/{name}") };
            if is_folder {
                folders.push(path);
                continue;
            }
            match link(&from.join(&path), &to.join(&path)) {
                Ok(()) => linked.push(path),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(Error::io(format!("link {}", from.join(&path).display()), error)),
            }
        }
    }
    Ok(linked)
}

/// The names in a folder in their order, each with whether it is a folder;
/// none when the folder is not there.
fn names_in(folder: &Path) -> Result<Vec<(String, bool)>> {
    let failed = |error: io::Error| Error::io(format!("read the folder {}", folder.display()), error);
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(failed(error)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(failed)?;
        let name = entry.file_name().into_string();
        let name =
            name.map_err(|name| Error::invalid(format!("{}: {name:?}: a name that is no UTF-8", folder.display())))?;
        names.push((name, entry.path().is_dir()));
    }
    names.sort();
    Ok(names)
}

/// A hard link, which copies no byte, or a copy where the system links none;
/// the folder that holds it made.
pub(crate) fn link(source: &Path, target: &Path) -> io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::hard_link(source, target).or_else(|_| fs::copy(source, target).map(drop))
}

/// The bytes of an SQLite file and of its WAL, either of them absent none:
/// what a copy of every page needs.
pub(crate) fn bytes_of(file: &Path) -> u64 {
    let mut wal = file.as_os_str().to_owned();
    wal.push("-wal");
    let size = |path: &Path| fs::metadata(path).map_or(0, |metadata| metadata.len());
    size(file) + size(Path::new(&wal))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folders_files_are_linked_at_their_paths_and_a_folder_that_is_not_there_links_none() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("from"), dir.path().join("to"));
        fs::create_dir_all(from.join("1a3")).unwrap();
        fs::write(from.join("1a3").join("1a3f07"), b"bytes").unwrap();
        fs::write(from.join("first"), b"more").unwrap();
        assert_eq!(link_all(&from, &to).unwrap(), ["first", "1a3/1a3f07"]);
        fs::remove_file(from.join("1a3").join("1a3f07")).unwrap();
        assert_eq!(fs::read(to.join("1a3").join("1a3f07")).unwrap(), b"bytes", "the bytes outlive the other name");
        assert!(link_all(&dir.path().join("none"), &to).unwrap().is_empty());
    }

    #[test]
    fn a_staging_goes_with_all_it_holds_once_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let staging = Staging::in_store(dir.path()).unwrap();
        fs::write(staging.place("sql/app.db").unwrap(), b"pages").unwrap();
        let held = staging.dir().to_owned();
        assert!(take_lock(&held).is_err(), "a store that opens leaves it");
        drop(staging);
        assert!(!held.exists());
    }
}
