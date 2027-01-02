//! A search, in one snapshot of search.db: the index's statistics, its
//! words' keys, their lists from their pieces in each segment, the best of them,
//! the best of its vectors, the two summed, and the hits' values.
//!
//! The read lasts the whole search rather than fetching its bytes alone:
//! which block a search opens next depends on the scores of those it opened,
//! and the blocks' bounds skip most of them. A search's statements are
//! point and short range reads, and search-compact measured them at 14–16
//! ms at p99 over a million documents, so the read stays as short. A search
//! by a vector reads every code of the index in it, a scan whose work is the
//! fetch itself.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::ops::Range;
use std::sync::Arc;

use rusqlite::blob::Blob;
use rusqlite::{Connection, MAIN_DB, OptionalExtension};

use super::aliases;
use super::analyzer::{self, Word};
use super::clusters::{self, Phase, Probe};
use super::correct::Corrector;
use super::execute::{Fetch, List, best, best_of, count, held_by_all};
use super::filter::{self, Docs, Reader};
use super::hybrid::{self, HALF};
use super::index::Total;
use super::inflected::has_forms;
use super::kept::{Chunk, Gone, Kept, KeptPiece, Listed, Moment, NORMS};
use super::layouts;
use super::legacy;
use super::matches::{Ask, Sought};
use super::packed::{self, Directory};
use super::postings::Posting;
use super::score::{PREFIXED, Part, average, idf, score};
use super::segments::{self, Segment};
use super::settings::Settings;
use super::vectors::{self, Among, Question, Scan};
use crate::sqlite::sql_error;
use crate::sync::lock;
use crate::{Error, Memory, Result};

const READ_INDEX: &str =
    "select documents, normed, gone_version, words_version, lists_version from _tinystore_search_indexes where id = ?1";
const READ_PARTS: &str = "select part, tokens from _tinystore_search_parts where index_id = ?1";
const FIND_KEY: &str =
    "select id, documents from _tinystore_search_keys where index_id = ?1 and part = ?2 and term = ?3";
/// The words of a part that start with a prefix and are longer, between
/// `?3` and `?4`, the most held first: a range of the keys' index by term,
/// read to its end, since how many documents hold a word is no order that
/// index keeps. A word only segments not folded hold counts none in its
/// row, and comes after those whose rows count them.
const FIND_PREFIXED: &str = "select id, documents, term from _tinystore_search_keys as k
    where index_id = ?1 and part = ?2 and term > ?3 and term < ?4 and (documents > 0 or exists (select 1
        from _tinystore_search_segments as s join _tinystore_search_pieces as p on p.segment = s.id and p.key = k.id
        where s.index_id = ?1 and s.folded = 0))
    order by documents desc, term limit cast(?5 as integer)";
const BEGINS_A_WORD: &str = "select exists (select 1 from _tinystore_search_keys as k
    where index_id = ?1 and part = ?2 and term > ?3 and term < ?4 and (documents > 0 or exists (select 1
        from _tinystore_search_segments as s join _tinystore_search_pieces as p on p.segment = s.id and p.key = k.id
        where s.index_id = ?1 and s.folded = 0)))";
const RUNS: &CStr = c"_tinystore_search_runs";
const BLOCKS: &CStr = c"blocks";
const READ_HIT: &str = "select id, value from _tinystore_search_docs where index_id = ?1 and doc = ?2";

/// The words a prefix is read as in a field at most, those most documents
/// hold: each one's postings are read whole before the search scores.
const MOST_PREFIXED: usize = 64;
/// The letters a word needs before a `prefix` search reads it as the start
/// of others: one letter would read every word that starts with it.
const LEAST_PREFIX: usize = 2;
/// The words a search that reads every word as a prefix reads so at most:
/// each one reads the postings of up to 64 words in each field.
const MOST_PREFIXES: usize = 8;
/// The forms a word held nowhere as written is read as at most, those most
/// documents hold: each is a key more in every field.
const MOST_FORMS: usize = 8;
/// A filter that passes no more than one document in this many of an
/// index's has them scored alone, rather than crossed out of a search of
/// every one; a search by a vector reads their codes by their numbers
/// rather than scanning every code. Over 100,000 documents, searches by
/// words took as long both ways at 1 in 32 and by a vector between 1 in 2
/// and 1 in 8 (`where_a_filter_is_scored_alone_takes` in `search::index`).
const NARROW_WORDS: u64 = 32;
const NARROW_VECTORS: u64 = 4;
/// The documents a total counts exactly: past it a total says only that
/// there are more, as Lucene's stops at a thousand, and the walk stops.
const MOST_COUNTED: usize = 10_000;

/// A search's text as the analyzer normalized it, its words found in it,
/// its vector, how it combines the two if it says, and the hits it asks for.
#[derive(Clone, Debug)]
pub(crate) struct Query {
    pub(crate) normal: String,
    pub(crate) words: Vec<Word>,
    /// Those of its words the index holds nowhere as written, by their
    /// places, each with the forms of it the index holds, which the search
    /// reads in its place. Its own text stays the query's.
    pub(crate) inflected: HashMap<usize, Vec<Word>>,
    pub(crate) vector: Option<Question>,
    pub(crate) vector_weight: Option<f64>,
    pub(crate) rerank: bool,
    /// The least cosine a document's vector has for the search's vector to
    /// find it.
    pub(crate) min_similarity: Option<f64>,
    /// Which words the search asks read as the start of others too, as
    /// [`prefixes`] reads them.
    pub(crate) prefix: Prefix,
    /// What the search asks of its hits' matches, when it asks where they
    /// matched.
    pub(crate) matches: Option<Ask>,
    pub(crate) filter: Option<filter::Asked>,
    /// Whether it counts what it finds too, as [`total`] counts.
    pub(crate) total: bool,
    pub(crate) offset: usize,
    pub(crate) limit: usize,
}

impl Query {
    /// What the word at `at` is read as: itself, or the forms of it the
    /// index holds where it holds none as written.
    fn read_as(&self, at: usize) -> &[Word] {
        self.inflected.get(&at).map_or(std::slice::from_ref(&self.words[at]), Vec::as_slice)
    }
}

/// Which of a search's words it reads as the start of others too.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Prefix {
    /// None: each word is whole.
    #[default]
    Whole,
    /// The last, while it may still be being typed.
    Last,
    /// Every word of two letters or more, the first eight, whatever follows
    /// it, as a reader who begins each word types: `лин алг`. A document
    /// that holds a word for each comes before one that does not.
    Every,
}

/// A query of an index, and what the index keeps for it.
#[derive(Debug)]
pub(crate) struct Asked<'a> {
    pub(crate) index: i64,
    pub(crate) settings: &'a Settings,
    pub(crate) kept: &'a Kept,
    pub(crate) memory: &'a Arc<Memory>,
    pub(crate) query: Query,
}

/// What a search found, and the search's text as it was read, when a word
/// was read as another.
#[derive(Debug)]
pub(crate) struct Answer {
    pub(crate) hits: Vec<Ranked>,
    pub(crate) corrected: Option<String>,
    /// The index's words changed since its dictionary was built.
    pub(crate) behind: bool,
    /// What the hits' matches are read against after the read, when the
    /// search asks where they matched and found them by its words.
    pub(crate) sought: Option<Sought>,
    /// How many it finds, when it asked.
    pub(crate) total: Option<Total>,
}

/// A document a search answers: its id, value as JSON and score, the score
/// its words gave it where they found it, and its vector's cosine with the
/// search's where both have one.
#[derive(Debug)]
pub(crate) struct Ranked {
    pub(crate) id: String,
    pub(crate) value: Vec<u8>,
    /// The document's aliases, each the alias and its field's path, read
    /// only for a search that asks where its hits matched.
    pub(crate) aliases: Vec<(String, String)>,
    pub(crate) score: f64,
    pub(crate) text_score: Option<f64>,
    pub(crate) similarity: Option<f64>,
}

/// What each half of a search gave the documents it found.
#[derive(Default)]
struct Halves {
    words: HashMap<u32, f64>,
    cosines: HashMap<u32, f64>,
}

impl Halves {
    /// Keeps what the words found, and hands it on.
    fn words(&mut self, found: Vec<(f64, u32)>) -> Vec<(f64, u32)> {
        self.words.extend(found.iter().map(|(score, doc)| (*doc, *score)));
        found
    }

    /// Keeps what the vector found, and hands it on.
    fn vectors(&mut self, found: Vec<(f64, u32)>) -> Vec<(f64, u32)> {
        self.cosines.extend(found.iter().map(|(cosine, doc)| (*doc, *cosine)));
        found
    }
}

/// What the vector found, without the documents under the search's floor:
/// they add nothing to a sum rather than the least of its half's scale.
fn floored(found: Vec<(f64, u32)>, asked: &Asked<'_>) -> Vec<(f64, u32)> {
    match asked.query.min_similarity {
        Some(floor) => found.into_iter().filter(|(cosine, _)| *cosine >= floor).collect(),
        None => found,
    }
}

/// How a search makes its hits of its words and its vector.
#[derive(Clone, Copy, Debug)]
enum Mode {
    Words,
    Vector,
    /// Each half's scores scaled and summed, the vector's at this weight.
    Sum(f64),
    /// The words' hits ordered by their vectors.
    Rerank,
}

pub(crate) fn search(connection: &Connection, mut asked: Asked<'_>) -> Result<Answer> {
    check_snippet(&asked)?;
    let (moment, documents, words_version) = moment(connection, asked.index)?;
    let mode = mode(&asked)?;
    let mut words_at = WordsAt { version: words_version, behind: false };
    let swapped = layouts::swap(connection, &mut asked, &mut words_at)?;
    let corrected = correct(connection, &mut asked, &mut words_at, swapped)?;
    let k = asked.query.offset + asked.query.limit;
    let both = k.max(HALF);
    let passing = passing(connection, &asked, moment)?;
    let held = Held { moment, documents, passing: passing.as_deref() };
    let mut halves = Halves::default();
    let ranked = match mode {
        Mode::Words => halves.words(by_words(connection, &asked, held, k)?),
        Mode::Vector => halves.vectors(floored(by_vector(connection, &asked, held, k)?, &asked)),
        Mode::Sum(weight) => {
            let words = halves.words(by_words(connection, &asked, held, both)?);
            let vectors = halves.vectors(floored(by_vector(connection, &asked, held, both)?, &asked));
            hybrid::fuse(&words, &vectors, weight)
        }
        Mode::Rerank => {
            let words = halves.words(by_words(connection, &asked, held, both)?);
            let docs: Vec<u32> = words.iter().map(|(_, doc)| *doc).collect();
            halves.cosines = vectors::cosines(connection, asked.index, question(&asked)?, &docs)?;
            hybrid::rerank(&words, &halves.cosines)
        }
    };
    let page: Vec<(f64, u32)> = ranked.into_iter().skip(asked.query.offset).take(asked.query.limit).collect();
    // a hit the words alone found, or a search whose weight left its vector
    // out, has its cosine read for the page alone
    if let (Mode::Sum(_) | Mode::Words, Some(question)) = (mode, &asked.query.vector) {
        let unread: Vec<u32> =
            page.iter().map(|(_, doc)| *doc).filter(|doc| !halves.cosines.contains_key(doc)).collect();
        halves.cosines.extend(vectors::cosines(connection, asked.index, question, &unread)?);
    }
    let marks = asked.query.matches.is_some() && !matches!(mode, Mode::Vector);
    let hits = page.into_iter().map(|(score, doc)| hit(connection, (asked.index, doc), score, &halves, marks));
    let hits = hits.collect::<Result<_>>()?;
    let sought = match &asked.query.matches {
        Some(ask) if !matches!(mode, Mode::Vector) => Some(sought(connection, &asked, ask)?),
        // a search by its vector alone matched no word, and cuts each snippet at its field's start
        Some(ask) if ask.snippet.is_some() => {
            Some(Sought::new(ask.clone(), &asked.settings.fields, &asked.settings.synonyms))
        }
        _ => None,
    };
    let total = asked.query.total.then(|| total(connection, &asked, held)).transpose()?;
    Ok(Answer { hits, corrected, behind: words_at.behind, sought, total })
}

/// Refuses a snippet of a field the index does not read.
fn check_snippet(asked: &Asked<'_>) -> Result<()> {
    let Some(cut) = asked.query.matches.as_ref().and_then(|ask| ask.snippet.as_ref()) else { return Ok(()) };
    if asked.settings.fields.iter().any(|field| field.path == cut.field) {
        return Ok(());
    }
    let read: Vec<&str> = asked.settings.fields.iter().map(|field| field.path.as_str()).collect();
    Err(Error::invalid(format!("a snippet of the field {:?}, which the index does not read: {read:?}", cut.field)))
}

/// The keys the search's words found documents by, each with the place of
/// its query word: every form of each word as [`lists`] reads it, and in
/// each field the words each prefix chose, as [`prefixed`] chooses them.
fn sought(connection: &Connection, asked: &Asked<'_>, ask: &Ask) -> Result<Sought> {
    let mut sought = Sought::new(ask.clone(), &asked.settings.fields, &asked.settings.synonyms);
    for at in 0..asked.query.words.len() {
        for form in forms(asked.query.read_as(at), asked.settings) {
            sought.key(form, at);
        }
    }
    for at in prefixes(&asked.query) {
        let word = &asked.query.words[at];
        let Some(past) = past(&word.text) else { continue };
        let typed = (at, word.text.chars().count());
        for field in &asked.settings.fields {
            let part = Part::written(field.number);
            for term in terms_starting(connection, asked.index, part, (&word.text, &past))? {
                sought.begun((part, term), typed);
            }
        }
    }
    Ok(sought)
}

/// How the search makes its hits, from what it gives and what its index
/// says unless it does.
fn mode(asked: &Asked<'_>) -> Result<Mode> {
    let query = &asked.query;
    let Some(question) = &query.vector else { return Ok(Mode::Words) };
    let Some(vectors) = asked.settings.vectors else {
        return Err(Error::invalid("a search by a vector of an index without vectors"));
    };
    if question.dimensions() != vectors.dimensions {
        return Err(Error::invalid(format!(
            "a vector of {} dimensions where the index holds {}",
            question.dimensions(),
            vectors.dimensions
        )));
    }
    if query.words.is_empty() && !query.rerank {
        return Ok(Mode::Vector);
    }
    let hybrid = asked.settings.hybrid;
    let weight = match query.vector_weight {
        Some(weight) => weight,
        None if query.min_similarity.is_some() && (query.rerank || hybrid.rerank) => {
            return Err(Error::invalid(
                "a similarity floor keeps what a vector finds, and a rerank finds nothing by it",
            ));
        }
        None if query.rerank || hybrid.rerank => return Ok(Mode::Rerank),
        None => hybrid.vector_weight,
    };
    // A weight of 0 is the words alone and of 1 the vector alone, each with
    // its own scores, rather than a sum whose other half adds documents at 0.
    Ok(match weight {
        0.0 => Mode::Words,
        1.0 => Mode::Vector,
        weight => Mode::Sum(weight),
    })
}

fn question<'a>(asked: &'a Asked<'_>) -> Result<&'a Question> {
    asked.query.vector.as_ref().ok_or_else(|| Error::internal("a search by its vector has none"))
}

/// What a snapshot holds of an index: the moment of its kept parts, how
/// many documents, and those the search's filter passes, if it has one.
#[derive(Clone, Copy)]
struct Held<'a> {
    moment: Moment,
    documents: u64,
    passing: Option<&'a [u32]>,
}

/// The documents the search's filter passes, in their order; none when it
/// has no filter or one that passes every document.
fn passing(connection: &Connection, asked: &Asked<'_>, moment: Moment) -> Result<Option<Vec<u32>>> {
    let Some(conditions) = &asked.query.filter else { return Ok(None) };
    let gone = asked.kept.gone(connection, moment)?;
    let reader =
        Reader { connection, index: asked.index, settings: asked.settings, gone: &gone.docs, memory: asked.memory };
    Ok(match reader.passing(conditions)? {
        Docs::All => None,
        Docs::Only(docs) => Some(docs),
    })
}

/// Whether a filter that passes `passing` of `documents` passes few
/// enough, by `share`, to read them alone.
fn narrow(passing: usize, documents: u64, share: u64) -> bool {
    #[cfg(test)]
    if let Some(narrow) = NARROW.get() {
        return narrow;
    }
    (passing as u64).saturating_mul(share) <= documents
}

#[cfg(test)]
thread_local! {
    /// Every filter of this thread's searches on one path, for a timing.
    pub(crate) static NARROW: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// The best `k` by the search's words, with their scores.
fn by_words(connection: &Connection, asked: &Asked<'_>, held: Held<'_>, k: usize) -> Result<Vec<(f64, u32)>> {
    let stats = stats(connection, asked, held)?;
    let mut source = Source::new(connection, asked, held.moment, &stats);
    let Lists { mut lists, words } = lists(connection, asked, &stats, &mut source)?;
    let found = match asked.query.prefix {
        Prefix::Every => holding_every_word_first((&mut lists, &words), &mut source, held, k)?,
        Prefix::Whole | Prefix::Last => ranked(&mut lists, &mut source, held, k)?,
    };
    #[cfg(test)]
    check(connection, asked, (&stats, held), (&found, k))?;
    Ok(found.into_iter().map(|(points, doc)| (score(points), doc)).collect())
}

/// How many documents the search's words find, of those its filter passes:
/// every list walked in document order, and none read past the
/// [`MOST_COUNTED`]th, past which it says only that there are more.
fn total(connection: &Connection, asked: &Asked<'_>, held: Held<'_>) -> Result<Total> {
    let stats = stats(connection, asked, held)?;
    let mut source = Source::new(connection, asked, held.moment, &stats);
    let Lists { mut lists, .. } = lists(connection, asked, &stats, &mut source)?;
    let counted = count(&mut lists, &mut source, held.passing, MOST_COUNTED)?;
    Ok(Total { count: counted.min(MOST_COUNTED) as u64, at_least: counted > MOST_COUNTED })
}

/// What scores the snapshot `held`'s postings.
fn stats(connection: &Connection, asked: &Asked<'_>, held: Held<'_>) -> Result<Stats> {
    Ok(Stats {
        documents: held.documents,
        tokens: tokens(connection, asked.index)?,
        gone: asked.kept.gone(connection, held.moment)?,
        segments: segments::of_index(connection, asked.index)?,
    })
}

/// The best `k` by the lists' points, of the documents a filter passes
/// scored alone when it passes few.
fn ranked(lists: &mut [List], source: &mut Source<'_>, held: Held<'_>, k: usize) -> Result<Vec<(u64, u32)>> {
    match held.passing {
        Some(docs) if narrow(docs.len(), held.documents, NARROW_WORDS) => best_of(lists, source, docs, k),
        passing => best(lists, source, k, passing),
    }
}

/// The best `k` of the documents that hold a word for each of the search's
/// words, then the best of the rest: the first with what every list adds at
/// most added to their points, which no document of the rest reaches, so
/// that the points still descend. A search of one word holds it in every
/// hit, and finds none of the rest.
///
/// ```text
/// лин алг  →  Линейная алгебра                       лин…, алг…   its points + above
///             Проектирование технологических линий   лин…         its points
///             Алгоритмизация и программирование      алг…         its points
/// ```
///
/// The best `k − m` of the rest, where `m < k` hold every word, are among
/// the best `k` of all, since at most `m` of the first come before them.
fn holding_every_word_first(
    (lists, words): (&mut [List], &[Vec<usize>]),
    source: &mut Source<'_>,
    held: Held<'_>,
    k: usize,
) -> Result<Vec<(u64, u32)>> {
    let above = lists.iter().fold(0_u64, |sum, list| sum.saturating_add(list.most()));
    let raised = |found: Vec<(u64, u32)>| found.into_iter().map(|(points, doc)| (points.saturating_add(above), doc));
    if words.len() < 2 {
        return Ok(raised(ranked(lists, source, held, k)?).collect());
    }
    let every = held_by_all(lists, words, source, held.passing)?;
    let holding = Held { passing: Some(&every), ..held };
    let mut first: Vec<(u64, u32)> = raised(ranked(&mut lists.to_vec(), source, holding, k)?).collect();
    if first.len() < k {
        let rest = ranked(lists, source, held, k)?.into_iter().filter(|(_, doc)| every.binary_search(doc).is_err());
        first.extend(rest.take(k - every.len()));
    }
    Ok(first)
}

/// The best `k` from the index's clusters, when it has a `recall` and its
/// clusters serve; none while they do not, and the search is exact.
fn by_clusters(
    connection: &Connection,
    asked: &Asked<'_>,
    held: Held<'_>,
    k: usize,
) -> Result<Option<Vec<(f64, u32)>>> {
    let Some(vectors) = asked.settings.vectors.filter(|vectors| vectors.recall.is_some()) else { return Ok(None) };
    let state = clusters::state(connection, asked.index)?;
    if state.phase != Phase::Serving || state.probes <= 0 {
        return Ok(None);
    }
    let at = (asked.index, state.version, vectors.dimensions);
    let kept = clusters::kept(&asked.kept.clusters, connection, at)?;
    let question = question(asked)?;
    let probe = Probe {
        index: asked.index,
        clusters: &kept,
        question,
        k,
        probes: state.probes as usize,
        rescored: state.rescored as usize,
        passing: held.passing,
    };
    clusters::best(connection, &probe).map(Some)
}

/// The best `k` by the search's vector, with their cosines.
fn by_vector(connection: &Connection, asked: &Asked<'_>, held: Held<'_>, k: usize) -> Result<Vec<(f64, u32)>> {
    let among = match held.passing {
        None => Among::Every,
        Some(docs) if narrow(docs.len(), held.documents, NARROW_VECTORS) => Among::Only(docs),
        Some(docs) => Among::Crossed(docs),
    };
    if !matches!(among, Among::Only(_))
        && let Some(found) = by_clusters(connection, asked, held, k)?
    {
        return Ok(found);
    }
    let scan = Scan { index: asked.index, question: question(asked)?, k, among };
    let found = vectors::best(connection, &scan)?;
    #[cfg(test)]
    if CHECKED.get() {
        let every = vectors::every(connection, &scan)?;
        if every != found {
            return Err(Error::internal(format!("found {found:?} where every vector gives {every:?}")));
        }
    }
    Ok(found)
}

/// The moment of the index this snapshot holds, its documents and how far
/// its words have changed.
fn moment(connection: &Connection, index: i64) -> Result<(Moment, u64, i64)> {
    let mut select = connection.prepare_cached(READ_INDEX).map_err(|error| sql_error("read an index", error))?;
    let row = select.query_row([index], |row| {
        let moment = Moment { index, normed: row.get(1)?, gone_version: row.get(2)?, lists_version: row.get(4)? };
        Ok((moment, row.get::<_, i64>(0)?.max(0) as u64, row.get(3)?))
    });
    row.map_err(|error| sql_error("read an index", error))
}

/// What scores a snapshot's postings: how many documents the index holds,
/// how many words each part has in all of them, the documents gone, and
/// the segments its keys' pieces are in.
struct Stats {
    documents: u64,
    tokens: HashMap<Part, u64>,
    gone: Arc<Gone>,
    segments: Vec<Segment>,
}

/// A search's lists, and for each of its words the places among them of
/// the lists that find it.
struct Lists {
    lists: Vec<List>,
    words: Vec<Vec<usize>>,
}

/// The lists of a search's keys, and in each field the list of the words
/// each word it reads as a prefix begins.
fn lists(connection: &Connection, asked: &Asked<'_>, stats: &Stats, source: &mut Source<'_>) -> Result<Lists> {
    let mut found = keyed_lists(connection, asked, (stats, &mut *source))?;
    let mut begun: HashMap<&str, Vec<usize>> = HashMap::new();
    for at in prefixes(&asked.query) {
        let text = asked.query.words[at].text.as_str();
        if !begun.contains_key(text) {
            let mut places = Vec::new();
            for field in &asked.settings.fields {
                let part = Part::written(field.number);
                if let Some(list) = prefixed(connection, asked, (stats, &mut *source), (part, text))? {
                    places.push(found.lists.len());
                    found.lists.push(list);
                }
            }
            begun.insert(text, places);
        }
        found.words[at].extend(&begun[text]);
    }
    Ok(found)
}

/// The lists of the keys a search's words are found by, each once, and
/// which find each word.
fn keyed_lists(
    connection: &Connection,
    asked: &Asked<'_>,
    (stats, source): (&Stats, &mut Source<'_>),
) -> Result<Lists> {
    let mut lists = Vec::new();
    let mut placed: HashMap<(Part, String), usize> = HashMap::new();
    let places = 0..asked.query.words.len();
    for form in forms(places.clone().flat_map(|at| asked.query.read_as(at)), asked.settings) {
        if let Some(list) = list(connection, asked, (stats, &mut *source), &form)? {
            placed.insert(form, lists.len());
            lists.push(list);
        }
    }
    let finding = |at: usize| {
        let forms = forms(asked.query.read_as(at), asked.settings);
        forms.iter().filter_map(|form| placed.get(form).copied()).collect()
    };
    Ok(Lists { lists, words: places.map(finding).collect() })
}

/// The words a search reads as the start of others too, by their places
/// among its words: its last while it may still be being typed, or every
/// one long enough, the first eight.
pub(super) fn prefixes(query: &Query) -> Vec<usize> {
    let words = &query.words;
    match query.prefix {
        Prefix::Whole => Vec::new(),
        Prefix::Last => {
            words.len().checked_sub(1).filter(|last| halfway(&words[*last], &query.normal)).into_iter().collect()
        }
        Prefix::Every => (0..words.len()).filter(|at| long_enough(&words[*at])).take(MOST_PREFIXES).collect(),
    }
}

/// Whether a word of `normal` may be typed halfway: nothing follows it, not
/// a space nor a mark, and it is long enough to begin few words.
pub(super) fn halfway(word: &Word, normal: &str) -> bool {
    word.at.end == normal.len() && long_enough(word)
}

/// Whether a word is long enough to be read as the start of others.
pub(super) fn long_enough(word: &Word) -> bool {
    word.text.chars().count() >= LEAST_PREFIX
}

#[cfg(test)]
thread_local! {
    static CHECKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `run` with every search on this thread scoring every posting too, in
/// its own snapshot, and failing unless both answer alike.
#[cfg(test)]
pub(crate) fn checked<T>(run: impl FnOnce() -> T) -> T {
    CHECKED.set(true);
    let ran = run();
    CHECKED.set(false);
    ran
}

#[cfg(test)]
fn check(
    connection: &Connection,
    asked: &Asked<'_>,
    (stats, held): (&Stats, Held<'_>),
    (found, k): (&[(u64, u32)], usize),
) -> Result<()> {
    if !CHECKED.get() {
        return Ok(());
    }
    let mut source = Source::new(connection, asked, held.moment, stats);
    let Lists { mut lists, words } = lists(connection, asked, stats, &mut source)?;
    let every = match asked.query.prefix {
        Prefix::Every => every_by_words(&mut lists, &words, &mut source, (held.passing, k))?,
        Prefix::Whole | Prefix::Last => super::execute::every(&mut lists, &mut source, k, held.passing)?,
    };
    if every != found {
        return Err(Error::internal(format!("found {found:?} where every posting gives {every:?}")));
    }
    Ok(())
}

/// What [`holding_every_word_first`] must answer, scoring every posting: a
/// document that holds a word for each of the search's words has the most
/// every list adds added to its points.
#[cfg(test)]
fn every_by_words(
    lists: &mut [List],
    words: &[Vec<usize>],
    source: &mut Source<'_>,
    (passing, k): (Option<&[u32]>, usize),
) -> Result<Vec<(u64, u32)>> {
    let above = lists.iter().fold(0_u64, |sum, list| sum.saturating_add(list.most()));
    let mut holding: Option<HashSet<u32>> = None;
    for word in words {
        let mut docs = HashSet::new();
        for &at in word {
            docs.extend(lists[at].clone().into_postings(source)?.into_iter().map(|posting| posting.doc));
        }
        holding = Some(match holding {
            Some(held) => held.intersection(&docs).copied().collect(),
            None => docs,
        });
    }
    let holding = holding.unwrap_or_default();
    let mut every = super::execute::every(lists, source, usize::MAX, passing)?;
    for (points, doc) in &mut every {
        if holding.contains(doc) {
            *points = points.saturating_add(above);
        }
    }
    every.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    every.truncate(k);
    Ok(every)
}

/// How many words each part has in every document.
fn tokens(connection: &Connection, index: i64) -> Result<HashMap<Part, u64>> {
    let failed = |error| sql_error("read an index's lengths", error);
    let mut select = connection.prepare_cached(READ_PARTS).map_err(failed)?;
    let rows = select.query_map([index], |row| Ok((Part(row.get(0)?), row.get::<_, i64>(1)?.max(0) as u64)));
    rows.and_then(Iterator::collect).map_err(failed)
}

/// The keys a search's words are found by, each once: a word as written
/// in every field, its stem among the stems, and its stem as written too.
pub(super) fn forms<'w>(words: impl IntoIterator<Item = &'w Word>, settings: &Settings) -> Vec<(Part, String)> {
    let mut forms: Vec<(Part, String)> = Vec::new();
    for word in words {
        let stem = word.stem.as_deref().unwrap_or(&word.text);
        for field in &settings.fields {
            let (written, stems) = (Part::written(field.number), Part::stems(field.number));
            forms.push((written, word.text.clone()));
            forms.push((stems, stem.to_owned()));
            if word.stem.is_some() {
                forms.push((written, stem.to_owned()));
            }
        }
    }
    let mut seen = HashSet::new();
    forms.retain(|form| seen.insert(form.clone()));
    forms
}

/// A key's id and how many documents its row counts.
fn find(connection: &Connection, index: i64, part: Part, term: &str) -> Result<Option<(i64, i64)>> {
    let mut select = connection.prepare_cached(FIND_KEY).map_err(|error| sql_error("find a key", error))?;
    let found = select.query_row((index, part.0, term), |row| Ok((row.get(0)?, row.get(1)?)));
    let found = found.optional();
    found.map_err(|error| sql_error("find a key", error))
}

/// Whether any document holds `word`, told as most words are by the first
/// key whose row counts one: only keys whose postings all wait in segments
/// not folded yet are counted there.
pub(super) fn finds(connection: &Connection, asked: &Asked<'_>, word: &Word) -> Result<bool> {
    let mut waiting = Vec::new();
    for (part, term) in forms([word], asked.settings) {
        match find(connection, asked.index, part, &term)? {
            Some((_, documents)) if documents > 0 => return Ok(true),
            Some(found) => waiting.push(found),
            None => {}
        }
    }
    if waiting.is_empty() {
        return Ok(false);
    }
    let segments = segments::of_index(connection, asked.index)?;
    for (key, documents) in waiting {
        if segments::holding(connection, &segments, key, documents)? > 0 {
            return Ok(true);
        }
    }
    Ok(false)
}

/// How many documents hold `word`, a document counted once for each of its keys.
fn held(connection: &Connection, asked: &Asked<'_>, word: &Word) -> Result<u64> {
    let segments = segments::of_index(connection, asked.index)?;
    let mut documents = 0;
    for (part, term) in forms([word], asked.settings) {
        if let Some((key, counted)) = find(connection, asked.index, part, &term)? {
            documents += segments::holding(connection, &segments, key, counted)?;
        }
    }
    Ok(documents)
}

/// How far the words of a search's snapshot had changed, and whether the
/// dictionary it read knows them only as they were before.
pub(super) struct WordsAt {
    version: i64,
    behind: bool,
}

/// Reads each word that matches nothing as the forms of it the index holds,
/// or else as its nearest, and says the search's text as it was read when a
/// word was read as its nearest, or when a piece of it was read in another
/// layout, `swapped`. A form changes no text: its reader misspelt nothing.
fn correct(
    connection: &Connection,
    asked: &mut Asked<'_>,
    words_at: &mut WordsAt,
    swapped: bool,
) -> Result<Option<String>> {
    if !asked.settings.typo_tolerance {
        return Ok(swapped.then(|| asked.query.normal.clone()));
    }
    let mut replaced = Vec::new();
    let prefixes = prefixes(&asked.query);
    for at in 0..asked.query.words.len() {
        let word = &asked.query.words[at];
        let misspelt = word.text.chars().count() >= 5;
        if !(misspelt || has_forms(&word.text)) || finds(connection, asked, word)? {
            continue;
        }
        // a word typed halfway is no typo while it begins one the index holds
        if prefixes.contains(&at) && begins_a_word(connection, asked, &word.text)? {
            continue;
        }
        let forms = other_forms(connection, asked, words_at, word)?;
        if !forms.is_empty() {
            asked.query.inflected.insert(at, forms);
        } else if misspelt && let Some(read) = nearest(connection, asked, words_at, word)? {
            replaced.push((read.at.clone(), read.text.clone()));
            asked.query.words[at] = read;
        }
    }
    if replaced.is_empty() && !swapped {
        return Ok(None);
    }
    Ok(Some(written(&asked.query.normal, replaced)))
}

/// The words of `word`'s English stem that the snapshot holds, the most
/// held first, where `word` itself is held nowhere; none on an index that
/// reads words as written alone.
pub(super) fn other_forms(
    connection: &Connection,
    asked: &Asked<'_>,
    words_at: &mut WordsAt,
    word: &Word,
) -> Result<Vec<Word>> {
    if !asked.settings.typo_tolerance || !has_forms(&word.text) {
        return Ok(Vec::new());
    }
    let forms = corrector(connection, asked, words_at)?.forms(&word.text);
    let mut forms = still_held(connection, asked, word, forms)?;
    forms.truncate(MOST_FORMS);
    Ok(forms.into_iter().map(|(_, form)| form).collect())
}

/// The word nearest a misspelt `word` that the most documents hold.
fn nearest(connection: &Connection, asked: &Asked<'_>, words_at: &mut WordsAt, word: &Word) -> Result<Option<Word>> {
    let candidates = corrector(connection, asked, words_at)?.candidates(&word.text);
    Ok(still_held(connection, asked, word, candidates)?.into_iter().next().map(|(_, read)| read))
}

/// Those of `readings`, words the dictionary gave for `word`, that the
/// snapshot holds, each at the word's place with how many documents hold
/// it, the most held first and as many in the order given.
fn still_held(
    connection: &Connection,
    asked: &Asked<'_>,
    word: &Word,
    readings: Vec<String>,
) -> Result<Vec<(u64, Word)>> {
    let mut found = Vec::with_capacity(readings.len());
    for text in readings {
        let read = Word { stem: analyzer::stem(&text), text, at: word.at.clone() };
        let documents = held(connection, asked, &read)?;
        if documents > 0 {
            found.push((documents, read));
        }
    }
    found.sort_by_key(|(documents, _)| Reverse(*documents));
    Ok(found)
}

/// The search's text with the words read otherwise written in, each over
/// its place, in order. Two pairs of an unspaced run share a grapheme, so
/// of two corrected pairs only the first is written: the second's place
/// overlaps it, and the search reads both all the same.
fn written(normal: &str, replaced: Vec<(Range<usize>, String)>) -> String {
    let mut apart: Vec<(Range<usize>, String)> = Vec::with_capacity(replaced.len());
    for (at, word) in replaced {
        if apart.last().is_none_or(|(last, _)| last.end <= at.start) {
            apart.push((at, word));
        }
    }
    let mut text = normal.to_owned();
    for (at, word) in apart.into_iter().rev() {
        text.replace_range(at, &word);
    }
    text
}

/// The dictionary of the index's words kept, built from this snapshot when
/// none is; `words_at` learns when the kept one is older than the snapshot.
fn corrector(connection: &Connection, asked: &Asked<'_>, words_at: &mut WordsAt) -> Result<Arc<Corrector>> {
    if let Some(kept) = lock(&asked.kept.corrector).as_ref() {
        words_at.behind = kept.version != words_at.version;
        return Ok(Arc::clone(kept));
    }
    let parts: Vec<Part> = asked.settings.fields.iter().map(|field| Part::written(field.number)).collect();
    let built = Arc::new(Corrector::build(connection, asked.index, words_at.version, &parts)?);
    *lock(&asked.kept.corrector) = Some(Arc::clone(&built));
    Ok(built)
}

/// A word's list in a part; nothing when no document holds it.
fn list(
    connection: &Connection,
    asked: &Asked<'_>,
    (stats, source): (&Stats, &mut Source<'_>),
    (part, term): &(Part, String),
) -> Result<Option<List>> {
    let Some(found) = find(connection, asked.index, *part, term)? else { return Ok(None) };
    keyed(connection, asked, (stats, source), (*part, found))
}

/// A key's list, its row counting `documents`: a list a release before
/// 0002 wrote and the head it kept, then its piece in each segment, its
/// blocks by their directory, which `source` keeps to read them by, or its
/// postings in hand; nothing when no document holds it.
fn keyed(
    connection: &Connection,
    asked: &Asked<'_>,
    (stats, source): (&Stats, &mut Source<'_>),
    (part, (key, documents)): (Part, (i64, i64)),
) -> Result<Option<List>> {
    let Some(weight) = asked.settings.weight(part.field()) else { return Ok(None) };
    let within = |error: Error| error.within(format!("key {key}"));
    let (released, listed, holding) =
        pieces(connection, asked, (stats, source.moment), (key, documents)).map_err(within)?;
    if holding == 0 {
        return Ok(None);
    }
    let tokens = stats.tokens.get(&part).copied().unwrap_or(0);
    let scale = part.weight(weight) * idf(stats.documents, holding);
    let mut list = List::new(key, part, scale, average(tokens, stats.documents), Vec::new());
    let gone = &stats.gone.docs;
    onto(&mut list, &released.value.1, source, gone);
    push_held(&mut list, legacy::head(connection, asked.index, key)?, gone);
    for piece in &listed {
        onto(&mut list, &piece.value.1, source, gone);
    }
    Ok((!list.is_empty()).then_some(list))
}

/// A list's or a piece's blocks onto a search's list of its key: by their
/// directory, which `source` keeps to read them by, or in hand.
fn onto(list: &mut List, listed: &Listed, source: &mut Source<'_>, gone: &HashSet<u32>) {
    match listed {
        Listed::Packed(directory, best) => {
            source.place(list.key, list.len(), directory);
            list.reserve(directory.blocks.len());
            for block in &directory.blocks {
                list.push(list.packed(block));
            }
            list.seed(best.iter().filter(|posting| !gone.contains(&posting.doc)));
        }
        Listed::Short(postings) => push_held(list, postings.clone(), gone),
        Listed::Legacy(legacy) => legacy.onto(list),
        Listed::Nothing => {}
    }
}

/// What a key's postings are read from: a list a release before 0002
/// wrote, and its pieces in the order of their documents; and how many
/// documents hold it, its row's `documents` and the counts of its pieces
/// not folded.
fn pieces(
    connection: &Connection,
    asked: &Asked<'_>,
    (stats, moment): (&Stats, Moment),
    (key, documents): (i64, i64),
) -> Result<(KeptPiece, Vec<KeptPiece>, u64)> {
    let kept = (asked.memory, moment);
    let released = asked.kept.legacy(connection, kept, key)?;
    let mut listed = Vec::new();
    let mut holding = documents;
    for segment in &stats.segments {
        if let Some(piece) = asked.kept.piece(connection, kept, segment, key)? {
            if !segment.folded {
                holding += piece.value.0;
            }
            listed.push(piece);
        }
    }
    Ok((released, listed, holding.max(0) as u64))
}

/// The words of `part` that start with `prefix` and are longer, read as one
/// word: the most held of them, their postings joined, a document's
/// frequency the sum of theirs, scored as [`PREFIXED`] of the field's
/// weight by how many documents hold any of them. Their postings are read
/// whole here, so a search skips none of their blocks.
///
/// ```text
/// crypt  →  cryptography 2, cryptanalysis 1, cryptographic 1   one list of the documents holding any
/// ```
fn prefixed(
    connection: &Connection,
    asked: &Asked<'_>,
    (stats, source): (&Stats, &mut Source<'_>),
    (part, prefix): (Part, &str),
) -> Result<Option<List>> {
    let Some(weight) = asked.settings.weight(part.field()) else { return Ok(None) };
    let Some(past) = past(prefix) else { return Ok(None) };
    let mut postings = Vec::new();
    for found in words_starting(connection, asked.index, part, (prefix, &past))? {
        if let Some(list) = keyed(connection, asked, (stats, &mut *source), (part, found))? {
            postings.extend(list.into_postings(source)?);
        }
    }
    let joined = joined(postings);
    if joined.is_empty() {
        return Ok(None);
    }
    let tokens = stats.tokens.get(&part).copied().unwrap_or(0);
    let scale = weight * PREFIXED * idf(stats.documents, joined.len() as u64);
    Ok(Some(List::joined(part, scale, average(tokens, stats.documents), joined)))
}

/// Postings of one part's words, a document once, its frequency the sum of
/// theirs; its length is the part's, the same in each.
fn joined(mut postings: Vec<Posting>) -> Vec<Posting> {
    postings.sort_unstable_by_key(|posting| posting.doc);
    let mut joined: Vec<Posting> = Vec::with_capacity(postings.len());
    for posting in postings {
        match joined.last_mut() {
            Some(last) if last.doc == posting.doc => last.tf = last.tf.saturating_add(posting.tf),
            _ => joined.push(posting),
        }
    }
    joined
}

/// The keys of the words of `part` that start with `prefix` and are longer,
/// those before `past`, with how many documents hold each.
fn words_starting(
    connection: &Connection,
    index: i64,
    part: Part,
    (prefix, past): (&str, &str),
) -> Result<Vec<(i64, i64)>> {
    let failed = |error| sql_error("find the words a prefix begins", error);
    let mut select = connection.prepare_cached(FIND_PREFIXED).map_err(failed)?;
    let most = MOST_PREFIXED as i64;
    let rows = select.query_map((index, part.0, prefix, past, most), |row| Ok((row.get(0)?, row.get(1)?)));
    rows.and_then(Iterator::collect).map_err(failed)
}

/// The words [`words_starting`] chooses, by their text.
fn terms_starting(
    connection: &Connection,
    index: i64,
    part: Part,
    (prefix, past): (&str, &str),
) -> Result<Vec<String>> {
    let failed = |error| sql_error("find the words a prefix begins", error);
    let mut select = connection.prepare_cached(FIND_PREFIXED).map_err(failed)?;
    let most = MOST_PREFIXED as i64;
    let rows = select.query_map((index, part.0, prefix, past, most), |row| row.get(2));
    rows.and_then(Iterator::collect).map_err(failed)
}

/// Whether a field holds a word that starts with `prefix` and is longer.
pub(super) fn begins_a_word(connection: &Connection, asked: &Asked<'_>, prefix: &str) -> Result<bool> {
    let Some(past) = past(prefix) else { return Ok(false) };
    let failed = |error| sql_error("find a word a prefix begins", error);
    let mut select = connection.prepare_cached(BEGINS_A_WORD).map_err(failed)?;
    for field in &asked.settings.fields {
        let part = Part::written(field.number);
        if select.query_row((asked.index, part.0, prefix, &past), |row| row.get(0)).map_err(failed)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The least text past every one that starts with `prefix`: its last letter
/// that has a next, as that next, and nothing after it. UTF-8 orders as
/// code points do, and SQLite compares text by its bytes, so the range from
/// `prefix` to this is every word that starts with it. None when every
/// letter is the last there is, which no word holds.
///
/// ```text
/// crypt → crypu     a + U+10FFFF → b
/// ```
fn past(prefix: &str) -> Option<String> {
    let mut letters: Vec<char> = prefix.chars().collect();
    while let Some(last) = letters.pop() {
        if let Some(next) = (u32::from(last) + 1..=u32::from(char::MAX)).find_map(char::from_u32) {
            letters.push(next);
            return Some(letters.into_iter().collect());
        }
    }
    None
}

/// Postings in hand as a list's next block, those of documents gone left out.
fn push_held(list: &mut List, mut postings: Vec<Posting>, gone: &HashSet<u32>) {
    postings.retain(|posting| !gone.contains(&posting.doc));
    if !postings.is_empty() {
        let block = list.in_hand(postings);
        list.push(block);
    }
}

/// The hit of the document numbered `doc`, with its aliases where the
/// search `marks` where its words matched.
fn hit(connection: &Connection, (index, doc): (i64, u32), score: f64, halves: &Halves, marks: bool) -> Result<Ranked> {
    let failed = |error| sql_error(format!("read document {doc}"), error);
    let mut select = connection.prepare_cached(READ_HIT).map_err(failed)?;
    let found = select.query_row((index, doc), |row| Ok((row.get(0)?, row.get(1)?))).optional().map_err(failed)?;
    let (id, value) = found.ok_or_else(|| Error::corrupt(format!("document {doc} a search found is not kept")))?;
    let aliases = if marks { aliases::read(connection, (index, doc))? } else { Vec::new() };
    let (text_score, similarity) = (halves.words.get(&doc).copied(), halves.cosines.get(&doc).copied());
    Ok(Ranked { id, value, aliases, score, text_score, similarity })
}

/// Where a search's blocks come from: a run's at its place through a blob
/// handle a list, or a list a release before 0002 wrote as `legacy.rs` reads
/// it; their lengths from the rows of lengths kept.
struct Source<'a> {
    connection: &'a Connection,
    asked: &'a Asked<'a>,
    moment: Moment,
    gone: &'a HashSet<u32>,
    chunks: HashMap<(Part, u32), Arc<Chunk>>,
    /// The row of lengths read last, which the next posting's length is
    /// nearly always in, found without a hash.
    last: Option<((Part, u32), Arc<Chunk>)>,
    /// The lists of pieces in runs, found by their key among a search's few
    /// lists by a walk rather than a hash, which a block took twice.
    keyed: Vec<Keyed<'a>>,
    bytes: Vec<u8>,
}

/// What a key's list reads its blocks in runs by: each piece's directory,
/// with the place of its first block among the list's, and the list's
/// handle with the run it is on.
struct Keyed<'a> {
    key: i64,
    placed: Vec<(usize, Arc<Directory>)>,
    handle: Option<(i64, Blob<'a>)>,
}

impl Fetch for Source<'_> {
    fn block(&mut self, list: &List, index: usize, out: &mut Vec<Posting>) -> Result<()> {
        let within =
            |error: Error| error.within(format!("key {}: block at document {}", list.key, list.first_of(index)));
        if let Some(placed) = self.placed_at(list.key, index) {
            return self.packed_block(placed, out).map_err(within);
        }
        let pairs = legacy::block(self.connection, list.key, list.first_of(index)).map_err(within)?;
        out.clear();
        out.extend(pairs.into_iter().map(|(doc, tf)| Posting { doc, tf, len: 0 }));
        self.leave_gone(out);
        Ok(())
    }

    fn lengths(&mut self, part: Part, mut postings: &mut [Posting]) -> Result<()> {
        while let Some(first) = postings.first() {
            let chunk = first.doc / NORMS;
            let lengths = self.chunk(part, chunk)?;
            let (these, rest) = postings.split_at_mut(postings.partition_point(|posting| posting.doc / NORMS == chunk));
            for posting in these {
                posting.len = lengths.length(posting.doc);
            }
            postings = rest;
        }
        Ok(())
    }
}

/// Where a block of a piece in runs is: its list's place among the keyed,
/// its piece's among the list's, and its own in the piece.
type Placed = (usize, usize, usize);

impl<'a> Source<'a> {
    fn new(connection: &'a Connection, asked: &'a Asked<'a>, moment: Moment, stats: &'a Stats) -> Source<'a> {
        Source {
            connection,
            asked,
            moment,
            gone: &stats.gone.docs,
            chunks: HashMap::new(),
            last: None,
            keyed: Vec::new(),
            bytes: Vec::new(),
        }
    }

    /// Keeps a piece's directory, its first block at `first` among its key's list's.
    fn place(&mut self, key: i64, first: usize, directory: &Arc<Directory>) {
        let at = match self.keyed.iter().position(|keyed| keyed.key == key) {
            Some(at) => at,
            None => {
                self.keyed.push(Keyed { key, placed: Vec::new(), handle: None });
                self.keyed.len() - 1
            }
        };
        self.keyed[at].placed.push((first, Arc::clone(directory)));
    }

    /// Where block `index` of a key's list is, when a piece in runs holds it.
    fn placed_at(&self, key: i64, index: usize) -> Option<Placed> {
        let at = self.keyed.iter().position(|keyed| keyed.key == key)?;
        let pieces = &self.keyed[at].placed;
        let piece = pieces.partition_point(|(first, _)| *first <= index).checked_sub(1)?;
        let (first, directory) = &pieces[piece];
        (index < first + directory.blocks.len()).then_some((at, piece, index - first))
    }

    /// A block of a run onto `out`, its bytes read at their place through its
    /// list's handle, which moves from run to run rather than a statement a
    /// block: search-fast measured 12 % of p99 so.
    fn packed_block(&mut self, (at, piece, index): Placed, out: &mut Vec<Posting>) -> Result<()> {
        let failed = |error| sql_error("read a run", error);
        let connection = self.connection;
        let keyed = &mut self.keyed[at];
        let directory = &keyed.placed[piece].1;
        let run = directory.runs[directory.run_of(index)].id;
        let handle = match keyed.handle.take() {
            Some((on, mut handle)) if on != run => {
                handle.reopen(run).map_err(failed)?;
                handle
            }
            Some((_, handle)) => handle,
            None => connection.blob_open(MAIN_DB, RUNS, BLOCKS, run, true).map_err(failed)?,
        };
        let handle = &keyed.handle.insert((run, handle)).1;
        let lying = directory.bytes_of(index, handle.len())?;
        self.bytes.resize(lying.len(), 0);
        handle.read_at_exact(&mut self.bytes, lying.start).map_err(failed)?;
        packed::unpack(&self.bytes, directory.blocks[index].first, out)?;
        self.leave_gone(out);
        Ok(())
    }

    /// Leaves out of a block's postings those of documents gone.
    fn leave_gone(&self, postings: &mut Vec<Posting>) {
        if !self.gone.is_empty() {
            postings.retain(|posting| !self.gone.contains(&posting.doc));
        }
    }

    /// The row of `part`'s lengths that holds `chunk`.
    fn chunk(&mut self, part: Part, chunk: u32) -> Result<&Chunk> {
        let last = match self.last.take() {
            Some(last) if last.0 == (part, chunk) => last,
            _ => ((part, chunk), self.read_chunk(part, chunk)?),
        };
        Ok(&self.last.insert(last).1)
    }

    fn read_chunk(&mut self, part: Part, chunk: u32) -> Result<Arc<Chunk>> {
        if let Some(read) = self.chunks.get(&(part, chunk)) {
            return Ok(Arc::clone(read));
        }
        let read = self.asked.kept.chunk(self.connection, self.asked.memory, self.moment, (part, chunk))?;
        self.chunks.insert((part, chunk), Arc::clone(&read));
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use super::past;

    #[test]
    fn past_a_prefix_is_the_least_text_no_word_it_begins_reaches() {
        assert_eq!(past("crypt").as_deref(), Some("crypu"));
        assert_eq!(past("крипто").as_deref(), Some("криптп"));
        // a surrogate is no letter, and the last letter there is has no next
        assert_eq!(past("\u{d7ff}").as_deref(), Some("\u{e000}"));
        assert_eq!(past("a\u{10ffff}").as_deref(), Some("b"));
        assert_eq!(past("\u{10ffff}"), None);
        let begun = ["crypt", "cryptography", "crypt\u{10ffff}"];
        assert!(begun.iter().all(|word| *word < past("crypt").unwrap().as_str()));
    }
}
