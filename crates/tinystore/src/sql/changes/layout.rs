//! A table as its captured rows lie: its columns, what names one of its rows,
//! and the temporary triggers that copy each row it changes.
//!
//! ```text
//! create temp trigger "__tinystore_changed_0_update" after update on main."tasks" begin
//!   insert into "__tinystore_changes" (layout, op, c0, c1) values (0, 1, old."id", old."title");
//!   insert into "__tinystore_changes" (layout, op, c0, c1) values (0, 2, new."id", new."title");
//! end
//! ```
//!
//! A row that `replace into` deletes to make room fires no delete trigger,
//! so where a statement may replace, a trigger before the write notes the
//! rows that hold the new row's key or a unique value of it, and the one
//! after keeps those that are gone:
//!
//! ```text
//! before insert ── the rows in its way ──► __tinystore_replaced
//! after insert ─── those of them gone ──► __tinystore_changes, then the new row
//! ```

use rusqlite::{Connection, OptionalExtension};

use crate::sqlite::{query_cached, quote_ident, sql_error};
use crate::{Error, Result};

/// Where the triggers copy rows, on the writer alone and in no file.
pub(super) const CHANGES: &str = "\"__tinystore_changes\"";
/// The rows in a write's way, until the write says whether it replaced them.
pub(super) const REPLACED: &str = "\"__tinystore_replaced\"";

/// What a copied row was, as `op` keeps it.
pub(super) const INSERTED: i64 = 0;
pub(super) const BEFORE: i64 = 1;
pub(super) const AFTER: i64 = 2;
pub(super) const DELETED: i64 = 3;

/// A table whose rows are captured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    pub(crate) table: String,
    /// Its columns in their order, without the generated ones, which follow
    /// the others; and last, in a table without a primary key, the rowid by
    /// the name that reads it.
    pub(crate) columns: Vec<String>,
    /// The places of the columns that name a row, in the key's order.
    pub(crate) key: Vec<usize>,
    /// Whether the last column is the rowid, which is no column of the table.
    pub(crate) by_rowid: bool,
}

const KIND: &str = "select type, name from pragma_table_list(?1) where schema = 'main'";
const COLUMNS: &str = "select name, pk from pragma_table_xinfo(?1) where hidden = 0 order by cid";
const ROWIDS: [&str; 3] = ["rowid", "_rowid_", "oid"];

impl Layout {
    /// How `table` lies now; none for what holds no rows a trigger sees: a
    /// view, a virtual table or the tables one keeps its rows in.
    pub(crate) fn of(connection: &Connection, table: &str) -> Result<Option<Layout>> {
        let found: Option<(String, String)> = connection
            .prepare_cached(KIND)
            .and_then(|mut select| select.query_row([table], |row| Ok((row.get(0)?, row.get(1)?))).optional())
            .map_err(|error| sql_error(format!("look at table {table}"), error))?;
        let Some((_, name)) = found.filter(|(kind, _)| kind == "table") else { return Ok(None) };
        let read: Vec<(String, i64)> =
            query_cached(connection, (COLUMNS, "a table's columns"), [table], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let mut key: Vec<(i64, usize)> =
            read.iter().enumerate().filter(|(_, (_, place))| *place > 0).map(|(at, (_, place))| (*place, at)).collect();
        key.sort_unstable();
        let mut key: Vec<usize> = key.into_iter().map(|(_, at)| at).collect();
        let mut columns: Vec<String> = read.into_iter().map(|(name, _)| name).collect();
        let by_rowid = key.is_empty();
        if by_rowid {
            let rowid = rowid_of(&columns).ok_or_else(|| {
                Error::invalid(format!("table {table}: no primary key, and its columns take every name of its rowid"))
            })?;
            key.push(columns.len());
            columns.push(rowid.to_owned());
        }
        Ok(Some(Layout { table: name, columns, key, by_rowid }))
    }

    /// The columns the table has: all but the rowid's own name.
    pub(crate) fn of_the_table(&self) -> &[String] {
        &self.columns[..self.columns.len() - usize::from(self.by_rowid)]
    }

    pub(crate) fn place_of(&self, column: &str) -> Option<usize> {
        self.columns.iter().position(|name| name.eq_ignore_ascii_case(column))
    }

    /// `"list" is ?1 and "id" is ?2`: one row, its key's values bound from
    /// the place `first` on.
    pub(crate) fn one_row(&self, first: usize) -> String {
        let same = |(at, place): (usize, &usize)| format!("{} is ?{}", quote_ident(&self.columns[*place]), first + at);
        self.key.iter().enumerate().map(same).collect::<Vec<_>>().join(" and ")
    }

    /// `of."id", of."title"`: each column as the triggers read it.
    fn cells(&self, of: &str) -> String {
        let cells: Vec<String> = self.columns.iter().map(|column| format!("{of}.{}", quote_ident(column))).collect();
        cells.join(", ")
    }
}

fn rowid_of(columns: &[String]) -> Option<&'static str> {
    ROWIDS.into_iter().find(|rowid| !columns.iter().any(|column| column.eq_ignore_ascii_case(rowid)))
}

/// `c0, c1, c2`: where a row of `width` columns is kept.
pub(super) fn kept_in(width: usize) -> String {
    (0..width).map(|at| format!("c{at}")).collect::<Vec<_>>().join(", ")
}

/// What a write does to a table's rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Event {
    Insert,
    Update,
    Delete,
}

impl Event {
    fn name(self) -> &'static str {
        match self {
            Event::Insert => "insert",
            Event::Update => "update",
            Event::Delete => "delete",
        }
    }
}

/// A layout's trigger of one event, by its number among those of the
/// transaction, and whether it looks for the rows a write replaces.
pub(super) struct Trigger<'l> {
    pub(super) layout: &'l Layout,
    pub(super) number: usize,
    pub(super) event: Event,
    pub(super) replaces: bool,
}

impl Trigger<'_> {
    /// The trigger's name: one that looks for replaced rows has its own.
    pub(super) fn name(&self) -> String {
        let looks = if self.replaces { "_replacing" } else { "" };
        format!("__tinystore_changed_{}_{}{looks}", self.number, self.event.name())
    }

    /// What makes the trigger, and the one before the write that it needs.
    pub(super) fn sql(&self, connection: &Connection) -> Result<String> {
        let before = if self.replaces { self.before(&unique_values(connection, self.layout)?) } else { String::new() };
        let (on, event) = (self.on(), self.event.name());
        let body = match self.event {
            Event::Insert => self.copy(INSERTED, "new"),
            Event::Update => self.copy(BEFORE, "old") + &self.copy(AFTER, "new"),
            Event::Delete => self.copy(DELETED, "old"),
        };
        let gone = if self.replaces { self.gone() } else { String::new() };
        Ok(format!("{before}create temp trigger {} after {event} on {on} begin {gone}{body}end;", self.quoted("")))
    }

    fn quoted(&self, suffix: &str) -> String {
        quote_ident(&format!("{}{suffix}", self.name()))
    }

    fn on(&self) -> String {
        format!("main.{}", quote_ident(&self.layout.table))
    }

    fn copy(&self, op: i64, of: &str) -> String {
        let columns = kept_in(self.layout.columns.len());
        let (number, cells) = (self.number, self.layout.cells(of));
        format!("insert into {CHANGES} (layout, op, {columns}) values ({number}, {op}, {cells}); ")
    }

    /// Notes the rows that hold what the new row is to hold alone.
    fn before(&self, unique: &[Vec<String>]) -> String {
        let (on, event, number) = (self.on(), self.event.name(), self.number);
        let same = |columns: &Vec<String>| {
            let each = columns.iter().map(|column| format!("held.{0} = new.{0}", quote_ident(column)));
            format!("({})", each.collect::<Vec<_>>().join(" and "))
        };
        let in_its_way = unique.iter().map(same).collect::<Vec<_>>().join(" or ");
        let itself = match self.event {
            Event::Update => format!(" and not ({})", self.by_key("held", "old")),
            Event::Insert | Event::Delete => String::new(),
        };
        let columns = kept_in(self.layout.columns.len());
        format!(
            "create temp trigger {} before {event} on {on} begin delete from {REPLACED} where layout = {number}; \
             insert into {REPLACED} (layout, {columns}) select {number}, {} from {on} as held \
             where ({in_its_way}){itself}; end;",
            self.quoted("_before"),
            self.layout.cells("held"),
        )
    }

    /// Keeps the noted rows that are gone, or whose key the new row took.
    fn gone(&self) -> String {
        let (on, number, columns) = (self.on(), self.number, kept_in(self.layout.columns.len()));
        let noted = |of: &str| {
            let each = self
                .layout
                .key
                .iter()
                .map(|at| format!("{of}.{} is noted.c{at}", quote_ident(&self.layout.columns[*at])));
            each.collect::<Vec<_>>().join(" and ")
        };
        format!(
            "insert into {CHANGES} (layout, op, {columns}) select layout, {DELETED}, {columns} from {REPLACED} as noted \
             where layout = {number} and (({}) or not exists (select 1 from {on} as held where {})); \
             delete from {REPLACED} where layout = {number}; ",
            noted("new"),
            noted("held"),
        )
    }

    fn by_key(&self, one: &str, other: &str) -> String {
        let same = |at: &usize| {
            let column = quote_ident(&self.layout.columns[*at]);
            format!("{one}.{column} is {other}.{column}")
        };
        self.layout.key.iter().map(same).collect::<Vec<_>>().join(" and ")
    }
}

const UNIQUE: &str = "select name from pragma_index_list(?1) where \"unique\" = 1";
const INDEXED: &str = "select cid, name from pragma_index_info(?1) order by seqno";

/// The columns whose values no two rows of the table share: its key's, and
/// each unique index's. One of an expression cannot be looked for by its
/// columns, and a write that may replace by it is refused.
fn unique_values(connection: &Connection, layout: &Layout) -> Result<Vec<Vec<String>>> {
    let table = layout.table.as_str();
    let mut unique = vec![layout.key.iter().map(|at| layout.columns[*at].clone()).collect::<Vec<_>>()];
    let indexes: Vec<String> = query_cached(connection, (UNIQUE, "a table's indexes"), [table], |row| row.get(0))?;
    for index in indexes {
        let columns: Vec<Option<String>> =
            query_cached(connection, (INDEXED, "an index's columns"), [&index], |row| row.get(1))?;
        let columns: Option<Vec<String>> = columns.into_iter().collect();
        let columns = columns.ok_or_else(|| {
            Error::invalid(format!(
                "table {table}: a statement that replaces rows by {index}, a unique index of an expression, is not \
                 seen whole: delete the row and insert the new one"
            ))
        })?;
        if !unique.contains(&columns) {
            unique.push(columns);
        }
    }
    Ok(unique)
}

const ANY_REPLACES: &str =
    "select sql from main.sqlite_schema where type in ('table', 'trigger') and sql like '%replace%'";

/// Whether a write may replace rows without a word of its own: a table's
/// `on conflict replace`, or a trigger's `insert or replace`.
pub(super) fn schema_replaces(connection: &Connection) -> Result<bool> {
    let texts: Vec<String> = query_cached(connection, (ANY_REPLACES, "the schema"), [], |row| row.get(0))?;
    Ok(texts.iter().any(|text| replaces(text)))
}

/// Whether `text` says `replace` other than as the function of that name.
///
/// ```text
/// insert or replace into t …         → yes
/// set title = replace(title, 'a', 'b') → no
/// ```
pub(crate) fn replaces(text: &str) -> bool {
    const WORD: &str = "replace";
    let lower = text.to_ascii_lowercase();
    lower.match_indices(WORD).any(|(at, _)| !lower[at + WORD.len()..].trim_start().starts_with('('))
}
