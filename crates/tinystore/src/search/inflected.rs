//! An index's Latin words by their English stem, so that a word a search
//! finds nowhere as written is read as the forms the index does hold:
//! `pear` as `pears`, `running` as `run`.
//!
//! The stems are in no document's postings: search-plan measured English
//! words as written above their stems, so a stem only leads from a word
//! that found nothing to those written otherwise.
//!
//! ```text
//! the word    its stem    its key: the stem, a 0, how many of the stem's letters go, what follows
//! pears       pear        pear  0 0 s
//! pear        pear        pear  0 0
//! cities      citi        citi  0 0 es
//! city        citi        citi  0 1 y
//! ```
//!
//! The words of one stem are one range of the keys, read without meeting
//! another however many words begin alike, and written against their stem
//! they share their endings in the set.

use fst::{IntoStreamer, Set, Streamer};
use rust_stemmers::{Algorithm, Stemmer};

/// The words of one stem looked at, more than any English stem has.
const MOST_LOOKED_AT: usize = 64;
/// What ends a stem in a key: no letter, and below every one.
const END: u8 = 0;

pub(crate) struct ByStem(Set<Vec<u8>>);

impl ByStem {
    pub(crate) fn new<'w>(words: impl IntoIterator<Item = &'w String>) -> ByStem {
        let stemmer = Stemmer::create(Algorithm::English);
        let words = words.into_iter().filter(|word| has_forms(word));
        let mut keys: Vec<Vec<u8>> = words.map(|word| key(&stemmer.stem(word), word)).collect();
        keys.sort_unstable();
        keys.dedup();
        ByStem(Set::from_iter(keys).expect("sorted and deduplicated keys build a set"))
    }

    /// The other words of `word`'s stem, in their order.
    pub(crate) fn forms(&self, word: &str) -> Vec<String> {
        if !has_forms(word) {
            return Vec::new();
        }
        let stem = Stemmer::create(Algorithm::English).stem(word).into_owned();
        let bounds = [END, END + 1].map(|end| [stem.as_bytes(), &[end]].concat());
        let mut keys = self.0.range().ge(&bounds[0]).lt(&bounds[1]).into_stream();
        let mut forms = Vec::new();
        for _ in 0..MOST_LOOKED_AT {
            let Some(key) = keys.next() else { break };
            forms.extend(word_of(&stem, key).filter(|form| form != word));
        }
        forms
    }
}

/// Whether a word is one English may write otherwise: of its letters alone,
/// since a code with a digit, `x1s`, is no form of another, and of two or
/// more.
pub(crate) fn has_forms(word: &str) -> bool {
    word.len() > 1 && word.bytes().all(|byte| byte.is_ascii_lowercase())
}

/// A word's key among those of its stem. A stem changes a word's last
/// letters alone, so few of its own go.
fn key(stem: &str, word: &str) -> Vec<u8> {
    let shared = stem.bytes().zip(word.bytes()).take_while(|(a, b)| a == b).count();
    [stem.as_bytes(), &[END, (stem.len() - shared) as u8], &word.as_bytes()[shared..]].concat()
}

/// The word [`key`] wrote.
fn word_of(stem: &str, key: &[u8]) -> Option<String> {
    let (&gone, ending) = key.get(stem.len() + 1..)?.split_first()?;
    let kept = stem.get(..stem.len().checked_sub(usize::from(gone))?)?;
    Some(format!("{kept}{}", std::str::from_utf8(ending).ok()?))
}

#[cfg(test)]
#[path = "inflected_tests.rs"]
mod tests;
