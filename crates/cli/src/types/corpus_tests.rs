//! A check of the repository against itself: the code blocks of the docs and
//! the tests of each SDK, each file's statements against the tables that file
//! makes, or the docs' pages together.

use std::path::{Path, PathBuf};

use tinystore::sql::migrated::Migrated;

use super::super::super::source::{Files, made_in, under};
use super::super::{Checked, Finding, check};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// What the tests get wrong on purpose, to see it refused, and the values a
/// test takes for no null since it just wrote them: the file, and the
/// statement, the type or the problem told of it.
const MEANT: [(&str, &str); 17] = [
    ("clock.test.ts", "number  may be null"),
    ("sql.test.ts", "string  may be null"),
    ("sql.test.ts", "number  may be null"),
    ("sql.test.ts", "select tss from samples"),
    // two columns read into a note of seven, whose order alone it compares
    ("sql.test.ts", "the statement answers no such column"),
    // its server is the test's own, which makes no table
    ("sql.test.ts", "update items set stock"),
    ("test_sql.py", "select tss from readings"),
    ("test_sql.py", "int  may be null"),
    ("test_sql.py", "str  may be null"),
    ("test_plain_functions.py", "int  may be null"),
    ("test_mistakes.py", "select titel from notes"),
    // it reads the titles alone, of notes it just wrote
    ("unawaited.test.ts", "the statement answers no such column"),
    ("unawaited.test.ts", "string  may be null"),
    // the packages' skills are only compiled, and a list's `?` is the SDK's to spell out
    ("skill_calls.py", "select * from some where id in ?"),
    ("calls_test.go", "select * from some where id in ?"),
    ("sqldb_test.go", "select titel from notes"),
    // its columns are asked twice by one name
    ("sqldb_test.go", "the statement answers no such column"),
];

/// Columns the docs' prose speaks of, whose migration its page leaves out or
/// another page shows.
const PROSE: &str = "
    create table notes (id text, author_id integer, title text, body text);
    create table chats (id text, title text, summary text, summary_fence text);
    create table messages (id integer primary key, chat_id text, role text, text text, created_at integer,
        reply_to integer, embedding blob);
    create table orders (id integer primary key, item text not null, paid integer);
    create table tasks (id integer primary key, title text, status text, list integer);
";

pub(super) fn run() {
    let dir = tempfile::tempdir().unwrap();
    let pages = pages(dir.path());
    let schemas: Vec<Vec<Migrated>> = pages.iter().map(|page| schemas_of(page)).collect();
    let prose = Migrated::of([("0001_prose.sql", PROSE)]).unwrap();
    let (mut told, mut all) = (Vec::new(), Checked::default());
    for (page, own) in pages.iter().zip(&schemas) {
        // a page's own tables first, and then those of any other
        let any: Vec<&Migrated> = own.iter().chain([&prose]).chain(schemas.iter().flatten()).collect();
        take(any, page, &mut all, &mut told);
    }
    for test in tests() {
        let file = [test];
        let own = schemas_of(&file);
        take(own.iter().collect(), &file, &mut all, &mut told);
    }
    let meant = |line: &&String| MEANT.iter().any(|(file, problem)| line.contains(file) && line.contains(problem));
    let alarms: Vec<&str> = told.iter().filter(|line| !meant(line)).map(String::as_str).collect();
    println!(
        "{} statements checked, {} row types compared, {} built at run time, {} of tables no source makes, {} wrong on \
         purpose",
        all.statements,
        all.compared,
        all.built,
        all.elsewhere,
        told.len() - alarms.len()
    );
    assert!(alarms.is_empty(), "{} false alarms:\n{}", alarms.len(), alarms.join("\n"));
}

/// Checks `files` and adds what it read to `all`, and what it found to
/// `told`. A table nothing here makes is the prose's to name, and one made
/// more than once is the one that raises no finding.
fn take(mut databases: Vec<&Migrated>, files: &[PathBuf], all: &mut Checked, told: &mut Vec<String>) {
    let paths: Vec<String> = files.iter().map(|file| file.display().to_string()).collect();
    let mut checked = check(&databases, &paths).unwrap();
    for _ in 1..databases.len() {
        if checked.findings.is_empty() {
            break;
        }
        databases.rotate_left(1);
        let again = check(&databases, &paths).unwrap().findings;
        checked.findings.retain(|found| again.contains(found));
    }
    let (unmade, found): (Vec<Finding>, Vec<Finding>) =
        checked.findings.into_iter().partition(|found| found.problem.starts_with("no such table"));
    all.statements += checked.statements - unmade.len();
    all.compared += checked.compared;
    all.built += checked.built;
    all.elsewhere += checked.elsewhere + unmade.len();
    told.extend(found.iter().map(|one| format!("{}:{}  {}  {}", one.file, one.line, one.what, one.problem)));
}

/// The code blocks of each page of the docs, each a file under `dir`.
fn pages(dir: &Path) -> Vec<Vec<PathBuf>> {
    let (mut pages, mut left) = (Vec::new(), vec![PathBuf::from(ROOT).join("docs")]);
    while let Some(folder) = left.pop() {
        for entry in std::fs::read_dir(folder).unwrap().map(Result::unwrap) {
            let path = entry.path();
            if path.is_dir() {
                // an older release's page shows the calls of its own version
                left.extend(Some(path).filter(|path| !path.ends_with("releases") && !path.ends_with("reference")));
            } else if path.extension().is_some_and(|extension| extension == "md") {
                pages.push(blocks_of(&path, dir));
            }
        }
    }
    pages.sort();
    pages
}

fn blocks_of(page: &Path, dir: &Path) -> Vec<PathBuf> {
    let text = std::fs::read_to_string(page).unwrap();
    let name = page.strip_prefix(ROOT).unwrap().display().to_string().replace(['\\', '/', ' '], "_");
    let mut written = Vec::new();
    let mut lines = text.lines().enumerate();
    while let Some((at, line)) = lines.next() {
        let Some(fence) = line.strip_prefix("```").filter(|fence| !fence.is_empty()) else { continue };
        let inside: Vec<&str> =
            lines.by_ref().map(|(_, line)| line).take_while(|line| !line.starts_with("```")).collect();
        let extension = match fence.split([' ', '{']).next().unwrap_or_default() {
            "ts" => "ts",
            "python" => "py",
            "go" => "go",
            "rust" => "rs",
            "sql" => "sql.ts",
            _ => continue,
        };
        // a migration is one string of a source
        let inside = inside.join("\n");
        let inside = if extension == "sql.ts" { format!("sql`{}`", inside.replace('`', "")) } else { inside };
        // a page's folder is its own, as a package of Go's is
        let path = dir.join(&name).join(format!("{}.{extension}", at + 1));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, inside).unwrap();
        written.push(path);
    }
    written
}

/// The SDKs' tests. The library's own are left out: they misuse statements
/// and change their tables as they run, to see what becomes of it.
fn tests() -> Vec<PathBuf> {
    let folders = ["sdk/js/test", "sdk/python/tests", "sdk/go"];
    folders.iter().flat_map(|folder| under(&Path::new(ROOT).join(folder)).unwrap()).collect()
}

/// The tables the sources make: each statement that makes one goes to the
/// first schema that takes it, or to a new one, since a test makes the same
/// table again in another store.
fn schemas_of(sources: &[PathBuf]) -> Vec<Migrated> {
    let mut files = Files::default();
    let mut schemas: Vec<Vec<(String, String)>> = vec![Vec::new()];
    for statement in sources.iter().flat_map(|source| made_in(&mut files, source)) {
        let with = |taken: &[(String, String)]| {
            let more = (format!("{:04}_a.sql", taken.len() + 1), statement.clone());
            let all: Vec<(String, String)> = taken.iter().cloned().chain([more]).collect();
            Migrated::of(all.clone()).is_ok().then_some(all)
        };
        match schemas.iter().enumerate().find_map(|(at, taken)| Some((at, with(taken)?))) {
            Some((at, all)) => schemas[at] = all,
            None => schemas.extend(with(&[])),
        }
    }
    schemas.into_iter().map(|taken| Migrated::of(taken).unwrap()).collect()
}
