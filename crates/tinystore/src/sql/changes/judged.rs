//! What of a transaction's rows goes back: each row as the table holds it
//! now beside what the transaction left.

use std::collections::HashSet;

use rusqlite::{Connection, params_from_iter};

use super::undo::Taken;
use super::{Cell, Layout, Net, Row, key_cells};
use crate::Result;
use crate::sqlite::{quote_ident, sql_error};

/// What becomes of a row the transaction changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    /// Nothing: it is as it was already, or others changed all of it.
    Stays,
    /// These cells go back to what they held before.
    Cells(Vec<usize>),
    /// The row the transaction inserted goes.
    Goes,
    /// The row it deleted comes back.
    Returns,
    /// The row it deleted cannot come back: another has its key.
    Taken,
}

/// A row's verdict, and the cells somebody changed since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Judged {
    pub(super) verdict: Verdict,
    pub(super) moved: Vec<usize>,
}

impl Judged {
    fn of(verdict: Verdict, moved: Vec<usize>) -> Judged {
        Judged { verdict, moved }
    }

    pub(super) fn goes_back(&self) -> bool {
        !matches!(self.verdict, Verdict::Stays | Verdict::Taken)
    }
}

/// The verdict of each row of `taken`, in its order, as the file is now.
pub(super) fn judge(connection: &Connection, taken: &Taken) -> Result<Vec<Judged>> {
    let now: Vec<Option<TableNow>> =
        taken.layouts.iter().map(|layout| TableNow::of(connection, layout)).collect::<Result<_>>()?;
    let ends_at = |net: &Net| {
        net.new.as_ref().map(|row| (net.layout, format!("{:?}", key_cells(&taken.layouts[net.layout], row))))
    };
    // a key the transaction itself gave to another row is free once that one went back
    let its_own: HashSet<(usize, String)> = taken.nets.iter().filter_map(ends_at).collect();
    let judged = taken.nets.iter().map(|net| {
        if net.changed_nothing() {
            return Ok(Judged::of(Verdict::Stays, Vec::new()));
        }
        let layout = &taken.layouts[net.layout];
        let versions = taken.bookkeeping.versions(layout);
        let author = taken.bookkeeping.author(layout);
        let judging = Judging { versions, author, now: now[net.layout].as_ref() };
        let key = net.key(layout);
        let held = match judging.now {
            Some(now) => now.row(connection, layout, &key)?,
            None => None,
        };
        let is_its_own = its_own.contains(&(net.layout, format!("{key:?}")));
        Ok(judging.judge(net, held.as_ref(), is_its_own))
    });
    judged.collect()
}

/// A table as it is now, for the rows a transaction left in it.
pub(super) struct TableNow {
    /// Which of the layout's columns it has still.
    pub(super) has: Vec<bool>,
    select: String,
}

impl TableNow {
    /// None once the table, or a column of its key, is gone.
    pub(super) fn of(connection: &Connection, layout: &Layout) -> Result<Option<TableNow>> {
        let Some(now) = Layout::of(connection, &layout.table)? else { return Ok(None) };
        let has: Vec<bool> = layout.columns.iter().map(|column| now.place_of(column).is_some()).collect();
        if now.by_rowid != layout.by_rowid || layout.key.iter().any(|at| !has[*at]) {
            return Ok(None);
        }
        let cells = layout
            .columns
            .iter()
            .zip(&has)
            .map(|(column, has)| if *has { quote_ident(column) } else { "null".to_owned() });
        let (cells, table) = (cells.collect::<Vec<_>>().join(", "), quote_ident(&layout.table));
        let select = format!("select {cells} from {table} where {} limit 2", layout.one_row(1));
        Ok(Some(TableNow { has, select }))
    }

    /// The row `key` names, the cells of columns that are gone not known;
    /// none where there is none, or a key with a null names several.
    pub(super) fn row(&self, connection: &Connection, layout: &Layout, key: &[Cell]) -> Result<Option<Row>> {
        let failed = |error| sql_error(format!("read a row of {}", layout.table), error);
        let mut select = connection.prepare_cached(&self.select).map_err(failed)?;
        let mut rows = select.query(params_from_iter(key)).map_err(failed)?;
        let mut found = None;
        while let Some(row) = rows.next().map_err(failed)? {
            if found.is_some() {
                return Ok(None);
            }
            let cell = |(at, has): (usize, &bool)| {
                let held = row.get_ref(at).map(Cell::of)?;
                Ok(has.then_some(held))
            };
            found = Some(self.has.iter().enumerate().map(cell).collect::<rusqlite::Result<Row>>().map_err(failed)?);
        }
        Ok(found)
    }
}

/// Judges the rows of one table.
struct Judging<'j> {
    versions: Vec<usize>,
    author: Option<usize>,
    now: Option<&'j TableNow>,
}

impl Judging<'_> {
    fn judge(&self, net: &Net, held: Option<&Row>, is_its_own: bool) -> Judged {
        match (&net.old, &net.new) {
            (Some(_), Some(new)) => self.changed(net.changed(), new, held),
            (None, Some(new)) => self.inserted(new, held),
            (Some(_), None) if self.now.is_none() => Judged::of(Verdict::Taken, Vec::new()),
            (Some(_), None) if held.is_some() && !is_its_own => Judged::of(Verdict::Taken, Vec::new()),
            (Some(_), None) => Judged::of(Verdict::Returns, Vec::new()),
            (None, None) => Judged::of(Verdict::Stays, Vec::new()),
        }
    }

    /// A row it updated: a cell goes back that still holds what it left.
    fn changed(&self, changed: Vec<usize>, new: &Row, held: Option<&Row>) -> Judged {
        let counted: Vec<usize> = changed.into_iter().filter(|at| !self.versions.contains(at)).collect();
        let stands = |at: &usize| held.is_some_and(|held| held[*at].is_some() && held[*at] == new[*at]);
        let (back, mut moved): (Vec<usize>, Vec<usize>) = counted.iter().partition(|at| stands(at));
        let is_the_author = |at: &usize| Some(*at) == self.author;
        moved.retain(|at| !is_the_author(at));
        // who made the edit goes back with what was edited, and never alone
        if back.iter().all(is_the_author) && counted.len() > back.len() {
            return Judged::of(Verdict::Stays, moved);
        }
        Judged::of(if back.is_empty() { Verdict::Stays } else { Verdict::Cells(back) }, moved)
    }

    /// A row it inserted: it goes if nobody touched it.
    fn inserted(&self, new: &Row, held: Option<&Row>) -> Judged {
        let Some(held) = held else { return Judged::of(Verdict::Stays, Vec::new()) };
        let says = |at: &usize| !self.versions.contains(at) && held[*at].is_some();
        let touched: Vec<usize> = (0..new.len()).filter(says).filter(|at| held[*at] != new[*at]).collect();
        let verdict = if touched.is_empty() { Verdict::Goes } else { Verdict::Stays };
        Judged::of(verdict, touched)
    }
}
