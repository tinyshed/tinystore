//! A place held for a file whose bytes come later, its calls awaited.

use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::SystemTime;

use super::{Owned, Upload, write};
use crate::Result;
#[cfg(feature = "s3")]
use crate::aio::run;
use crate::blobs::FileInfo;
use crate::pool::Pool;

/// A place held for a file, as [`FileCall::reserve`](super::FileCall::reserve)
/// takes it and [`Files::slot`](super::Files::slot) finds it again: the same
/// slot as [`crate::blobs::Slot`], its bytes and its end awaited.
#[derive(Clone)]
pub struct Slot {
    blocking: crate::blobs::Slot,
    pool: Arc<Pool>,
}

impl fmt::Debug for Slot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.blocking, f)
    }
}

impl Slot {
    pub(super) fn new(blocking: crate::blobs::Slot, pool: Arc<Pool>) -> Slot {
        Slot { blocking, pool }
    }

    /// The same slot, for its blocking calls.
    pub fn blocking(&self) -> &crate::blobs::Slot {
        &self.blocking
    }

    /// The file's path, relative to the folder it was reserved in.
    pub fn path(&self) -> &str {
        self.blocking.path()
    }

    /// The bytes it holds the place of, which its body is exactly.
    pub fn size(&self) -> u64 {
        self.blocking.size()
    }

    pub fn content_type(&self) -> &str {
        self.blocking.content_type()
    }

    pub fn meta(&self) -> &BTreeMap<String, String> {
        self.blocking.meta()
    }

    /// When its hold runs out.
    pub fn expires(&self) -> SystemTime {
        self.blocking.expires()
    }

    /// Lands the file's bytes in the place held, over any put before, as
    /// [`FileCall::put`](super::FileCall::put) writes them; no reader sees
    /// them until the commit.
    pub fn put(
        &self,
        bytes: impl AsRef<[u8]> + Send + 'static,
    ) -> impl Future<Output = Result<FileInfo>> + Send + 'static {
        self.owned().put(bytes)
    }

    /// The file's bytes a piece at a time: they land in the place held at the
    /// upload's `commit`, and the slot's own `commit` publishes them.
    pub fn upload(&self) -> impl Future<Output = Result<Upload>> + Send + 'static {
        self.owned().upload()
    }

    /// An address a browser puts the file's bytes to, straight into the
    /// set's bucket, as [`crate::blobs::Slot::link`] makes one.
    #[cfg(feature = "s3")]
    pub fn link(&self) -> impl Future<Output = Result<String>> + Send + 'static {
        let at = self.blocking.at().clone();
        run::blocking(&self.pool, None, self.owned().what("a slot's link"), move || at.link())
    }

    /// Whether the slot's bytes are there, landing those a browser sent to
    /// its link, as [`crate::blobs::Slot::check`] does.
    #[cfg(feature = "s3")]
    pub fn check(&self) -> impl Future<Output = Result<bool>> + Send + 'static {
        let at = self.blocking.at().clone();
        run::blocking(&self.pool, None, self.owned().what("a slot's check"), move || at.check())
    }

    /// Makes the bytes put the file, replacing what the path holds, as
    /// [`crate::blobs::Slot::commit`] does.
    pub fn commit(&self) -> impl Future<Output = Result<FileInfo>> + Send + 'static {
        let (at, here) = (self.blocking.at().clone(), self.blocking.at().clone());
        let owned = self.owned();
        async move {
            // what a browser sent to the slot's link lands first, which asks the bucket
            #[cfg(feature = "s3")]
            if at.files.is_in_a_bucket() {
                let (pool, what) = (Arc::clone(&owned.pool), owned.what("a slot's commit"));
                return run::blocking(&pool, None, what, move || here.commit()).await;
            }
            write(owned, "a slot's commit", move |_, done| at.commit_then(done), move |_| here.commit()).await
        }
    }

    /// Gives the place back and lets the bytes put go; a hold that ended
    /// already is not an error.
    pub fn cancel(&self) -> impl Future<Output = Result<()>> + Send + 'static {
        let (at, here) = (self.blocking.at().clone(), self.blocking.at().clone());
        write(self.owned(), "a slot's cancel", move |_, done| at.cancel_then(done), move |_| here.cancel())
    }

    fn owned(&self) -> Owned {
        Owned {
            files: self.blocking.at().files.clone(),
            path: self.path().to_owned(),
            options: self.blocking.options(),
            pool: Arc::clone(&self.pool),
        }
    }
}

#[cfg(feature = "sql")]
impl crate::transaction::sealed::Sealed for Slot {}

/// A slot whose calls are awaited joins a database's transaction as the
/// blocking one does: `tx.with(&slot).commit()` inside `db.tx`'s closure.
#[cfg(feature = "sql")]
impl crate::TxHandle for Slot {
    type InTx<'h> = crate::blobs::TxSlot<'h>;

    fn in_tx<'h>(&'h self, tx: &'h crate::Transaction<'h>) -> crate::blobs::TxSlot<'h> {
        crate::TxHandle::in_tx(&self.blocking, tx)
    }
}
