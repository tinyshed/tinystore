//! Steps made one change a row: what the row was before the first of them and
//! what it is after the last, whichever key it went by on the way.

use std::collections::HashMap;
use std::sync::Arc;

use super::{Cell, Layout, Row, Step};

/// What one row became: inserted when it was nothing before, gone when it is
/// nothing after, and nothing both ways when it came and went.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Net {
    pub(crate) layout: usize,
    pub(crate) old: Option<Row>,
    pub(crate) new: Option<Row>,
}

impl Net {
    /// Whether the row ended as it began.
    pub(crate) fn changed_nothing(&self) -> bool {
        match (&self.old, &self.new) {
            (Some(old), Some(new)) => old == new,
            (None, None) => true,
            _ => false,
        }
    }

    /// The places of the cells that are not as they were, of a row that was
    /// there before and is after.
    pub(crate) fn changed(&self) -> Vec<usize> {
        let (Some(old), Some(new)) = (&self.old, &self.new) else { return Vec::new() };
        old.iter().zip(new).enumerate().filter(|(_, (old, new))| old != new).map(|(at, _)| at).collect()
    }

    /// What tells the row from every other of the transaction: its layout's
    /// number, and its key's bytes.
    pub(super) fn named(&self, layout: &Layout) -> (usize, Vec<u8>) {
        (self.layout, bytes_of(&self.key(layout)))
    }

    /// The cells that name the row as it is, or as it was once it is gone.
    pub(crate) fn key(&self, layout: &Layout) -> Vec<Cell> {
        self.new.as_ref().or(self.old.as_ref()).map(|row| key_cells(layout, row)).unwrap_or_default()
    }
}

/// The cells of `row` that name it.
pub(crate) fn key_cells(layout: &Layout, row: &Row) -> Vec<Cell> {
    layout.key.iter().map(|at| row[*at].clone().unwrap_or(Cell::Null)).collect()
}

/// The rows `steps` changed, in the order each was first touched, and the row
/// each step is of by its place among them.
pub(crate) fn nets_of(layouts: &[Arc<Layout>], steps: &[Step]) -> (Vec<Net>, Vec<usize>) {
    let mut folding = Folding::default();
    let of_the_steps = steps.iter().map(|step| folding.take(&layouts[step.layout], step)).collect();
    (folding.nets, of_the_steps)
}

#[derive(Default)]
struct Folding {
    nets: Vec<Net>,
    /// The row a key names now, or named last: by its layout and its key.
    named: HashMap<(usize, Vec<u8>), usize>,
}

impl Folding {
    fn take(&mut self, layout: &Layout, step: &Step) -> usize {
        let named_by = |row: &Option<Row>| row.as_ref().map(|row| (step.layout, bytes_of(&key_cells(layout, row))));
        let (was, is) = (named_by(&step.old), named_by(&step.new));
        // an update's row goes by its old key; an insert may bring back a row deleted under the key
        let found = match (&was, &is) {
            (Some(was), _) => self.named.remove(was),
            (None, Some(is)) => self.named.get(is).copied().filter(|at| self.nets[*at].new.is_none()),
            (None, None) => None,
        };
        let at = found.unwrap_or_else(|| {
            self.nets.push(Net { layout: step.layout, old: step.old.clone(), new: None });
            self.nets.len() - 1
        });
        let net = &mut self.nets[at];
        if found.is_some()
            && let (Some(first), Some(old)) = (&mut net.old, &step.old)
        {
            fill(first, old);
        }
        net.new = match (&step.new, net.new.take()) {
            (Some(new), Some(before)) => {
                let mut new = new.clone();
                fill(&mut new, &before);
                Some(new)
            }
            (new, _) => new.clone(),
        };
        if let Some(named) = is.or(was) {
            self.named.insert(named, at);
        }
        at
    }
}

/// Gives the cells `row` does not know what `from` knows of them.
fn fill(row: &mut Row, from: &Row) {
    for (cell, known) in row.iter_mut().zip(from) {
        if cell.is_none() {
            cell.clone_from(known);
        }
    }
}

fn bytes_of(key: &[Cell]) -> Vec<u8> {
    let mut bytes = Vec::new();
    key.iter().for_each(|cell| cell.write(&mut bytes));
    bytes
}
