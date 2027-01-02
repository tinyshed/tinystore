//! A source's list against what a table holds, by cells: what every
//! language's mirror runs, the Rust handle's rows and the wire's alike. On the
//! writer, in one savepoint, it reads what the scope holds, compares by key in
//! memory, and writes only the difference:
//!
//! | The given row's key    | Held as                 | Written                                | Answered          |
//! |------------------------|-------------------------|----------------------------------------|-------------------|
//! | not held               |                         | an insert                              | added             |
//! | held                   | marked gone             | its differing columns, the mark nulled | added, and before |
//! | held                   | a compared column apart | its differing given columns            | changed           |
//! | held                   | the same                | nothing                                | same              |
//! | left out, or told gone | live                    | the mark set to now, or a delete       | gone              |
//! | left out, or told gone | marked gone             | nothing                                |                   |
//!
//! A row that is the same is not written at all, so no page of it is dirtied:
//! that is what a mirror saves against a delete of everything and an insert,
//! or an upsert of the whole list.
//!
//! A difference only asked about is the same comparison, read on a reader in
//! one snapshot and compared after it ended, and no plan of it is written.

use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::sync::Arc;

use rusqlite::Connection;

use super::affinity::{Affinity, Collation};
use super::plan::Plan;
use super::table::{self, Kept};
use crate::limits::{Limit, MIRROR_ROWS};
use crate::sql::mark::Unit;
use crate::sql::pieces::quote_one;
use crate::sql::rows::{Held, Rows};
use crate::sql::run::{self, Read, Wanted, Writer};
use crate::sql::statement::Sql;
use crate::sql::values::Value;
use crate::{Error, Memory, Result};

/// What a mirror opened with: its table, the columns that name a row at the
/// source, the column that marks what the source dropped and the unit it
/// marks in, and the columns whose change makes a row changed.
#[derive(Clone, Debug)]
pub(crate) struct Shape {
    pub(crate) table: String,
    pub(crate) key: Vec<String>,
    pub(crate) gone: Option<String>,
    pub(crate) unit: Unit,
    pub(crate) change_on: Option<Vec<String>>,
}

/// The source's rows as cells: their columns once, and a value a column.
#[derive(Clone, Debug, Default)]
pub(crate) struct Listed {
    pub(crate) columns: Vec<String>,
    pub(crate) rows: Vec<Vec<Value>>,
}

/// What a call compares the list with: the scope it replaces, or the rows
/// the list names alone and those to mark gone, each by its key's values in
/// the key's order.
#[derive(Clone, Debug)]
pub(crate) enum Mode {
    Replace { scope: Vec<(String, Value)>, guard: Guard },
    Upsert { gone: Vec<Vec<Value>> },
}

impl Mode {
    /// The keys it marks gone besides what its list says.
    fn gone(&self) -> &[Vec<Value>] {
        match self {
            Mode::Replace { .. } => &[],
            Mode::Upsert { gone } => gone,
        }
    }
}

/// What holds a replace back from writing.
#[derive(Clone, Debug, Default)]
pub(crate) struct Guard {
    /// The fraction of the scope's live rows that must stay live: a list that
    /// leaves fewer is suspect, and its difference answered unwritten.
    pub(crate) min_kept: Option<f64>,
    /// The tag of the one difference it may write; another is a conflict.
    pub(crate) if_same: Option<String>,
}

/// What a call found, each row by `columns`: the list's columns, or the
/// table's when the list names none. A changed row is held as it was, and
/// given as it is now; `returned` is the last of `added` as they were held
/// while marked gone, in their order. `tag` digests the difference.
#[derive(Debug, Default)]
pub(crate) struct Found {
    pub(crate) columns: Vec<String>,
    pub(crate) added: Vec<Vec<Value>>,
    pub(crate) returned: Vec<Vec<Value>>,
    pub(crate) changed: Vec<(Vec<Value>, Vec<Value>)>,
    pub(crate) gone: Vec<Vec<Value>>,
    pub(crate) same: u64,
    pub(crate) suspect: bool,
    pub(crate) tag: String,
}

impl Found {
    /// The bytes of the rows it answers with, each value's and row's with
    /// the five bytes at most that MessagePack puts before one.
    pub(crate) fn bytes(&self) -> usize {
        self.rows().map(|row| row_bytes(row)).sum()
    }

    /// Every row it answers with, the returned and the changed ones before and
    /// after.
    pub(crate) fn rows(&self) -> impl Iterator<Item = &Vec<Value>> {
        let changed = self.changed.iter().flat_map(|(before, after)| [before, after]);
        self.added.iter().chain(&self.returned).chain(&self.gone).chain(changed)
    }
}

/// A row's bytes in an answer, with the five at most that MessagePack puts
/// before it and before each value.
pub(crate) fn row_bytes(row: &[Value]) -> usize {
    5 + row.iter().map(|value| value.size() + 5).sum::<usize>()
}

/// What a call's answer must fit before it writes anything, over the wire:
/// one message, or, for a run's commit, which answers in parts, each row one.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(feature = "wire"), expect(dead_code, reason = "only the wire answers within its messages"))]
pub(crate) enum Fits {
    Whole(Limit),
    Parts(Limit),
}

/// What a call runs with besides its list: the store's time in the unit of
/// the mirror's mark, the store's memory its read holds, and what its answer
/// must fit, past which it writes nothing.
pub(crate) struct Running<'a> {
    pub(crate) now: i64,
    pub(crate) memory: &'a Arc<Memory>,
    pub(crate) answer: Option<Fits>,
}

/// Compares the list with what the table holds and writes the difference on
/// `writer`, inside a savepoint, so that one that fails leaves nothing. A
/// suspect answer, or one past its bound, writes nothing either.
pub(crate) fn mirror_on(
    writer: &Writer<'_>,
    shape: &Shape,
    (given, mode): (&Given, &Mode),
    running: &Running<'_>,
) -> Result<Found> {
    let compared = Compared::read(Source::Writer(writer), shape, (given, mode), running.memory)?;
    let (plan, found) = compared.found(shape, mode, running.answer)?;
    if !found.suspect {
        plan.write(writer, shape, &compared, running.now)?;
    }
    Ok(found)
}

/// Where a call reads what the table holds: on the writer its write or its
/// transaction has, or on a reader, for a difference only asked about.
#[derive(Clone, Copy)]
pub(crate) enum Source<'a> {
    Writer(&'a Writer<'a>),
    Reader(&'a Connection),
}

impl Source<'_> {
    fn rows(&self, statement: &Sql, wanted: Wanted, held: Held) -> Result<Rows> {
        let connection = match self {
            Source::Writer(writer) => return run::write(writer, statement, wanted, held),
            Source::Reader(connection) => connection,
        };
        match run::read(connection, statement, wanted, held)? {
            Read::Rows(rows) => Ok(rows),
            Read::Writes => Err(Error::internal("a mirror's select that writes")),
        }
    }
}

impl Deref for Source<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        match self {
            Source::Writer(writer) => writer,
            Source::Reader(connection) => connection,
        }
    }
}

/// The list as the table keeps it beside what the table holds, both read on
/// one connection, which comparing them needs no more.
pub(crate) struct Compared<'g> {
    pub(super) given: AsKept<'g>,
    pub(super) held: HeldRows,
}

impl<'g> Compared<'g> {
    pub(crate) fn read(
        source: Source<'_>,
        shape: &Shape,
        (given, mode): (&'g Given, &Mode),
        memory: &Arc<Memory>,
    ) -> Result<Compared<'g>> {
        let kept = table::check(&source, shape)?;
        let given = AsKept::of(&source, shape, (given, mode), &kept)?;
        let held = held_rows(source, shape, &given, (mode, memory))?;
        Ok(Compared { given, held })
    }

    /// What a write would do, and what it answers, refused when it is not
    /// the difference the mode's guard expects or does not fit `answer`.
    pub(crate) fn found(&self, shape: &Shape, mode: &Mode, answer: Option<Fits>) -> Result<(Plan, Found)> {
        let plan = Plan::of(shape, self)?;
        let found = plan.found(self, mode)?;
        if let Some(answer) = answer {
            refuse_past(&found, answer)?;
        }
        Ok((plan, found))
    }
}

/// Refuses an answer that does not fit what it must: past one message, or,
/// in parts, with a row past one.
fn refuse_past(found: &Found, answer: Fits) -> Result<()> {
    let (wanted, bound) = match answer {
        Fits::Whole(bound) => (found.bytes(), bound),
        Fits::Parts(bound) => (found.rows().map(|row| row_bytes(row)).max().unwrap_or(0), bound),
    };
    if wanted as u64 <= bound.bound {
        return Ok(());
    }
    let why = match answer {
        Fits::Whole(_) => {
            format!("its answer of {wanted} bytes passes one message's {}: mirror a scope at a time", bound.bound)
        }
        Fits::Parts(_) => format!("a row of {wanted} bytes in its answer passes one message's {}", bound.bound),
    };
    Err(bound.refuse(wanted as u64, why))
}

/// A key's value as a map holds it: an integer and a real of one number are
/// one key, as SQLite's `is` says, and so are two texts its collation calls
/// one.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(super) enum Part {
    Null,
    Integer(i64),
    Real(u64),
    Text(String),
    Blob(Vec<u8>),
}

/// 2^63, the first real past every `i64`.
const PAST_I64: f64 = 9_223_372_036_854_775_808.0;

/// The integer a real is the number of, if it is one's.
pub(super) fn whole(x: f64) -> Option<i64> {
    #[expect(clippy::cast_possible_truncation, reason = "a whole real within i64, which the cast keeps")]
    (x.fract() == 0.0 && (-PAST_I64..PAST_I64).contains(&x)).then_some(x as i64)
}

fn part_of(value: &Value, collation: Collation) -> Part {
    match value {
        Value::Null => Part::Null,
        Value::Integer(n) => Part::Integer(*n),
        Value::Real(x) => whole(*x).map_or(Part::Real(x.to_bits()), Part::Integer),
        Value::Text(text) => Part::Text(collation.folded(text)),
        Value::Blob(bytes) => Part::Blob(bytes.clone()),
    }
}

/// Whether two values are one as SQLite's `is` compares them, with no
/// column's affinity between, which a given value had applied before: an
/// integer and a real by their numbers, a text and a blob by their bytes,
/// each only with its own kind.
///
/// ```text
/// 4 and 4.0      → the same        '4' and 4      → not
/// 0.0 and -0.0   → the same        'a' and x'61'  → not
/// ```
pub(crate) fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Integer(n), Value::Real(_)) | (Value::Real(_), Value::Integer(n)) => {
            let real = if matches!(a, Value::Real(_)) { a } else { b };
            part_of(real, Collation::Binary) == Part::Integer(*n)
        }
        (Value::Real(x), Value::Real(y)) => x == y,
        _ => a == b,
    }
}

/// The list as checked before the call takes the writer: where its key's and
/// compared columns lie among its columns, and each row by its key.
#[derive(Debug)]
pub(crate) struct Given {
    pub(super) listed: Listed,
    pub(super) key: Vec<usize>,
    pub(super) compared: Vec<usize>,
    /// The list's columns a write may set: all but the key's.
    pub(super) settable: Vec<usize>,
}

/// The list without the column that marks what is gone, which a row type that
/// reads the mark back carries: null in every row, it says nothing, and goes.
/// A row that gives a mark is refused, since the mark is the mirror's to set.
fn without_gone(shape: &Shape, mut listed: Listed) -> Result<Listed> {
    let Some(gone) = shape.gone.as_deref() else { return Ok(listed) };
    let Some(at) = listed.columns.iter().position(|name| name == gone) else { return Ok(listed) };
    if let Some(row) = listed.rows.iter().position(|row| row.get(at).is_some_and(|value| *value != Value::Null)) {
        let why =
            format!("row {}: it marks {gone:?}, the column that marks what is gone, which is the mirror's", row + 1);
        return Err(Error::invalid(why));
    }
    listed.columns.remove(at);
    for row in listed.rows.iter_mut().filter(|row| row.len() > at) {
        row.remove(at);
    }
    Ok(listed)
}

impl Given {
    /// The list, refused when it passes the bound, misses a column the
    /// mirror names, holds a ragged row, a key twice or a key with a null
    /// in it, or a row outside the scope; and so are the keys to mark gone.
    pub(crate) fn checked(shape: &Shape, listed: Listed, mode: &Mode) -> Result<Given> {
        refuse_misnamed(shape, mode.gone())?;
        let rows = (listed.rows.len() + mode.gone().len()) as u64;
        if rows > MIRROR_ROWS.bound {
            let why = format!("a list of {rows} rows, past {}: mirror a scope at a time", MIRROR_ROWS.bound);
            return Err(MIRROR_ROWS.refuse(rows, why));
        }
        let listed = without_gone(shape, listed)?;
        let at = |column: &str| listed.columns.iter().position(|name| name == column);
        if listed.rows.is_empty() {
            return Ok(Given { listed, key: Vec::new(), compared: Vec::new(), settable: Vec::new() });
        }
        let carried = |column: &str, what: &str| {
            at(column).ok_or_else(|| Error::invalid(format!("its rows carry no {what} column {column:?}")))
        };
        let key: Vec<usize> = shape.key.iter().map(|column| carried(column, "key")).collect::<Result<_>>()?;
        let settable: Vec<usize> = (0..listed.columns.len()).filter(|index| !key.contains(index)).collect();
        let compared = match &shape.change_on {
            Some(columns) => columns.iter().map(|column| carried(column, "compared")).collect::<Result<_>>()?,
            None => settable.clone(),
        };
        let scope: Vec<(usize, &Value)> = match mode {
            Mode::Replace { scope, .. } => {
                scope.iter().map(|(column, value)| Ok((carried(column, "scope")?, value))).collect::<Result<_>>()?
            }
            Mode::Upsert { .. } => Vec::new(),
        };
        let given = Given { listed, key, compared, settable };
        given.refuse_misfits(shape, &scope)?;
        Ok(given)
    }

    /// Refuses a ragged row, a key with a null in it, a key given twice and
    /// a row outside the scope. A null names no row: a unique index holds
    /// any number of rows whose key has one, and `is null` finds them all.
    fn refuse_misfits(&self, shape: &Shape, scope: &[(usize, &Value)]) -> Result<()> {
        let width = self.listed.columns.len();
        let mut keys = HashSet::with_capacity(self.listed.rows.len());
        for (at, row) in self.listed.rows.iter().enumerate() {
            if row.len() != width {
                return Err(Error::invalid(format!("row {}: {} values for {width} columns", at + 1, row.len())));
            }
            if let Some((column, value)) = scope.iter().find(|(column, value)| !same(&row[*column], value)) {
                let named = &self.listed.columns[*column];
                let (row, held, scoped) = (self.shown(&shape.key, row), shown(&row[*column]), shown(value));
                return Err(Error::invalid(format!("{row}: {named} {held}, outside the scope's {named} {scoped}")));
            }
            if let Some((name, _)) = shape.key.iter().zip(&self.key).find(|(_, at)| row[**at] == Value::Null) {
                return Err(Error::invalid(format!("{}: its key's {name} is null", self.shown(&shape.key, row))));
            }
            let key: Vec<Part> = self.key.iter().map(|at| part_of(&row[*at], Collation::Binary)).collect();
            if !keys.insert(key) {
                return Err(Error::invalid(format!("{}: given twice", self.shown(&shape.key, row))));
            }
        }
        Ok(())
    }

    /// The list as checked, the mark's column left out.
    pub(crate) fn into_listed(self) -> Listed {
        self.listed
    }

    /// What the list, and the keys the mode marks gone, add to a shared commit.
    pub(crate) fn weight(&self, mode: &Mode) -> usize {
        self.listed.rows.iter().chain(mode.gone()).flatten().map(Value::size).sum()
    }

    /// A row as an error names it, by its key.
    fn shown(&self, key: &[String], row: &[Value]) -> String {
        shown_by(key, self.key.iter().map(|at| &row[*at]))
    }
}

/// Refuses a key to mark gone that is not a value a column of the key, or
/// that holds a null, which names no row.
fn refuse_misnamed(shape: &Shape, gone: &[Vec<Value>]) -> Result<()> {
    for (at, key) in gone.iter().enumerate() {
        if key.len() != shape.key.len() {
            let (values, columns) = (key.len(), shape.key.join(", "));
            return Err(Error::invalid(format!("gone key {}: {values} values for the key ({columns})", at + 1)));
        }
        if let Some((name, _)) = shape.key.iter().zip(key).find(|(_, value)| **value == Value::Null) {
            return Err(Error::invalid(format!("gone {}: its key's {name} is null", shown_by(&shape.key, key))));
        }
    }
    Ok(())
}

/// A row by its key's columns and their values: `row (course_id 1, id "a7")`.
fn shown_by<'v>(key: &[String], values: impl IntoIterator<Item = &'v Value>) -> String {
    let parts: Vec<String> = key.iter().zip(values).map(|(name, value)| format!("{name} {}", shown(value))).collect();
    format!("row ({})", parts.join(", "))
}

/// A value as an error shows it.
fn shown(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Integer(n) => n.to_string(),
        Value::Real(x) => x.to_string(),
        Value::Text(text) => format!("{text:?}"),
        Value::Blob(bytes) => format!("a blob of {} bytes", bytes.len()),
    }
}

/// The list's values as the table keeps them: a value its column converts as
/// it stores it, a `4` given to a text column, converted, the rest as given;
/// and how the key's columns compare their text.
pub(super) struct AsKept<'g> {
    pub(super) given: &'g Given,
    converted: HashMap<(usize, usize), Value>,
    /// The keys to mark gone besides, each once and no row's of the list.
    gone: Vec<Vec<Value>>,
    pub(super) collations: Vec<Collation>,
}

impl<'g> AsKept<'g> {
    fn of(
        connection: &Connection,
        shape: &Shape,
        (given, mode): (&'g Given, &Mode),
        kept: &Kept,
    ) -> Result<AsKept<'g>> {
        let affinities: Vec<Affinity> = given.listed.columns.iter().map(|column| kept.affinity(column)).collect();
        let mut converted = HashMap::new();
        for (at, row) in given.listed.rows.iter().enumerate() {
            for (column, (value, affinity)) in row.iter().zip(&affinities).enumerate() {
                if let Some(value) = affinity.kept(connection, value)? {
                    converted.insert((at, column), value);
                }
            }
        }
        let listed = AsKept { given, converted, gone: Vec::new(), collations: kept.collations.clone() };
        let gone = listed.keys_gone(connection, shape, (mode.gone(), kept))?;
        Ok(AsKept { gone, ..listed })
    }

    /// The keys to mark gone as the table keeps them, one the source named
    /// twice once. A key of a row the list gives too is refused: the source
    /// cannot have both.
    fn keys_gone(
        &self,
        connection: &Connection,
        shape: &Shape,
        (gone, kept): (&[Vec<Value>], &Kept),
    ) -> Result<Vec<Vec<Value>>> {
        if gone.is_empty() {
            return Ok(Vec::new());
        }
        let affinities: Vec<Affinity> = shape.key.iter().map(|column| kept.affinity(column)).collect();
        let listed: HashSet<Vec<Part>> = (0..self.rows().len()).map(|row| self.key_of(row)).collect();
        let (mut once, mut keys) = (HashSet::with_capacity(gone.len()), Vec::with_capacity(gone.len()));
        for key in gone {
            let as_kept = key
                .iter()
                .zip(&affinities)
                .map(|(value, affinity)| Ok(affinity.kept(connection, value)?.unwrap_or_else(|| value.clone())));
            let as_kept = as_kept.collect::<Result<Vec<Value>>>()?;
            let parts: Vec<Part> =
                as_kept.iter().zip(&self.collations).map(|(value, collation)| part_of(value, *collation)).collect();
            if listed.contains(&parts) {
                let row = shown_by(&shape.key, key);
                return Err(Error::invalid(format!("{row}: given among the rows, and among the gone")));
            }
            if once.insert(parts) {
                keys.push(as_kept);
            }
        }
        Ok(keys)
    }

    pub(super) fn rows(&self) -> &'g [Vec<Value>] {
        &self.given.listed.rows
    }

    /// A given row's value as its column keeps it.
    pub(super) fn value(&self, row: usize, column: usize) -> &Value {
        self.converted.get(&(row, column)).unwrap_or(&self.given.listed.rows[row][column])
    }

    pub(super) fn key_of(&self, row: usize) -> Vec<Part> {
        let parts = self.given.key.iter().zip(&self.collations);
        parts.map(|(column, collation)| part_of(self.value(row, *column), *collation)).collect()
    }

    /// Refuses a key the table holds as one another row of the list gave,
    /// `"4"` beside `4` for a text key, which its insert would refuse.
    pub(super) fn refuse_twice(
        &self,
        shape: &Shape,
        keys: &mut HashSet<Vec<Part>>,
        (key, row): (Vec<Part>, &[Value]),
    ) -> Result<()> {
        if keys.insert(key) { Ok(()) } else { Err(self.twice(shape, row)) }
    }

    pub(super) fn twice(&self, shape: &Shape, row: &[Value]) -> Error {
        Error::invalid(format!("{}: given twice, as the table compares its key", self.given.shown(&shape.key, row)))
    }
}

/// The rows the table holds that the list is compared with, by the table's
/// columns, and where the list's columns, the key's and the mark lie among
/// them.
pub(super) struct HeldRows {
    pub(super) columns: Vec<String>,
    pub(super) rows: Vec<Vec<Value>>,
    /// Where each of the list's columns lies among the table's.
    pub(super) given: Vec<usize>,
    pub(super) key: Vec<usize>,
    gone: Option<usize>,
    /// The store's memory the rows hold, given back when the call ends.
    _held: Held,
}

fn held_rows(
    source: Source<'_>,
    shape: &Shape,
    given: &AsKept<'_>,
    (mode, memory): (&Mode, &Arc<Memory>),
) -> Result<HeldRows> {
    let rows = match mode {
        Mode::Replace { scope, .. } => {
            let rows = source.rows(&scope_select(shape, scope)?, Wanted::All, Held::of(memory))?;
            if rows.len() as u64 > MIRROR_ROWS.bound {
                let why = format!("its scope holds more than {} rows: mirror a narrower scope", MIRROR_ROWS.bound);
                return Err(MIRROR_ROWS.refuse(rows.len() as u64, why));
            }
            rows.into_parts()
        }
        Mode::Upsert { .. } => keyed_rows(source, shape, given, memory)?,
    };
    HeldRows::of(rows, shape, given.given)
}

impl HeldRows {
    fn of(
        (columns, values, held): (Arc<[String]>, Vec<Value>, Held),
        shape: &Shape,
        given: &Given,
    ) -> Result<HeldRows> {
        let at = |column: &str| {
            let found = columns.iter().position(|name| name == column);
            found.ok_or_else(|| Error::invalid(format!("its table has no column {column:?}")))
        };
        let given_at = given.listed.columns.iter().map(|column| at(column)).collect::<Result<_>>()?;
        let key = shape.key.iter().map(|column| at(column)).collect::<Result<_>>()?;
        let gone = shape.gone.as_deref().map(at).transpose()?;
        let rows = values.chunks(columns.len().max(1)).map(<[Value]>::to_vec).collect();
        Ok(HeldRows { columns: columns.to_vec(), rows, given: given_at, key, gone, _held: held })
    }

    pub(super) fn key_of(&self, row: &[Value], collations: &[Collation]) -> Vec<Part> {
        self.key.iter().zip(collations).map(|(at, collation)| part_of(&row[*at], *collation)).collect()
    }

    pub(super) fn is_marked(&self, row: &[Value]) -> bool {
        self.gone.is_some_and(|at| row[at] != Value::Null)
    }

    /// A held row by the answer's columns: the list's, or the table's when
    /// the list names none.
    pub(super) fn answered(&self, kept_at: usize) -> Vec<Value> {
        if self.given.is_empty() {
            return self.rows[kept_at].clone();
        }
        (0..self.given.len()).map(|column| self.answer(kept_at, column).clone()).collect()
    }

    /// A held row's value in the answer's column `column`.
    pub(super) fn answer(&self, kept_at: usize, column: usize) -> &Value {
        &self.rows[kept_at][self.given.get(column).copied().unwrap_or(column)]
    }
}

/// `select * from <table> where <scope>`, by the key's order, one row past
/// the bound at most.
fn scope_select(shape: &Shape, scope: &[(String, Value)]) -> Result<Sql> {
    let table = quoted(&shape.table)?;
    let wheres = scope.iter().map(|(column, _)| Ok(format!("{} is ?", quoted(column)?))).collect::<Result<Vec<_>>>()?;
    let order = shape.key.iter().map(|column| quoted(column)).collect::<Result<Vec<_>>>()?;
    let condition = if wheres.is_empty() { String::new() } else { format!(" where {}", wheres.join(" and ")) };
    let most = MIRROR_ROWS.bound + 1;
    let text = format!("select * from {table}{condition} order by {} limit {most}", order.join(", "));
    Ok(Sql::piece(text, scope.iter().map(|(_, value)| value.clone()).collect(), false))
}

/// The held row of each key the list names, or that is to be marked gone, a
/// statement a key, within the store's memory and one call's bound together.
fn keyed_rows(
    source: Source<'_>,
    shape: &Shape,
    given: &AsKept<'_>,
    memory: &Arc<Memory>,
) -> Result<(Arc<[String]>, Vec<Value>, Held)> {
    let table = quoted(&shape.table)?;
    let text = format!("select * from {table} where {}", by_key(shape)?);
    let mut held = Held::of(memory);
    // the table's columns, from a read of no row
    let none = Sql::piece(format!("select * from {table} limit 0"), Vec::new(), false);
    let (columns, mut values, _) = source.rows(&none, Wanted::All, Held::default())?.into_parts();
    let mut bytes = 0;
    let listed = given.rows().iter().map(|row| given.given.key.iter().map(|at| row[*at].clone()).collect());
    for key in listed.chain(given.gone.iter().cloned()) {
        let rows = source.rows(&Sql::piece(text.clone(), key, false), Wanted::One, Held::default())?;
        let found = rows.into_parts().1;
        bytes += found.iter().map(Value::size).sum::<usize>();
        values.extend(found);
        held.reach(bytes as u64)?;
    }
    Ok((columns, values, held))
}

/// `k1 is ? and k2 is ?`: a row by its key.
pub(super) fn by_key(shape: &Shape) -> Result<String> {
    let parts = shape.key.iter().map(|column| Ok(format!("{} is ?", quoted(column)?)));
    Ok(parts.collect::<Result<Vec<_>>>()?.join(" and "))
}

/// The table's name or one of its columns', quoted as the table names it: a
/// dot in it is its own, as `pragma_table_info` found it.
pub(super) fn quoted(name: &str) -> Result<String> {
    quote_one(name).map_err(Error::invalid)
}
