//! An index's handle: documents set by id, found again by their words, their
//! vectors or both.

use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::aliases::Aliases;
use super::analyzer;
use super::engine::Search;
use super::filter::{self, Condition};
#[cfg(feature = "replication")]
use super::forward::Passed;
use super::matches::{Ask, Marked, Match, Unit};
use super::open::{Data, OpenIndex, Status};
use super::read::{Answer, Prefix, Query, Ranked};
use super::settings::{Settings, Wanted, check_hybrid};
use super::snippet::{Cut, MOST_AROUND, Snippet};
#[cfg(feature = "sql")]
use super::table_index::ReadRows;
use super::vectors::Question;
use super::write::{Incoming, Prepared};
#[cfg(feature = "sql")]
use crate::Transaction;
use crate::limits::{DOCUMENT_BYTES, SEARCH_HITS, SEARCH_TEXT, SET_MANY_BYTES, SET_MANY_DOCUMENTS};
use crate::{Error, Key, Result, Store};

/// The largest document, as its JSON.
const MOST_DOCUMENT: usize = DOCUMENT_BYTES.bound as usize;
/// The longest id, as kv keeps a key.
const MOST_ID: usize = 1 << 10;
/// The longest text a search reads, and the words of it it reads.
const MOST_TEXT: usize = SEARCH_TEXT.bound as usize;
const MOST_WORDS: usize = 32;
/// The hits a search reaches at most, `offset` and `limit` together.
const MOST_HITS: usize = SEARCH_HITS.bound as usize;
/// The hits a search answers unless it says.
const LIMIT: usize = 10;
/// The documents a `set_many` takes at most, and their bytes as JSON, so
/// that no import makes one commit and a write-ahead log of its size.
pub(super) const MOST_MANY: usize = SET_MANY_DOCUMENTS.bound as usize;
const MOST_MANY_BYTES: usize = SET_MANY_BYTES.bound as usize;

/// What [`Store::index`] opens: an index's settings, given where it opens.
#[must_use = "an index opens at `open`"]
pub struct IndexBuilder<'s, T> {
    store: &'s Store,
    name: String,
    wanted: Wanted,
    _value: PhantomData<fn() -> T>,
}

impl<T> std::fmt::Debug for IndexBuilder<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IndexBuilder").field("name", &self.name).field("wanted", &self.wanted).finish()
    }
}

impl<'s, T: Serialize + DeserializeOwned> IndexBuilder<'s, T> {
    pub(crate) fn new(store: &'s Store, name: &str) -> Self {
        IndexBuilder { store, name: name.to_owned(), wanted: Wanted::default(), _value: PhantomData }
    }

    /// A field whose text is read, by its path into the document, `author.name`
    /// for a field of a field, and what a word found there weighs: a word in
    /// a field of 2 scores twice what it would in a field of 1. An index of
    /// no field reads a document that is a string as its text.
    pub fn field(mut self, path: &str, weight: f64) -> Self {
        self.wanted.fields.push((path.to_owned(), weight));
        self
    }

    /// Fields that each weigh 1.
    pub fn fields<S: AsRef<str>>(mut self, paths: impl IntoIterator<Item = S>) -> Self {
        self.wanted.fields.extend(paths.into_iter().map(|path| (path.as_ref().to_owned(), 1.0)));
        self
    }

    /// The fields a search may keep its hits to, each a path into the
    /// document whose value is text, a number, a boolean or a list of them;
    /// the index keeps their values and no other field's.
    pub fn filters<S: AsRef<str>>(mut self, paths: impl IntoIterator<Item = S>) -> Self {
        self.wanted.filters.extend(paths.into_iter().map(|path| path.as_ref().to_owned()));
        self
    }

    /// Whether a word the index holds nowhere as written is read as one it
    /// does: another English form of it, `pear` as `pears`, or the nearest
    /// to a misspelt one. On unless turned off, as for codes and ids, whose
    /// words are then read as written alone.
    pub fn typo_tolerance(mut self, on: bool) -> Self {
        self.wanted.typo_tolerance = on;
        self
    }

    /// The keyboard layouts the index's readers type with, `["ru", "en"]`
    /// for ЙЦУКЕН and QWERTY: a word that finds nothing as typed is read as
    /// the same keys type in the other layout, when it finds something
    /// there, and `corrected` says so: `rhbgnj` reads as `крипто`. None
    /// unless said; `ru` and `en` are the layouts known.
    pub fn layouts<S: AsRef<str>>(mut self, names: impl IntoIterator<Item = S>) -> Self {
        self.wanted.layouts.extend(names.into_iter().map(|name| name.as_ref().to_owned()));
        self
    }

    /// Pairs each short form, one word, with the phrase of 1 to 8 words it
    /// stands for, both ways: `("кмзи", "криптографические методы защиты
    /// информации")`. A search for the short form finds a document whose
    /// field holds the phrase, its words adjacent and in order by their
    /// stems, and a search for the phrase's words finds one that holds the
    /// short form; `matches` and snippets mark the text that stands there.
    /// The words are read when a document is set, so a search pays nothing,
    /// and they count in no field's length. At most 1,000 pairs, a short
    /// form of 64 bytes at most; other synonyms on an index that holds
    /// documents read them again, as a field added does. An open without
    /// them leaves the index none.
    pub fn synonyms<S: AsRef<str>, P: AsRef<str>>(mut self, pairs: impl IntoIterator<Item = (S, P)>) -> Self {
        let pairs = pairs.into_iter().map(|(short, phrase)| (short.as_ref().to_owned(), phrase.as_ref().to_owned()));
        self.wanted.synonyms.extend(pairs);
        self
    }

    /// Keeps a vector of `dimensions` numbers with each document, which the
    /// program's own model gives it, and finds documents by their cosine
    /// with a search's.
    pub fn vectors(mut self, dimensions: usize) -> Self {
        self.wanted.dimensions = Some(dimensions);
        self
    }

    /// Searches by a vector read the clusters nearest their question rather
    /// than every vector, and find `recall` of the exact ten on average,
    /// from above 0 to below 1: the clusters are built in the background,
    /// and searches stay exact until then. How many clusters a search reads
    /// is the index's to choose, from questions drawn from its own vectors.
    pub fn recall(mut self, recall: f64) -> Self {
        self.wanted.recall = Some(recall);
        self
    }

    /// What a vector weighs against the words in a search by both, from 0,
    /// the words alone, to 1, the vector alone; 0.5 unless set, and a
    /// search may give its own.
    pub fn vector_weight(mut self, weight: f64) -> Self {
        self.wanted.vector_weight = Some(weight);
        self
    }

    /// Makes a search by both order the hits of its words by their vectors,
    /// finding nothing its words do not, unless it gives a weight.
    pub fn rerank(mut self) -> Self {
        self.wanted.rerank = true;
        self
    }

    /// Whether a change of settings that needs the index read again begins
    /// by itself, as it does unless said, or waits for [`reindex`](Self::reindex),
    /// for a program that schedules its own load.
    pub fn rebuild(mut self, rebuild: Rebuild) -> Self {
        self.wanted.manual = rebuild == Rebuild::Manual;
        self
    }

    /// Opens the index, made the first time. An index that holds other
    /// settings is changed to these, each change said in the log: a weight,
    /// a field or a filter removed, typo tolerance, vectors added, recall
    /// and how a search by both combines them at once; a field or a filter
    /// added to an index that holds documents by reading them again beside
    /// it, in the background, the index answering as before until then.
    /// Vectors of other dimensions, or none where it keeps some, are
    /// refused. Opening never waits for the work a change needs. Change an
    /// index by opening it with other options under the same name, and never
    /// version its name.
    pub fn open(self) -> Result<Index<T>> {
        self.opened(false)
    }

    /// Opens the index as [`open`](Self::open) does, and reads it again
    /// beside itself in the background: a change [`Rebuild::Manual`] left
    /// waiting, or the documents numbered again.
    pub fn reindex(self) -> Result<Index<T>> {
        self.opened(true)
    }

    fn opened(self, reindex: bool) -> Result<Index<T>> {
        let within = |error: Error| error.within(format!("index {}", self.name));
        let search = Search::of(self.store).map_err(within)?;
        let open = crate::sqlite::own_work(|| search.open_index(&self.name, &self.wanted, reindex)).map_err(within)?;
        Ok(Index::of_documents(search, open))
    }
}

/// The index `name` as it is, for a connection that may only read, or for
/// the writes a copy passed on: neither search.db nor the index is made, and
/// no setting changed.
#[cfg(any(feature = "wire", feature = "replication"))]
pub(crate) fn open_as_it_is<T: Serialize + DeserializeOwned>(store: &Store, name: &str) -> Result<Index<T>> {
    let within = |error: Error| error.within(format!("index {name}"));
    store.holds(super::engine::FILE).map_err(within)?;
    let search = Search::of(store).map_err(within)?;
    let open = search.open_existing(name).map_err(within)?;
    Ok(Index::of_documents(search, open))
}

/// Whether a change of an index's settings that needs it read again begins
/// by itself or waits for [`IndexBuilder::reindex`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rebuild {
    #[default]
    Automatic,
    Manual,
}

/// Documents of type `T` by id in a named index, found again by their words,
/// their vectors or both.
pub struct Index<T> {
    pub(crate) search: Arc<Search>,
    pub(crate) open: Arc<OpenIndex>,
    /// How a table's index reads its hits' rows, which are their values.
    #[cfg(feature = "sql")]
    pub(crate) read_rows: Option<ReadRows<T>>,
    pub(crate) _value: PhantomData<fn() -> T>,
}

impl<T> Clone for Index<T> {
    fn clone(&self) -> Self {
        Index {
            search: Arc::clone(&self.search),
            open: Arc::clone(&self.open),
            #[cfg(feature = "sql")]
            read_rows: self.read_rows.clone(),
            _value: PhantomData,
        }
    }
}

impl<T> Index<T> {
    /// Whether it is a table's index, whose rows are written to the table.
    #[cfg(feature = "wire")]
    pub(crate) fn follows_table(&self) -> bool {
        #[cfg(feature = "sql")]
        return self.read_rows.is_some();
        #[cfg(not(feature = "sql"))]
        false
    }

    /// An index of documents of its own, in search.db.
    fn of_documents(search: Arc<Search>, open: Arc<OpenIndex>) -> Self {
        #[cfg(feature = "sql")]
        return Index { search, open, read_rows: None, _value: PhantomData };
        #[cfg(not(feature = "sql"))]
        Index { search, open, _value: PhantomData }
    }
}

impl<T> std::fmt::Debug for Index<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Index").field("name", &self.open.name).finish()
    }
}

impl<T: DeserializeOwned> Index<T> {
    pub fn name(&self) -> &str {
        &self.open.name
    }

    /// Where the index stands: serving the settings it was opened with, read
    /// again beside them and how far, or a rebuild that failed and why; and
    /// beside the first two, a maintenance pass that keeps failing. A
    /// search never waits: it answers by the settings the index serves.
    pub fn status(&self) -> Result<Status> {
        self.search.status(&self.open).map_err(|error| error.within(format!("index {}", self.open.name)))
    }

    /// Waits until the index serves the settings it was opened with: at once
    /// when no rebuild is under way, and an error naming why when one failed.
    /// A store opened without background work runs [`maintain`](super::maintain)
    /// itself meanwhile.
    pub fn ready(&self) -> Result<()> {
        self.search.ready(&self.open).map_err(|error| error.within(format!("index {}", self.open.name)))
    }

    /// A search by `text`'s words: a document needs any of them, not all,
    /// and the best ten come first unless the search says otherwise. Of
    /// equal scores the document set first comes first, so pages of one
    /// search join without a hit twice. With a [`vector`](SearchCall::vector)
    /// it searches by both.
    pub fn search(&self, text: &str) -> SearchCall<'_, T> {
        SearchCall {
            index: self,
            #[cfg(feature = "sql")]
            tx: None,
            text: text.to_owned(),
            vector: None,
            vector_weight: None,
            rerank: false,
            min_similarity: None,
            prefix: Prefix::Whole,
            matches: false,
            unit: Unit::Bytes,
            snippet: None,
            filter: Vec::new(),
            total: false,
            offset: 0,
            limit: LIMIT,
        }
    }

    /// A search by `vector` alone, which the program's model gave the
    /// question: the exact best by their cosine with it, which is each
    /// hit's score. A document without a vector is never found by one.
    pub fn search_vector<'i>(&'i self, vector: &'i [f32]) -> SearchCall<'i, T> {
        self.search("").vector(vector)
    }

    /// The hits of `query`, each with its document as its value, and where
    /// it matched when the search asked, read from it after the search.
    pub(super) fn found(&self, query: Query) -> Result<Found<T>> {
        found_in(self.search.search(&self.open, query)?, decode)
    }
}

/// The hits of a search's answer, read after its snapshot ended: each
/// document's value by `decode`, and where it matched when the search asked.
pub(super) fn found_in<V>(answer: Answer, decode: impl Fn(&[u8]) -> Result<V>) -> Result<Found<V>> {
    let Answer { hits, corrected, sought, total, .. } = answer;
    let hits = hits.into_iter().map(|Ranked { id, value, aliases, score, text_score, similarity }| {
        let marked = sought.as_ref().map(|sought| sought.marked_in(&value, &aliases));
        let Marked { matches, snippet } = marked.unwrap_or_default();
        let value = decode(&value).map_err(|error| error.within(format!("id {id:?}")))?;
        Ok(Hit { id, value, score, matches, snippet, text_score, similarity })
    });
    Ok(Found { hits: hits.collect::<Result<_>>()?, corrected, total })
}

impl<T: Serialize + DeserializeOwned> Index<T> {
    /// Sets the document `id` to `value`, replacing it whole; the next
    /// search sees it. On an index with vectors a set gives its vector, or
    /// says it has none, through [`id`](Index::id).
    pub fn set(&self, id: impl Key, value: &T) -> Result<()> {
        self.set_given(Given { id: id.text().into_owned(), value, vector: None, aliases: Vec::new() })
    }

    /// A set of the document `id` with its vector or its aliases, run by its
    /// last step: `products.id("p-3").vector(&embedding).set(&product)`.
    pub fn id(&self, id: impl Key) -> DocumentCall<'_, T> {
        DocumentCall { index: self, id: id.text().into_owned(), vector: None, aliases: Vec::new() }
    }

    fn set_given(&self, given: Given<'_, T>) -> Result<()> {
        let within = |error: Error| error.within(format!("index {}: id {:?}", self.open.name, given.id));
        #[cfg(feature = "replication")]
        if self.search.file.is_copy() {
            return self.pass_on_set(std::slice::from_ref(&given)).map_err(within);
        }
        let document = |data: &Data| Ok(vec![prepared(data.id, &given, &data.settings)?]);
        self.search.set(&self.open, document).map_err(within)
    }

    /// Sets each document to its value, all of them in one commit or none:
    /// `(id, &value)`, or on an index with vectors `(id, &value, &vector)`,
    /// and in a list where some have none `(id, &value, Some(&vector[..]))`
    /// and `(id, &value, None)`; a [`Doc`] says its aliases too. A refused
    /// one names its place in the list
    /// and its id. A call holds 1,000 documents and 16 MiB of them as JSON
    /// at most, [`SET_MANY_DOCUMENTS`] and [`SET_MANY_BYTES`]; a larger
    /// import goes in calls of that size.
    pub fn set_many<'v>(&self, documents: impl IntoIterator<Item = impl Document<'v, T>>) -> Result<()>
    where
        T: 'v,
    {
        let documents: Vec<Given<'v, T>> = documents.into_iter().map(Given::of).collect();
        self.set_all(documents)
    }

    /// Sets each of `documents`, all in one commit or none.
    pub(super) fn set_all(&self, documents: Vec<Given<'_, T>>) -> Result<()> {
        let within = |error: Error| error.within(format!("index {}", self.open.name));
        if documents.len() > MOST_MANY {
            return Err(within(too_many(documents.len())));
        }
        #[cfg(feature = "replication")]
        if self.search.file.is_copy() {
            return self.pass_on_set(&documents).map_err(within);
        }
        let all = |data: &Data| prepared_many(&documents, data);
        self.search.set(&self.open, all).map_err(within)
    }

    /// Deletes the document `id`; says whether there was one.
    pub fn delete(&self, id: impl Key) -> Result<bool> {
        let id = id.text();
        let within = |error: Error| error.within(format!("index {}: id {id:?}", self.open.name));
        let checked = checked(&id).map_err(within)?.to_owned();
        #[cfg(feature = "replication")]
        if self.search.file.is_copy() {
            let store = self.search.store().map_err(within)?;
            return super::forward::pass_on_delete(&store, &self.open.name, &checked).map_err(within);
        }
        self.search.delete(&self.open, checked).map_err(within)
    }

    /// Passes a set of documents on a copy of search's file to its home.
    #[cfg(feature = "replication")]
    fn pass_on_set(&self, documents: &[Given<'_, T>]) -> Result<()> {
        pass_on_documents(&self.search, &self.open.name, || documents.iter().map(Passed::of).collect())
    }

    /// The document `id`, or none.
    pub fn get(&self, id: impl Key) -> Result<Option<T>> {
        let id = id.text();
        let within = |error: Error| error.within(format!("index {}: id {id:?}", self.open.name));
        let Some(value) = self.search.get(&self.open, checked(&id).map_err(within)?).map_err(within)? else {
            return Ok(None);
        };
        decode(&value).map(Some).map_err(within)
    }
}

/// A set of one document with its vector or its aliases, run by
/// [`DocumentCall::set`].
#[must_use = "a document is set at `set`"]
pub struct DocumentCall<'a, T> {
    index: &'a Index<T>,
    id: String,
    vector: Option<Option<&'a [f32]>>,
    aliases: Vec<(String, String)>,
}

impl<T> std::fmt::Debug for DocumentCall<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DocumentCall").field("id", &self.id).finish_non_exhaustive()
    }
}

impl<'a, T: Serialize + DeserializeOwned> DocumentCall<'a, T> {
    /// The document's vector, which the program's own model gave it: of
    /// the index's dimensions, every number finite and not all zeros.
    pub fn vector(mut self, vector: &'a [f32]) -> Self {
        self.vector = Some(Some(vector));
        self
    }

    /// The document has no vector, and only its words find it.
    pub fn without_vector(mut self) -> Self {
        self.vector = Some(None);
        self
    }

    /// The document's aliases: each a word that stands for the whole text of
    /// one of its fields, in this document alone, by the field's path, as
    /// `[("кмзи", "name")]`. A search for the word finds the document as a
    /// match of that field, and its matches mark the field's text. One word
    /// of 64 bytes each, 64 at most; a set without them leaves the document
    /// none.
    ///
    /// ```no_run
    /// # fn main() -> tinystore::Result<()> {
    /// # let store = tinystore::Store::open("data", Default::default())?;
    /// let courses = store.index::<serde_json::Value>("courses").field("name", 1.0).open()?;
    /// let course = serde_json::json!({ "name": "Криптографические методы защиты информации" });
    /// courses.id("1").aliases([("кмзи", "name")]).set(&course)?;
    /// let found = courses.search("кмзи").matches().run()?; // "1", its name marked whole
    /// # Ok(())
    /// # }
    /// ```
    pub fn aliases<W: AsRef<str>, F: AsRef<str>>(mut self, pairs: impl IntoIterator<Item = (W, F)>) -> Self {
        self.aliases = owned_pairs(pairs);
        self
    }

    /// Sets the document to `value`, replacing it whole, its words, its
    /// aliases and its vector; the next search sees it.
    pub fn set(self, value: &T) -> Result<()> {
        self.index.set_given(Given { id: self.id, value, vector: self.vector, aliases: self.aliases })
    }
}

/// Pairs of text, owned.
pub(super) fn owned_pairs<W: AsRef<str>, F: AsRef<str>>(
    pairs: impl IntoIterator<Item = (W, F)>,
) -> Vec<(String, String)> {
    pairs.into_iter().map(|(word, field)| (word.as_ref().to_owned(), field.as_ref().to_owned())).collect()
}

/// A document as [`Index::set_many`] takes it: `(id, &value)`, or on an index
/// with vectors `(id, &value, &vector[..])` and `(id, &value, None)`; or a
/// [`Doc`], which says its aliases too.
pub trait Document<'v, T> {
    /// Its id, its value, and its vector: `None` when it says nothing of one,
    /// `Some(None)` when it has none.
    fn parts(self) -> (String, &'v T, Option<Option<&'v [f32]>>);

    /// Its aliases, each a word and the path of the field it stands for;
    /// none unless it says.
    fn aliased(&self) -> Vec<(String, String)> {
        Vec::new()
    }
}

/// A document [`Index::set_many`] sets, with what it says of its vector and
/// its aliases: `Doc::new("1", &course).aliases([("кмзи", "name")])`.
#[must_use = "a document is set by `set_many`"]
pub struct Doc<'v, T> {
    id: String,
    value: &'v T,
    vector: Option<Option<&'v [f32]>>,
    aliases: Vec<(String, String)>,
}

impl<T> std::fmt::Debug for Doc<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Doc").field("id", &self.id).field("aliases", &self.aliases).finish_non_exhaustive()
    }
}

impl<'v, T> Doc<'v, T> {
    /// The document `id` of `value`, saying nothing of its vector, with no
    /// alias.
    pub fn new(id: impl Key, value: &'v T) -> Self {
        Doc { id: id.text().into_owned(), value, vector: None, aliases: Vec::new() }
    }

    /// As [`DocumentCall::vector`].
    pub fn vector(mut self, vector: &'v [f32]) -> Self {
        self.vector = Some(Some(vector));
        self
    }

    /// As [`DocumentCall::without_vector`].
    pub fn without_vector(mut self) -> Self {
        self.vector = Some(None);
        self
    }

    /// As [`DocumentCall::aliases`].
    pub fn aliases<W: AsRef<str>, F: AsRef<str>>(mut self, pairs: impl IntoIterator<Item = (W, F)>) -> Self {
        self.aliases = owned_pairs(pairs);
        self
    }
}

impl<'v, T> Document<'v, T> for Doc<'v, T> {
    fn parts(self) -> (String, &'v T, Option<Option<&'v [f32]>>) {
        (self.id, self.value, self.vector)
    }

    fn aliased(&self) -> Vec<(String, String)> {
        self.aliases.clone()
    }
}

impl<'v, K: Key, T> Document<'v, T> for (K, &'v T) {
    fn parts(self) -> (String, &'v T, Option<Option<&'v [f32]>>) {
        (self.0.text().into_owned(), self.1, None)
    }
}

impl<'v, K: Key, T> Document<'v, T> for (K, &'v T, &'v [f32]) {
    fn parts(self) -> (String, &'v T, Option<Option<&'v [f32]>>) {
        (self.0.text().into_owned(), self.1, Some(Some(self.2)))
    }
}

impl<'v, K: Key, T> Document<'v, T> for (K, &'v T, &'v Vec<f32>) {
    fn parts(self) -> (String, &'v T, Option<Option<&'v [f32]>>) {
        (self.0.text().into_owned(), self.1, Some(Some(self.2)))
    }
}

impl<'v, K: Key, T> Document<'v, T> for (K, &'v T, Option<&'v [f32]>) {
    fn parts(self) -> (String, &'v T, Option<Option<&'v [f32]>>) {
        (self.0.text().into_owned(), self.1, Some(self.2))
    }
}

/// Passes a set of the documents `passed` makes, in the index `name`, to the
/// home of the copy that `search`'s file is.
#[cfg(feature = "replication")]
pub(super) fn pass_on_documents(
    search: &Search,
    name: &str,
    passed: impl FnOnce() -> Result<Vec<Passed>>,
) -> Result<()> {
    if search.lent_by.is_some() {
        return Err(Error::new(
            crate::ErrorKind::Unavailable,
            "a copy passes no set of an index in a database's file to its home yet",
        ));
    }
    super::forward::pass_on_set(&search.store()?, name, &passed()?)
}

/// A document as a call gave it: its id, its value, what it said of its
/// vector, and its aliases.
pub(super) struct Given<'v, T> {
    pub(super) id: String,
    pub(super) value: &'v T,
    pub(super) vector: Option<Option<&'v [f32]>>,
    pub(super) aliases: Vec<(String, String)>,
}

impl<'v, T> Given<'v, T> {
    fn of(document: impl Document<'v, T>) -> Self {
        let aliases = document.aliased();
        let (id, value, vector) = document.parts();
        Given { id, value, vector, aliases }
    }
}

/// A search of an index, run by [`SearchCall::run`].
#[must_use = "a search runs at `run`"]
pub struct SearchCall<'i, T> {
    index: &'i Index<T>,
    /// The transaction a table's index searches in, `tx.with(&index)`.
    #[cfg(feature = "sql")]
    tx: Option<&'i Transaction<'i>>,
    text: String,
    vector: Option<&'i [f32]>,
    vector_weight: Option<f64>,
    rerank: bool,
    min_similarity: Option<f64>,
    prefix: Prefix,
    /// Whether each hit lists where it matched, and what a match's range and
    /// a snippet's marks count.
    matches: bool,
    unit: Unit,
    snippet: Option<Cut>,
    filter: Vec<Condition>,
    total: bool,
    offset: usize,
    limit: usize,
}

impl<T> std::fmt::Debug for SearchCall<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchCall").field("text", &self.text).field("offset", &self.offset).finish()
    }
}

/// What a search found, the best first, the text it read in fact when it
/// read a misspelt word as the index's nearest, and how many it finds in all
/// when it asked with [`total`](SearchCall::total).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Found<T> {
    pub hits: Vec<Hit<T>>,
    pub corrected: Option<String>,
    pub total: Option<Total>,
}

/// How many documents a search finds, under its filters and whatever its
/// `limit` and `offset`: exactly up to 10,000, and past it 10,000 with
/// `at_least`, never an estimate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Total {
    pub count: u64,
    /// Whether counting stopped at 10,000, more being there.
    pub at_least: bool,
}

/// A document a search found, and the score that ordered it: a score orders
/// one search's hits and means nothing beside another's. Of a search by
/// words and a vector, each half's own score says how near it was, as the
/// sum cannot: a document the vector found least near still has its half's
/// whole weight in the sum when that half found nothing nearer.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Hit<T> {
    pub id: String,
    pub value: T,
    pub score: f64,
    /// Where the search's words matched it, when the search asked with
    /// [`matches`](SearchCall::matches); empty otherwise.
    pub matches: Vec<Match>,
    /// The piece of a field around its first match, when the search asked
    /// with [`snippet`](SearchCall::snippet) and the document holds the field.
    pub snippet: Option<Snippet>,
    /// The score its words gave it, as a search by its words alone scores
    /// it; none where they did not find it among their best hundred, or
    /// `offset + limit` if more, or the search had no words.
    pub text_score: Option<f64>,
    /// The cosine of its vector with the search's, from −1 to 1; none where
    /// the document or the search has no vector.
    pub similarity: Option<f64>,
}

/// Refuses a page no search answers: no hit at all, or one past the 1000th,
/// as a search of one index and a group of a search among several both page.
pub(super) fn check_page(offset: usize, limit: usize) -> Result<()> {
    if limit == 0 {
        return Err(Error::invalid("a search asks for at least one hit"));
    }
    let reached = offset.saturating_add(limit);
    if reached > MOST_HITS {
        let refused = format!("a search reaches its {MOST_HITS}th hit at most, offset and limit together");
        return Err(SEARCH_HITS.refuse(reached as u64, refused));
    }
    Ok(())
}

impl<'i, T: DeserializeOwned> SearchCall<'i, T> {
    /// Searches by `vector` too, which the program's model gave the question:
    /// each half's best hundred, or `offset + limit` if more, their scores
    /// each scaled to 0–1 by its own lowest and highest, 0 where the other
    /// half did not find a document, and summed at the index's vector
    /// weight; a hit's score is that sum. Pages join within the first
    /// hundred, where both halves stay the same; past it each page's halves
    /// are longer, and their sums may order it otherwise.
    pub fn vector(mut self, vector: &'i [f32]) -> Self {
        self.vector = Some(vector);
        self
    }

    /// What the vector weighs in this search, in place of the index's: from
    /// 0, the search by its words alone, to 1, by its vector alone, each
    /// with its own scores.
    pub fn vector_weight(mut self, weight: f64) -> Self {
        self.vector_weight = Some(weight);
        self
    }

    /// Orders the hundred best of the search's words by their vectors'
    /// cosines with its vector, finding nothing the words do not; a hit
    /// without a vector comes after those with one, scored −1.
    pub fn rerank(mut self) -> Self {
        self.rerank = true;
        self
    }

    /// The least cosine, from −1 to 1, that a document's vector has with the
    /// search's for the vector to find it: of a search by its vector alone,
    /// the hits under it are left out; of one by words too, a document under
    /// it adds nothing to the sum and comes by its words or not at all,
    /// where without the floor the least near of the vector's best would
    /// still be scaled into the sum. `invalid` beside a rerank.
    pub fn min_similarity(mut self, cosine: f64) -> Self {
        self.min_similarity = Some(cosine);
        self
    }

    /// Reads the text's last word as the start of a word too, as a search
    /// box does while its reader types: `crypt` finds `cryptography` as
    /// well, at half its field's weight. A word followed by a space or a
    /// mark is whole, and so is one of a single letter.
    pub fn prefix(mut self) -> Self {
        self.prefix = Prefix::Last;
        self
    }

    /// Reads every word of the text as the start of a word too, as people
    /// shorten each word of a name: `лин алг` finds `Линейная алгебра`, at
    /// half its field's weight. Each word of two letters or more is read so,
    /// the first eight, whatever follows it. A document that holds a word
    /// for each word of the text comes before any that does not, its score
    /// raised by the most any other could score, so that scores descend
    /// down the page. In place of [`prefix`](Self::prefix).
    pub fn prefix_every(mut self) -> Self {
        self.prefix = Prefix::Every;
        self
    }

    /// Says in each hit's [`matches`](Hit::matches) where the search's words
    /// matched it, as a search box shows them in bold: in each field, the
    /// bytes of its text that a word matched as written, by its stem, as
    /// another form of it or once corrected, and the letters typed of a word
    /// a prefix began, each with the query's word that found it. `алгебре`
    /// matches `алгебра` of `Линейная алгебра`, bytes 17..31.
    pub fn matches(mut self) -> Self {
        self.matches = true;
        self
    }

    /// Says where each hit matched as [`matches`](Self::matches) does, its
    /// ranges counted in `unit`, as a client of the wire slices its strings.
    #[cfg(feature = "wire")]
    pub(crate) fn matches_in(mut self, unit: Unit) -> Self {
        self.unit = unit;
        self.matches()
    }

    /// Cuts each hit's [`snippet`](Hit::snippet) of `field`, a path the index
    /// reads as [`IndexBuilder::field`] names it: its own text from `around`
    /// characters before the field's first match to `around` after it, 1 to
    /// 1,000 and 80 a fair choice, cut where a word starts and where one
    /// ends and never inside a character, `…` where text was cut; its marks
    /// are every match inside it, as bytes of its text. A hit that matched
    /// elsewhere, or by its vector alone, gets the field's first `2 ×
    /// around` characters and no mark; one whose document lacks the field,
    /// none. Only the page's hits are cut, and the store adds no markup.
    pub fn snippet(mut self, field: &str, around: usize) -> Self {
        self.snippet = Some(Cut { field: field.to_owned(), around });
        self
    }

    /// Cuts each hit's snippet as [`snippet`](Self::snippet) does, `around`
    /// 80 unless given and its marks counted in `unit`, as a client of the
    /// wire slices its strings.
    #[cfg(feature = "wire")]
    pub(crate) fn snippet_in(mut self, field: &str, around: Option<usize>, unit: Unit) -> Self {
        self.unit = unit;
        self.snippet(field, around.unwrap_or(super::snippet::AROUND))
    }

    /// Keeps its hits to the documents `condition` passes, and to those
    /// every earlier one passes: `.filter(search::eq("owner_id", &42))`,
    /// `.filter(search::is_in("category", &["shoes", "boots"]))`. It answers
    /// the best of those, scored by the words of the whole index, never the
    /// best of all with the others taken out after.
    pub fn filter(mut self, condition: Condition) -> Self {
        self.filter.push(condition);
        self
    }

    /// Counts the documents it finds as well, in [`Found::total`]: each one
    /// its words find, as it read them, that its filters pass, exactly up to
    /// 10,000, and past it 10,000 with `at_least`. Counting reads every
    /// posting of its words, most of which a search alone skips. `invalid`
    /// beside a vector, which finds every document that has one.
    pub fn total(mut self) -> Self {
        self.total = true;
        self
    }

    /// The search run inside `tx`, a transaction of a table's database.
    #[cfg(feature = "sql")]
    pub(crate) fn in_tx(mut self, tx: &'i Transaction<'i>) -> Self {
        self.tx = Some(tx);
        self
    }

    /// The hits it answers, 10 unless it says.
    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }

    /// The hits it passes before the first it answers.
    pub fn offset(mut self, offset: usize) -> Self {
        self.offset = offset;
        self
    }

    pub fn run(self) -> Result<Found<T>> {
        let name = &self.index.open.name;
        let within = |error: Error| error.within(format!("index {name}"));
        let query = self.query().map_err(within)?;
        #[cfg(feature = "sql")]
        if let Some(read_rows) = &self.index.read_rows {
            return super::table_index::found(self.index, &**read_rows, query, self.tx).map_err(within);
        }
        self.index.found(query).map_err(within)
    }

    /// The search's index and query, for a caller that reads its hits
    /// itself or elsewhere: the wire reads a table's rows by their cells, and
    /// an awaited search runs on the store's pool.
    #[cfg(any(all(feature = "wire", feature = "sql"), feature = "async"))]
    pub(crate) fn asked(self) -> Result<(&'i Index<T>, Query)> {
        let name = &self.index.open.name;
        let query = self.query().map_err(|error| error.within(format!("index {name}")))?;
        Ok((self.index, query))
    }

    /// Counts its matches' ranges and its snippet's marks in `unit`.
    pub(super) fn counted_in(mut self, unit: Unit) -> Self {
        self.unit = unit;
        self
    }

    pub(super) fn query(&self) -> Result<Query> {
        if self.text.len() > MOST_TEXT {
            let refused = format!("a search's text of {} bytes, past {MOST_TEXT}", self.text.len());
            return Err(SEARCH_TEXT.refuse(self.text.len() as u64, refused));
        }
        check_page(self.offset, self.limit)?;
        if self.total && self.vector.is_some() {
            return Err(Error::invalid("a total of a search by a vector, which finds every document that has one"));
        }
        if let Some(cut) = &self.snippet
            && !(1..=MOST_AROUND).contains(&cut.around)
        {
            return Err(Error::invalid(format!("a snippet {} characters around its match: 1 to 1000", cut.around)));
        }
        let normal = analyzer::normalize(&self.text);
        let words = words_read(&normal);
        Ok(Query {
            matches: self.asked_marks(&words),
            words,
            inflected: HashMap::new(),
            normal,
            vector: self.question()?,
            vector_weight: self.vector_weight,
            rerank: self.rerank,
            min_similarity: self.min_similarity,
            prefix: self.prefix,
            filter: if self.filter.is_empty() { None } else { Some(filter::asked(&self.filter)?) },
            total: self.total,
            offset: self.offset,
            limit: self.limit,
        })
    }

    /// What the search asks of where its hits matched, when it lists their
    /// matches or cuts their snippets.
    fn asked_marks(&self, words: &[analyzer::Word]) -> Option<Ask> {
        if !self.matches && self.snippet.is_none() {
            return None;
        }
        let ask = Ask::new(&self.text, words, self.unit);
        Some(Ask { listed: self.matches, snippet: self.snippet.clone(), ..ask })
    }

    /// The search's vector, refusing a weight, a rerank or a floor without
    /// one and a rerank without words to order.
    fn question(&self) -> Result<Option<Question>> {
        let Some(vector) = self.vector else {
            if self.vector_weight.is_some() || self.rerank || self.min_similarity.is_some() {
                return Err(Error::invalid(
                    "a vector weight, a rerank or a similarity floor for a search without a vector",
                ));
            }
            return Ok(None);
        };
        check_hybrid(self.vector_weight, self.rerank)?;
        if let Some(floor) = self.min_similarity
            && !(-1.0..=1.0).contains(&floor)
        {
            return Err(Error::invalid(format!("a similarity floor of {floor}: a cosine is from -1 to 1")));
        }
        if self.rerank && self.text.trim().is_empty() {
            return Err(Error::invalid("a rerank orders a search's words' hits, and a search without words has none"));
        }
        Question::new(vector).map(Some)
    }
}

/// The words a search reads of its normalized text, the first 32.
pub(super) fn words_read(normal: &str) -> Vec<analyzer::Word> {
    let mut words = analyzer::words_of(normal);
    words.truncate(MOST_WORDS);
    words
}

/// A document ready to set: its id checked, its value as JSON, its words as
/// the index's fields read them, its aliases checked and its vector.
fn prepared<T: Serialize>(index: i64, given: &Given<'_, T>, settings: &Settings) -> Result<Prepared> {
    let (tree, bytes) = json(given.value)?;
    let id = checked(&given.id)?.to_owned();
    let aliases = Aliases::new(given.aliases.clone(), &settings.fields)?;
    Prepared::new(index, Incoming { id, tree, bytes, aliases, vector: given.vector }, settings)
}

/// What a set_many takes of each document, given by reference or owned by an
/// awaited call: its id, and the document ready to set in the rows `data`.
pub(super) trait ToSet {
    fn id(&self) -> &str;
    fn prepared(self, data: &Data) -> Result<Prepared>;
}

impl<T: Serialize> ToSet for &Given<'_, T> {
    fn id(&self) -> &str {
        &self.id
    }

    fn prepared(self, data: &Data) -> Result<Prepared> {
        prepared(data.id, self, &data.settings)
    }
}

/// Each of `documents` ready to set in the rows `data`, all of them within the
/// bytes a set_many takes; a refused one is named by its place and its id.
pub(super) fn prepared_many(documents: impl IntoIterator<Item = impl ToSet>, data: &Data) -> Result<Vec<Prepared>> {
    let documents = documents.into_iter();
    let mut prepared_all = Vec::with_capacity(documents.size_hint().0);
    let mut bytes = 0;
    for (at, document) in documents.enumerate() {
        let id = document.id().to_owned();
        let place = |error: Error| error.within(format!("document {at}, id {id:?}"));
        let document = document.prepared(data).map_err(place)?;
        bytes += document.value.len();
        if bytes > MOST_MANY_BYTES {
            let refused = format!("a set_many past {} MiB as JSON", MOST_MANY_BYTES >> 20);
            return Err(SET_MANY_BYTES.refuse(bytes as u64, refused));
        }
        prepared_all.push(document);
    }
    Ok(prepared_all)
}

/// A document's value as JSON, and its bytes, within the bound.
pub(super) fn json<T: Serialize>(value: &T) -> Result<(Value, Vec<u8>)> {
    let tree = serde_json::to_value(value).map_err(|error| Error::invalid(format!("a document: {error}")))?;
    let bytes = serde_json::to_vec(&tree).map_err(|error| Error::invalid(format!("a document: {error}")))?;
    if bytes.len() > MOST_DOCUMENT {
        let refused = format!("a document of {} bytes as JSON, past 1 MiB", bytes.len());
        return Err(DOCUMENT_BYTES.refuse(bytes.len() as u64, refused));
    }
    Ok((tree, bytes))
}

/// The refusal of a set_many of `documents`, past the documents one takes.
pub(super) fn too_many(documents: usize) -> Error {
    let refused = format!("a set_many of {documents} documents, past {MOST_MANY}");
    SET_MANY_DOCUMENTS.refuse(documents as u64, refused)
}

pub(super) fn decode<T: DeserializeOwned>(value: &[u8]) -> Result<T> {
    serde_json::from_slice(value).map_err(|error| Error::invalid(format!("a document of another type: {error}")))
}

pub(super) fn checked(id: &str) -> Result<&str> {
    if id.is_empty() {
        return Err(Error::invalid("an empty id"));
    }
    if id.len() > MOST_ID {
        return Err(Error::invalid(format!("an id of {} bytes, past {MOST_ID}", id.len())));
    }
    Ok(id)
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;
