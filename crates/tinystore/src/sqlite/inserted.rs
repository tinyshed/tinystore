//! Whether a statement inserted a row, told by its rowid alone.
//!
//! SQLite keeps the rowid of a connection's last insert, and the writer is
//! shared, so a statement's own is known by its change: but a chat's first
//! message is row 1 of its table right after its chat was row 1 of another,
//! and the change says nothing. The writer's update hook says it. It is set
//! once, as the writer opens, and looks at a row only while a statement asks.

use std::cell::{Cell, RefCell};

use rusqlite::Connection;
use rusqlite::hooks::Action;

thread_local! {
    /// The rowid the statement this thread runs is asked about.
    static ASKED: Cell<Option<i64>> = const { Cell::new(None) };
    /// The table the statement fills beside its own: a row's past version.
    static BESIDE: RefCell<Option<String>> = const { RefCell::new(None) };
    static AGAIN: Cell<bool> = const { Cell::new(false) };
}

/// Has `writer` answer [`watching`].
pub(super) fn hook(writer: &mut Connection) -> rusqlite::Result<()> {
    writer.update_hook(Some(|action, _: &str, table: &str, rowid| {
        if action == Action::SQLITE_INSERT && ASKED.get() == Some(rowid) && is_the_statements(table) {
            AGAIN.set(true);
        }
    }))
}

/// Whether a row of `table` is the statement's. The store's own tables take
/// rows only from its triggers, never from the statement: a table's index
/// notes an updated row's key as row 1 of a table emptied at every commit.
fn is_the_statements(table: &str) -> bool {
    !table.starts_with("_tinystore_") && BESIDE.with_borrow(|beside| beside.as_deref() != Some(table))
}

/// Runs `statement` and says whether it inserted a row of the rowid `rowid`,
/// in a table of its own rather than in `beside`.
pub(crate) fn watching<T>(rowid: i64, beside: Option<String>, statement: impl FnOnce() -> T) -> (T, bool) {
    let _watch = Watch::over(rowid, beside);
    let ran = statement();
    (ran, AGAIN.get())
}

/// This thread's statement asked about, until it is dropped.
struct Watch;

impl Watch {
    fn over(rowid: i64, beside: Option<String>) -> Watch {
        ASKED.set(Some(rowid));
        BESIDE.set(beside);
        AGAIN.set(false);
        Watch
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        ASKED.set(None);
        BESIDE.set(None);
    }
}
