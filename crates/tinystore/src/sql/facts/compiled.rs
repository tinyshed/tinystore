//! What SQLite tells of a statement while it compiles, gathered on the thread
//! that runs it.

use std::cell::{Cell, RefCell};

use rusqlite::hooks::{AuthAction, AuthContext};
use rusqlite::{CachedStatement, Connection};

use super::Facts;
use crate::Result;
use crate::sqlite::given_telling;

thread_local! {
    /// What SQLite told of the statement this thread runs.
    static TOLD: RefCell<Facts> = RefCell::default();
    /// Whether it told anything: a statement taken from the cache tells
    /// nothing, and costs this look alone.
    static ANY: Cell<bool> = const { Cell::new(false) };
    /// Whether it told before the statement's first step: it compiled whole.
    static WHOLE: Cell<bool> = const { Cell::new(false) };
}

/// What was told while a statement ran.
pub(crate) struct Learned {
    pub(super) facts: Facts,
    /// The statement itself compiled, and not only another inside it.
    pub(super) whole: bool,
}

impl Learned {
    /// What the statement does, for whoever runs it once and keeps nothing.
    pub(crate) fn into_facts(self) -> Facts {
        self.facts
    }
}

/// Runs `work`, which compiles and runs `text` as a statement the store was
/// given, and gives what SQLite told of it meanwhile; nothing when it came
/// compiled from the cache. `work` takes its statement by [`prepared`], or
/// compiles it and no more.
pub(crate) fn compiling<T>(text: &str, work: impl FnOnce() -> Result<T>) -> (Result<T>, Option<Learned>) {
    if ANY.replace(false) {
        TOLD.take();
    }
    WHOLE.set(true);
    let done = given_telling(text, tell, work);
    let learned = ANY.replace(false).then(|| Learned { facts: TOLD.take(), whole: WHOLE.get() });
    (done, learned)
}

/// The statement `text`, compiled or from the connection's cache.
pub(crate) fn prepared<'c>(connection: &'c Connection, text: &str) -> rusqlite::Result<CachedStatement<'c>> {
    let statement = connection.prepare_cached(text)?;
    WHOLE.set(ANY.get());
    Ok(statement)
}

fn tell(context: &AuthContext<'_>) {
    TOLD.with_borrow_mut(|facts| note(facts, &context.action, context.database_name));
    ANY.set(true);
}

fn note(facts: &mut Facts, action: &AuthAction<'_>, database: Option<&str>) {
    let in_its_file = |table: &str| match database {
        // a reader of several databases names each
        Some(database) if !["main", "temp"].contains(&database) => format!("{database}.{table}"),
        _ => table.to_owned(),
    };
    match action {
        AuthAction::Read { table_name, column_name } => {
            let columns = facts.reads.entry(in_its_file(table_name)).or_default();
            if !column_name.is_empty() && !columns.contains(*column_name) {
                columns.insert((*column_name).to_owned());
            }
        }
        // the schema is a table of rows too, which making a table writes
        AuthAction::Insert { table_name }
        | AuthAction::Delete { table_name }
        | AuthAction::Update { table_name, .. }
            if is_the_schema(table_name) =>
        {
            facts.schema.insert(in_its_file(table_name));
        }
        AuthAction::Insert { table_name } => facts.writes.entry(in_its_file(table_name)).or_default().inserts = true,
        AuthAction::Delete { table_name } => facts.writes.entry(in_its_file(table_name)).or_default().deletes = true,
        AuthAction::Update { table_name, column_name } => {
            let written = facts.writes.entry(in_its_file(table_name)).or_default();
            written.updates.insert((*column_name).to_owned());
        }
        other => facts.schema.extend(of_the_schema(other).map(in_its_file)),
    }
}

fn is_the_schema(table: &str) -> bool {
    ["sqlite_master", "sqlite_schema", "sqlite_temp_master"].contains(&table)
}

/// What an action makes, changes or drops of the schema.
fn of_the_schema<'c>(action: &AuthAction<'c>) -> Option<&'c str> {
    match action {
        AuthAction::CreateTable { table_name }
        | AuthAction::DropTable { table_name }
        | AuthAction::AlterTable { table_name, .. }
        | AuthAction::CreateVtable { table_name, .. }
        | AuthAction::DropVtable { table_name, .. }
        // statistics may change the order a query without one gives its rows in
        | AuthAction::Analyze { table_name } => Some(table_name),
        AuthAction::CreateIndex { index_name, .. }
        | AuthAction::DropIndex { index_name, .. }
        | AuthAction::Reindex { index_name } => Some(index_name),
        AuthAction::CreateView { view_name } | AuthAction::DropView { view_name } => Some(view_name),
        AuthAction::CreateTrigger { trigger_name, .. } | AuthAction::DropTrigger { trigger_name, .. } => {
            Some(trigger_name)
        }
        _ => None,
    }
}
