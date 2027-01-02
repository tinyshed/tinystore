//! `tinystore migrate`: a database's migration files applied, each with its
//! time, and the database taken back to the copy from before the newest.
//!
//! ```text
//! tinystore migrate ./data app ./migrations
//! ● app  applied 0002_week.sql
//!   0002_week.sql  1.4 s
//! tinystore migrate ./data app --take-back
//! ```

use std::io::{self, BufRead as _, IsTerminal as _, Write as _};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use tinystore::sql::way_back::{Rows, WayBack};
use tinystore::{ErrorKind, Options, Store};

use crate::asked::{self, Asked, Done, Refused, failed, wrong};
use crate::help;
use crate::window;

pub(crate) fn run(args: &[String]) -> ExitCode {
    asked::run(&help::MIGRATE, args, |asked| {
        hear_the_store();
        if asked.has("--take-back") { take_back(&asked) } else { apply(&asked) }
    })
}

/// Has what the store warns of, a migration that takes long among it, said
/// on stderr.
fn hear_the_store() {
    let heard = tracing_subscriber::fmt().with_writer(io::stderr).without_time().with_target(false);
    let _ = heard.with_ansi(false).with_max_level(tracing::Level::WARN).try_init();
}

/// The store, held by this process alone: a migration needs the directory no
/// program or server holds.
fn held(dir: &Path) -> Result<Store, asked::Refused> {
    asked::existing(dir)?;
    match Store::open(dir, Options { background: false, ..Options::default() }) {
        Ok(store) => Ok(store),
        Err(error) if error.kind() == ErrorKind::InUse => {
            Err(failed(format!("{error}\na program or a server holds {}: stop it, or write through it", dir.display())))
        }
        Err(error) => Err(error.into()),
    }
}

fn apply(asked: &Asked) -> Done {
    let (dir, rest) = asked.dir_needed("migrate")?;
    let [database, migrations] = &rest[..] else {
        return Err(wrong("a database and its migrations: migrate ./data app ./migrations"));
    };
    if !Path::new(migrations).is_dir() {
        return Err(failed(format!("{migrations}: no such directory of migrations")));
    }
    let copies = asked.count("--copies", 0)?;
    let store = held(&dir)?;
    let before = applied(&store, database)?;
    let redo = asked.has("--redo-drafts");
    let backup = crate::on_disk::backed_up(store.dir(), database);
    let builder = store.database(database).backup(backup).migrations(Path::new(migrations));
    let builder = builder.migration_copies(u32::try_from(copies).unwrap_or(u32::MAX));
    let opened = if redo { builder.redo_drafts() } else { builder }.open_applying();
    let after = opened.map_err(Refused::from).and_then(|(_, took)| Ok((applied(&store, database)?, took)));
    let closed = store.close();
    let (after, took) = after?;
    closed?;
    let took: Vec<(String, Duration)> = took.into_iter().map(|applied| (applied.name, applied.took)).collect();
    said(database, &Changed::of(&before, &after, redo), (after.len(), &took), asked.has("--json"))
}

/// Says what a migrate did, and how long each file it applied took.
fn said(database: &str, changed: &Changed<'_>, (all, took): (usize, &[(String, Duration)]), json: bool) -> Done {
    if json {
        let applied: Vec<serde_json::Value> =
            took.iter().map(|(name, took)| serde_json::json!({ "name": name, "ms": millis(*took) })).collect();
        let (taken, shipped) = (&changed.taken, &changed.shipped);
        return outln!(
            "{}",
            serde_json::json!({
                "database": database, "migrations": all, "took_back": taken, "shipped": shipped, "applied": applied,
            })
        );
    }
    if changed.taken.is_empty() && changed.shipped.is_empty() && changed.applied.is_empty() {
        return outln!("● {database}  up to date: {all} migrations applied");
    }
    let said = [("took back", &changed.taken), ("shipped", &changed.shipped), ("applied", &changed.applied)];
    let said: Vec<String> = said
        .iter()
        .filter(|(_, names)| !names.is_empty())
        .map(|(verb, names)| format!("{verb} {}", names.join(", ")))
        .collect();
    outln!("● {database}  {}", said.join(", "))?;
    let width = took.iter().map(|(name, _)| name.chars().count()).max().unwrap_or(0);
    took.iter().try_for_each(|(name, took)| outln!("  {name:width$}  {}", took_text(*took)))
}

/// Milliseconds, and a part of one where it took less.
pub(crate) fn millis(took: Duration) -> f64 {
    (took.as_secs_f64() * 1e6).round() / 1e3
}

/// How long something took as a person reads it: `84 ms`, `1.4 s`, `3 min 20 s`.
pub(crate) fn took_text(took: Duration) -> String {
    match took.as_millis() {
        0 => "under 1 ms".to_owned(),
        millis @ 1..1_000 => format!("{millis} ms"),
        1_000..60_000 => format!("{:.1} s", took.as_secs_f64()),
        _ => format!("{} min {} s", took.as_secs() / 60, took.as_secs() % 60),
    }
}

/// What a migrate did to a database's migrations, by their names before
/// and after it: the drafts it took back, those that shipped under their
/// names without `.draft`, and those it applied, a draft taken back too.
struct Changed<'a> {
    taken: Vec<&'a str>,
    shipped: Vec<&'a str>,
    applied: Vec<&'a str>,
}

impl<'a> Changed<'a> {
    fn of(before: &'a [String], after: &'a [String], redo: bool) -> Changed<'a> {
        let was = |name: &str| before.iter().any(|before| before == name);
        let taken: Vec<&str> =
            before.iter().map(String::as_str).filter(|name| redo && name.ends_with(".draft.sql")).collect();
        let draft_of = |name: &str| name.strip_suffix(".sql").map(|stem| format!("{stem}.draft.sql"));
        let shipped = after
            .iter()
            .map(String::as_str)
            .filter(|name| !was(name) && draft_of(name).is_some_and(|draft| was(&draft)));
        let shipped: Vec<&str> = shipped.collect();
        let applied = after
            .iter()
            .map(String::as_str)
            .filter(|name| taken.contains(name) || !was(name) && !shipped.contains(name));
        Changed { applied: applied.collect(), shipped, taken }
    }
}

/// The migrations a database applied, by their names: its own, not those of
/// the buckets and queues it keeps; none for a database the store does not
/// hold yet.
fn applied(store: &Store, database: &str) -> Result<Vec<String>, asked::Refused> {
    if tinystore::mcp::given::database_held(store.dir(), database).is_err() {
        return Ok(Vec::new());
    }
    let db = store.database(database).backup(crate::on_disk::backed_up(store.dir(), database)).open()?;
    Ok(db.all(APPLIED)?)
}

const APPLIED: &str = "select name from _tinystore_migrations where history = 'migrations' order by version";

/// Takes a database back to its newest copy from before a migration, once a
/// person said so, or `--yes` did: what is lost is said first.
fn take_back(asked: &Asked) -> Done {
    let (dir, rest) = asked.dir_needed("migrate")?;
    let [database] = &rest[..] else {
        return Err(wrong("a database alone: migrate ./data app --take-back"));
    };
    if let Some(flag) = ["--redo-drafts", "--copies"].iter().find(|flag| asked.has(flag)) {
        return Err(wrong(format!("--take-back or {flag}, not both")));
    }
    let (json, yes) = (asked.has("--json"), asked.has("--yes"));
    let store = held(&dir)?;
    let taken = || -> Done {
        crate::sql::database_held(&dir, database)?;
        let way = WayBack::of(&store, database, crate::on_disk::backed_up(&dir, database))?;
        if json {
            outln!("{}", lost_json(database, &way, yes))?;
        } else {
            say_lost(database, &way)?;
        }
        if !yes && !agreed(json)? {
            return Err(failed("nothing was taken back"));
        }
        let (undone, older) = (way.undone.join(", "), way.older);
        way.take()?;
        if json {
            return Ok(());
        }
        let older = if older == 0 { String::new() } else { format!("; {older} older copies are kept") };
        outln!("● {database}  took back {undone}{older}")
    };
    let taken = taken();
    let closed = store.close();
    taken.and_then(|()| Ok(closed?))
}

/// Whether the person at the terminal agrees; without one, or for a script,
/// only `--yes` does.
fn agreed(json: bool) -> Result<bool, asked::Refused> {
    if json || !io::stdin().is_terminal() {
        return Err(failed("nothing was taken back: add --yes to take it back"));
    }
    let _ = write!(io::stderr(), "take it back? [y/N] ");
    let _ = io::stderr().flush();
    let mut answer = String::new();
    io::stdin().lock().read_line(&mut answer).map_err(|error| failed(format!("stdin: {error}")))?;
    Ok(["y", "yes"].contains(&answer.trim().to_ascii_lowercase().as_str()))
}

fn say_lost(database: &str, way: &WayBack) -> Done {
    let (at, ago) = (window::clock(way.made, true), window::ago(way.made));
    outln!("● {database}  to go back to its copy of {at}, {ago}")?;
    outln!("  undone  {}", way.undone.join(", "))?;
    outln!("  lost    everything written in it since")?;
    let moved: Vec<&Rows> = way.tables.iter().filter(|rows| rows.now != rows.then).collect();
    let width = moved.iter().map(|rows| rows.table.chars().count()).max().unwrap_or(0);
    let counted = |rows: Option<u64>| match rows {
        None => "not counted".to_owned(),
        Some(1) => "1 row".to_owned(),
        Some(rows) => format!("{rows} rows"),
    };
    moved
        .iter()
        .try_for_each(|rows| outln!("  {:width$}  {} now, {} then", rows.table, counted(rows.now), counted(rows.then)))
}

fn lost_json(database: &str, way: &WayBack, taken: bool) -> serde_json::Value {
    let table = |rows: &Rows| serde_json::json!({ "table": rows.table, "rows_now": rows.now, "rows_then": rows.then });
    serde_json::json!({
        "database": database,
        "copied": window::utc(way.made),
        "undone": way.undone,
        "tables": way.tables.iter().map(table).collect::<Vec<_>>(),
        "older_copies": way.older,
        "taken_back": taken,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_reads_as_a_person_reads_it() {
        let text = |millis| took_text(Duration::from_millis(millis));
        assert_eq!([text(0), text(84), text(1_400), text(200_000)], ["under 1 ms", "84 ms", "1.4 s", "3 min 20 s"]);
        assert_eq!(millis(Duration::from_micros(1_234)), 1.234);
    }
}
