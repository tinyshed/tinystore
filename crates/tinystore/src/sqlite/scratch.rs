//! Databases of no store's, to run a history on: an empty one in memory, for
//! what its steps make of a file, as `tinystore types` reads it, and a copy of
//! a database, for what they do to its rows, as `tinystore rehearse` does.

use std::path::Path;

use rusqlite::config::DbConfig;
use rusqlite::{Connection, OpenFlags};

use super::connection::{execute, keep_to_its_file, sql_error};
use super::given::own;
use super::migrate::{self, Migration, RunStep};
use super::{Committed, Settlers, Tx};
use crate::Result;

const BEGIN: &str = own!("begin immediate");
const COMMIT: &str = own!("commit");

const FLAGS: OpenFlags = OpenFlags::SQLITE_OPEN_READ_WRITE
    .union(OpenFlags::SQLITE_OPEN_CREATE)
    .union(OpenFlags::SQLITE_OPEN_NO_MUTEX)
    .union(OpenFlags::SQLITE_OPEN_EXRESCODE);

/// A database in memory that applied `migrations`, the drafts among them, as
/// a store's open applies them to a file: foreign keys off while they run
/// and checked after, and a statement no migration may hold refused.
pub(crate) fn migrated(history: &str, migrations: &[Migration], run_step: RunStep<'_>) -> Result<Connection> {
    let connection = empty().map_err(|error| sql_error("a database in memory", error))?;
    let run = |sql| execute(&connection, sql).map_err(|error| sql_error(history, error));
    run(BEGIN)?;
    let (committed, settlers) = (Committed::default(), Settlers::default());
    let tx = Tx::new(&connection, &committed, &settlers);
    migrate::check_order(history, migrations)?;
    migrate::apply_steps(&tx, history, migrations, run_step)?;
    migrate::check_foreign_keys(&tx, history)?;
    run(COMMIT)?;
    Ok(connection)
}

fn empty() -> rusqlite::Result<Connection> {
    super::give_mutexes();
    as_a_migration_runs(Connection::open_in_memory_with_flags(FLAGS)?)
}

/// Sets a connection up as a file's writer is while it applies migrations.
fn as_a_migration_runs(mut connection: Connection) -> rusqlite::Result<Connection> {
    connection.pragma_update(None, "foreign_keys", false)?;
    connection.pragma_update(None, "trusted_schema", false)?;
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    keep_to_its_file(&mut connection)?;
    Ok(connection)
}

/// Opens the copy of a database at `path` to rehearse its migrations on:
/// every commit stays in its WAL, at no checkpoint and not as it closes, so
/// that the file without its WAL is as it was.
pub(crate) fn rehearsing(path: &Path) -> Result<Connection> {
    let open = || -> rusqlite::Result<Connection> {
        super::give_mutexes();
        let connection = Connection::open_with_flags(path, FLAGS)?;
        connection.pragma_update(None, "journal_mode", "wal")?;
        connection.pragma_update(None, "wal_autocheckpoint", 0)?;
        connection.pragma_update(None, "synchronous", "off")?;
        connection.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        as_a_migration_runs(connection)
    };
    open().map_err(|error| sql_error(format!("rehearse on {}", path.display()), error))
}

/// Opens the same copy twice in one connection that only reads: in `main` as
/// it stands now, whatever commits after, and in `after` as it stands when a
/// statement first reads it there.
pub(crate) fn rehearsing_beside(path: &Path) -> Result<Connection> {
    let open = || -> rusqlite::Result<Connection> {
        let connection = Connection::open_with_flags(path, FLAGS)?;
        connection.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        let file = path.to_str().ok_or_else(|| rusqlite::Error::InvalidPath(path.to_owned()))?;
        connection.execute("attach ?1 as after", [file])?;
        connection.pragma_update(None, "query_only", true)?;
        connection.execute_batch("begin")?;
        connection.query_row("select count(*) from main.sqlite_schema", [], |row| row.get::<_, i64>(0))?;
        Ok(connection)
    };
    open().map_err(|error| sql_error(format!("read {} beside its rehearsal", path.display()), error))
}
