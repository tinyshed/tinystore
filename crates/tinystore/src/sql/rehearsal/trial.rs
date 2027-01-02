//! The copy a rehearsal works on: a folder of its own in the system's
//! temporary one, removed with all it holds once dropped.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::engine::LOCAL;
use crate::limits::DISK_SPACE;
use crate::sql::engine::{described, file_in};
use crate::sqlite::{Source, copy_one};
use crate::staging::bytes_of;
use crate::{Error, Result, Store};

/// A database's copy to try something on.
#[derive(Debug)]
pub struct TrialCopy {
    folder: PathBuf,
}

/// What the migrations may write beside the copy itself: a table rebuilt, an
/// index, their journal.
const ROOM: u64 = 2;

impl TrialCopy {
    /// A copy of the database `name` as it stands at one moment in `store`,
    /// which may be open beside its holder: its holder's writes go on, and
    /// nothing is written in its directory.
    pub fn of_store(store: &Store, name: &str) -> Result<TrialCopy> {
        let copied = || -> Result<TrialCopy> {
            let in_backups = !store.dir().join(LOCAL).join(format!("{name}.db")).is_file();
            let file = store.dir().join(file_in(name, in_backups));
            if !file.is_file() {
                return Err(Error::not_found("no such database"));
            }
            let trial = TrialCopy::with_room(bytes_of(&file))?;
            copy_one(store.gate(), &Source::unheld(file), &trial.file(), || ())?;
            Ok(trial)
        };
        copied().map_err(|error| error.within(described(name)))
    }

    /// The database `name` out of the backup `archive`, its bytes checked as
    /// a restore checks them.
    #[cfg(feature = "backup")]
    pub fn of_backup(archive: &std::path::Path, name: &str) -> Result<TrialCopy> {
        let file = file_in(name, true);
        let trial = TrialCopy::with_room(crate::backup::size_in(archive, &file)?)?;
        crate::backup::restore_one(archive, &file, &trial.file())?;
        Ok(trial)
    }

    fn with_room(bytes: u64) -> Result<TrialCopy> {
        static MADE: AtomicU64 = AtomicU64::new(0);
        let temporary = std::env::temp_dir();
        let failed = |error| Error::io(format!("a copy to rehearse on in {}", temporary.display()), error);
        let free = crate::space::available(&temporary).map_err(failed)?;
        let needs = bytes.saturating_mul(1 + ROOM);
        if free < needs {
            let why = format!(
                "a rehearsal of {bytes} bytes takes up to {needs} in {}, which has {free} free: TMPDIR, or TEMP on \
                 Windows, names another folder",
                temporary.display()
            );
            return Err(DISK_SPACE.at(free).refuse(needs, why));
        }
        let made = MADE.fetch_add(1, Ordering::Relaxed);
        let folder = temporary.join(format!("tinystore-rehearsal-{}-{made}", std::process::id()));
        fs::create_dir(&folder).map_err(failed)?;
        Ok(TrialCopy { folder })
    }

    pub(super) fn file(&self) -> PathBuf {
        self.folder.join("trial.db")
    }
}

impl Drop for TrialCopy {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.folder) {
            let folder = self.folder.display();
            tracing::warn!(target: "tinystore", %error, %folder, "a rehearsal's copy stays");
        }
    }
}
