//! One small number for every character, that says all the analyzer asks about
//! it, and what NFKC turns characters into.

use std::collections::{BTreeMap, HashMap};

use unicode_normalization::char::{canonical_combining_class, compose, decompose_canonical, decompose_compatible};
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::{IsNormalized, UnicodeNormalization, is_nfkc_quick};
use unicode_segmentation::UnicodeSegmentation;

use crate::segmentation_tables::{emoji, grapheme, word};

const PAGE: usize = 256;

pub fn print() {
    println!("/// Made by generate/run.sh from the Rust engine's own Unicode crates. Don't edit.");
    println!("namespace search\n");
    versions();
    kinds();
    latin_bases();
    decompositions();
    compositions();
    classes();
}

/// An index's settings name these, so that a program with others knows.
fn versions() {
    let words = unicode_segmentation::UNICODE_VERSION;
    let nfkc = unicode_normalization::UNICODE_VERSION;
    let letters = char::UNICODE_VERSION;
    println!("/// The versions of Unicode the tables come from.");
    println!("const UNICODE: Unicode = Unicode {{");
    println!("    words: [{}, {}, {}]", words.0, words.1, words.2);
    println!("    nfkc: [{}, {}, {}]", nfkc.0, nfkc.1, nfkc.2);
    println!("    letters: [{}, {}, {}]\n}}\n", letters.0, letters.1, letters.2);
}

fn all_chars() -> impl Iterator<Item = char> {
    (0..=0x10FFFF).filter_map(char::from_u32)
}

/// What the analyzer asks about a character, packed: see `Kind` in unicode.blood.
fn kind(c: char) -> (u32, i32) {
    let class = word_class(c);
    let letter = c.is_alphanumeric() || is_combining_mark(c);
    let in_word = c.to_string().unicode_words().next().is_some();
    let settled = canonical_combining_class(c) == 0 && is_nfkc_quick([c].into_iter()) == IsNormalized::Yes;
    use grapheme::GraphemeCat::*;
    let extends = matches!(grapheme::grapheme_category(c).2, GC_Extend | GC_SpacingMark | GC_ZWJ);
    let pictograph = matches!(emoji::emoji_category(c).2, emoji::EmojiCat::EC_Extended_Pictographic);
    let unspaced = letter && is_unspaced(c);
    let flags = [letter, in_word, is_combining_mark(c), settled, extends, pictograph, unspaced];
    let packed = flags.iter().enumerate().fold(class, |packed, (at, flag)| packed | u32::from(*flag) << (5 + at));
    let mut lower = c.to_lowercase();
    // Only İ gives two, and the second is a mark that folding drops anyway.
    let first = lower.next().unwrap_or(c);
    (packed, first as i32 - c as i32)
}

/// Written without spaces between words, as `script` in analyzer.rs has it.
fn is_unspaced(c: char) -> bool {
    matches!(c as u32,
        0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x3040..=0x30FF | 0x31F0..=0x31FF
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3134F)
}

fn word_class(c: char) -> u32 {
    use word::WordCat::*;
    match word::word_category(c).2 {
        WC_Any => 0,
        WC_ALetter => 1,
        WC_Hebrew_Letter => 2,
        WC_Numeric => 3,
        WC_Katakana => 4,
        WC_ExtendNumLet => 5,
        WC_MidLetter => 6,
        WC_MidNumLet => 7,
        WC_MidNum => 8,
        WC_Single_Quote => 9,
        WC_Double_Quote => 10,
        WC_Extend => 11,
        WC_Format => 12,
        WC_ZWJ => 13,
        WC_CR => 14,
        WC_LF => 15,
        WC_Newline => 16,
        WC_WSegSpace => 17,
        WC_Regional_Indicator => 18,
    }
}

fn kinds() {
    let mut numbers: BTreeMap<(u32, i32), usize> = BTreeMap::new();
    let mut found: Vec<(u32, i32)> = Vec::new();
    let mut of_char = vec![0_u8; 0x110000];
    // the commonest kind, of what is no letter at all, is number 0
    for c in std::iter::once('\u{10FFFF}').chain(all_chars()) {
        let kind = kind(c);
        let number = *numbers.entry(kind).or_insert_with(|| {
            found.push(kind);
            found.len() - 1
        });
        of_char[c as usize] = u8::try_from(number).expect("at most 256 kinds");
    }
    let mut pages: Vec<u8> = Vec::new();
    let mut blocks: Vec<&[u8]> = Vec::new();
    let mut placed: HashMap<&[u8], u8> = HashMap::new();
    for block in of_char.chunks(PAGE) {
        let at = *placed.entry(block).or_insert_with(|| {
            blocks.push(block);
            u8::try_from(blocks.len() - 1).expect("at most 256 blocks")
        });
        pages.push(at);
    }
    eprintln!("{} kinds, {} blocks", found.len(), blocks.len());
    bytes("The block of each 256 characters.", "KIND_PAGES", &pages);
    bytes("The kind of each character of a block.", "KIND_BLOCKS", &blocks.concat());
    numbers_of("What each kind is, packed as `Kind` reads it.", "KINDS", "u32", found.iter().map(|kind| kind.0.into()));
    numbers_of("What to add to a character for its lower case.", "LOWER", "i32", found.iter().map(|kind| kind.1.into()));
}

/// A Latin letter without its accents.
fn latin_bases() {
    let base = |code: u32| {
        let c = char::from_u32(code).expect("a letter");
        let kept: Vec<char> = std::iter::once(c).nfd().filter(|c| !is_combining_mark(*c)).collect();
        assert_eq!(kept.len(), 1, "{c:?}");
        i64::from(kept[0] as u32)
    };
    numbers_of("U+0080 to U+024F without accents.", "LATIN_BASES", "u32", (0x80..=0x24F).map(base));
    numbers_of("U+1E00 to U+1EFF without accents.", "LATIN_MORE_BASES", "u32", (0x1E00..=0x1EFF).map(base));
}

/// NFKC's full decompositions, Hangul left out: it goes by arithmetic.
fn decompositions() {
    let mut places = Vec::new();
    let mut scalars: Vec<i64> = Vec::new();
    for c in all_chars().filter(|c| !('\u{AC00}'..='\u{D7A3}').contains(c)) {
        let mut into = Vec::new();
        decompose_compatible(c, |part| into.push(i64::from(part as u32)));
        if into != [i64::from(c as u32)] {
            places.push((c as i64) << 32 | (scalars.len() as i64) << 8 | into.len() as i64);
            scalars.extend(into);
        }
    }
    numbers_of("A character << 32 | where its parts start << 8 | how many.", "DECOMPOSED", "u64", places);
    numbers_of("The parts themselves.", "PARTS", "u32", scalars);
}

fn compositions() {
    let mut pairs = Vec::new();
    for c in all_chars().filter(|c| !('\u{AC00}'..='\u{D7A3}').contains(c)) {
        let mut parts = Vec::new();
        decompose_canonical(c, |part| parts.push(part));
        // the first of a pair may itself be composed: ế is ê and an acute
        for split in 1..parts.len() {
            let first: String = parts[..split].iter().collect::<String>().nfc().collect();
            let mut first = first.chars();
            if let (Some(a), None, 1) = (first.next(), first.next(), parts.len() - split)
                && compose(a, parts[split]) == Some(c)
            {
                pairs.push((a as i64) << 42 | (parts[split] as i64) << 21 | c as i64);
            }
        }
    }
    pairs.sort_unstable();
    numbers_of("Two characters that make a third: a << 42 | b << 21 | c.", "COMPOSED", "u64", pairs);
}

fn classes() {
    let mut runs: Vec<(u32, u32, u8)> = Vec::new();
    for c in all_chars() {
        let class = canonical_combining_class(c);
        match runs.last_mut() {
            _ if class == 0 => {}
            Some(run) if run.2 == class && run.0 + run.1 == c as u32 => run.1 += 1,
            _ => runs.push((c as u32, 1, class)),
        }
    }
    let packed = runs.iter().map(|(from, len, class)| i64::from(*from) << 32 | i64::from(*len) << 8 | i64::from(*class));
    numbers_of("Marks by their order: first << 32 | how many << 8 | class.", "MARK_CLASSES", "u64", packed);
}

fn numbers_of(about: &str, name: &str, of: &str, values: impl IntoIterator<Item = i64>) {
    let values: Vec<i64> = values.into_iter().collect();
    let list: Vec<String> = values.iter().map(i64::to_string).collect();
    println!("/// {about}\npriv const {name}: [{of}; {}] = [{}]\n", values.len(), list.join(", "));
}

fn bytes(about: &str, name: &str, values: &[u8]) {
    let text: String = values.iter().map(|byte| format!("\\x{byte:02x}")).collect();
    println!("/// {about}\npriv const {name}: [u8; {}] = b\"{text}\"\n", values.len());
}
