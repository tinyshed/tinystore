//! `tinystore sql` and `schema`: a query on one of the application's
//! databases, and its tables as the statements that made them.
//!
//! ```text
//! tinystore sql ./data app "select id, email from users limit 2"
//! id  email
//! 1   ada@example.com
//! 2   alan@example.com
//! ```
//!
//! A query reads beside the program or server that holds the directory; a
//! statement that writes needs `--write`, and runs on the store this command
//! holds when no one else does, or through the server that holds it. With
//! `--preview` it runs there too, and is rolled back once its rows are told.

use std::path::Path;
use std::process::ExitCode;

use nu_ansi_term::Style;
use tinystore::mcp::sql::Row;
use tinystore::sql::{Database, KeptLog, RowChange};
use tinystore::{ErrorKind, Options, Store};

use crate::asked::{self, Asked, Done, Refused, failed, wrong};
use crate::help;
use crate::lines::{Terminal, paint};
use crate::on_disk;
use crate::window::span_text;

pub(crate) fn run(args: &[String]) -> ExitCode {
    asked::run(&help::SQL, args, query)
}

pub(crate) fn schema(args: &[String]) -> ExitCode {
    asked::run(&help::SCHEMA, args, tables)
}

fn query(asked: Asked) -> Done {
    let (dir, rest) = asked.dir_or_here(2)?;
    let [database, statement] = &rest[..] else {
        return Err(wrong("a database and a query: sql ./data app \"select count(*) from users\""));
    };
    let json = asked.has("--json");
    if asked.has("--preview") {
        return preview(&dir, database, statement, json);
    }
    if asked.has("--write") {
        asked::existing(&dir)?;
        let store = match Store::open(&dir, Options { background: false, ..Options::default() }) {
            Ok(store) => store,
            Err(error) if error.kind() == ErrorKind::InUse => return written_through(&dir, database, statement, json),
            Err(error) => return Err(error.into()),
        };
        let written = write(&store, database, statement, json);
        // The write's own failure is the answer; a close that fails after it
        // succeeded is.
        let closed = store.close();
        return written.and_then(|()| Ok(closed?));
    }
    let store = Store::open_beside(&dir).map_err(Refused::from)?;
    let db = opened(&store, database)?;
    let rows: Vec<Row> = db.all(statement.as_str()).map_err(|error| {
        // beside its holder the store refuses a write by itself: what SQLite
        // says of a statement, or a reason of its own, is no refused write
        let statements_own = error.reason().is_some() || std::error::Error::source(&error).is_some();
        let refused = store.is_beside() && error.kind() == ErrorKind::Invalid && !statements_own;
        if error.to_string().contains("readonly") || refused {
            failed(format!(
                "{error}\nthe statement writes: add --write, with no program or server holding {}",
                dir.display()
            ))
        } else {
            error.into()
        }
    })?;
    print_rows(&rows, json, || head_of(&db, statement))
}

/// Runs a statement that may write, on the store this process holds.
fn write(store: &Store, database: &str, statement: &str, json: bool) -> Done {
    let db = opened(store, database)?;
    if gives_rows(statement) {
        let rows: Vec<Row> = db.all(statement)?;
        return print_rows(&rows, json, || head_of(&db, statement));
    }
    let done = db.exec(statement)?;
    print_done(done.changes, done.last_insert_rowid, json)
}

/// Runs a statement that writes through the server that holds the
/// directory, once, since a statement sent again may write twice. One that
/// gives rows back is refused: the server answers it with its rows, which
/// this command does not read.
fn written_through(dir: &Path, database: &str, statement: &str, json: bool) -> Done {
    if gives_rows(statement) {
        return Err(failed(format!(
            "a program or a server holds {}, and a statement that gives rows back writes through it from a program \
             alone; one without returning runs here",
            dir.display()
        )));
    }
    database_held(dir, database)?;
    let (named, text, backup) = (database.to_owned(), statement.to_owned(), crate::on_disk::backed_up(dir, database));
    let (changes, last) = crate::reach::write_once(dir, "sql", move |client| {
        let database = client.database(&named, backup)?;
        client.exec(database, &text)
    })?;
    print_done(changes, last, json)
}

/// Prints every row a statement would change, which keeps none of it.
fn preview(dir: &Path, database: &str, statement: &str, json: bool) -> Done {
    let changes = previewed(dir, "sql", database, statement)?;
    if json {
        let changes: Vec<serde_json::Value> = changes.iter().map(tinystore::mcp::sql::change_json).collect();
        outln!("{}", serde_json::json!({ "changes": changes }))?;
        return Ok(());
    }
    for change in &changes {
        outln!("{}", tinystore::mcp::sql::change_line(change))?;
    }
    outln!("{} rows would change, and nothing was written", changes.len())
}

/// Every row a statement would change: run and rolled back on the store this
/// process holds when no one else does, or by the server that holds it.
pub(crate) fn previewed(
    dir: &Path,
    command: &'static str,
    database: &str,
    statement: &str,
) -> Result<Vec<RowChange>, asked::Refused> {
    asked::existing(dir)?;
    let store = match Store::open(dir, Options { background: false, ..Options::default() }) {
        Ok(store) => store,
        Err(error) if error.kind() == ErrorKind::InUse => {
            database_held(dir, database)?;
            let (named, backup) = (database.to_owned(), on_disk::backed_up(dir, database));
            let text = statement.to_owned();
            return crate::reach::write_once(dir, command, move |client| {
                let database = client.database(&named, backup)?;
                client.preview(database, &text)
            });
        }
        Err(error) => return Err(error.into()),
    };
    let seen =
        opened(&store, database).and_then(|db| Ok(db.preview(|tx| tx.exec(statement)).map_err(Refused::from)?.changes));
    store.close()?;
    seen
}

/// Whether a statement gives rows back: a read, or a write with `returning`.
fn gives_rows(statement: &str) -> bool {
    let lower = statement.trim_start().to_lowercase();
    ["select", "with", "values", "explain"].iter().any(|word| lower.starts_with(word)) || lower.contains("returning")
}

fn print_done(changes: u64, last_insert_rowid: i64, json: bool) -> Done {
    if json {
        outln!("{}", serde_json::json!({ "changes": changes, "last_insert_rowid": last_insert_rowid }))
    } else {
        outln!("{changes} rows changed")
    }
}

/// A database as it is, without migrations: one the store does not hold is
/// named, rather than made.
fn opened(store: &Store, database: &str) -> Result<Database, asked::Refused> {
    tinystore::mcp::sql::opened(store, database).map_err(Refused::from)
}

/// Refuses a database the store does not hold, naming the nearest it does:
/// opening one makes it, so a typo would otherwise make an empty one.
pub(crate) fn database_held(dir: &Path, database: &str) -> Result<(), asked::Refused> {
    tinystore::mcp::given::database_held(dir, database).map_err(Refused::from)
}

/// A database's own tables, views, indexes and triggers. `glob`, not `like`,
/// since `like` reads `_` as any character.
const SCHEMA: &str = "select type, name, sql from sqlite_schema where sql is not null
    and name not glob 'sqlite_*' and name not glob '_tinystore_*'
    order by case type when 'table' then 0 when 'view' then 1 else 2 end, name";

fn tables(asked: Asked) -> Done {
    let (dir, rest) = asked.dir_needed("schema")?;
    let store = Store::open_beside(&dir).map_err(Refused::from)?;
    let json = asked.has("--json");
    match &rest[..] {
        [] => {
            let databases = on_disk::databases(&dir);
            if json {
                outln!("{}", serde_json::json!(databases))?;
            } else if databases.is_empty() {
                outln!("{} holds no database: a program opens one with store.database(\"app\")", dir.display())?;
            } else {
                for database in databases {
                    outln!("{database}")?;
                }
            }
            Ok(())
        }
        [database] => {
            let db = opened(&store, database)?;
            let made: Vec<(String, String, String)> = db.all(SCHEMA)?;
            let logs = db.logs()?;
            if json {
                let shown: Vec<serde_json::Value> = made
                    .iter()
                    .map(|(kind, name, sql)| serde_json::json!({ "type": kind, "name": name, "sql": sql }))
                    .chain(logs.iter().map(log_as_json))
                    .collect();
                outln!("{}", serde_json::Value::Array(shown))?;
            } else if made.is_empty() && logs.is_empty() {
                outln!("{database} holds no table yet")?;
            } else {
                let statements = made.iter().map(|(_, _, sql)| format!("{sql};"));
                let statements: Vec<String> = statements.chain(logs.iter().map(log_as_text)).collect();
                outln!("{}", statements.join("\n\n"))?;
            }
            Ok(())
        }
        _ => Err(wrong("a directory and a database at most: schema ./data app")),
    }
}

/// A log as `schema` tells it beside the statements, so that what it prints
/// is SQL still: `-- log edits, kept 30d`.
fn log_as_text(log: &KeptLog) -> String {
    let of = if log.of_table { "changes of" } else { "log" };
    let keep = log.keep.map_or_else(|| "every entry kept".to_owned(), |keep| format!("kept {}", span_text(keep)));
    format!("-- {of} {}, {keep}", log.name)
}

fn log_as_json(log: &KeptLog) -> serde_json::Value {
    let kind = if log.of_table { "changes" } else { "log" };
    serde_json::json!({ "type": kind, "name": log.name, "keep": log.keep.map(span_text) })
}

/// The names of the columns a statement answers, for the head of a table
/// with no rows: none for a write, whose `returning` is not described.
fn head_of(db: &Database, statement: &str) -> Vec<String> {
    db.describe(statement).map(|columns| columns.into_iter().map(|column| column.name).collect()).unwrap_or_default()
}

/// Prints rows as a table a person reads, or one JSON object a row. With no
/// rows, `head` names the columns, so that the table still says what a row
/// would hold.
fn print_rows(rows: &[Row], json: bool, head: impl FnOnce() -> Vec<String>) -> Done {
    if json {
        for row in rows {
            outln!("{}", row.json())?;
        }
        return Ok(());
    }
    let colours = Terminal::of_stdout().colours();
    let Some(first) = rows.first() else {
        let head = head();
        if !head.is_empty() {
            outln!("{}", paint(colours, Style::new().bold(), head.join("  ")))?;
        }
        return outln!("{}", paint(colours, Style::new().dimmed(), "no rows"));
    };
    let columns: Vec<&String> = first.0.iter().map(|(column, _)| column).collect();
    let shown: Vec<Vec<String>> =
        rows.iter().map(|row| row.0.iter().map(|(_, cell)| cell.to_string()).collect()).collect();
    let widths: Vec<usize> = (0..columns.len())
        .map(|at| {
            shown
                .iter()
                .map(|cells| cells.get(at).map_or(0, |cell| cell.chars().count()))
                .chain([columns[at].chars().count()])
                .max()
                .unwrap_or(0)
                .min(60)
        })
        .collect();
    let line = |cells: Vec<String>| {
        let padded: Vec<String> = cells.iter().zip(&widths).map(|(cell, width)| format!("{cell:width$}")).collect();
        padded.join("  ").trim_end().to_owned()
    };
    outln!("{}", paint(colours, Style::new().bold(), line(columns.iter().map(|column| (*column).clone()).collect())))?;
    for cells in shown {
        outln!("{}", line(cells))?;
    }
    if rows.len() > 20 {
        outln!("{}", paint(colours, Style::new().dimmed(), format!("{} rows", rows.len())))?;
    }
    Ok(())
}
