//! What a subscription keeps of the answer it gave last: each row's key and
//! digest and not the row, which is what the next answer is compared with.

use std::collections::HashMap;
use std::sync::Arc;

use super::tag::{RowDigest, Tagged};
use crate::sql::rows::Held;
use crate::sql::values::Value;
use crate::{Error, Memory, Result, reasons};

/// What a row of an outline holds beside its key's values: its digest, and
/// its place among the others.
const ROW: usize = size_of::<RowDigest>() + 48;

/// An answer by its rows' keys.
pub(super) struct Outline {
    pub(super) tag: String,
    /// The columns whose values name a row.
    pub(super) key: Vec<String>,
    columns: Arc<[String]>,
    /// Each row's key, its columns' values, in the answer's order.
    keys: Vec<Vec<Value>>,
    digests: Vec<RowDigest>,
    /// Where each key's row is.
    places: HashMap<Vec<KeyPart>, usize>,
    /// The store's memory it holds.
    _held: Held,
}

/// What changed from one answer to the next, each row by its place in the
/// next, and each gone by its key.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Difference {
    pub(super) added: Vec<usize>,
    pub(super) changed: Vec<usize>,
    pub(super) gone: Vec<Vec<Value>>,
}

/// A key's value as a map finds it: by its type and its bits.
#[derive(Debug, Hash, PartialEq, Eq)]
enum KeyPart {
    Null,
    Integer(i64),
    Real(u64),
    Text(String),
    Blob(Vec<u8>),
}

impl Outline {
    /// The outline of `answer` by its columns `key`: refused when the answer
    /// has no such column, or when two rows have one key, which then names
    /// neither.
    pub(super) fn of(answer: &Tagged, key: Vec<String>, memory: &Arc<Memory>) -> Result<Outline> {
        let at = key.iter().map(|column| place_of(&answer.columns, column)).collect::<Result<Vec<_>>>()?;
        let (mut held, mut bytes) = (Held::of(memory), 0);
        let mut keys = Vec::with_capacity(answer.digests.len());
        let mut places = HashMap::with_capacity(answer.digests.len());
        for row in 0..answer.digests.len() {
            let values: Vec<Value> = at.iter().map(|column| answer.row(row)[*column].clone()).collect();
            bytes += 2 * values.iter().map(Value::size).sum::<usize>() + ROW;
            held.reach(bytes as u64)?;
            if places.insert(values.iter().map(part_of).collect(), row).is_some() {
                return Err(two_of(&key, &values));
            }
            keys.push(values);
        }
        held.settle();
        let (tag, columns, digests) = (answer.tag.clone(), Arc::clone(&answer.columns), answer.digests.clone());
        Ok(Outline { tag, key, columns, keys, digests, places, _held: held })
    }

    /// What changed from this answer to `next`; none when rows by their keys
    /// cannot say it: its columns are others, or rows that stayed as they
    /// were changed places, which only the whole answer shows.
    ///
    /// ```text
    /// 1 a, 2 b, 3 c  →  2 b, 3 d, 4 e    changed 3, added 4, gone 1
    /// 1 a, 2 b       →  2 b, 1 a         none: what moved is the order
    /// ```
    pub(super) fn to(&self, next: &Outline) -> Option<Difference> {
        if self.columns != next.columns {
            return None;
        }
        let mut difference = Difference::default();
        let mut last_same = None;
        for (row, key) in next.keys.iter().enumerate() {
            let parts: Vec<KeyPart> = key.iter().map(part_of).collect();
            match self.places.get(&parts) {
                None => difference.added.push(row),
                Some(&held) if self.digests[held] != next.digests[row] => difference.changed.push(row),
                Some(&held) if last_same.is_some_and(|last| last > held) => return None,
                Some(&held) => last_same = Some(held),
            }
        }
        let gone =
            self.keys.iter().filter(|key| !next.places.contains_key(&key.iter().map(part_of).collect::<Vec<_>>()));
        difference.gone = gone.cloned().collect();
        (difference != Difference::default()).then_some(difference)
    }
}

fn place_of(columns: &[String], key: &str) -> Result<usize> {
    let mut named = columns.iter().enumerate().filter(|(_, column)| *column == key).map(|(at, _)| at);
    match (named.next(), named.next()) {
        (Some(at), None) => Ok(at),
        (None, _) => Err(reasons::SQL_NO_ROW_KEY
            .error(format!("key {key}: the answer has no column of that name, but {}", columns.join(", ")))),
        (Some(_), Some(_)) => {
            Err(reasons::SQL_NO_ROW_KEY.error(format!("key {key}: the answer has two columns of that name")))
        }
    }
}

fn two_of(key: &[String], values: &[Value]) -> Error {
    let shown: Vec<String> = values.iter().map(shown).collect();
    let (key, shown) = (key.join(", "), shown.join(", "));
    reasons::SQL_NO_ROW_KEY.error(format!("key {key}: two rows of the answer have {shown}, and a key names one row"))
}

fn shown(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Integer(n) => n.to_string(),
        Value::Real(x) => x.to_string(),
        Value::Text(text) => format!("{:?}", text.chars().take(60).collect::<String>()),
        Value::Blob(bytes) => format!("{} bytes", bytes.len()),
    }
}

fn part_of(value: &Value) -> KeyPart {
    match value {
        Value::Null => KeyPart::Null,
        Value::Integer(n) => KeyPart::Integer(*n),
        Value::Real(x) => KeyPart::Real(x.to_bits()),
        Value::Text(text) => KeyPart::Text(text.clone()),
        Value::Blob(bytes) => KeyPart::Blob(bytes.clone()),
    }
}
