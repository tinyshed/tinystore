//! A log read from a number and on, live: what the file holds after it, a
//! page at a time, and then each entry as its commit wakes the reader.

use super::readers::{Of, Readers};
use super::rows::{Asked, PAGE_ENTRIES, RawPage};
use crate::sql::database::Database;
use crate::sql::waiting::{Source, Waker};
use crate::{Error, Result};

/// How a page of what a tail follows is read.
type ReadPage = Box<dyn Fn(Asked) -> Result<RawPage> + Send>;

/// A reader of a key's entries, or of a table's changes, and its place.
pub(crate) struct Tail {
    db: Database,
    of: Of,
    number: u64,
    /// The number it gave last, which the next page begins after.
    after: u64,
    read: ReadPage,
}

impl Tail {
    pub(super) fn open(db: &Database, of: Of, after: u64, read: ReadPage) -> Result<Tail> {
        let number = Readers::begin(db)?;
        Ok(Tail { db: db.clone(), of, number, after, read })
    }
}

impl Source for Tail {
    type Item = RawPage;

    fn take(&mut self, waker: &Waker) -> Option<Result<RawPage>> {
        // before the read: what commits after its snapshot wakes the reader
        if let Err(closed) = self.db.base().readers.wait((&self.of, self.number), waker) {
            return Some(Err::<_, Error>(closed));
        }
        match (self.read)(Asked { after: self.after, limit: PAGE_ENTRIES }) {
            Ok(page) if page.is_empty() => None,
            Ok(page) => {
                let reset = page.reset.as_ref().map(|reset| reset.seq);
                self.after = page.entries.last().map(|entry| entry.seq).or(reset).unwrap_or(self.after);
                Some(Ok(page))
            }
            Err(error) => Some(Err(error)),
        }
    }
}

impl Drop for Tail {
    fn drop(&mut self) {
        self.db.base().readers.end((&self.of, self.number));
    }
}
