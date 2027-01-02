//! `tinystore rehearse`: what a database's new migrations would do, tried on
//! a copy of it that is made for that and removed.
//!
//! ```text
//! tinystore rehearse backup.zip app ./migrations
//! app  95 MiB, 1 migration applied, 1 to apply
//!
//! 0002_drop.sql                            1.4 s
//!   alter table events drop column body    1.2 s  1000000 rows lose a value
//!   create index events_day on events (day)  0.2 s  +14 MiB
//!
//! holds the writer  1.5 s, and nothing else writes the database meanwhile
//! foreign keys      ok
//! the version before cannot open it after: 0002_drop.sql: it drops the column events.body
//! ```

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use tinystore::Store;
use tinystore::sql::rehearsal::{Rehearsal, Statement, Step, TrialCopy};

use crate::asked::{self, Asked, Done, failed, wrong};
use crate::help;
use crate::migrate::{millis, took_text};
use crate::on_disk;

pub(crate) fn run(args: &[String]) -> ExitCode {
    asked::run(&help::REHEARSE, args, rehearse)
}

fn rehearse(asked: Asked) -> Done {
    let (source, rest) = match &asked.dir {
        Some(dir) => (dir.clone(), &asked.words[..]),
        None => match asked.words.split_first() {
            Some((source, rest)) => (source.into(), rest),
            None => return Err(wrong(TAKES)),
        },
    };
    let [database, migrations] = rest else { return Err(wrong(TAKES)) };
    let most = asked.value("--max").map(asked::span).transpose().map_err(|why| wrong(format!("--max: {why}")))?;
    if !Path::new(migrations).is_dir() {
        return Err(failed(format!("{migrations}: no such directory of migrations")));
    }
    let rehearsal = Rehearsal::of(&copied(&source, database)?, Path::new(migrations))?;
    let broken = broken(&rehearsal, most, asked.has("--no-loss"));
    if asked.has("--json") {
        outln!("{}", json_of(database, &rehearsal, &broken))?;
    } else {
        print(database, &rehearsal)?;
    }
    if broken.is_empty() { Ok(()) } else { Err(failed(broken.join("\n"))) }
}

const TAKES: &str = "a store or a backup, a database and its migrations: rehearse backup.zip app ./migrations";

/// A copy of the database, out of a store, which whoever holds it goes on
/// writing, or out of a backup.
fn copied(source: &Path, database: &str) -> Result<TrialCopy, asked::Refused> {
    if source.is_file() {
        return Ok(TrialCopy::of_backup(source, database)?);
    }
    asked::existing(source)?;
    crate::sql::database_held(source, database)?;
    let store = Store::open_beside(source)?;
    let copy = TrialCopy::of_store(&store, database);
    store.close()?;
    Ok(copy?)
}

/// What the rehearsal breaks of what was asked of it, a line each: the
/// migrations fail, take longer than `--max`, or lose a value with
/// `--no-loss`.
fn broken(rehearsal: &Rehearsal, most: Option<Duration>, no_loss: bool) -> Vec<String> {
    let mut broken: Vec<String> = rehearsal.failed.iter().map(|why| format!("the migrations fail: {why}")).collect();
    if let Some(most) = most.filter(|most| rehearsal.held > *most) {
        let (held, most) = (took_text(rehearsal.held), took_text(most));
        broken.push(format!("they hold the writer {held}, past --max {most}"));
    }
    let loses = rehearsal.loses();
    if no_loss && loses > 0 {
        broken.push(format!("{} a value, and --no-loss was given", rows_lose(loses)));
    }
    broken
}

fn rows_lose(rows: u64) -> String {
    if rows == 1 { "1 row loses".to_owned() } else { format!("{rows} rows lose") }
}

fn print(database: &str, rehearsal: &Rehearsal) -> Done {
    let (bytes, applied, left) = (on_disk::bytes(rehearsal.bytes), rehearsal.applied.len(), rehearsal.steps.len());
    if left == 0 && rehearsal.failed.is_none() {
        return outln!("● {database}  {bytes}, up to date: {applied} migrations applied");
    }
    outln!("● {database}  {bytes}, {applied} applied, {left} to apply")?;
    let timed = rehearsal.failed.is_none();
    print_steps(&rehearsal.steps, timed)?;
    if !timed {
        return Ok(());
    }
    outln!("\nholds the writer  {}, and nothing else writes the database meanwhile", took_text(rehearsal.held))?;
    outln!("foreign keys      ok")?;
    match &rehearsal.shuts_out {
        None => outln!("the version before can open it after"),
        Some(why) => outln!("the version before cannot open it after: {why}"),
    }
}

/// Prints each migration and its statements, what is said of them in one
/// column.
fn print_steps(steps: &[Step], timed: bool) -> Done {
    let shown: Vec<(&Step, Vec<String>)> =
        steps.iter().map(|step| (step, step.statements.iter().map(one_line).collect())).collect();
    let lengths = shown
        .iter()
        .flat_map(|(step, lines)| lines.iter().map(|line| line.chars().count() + 2).chain([step.name.chars().count()]));
    let width = lengths.max().unwrap_or(0);
    for (step, lines) in &shown {
        outln!("\n{}", format!("{:width$}  {}", step.name, took(timed, step.took)).trim_end())?;
        for (statement, line) in step.statements.iter().zip(lines) {
            let said = format!("  {line:0$}  {1}", width - 2, says(statement, timed));
            outln!("{}", said.trim_end())?;
        }
        if !step.rebuilds.is_empty() {
            outln!("  the search index reads its table again: {}", step.rebuilds.join(", "))?;
        }
    }
    Ok(())
}

/// A time, where the migrations ran to their end and it was taken.
fn took(timed: bool, took: Duration) -> String {
    if timed { took_text(took) } else { String::new() }
}

/// A statement on one line, cut where it is long.
fn one_line(statement: &Statement) -> String {
    const MOST: usize = 60;
    let words: Vec<&str> = statement.sql.trim_end_matches(';').split_whitespace().collect();
    let line = words.join(" ");
    if line.chars().count() <= MOST {
        return line;
    }
    format!("{}…", line.chars().take(MOST - 1).collect::<String>())
}

fn says(statement: &Statement, timed: bool) -> String {
    let mut said: Vec<String> = Vec::new();
    said.extend(Some(took(timed, statement.took)).filter(|took| !took.is_empty()));
    if statement.loses > 0 {
        said.push(format!("{} a value", rows_lose(statement.loses)));
    }
    // pages a statement frees or takes for its own row of the schema say nothing
    if statement.grows.unsigned_abs() >= 1 << 20 {
        let sign = if statement.grows > 0 { '+' } else { '-' };
        said.push(format!("{sign}{}", on_disk::bytes(statement.grows.unsigned_abs())));
    }
    said.join("  ")
}

fn json_of(database: &str, rehearsal: &Rehearsal, broken: &[String]) -> serde_json::Value {
    let statement = |statement: &Statement| {
        serde_json::json!({
            "sql": statement.sql, "ms": millis(statement.took), "rows_lost": statement.loses,
            "bytes_grown": statement.grows,
        })
    };
    let step = |step: &Step| {
        serde_json::json!({
            "name": step.name, "ms": millis(step.took), "additive": step.additive, "breaks": step.breaks,
            "statements": step.statements.iter().map(statement).collect::<Vec<_>>(),
            "indexes_rebuilt": step.rebuilds,
        })
    };
    serde_json::json!({
        "database": database,
        "bytes": rehearsal.bytes,
        "applied": rehearsal.applied,
        "migrations": rehearsal.steps.iter().map(step).collect::<Vec<_>>(),
        "writer_held_ms": millis(rehearsal.held),
        "rows_lost": rehearsal.loses(),
        "failed": rehearsal.failed,
        "version_before_opens": rehearsal.failed.is_none() && rehearsal.shuts_out.is_none(),
        "version_before_why": rehearsal.shuts_out,
        "broken": broken,
    })
}
