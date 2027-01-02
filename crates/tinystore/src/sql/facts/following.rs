//! Listening to a file's commits for as long as somebody follows it: one
//! listener however many follow, and none once the last of them left, so that
//! a database nobody follows pays nothing for its commits.

use std::sync::{Arc, Mutex};

use super::{Commits, Listening, Tables};
use crate::Result;
use crate::sql::database::Database;
use crate::sync::lock;

/// The one listener of those who follow a file.
#[derive(Default)]
pub(crate) struct Following(Mutex<Listens>);

#[derive(Default)]
struct Listens {
    followers: usize,
    listening: Option<Listening>,
}

impl Following {
    /// Listens for one more, `told` called as [`Commits::listen`] says: what
    /// it is not told of, a read begun after this returns sees.
    pub(crate) fn begin(&self, db: &Database, told: impl Fn(&Tables) + Send + Sync + 'static) -> Result<()> {
        Commits::look_each_second(db)?;
        let mut listens = lock(&self.0);
        listens.followers += 1;
        if listens.listening.is_none() {
            listens.listening = Some(Arc::clone(&db.base().commits).listen(db.file(), told));
        }
        Ok(())
    }

    pub(crate) fn end(&self) {
        let mut listens = lock(&self.0);
        listens.followers -= 1;
        if listens.followers == 0 {
            listens.listening = None;
        }
    }
}
