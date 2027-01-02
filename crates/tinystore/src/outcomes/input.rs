//! What an answer is made from, as the digest kept beside the answer: a
//! request's body, the pages and the style of a book. Two inputs are one when
//! their JSON says the same, whatever the language and the release wrote it.
//!
//! | In the JSON                                          | In the digest                             |
//! |------------------------------------------------------|-------------------------------------------|
//! | `null`, `true`, `false`                              | `n`, `t`, `f`                             |
//! | a whole number an `i64` or a `u64` holds, `1`, `1.0` | `i1;`                                     |
//! | another number                                       | `d` and its double's 16 hex digits, `;`   |
//! | text                                                 | `s`, its bytes' count, `:`, its UTF-8     |
//! | a list                                               | `[`, each item, `]`                       |
//! | a map                                                | `{`, each key as text and its value, `}`  |
//!
//! A map's keys go in the order of their bytes, so their order in the program
//! does not matter. `-0` is `0`, as JavaScript writes it, and a whole number
//! past 64 bits is its nearest double, as a parser that has no other reads it.
//! Bytes are the list of their numbers. This layout is kept for good: a digest
//! in a file of an earlier release is compared with one taken now.

use serde::Serialize;
use serde_json::{Map, Number, Value};
use sha2::{Digest, Sha256};

use crate::{Error, Result};

/// What every digest starts with, so that it is no other digest of the store.
const DOMAIN: &[u8] = b"tinystore input 1\n";

/// The digest of an input.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Input([u8; Input::BYTES]);

impl Input {
    pub(crate) const BYTES: usize = 32;

    /// The digest of a value of the program's, by the JSON serde makes of it.
    pub(crate) fn of(value: &(impl Serialize + ?Sized)) -> Result<Input> {
        let json = serde_json::to_vec(value).map_err(|error| not_json(&error))?;
        Input::of_json(&json)
    }

    /// The digest of an input as a client sends it, its JSON.
    pub(crate) fn of_json(json: &[u8]) -> Result<Input> {
        let value: Value = serde_json::from_slice(json).map_err(|error| not_json(&error))?;
        let mut hash = Sha256::new_with_prefix(DOMAIN);
        add(&mut hash, &value);
        Ok(Input(hash.finalize().into()))
    }

    /// A digest as a file keeps it.
    pub(crate) fn kept(bytes: &[u8]) -> Result<Input> {
        let digest =
            bytes.try_into().map_err(|_| Error::corrupt(format!("an input's digest of {} bytes", bytes.len())));
        digest.map(Input)
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Input({:02x}{:02x}…)", self.0[0], self.0[1])
    }
}

fn not_json(error: &serde_json::Error) -> Error {
    Error::invalid(format!("an input that is not JSON: {error}"))
}

fn add(hash: &mut Sha256, value: &Value) {
    match value {
        Value::Null => hash.update(b"n"),
        Value::Bool(true) => hash.update(b"t"),
        Value::Bool(false) => hash.update(b"f"),
        Value::Number(number) => add_number(hash, number),
        Value::String(text) => add_text(hash, text),
        Value::Array(items) => {
            hash.update(b"[");
            items.iter().for_each(|item| add(hash, item));
            hash.update(b"]");
        }
        Value::Object(fields) => add_fields(hash, fields),
    }
}

/// A map's keys in the order of their bytes: serde_json keeps them so unless
/// another crate of the program turns its `preserve_order` on.
fn add_fields(hash: &mut Sha256, fields: &Map<String, Value>) {
    let mut fields: Vec<_> = fields.iter().collect();
    fields.sort_unstable_by_key(|(name, _)| *name);
    hash.update(b"{");
    for (name, value) in fields {
        add_text(hash, name);
        add(hash, value);
    }
    hash.update(b"}");
}

fn add_text(hash: &mut Sha256, text: &str) {
    hash.update(format!("s{}:", text.len()));
    hash.update(text);
}

fn add_number(hash: &mut Sha256, number: &Number) {
    let whole = number.as_i64().map(i128::from).or_else(|| number.as_u64().map(i128::from));
    let double = number.as_f64().unwrap_or(f64::NAN);
    match whole.or_else(|| whole_double(double)) {
        Some(whole) => hash.update(format!("i{whole};")),
        None => hash.update(format!("d{:016x};", double.to_bits())),
    }
}

/// The integer a double is, when it is one 64 bits hold: `1.0` and `1` are one
/// number, which JavaScript writes one way and Python two.
fn whole_double(double: f64) -> Option<i128> {
    let held = (-9_223_372_036_854_775_808.0..18_446_744_073_709_551_616.0).contains(&double);
    (held && double.fract() == 0.0).then_some(double as i128)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn digest(json: &str) -> Input {
        Input::of_json(json.as_bytes()).unwrap()
    }

    // contract: KV-31
    #[test]
    fn inputs_that_say_the_same_have_one_digest() {
        let same = [
            (r#"{"a":1,"b":[true,null]}"#, r#" { "b" : [ true , null ], "a" : 1 } "#),
            ("1", "1.0"),
            ("-0.0", "0"),
            ("1e3", "1000"),
            ("100000000000000000000", "1e20"),
            (r#""\u00e9""#, r#""é""#),
        ];
        for (one, other) in same {
            assert_eq!(digest(one), digest(other), "{one} and {other}");
        }
        assert_eq!(Input::of(&json!({ "a": 0.1f32 })).unwrap(), digest(&format!(r#"{{"a":{}}}"#, f64::from(0.1f32))));
        assert_eq!(Input::of(&0.1f32).unwrap(), digest("0.1"), "a float is the text it writes");
        assert_eq!(Input::of(b"hi".as_slice()).unwrap(), digest("[104,105]"), "bytes are their numbers");
    }

    // contract: KV-31
    #[test]
    fn inputs_that_differ_have_two() {
        let other = [
            ("1", r#""1""#),
            ("null", "false"),
            ("[1,2]", "[2,1]"),
            ("[[1],2]", "[1,[2]]"),
            (r#"["ab","c"]"#, r#"["a","bc"]"#),
            (r#"{"a":null}"#, "{}"),
            ("9007199254740993", "9007199254740992"),
            ("0.1", "0.2"),
        ];
        for (one, other) in other {
            assert_ne!(digest(one), digest(other), "{one} and {other}");
        }
    }

    /// The digest a file of any earlier release holds: its layout never moves.
    // contract: KV-31
    #[test]
    fn a_digest_is_the_same_in_every_release() {
        let text = concat!(
            "tinystore input 1\n",
            "{s5:pagesi12;s5:scaled3ff8000000000000;s5:style{s4:dark",
            "t",
            "s4:names4:mono}s4:tags[s2:é",
            "n]}"
        );
        let input = digest(r#"{"style":{"name":"mono","dark":true},"pages":12,"scale":1.5,"tags":["é",null]}"#);
        assert_eq!(input.bytes(), Sha256::digest(text).as_slice());
    }

    #[test]
    fn what_is_not_json_is_refused() {
        assert_eq!(Input::of_json(b"{a:1}").unwrap_err().kind(), crate::ErrorKind::Invalid);
        assert_eq!(Input::kept(&[1, 2]).unwrap_err().kind(), crate::ErrorKind::Corrupt);
    }
}
