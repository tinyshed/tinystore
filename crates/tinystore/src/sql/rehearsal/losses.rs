//! What each statement of the migrations takes away, and what it adds: they
//! run on a connection of their own to the copy, each migration committed,
//! into a WAL that is thrown away after, so that the copy is as it was.
//!
//! | The statement            | How its rows are counted                                        |
//! |--------------------------|-----------------------------------------------------------------|
//! | `update`, `delete`, …    | by the capture of changed rows, each cell as it was and is      |
//! | `alter … drop column`    | the rows that held a value there, before it ran                 |
//! | `drop table`             | the same, of any column                                         |
//! | `drop table` of a rebuild | the table as the migration leaves it against how it found it   |

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension};

use super::{Statement, Step};
use crate::sql::additive::{self, Judge};
use crate::sql::changes::{Cell, Changes, Layout, Net};
use crate::sql::facts::Facts;
use crate::sql::tokens::statements;
use crate::sqlite::{
    Committed, Left, Migration, Settle, Settlers, Tx, check_foreign_keys, query_cached, quote_ident, rehearsing,
    rehearsing_beside, sql_error,
};
use crate::{Error, Memory, Result, SystemClock};

/// What the migrations did, up to the first that failed.
pub(super) struct Seen {
    pub(super) steps: Vec<Step>,
    pub(super) failed: Option<String>,
}

/// What the keys of one statement's rows may hold while they are counted.
const KEYS: u64 = 4 << 30;

/// Runs `pending` on the database at `file`, and leaves it as it was.
pub(super) fn of(file: &Path, pending: &[Migration]) -> Result<Seen> {
    let seen = {
        let writer = rehearsing(file)?;
        let changes = Changes::new(Arc::new(SystemClock), Memory::new(KEYS));
        let trial = Trial { file, writer: &writer, changes: &changes };
        trial.run_all(pending)?
    };
    // every commit of the trial lies there, and none in the file
    for journal in ["-wal", "-shm"] {
        let mut path = file.as_os_str().to_owned();
        path.push(journal);
        match fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(Error::io(Path::new(&path).display().to_string(), error));
            }
            _ => {}
        }
    }
    Ok(seen)
}

struct Trial<'t> {
    file: &'t Path,
    writer: &'t Connection,
    changes: &'t Changes,
}

/// A table dropped by a statement, by its place, whose rows are judged once
/// the migration is over: it may have been rebuilt.
struct Dropped {
    at: usize,
    /// What the table was called as the migration began.
    table: String,
}

impl Trial<'_> {
    fn run_all(&self, pending: &[Migration]) -> Result<Seen> {
        let mut steps = Vec::new();
        for step in pending {
            match self.run(step) {
                Ok(done) => steps.push(done),
                Err(error) => return Ok(Seen { steps, failed: Some(format!("{}: {error}", step.name)) }),
            }
        }
        let (committed, settlers) = (Committed::default(), Settlers::default());
        let checked = check_foreign_keys(&Tx::new(self.writer, &committed, &settlers), super::HISTORY);
        Ok(Seen { steps, failed: checked.err().map(|error| error.to_string()) })
    }

    /// Runs one migration and commits it.
    fn run(&self, migration: &Migration) -> Result<Step> {
        // what reads the database as the migration found it, whatever it does
        let beside = rehearsing_beside(self.file)?;
        self.does("begin immediate")?;
        let ran = self.run_statements(migration);
        let Ok((mut step, dropped)) = ran else {
            self.does("rollback")?;
            return ran.map(|(step, _)| step);
        };
        let (committed, settlers) = (Committed::default(), Settlers::default());
        self.changes.settle(&Tx::new(self.writer, &committed, &settlers), Left::All)?;
        self.does("commit")?;
        for Dropped { at, table } in dropped {
            if let Some(loses) = lost_in_a_rebuild(&beside, &table)? {
                step.statements[at].loses = loses;
            }
        }
        Ok(step)
    }

    fn run_statements(&self, migration: &Migration) -> Result<(Step, Vec<Dropped>)> {
        let mut judge = Judge::before(self.writer)?;
        let followed = self.followed()?;
        let mut step =
            Step { name: migration.name.to_string(), additive: additive::is_marked(&migration.sql), ..Step::default() };
        let (mut dropped, mut names) = (Vec::new(), Names::default());
        self.changes.record(self.writer)?;
        for sql in statements(&migration.sql) {
            let used = self.used()?;
            let facts = Facts::of(self.writer, sql)?;
            judge.ran(sql, &facts);
            let loses = if facts.schema.is_empty() {
                self.change_rows(sql, facts)?
            } else {
                let at = step.statements.len();
                self.change_schema(sql, facts, &mut names)?.counted(|table| dropped.push(Dropped { at, table }))
            };
            let grows = self.used()? - used;
            step.statements.push(Statement { sql: sql.to_owned(), loses, grows, ..Statement::default() });
        }
        step.breaks = judge.breaks(self.writer)?;
        if let Some(why) = step.breaks.as_ref().filter(|_| step.additive) {
            return Err(additive::refused(why));
        }
        step.rebuilds = self.unfollowed(&followed)?;
        Ok((step, dropped))
    }

    /// Runs a statement that writes rows, and counts those that lost a value.
    fn change_rows(&self, sql: &str, facts: Facts) -> Result<u64> {
        let watched = self.changes.before(self.writer, sql, Some(Arc::new(facts)))?;
        additive::run(self.writer, sql)?;
        let mut loses = 0;
        if let Some(watched) = &watched {
            self.changes.each_piece(self.writer, watched, |nets| {
                let layouts = self.changes.layouts();
                loses += nets.iter().filter(|net| lost_a_value(net, &layouts[net.layout])).count() as u64;
                Ok(())
            })?;
            self.changes.forget(self.writer, 0, None)?;
        }
        Ok(loses)
    }

    /// Runs a statement that changes the schema, and counts the rows that
    /// held a value in what it dropped: run, taken back to count them, and
    /// run again.
    fn change_schema(&self, sql: &str, facts: Facts, names: &mut Names) -> Result<Gone> {
        // no trigger of the capture's stands in its way
        self.changes.before(self.writer, sql, Some(Arc::new(facts)))?;
        let before = self.tables()?;
        self.does("savepoint rehearsed")?;
        additive::run(self.writer, sql)?;
        let gone = Gone::between(&before, &self.tables()?, names);
        let loses = match &gone.held {
            Some((table, columns)) => {
                self.does("rollback to rehearsed")?;
                let loses = self.holding(table, columns)?;
                additive::run(self.writer, sql)?;
                loses
            }
            None => 0,
        };
        self.does("release rehearsed")?;
        Ok(Gone { loses, ..gone })
    }

    /// The rows of `table` that hold a value in one of `columns`.
    fn holding(&self, table: &str, columns: &[String]) -> Result<u64> {
        if columns.is_empty() {
            return Ok(0);
        }
        let held: Vec<String> = columns.iter().map(|column| format!("{} is not null", quote_ident(column))).collect();
        count(self.writer, &format!("select count(*) from {} where {}", quote_ident(table), held.join(" or ")))
    }

    /// The program's tables now, each with the columns that hold its values.
    fn tables(&self) -> Result<BTreeMap<String, Vec<String>>> {
        let names: Vec<String> = query_cached(self.writer, (TABLES, "its tables"), [], |row| row.get(0))?;
        let columns = |name: String| -> Result<(String, Vec<String>)> {
            let columns = query_cached(self.writer, (COLUMNS, "a table's columns"), [&name], |row| row.get(0))?;
            Ok((name, columns))
        };
        names.into_iter().map(columns).collect()
    }

    /// The bytes of the pages in use.
    fn used(&self) -> Result<i64> {
        let used = self.writer.query_row(USED, [], |row| row.get(0));
        used.map_err(|error| sql_error("the pages it uses", error))
    }

    /// The tables a search index follows, by the index.
    fn followed(&self) -> Result<Vec<(String, String)>> {
        query_cached(self.writer, (FOLLOWED, "its search indexes"), [], |row| Ok((row.get(0)?, row.get(1)?)))
    }

    /// The indexes of `before` whose table a migration made again without
    /// them: each reads its table whole at its next open.
    fn unfollowed(&self, before: &[(String, String)]) -> Result<Vec<String>> {
        let (now, tables) = (self.followed()?, self.tables()?);
        let lost = before
            .iter()
            .filter(|(index, table)| !now.iter().any(|(still, _)| still == index) && tables.contains_key(table));
        Ok(lost.map(|(index, _)| index.clone()).collect())
    }

    fn does(&self, sql: &str) -> Result<()> {
        self.writer.execute_batch(sql).map_err(|error| sql_error(sql, error))
    }
}

const TABLES: &str = "select name from pragma_table_list where schema = 'main' and type in ('table', 'virtual')
    and name not glob 'sqlite_*' and name not glob '_tinystore_*'";
const COLUMNS: &str = "select name from pragma_table_xinfo(?1) where hidden = 0";
const USED: &str = "select (page_count - freelist_count) * page_size
    from pragma_page_count, pragma_freelist_count, pragma_page_size";
/// A table's index goes by the name of its triggers, `_tinystore_search_<index>_insert`.
const FOLLOWED: &str = "select substr(name, 19, length(name) - 25), tbl_name from sqlite_schema
    where type = 'trigger' and name glob '_tinystore_search_*_insert'";

fn count(connection: &Connection, sql: &str) -> Result<u64> {
    let counted = connection.query_row(sql, [], |row| row.get::<_, i64>(0));
    counted.map(i64::unsigned_abs).map_err(|error| sql_error("count the rows it loses", error))
}

/// Whether a row's change took a value from it: it is gone, or a cell that
/// held one holds another or none.
fn lost_a_value(net: &Net, layout: &Layout) -> bool {
    let Some(old) = &net.old else { return false };
    let held = |at: &usize| !matches!(old[*at], None | Some(Cell::Null));
    match &net.new {
        // the rowid of a table without a key is no value of it
        None => (0..layout.of_the_table().len()).any(|at| held(&at)),
        Some(_) => net.changed().iter().any(held),
    }
}

/// What the tables were called as the migration began, by their names now.
#[derive(Default)]
struct Names(BTreeMap<String, String>);

impl Names {
    fn first_of(&self, name: &str) -> String {
        self.0.get(name).cloned().unwrap_or_else(|| name.to_owned())
    }

    fn renamed(&mut self, from: &str, to: &str) {
        let first = self.0.remove(from).unwrap_or_else(|| from.to_owned());
        self.0.insert(to.to_owned(), first);
    }
}

/// What one statement dropped.
#[derive(Default)]
struct Gone {
    /// The table that held values and the columns they were in.
    held: Option<(String, Vec<String>)>,
    /// What a table gone whole was called as the migration began.
    table: Option<String>,
    loses: u64,
}

impl Gone {
    /// What of `before` is not in `after`, one statement later: a statement
    /// that renames a table or a column drops neither.
    fn between(
        before: &BTreeMap<String, Vec<String>>,
        after: &BTreeMap<String, Vec<String>>,
        names: &mut Names,
    ) -> Gone {
        for (table, columns) in before {
            let Some(left) = after.get(table) else {
                let renamed = after.iter().find(|(name, now)| !before.contains_key(*name) && *now == columns);
                if let Some((to, _)) = renamed {
                    names.renamed(table, to);
                    return Gone::default();
                }
                let held = Some((table.clone(), columns.clone()));
                return Gone { held, table: Some(names.first_of(table)), loses: 0 };
            };
            if left.len() < columns.len() {
                let gone = columns.iter().filter(|column| !left.contains(column)).cloned().collect();
                return Gone { held: Some((table.clone(), gone)), ..Gone::default() };
            }
        }
        Gone::default()
    }

    /// The rows it took values from, a table gone whole told to `dropped`.
    fn counted(self, dropped: impl FnOnce(String)) -> u64 {
        if let Some(table) = self.table {
            dropped(table);
        }
        self.loses
    }
}

/// The rows of `table` that lost a value in a migration that dropped it and
/// made it again, as `beside` reads it, before in `main` and after in
/// `after`; none for a table that is gone for good, or that it never had.
fn lost_in_a_rebuild(beside: &Connection, table: &str) -> Result<Option<u64>> {
    let there = |schema: &str| -> Result<bool> {
        let text = format!("select 1 from {schema}.sqlite_schema where type = 'table' and name = ?1 collate nocase");
        let found = beside.query_row(&text, [table], |_| Ok(())).optional();
        found.map(|found| found.is_some()).map_err(|error| sql_error("look for a rebuilt table", error))
    };
    if !there("main")? || !there("after")? {
        return Ok(None);
    }
    let Some(was) = Layout::of(beside, table)? else { return Ok(None) };
    let now: Vec<String> =
        query_cached(beside, (COLUMNS_AFTER, "a rebuilt table's columns"), [table], |row| row.get(0))?;
    let (kept, gone): (Vec<&String>, Vec<&String>) =
        was.of_the_table().iter().partition(|column| now.iter().any(|name| name.eq_ignore_ascii_case(column)));
    let keys: Vec<&String> = was.key.iter().map(|at| &was.columns[*at]).collect();
    let told_apart = !was.by_rowid && keys.iter().all(|key| kept.contains(key));
    let loses = if told_apart { by_key(beside, table, &keys, (&kept, &gone)) } else { by_number(beside, table, &gone) };
    loses.map(Some)
}

/// The rows of a rebuilt table that are gone, or whose value in a column
/// `kept` is another, or that held one in a column `gone`.
fn by_key(beside: &Connection, table: &str, keys: &[&String], (kept, gone): (&[&String], &[&String])) -> Result<u64> {
    let table = quote_ident(table);
    let same_key: Vec<String> = keys.iter().map(|key| format!("was.{0} = now.{0}", quote_ident(key))).collect();
    let changed = kept.iter().map(|column| {
        let column = quote_ident(column);
        format!("was.{column} is not null and was.{column} is not now.{column}")
    });
    let lost: Vec<String> = held_in(gone).chain(changed).collect();
    let text = format!(
        "select count(*) from main.{table} was left join after.{table} now on {} where {}",
        same_key.join(" and "),
        lost.join(" or ")
    );
    count(beside, &text)
}

/// The same of a table whose rows nothing that stayed tells apart: as many
/// rows are gone as it has fewer.
fn by_number(beside: &Connection, table: &str, gone: &[&String]) -> Result<u64> {
    let table = quote_ident(table);
    let fewer = format!("select max(0, (select count(*) from main.{table}) - (select count(*) from after.{table}))");
    let fewer = count(beside, &fewer)?;
    let held: Vec<String> = held_in(gone).collect();
    if held.is_empty() {
        return Ok(fewer);
    }
    Ok(fewer.max(count(beside, &format!("select count(*) from main.{table} was where {}", held.join(" or ")))?))
}

fn held_in<'c>(columns: &'c [&String]) -> impl Iterator<Item = String> + 'c {
    columns.iter().map(|column| format!("was.{} is not null", quote_ident(column)))
}

const COLUMNS_AFTER: &str = "select name from pragma_table_xinfo(?1, 'after') where hidden = 0";
