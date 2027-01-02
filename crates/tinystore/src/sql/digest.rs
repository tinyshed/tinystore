//! What a live query's tag and a mirror's are both made of: a cell, the names
//! of the columns, and the half of a SHA-256 that a tag keeps. Programs keep
//! tags, so none of it ever changes.
//!
//! ```text
//! cell   NULL 0 · integer 1, 8 bytes · real 2, its 8 bytes
//!          text 3 · blob 4, each its length, 8 bytes, and its bytes
//! begun  SHA-256 of the kind of tag, how many columns, each name its length and its bytes
//! ```
//!
//! Every number is little end first.

use sha2::{Digest, Sha256};

use super::values::Value;

/// The first 16 bytes of a SHA-256, which are all a tag and a row keep of it.
pub(super) type Half = [u8; 16];

pub(super) fn half(digest: &[u8]) -> Half {
    let mut half = [0; 16];
    half.copy_from_slice(&digest[..16]);
    half
}

/// A tag's digest, `way` the kind of tag it is, with its columns in it.
pub(super) fn begun<'n>(way: &[u8], columns: impl ExactSizeIterator<Item = &'n String>) -> Sha256 {
    let mut digest = Sha256::new().chain_update(way).chain_update((columns.len() as u64).to_le_bytes());
    for name in columns {
        digest.update((name.len() as u64).to_le_bytes());
        digest.update(name);
    }
    digest
}

/// Gives `into` the bytes of a cell, which no two cells share.
pub(super) fn write_cell(into: &mut impl FnMut(&[u8]), value: &Value) {
    let mut sized = |kind: u8, bytes: &[u8]| {
        into(&[kind]);
        into(&(bytes.len() as u64).to_le_bytes());
        into(bytes);
    };
    match value {
        Value::Text(text) => sized(3, text.as_bytes()),
        Value::Blob(bytes) => sized(4, bytes),
        Value::Null => into(&[0]),
        Value::Integer(n) => {
            into(&[1]);
            into(&n.to_le_bytes());
        }
        Value::Real(x) => {
            into(&[2]);
            into(&x.to_bits().to_le_bytes());
        }
    }
}
