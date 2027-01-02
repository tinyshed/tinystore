//! An undo's writes: the transaction's steps walked backwards, each cell
//! that goes back written as it was before its step.
//!
//! The steps, and not only where they led, since two rows that swapped a
//! unique value through a third one go back only the way they came. A row a
//! constraint keeps where it is, its key or a unique value taken by another
//! since, is left out and the walk begins again without it: what went back
//! before it may have stood on it.

use std::cell::RefCell;
use std::collections::HashSet;

use rusqlite::ErrorCode;
use rusqlite::types::ToSql;

use super::judged::{Judged, TableNow, Verdict};
use super::ties::{Ties, ties};
use super::undo::Taken;
use super::{Cell, Layout, Net, Row, key_cells};
use crate::sql::run::Writer;
use crate::sqlite::{breaks_a_foreign_key, quote_ident, refuse_when_rolled_back, sql_error};
use crate::{Error, ErrorKind, Result};

const SAVEPOINT: &str = "savepoint __tinystore_undo";
const RELEASE: &str = "release __tinystore_undo";
const ROLLBACK_TO: &str = "rollback to __tinystore_undo";

const ANY_TRIGGER: &str =
    "select exists (select 1 from main.sqlite_schema where type = 'trigger' and name not glob '_tinystore_*')";

pub(super) struct Replay<'r> {
    writer: &'r Writer<'r>,
    taken: &'r Taken,
    judged: &'r [Judged],
    now: Vec<Option<TableNow>>,
    ties: Vec<Ties>,
    /// Whether the program has triggers, which fire as rows go back and may
    /// write a cell that went back already.
    triggers: bool,
    /// Whether the transaction only updated each row: one it deleted and made
    /// again under its key goes back at once and not step by step.
    only_updated: Vec<bool>,
    /// The texts whose tables have the triggers that copy what they change.
    watched: RefCell<HashSet<String>>,
}

/// One walk back over the steps.
#[derive(Default)]
struct Walk {
    /// The rows written whole already, at the last step that touched them.
    done: HashSet<usize>,
    /// The rows whose version went up.
    raised: HashSet<usize>,
    /// The rows that others refer to yet, tried once more at the end.
    referred_to: Vec<usize>,
    stuck: HashSet<usize>,
}

/// What a write of the store's came to.
enum Wrote {
    Rows(usize),
    /// A constraint, or a trigger of the program's, refused it.
    Refused,
}

impl<'r> Replay<'r> {
    pub(super) fn new(writer: &'r Writer<'r>, taken: &'r Taken, judged: &'r [Judged]) -> Result<Replay<'r>> {
        let now = taken.layouts.iter().map(|layout| TableNow::of(writer, layout)).collect::<Result<_>>()?;
        let triggers = writer
            .query_row(ANY_TRIGGER, [], |row| row.get(0))
            .map_err(|error| sql_error("look for its triggers", error))?;
        let ties = ties(writer, &taken.layouts)?;
        let mut only_updated = vec![true; taken.nets.len()];
        for (row, step) in taken.of_the_steps.iter().zip(&taken.steps) {
            only_updated[*row] &= step.old.is_some() && step.new.is_some();
        }
        Ok(Replay { writer, taken, judged, now, ties, triggers, only_updated, watched: RefCell::default() })
    }

    /// Writes back every row that fits, and gives those that do not.
    pub(super) fn run(&self) -> Result<HashSet<usize>> {
        let mut stuck = HashSet::new();
        loop {
            self.savepoint(SAVEPOINT)?;
            let met = self.walk(&stuck)?;
            if met.is_empty() {
                self.savepoint(RELEASE)?;
                return Ok(stuck);
            }
            self.savepoint(ROLLBACK_TO)?;
            self.savepoint(RELEASE)?;
            // the triggers this walk made went with it
            self.watched.borrow_mut().clear();
            stuck.extend(met);
        }
    }

    fn savepoint(&self, text: &str) -> Result<()> {
        self.writer.execute_batch(text).map_err(|error| sql_error("an undo's savepoint", error))
    }

    /// Walks the steps back, `without` the rows known not to fit; the rows
    /// this walk met that do not.
    fn walk(&self, without: &HashSet<usize>) -> Result<HashSet<usize>> {
        let mut walk = Walk::default();
        for (at, step) in self.taken.steps.iter().enumerate().rev() {
            let row = self.taken.of_the_steps[at];
            if without.contains(&row) || walk.stuck.contains(&row) || walk.done.contains(&row) {
                continue;
            }
            match &self.judged[row].verdict {
                Verdict::Stays | Verdict::Taken => {}
                Verdict::Cells(back) if self.only_updated[row] => {
                    let (Some(old), Some(new)) = (&step.old, &step.new) else { continue };
                    let sets: Vec<usize> = back.iter().copied().filter(|at| old[*at] != new[*at]).collect();
                    self.update(&mut walk, row, (new, old, &sets), false)?;
                }
                _ => {
                    walk.done.insert(row);
                    self.whole(&mut walk, row, false)?;
                }
            }
        }
        for row in std::mem::take(&mut walk.referred_to) {
            self.whole(&mut walk, row, true)?;
        }
        if self.triggers {
            self.settle(&mut walk, without)?;
        }
        if walk.stuck.is_empty() && breaks_a_foreign_key(self.writer) {
            self.orphans(&mut walk, without)?;
        }
        Ok(walk.stuck)
    }

    fn net(&self, row: usize) -> (&Net, &Layout) {
        let net = &self.taken.nets[row];
        (net, &self.taken.layouts[net.layout])
    }

    /// Writes a row back as its verdict says, from where the transaction left
    /// it to where it began; `last` is the try after every other row's.
    fn whole(&self, walk: &mut Walk, row: usize, last: bool) -> Result<()> {
        let (net, layout) = self.net(row);
        match (&self.judged[row].verdict, &net.old, &net.new) {
            (Verdict::Cells(back), Some(old), Some(new)) => self.update(walk, row, (new, old, back), last),
            (Verdict::Goes, _, Some(new)) => {
                if self.is_referred_to(net.layout, new, None)? {
                    walk.postpone(row, last);
                    return Ok(());
                }
                let text = format!("delete from {} where {}", quote_ident(&layout.table), layout.one_row(1));
                // none there is a row that a trigger of the program's took first
                if let Wrote::Refused = self.write(&text, &key_cells(layout, new))? {
                    walk.stuck.insert(row);
                }
                Ok(())
            }
            (Verdict::Returns, Some(old), _) => self.insert(walk, row, old),
            _ => Ok(()),
        }
    }

    fn insert(&self, walk: &mut Walk, row: usize, old: &Row) -> Result<()> {
        let (net, layout) = self.net(row);
        let Some(now) = &self.now[net.layout] else { return Ok(()) };
        let places: Vec<usize> = (0..old.len()).filter(|at| now.has[*at]).collect();
        let columns: Vec<String> = places.iter().map(|at| quote_ident(&layout.columns[*at])).collect();
        let marks: Vec<String> = (1..=places.len()).map(|at| format!("?{at}")).collect();
        let (table, columns, marks) = (quote_ident(&layout.table), columns.join(", "), marks.join(", "));
        let text = format!("insert into {table} ({columns}) values ({marks})");
        if matches!(self.write(&text, &cells_at(old, &places))?, Wrote::Rows(_)) {
            return Ok(());
        }
        // a trigger may have made the row's like again as another came back
        let made_again = now.row(self.writer, layout, &key_cells(layout, old))?.is_some();
        let others: Vec<usize> = places.into_iter().filter(|at| !layout.key.contains(at)).collect();
        let wrote =
            if made_again && !others.is_empty() { self.set(layout, (old, old), &others, &[])? } else { Wrote::Refused };
        walk.note(row, &wrote);
        Ok(())
    }

    /// Sets the cells `sets` of the row that is `from` now to what `to` has.
    fn update(&self, walk: &mut Walk, row: usize, (from, to, sets): (&Row, &Row, &[usize]), last: bool) -> Result<()> {
        let (net, layout) = self.net(row);
        if sets.is_empty() {
            return Ok(());
        }
        if self.is_referred_to(net.layout, from, Some(sets))? {
            walk.postpone(row, last);
            return Ok(());
        }
        let versions = if walk.raised.insert(row) { self.taken.bookkeeping.versions(layout) } else { Vec::new() };
        let wrote = self.set(layout, (from, to), sets, &versions)?;
        walk.note(row, &wrote);
        Ok(())
    }

    fn set(&self, layout: &Layout, (from, to): (&Row, &Row), sets: &[usize], versions: &[usize]) -> Result<Wrote> {
        let column = |at: &usize| quote_ident(&layout.columns[*at]);
        let written = sets.iter().enumerate().map(|(place, at)| format!("{} = ?{}", column(at), place + 1));
        let raised = versions.iter().map(|at| format!("{0} = {0} + 1", column(at)));
        let sql: Vec<String> = written.chain(raised).collect();
        let (table, row) = (quote_ident(&layout.table), layout.one_row(sets.len() + 1));
        let mut cells = cells_at(to, sets);
        cells.extend(key_cells(layout, from));
        self.write(&format!("update {table} set {} where {row}", sql.join(", ")), &cells)
    }

    /// Whether rows of others refer to the row by the cells of `sets`, or by
    /// any cell when none are named: it cannot go, or change them, without
    /// taking those rows with it.
    fn is_referred_to(&self, layout: usize, row: &Row, sets: Option<&[usize]>) -> Result<bool> {
        for tie in &self.ties[layout].children {
            let concerns = sets.is_none_or(|sets| tie.places.iter().any(|at| sets.contains(at)));
            if concerns && tie.holds(self.writer, &self.known(layout, row)?)? == Some(true) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// A row with the cells its step does not say read from the table.
    fn known(&self, layout: usize, row: &Row) -> Result<Row> {
        if row.iter().all(Option::is_some) {
            return Ok(row.clone());
        }
        let Some(now) = &self.now[layout] else { return Ok(row.clone()) };
        let of_the_table = &self.taken.layouts[layout];
        let held = now.row(self.writer, of_the_table, &key_cells(of_the_table, row))?;
        Ok(held.unwrap_or_else(|| row.clone()))
    }

    /// Writes once more each cell that a trigger of the program's moved as
    /// the other rows went back: a count of them, kept by triggers, ends as
    /// it was.
    fn settle(&self, walk: &mut Walk, without: &HashSet<usize>) -> Result<()> {
        for (row, judged) in self.judged.iter().enumerate() {
            let (net, layout) = self.net(row);
            let (Some(old), Some(now)) = (&net.old, &self.now[net.layout]) else { continue };
            if without.contains(&row) || walk.stuck.contains(&row) {
                continue;
            }
            let goes_back: Vec<usize> = match &judged.verdict {
                Verdict::Cells(back) => back.clone(),
                Verdict::Returns => (0..old.len()).filter(|at| now.has[*at]).collect(),
                Verdict::Stays | Verdict::Goes | Verdict::Taken => continue,
            };
            let left = match (&judged.verdict, &net.new) {
                (Verdict::Cells(back), Some(new)) => {
                    let mut left = new.clone();
                    back.iter().for_each(|at| left[*at].clone_from(&old[*at]));
                    left
                }
                _ => old.clone(),
            };
            let Some(held) = now.row(self.writer, layout, &key_cells(layout, &left))? else { continue };
            let moved: Vec<usize> = goes_back.into_iter().filter(|at| held[*at] != old[*at]).collect();
            if !moved.is_empty() {
                let wrote = self.set(layout, (&left, old), &moved, &[])?;
                walk.note(row, &wrote);
            }
        }
        Ok(())
    }

    /// Finds the rows that went back to refer to a row that is gone.
    fn orphans(&self, walk: &mut Walk, without: &HashSet<usize>) -> Result<()> {
        for (row, judged) in self.judged.iter().enumerate() {
            let (net, layout) = self.net(row);
            if without.contains(&row) || !matches!(judged.verdict, Verdict::Cells(_) | Verdict::Returns) {
                continue;
            }
            let (Some(old), Some(now)) = (&net.old, &self.now[net.layout]) else { continue };
            let Some(now) = now.row(self.writer, layout, &key_cells(layout, old))? else { continue };
            for tie in &self.ties[net.layout].parents {
                if tie.holds(self.writer, &now)? == Some(false) {
                    walk.stuck.insert(row);
                }
            }
        }
        if walk.stuck.is_empty() {
            return Err(Error::new(ErrorKind::Conflict, "rows others made since refer to what it would take back"));
        }
        Ok(())
    }

    /// Runs a write of the store's, what it changes copied for the redo.
    fn write(&self, text: &str, cells: &[Cell]) -> Result<Wrote> {
        if self.watched.borrow_mut().insert(text.to_owned()) {
            self.writer.changes().before(self.writer, text, self.writer.facts_of(text))?;
        }
        let values: Vec<&dyn ToSql> = cells.iter().map(|cell| cell as &dyn ToSql).collect();
        match self.writer.own(text, &values) {
            Ok(rows) => Ok(Wrote::Rows(rows)),
            Err(error) => {
                refuse_when_rolled_back(self.writer)?;
                match error.sqlite_error_code() {
                    Some(ErrorCode::ConstraintViolation) => Ok(Wrote::Refused),
                    _ => Err(sql_error("take a row back", error)),
                }
            }
        }
    }
}

impl Walk {
    /// Leaves a row that others refer to until every other went back, its own
    /// children among them, and for good at the `last` try.
    fn postpone(&mut self, row: usize, last: bool) {
        if last {
            self.stuck.insert(row);
        } else {
            self.done.insert(row);
            self.referred_to.push(row);
        }
    }

    /// Notes a row whose write was refused, or that was not there to write.
    fn note(&mut self, row: usize, wrote: &Wrote) {
        if matches!(wrote, Wrote::Refused | Wrote::Rows(0)) {
            self.stuck.insert(row);
        }
    }
}

fn cells_at(row: &Row, places: &[usize]) -> Vec<Cell> {
    places.iter().map(|at| row[*at].clone().unwrap_or(Cell::Null)).collect()
}
