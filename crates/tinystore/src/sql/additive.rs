//! Whether a migration leaves the program before it as it was: one whose file
//! begins with `-- additive` says that a program without it may open the file.
//!
//! ```sql
//! -- additive
//! alter table events add column week integer;
//! ```
//!
//! What it did decides, and not its words: the schema before and after it are
//! compared, and what each statement wrote, as SQLite told while it compiled.
//! What a program without it reads, writes or relies on must be as it was:
//!
//! | Takes the mark away                            | Since a program without the migration        |
//! |------------------------------------------------|---------------------------------------------|
//! | a table, column, index, view or trigger gone   | names it                                    |
//! | one of them another than it was                | counts on what it was                       |
//! | a new column that takes no null and no default | inserts without it                          |
//! | a new unique index on a table there was        | may insert what it refuses                  |
//! | a new child of a table there was, no `on delete` | deletes a parent, and would fail          |
//! | rows deleted, or a column there was updated    | may have read them                          |

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;

use super::changes::replaces;
use super::facts::{Facts, compiling};
use super::rows::failure;
use super::tokens::{Kind, Token, statements, tokens};
use crate::sqlite::{Migration, query_cached};
use crate::{Error, Result};

const MARK: &str = "additive";

/// Whether `script` says it is additive: a comment before its first
/// statement with that word alone.
pub(super) fn is_marked(script: &str) -> bool {
    let all = tokens(script);
    let mut head = all.iter().take_while(|token| token.kind == Kind::Comment);
    head.any(|comment| comment.text.trim_start_matches('-').trim() == MARK)
}

/// Runs a step marked additive, and refuses it when it is not.
pub(super) fn apply(connection: &Connection, step: &Migration) -> Result<()> {
    let mut judge = Judge::before(connection)?;
    for statement in statements(&step.sql) {
        let facts = run(connection, statement)?;
        judge.ran(statement, &facts);
    }
    match judge.breaks(connection)? {
        None => Ok(()),
        Some(why) => Err(refused(&why)),
    }
}

/// Why a step that is marked additive and is not fails.
pub(super) fn refused(why: &str) -> Error {
    crate::reasons::SQL_NOT_ADDITIVE
        .error(format!("marked `-- additive`, and a program without it could not go on: {why}"))
}

/// Runs one statement of a migration to its end, and gives what it does.
pub(super) fn run(connection: &Connection, statement: &str) -> Result<Facts> {
    let (ran, learned) = compiling(statement, || {
        let failed = |error| failure("its statements", error);
        let mut prepared = connection.prepare(statement).map_err(failed)?;
        let mut rows = prepared.raw_query();
        while rows.next().map_err(failed)?.is_some() {}
        Ok(())
    });
    ran.map(|()| learned.map(|learned| learned.into_facts()).unwrap_or_default())
}

/// What a step is judged by: the schema as it was, and what its statements
/// wrote.
pub(super) struct Judge {
    before: Schema,
    facts: Facts,
    /// The tables a statement that replaces rows inserted into.
    replaced: BTreeSet<String>,
}

impl Judge {
    pub(super) fn before(connection: &Connection) -> Result<Judge> {
        Ok(Judge { before: Schema::of(connection)?, facts: Facts::default(), replaced: BTreeSet::new() })
    }

    /// Notes what a statement of the step did.
    pub(super) fn ran(&mut self, statement: &str, facts: &Facts) {
        if replaces(statement) {
            self.replaced
                .extend(facts.writes.iter().filter(|(_, wrote)| wrote.inserts).map(|(table, _)| table.clone()));
        }
        self.facts.join(facts);
    }

    /// Why a program without the step could not go on, in words; none when
    /// it could.
    pub(super) fn breaks(&self, connection: &Connection) -> Result<Option<String>> {
        let after = Schema::of(connection)?;
        Ok(self.before.lost_in(&after).or_else(|| self.rows_changed()))
    }

    /// A row of a table there was that the step deleted, or a column there
    /// was that it updated.
    fn rows_changed(&self) -> Option<String> {
        let held =
            self.facts.writes.iter().filter_map(|(table, wrote)| Some((table, wrote, self.before.table(table)?)));
        held.into_iter().find_map(|(table, wrote, was)| {
            if wrote.deletes || self.replaced.contains(table) {
                return Some(format!("it deletes rows of {table}"));
            }
            let column = wrote.updates.iter().find(|column| was.column(column).is_some())?;
            Some(format!("it updates {table}.{column}"))
        })
    }
}

/// A database's own tables, and its other objects by their statements; the
/// store's and SQLite's left out.
struct Schema {
    tables: BTreeMap<String, Table>,
    /// An index, a view or a trigger by its name: what it is, the table it is
    /// on, and the words that make it.
    others: BTreeMap<String, (String, String, Vec<String>)>,
}

struct Table {
    /// The words of the statement that makes it, its comments left out.
    words: Vec<String>,
    columns: Vec<Column>,
    unique: BTreeSet<String>,
    parents: Vec<Parent>,
}

/// A column: its name, whether an insert must give it a value, and whether it
/// is of the primary key.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Column {
    name: String,
    asked: bool,
    key: bool,
}

/// A foreign key: the table it refers to, and what deleting a parent does.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Parent {
    table: String,
    on_delete: String,
}

const OBJECTS: &str = "select type, name, tbl_name, sql from sqlite_schema
    where sql is not null and name not glob 'sqlite_*' and name not glob '_tinystore_*'
        and tbl_name not glob '_tinystore_*'";
const COLUMNS: &str =
    "select name, \"notnull\" and dflt_value is null and hidden = 0, pk > 0 from pragma_table_xinfo(?1)";
const UNIQUE: &str = "select name from pragma_index_list(?1) where \"unique\" = 1";
const PARENTS: &str = "select \"table\", on_delete from pragma_foreign_key_list(?1) where seq = 0 order by id";

impl Schema {
    fn of(connection: &Connection) -> Result<Schema> {
        let objects: Vec<(String, String, String, String)> =
            query_cached(connection, (OBJECTS, "its schema"), [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?;
        let mut schema = Schema { tables: BTreeMap::new(), others: BTreeMap::new() };
        for (kind, name, on, sql) in objects {
            let words = words_of(&sql);
            if kind == "table" {
                let table = Table::of(connection, &name, words)?;
                schema.tables.insert(name.to_ascii_lowercase(), table);
            } else {
                schema.others.insert(name, (kind, on, words));
            }
        }
        Ok(schema)
    }

    fn table(&self, name: &str) -> Option<&Table> {
        self.tables.get(&name.to_ascii_lowercase())
    }

    /// The first thing of this schema that `after` has no more, or has
    /// otherwise, or that something new there gets in the way of.
    fn lost_in(&self, after: &Schema) -> Option<String> {
        for (name, was) in &self.tables {
            let Some(is) = after.tables.get(name) else { return Some(format!("it drops the table {name}")) };
            if let Some(why) = was.lost_in(name, is) {
                return Some(why);
            }
        }
        for (name, (kind, _, words)) in &self.others {
            match after.others.get(name) {
                None => return Some(format!("it drops the {kind} {name}")),
                Some((_, _, is)) if is != words => return Some(format!("it changes the {kind} {name}")),
                Some(_) => {}
            }
        }
        after.tables.iter().find_map(|(name, is)| self.holds_back(name, is)).or_else(|| self.refused_by(after))
    }

    /// A new foreign key of the table `name` that fails a delete from a table
    /// there was.
    fn holds_back(&self, name: &str, is: &Table) -> Option<String> {
        let mut had = self.tables.get(name).map(|was| was.parents.clone()).unwrap_or_default();
        is.parents.iter().find_map(|parent| {
            if let Some(at) = had.iter().position(|held| held == parent) {
                had.remove(at);
                return None;
            }
            let fails = ["NO ACTION", "RESTRICT"].contains(&parent.on_delete.as_str());
            let of_before = self.table(&parent.table).is_some();
            (fails && of_before).then(|| {
                let parent = &parent.table;
                format!(
                    "a row of {name} holds its {parent} back from a delete, without `on delete cascade` or `set null`"
                )
            })
        })
    }

    /// A new trigger on a table there was that refuses a write of it.
    fn refused_by(&self, after: &Schema) -> Option<String> {
        after.others.iter().find_map(|(name, (kind, on, words))| {
            let new = kind == "trigger" && !self.others.contains_key(name) && self.table(on).is_some();
            let raises = words.iter().any(|word| word == "raise");
            (new && raises).then(|| format!("its trigger {name} refuses writes of {on}"))
        })
    }
}

impl Table {
    fn of(connection: &Connection, name: &str, words: Vec<String>) -> Result<Table> {
        let columns = query_cached(connection, (COLUMNS, "a table's columns"), [name], |row| {
            Ok(Column { name: row.get(0)?, asked: row.get(1)?, key: row.get(2)? })
        })?;
        let unique: Vec<String> = query_cached(connection, (UNIQUE, "a table's indexes"), [name], |row| row.get(0))?;
        let parents = query_cached(connection, (PARENTS, "a table's foreign keys"), [name], |row| {
            Ok(Parent { table: row.get(0)?, on_delete: row.get(1)? })
        })?;
        Ok(Table { words, columns, unique: unique.into_iter().collect(), parents })
    }

    fn column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|column| column.name.eq_ignore_ascii_case(name))
    }

    fn lost_in(&self, name: &str, is: &Table) -> Option<String> {
        if let Some(gone) = self.columns.iter().find(|column| is.column(&column.name).is_none()) {
            return Some(format!("it drops the column {name}.{}", gone.name));
        }
        let new: Vec<&Column> = is.columns.iter().filter(|column| self.column(&column.name).is_none()).collect();
        if let Some(asked) = new.iter().find(|column| column.asked || column.key) {
            return Some(format!("an insert must give {name}.{}, which takes no null and has no default", asked.name));
        }
        if !only_columns_added(&self.words, &is.words, &new) {
            return Some(format!("it changes what {name} is beside its new columns"));
        }
        let unique = is.unique.iter().find(|index| !self.unique.contains(*index))?;
        Some(format!("the unique index {unique} refuses rows of {name} it takes now"))
    }
}

/// The words of a statement, its keywords and names in lower case and its
/// comments left out, so that two that say the same are the same.
fn words_of(sql: &str) -> Vec<String> {
    let plain = |token: &Token<'_>| match token.kind {
        Kind::Word => token.text.to_ascii_lowercase(),
        _ => token.text.to_owned(),
    };
    tokens(sql).iter().filter(|token| token.kind != Kind::Comment).map(plain).collect()
}

/// Whether `is` is `was` with the definitions of the columns `new` put in at
/// one place, as SQLite writes each `add column` after the last column, and
/// nothing else:
///
/// ```text
/// create table t (a int, check (a > 0))  →  create table t (a int, b text, check (a > 0))
/// ```
fn only_columns_added(was: &[String], is: &[String], new: &[&Column]) -> bool {
    let head = was.iter().zip(is).take_while(|(was, is)| was == is).count();
    let rest = was.len() - head;
    if is.len() < was.len() || !is.ends_with(&was[head..]) {
        return false;
    }
    let added = &is[head..is.len() - rest];
    let mut depth = 0;
    let definitions: Vec<&[String]> = added
        .split(|word| {
            match word.as_str() {
                "(" => depth += 1,
                ")" => depth -= 1,
                _ => {}
            }
            word == "," && depth == 0
        })
        .filter(|definition| !definition.is_empty())
        .collect();
    let of_a_new_column = |definition: &&[String]| {
        let first = tokens(&definition[0]).first().and_then(Token::name).map(|name| name.into_owned());
        first.is_some_and(|first| new.iter().any(|column| column.name.eq_ignore_ascii_case(&first)))
    };
    definitions.len() == new.len() && definitions.iter().all(of_a_new_column)
}

#[cfg(test)]
#[path = "additive_tests.rs"]
mod tests;
