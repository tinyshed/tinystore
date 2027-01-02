//! A difference's tag: a digest of what a mirror's call would change, the
//! same on every platform and in every language, so that a browser may hold
//! the one a person was shown and send it back with their yes.
//!
//! ```text
//! row         SHA-256 of its fate, and its cells as `digest` writes one, as held and then as given: the first 16 bytes
//!               a added · r returned, both · c changed, both · g gone, as held
//! difference  SHA-256 of "tinystore mirror 1", how many columns, each name its length and its bytes,
//!             and the rows' digests in their own order: the first 16 bytes, in hex
//! ```
//!
//! Every number is little end first. The digest is of the difference and of
//! nothing around it: cells go by their columns' names, rows by their
//! digests, a value as its column keeps it and a whole real as its integer,
//! so that a list given in another order, by an object whose fields come in
//! another order, or in a language that has one kind of number, is the same.
//! A program keeps tags, so the digest never changes.

use sha2::{Digest, Sha256};

use super::list::whole;
use crate::sql::digest::{Half, begun, half, write_cell};
use crate::sql::values::Value;
use crate::text::hex;

/// What the digest of a difference begins with.
const WAY: &[u8] = b"tinystore mirror 1";

/// What becomes of a row, as its digest begins.
#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum Fate {
    Added = b'a',
    Returned = b'r',
    Changed = b'c',
    Gone = b'g',
}

/// The columns' places in the order of their names, which a row's cells are
/// digested in.
pub(super) fn by_name(columns: &[String]) -> Vec<usize> {
    let mut places: Vec<usize> = (0..columns.len()).collect();
    places.sort_by_key(|at| &columns[*at]);
    places
}

/// Digests a difference, a row after another in any order.
#[derive(Default)]
pub(super) struct Tagger {
    rows: Vec<Half>,
}

impl Tagger {
    /// Takes a row's cells, in the order [`by_name`] gives its columns.
    pub(super) fn row<'v>(&mut self, fate: Fate, cells: impl Iterator<Item = &'v Value>) {
        let mut row = Sha256::new().chain_update([fate as u8]);
        cells.for_each(|cell| digest_cell(&mut row, cell));
        self.rows.push(half(&row.finalize()));
    }

    pub(super) fn tag(mut self, columns: &[String], places: &[usize]) -> String {
        let mut difference = begun(WAY, places.iter().map(|at| &columns[*at]));
        self.rows.sort_unstable();
        self.rows.iter().for_each(|row| difference.update(row));
        hex(&half(&difference.finalize()))
    }
}

/// A cell, a whole real as its integer: a language may have one kind of number.
fn digest_cell(into: &mut Sha256, value: &Value) {
    let mut write = |bytes: &[u8]| into.update(bytes);
    match value {
        Value::Real(x) if let Some(n) = whole(*x) => write_cell(&mut write, &Value::Integer(n)),
        value => write_cell(&mut write, value),
    }
}
