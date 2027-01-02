//! `types --check`: every statement of a program's source compiled against
//! its databases' migrated schemas, and every type its rows read into
//! compared with what the statement answers. What the source does not say for
//! sure is counted and never guessed at.

use std::collections::BTreeSet;
use std::path::Path;

use tinystore::sql::migrated::{Answered, Migrated, Null, Why};

use super::source::{self, Field, Files, Reads, Statement};
use crate::asked::{Done, Refused, failed};

/// What a check says of one place in the source.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Finding {
    file: String,
    line: usize,
    /// The statement, or the field of a row's type.
    what: String,
    problem: String,
}

/// What a check read, and what it found.
#[derive(Debug, Default)]
struct Checked {
    /// The statements compiled.
    statements: usize,
    /// Those whose rows' type was compared.
    compared: usize,
    /// The calls whose text is put together as the program runs.
    built: usize,
    /// The statements that name a table the program makes itself, or a
    /// database by its name, which no migration says.
    elsewhere: usize,
    findings: BTreeSet<Finding>,
}

pub(super) fn run(databases: &[Migrated], paths: &[String], json: bool) -> Done {
    let checked = check(&databases.iter().collect::<Vec<&Migrated>>(), paths)?;
    if json { print_json(&checked) } else { print(&checked) }?;
    match checked.findings.len() {
        0 => Ok(()),
        1 => Err(failed("1 finding")),
        count => Err(failed(format!("{count} findings"))),
    }
}

fn check(databases: &[&Migrated], paths: &[String]) -> Result<Checked, Refused> {
    let mut files = Files::default();
    let mut found = Vec::new();
    for path in paths {
        let under = source::under(Path::new(path)).map_err(|error| failed(format!("--check {path}: {error}")))?;
        for file in under {
            let of_the_file = source::statements(&mut files, &file);
            found.push((file, of_the_file));
        }
    }
    let statements = found.iter().flat_map(|(_, found)| &found.statements);
    let own: BTreeSet<String> = statements.filter_map(|statement| made(&statement.text)).collect();
    let mut checked = Checked::default();
    for (file, found) in &found {
        checked.built += found.built;
        for statement in &found.statements {
            checked.take(databases, &own, &file.display().to_string(), statement);
        }
    }
    Ok(checked)
}

/// The table a statement of the program's makes as it runs, in small letters.
fn made(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split(|each: char| each.is_whitespace() || each == '(').collect();
    let mut words = words.into_iter().filter(|word| !word.is_empty());
    words.next().filter(|word| word.eq_ignore_ascii_case("create"))?;
    let skipped = ["temp", "temporary", "virtual", "table", "view", "if", "not", "exists"];
    let name = words.find(|word| !skipped.iter().any(|skip| word.eq_ignore_ascii_case(skip)))?;
    Some(plain(name))
}

fn plain(name: &str) -> String {
    name.trim_matches(['"', '`', '[', ']']).to_ascii_lowercase()
}

/// The verbs whose statements make and change tables, which a program's own
/// migrations or tests run and no schema here answers for.
fn changes_the_schema(text: &str) -> bool {
    let first = text.split_whitespace().next().unwrap_or_default();
    ["create", "drop", "alter"].iter().any(|verb| first.eq_ignore_ascii_case(verb))
}

impl Checked {
    fn take(&mut self, databases: &[&Migrated], own: &BTreeSet<String>, file: &str, statement: &Statement) {
        if changes_the_schema(&statement.text) {
            return;
        }
        let columns = match answers(databases, &statement.text) {
            Ok(columns) => columns,
            Err(Unread::Syntax(_)) if statement.unsure => {
                self.built += 1;
                return;
            }
            Err(Unread::Table(table)) if own.contains(&plain(&table)) || table.contains('.') => {
                self.elsewhere += 1;
                return;
            }
            Err(unread) => {
                self.statements += 1;
                let (what, problem) = (shortened(&statement.text), unread.to_string());
                self.findings.insert(Finding { file: file.to_owned(), line: statement.line, what, problem });
                return;
            }
        };
        self.statements += 1;
        // a hole that may be a list of columns answers as one, named as its `?`
        if statement.unsure && columns.iter().any(|column| column.name == "?") {
            return;
        }
        self.compare(&columns, file, statement);
    }

    /// Compares the type a statement's rows read into with its columns.
    fn compare(&mut self, columns: &[Answered], file: &str, statement: &Statement) {
        self.compared += usize::from(!matches!(statement.reads, Reads::Unsaid));
        match &statement.reads {
            Reads::Unsaid => {}
            Reads::Row(fields) => {
                for field in fields {
                    let column = columns.iter().find(|column| column.name == field.column);
                    match column {
                        Some(column) => self.values(field, column, file, statement),
                        None if field.optional => {}
                        None => self.find(field, file, statement, "the statement answers no such column".to_owned()),
                    }
                }
            }
            Reads::Value(field) => {
                columns.iter().take(1).for_each(|column| self.values(field, column, file, statement))
            }
            Reads::Places(fields) if fields.len() == columns.len() => {
                fields.iter().zip(columns).for_each(|(field, column)| self.values(field, column, file, statement));
            }
            Reads::Places(fields) => {
                let problem = format!("the statement answers {} columns", columns.len());
                fields.iter().take(1).for_each(|field| self.find(field, file, statement, problem.clone()));
            }
        }
    }

    /// Notes where a column gives what the field's type does not take.
    fn values(&mut self, field: &Field, column: &Answered, file: &str, statement: &Statement) {
        if column.plain_text && field.refuses_text {
            self.find(field, file, statement, "holds text, and no comment says json".to_owned());
        }
        if let Null::May(why) = column.nulls
            && field.refuses_null
        {
            let why = because(why).map(|why| format!(": {why}")).unwrap_or_default();
            self.find(field, file, statement, format!("may be null{why}"));
        }
    }

    /// Notes what is wrong with `field`, and where the statement is when it
    /// stands apart from the type.
    fn find(&mut self, field: &Field, file: &str, statement: &Statement, problem: String) {
        let of = field.file.display().to_string();
        let near = of == file && field.line.abs_diff(statement.line) <= 1;
        let read = if near { String::new() } else { format!(", read at {file}:{}", statement.line) };
        let what = shortened(&field.written);
        self.findings.insert(Finding { file: of, line: field.line, what, problem: format!("{problem}{read}") });
    }
}

/// Why a statement did not compile.
enum Unread {
    /// The table no database has.
    Table(String),
    Syntax(String),
    Other(String),
}

impl std::fmt::Display for Unread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unread::Table(table) => write!(f, "no such table: {table}"),
            Unread::Syntax(why) | Unread::Other(why) => f.write_str(why),
        }
    }
}

impl Unread {
    /// What SQLite said, out of the sentence the store puts around it; the
    /// store's own words for what it refuses itself.
    fn of(error: &tinystore::Error) -> Unread {
        let said = std::error::Error::source(error).map_or_else(|| error.to_string(), ToString::to_string);
        // rusqlite repeats the statement after SQLite's own words
        let said = said.split(" in ").next().unwrap_or_default().trim().to_owned();
        if let Some(table) = said.strip_prefix("no such table: ") {
            return Unread::Table(table.to_owned());
        }
        if said.contains("syntax error") || said.contains("incomplete input") {
            return Unread::Syntax(said);
        }
        Unread::Other(said)
    }
}

/// What `text` answers on the first database that compiles it; otherwise
/// why the one that holds its tables does not.
fn answers(databases: &[&Migrated], text: &str) -> Result<Vec<Answered>, Unread> {
    let mut first: Option<Unread> = None;
    for database in databases {
        match database.answers(text) {
            Ok(columns) => return Ok(columns),
            Err(error) => {
                let unread = Unread::of(&error);
                let better = matches!((&first, &unread), (None, _) | (Some(Unread::Table(_)), Unread::Other(_)));
                first = if better { Some(unread) } else { first };
            }
        }
    }
    Err(first.unwrap_or_else(|| Unread::Other("no database".to_owned())))
}

/// Why a column may be null, where the column itself does not say.
fn because(why: Why) -> Option<&'static str> {
    match why {
        Why::Column => None,
        Why::Join => Some("the join may find no row"),
        Why::NoRows => Some("there may be no row to take it of"),
        Why::Filter => Some("no row may pass the filter"),
        Why::Subquery => Some("the subquery may find no row"),
        Why::Case => Some("the case has no else"),
        Why::Equal => Some("nullif makes it so"),
        Why::Written => Some("the statement says null"),
    }
}

/// A statement on one line, cut where a terminal's would run on.
fn shortened(text: &str) -> String {
    const MOST: usize = 60;
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= MOST {
        return line;
    }
    let cut: String = line.chars().take(MOST - 1).collect();
    format!("{}…", cut.trim_end())
}

fn print(checked: &Checked) -> Done {
    let places: Vec<String> = checked.findings.iter().map(|found| format!("{}:{}", found.file, found.line)).collect();
    let widest = |widths: &mut dyn Iterator<Item = usize>| widths.max().unwrap_or(0);
    let place = widest(&mut places.iter().map(|place| place.chars().count()));
    let what = widest(&mut checked.findings.iter().map(|found| found.what.chars().count()));
    for (found, at) in checked.findings.iter().zip(&places) {
        outln!("{at:place$}  {:what$}  {}", found.what, found.problem)?;
    }
    let mut said = vec![format!("{} checked", counted(checked.statements, "statement"))];
    said.push(format!("{} compared", counted(checked.compared, "row type")));
    if checked.built > 0 {
        said.push(format!("{} built at run time, not checked", counted(checked.built, "statement")));
    }
    if checked.elsewhere > 0 {
        said.push(format!("{} of tables no migration makes, not checked", counted(checked.elsewhere, "statement")));
    }
    let mark = if checked.findings.is_empty() { "●" } else { "○" };
    outln!("{mark} {}", said.join(", "))
}

fn counted(count: usize, of: &str) -> String {
    if count == 1 { format!("1 {of}") } else { format!("{count} {of}s") }
}

fn print_json(checked: &Checked) -> Done {
    let findings: Vec<serde_json::Value> = checked
        .findings
        .iter()
        .map(|found| {
            serde_json::json!({
                "file": found.file, "line": found.line, "what": found.what, "problem": found.problem,
            })
        })
        .collect();
    let all = serde_json::json!({
        "statements": checked.statements,
        "compared": checked.compared,
        "built": checked.built,
        "elsewhere": checked.elsewhere,
        "findings": findings,
    });
    outln!("{all}")
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
