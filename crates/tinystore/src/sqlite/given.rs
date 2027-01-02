//! What a statement the store was given, rather than wrote, may not do.
//!
//! A connection is shared: the writer by every write of a commit, a reader by
//! whoever reads next. A statement that changed its connection would change
//! it for them, so SQLite's authorizer, which sees every statement as it is
//! compiled, refuses a given one that does:
//!
//! | The statement                              | What it would do                                            |
//! |--------------------------------------------|-------------------------------------------------------------|
//! | `attach`, `detach`                         | open another file, which stays on the connection            |
//! | `begin`, `commit`, `rollback`, a savepoint | end the transaction the writes beside it share              |
//! | a `pragma` that sets                       | change a setting every connection opens with                |
//! | a temporary table, view, trigger or index  | stay on the connection, a table found before the file's own |
//!
//! The store's own temporary triggers, which copy the rows a statement changes
//! for a history or an undo (`sql/changes/`), write a temporary table on its
//! behalf: what they do is allowed, and told of as nothing of the statement's.
//!
//! A pragma that only reads runs: one without a value, and those of [`READS`].
//!
//! Nor may a given statement write `sqlite_dbpage`, the file's pages as they
//! lie, which the build has for a node's copies: a page written there under
//! SQLite's own b-trees leaves them broken for every reader and every copy.
//!
//! Nor may its text hold a NUL: SQLite reads a statement's text only up to
//! one, and would run what comes before it and none of what follows, saying
//! nothing. A NUL in a value bound to it is the value's.
//!
//! The authorizer sees a statement once, when it is compiled, and a compiled
//! statement is kept by its text. The adapter's own `commit`, once kept, would
//! then run for a given statement of the same text, unseen. So the adapter
//! writes its own with [`own!`], and a given statement that starts as they do
//! is refused before it is looked up.

use std::cell::Cell;

use rusqlite::Connection;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};

use crate::{Error, Result};

/// A statement of the adapter's own that a given one may not be: it begins or
/// ends a transaction, or sets a pragma.
macro_rules! own {
    ($sql:literal) => {
        concat!("/* tinystore */ ", $sql)
    };
}
pub(super) use own;

/// What every statement written with [`own!`] starts with.
pub(super) const OWN: &str = own!("");

/// The pragmas that only read whatever their argument is, a table's name or
/// how many rows to answer.
const READS: [&str; 10] = [
    "table_info",
    "table_xinfo",
    "table_list",
    "index_list",
    "index_info",
    "index_xinfo",
    "foreign_key_list",
    "foreign_key_check",
    "integrity_check",
    "quick_check",
];

const ATTACHES: &str = "a statement attaches no file: its connection is shared, and the file would stay on it";
const ENDS: &str = "a statement neither begins nor ends a transaction: the one it runs in is shared with other writes";
const SETS: &str = "a statement sets no pragma: its connection is shared, and the setting would stay on it";
const TEMPORARY: &str = "a statement makes no temporary table, view, trigger or index: its connection is shared, and \
    the object would stay on it, found before the file's own by every statement after it";
const PAGES: &str = "a statement writes no page of its file through sqlite_dbpage: a page written there under \
    SQLite's own b-trees would leave them broken";
const UNNAMED: &str = "a statement does what SQLite gives no name to, as an attach of a file that is not a literal";
const NUL: &str = "a statement holds no NUL character: SQLite reads its text only up to one, and would run none of \
    what follows";

/// The virtual table of a file's pages as they lie.
const RAW_PAGES: &str = "sqlite_dbpage";
/// What the store's own temporary triggers and the tables they copy a
/// statement's rows into are named with.
const COPIES: &str = "__tinystore_";
const AS_OWN: &str = "a statement starts with no `/* tinystore */`, which the store's own statements do";

thread_local! {
    /// Whether this thread is running a given statement.
    static GIVEN: Cell<bool> = const { Cell::new(false) };
    /// Why the authorizer refused the given statement this thread runs.
    static REFUSED: Cell<Option<&'static str>> = const { Cell::new(None) };
    /// Who is told what the given statement this thread runs does, as SQLite
    /// says it while it compiles it.
    static TOLD: Cell<Option<Tell>> = const { Cell::new(None) };
}

/// What [`given_telling`] tells of a statement: an action SQLite asked the
/// authorizer about, its table and its column.
pub(crate) type Tell = fn(&AuthContext<'_>);

/// Has `connection` refuse what a given statement may not do.
pub(super) fn guard(connection: &mut Connection) -> rusqlite::Result<()> {
    connection.authorizer(Some(authorize))
}

/// Runs `work`, which compiles and runs `text`, a statement the store was
/// given: `Invalid`, saying what it may not do, when the authorizer refused it
/// or its text holds a NUL.
pub(crate) fn given<T>(text: &str, work: impl FnOnce() -> Result<T>) -> Result<T> {
    // rusqlite keeps a statement by its text trimmed
    if text.trim_start().starts_with(OWN) {
        return Err(Error::invalid(AS_OWN));
    }
    if text.contains('\0') {
        return Err(Error::invalid(NUL));
    }
    let _running = Running::enter();
    let done = work();
    match REFUSED.take() {
        Some(why) if done.is_err() => Err(crate::reasons::SQL_SHARED_CONNECTION.error(why)),
        _ => done,
    }
}

/// [`given`], which also tells `tell` each action SQLite asks about while it
/// compiles `text`. It compiles a statement kept by its text again when the
/// schema changed, as the statement steps: `work` is told of that too. A
/// statement taken compiled from the connection's cache tells nothing.
#[cfg(feature = "sql")]
pub(crate) fn given_telling<T>(text: &str, tell: Tell, work: impl FnOnce() -> Result<T>) -> Result<T> {
    given(text, || {
        let _telling = Telling(TOLD.replace(Some(tell)));
        work()
    })
}

/// This thread telling of the statement it runs, until it is dropped.
#[cfg(feature = "sql")]
struct Telling(Option<Tell>);

#[cfg(feature = "sql")]
impl Drop for Telling {
    fn drop(&mut self) {
        TOLD.set(self.0);
    }
}

fn authorize(context: AuthContext<'_>) -> Authorization {
    if !GIVEN.get() || copies_its_rows(&context) {
        return Authorization::Allow;
    }
    if let Some(tell) = TOLD.get() {
        tell(&context);
    }
    let Some(why) = refused(&context) else {
        return Authorization::Allow;
    };
    REFUSED.set(Some(why));
    Authorization::Deny
}

/// Whether this is a trigger of the store's, which copies the rows a given
/// statement changes into a temporary table: what it reads and writes is the
/// store's doing and not the statement's.
fn copies_its_rows(context: &AuthContext<'_>) -> bool {
    let is_the_stores = |name: &str| name.starts_with(COPIES);
    let copied = match &context.action {
        AuthAction::Insert { table_name } | AuthAction::Delete { table_name } => is_the_stores(table_name),
        AuthAction::Read { .. } | AuthAction::Select => true,
        _ => false,
    };
    copied && context.accessor.is_some_and(is_the_stores)
}

fn refused(context: &AuthContext<'_>) -> Option<&'static str> {
    // `temp` is the connection's own schema, which no file holds. Only what
    // makes an object there is refused: an `alter table` reads it itself.
    let in_temp = context.database_name.is_some_and(|name| name.eq_ignore_ascii_case("temp"));
    match &context.action {
        AuthAction::CreateTempTable { .. }
        | AuthAction::CreateTempView { .. }
        | AuthAction::CreateTempTrigger { .. }
        | AuthAction::CreateTempIndex { .. } => Some(TEMPORARY),
        // `create table temp.staging` is told as a table's, and `create
        // trigger temp.audit … on main.orders` as main's, until its row goes
        // into temp's schema: what goes into temp makes something there.
        AuthAction::CreateTable { .. }
        | AuthAction::CreateView { .. }
        | AuthAction::CreateTrigger { .. }
        | AuthAction::CreateIndex { .. }
        | AuthAction::CreateVtable { .. }
        | AuthAction::Insert { .. }
            if in_temp =>
        {
            Some(TEMPORARY)
        }
        AuthAction::Insert { table_name }
        | AuthAction::Update { table_name, .. }
        | AuthAction::Delete { table_name }
            if table_name.eq_ignore_ascii_case(RAW_PAGES) =>
        {
            Some(PAGES)
        }
        AuthAction::CreateVtable { module_name, .. } if module_name.eq_ignore_ascii_case(RAW_PAGES) => Some(PAGES),
        AuthAction::Attach { .. } | AuthAction::Detach { .. } => Some(ATTACHES),
        AuthAction::Transaction { .. } | AuthAction::Savepoint { .. } => Some(ENDS),
        AuthAction::Pragma { pragma_name, pragma_value } => {
            let reads = pragma_value.is_none() || READS.iter().any(|read| pragma_name.eq_ignore_ascii_case(read));
            (!reads).then_some(SETS)
        }
        // SQLite names no file for an attach whose file is not a literal,
        // and rusqlite reads an action without its name as unknown.
        AuthAction::Unknown { .. } => Some(UNNAMED),
        _ => None,
    }
}

/// This thread running a given statement, until it is dropped.
struct Running {
    before: bool,
}

impl Running {
    fn enter() -> Running {
        REFUSED.set(None);
        Running { before: GIVEN.replace(true) }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        GIVEN.set(self.before);
    }
}

#[cfg(test)]
#[path = "given_tests.rs"]
mod tests;
