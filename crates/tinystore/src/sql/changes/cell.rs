//! A cell as SQLite keeps it, with nothing of it read as another: text by its
//! bytes, which need not be UTF-8, and a real by its bits, `-0.0` among them.

use rusqlite::ToSql;
use rusqlite::types::{Assign, ValueRef};

use crate::sql::values::Value;
use crate::{Error, ErrorKind, Result};

/// One cell of a captured row.
#[derive(Clone, Debug)]
pub(crate) enum Cell {
    Null,
    Integer(i64),
    Real(f64),
    Text(Vec<u8>),
    Blob(Vec<u8>),
}

/// A row's cells in its layout's order; none where a cell is not known to
/// have changed.
pub(crate) type Row = Vec<Option<Cell>>;

const NULL: u8 = 0;
const INTEGER: u8 = 1;
const REAL: u8 = 2;
const TEXT: u8 = 3;
const BLOB: u8 = 4;

impl PartialEq for Cell {
    /// Whether both are the same type and the same bytes: what another writer
    /// changed from `1` to `1.0` it changed.
    fn eq(&self, other: &Cell) -> bool {
        match (self, other) {
            (Cell::Null, Cell::Null) => true,
            (Cell::Integer(a), Cell::Integer(b)) => a == b,
            (Cell::Real(a), Cell::Real(b)) => a.to_bits() == b.to_bits(),
            (Cell::Text(a), Cell::Text(b)) | (Cell::Blob(a), Cell::Blob(b)) => a == b,
            _ => false,
        }
    }
}

impl Cell {
    pub(super) fn of(value: ValueRef<'_>) -> Cell {
        match value {
            ValueRef::Null => Cell::Null,
            ValueRef::Integer(n) => Cell::Integer(n),
            ValueRef::Real(x) => Cell::Real(x),
            ValueRef::Text(text) => Cell::Text(text.to_vec()),
            ValueRef::Blob(bytes) => Cell::Blob(bytes.to_vec()),
        }
    }

    /// What it holds of memory, its place in a row among it.
    pub(super) fn size(&self) -> usize {
        size_of::<Cell>()
            + match self {
                Cell::Null | Cell::Integer(_) | Cell::Real(_) => 0,
                Cell::Text(bytes) | Cell::Blob(bytes) => bytes.len(),
            }
    }

    /// The cell as a program's value is made of it.
    pub(crate) fn value(&self) -> Value {
        match self {
            Cell::Null => Value::Null,
            Cell::Integer(n) => Value::Integer(*n),
            Cell::Real(x) => Value::Real(*x),
            Cell::Text(text) => Value::Text(String::from_utf8_lossy(text).into_owned()),
            Cell::Blob(bytes) => Value::Blob(bytes.clone()),
        }
    }

    /// Writes the cell: a byte for its type, then its number, little end
    /// first, or its length and its bytes.
    pub(super) fn write(&self, out: &mut Vec<u8>) {
        match self {
            Cell::Null => out.push(NULL),
            Cell::Integer(n) => {
                out.push(INTEGER);
                out.extend(n.to_le_bytes());
            }
            Cell::Real(x) => {
                out.push(REAL);
                out.extend(x.to_bits().to_le_bytes());
            }
            Cell::Text(bytes) | Cell::Blob(bytes) => {
                out.push(if matches!(self, Cell::Text(_)) { TEXT } else { BLOB });
                write_count(out, bytes.len());
                out.extend(bytes);
            }
        }
    }

    pub(super) fn read(from: &mut Bytes<'_>) -> Result<Cell> {
        Ok(match from.byte()? {
            NULL => Cell::Null,
            INTEGER => Cell::Integer(i64::from_le_bytes(from.eight()?)),
            REAL => Cell::Real(f64::from_bits(u64::from_le_bytes(from.eight()?))),
            TEXT => Cell::Text(from.counted()?.to_vec()),
            BLOB => Cell::Blob(from.counted()?.to_vec()),
            _ => return Err(corrupt("a cell of no type SQLite has")),
        })
    }
}

impl ToSql for Cell {
    fn to_sql(&self, to: Assign<'_>) -> rusqlite::Result<()> {
        let bound = match self {
            Cell::Null => ValueRef::Null,
            Cell::Integer(n) => ValueRef::Integer(*n),
            Cell::Real(x) => ValueRef::Real(*x),
            Cell::Text(bytes) => ValueRef::Text(bytes),
            Cell::Blob(bytes) => ValueRef::Blob(bytes),
        };
        bound.to_sql(to)
    }
}

/// Writes a count, seven bits a byte, the lowest first, each byte but the
/// last with its high bit set.
pub(super) fn write_count(out: &mut Vec<u8>, mut count: usize) {
    while count >= 0x80 {
        out.push((count & 0x7f) as u8 | 0x80);
        count >>= 7;
    }
    out.push(count as u8);
}

/// Bytes read from their front, which end where they say they do.
pub(super) struct Bytes<'b>(pub(super) &'b [u8]);

impl<'b> Bytes<'b> {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn take(&mut self, count: usize) -> Result<&'b [u8]> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or_else(|| corrupt("bytes that end inside a cell"))?;
        self.0 = rest;
        Ok(taken)
    }

    pub(super) fn byte(&mut self) -> Result<u8> {
        self.take(1).map(|byte| byte[0])
    }

    fn eight(&mut self) -> Result<[u8; 8]> {
        self.take(8)?.try_into().map_err(|_| corrupt("a number of other than eight bytes"))
    }

    pub(super) fn count(&mut self) -> Result<usize> {
        let mut count = 0usize;
        for shift in (0..usize::BITS).step_by(7) {
            let byte = self.byte()?;
            let bits = usize::from(byte & 0x7f);
            if bits.leading_zeros() < shift {
                break;
            }
            count |= bits << shift;
            if byte & 0x80 == 0 {
                return Ok(count);
            }
        }
        Err(corrupt("a count past the machine's"))
    }

    fn counted(&mut self) -> Result<&'b [u8]> {
        let count = self.count()?;
        self.take(count)
    }
}

pub(super) fn corrupt(what: &str) -> Error {
    Error::new(ErrorKind::Corrupt, format!("the changes an undo kept: {what}"))
}
