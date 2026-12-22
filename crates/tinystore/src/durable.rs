//! What makes a file's name outlive a power loss, its directory's own sync,
//! and what gives a file its name while another program looks at it.

use std::io;
use std::path::Path;
use std::time::Duration;

/// Tries of a change another program holds off, 1 to 128 ms apart: about a
/// second in all.
const TRIES: u32 = 11;

/// Renames `from` over `to`. On Windows a program that reads `to`, a scanner
/// or a backup tool among them, holds the rename off until it closes it, so
/// it is made again for up to a second.
pub fn rename_patiently(from: &Path, to: &Path) -> io::Result<()> {
    patiently(|| std::fs::rename(from, to))
}

/// Makes a change of a file's name again while another program holds the file.
pub(crate) fn patiently(change: impl Fn() -> io::Result<()>) -> io::Result<()> {
    for attempt in 1..TRIES {
        match change() {
            Err(error) if held_elsewhere(&error) => {
                std::thread::sleep(Duration::from_millis(1 << (attempt - 1).min(7)))
            }
            done => return done,
        }
    }
    change()
}

/// Whether a change or a read of a file failed because another program opened
/// the file without sharing it.
#[cfg(windows)]
pub(crate) fn held_elsewhere(error: &io::Error) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    error.kind() == io::ErrorKind::PermissionDenied || error.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
}

#[cfg(not(windows))]
pub(crate) fn held_elsewhere(_: &io::Error) -> bool {
    false
}

/// Makes a directory's names durable: its own sync.
#[cfg(not(windows))]
pub(crate) fn sync_directory(dir: &Path) -> io::Result<()> {
    std::fs::File::open(dir)?.sync_all()
}

/// Makes a directory's names durable. Windows opens a directory only for
/// backup, and flushes it as a file.
#[cfg(windows)]
pub(crate) fn sync_directory(dir: &Path) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    std::fs::OpenOptions::new()
        .access_mode(GENERIC_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(dir)?
        .sync_all()
}

#[cfg(all(test, windows))]
mod tests {
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;

    #[test]
    fn a_rename_over_a_file_a_reader_holds_waits_for_it_to_close() {
        const FILE_SHARE_READ: u32 = 1;
        let dir = tempfile::tempdir().unwrap();
        let (part, path) = (dir.path().join("shop.prom.part"), dir.path().join("shop.prom"));
        fs::write(&path, "old").unwrap();
        fs::write(&part, "new").unwrap();
        // a reader that shares no deletion, as a collector's may open it
        let held = fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&path).unwrap();
        assert!(fs::rename(&part, &path).is_err(), "Windows refuses the rename while it is held");
        let reader = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(held);
        });
        rename_patiently(&part, &path).unwrap();
        reader.join().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    }
}
