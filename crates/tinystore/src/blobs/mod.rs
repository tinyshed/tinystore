//! The application's files: bytes by path in named sets, written whole and
//! replaced whole, checked against their SHA-256 when read whole, and kept
//! inline in `blobs/blobs.db` up to 16 KiB or as a file each past it.
//!
//! ```no_run
//! # fn main() -> tinystore::Result<()> {
//! let store = tinystore::Store::open("data", Default::default())?;
//! let avatars = store.files("avatars").open()?;
//! avatars.key("42.png").content_type("image/png").put(b"...")?;
//! let mut avatar = avatars.get("42.png")?.expect("just written");
//! assert_eq!(avatar.info().content_type, "image/png");
//! let bytes = avatar.read_all()?; // checked against the SHA-256 taken when it was written
//! # Ok(())
//! # }
//! ```

mod cache;
mod change;
mod directory;
mod disk;
mod engine;
mod files;
mod filling;
#[cfg(test)]
pub(crate) mod fixture;
#[cfg(feature = "replication")]
pub(crate) mod forward;
mod ids;
mod info;
mod list;
mod maintain;
mod paths;
mod read;
#[cfg(feature = "s3")]
pub(crate) mod s3;
mod scrub;
mod slot;
#[cfg(feature = "sql")]
mod tx;
mod upload;
mod uses;

pub use cache::{SetMaxSize, Trim, WhenFull};
#[cfg(feature = "replication")]
pub(crate) use engine::{FILE_IN_STORE, is_object, objects_after, objects_missing};
// What the command line lists of a store's names, and what each holds.
#[cfg(feature = "client")]
pub(crate) use engine::{ceilings, held, miscounted, sets, weigh};
// What the tests of the wire look at: the runs of getOrCreate under way.
#[cfg(all(test, feature = "wire"))]
pub(crate) use engine::Blobs;
// What a connection that only reads opens: a set of files the store holds.
#[cfg(feature = "wire")]
pub(crate) use directory::directory_as_it_is;
pub use directory::{Change, Changes, ChangesCall, Directory, DirectoryBuilder, DirectoryList, FileChange, Scan};
#[cfg(feature = "wire")]
pub(crate) use engine::set_as_it_is;
#[cfg(all(feature = "wire", feature = "sql"))]
pub(crate) use engine::set_in_file_as_it_is;
pub use files::{Builds, FileCall, Files, FilesBuilder, StaleCall};
#[cfg(feature = "async")]
pub(crate) use files::{Freed, Options as CallOptions};
pub use filling::Fill;
#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use filling::{Asked, Filling, Outcome};
#[cfg(feature = "async")]
pub(crate) use filling::{failure_of, panicked};
pub use info::{FileInfo, Usage};
pub use list::{All, List, PAGE_FILES};
pub use maintain::{Maintenance, maintain};
pub use read::StoredFile;
#[cfg(feature = "async")]
pub(crate) use read::{PIECE, position_after};
#[cfg(feature = "s3")]
pub use s3::{Addressing, S3};
#[cfg(feature = "wire")]
pub(crate) use slot::HoldAt;
pub use slot::Slot;
#[cfg(feature = "sql")]
pub use slot::TxSlot;
#[cfg(feature = "sql")]
pub use tx::TxFiles;
pub use upload::Upload;
#[cfg(feature = "wire")]
pub(crate) use {
    files::Landing,
    filling::{Ending, FillEnd, FillWaiter},
};

use crate::Store;

impl Store {
    /// The set of files `name`, made the first time it opens: bytes by path,
    /// written whole and replaced whole.
    pub fn files(&self, name: &str) -> FilesBuilder<'_> {
        FilesBuilder::new(self, name)
    }
}
