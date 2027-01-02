//! `tinystore types`: a row type of each table, printed from a database's
//! migrations, and a program's statements checked against them.
//!
//! ```text
//! tinystore types ./migrations/app --out src/db/app.gen.ts
//! tinystore types ./migrations/app --check src
//! src/files.ts:12  select id, title from files   no such column: title
//! src/files.ts:31  width: number                 may be null
//! ```
//!
//! No store is opened: the migrations run on an empty database in memory.

mod check;
mod print;
mod source;

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use tinystore::sql::migrated::Migrated;

use crate::asked::{self, Asked, Done, Refused, failed, wrong};
use crate::help;
use source::Language;

pub(crate) fn run(args: &[String]) -> ExitCode {
    asked::run(&help::TYPES, args, types)
}

fn types(asked: Asked) -> Done {
    let folders = &asked.words;
    if folders.is_empty() {
        return Err(wrong("a database's migrations: types ./migrations/app"));
    }
    let databases = folders.iter().map(|folder| migrated(folder)).collect::<Result<Vec<Migrated>, Refused>>()?;
    let checked = asked.values("--check");
    if !checked.is_empty() {
        if let Some(flag) = ["--out", "--for", "--import"].iter().find(|flag| asked.has(flag)) {
            return Err(wrong(format!("--check or {flag}, not both: one reads a program and the other prints types")));
        }
        return check::run(&databases, &checked, asked.has("--json"));
    }
    if asked.has("--json") {
        return Err(wrong("--json is --check's"));
    }
    let [database] = &databases[..] else {
        return Err(wrong("one folder of migrations: several are --check's, for a program of several databases"));
    };
    print_types(&asked, &folders[0], database)
}

/// The migrations of `folder` applied to an empty database, each comment
/// that looks like a note and is none told on stderr.
fn migrated(folder: &str) -> Result<Migrated, Refused> {
    if !Path::new(folder).is_dir() {
        return Err(failed(format!("{folder}: no such directory of migrations")));
    }
    let database = Migrated::of(Path::new(folder)).map_err(|error| failed(format!("{folder}: {error}")))?;
    for unread in database.unread() {
        let (table, column, comment) = (unread.table, unread.column, unread.comment);
        asked::say("types", format!("{table}.{column}: `{comment}` names no one type, as `-- json: Settings` does"));
    }
    Ok(database)
}

fn print_types(asked: &Asked, folder: &str, database: &Migrated) -> Done {
    let out = asked.value("--out").map(Path::new);
    let language = language(asked.value("--for"), out)?;
    let tables = database.tables()?;
    let asked = print::Asked { tables: &tables, database: named(out, folder), import: asked.value("--import"), out };
    let text = print::print(language, &asked).map_err(wrong)?;
    let Some(out) = out else { return out!("{text}") };
    let count = tables.len();
    // a file that says the same is left as it is, and no watcher wakes
    if fs::read(out).is_ok_and(|held| held == text.as_bytes()) {
        return outln!("● {}  up to date: {count} tables", out.display());
    }
    fs::write(out, text).map_err(|error| failed(format!("{}: {error}", out.display())))?;
    outln!("● {}  wrote {count} tables", out.display())
}

/// The language `--for` names, or the one of the file `--out` does.
fn language(named: Option<&str>, out: Option<&Path>) -> Result<Language, Refused> {
    const TAKES: &str = "ts, py, go or rs";
    match (named, out) {
        (Some("ts"), _) => Ok(Language::TypeScript),
        (Some("py"), _) => Ok(Language::Python),
        (Some("go"), _) => Ok(Language::Go),
        (Some("rs"), _) => Ok(Language::Rust),
        (Some(other), _) => Err(wrong(format!("--for {other}: {TAKES}"))),
        (None, Some(out)) => {
            Language::of(out).ok_or_else(|| wrong(format!("--out {}: a file of {TAKES}, or --for", out.display())))
        }
        (None, None) => Err(wrong(format!("a file, --out src/db/app.gen.ts, or a language, --for {TAKES}"))),
    }
}

/// What the database is called in the types: the name of the file they are
/// written to, `app.gen.ts` being `App`, or the migrations' folder's.
fn named(out: Option<&Path>, folder: &str) -> String {
    let file = out.and_then(Path::file_name).or(Path::new(folder).file_name());
    let name = file.unwrap_or_default().to_string_lossy();
    print::pascal(name.split('.').next().unwrap_or_default())
}
