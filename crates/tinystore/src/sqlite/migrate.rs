use std::borrow::Cow;

use rusqlite::{Connection, params};

use super::Tx;
use super::connection::{given_sql_error, sql_error};
use super::drafts::Drafts;
use super::given::given;
use crate::{Error, Result, reasons};

/// One step of a schema's history: applied once, in order, and never edited
/// or renamed after it shipped. Until `v0.1.0` an engine keeps one step and
/// edits it; an application's database keeps what its program ships.
#[derive(Clone, Debug)]
pub(crate) struct Migration {
    pub(crate) version: u32,
    /// What an error calls it: the file it came from.
    pub(crate) name: Cow<'static, str>,
    pub(crate) sql: Cow<'static, str>,
}

impl Migration {
    pub(crate) const fn of(version: u32, name: &'static str, sql: &'static str) -> Self {
        Self { version, name: Cow::Borrowed(name), sql: Cow::Borrowed(sql) }
    }
}

const CREATE_HISTORY: &str = "create table if not exists _tinystore_migrations (
    history text not null,
    version integer not null,
    name text not null,
    sql text not null,
    primary key (history, version)
) strict, without rowid";
const SELECT_APPLIED: &str = "select m.version, m.name, m.sql, exists (select 1 from _tinystore_migrations a
        where a.history = ?1 || ': additive' and a.version = m.version)
    from _tinystore_migrations m where m.history = ?1 order by m.version";
const INSERT_APPLIED: &str = "insert into _tinystore_migrations (history, version, name, sql) values (?1, ?2, ?3, ?4)";
/// Notes beside a step that it was found to be additive, as it says: a
/// history of its own, which every release before reads past, so that each of
/// them still refuses a file that applied a step it lacks.
const INSERT_ADDITIVE: &str =
    "insert into _tinystore_migrations (history, version, name, sql) values (?1 || ': additive', ?2, ?3, '')";
const RENAME_APPLIED: &str = "update _tinystore_migrations set name = ?3 where history = ?1 and version = ?2";
const FOREIGN_KEY_CHECK: &str = "pragma foreign_key_check";
const HISTORY_KEPT: &str = "select count(*) from sqlite_schema where name = '_tinystore_migrations'";

const ANY_MADE: &str = "select exists (select 1 from sqlite_schema where name not glob '_tinystore_*')";

/// How a step that has not shipped is named: `0007_messages.draft.sql`, which
/// ships as `0007_messages.sql`.
const DRAFT: &str = ".draft.sql";

pub(crate) fn is_draft(name: &str) -> bool {
    name.ends_with(DRAFT)
}

/// The name a draft ships under.
fn shipped_name(draft: &str) -> Option<String> {
    draft.strip_suffix(DRAFT).map(|stem| format!("{stem}.sql"))
}

/// Where a file's applied steps stand beside the program's.
#[derive(Debug, Default)]
pub(crate) struct Compared {
    /// How many of the program's the file applied.
    pub(crate) applied: usize,
    /// Those it applied as drafts that the program has shipped since.
    pub(crate) shipped: Vec<(u32, String)>,
    /// Whether one it applied is a draft still.
    pub(crate) drafts_applied: bool,
    /// Those a newer program applied after the program's last, each of them
    /// additive: the program reads and writes the file as if they were not.
    pub(crate) beyond: Vec<String>,
}

/// Runs a step's statements inside the transaction that applies it, and says
/// whether the step is marked additive and is.
pub(crate) type RunStep<'r> = &'r dyn Fn(&Tx<'_>, &Migration) -> Result<bool>;

/// Runs a step as its text stands, as every engine's own runs.
pub(crate) fn run_whole(tx: &Tx<'_>, step: &Migration) -> Result<bool> {
    given(&step.sql, || tx.execute_batch(&step.sql).map_err(|error| given_sql_error("its statements", error)))?;
    Ok(false)
}

/// How the steps of a database's history are applied, beyond their order.
#[derive(Clone, Copy)]
pub(crate) struct Migrating<'m> {
    pub(crate) drafts: Option<&'m Drafts>,
    /// Keeps a copy of the file as it stands, its writer held, before the
    /// step of this number, the first that shipped and it lacks.
    pub(crate) keep_a_copy: Option<&'m dyn Fn(u32) -> Result<()>>,
    pub(crate) run: RunStep<'m>,
}

impl Default for Migrating<'_> {
    fn default() -> Self {
        Migrating { drafts: None, keep_a_copy: None, run: &run_whole }
    }
}

impl Migrating<'_> {
    /// The command that takes an edited draft back, which a refusal names.
    pub(super) fn redo_command(&self) -> Option<&str> {
        self.drafts.map(|drafts| drafts.command.as_str())
    }
}

/// Applies the steps of `history` the file has not seen, after checking that
/// the ones it has seen are these steps, word for word and name for name.
/// Each history is one engine's or one database's, so engines sharing a file
/// keep theirs apart.
pub(crate) fn apply(tx: &Tx<'_>, history: &str, migrations: &[Migration]) -> Result<()> {
    check_order(history, migrations)?;
    tx.execute_batch(CREATE_HISTORY).map_err(|error| sql_error("its migration history", error))?;
    let applied = applied(tx, history)?;
    let compared = check_applied(history, migrations, &applied, None)?;
    apply_steps(tx, history, &migrations[compared.applied..], &run_whole)
}

/// Where the file's steps of `history` stand beside `migrations`, read on
/// `connection`; `redo` is the command a refusal of an edited draft names.
pub(crate) fn compare(
    connection: &Connection,
    history: &str,
    migrations: &[Migration],
    redo: Option<&str>,
) -> Result<Compared> {
    check_order(history, migrations)?;
    check_applied(history, migrations, &applied_if_kept(connection, history)?, redo)
}

/// Gives each step the file applied as a draft the name it shipped under.
pub(crate) fn ship(tx: &Tx<'_>, history: &str, shipped: &[(u32, String)]) -> Result<()> {
    for (version, name) in shipped {
        tx.prepare_cached(RENAME_APPLIED)
            .and_then(|mut rename| rename.execute(params![history, version, name]))
            .map_err(|error| sql_error(format!("{history}: {name}, shipped"), error))?;
    }
    Ok(())
}

/// Applies `steps`, the next of `history` the file has not seen.
pub(crate) fn apply_steps(tx: &Tx<'_>, history: &str, steps: &[Migration], run: RunStep<'_>) -> Result<()> {
    tx.execute_batch(CREATE_HISTORY).map_err(|error| sql_error("its migration history", error))?;
    for migration in steps {
        let what = || format!("{history}: {}", migration.name);
        let additive = run(tx, migration).map_err(|error| error.within(what()))?;
        tx.prepare_cached(INSERT_APPLIED)
            .and_then(|mut insert| insert.execute(params![history, migration.version, migration.name, migration.sql]))
            .map_err(|error| sql_error(what(), error))?;
        if additive {
            tx.prepare_cached(INSERT_ADDITIVE)
                .and_then(|mut insert| insert.execute(params![history, migration.version, migration.name]))
                .map_err(|error| sql_error(what(), error))?;
        }
    }
    Ok(())
}

/// What a file lacks of the program's steps of a history, for whoever
/// writes the file to apply: a step it applied as a draft that has shipped
/// since, or the first step it has not applied.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Behind {
    Shipped(String),
    Missing(String),
}

impl Compared {
    /// What the file lacks of `migrations`, if anything: on a copy the steps
    /// are its home's to run and arrive as its pages, and beside a store's
    /// holder they are the holder's.
    pub(crate) fn behind(&self, migrations: &[Migration]) -> Option<Behind> {
        if let Some((_, name)) = self.shipped.first() {
            return Some(Behind::Shipped(name.clone()));
        }
        migrations.get(self.applied).map(|missing| Behind::Missing(missing.name.to_string()))
    }
}

/// Whether the file holds nothing a program made: no step of `history`, and
/// no table of its own.
pub(crate) fn is_empty(connection: &Connection, history: &str) -> Result<bool> {
    let made: bool = connection
        .query_row(ANY_MADE, [], |row| row.get(0))
        .map_err(|error| sql_error(format!("{history}: its tables"), error))?;
    Ok(!made && applied_if_kept(connection, history)?.is_empty())
}

/// Whether a step the file applied of `history` is a draft, whatever its
/// text or the program's says.
pub(crate) fn drafts_applied(connection: &Connection, history: &str) -> Result<bool> {
    Ok(applied_if_kept(connection, history)?.iter().any(|step| is_draft(&step.name)))
}

/// The steps the file applied, none when it keeps no history yet.
fn applied_if_kept(connection: &Connection, history: &str) -> Result<Vec<Applied>> {
    let kept: i64 = connection
        .query_row(HISTORY_KEPT, [], |row| row.get(0))
        .map_err(|error| sql_error(format!("{history}: its migration history"), error))?;
    if kept == 0 { Ok(Vec::new()) } else { applied(connection, history) }
}

/// Fails when a row refers to a parent that is not there, as migrations run
/// with foreign keys off may leave one; SQLite checks nothing of it itself.
pub(crate) fn check_foreign_keys(tx: &Tx<'_>, history: &str) -> Result<()> {
    let first = || -> rusqlite::Result<Option<(String, String)>> {
        let mut check = tx.prepare(FOREIGN_KEY_CHECK)?;
        let mut rows = check.query([])?;
        rows.next()?.map(|row| Ok((row.get(0)?, row.get(2)?))).transpose()
    };
    match first().map_err(|error| sql_error(format!("{history}: its foreign key check"), error))? {
        None => Ok(()),
        Some((table, parent)) => Err(Error::invalid(format!(
            "{history}: the migrations leave a row of {table} whose {parent} is missing, which a foreign key forbids"
        ))),
    }
}

pub(crate) fn check_order(history: &str, migrations: &[Migration]) -> Result<()> {
    for (index, migration) in migrations.iter().enumerate() {
        if usize::try_from(migration.version).ok() != Some(index + 1) {
            return Err(Error::invalid(format!(
                "{history}: {} is numbered {}, where its place makes it {}: a history counts from 1 without a gap or a repeat",
                migration.name,
                migration.version,
                index + 1
            )));
        }
    }
    // taking the drafts back takes back what follows them, so nothing shipped may
    let first = migrations.iter().position(|migration| is_draft(&migration.name));
    if let Some(first) = first
        && let Some(after) = migrations[first..].iter().find(|later| !is_draft(&later.name))
    {
        return Err(Error::invalid(format!(
            "{history}: {} follows the draft {}, and drafts come after every migration that has shipped",
            after.name, migrations[first].name
        )));
    }
    Ok(())
}

struct Applied {
    version: u32,
    name: String,
    sql: String,
    /// It was marked additive, and was as it was applied.
    additive: bool,
}

fn applied(connection: &Connection, history: &str) -> Result<Vec<Applied>> {
    let read = || -> rusqlite::Result<Vec<Applied>> {
        let mut select = connection.prepare_cached(SELECT_APPLIED)?;
        let rows = select.query_map([history], |row| {
            Ok(Applied { version: row.get(0)?, name: row.get(1)?, sql: row.get(2)?, additive: row.get(3)? })
        })?;
        rows.collect()
    };
    read().map_err(|error| sql_error(format!("{history}: its applied migrations"), error))
}

fn check_applied(history: &str, migrations: &[Migration], applied: &[Applied], redo: Option<&str>) -> Result<Compared> {
    let beyond = applied.get(migrations.len()..).unwrap_or_default();
    // the first that is not additive is why the file is refused, whatever came before it
    let breaks = beyond.iter().position(|step| !step.additive || is_draft(&step.name));
    let (applied, beyond) = match breaks {
        None => (&applied[..applied.len() - beyond.len()], beyond),
        Some(_) => (applied, &beyond[..0]),
    };
    let beyond = beyond.iter().map(|step| step.name.clone()).collect();
    let mut compared = Compared { applied: applied.len(), beyond, ..Compared::default() };
    for (index, step) in applied.iter().enumerate() {
        let shipped_as = shipped_name(&step.name);
        let shipped = migrations.get(index).is_some_and(|migration| shipped_as.as_deref() == Some(&*migration.name));
        let same = migrations.get(index).is_some_and(|migration| {
            migration.version == step.version
                && (migration.name == step.name.as_str() || shipped)
                && same_statements(&migration.sql, &step.sql)
        });
        // a draft edited, renamed or dropped is taken back, whatever changed
        if let Some(redo) = redo.filter(|_| !same && is_draft(&step.name)) {
            return Err(reasons::SQL_EDITED_DRAFT.error(format!(
                "{history}: the draft {} changed after it was applied: `{redo}` takes the database back to \
                 its copy from before its drafts and applies them again, losing what was written since",
                step.name
            )));
        }
        let Some(migration) = migrations.get(index) else {
            let breaks = &applied[index + breaks.unwrap_or_default()];
            return Err(reasons::SQL_NEWER_DATABASE.error(format!(
                "{history}: the file applied {}, which this program does not have: a newer program migrated it",
                breaks.name
            )));
        };
        if migration.version != step.version || (migration.name != step.name.as_str() && !shipped) {
            return Err(reasons::SQL_MOVED_MIGRATION.error(format!(
                "{history}: the file applied {} as step {}, where this program has {}: a shipped migration was renamed or one was put before it",
                step.name, step.version, migration.name
            )));
        }
        if !same_statements(&migration.sql, &step.sql) {
            let changed = format!("{history}: {} changed after it was applied", step.name);
            return Err(reasons::SQL_EDITED_MIGRATION.error(changed));
        }
        if shipped {
            compared.shipped.push((step.version, migration.name.to_string()));
        }
        compared.drafts_applied |= is_draft(&step.name) && !shipped;
    }
    Ok(compared)
}

/// Whether two texts of a step say the same, whatever their lines end with:
/// Git on Windows may check a file out with `\r\n` where the step was applied
/// from it with `\n`, and the step is the same.
fn same_statements(given: &str, applied: &str) -> bool {
    given == applied || given.replace("\r\n", "\n") == applied.replace("\r\n", "\n")
}
