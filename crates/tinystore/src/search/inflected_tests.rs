//! A Latin word an index holds nowhere as written, read as the forms of it
//! the index holds: the words of one English stem, what a search makes of
//! them, and what stays as it was.

use std::time::{Duration, Instant};

use super::*;
use crate::Store;
use crate::search::fixture::{Random, fixture};
use crate::search::read::checked;
use crate::search::{Found, Index, maintain};
use crate::typos::Dictionary;

fn by_stem(words: &[&str]) -> ByStem {
    ByStem::new(&words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>())
}

/// An index of documents that are each their own text, numbered from 1.
fn notes(store: &Store, name: &str, texts: &[&str]) -> Index<String> {
    let index = store.index::<String>(name).open().unwrap();
    set(&index, texts);
    index
}

fn set(index: &Index<String>, texts: &[&str]) {
    for (id, text) in (1..).zip(texts) {
        index.set(id, &(*text).to_owned()).unwrap();
    }
}

/// The documents found, in their ids' order, and the text read.
fn read(found: Found<String>) -> (Vec<String>, Option<String>) {
    let mut ids: Vec<String> = found.hits.into_iter().map(|hit| hit.id).collect();
    ids.sort_unstable();
    (ids, found.corrected)
}

fn hits(ids: &[&str], corrected: Option<&str>) -> (Vec<String>, Option<String>) {
    (ids.iter().map(|id| (*id).to_owned()).collect(), corrected.map(str::to_owned))
}

#[test]
fn a_words_forms_are_the_other_words_of_its_stem() {
    let words = by_stem(&["pears", "pearl", "run", "running", "runway", "cities", "box", "die", "cat", "car", "x1"]);
    assert_eq!(words.forms("pear"), ["pears"]);
    assert_eq!(words.forms("runs"), ["run", "running"]);
    assert_eq!(words.forms("running"), ["run"], "never itself");
    assert_eq!(words.forms("city"), ["cities"], "a stem that changes the word's last letter");
    assert_eq!(words.forms("dying"), ["die"], "and one that changes two");
    assert_eq!(words.forms("boxes"), ["box"]);
    assert_eq!(words.forms("cats"), ["cat"], "a short word is never another near it");
    for none in ["x1s", "x", "", "кошка", "zebra"] {
        assert!(words.forms(none).is_empty(), "{none:?}");
    }
}

#[test]
fn every_word_comes_back_from_its_key() {
    let stemmer = Stemmer::create(Algorithm::English);
    let mut random = Random::new(91);
    let endings = ["", "s", "es", "ies", "y", "ed", "ing", "ying", "ization", "ational", "ly", "ness", "fulness", "e"];
    for _ in 0..20_000 {
        let letters = 1 + random.below(6);
        let start: String = (0..letters).map(|_| char::from(b'a' + random.below(26) as u8)).collect();
        let word = format!("{start}{}", endings[random.below(endings.len() as u64) as usize]);
        let stem = stemmer.stem(&word).into_owned();
        assert_eq!(word_of(&stem, &key(&stem, &word)), Some(word), "{stem}");
    }
}

// contract: SRCH-32
#[test]
fn a_word_held_in_another_form_alone_is_found_by_it_and_corrected_says_nothing() {
    let fixture = fixture();
    let shop = notes(&fixture.store, "shop", &["green pears", "a box of figs", "two cities", "run", "cats"]);
    let found = |text: &str| read(checked(|| shop.search(text).run()).unwrap());
    for (text, id) in [("pear", "1"), ("boxes", "2"), ("fig", "2"), ("city", "3"), ("Running", "4"), ("cat", "5")] {
        assert_eq!(found(text), hits(&[id], None), "{text}");
    }
    assert_eq!(found("car"), hits(&[], None), "a near word is no form");
    assert_eq!(found("pear cat"), hits(&["1", "5"], None), "each word on its own");
    assert_eq!(found("grene pear"), hits(&["1"], Some("green pear")), "only what was misspelt is corrected");
}

// contract: SRCH-32
#[test]
fn a_word_that_matches_as_written_reads_no_other_form() {
    let fixture = fixture();
    let shop = notes(&fixture.store, "shop", &["one pear", "two pears", "pears and pears"]);
    let found = |text: &str| read(checked(|| shop.search(text).run()).unwrap());
    assert_eq!(found("pear"), hits(&["1"], None));
    assert_eq!(found("pears"), hits(&["2", "3"], None));
    shop.delete("1").unwrap();
    maintain(&fixture.store).unwrap();
    assert_eq!(found("pear"), hits(&["2", "3"], None), "once no document holds it");
}

// contract: SRCH-32
#[test]
fn a_form_is_read_before_a_nearer_word_and_one_gone_since_is_not() {
    let fixture = fixture();
    let shop = notes(&fixture.store, "shop", &["pear", "years", "years ago", "bears"]);
    let found = |text: &str| read(checked(|| shop.search(text).run()).unwrap());
    assert_eq!(found("pears"), hits(&["1"], None), "years is as near, and held more");
    shop.delete("1").unwrap();
    assert_eq!(found("pears"), hits(&["2", "3"], Some("years")), "a typo once its form is gone");
}

// contract: SRCH-32
// contract: SRCH-01
#[test]
fn a_word_held_in_several_forms_finds_each_and_scores_as_every_posting_does() {
    let fixture = fixture();
    let index = notes(&fixture.store, "notes", &["it connects", "connected", "a connection", "nothing"]);
    let found = checked(|| index.search("connecting").total().run()).unwrap();
    assert_eq!(found.total.unwrap().count, 3);
    assert_eq!(read(found), hits(&["1", "2", "3"], None));
    let twice = checked(|| index.search("connecting connected").run()).unwrap();
    let once = checked(|| index.search("connecting").run()).unwrap();
    assert_eq!(twice.hits, once.hits, "a word asked for and read as a form counts once");
    let random = fixture.store.index::<String>("random").open().unwrap();
    let mut numbers = Random::new(12);
    let words = ["paints", "painted", "painting", "stone", "stones", "water", "waters", "red"];
    let texts: Vec<String> =
        (0..3000).map(|_| (0..6).map(|_| words[numbers.skewed(8) as usize]).collect::<Vec<_>>().join(" ")).collect();
    random.set_many(texts[..1000].iter().enumerate()).unwrap();
    random.set_many(texts[1000..2000].iter().enumerate().map(|(id, text)| (id + 1000, text))).unwrap();
    maintain(&fixture.store).unwrap();
    for (id, text) in (2000..).zip(&texts[2000..]) {
        random.set(id, text).unwrap();
    }
    for text in ["paint", "paint watered", "paints paint reds"] {
        assert_eq!(checked(|| random.search(text).run()).unwrap().hits.len(), 10, "{text}");
        assert_eq!(checked(|| random.search(text).prefix_every().run()).unwrap().hits.len(), 10, "{text}");
    }
}

// contract: SRCH-32
#[test]
fn an_index_without_typo_tolerance_reads_words_as_written_alone() {
    let fixture = fixture();
    let strict = fixture.store.index::<String>("parts").typo_tolerance(false).open().unwrap();
    set(&strict, &["green pears"]);
    assert_eq!(read(strict.search("pear").run().unwrap()), hits(&[], None));
    let codes = notes(&fixture.store, "codes", &["x1s"]);
    assert_eq!(read(codes.search("x1").run().unwrap()), hits(&[], None), "a word with a digit has no form");
}

// contract: SRCH-32
#[test]
fn a_last_word_that_begins_others_is_a_prefix_and_one_that_begins_none_is_read_by_its_forms() {
    let fixture = fixture();
    let index = notes(&fixture.store, "notes", &["pears", "pearl", "box", "boxer", "stories"]);
    let found = |text: &str| read(checked(|| index.search(text).prefix().run()).unwrap());
    assert_eq!(found("pear"), hits(&["1", "2"], None));
    let begun = checked(|| index.search("pear").prefix().run()).unwrap();
    assert_eq!(begun.hits[0].score, begun.hits[1].score, "pears is a word begun, as pearl is, and no form beside it");
    assert_eq!(found("boxes"), hits(&["3"], None), "its form is whole, and begins no other");
    assert_eq!(found("story"), hits(&["5"], None));
    let every = read(checked(|| index.search("boxes pea").prefix_every().run()).unwrap());
    assert_eq!(every, hits(&["1", "2", "3"], None));
}

// contract: SRCH-12
// contract: SRCH-32
#[test]
fn a_piece_held_in_another_form_is_read_in_no_other_layout_and_a_reading_may_be_held_so() {
    let fixture = fixture();
    let index = fixture.store.index::<String>("mixed").layouts(["ru", "en"]).open().unwrap();
    // `cats` on the ЙЦУКЕН layout types `сфеы`, and `cat` types `сфе`
    set(&index, &["cats", "сфе", "two cities"]);
    let found = |text: &str| read(checked(|| index.search(text).run()).unwrap());
    assert_eq!(found("cat"), hits(&["1"], None));
    assert_eq!(found("сшен"), hits(&["3"], Some("city")), "the layout is corrected, and its form is not");
}

// contract: SRCH-14
// contract: SRCH-22
// contract: SRCH-32
#[test]
fn matches_and_snippets_mark_the_form_found_beside_the_word_asked() {
    let fixture = fixture();
    let index = notes(&fixture.store, "notes", &["Ripe green Pears, boxed"]);
    let found = checked(|| index.search("red pear").matches().snippet("", 6).run()).unwrap();
    let hit = &found.hits[0];
    assert_eq!(hit.matches.len(), 1);
    assert_eq!((&hit.value[hit.matches[0].at.clone()], hit.matches[0].word.as_str()), ("Pears", "pear"));
    let snippet = hit.snippet.as_ref().unwrap();
    assert_eq!(&snippet.text[snippet.marks[0].clone()], "Pears");
}

// contract: SRCH-23
// contract: SRCH-32
#[test]
fn a_form_of_a_short_form_finds_its_phrase_and_a_phrase_stands_as_it_was_given() {
    let fixture = fixture();
    let open = fixture.store.index::<String>("rooms").synonyms([("lab", "computer room")]);
    let index = open.open().unwrap();
    set(&index, &["the computer room", "a lab", "computers, rooms"]);
    let found = |text: &str| checked(|| index.search(text).matches().run()).unwrap();
    let labs = found("labs");
    let first = labs.hits.iter().find(|hit| hit.id == "1").unwrap();
    assert_eq!(&first.value[first.matches[0].at.clone()], "computer room");
    assert_eq!(read(labs), hits(&["1", "2"], None), "3 holds no phrase of the index's words");
}

/// Words that begin alike, `most` of them, and a few of one stem among them.
fn beginning_alike(most: u64) -> Vec<String> {
    let mut random = Random::new(5);
    let mut letters = || -> String { (0..6).map(|_| char::from(b'a' + random.below(26) as u8)).collect() };
    let filler = (0..most).map(|_| format!("cat{}", letters()));
    filler.chain(["cat", "cats", "catting"].map(str::to_owned)).collect()
}

#[test]
fn a_form_is_found_among_any_number_of_words_that_begin_as_it_does() {
    let words = ByStem::new(&beginning_alike(30_000));
    assert_eq!(words.forms("catted"), ["cat", "cats", "catting"]);
    let many: Vec<String> = ["ing", "ings", "ed", "s", "er"].map(|ending| format!("paint{ending}")).to_vec();
    assert!(ByStem::new(&many).forms("paint").len() <= MOST_LOOKED_AT);
}

/// What the words by their stem add to a dictionary of 300,000 that begin
/// alike, and how long a word's forms take among them beside its nearest.
/// Run by hand:
/// `cargo test -p tinystore --release --lib forms_among_words -- --ignored --nocapture`.
#[test]
#[ignore = "a timing, run by hand"]
fn forms_among_words_that_begin_alike_take() {
    for most in [3_000, 30_000, 300_000] {
        let words = beginning_alike(most);
        let took = |run: &dyn Fn()| {
            let mut passes: Vec<Duration> = (0..5)
                .map(|_| {
                    let started = Instant::now();
                    run();
                    started.elapsed()
                })
                .collect();
            passes.sort_unstable();
            passes[2]
        };
        let by_stem = ByStem::new(&words);
        let nearest = Dictionary::new(&words);
        nearest.within("cattle", 1);
        eprintln!(
            "{most} words: built {:?} beside {:?}, {} bytes; a word's forms {:?} beside its nearest {:?}",
            took(&|| drop(ByStem::new(&words))),
            took(&|| drop(Dictionary::new(&words))),
            by_stem.0.as_fst().as_bytes().len(),
            took(&|| (0..1000).for_each(|_| drop(std::hint::black_box(by_stem.forms("catted"))))) / 1000,
            took(&|| (0..20).for_each(|_| drop(std::hint::black_box(nearest.within("cattle", 1))))) / 20,
        );
    }
}
