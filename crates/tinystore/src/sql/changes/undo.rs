//! A transaction taken back: what it changed goes back where nobody changed
//! it since, column by column, in a transaction of its own, whose own undo
//! is the redo.
//!
//! ```text
//! judge    each row as it is now beside what the transaction left: what goes back, what others changed
//! replay   its steps backwards, each cell that goes back written as it was
//! again    without the rows a constraint keeps where they are, until every write fits
//! keep     a past version of each row of a table with a history, and the steps for a redo
//! ```

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use super::judged::{Judged, Verdict, judge};
use super::replay::Replay;
use super::{Changes, Layout, Net, Step, nets_of, saved};
use crate::clock::unix_millis;
use crate::sql::database::Database;
use crate::sql::history;
use crate::sql::live::RowKey;
use crate::sql::run::Writer;
use crate::sql::tx::Tx;
use crate::sql::values::Value;
use crate::sqlite::{Tx as SqlTx, defer_foreign_keys};
use crate::{Error, ErrorKind, Memory, Result};

/// What an undo took back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Undone {
    /// The rows that went back, in whole or in some of their columns.
    pub undone: u64,
    /// What stayed, since somebody changed it after the transaction did.
    pub skipped: Vec<Skipped>,
    /// Takes this undo back in its turn, given to [`Database::undo`]; none
    /// when it changed nothing, as the second undo of one transaction does.
    pub redo: Option<String>,
}

/// A row that an undo left, or left in part, as others made it since.
#[derive(Clone, Debug, PartialEq)]
pub struct Skipped {
    pub table: String,
    /// Its primary key, or its rowid in a table without one.
    pub key: RowKey,
    /// The columns somebody changed since; none when the row as a whole
    /// cannot go back: another holds its key or a unique value of it, other
    /// rows refer to it, or the row it refers to is gone.
    pub columns: Vec<String>,
}

impl Tx<'_> {
    /// Has everything the transaction changes from here on be taken back for
    /// as long as `keep` says, by [`Database::undo`] with the id this gives:
    ///
    /// ```no_run
    /// # use std::time::Duration;
    /// # fn main() -> tinystore::Result<()> {
    /// # let db = tinystore::Store::open("data", Default::default())?.database("app").open()?;
    /// let undo = db.tx(|tx| -> tinystore::Result<String> {
    ///     let undo = tx.undoable(Duration::from_secs(3600))?;
    ///     tx.exec("update tasks set status = 'done' where list = 4")?;
    ///     Ok(undo)
    /// })?;
    /// let back = db.undo(&undo)?; // back.undone rows, and back.skipped, which others changed since
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// Every statement is seen, those of batches, triggers and foreign keys'
    /// cascades among them, in every table of rows; a change of the schema
    /// and what a virtual table keeps are not. Asked twice in a transaction,
    /// it gives the same id, kept for the longer of the two.
    pub fn undoable(&self, keep: Duration) -> Result<String> {
        let now = unix_millis(self.now());
        let changes = self.base().commits.changes();
        let began = self.transaction().call(|raw| saved::begin(raw, changes, (keep, now)));
        began.map_err(|error| error.within(self.shown()))
    }

    /// Writes what the transaction changed for its undo, if it asked for one.
    pub(crate) fn save_undo(&self) -> Result<()> {
        let changes = self.base().commits.changes();
        if !changes.asked() || changes.saving().is_none() {
            return Ok(());
        }
        let wrote = self.transaction().call(|raw| saved::write(raw, changes));
        wrote.map_err(|error| error.within(self.shown()))
    }
}

impl Database {
    /// Takes back what the transaction that gave `undo` changed, and only
    /// that, in a transaction of its own: a column goes back if it still
    /// holds what the transaction left there, a row it inserted goes if
    /// nobody touched it, and one it deleted comes back. What others changed
    /// since stays, and [`Undone::skipped`] says which.
    ///
    /// A second undo of the same id changes nothing and has no `redo`. An id
    /// whose time ran out is `NotFound`. A version column a handle counts by
    /// goes up, as at any edit, and a table's history keeps the row as it
    /// was before the undo.
    pub fn undo(&self, undo: &str) -> Result<Undone> {
        self.undo_as(undo, false)
    }

    /// [`Database::undo`] of all of it or none: a `Conflict` that changes
    /// nothing when anything was changed since.
    pub fn undo_if_unchanged(&self, undo: &str) -> Result<Undone> {
        self.undo_as(undo, true)
    }

    pub(crate) fn undo_as(&self, undo: &str, if_unchanged: bool) -> Result<Undone> {
        #[cfg(feature = "replication")]
        if self.file().is_copy() {
            return self.pass_an_undo_on(undo, if_unchanged);
        }
        let undone = self.tx_of_the_store(|tx| {
            let commits = &tx.base().commits;
            let now = unix_millis(tx.now());
            tx.transaction().call(|raw| {
                let undoing = Undoing { raw, writer: Writer::new(raw, commits), memory: self.memory(), now };
                undoing.run(undo, if_unchanged)
            })
        });
        undone.map_err(|error: Error| error.within(format!("undo {undo}")).within(self.shown()))
    }

    /// Takes out the undos whose time ran out, one a transaction.
    pub(crate) fn expire_undos(&self) -> Result<()> {
        let now = unix_millis(self.now());
        if self.file().is_copy() || !self.file().read(|connection| saved::any_expired(connection, now))? {
            return Ok(());
        }
        while self.file().write(0, move |tx| saved::expire_one(tx, now))? {}
        Ok(())
    }
}

/// An undo under way on the writer.
struct Undoing<'u> {
    raw: &'u SqlTx<'u>,
    writer: Writer<'u>,
    memory: &'u Arc<Memory>,
    now: i64,
}

/// What an undo takes back: the steps, and the rows they made.
pub(super) struct Taken {
    pub(super) layouts: Vec<Arc<Layout>>,
    pub(super) steps: Vec<Step>,
    pub(super) nets: Vec<Net>,
    /// The row each step is of, by its place among the nets.
    pub(super) of_the_steps: Vec<usize>,
    pub(super) bookkeeping: Bookkeeping,
}

/// The columns that say of a row's edits and not of the row: an undo raises
/// a version and never takes it back, and what either holds since is no
/// change of somebody's.
#[derive(Default)]
pub(super) struct Bookkeeping {
    versions: BTreeMap<String, BTreeSet<String>>,
    authors: BTreeMap<String, String>,
}

impl Bookkeeping {
    fn of(kept: saved::Tables, known: saved::Tables) -> Bookkeeping {
        let (mut versions, mut authors) = (kept.versions, kept.authors);
        for (table, columns) in known.versions {
            versions.entry(table).or_default().extend(columns);
        }
        authors.extend(known.authors);
        Bookkeeping { versions, authors }
    }

    /// The places of the version columns of a table.
    pub(super) fn versions(&self, layout: &Layout) -> Vec<usize> {
        let columns = self.versions.get(&layout.table.to_ascii_lowercase());
        columns.into_iter().flatten().filter_map(|column| layout.place_of(column)).collect()
    }

    /// The place of the column that names who made an edit.
    pub(super) fn author(&self, layout: &Layout) -> Option<usize> {
        self.authors.get(&layout.table.to_ascii_lowercase()).and_then(|column| layout.place_of(column))
    }
}

impl Undoing<'_> {
    fn changes(&self) -> &Changes {
        self.writer.changes()
    }

    fn run(&self, name: &str, if_unchanged: bool) -> Result<Undone> {
        let found = saved::find(self.raw, name, self.now)?;
        if found.undone {
            return Ok(Undone::default());
        }
        let (tables, steps, _held) = found.read(self.raw, self.memory)?;
        let layouts: Vec<Arc<Layout>> = tables.layouts.iter().cloned().map(Arc::new).collect();
        let (nets, of_the_steps) = nets_of(&layouts, &steps);
        let bookkeeping = Bookkeeping::of(tables, self.changes().tables());
        let taken = Taken { layouts, steps, nets, of_the_steps, bookkeeping };
        defer_foreign_keys(self.raw)?;
        let redo = saved::begin(self.raw, self.changes(), (found.kept_for, self.now))?;
        let judged = judge(self.raw, &taken)?;
        let stuck = self.replay(&taken, &judged)?;
        let skipped = self.skipped(&taken, &judged, &stuck)?;
        if if_unchanged && !skipped.is_empty() {
            return Err(Error::new(ErrorKind::Conflict, changed_since(&skipped)));
        }
        saved::mark_undone(self.raw, found.id)?;
        let went = judged.iter().enumerate().filter(|(at, judged)| judged.goes_back() && !stuck.contains(at)).count();
        let redo = (went > 0).then_some(redo);
        Ok(Undone { undone: went as u64, skipped, redo })
    }

    /// Writes back what was judged to go back, and keeps what the tables'
    /// histories ask; gives the rows a constraint kept where they are.
    fn replay(&self, taken: &Taken, judged: &[Judged]) -> Result<HashSet<usize>> {
        let replay = Replay::new(&self.writer, taken, judged)?;
        let stuck = replay.run()?;
        let changed = self.nets()?;
        history::keep_versions(&self.writer, &changed, |kept| (history::Keeping { merge: None, ..kept }, false))?;
        Ok(stuck)
    }

    /// What this undo itself changed so far.
    fn nets(&self) -> Result<Vec<Net>> {
        let (steps, _held) = self.changes().steps(self.raw)?;
        Ok(nets_of(&self.changes().layouts(), &steps).0)
    }

    /// What stayed, in the order the transaction first touched it. A cell
    /// that one of the program's triggers wrote as the rows went back, a
    /// count of them, is kept right by it and is not among them.
    fn skipped(&self, taken: &Taken, judged: &[Judged], stuck: &HashSet<usize>) -> Result<Vec<Skipped>> {
        let mut wrote: HashMap<(String, String), HashSet<String>> = HashMap::new();
        if judged.iter().any(|judged| !judged.moved.is_empty()) {
            let layouts = self.changes().layouts();
            for net in self.nets()? {
                let layout = &layouts[net.layout];
                let columns = net.changed().into_iter().map(|at| layout.columns[at].clone());
                wrote.entry((layout.table.clone(), shown(&net, layout))).or_default().extend(columns);
            }
        }
        let mut skipped = Vec::new();
        for (at, (net, judged)) in taken.nets.iter().zip(judged).enumerate() {
            let layout = &taken.layouts[net.layout];
            let key = || RowKey(net.key(layout).iter().map(super::Cell::value).collect());
            let kept_right = wrote.get(&(layout.table.clone(), shown(net, layout)));
            let whole = stuck.contains(&at) || judged.verdict == Verdict::Taken;
            let mut columns: Vec<String> = judged.moved.iter().map(|at| layout.columns[*at].clone()).collect();
            columns.retain(|column| !kept_right.is_some_and(|wrote| wrote.contains(column)));
            if whole || !columns.is_empty() {
                skipped.push(Skipped { table: layout.table.clone(), key: key(), columns });
            }
        }
        Ok(skipped)
    }
}

/// A row's key as text that no other row of its table has.
fn shown(net: &Net, layout: &Layout) -> String {
    format!("{:?}", net.key(layout))
}

fn shown_value(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Integer(n) => n.to_string(),
        Value::Real(x) => x.to_string(),
        Value::Text(text) => format!("{text:?}"),
        Value::Blob(bytes) => format!("a blob of {} bytes", bytes.len()),
    }
}

/// `2 rows were changed since, tasks 3 (status) the first of them: nothing was taken back`
fn changed_since(skipped: &[Skipped]) -> String {
    let rows = if skipped.len() == 1 { "1 row was".to_owned() } else { format!("{} rows were", skipped.len()) };
    let first = skipped.first().map_or_else(String::new, |first| {
        let key: Vec<String> = first.key.0.iter().map(shown_value).collect();
        let columns = if first.columns.is_empty() { String::new() } else { format!(" ({})", first.columns.join(", ")) };
        format!(", {} {}{columns} the first of them", first.table, key.join(" "))
    });
    format!("{rows} changed since{first}: nothing was taken back")
}
