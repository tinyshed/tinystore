//! What a transaction changed, row by row and cell by cell, in any table of
//! the program's and by any statement: by hand, in a batch, a mirror's, a
//! trigger's and a foreign key's cascade.
//!
//! ```text
//! facts say which tables a statement writes ─► triggers on those, made just before it runs
//! the statement runs ─► each row it changes copied, old and new ─► steps, in the order they happened
//! steps ─► one change a row ─► a table's history, an undo, a preview
//! ```
//!
//! The copies lie in a temporary table of the writer's, so that memory holds
//! none of a large transaction and a call that rolls back takes its rows with
//! it. The triggers are temporary too, and gone before the commit: one left
//! in the file would copy every other program's writes, and stop a migration
//! that drops a column. A transaction that asked for none of this pays a look
//! at whether anybody did.
//!
//! A table's triggers fire for its rows alone: what a virtual table keeps,
//! FTS5's among them, is not seen, nor is a change of the schema.

mod cell;
mod judged;
mod layout;
mod net;
mod preview;
mod replay;
mod saved;
mod ties;
mod undo;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use rusqlite::Connection;

pub(crate) use cell::{Cell, Row};
use layout::{AFTER, BEFORE, CHANGES, DELETED, Event, INSERTED, REPLACED, Trigger, kept_in, schema_replaces};
pub(crate) use layout::{Layout, replaces};
pub(crate) use net::{Net, key_cells, nets_of};
pub use preview::{Preview, RowChange, RowOp, RowValues};
pub use undo::{Skipped, Undone};

use saved::{Saving, Tables};

use super::facts::{Facts, is_an_engines};
use super::history::Keeping;
use super::rows::Held;
use crate::clock::unix_millis;
use crate::sqlite::{Left, Settle, Tx, sql_error};
use crate::sync::lock;
use crate::{Clock, Error, Memory, Result};

/// The rows a large statement's history reads back at once.
const PIECE: u64 = 1 << 20;

/// Who is asked what a database's transactions change, and the capture of the
/// one under way: a file has one writer.
pub(crate) struct Changes {
    clock: Arc<dyn Clock>,
    /// The store's memory, which the rows read back hold while they are read.
    memory: Arc<Memory>,
    /// Whether anybody asks: what a transaction nobody asks about looks at.
    asked: AtomicBool,
    /// Whether the transaction under way made a trigger.
    armed: AtomicBool,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The histories this process's handles keep, by their table in lower case.
    histories: BTreeMap<String, Keeping>,
    /// The version columns its handles declared, by their table in lower case.
    versions: BTreeMap<String, BTreeSet<String>>,
    under_way: UnderWay,
}

/// The capture of one transaction.
#[derive(Default)]
struct UnderWay {
    /// Every layout a row was copied by, by its number: a table whose columns
    /// changed on the way has two.
    layouts: Vec<Arc<Layout>>,
    /// The number each table, in lower case, is copied by now, none for one without rows a
    /// trigger sees.
    current: BTreeMap<String, Option<usize>>,
    /// Whether the schema itself may replace rows, once that was asked.
    schema_replaces: Option<bool>,
    /// Whether every row is kept to the transaction's end, for its undo or its
    /// preview.
    records: bool,
    saving: Option<Saving>,
}

/// The tables of this process whose writes must leave a trace, and how: what
/// [`Changes::before`] found a statement to write.
pub(crate) struct Watched {
    /// The last row copied before the statement ran.
    after: i64,
    facts: Arc<Facts>,
}

/// A row copied as a statement changed it: before, after, or both.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Step {
    pub(crate) layout: usize,
    pub(crate) old: Option<Row>,
    pub(crate) new: Option<Row>,
}

impl Step {
    /// What it holds of memory.
    fn size(&self) -> usize {
        let cells = self.old.iter().chain(&self.new).flatten();
        size_of::<Step>() + cells.map(|cell| cell.as_ref().map_or(size_of::<Cell>(), Cell::size)).sum::<usize>()
    }
}

impl Changes {
    pub(crate) fn new(clock: Arc<dyn Clock>, memory: Arc<Memory>) -> Changes {
        Changes { clock, memory, asked: AtomicBool::new(false), armed: AtomicBool::new(false), state: Mutex::default() }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Keeps the history `keeping` names of every write of its table from now
    /// on, whoever writes it; the last asked for stands.
    pub(crate) fn keep_history(&self, keeping: Keeping) {
        let table = keeping.table.to_ascii_lowercase();
        let mut state = self.state();
        state.versions.entry(table.clone()).or_default().insert(keeping.version.clone());
        state.histories.insert(table, keeping);
        self.asked.store(true, Ordering::SeqCst);
    }

    /// Keeps the history an edit of a handle names, where its table has none
    /// yet: a client of an earlier release says it with its edits alone.
    pub(crate) fn learn_history(&self, keeping: &Keeping) {
        let known = self.state().histories.get(&keeping.table.to_ascii_lowercase()).map(|kept| kept.history.clone());
        if known.as_ref() != Some(&keeping.history) {
            self.keep_history(keeping.clone());
        }
    }

    /// Notes that a handle counts the versions of `table`'s rows in `column`,
    /// which an undo raises rather than takes back.
    pub(crate) fn count_versions(&self, table: &str, column: &str) {
        self.state().versions.entry(table.to_ascii_lowercase()).or_default().insert(column.to_owned());
    }

    /// The history kept of `table`, at the store's time now.
    pub(crate) fn history_of(&self, table: &str) -> Option<Keeping> {
        let kept = self.state().histories.get(&table.to_ascii_lowercase()).cloned();
        kept.map(|keeping| Keeping { now: unix_millis(self.clock.now()), ..keeping })
    }

    /// Whether anybody asks what a write changes.
    pub(crate) fn asked(&self) -> bool {
        self.asked.load(Ordering::Relaxed)
    }

    /// Keeps every row the transaction changes from here on, to its end.
    pub(crate) fn record(&self, connection: &Connection) -> Result<()> {
        let mut state = self.state();
        make_tables(connection, 0)?;
        state.under_way.records = true;
        self.armed.store(true, Ordering::SeqCst);
        self.asked.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Whether the transaction under way keeps every row to its end.
    pub(crate) fn records(&self) -> bool {
        self.state().under_way.records
    }

    /// Has the rows copied that a statement of `facts` and `text` changes, in
    /// each table somebody asks about; none when nobody does. A statement that
    /// changes the schema runs without a trigger in its way.
    pub(crate) fn before(
        &self,
        connection: &Connection,
        text: &str,
        facts: Option<Arc<Facts>>,
    ) -> Result<Option<Watched>> {
        // a text that does not compile says so as it runs
        let Some(facts) = facts else { return Ok(None) };
        if !facts.schema.is_empty() {
            self.disarm(connection)?;
            return Ok(None);
        }
        let (mut watches, replacing) = (false, replaces(text));
        for (table, written) in facts.writes.iter().filter(|(table, _)| !is_an_engines(table)) {
            let mut state = self.state();
            if !state.under_way.records && !state.histories.contains_key(&table.to_ascii_lowercase()) {
                continue;
            }
            let events = [
                (Event::Insert, written.inserts),
                (Event::Update, !written.updates.is_empty()),
                (Event::Delete, written.deletes),
            ];
            let events = events.into_iter().filter(|(_, writes)| *writes).map(|(event, _)| event);
            self.armed.store(true, Ordering::SeqCst);
            watches |= state.under_way.arm(connection, table, (events, replacing))?;
        }
        if !watches {
            return Ok(None);
        }
        Ok(Some(Watched { after: self.last_step(connection)?, facts }))
    }

    /// Copies the rows `table` loses from here on in this transaction.
    pub(crate) fn watch_deletes(&self, connection: &Connection, table: &str) -> Result<()> {
        let mut state = self.state();
        self.armed.store(true, Ordering::SeqCst);
        state.under_way.arm(connection, table, (std::iter::once(Event::Delete), false)).map(drop)
    }

    /// The place of the last row copied so far.
    pub(crate) fn last_step(&self, connection: &Connection) -> Result<i64> {
        let text = format!("select coalesce(max(seq), 0) from temp.{CHANGES}");
        let last = connection.prepare_cached(&text).and_then(|mut last| last.query_row([], |row| row.get(0)));
        last.map_err(|error| sql_error("read the rows a transaction changed", error))
    }

    /// The steps copied past `after`, each given to `take` in its order with
    /// its place, until one breaks.
    fn each_step(
        &self,
        connection: &Connection,
        after: i64,
        mut take: impl FnMut(i64, Step) -> Result<ControlFlow<()>>,
    ) -> Result<()> {
        let layouts = self.layouts();
        let width = layouts.iter().map(|layout| layout.columns.len()).max().unwrap_or(0);
        if width == 0 {
            return Ok(());
        }
        let failed = |error| sql_error("read the rows a transaction changed", error);
        let text =
            format!("select seq, layout, op, {} from temp.{CHANGES} where seq > ?1 order by seq", kept_in(width));
        let mut select = connection.prepare(&text).map_err(failed)?;
        let mut rows = select.query([after]).map_err(failed)?;
        let mut before = None;
        while let Some(row) = rows.next().map_err(failed)? {
            let (seq, layout, op) = placed(row).map_err(failed)?;
            let width = layouts.get(layout).ok_or_else(|| Error::internal("a row copied by no layout"))?.columns.len();
            let cells = (0..width).map(|at| row.get_ref(at + 3).map(|value| Some(Cell::of(value))));
            let cells = cells.collect::<rusqlite::Result<Row>>().map_err(failed)?;
            let step = match op {
                BEFORE => {
                    before = Some(cells);
                    continue;
                }
                INSERTED => Step { layout, old: None, new: Some(cells) },
                AFTER => Step { layout, old: before.take(), new: Some(cells) },
                DELETED => Step { layout, old: Some(cells), new: None },
                _ => return Err(Error::internal("a row copied as nothing known")),
            };
            if take(seq, step)?.is_break() {
                break;
            }
        }
        Ok(())
    }

    /// Every step copied since the transaction began to be recorded, and the
    /// store's memory they hold.
    fn steps(&self, connection: &Connection) -> Result<(Vec<Step>, Held)> {
        let (mut steps, mut held, mut bytes) = (Vec::new(), Held::of(&self.memory), 0);
        self.each_step(connection, 0, |_, step| {
            bytes += step.size() as u64;
            steps.push(step);
            held.reach(bytes).map(ControlFlow::Continue)
        })?;
        Ok((steps, held))
    }

    fn saving(&self) -> Option<Saving> {
        self.state().under_way.saving.clone()
    }

    fn save_as(&self, saving: Saving) {
        self.state().under_way.saving = Some(saving);
    }

    /// How the rows copied so far lie, and what this process's handles count
    /// their tables by.
    fn tables(&self) -> Tables {
        let state = self.state();
        let authors = state.histories.iter().filter_map(|(table, kept)| Some((table.clone(), kept.by.clone()?)));
        Tables {
            layouts: state.under_way.layouts.iter().map(|layout| (**layout).clone()).collect(),
            versions: state.versions.clone(),
            authors: authors.collect(),
        }
    }

    /// The layouts rows were copied by, each at its number.
    pub(crate) fn layouts(&self) -> Vec<Arc<Layout>> {
        self.state().under_way.layouts.clone()
    }

    /// Gives `take` what the rows copied for the statement `watched` is of
    /// became, one change a row, a piece of them at a time, so that memory
    /// holds a piece of a large statement and the keys of its rows. A row
    /// that a trigger changed again in a later piece comes once, as it was
    /// before the statement.
    pub(crate) fn each_piece(
        &self,
        connection: &Connection,
        watched: &Watched,
        mut take: impl FnMut(&[Net]) -> Result<()>,
    ) -> Result<()> {
        let (mut after, last) = (watched.after, self.last_step(connection)?);
        let (mut seen, mut keys, mut held) = (HashSet::new(), 0, Held::of(&self.memory));
        while after < last {
            let (mut steps, mut bytes) = (Vec::new(), 0);
            self.each_step(connection, after, |seq, step| {
                // the row that took another's key goes with the one it replaced
                let full = bytes >= PIECE && step.old.is_some();
                if seq > last || full {
                    return Ok(ControlFlow::Break(()));
                }
                (after, bytes) = (seq, bytes + step.size() as u64);
                steps.push(step);
                held.reach(keys + bytes).map(ControlFlow::Continue)
            })?;
            if steps.is_empty() {
                return Err(Error::internal("the rows a statement changed end before its last"));
            }
            let layouts = self.layouts();
            let (mut nets, _) = nets_of(&layouts, &steps);
            drop(steps);
            nets.retain(|net| {
                let named = net.named(&layouts[net.layout]);
                let size = named.1.len() as u64;
                let first = seen.insert(named);
                keys += if first { size } else { 0 };
                first || net.new.is_none()
            });
            take(&nets)?;
        }
        Ok(())
    }

    /// Forgets the rows copied past `after` of `table`, or of every table:
    /// what the store wrote for itself.
    pub(crate) fn forget(&self, connection: &Connection, after: i64, table: Option<&str>) -> Result<()> {
        let failed = |error| sql_error("forget the rows a statement changed", error);
        let Some(table) = table else {
            let text = format!("delete from temp.{CHANGES} where seq > ?1");
            return connection
                .prepare_cached(&text)
                .and_then(|mut delete| delete.execute([after]))
                .map(drop)
                .map_err(failed);
        };
        let number = self.state().under_way.current.get(&table.to_ascii_lowercase()).copied().flatten();
        let Some(number) = number else { return Ok(()) };
        let text = format!("delete from temp.{CHANGES} where seq > ?1 and layout = ?2");
        let delete = connection.prepare_cached(&text).and_then(|mut delete| delete.execute((after, number as i64)));
        delete.map(drop).map_err(failed)
    }

    /// Ends what was copied for the statement `watched` is of, unless the
    /// transaction keeps every row to its end.
    pub(crate) fn done_with(&self, connection: &Connection, watched: &Watched) -> Result<()> {
        if self.records() { Ok(()) } else { self.forget(connection, watched.after, None) }
    }

    /// Takes every trigger off: a change of the schema would find them in its
    /// way, and a commit leaves none.
    fn disarm(&self, connection: &Connection) -> Result<()> {
        if !self.armed.load(Ordering::SeqCst) {
            return Ok(());
        }
        self.state().under_way.forget_tables();
        drop_triggers(connection)
    }
}

impl Watched {
    /// The tables the statement writes.
    pub(crate) fn tables(&self) -> impl Iterator<Item = &str> {
        self.facts.writes.keys().map(String::as_str)
    }

    /// Whether the statement says what `column` of `table` holds in the rows
    /// it writes.
    pub(crate) fn sets(&self, table: &str, column: &str) -> bool {
        let of_the_table = self.facts.writes.iter().filter(|(written, _)| written.eq_ignore_ascii_case(table));
        let sets = |updates: &BTreeSet<String>| updates.iter().any(|set| set.eq_ignore_ascii_case(column));
        of_the_table.into_iter().any(|(_, written)| written.inserts || sets(&written.updates))
    }
}

impl UnderWay {
    /// Puts on `table` the triggers of `events` it lacks; says whether its
    /// rows are ones a trigger sees.
    fn arm(
        &mut self,
        connection: &Connection,
        table: &str,
        (events, replacing): (impl Iterator<Item = Event>, bool),
    ) -> Result<bool> {
        let Some(number) = self.numbered(connection, table)? else { return Ok(false) };
        let replacing = replacing || self.schema_replaces(connection)?;
        let layout = Arc::clone(&self.layouts[number]);
        for event in events {
            let of = |replaces| Trigger { layout: &layout, number, event, replaces };
            let (plain, looking) = (of(false), of(true));
            let replaces = replacing && event != Event::Delete;
            if is_made(connection, &looking.name())? || (!replaces && is_made(connection, &plain.name())?) {
                continue;
            }
            let run =
                |sql: &str| connection.execute_batch(sql).map_err(|error| sql_error("see what it changes", error));
            make_tables(connection, layout.columns.len())?;
            run(&format!("drop trigger if exists temp.\"{}\"", plain.name()))?;
            run(&of(replaces).sql(connection)?)?;
        }
        Ok(true)
    }

    /// The number of the layout `table` is copied by, one of its own when it
    /// has none yet.
    fn numbered(&mut self, connection: &Connection, table: &str) -> Result<Option<usize>> {
        if let Some(number) = self.current.get(&table.to_ascii_lowercase()) {
            return Ok(*number);
        }
        if self.current.is_empty() {
            // what a call that rolled back a change of the schema put back
            drop_triggers(connection)?;
        }
        let number = match Layout::of(connection, table)? {
            Some(layout) => {
                self.layouts.push(Arc::new(layout));
                Some(self.layouts.len() - 1)
            }
            None => None,
        };
        self.current.insert(table.to_ascii_lowercase(), number);
        Ok(number)
    }

    fn schema_replaces(&mut self, connection: &Connection) -> Result<bool> {
        if let Some(known) = self.schema_replaces {
            return Ok(known);
        }
        let replaces = schema_replaces(connection)?;
        self.schema_replaces = Some(replaces);
        Ok(replaces)
    }

    fn forget_tables(&mut self) {
        self.current.clear();
        self.schema_replaces = None;
    }
}

impl Settle for Changes {
    fn settle(&self, tx: &Tx<'_>, left: Left) -> Result<()> {
        if left == Left::Here || !self.armed.load(Ordering::SeqCst) {
            return Ok(());
        }
        if left == Left::All {
            drop_triggers(tx)?;
            self.forget(tx, 0, None)?;
        }
        // one before this that rolled back took its triggers with it, and left its state
        let mut state = self.state();
        state.under_way = UnderWay::default();
        self.asked.store(!state.histories.is_empty(), Ordering::SeqCst);
        self.armed.store(false, Ordering::SeqCst);
        Ok(())
    }
}

/// A copied row's place, its layout's number and what it was.
fn placed(row: &rusqlite::Row<'_>) -> rusqlite::Result<(i64, usize, i64)> {
    let layout: i64 = row.get(1)?;
    let layout = usize::try_from(layout).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(1, layout))?;
    Ok((row.get(0)?, layout, row.get(2)?))
}

const WIDTH: &str = "select count(*) from pragma_table_info(?1, 'temp')";

/// Makes the tables the triggers copy rows into, `width` cells wide at least.
/// Once made they stay on the writer, empty between transactions.
fn make_tables(connection: &Connection, width: usize) -> Result<()> {
    let failed = |error| sql_error("keep the rows a transaction changes", error);
    for (table, own) in [(CHANGES, "seq integer primary key, layout, op"), (REPLACED, "layout")] {
        let held: i64 = connection
            .prepare_cached(WIDTH)
            .and_then(|mut select| select.query_row([table.trim_matches('"')], |row| row.get(0)))
            .map_err(failed)?;
        if held == 0 {
            let cells = kept_in(width.max(1));
            connection.execute_batch(&format!("create temp table {table} ({own}, {cells})")).map_err(failed)?;
            continue;
        }
        for at in held as usize - own.split(',').count()..width {
            connection.execute_batch(&format!("alter table temp.{table} add column c{at}")).map_err(failed)?;
        }
    }
    Ok(())
}

const IS_MADE: &str = "select exists (select 1 from sqlite_temp_schema where type = 'trigger' and name = ?1)";
const MADE: &str = "select name from sqlite_temp_schema where type = 'trigger' and name glob '__tinystore_changed_*'";

/// Whether the trigger is there: a call that rolled back took those it made.
fn is_made(connection: &Connection, trigger: &str) -> Result<bool> {
    let asked = connection.prepare_cached(IS_MADE).and_then(|mut ask| ask.query_row([trigger], |row| row.get(0)));
    asked.map_err(|error| sql_error("look for a trigger of its changes", error))
}

fn drop_triggers(connection: &Connection) -> Result<()> {
    let made: Vec<String> =
        crate::sqlite::query_cached(connection, (MADE, "the triggers of its changes"), [], |row| row.get(0))?;
    let drop: String = made.iter().map(|name| format!("drop trigger temp.\"{name}\";")).collect();
    connection.execute_batch(&drop).map_err(|error| sql_error("stop seeing what it changes", error))
}

#[cfg(test)]
#[path = "changes_tests.rs"]
mod tests;
