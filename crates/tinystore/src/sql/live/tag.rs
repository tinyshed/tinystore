//! An answer's tag: a digest of its columns, its rows and their order, the
//! same on every platform, in every language and after a restart, so that a
//! browser may hold one and ask about it a day later.
//!
//! ```text
//! row     SHA-256 of its cells, as `digest` writes one, the first 16 bytes
//! answer  SHA-256 of "tinystore live 1", how many columns, each name its length and its bytes,
//!         how many rows, and the SHA-256 of the rows' digests one after another: the first 16 bytes, in hex
//! ```
//!
//! Every number is little end first. A program keeps tags, so the digest
//! never changes: another way to make one would be told as an answer moved.

use std::sync::Arc;

use rusqlite::Statement;
use sha2::{Digest, Sha256};

use crate::Result;
use crate::sql::digest::{Half, begun, half, write_cell};
use crate::sql::rows::{Answer, Held, step};
use crate::sql::values::Value;
use crate::text::hex;

/// What the digest of an answer begins with.
const WAY: &[u8] = b"tinystore live 1";

/// A row's digest: two rows of one are the same, cell for cell.
pub(super) type RowDigest = Half;

/// Digests an answer's cells as they are read, a row after another.
struct Tagger {
    row: Sha256,
    rows: Sha256,
    count: u64,
}

impl Tagger {
    fn new() -> Tagger {
        Tagger { row: Sha256::new(), rows: Sha256::new(), count: 0 }
    }

    /// Takes the value of the row's column `column`, of `width`; the row's
    /// digest after its last.
    fn value(&mut self, column: usize, width: usize, value: &Value) -> Option<RowDigest> {
        write_cell(&mut |bytes| self.row.update(bytes), value);
        if column + 1 < width {
            return None;
        }
        let row = half(&self.row.finalize_reset());
        self.rows.update(row);
        self.count += 1;
        Some(row)
    }

    fn tag(self, columns: &[String]) -> String {
        let mut answer = begun(WAY, columns.iter());
        answer.update(self.count.to_le_bytes());
        answer.update(self.rows.finalize());
        hex(&half(&answer.finalize()))
    }
}

/// Values as the bytes a tag digests, which no two lists of them share.
pub(super) fn values_as_bytes(values: &[Value]) -> Vec<u8> {
    let mut out = Vec::new();
    values.iter().for_each(|value| write_cell(&mut |bytes| out.extend_from_slice(bytes), value));
    out
}

/// An answer read whole, with its tag and each row's digest, and the store's
/// memory it holds.
pub(crate) struct Tagged {
    pub(crate) columns: Arc<[String]>,
    /// Its values, a row after another.
    pub(crate) values: Vec<Value>,
    pub(super) digests: Vec<RowDigest>,
    pub(crate) tag: String,
    pub(crate) held: Held,
}

impl Tagged {
    pub(crate) fn row(&self, at: usize) -> &[Value] {
        let width = self.columns.len();
        &self.values[at * width..(at + 1) * width]
    }
}

impl Answer for Tagged {
    fn read(statement: &mut Statement<'_>, values: &[Value], most: usize, mut held: Held) -> Result<Tagged> {
        let (mut tagger, mut kept, mut digests) = (Tagger::new(), Vec::new(), Vec::new());
        let stepped = step(statement, values, most, &mut held, |column, width, value| {
            digests.extend(tagger.value(column, width, &value));
            kept.push(value);
        })?;
        let weight = kept.iter().map(Value::size).sum::<usize>() + digests.len() * size_of::<RowDigest>();
        held.reach(weight as u64)?;
        let tag = tagger.tag(&stepped.columns);
        Ok(Tagged { columns: stepped.columns.into(), values: kept, digests, tag, held })
    }

    fn len(&self) -> usize {
        self.digests.len()
    }

    fn width(&self) -> usize {
        self.columns.len()
    }
}

/// An answer's tag alone, its rows read and let go of one by one.
pub(crate) struct Tag {
    pub(crate) tag: String,
    rows: usize,
    width: usize,
}

impl Answer for Tag {
    fn read(statement: &mut Statement<'_>, values: &[Value], most: usize, _: Held) -> Result<Tag> {
        let mut tagger = Tagger::new();
        // what it reads it holds a row at a time, which asks the store for no memory
        let stepped = step(statement, values, most, &mut Held::default(), |column, width, value| {
            tagger.value(column, width, &value);
        })?;
        Ok(Tag { tag: tagger.tag(&stepped.columns), rows: stepped.rows, width: stepped.columns.len() })
    }

    fn len(&self) -> usize {
        self.rows
    }

    fn width(&self) -> usize {
        self.width
    }
}
