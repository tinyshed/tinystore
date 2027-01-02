//! A table that mirrors another system: it takes the source's list and says
//! what changed. A program that keeps a copy of another system's rows, a
//! course's works, a shop's orders, gives the list the source answered, and
//! the mirror compares it with what the table holds by the source's key,
//! writes only the difference in one commit, and answers what was added,
//! changed and gone.
//!
//! ```no_run
//! # #[derive(serde::Serialize, serde::Deserialize)]
//! # struct Work { course_id: i64, id: String, grade: Option<f64> }
//! # fn main() -> tinystore::Result<()> {
//! # let db = tinystore::Store::open("data", Default::default())?.database("lms").open()?;
//! # let fetched: Vec<Work> = Vec::new();
//! let works = db.mirror::<Work>("works").key(["course_id", "id"]).gone("gone_at").change_on(["grade"]).open()?;
//! let diff = works.replace(&[("course_id", 1)], &fetched)?;
//! for changed in &diff.changed {
//!     // changed.before.grade, then changed.after.grade
//! }
//! # Ok(())
//! # }
//! ```
//!
//! docs/guides/sql/mirror.md is the guide, in every language.

mod affinity;
mod calls;
mod list;
mod plan;
mod staged;
mod table;
mod tag;

use std::marker::PhantomData;
use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::database::Database;
use super::mark::{Mark, Unit};
use super::rows::Rows;
use super::values::{Value, row_of, to_value};
use crate::{Error, ErrorKind, Result};
pub(crate) use calls::Prepared;
#[cfg(feature = "async")]
pub(crate) use calls::keys_of;
pub use calls::{Delta, Guarded, TxMirror};
#[cfg(feature = "wire")]
pub(crate) use list::{Fits, row_bytes};
pub(crate) use list::{Found, Guard, Listed, Mode, Shape};
pub(crate) use staged::Staged;

impl Database {
    /// A table that mirrors another system, `T` its rows: its `replace`
    /// takes the source's list of a scope and its `upsert` a change of some
    /// rows, and each answers what was added, changed and gone. The key,
    /// what names a row at the source, is given before it opens.
    pub fn mirror<T>(&self, table: &str) -> MirrorBuilder<T> {
        let shape =
            Shape { table: table.to_owned(), key: Vec::new(), gone: None, unit: Unit::default(), change_on: None };
        MirrorBuilder { db: self.clone(), shape, row: PhantomData }
    }
}

/// How a mirror opens; [`Database::mirror`] makes one.
#[derive(Debug)]
#[must_use = "a mirror opens with `open`"]
pub struct MirrorBuilder<T> {
    db: Database,
    shape: Shape,
    row: PhantomData<fn() -> T>,
}

impl<T> MirrorBuilder<T> {
    /// The columns that name a row at the source, `["course_id", "id"]`: a
    /// unique index or the table's primary key must cover them.
    pub fn key<I: IntoIterator<Item = S>, S: Into<String>>(mut self, columns: I) -> Self {
        self.shape.key = columns.into_iter().map(Into::into).collect();
        self
    }

    /// A column that marks what the source dropped with the store's time
    /// instead of deleting the row, an integer of unix milliseconds or, with
    /// `Mark::seconds("gone_at")`, seconds. A row marked is neither marked
    /// nor answered again, and one the source names once more loses its mark
    /// and is added again.
    pub fn gone(mut self, mark: impl Into<Mark>) -> Self {
        let mark = mark.into();
        (self.shape.gone, self.shape.unit) = (Some(mark.column), mark.unit);
        self
    }

    /// The columns whose change makes a row changed; every column the rows
    /// carry but the key's when not given. A row whose compared columns are
    /// the same is not written at all, even where its other columns differ:
    /// a `fetched_at` the source writes at every read changes nothing.
    pub fn change_on<I: IntoIterator<Item = S>, S: Into<String>>(mut self, columns: I) -> Self {
        self.shape.change_on = Some(columns.into_iter().map(Into::into).collect());
        self
    }

    /// Opens the mirror once its table has every column it names and its
    /// key names one row; `Invalid` otherwise.
    pub fn open(self) -> Result<Mirror<T>> {
        let mirror = Mirror { db: self.db, shape: Arc::new(self.shape), row: PhantomData };
        let checked = mirror.db.file().read(|connection| table::check(connection, &mirror.shape).map(drop));
        checked.map_err(|error| error.within(mirror.describe()))?;
        Ok(mirror)
    }
}

/// A table that mirrors another system; [`Database::mirror`] opens one.
/// Clones share it.
#[derive(Debug)]
pub struct Mirror<T> {
    db: Database,
    shape: Arc<Shape>,
    row: PhantomData<fn() -> T>,
}

impl<T> Mirror<T> {
    /// The mirror as an error names it: `sql lms: mirror works`.
    pub(crate) fn describe(&self) -> String {
        format!("{}: mirror {}", self.db.shown(), self.shape.table)
    }
}

impl<T> Clone for Mirror<T> {
    fn clone(&self) -> Self {
        Mirror { db: self.db.clone(), shape: Arc::clone(&self.shape), row: PhantomData }
    }
}

/// What a mirror's call changed, or would change, each row a `T`: the rows
/// added, the rows changed as they were and as they are, the rows the source
/// dropped, and how many it named as they were held. A suspect answer wrote
/// nothing, and neither did [`Mirror::diff`].
///
/// A row answers by the columns the list's rows carry: an `after` as the
/// list gave it, a `before` and a gone row as the table held them.
#[derive(Clone, Debug, PartialEq)]
pub struct Diff<T> {
    pub added: Vec<Added<T>>,
    pub changed: Vec<Changed<T>>,
    pub gone: Vec<T>,
    pub same: u64,
    pub suspect: bool,
    /// A digest of what was added, changed and gone, as text: the same for
    /// the same difference in every language and after a restart. Give it
    /// to [`Mirror::if_same`] to write this difference and no other.
    pub tag: String,
}

/// The difference's tag, which [`Mirror::if_same`] takes of it.
impl<T> AsRef<str> for Diff<T> {
    fn as_ref(&self) -> &str {
        &self.tag
    }
}

/// A row that was added: as the source gave it, and, when it came back after
/// it was marked gone, as the table held it. A new row has no `before`.
#[derive(Clone, Debug, PartialEq)]
pub struct Added<T> {
    pub before: Option<T>,
    pub after: T,
}

/// A row that changed: as the table held it, and as the source gave it.
#[derive(Clone, Debug, PartialEq)]
pub struct Changed<T> {
    pub before: T,
    pub after: T,
}

impl<T: Serialize + DeserializeOwned> Mirror<T> {
    /// Makes the scope, the rows whose columns hold the scope's values, `&[]`
    /// for the whole table, what `rows` lists, in one write, all of it or
    /// none: adds what the table lacks, writes the compared columns' changes,
    /// and deletes, or marks gone, what the list leaves out. A row the list
    /// names outside the scope is `Invalid`, and so is one whose key holds a
    /// null. Values compare as the table keeps them: a column converts what
    /// it is given as SQLite stores it, `4` given to a text column is `"4"`,
    /// an integer and a real compare by their numbers, and a key's text by
    /// the collation of the index that makes it unique. On a copy of a node
    /// it is `Unavailable`: run it at the file's home.
    ///
    /// A scope of mixed types takes `serde_json::Value`s, `json!(1)` beside
    /// `json!("fall")`.
    pub fn replace<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)], rows: &[T]) -> Result<Diff<T>> {
        self.prepare(replace_of(scope, Guard::default()), rows)?.write().and_then(Diff::of)
    }

    /// What [`Mirror::replace`] would change by now, and nothing is written:
    /// the same answer, its `tag` among it. It reads what the scope holds in
    /// one snapshot and compares after it, so it holds up no writer, and it
    /// runs on a copy of a node too. To write what was shown and nothing
    /// else, give it to [`Mirror::if_same`].
    ///
    /// ```no_run
    /// # #[derive(serde::Serialize, serde::Deserialize)] struct Price { shop: i64, sku: String, price: i64 }
    /// # fn main() -> tinystore::Result<()> {
    /// # let db = tinystore::Store::open("data", Default::default())?.database("app").open()?;
    /// # let prices = db.mirror::<Price>("prices").key(["shop", "sku"]).open()?;
    /// # let list: Vec<Price> = Vec::new();
    /// let plan = prices.diff(&[("shop", 1)], &list)?; // shown to a person, who says yes
    /// prices.if_same(&plan).replace(&[("shop", 1)], &list)?; // a conflict if the difference is another by now
    /// # Ok(())
    /// # }
    /// ```
    pub fn diff<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)], rows: &[T]) -> Result<Diff<T>> {
        self.prepare(replace_of(scope, Guard::default()), rows)?.diff().and_then(Diff::of)
    }

    /// Writes what `rows` adds and changes, a delta of the source's, and
    /// marks nothing gone: its `gone` is empty. A delta that names what the
    /// source deleted too goes through [`Mirror::gone`].
    pub fn upsert(&self, rows: &[T]) -> Result<Diff<T>> {
        self.gone::<i64>(&[]).upsert(rows)
    }

    /// An upsert that marks the rows of `keys` gone in the same write, or
    /// deletes them in a mirror without a mark: a page of a source's feed of
    /// changes whole. A key is a value for a key of one column, a tuple in
    /// the key's order, or a struct or a map that carries the key's columns,
    /// a row among them. One the table does not hold live is left out of
    /// the answer, and one `rows` gives too is `Invalid`.
    ///
    /// ```no_run
    /// # #[derive(serde::Serialize, serde::Deserialize)] struct Price { shop: i64, sku: String, price: i64 }
    /// # fn main() -> tinystore::Result<()> {
    /// # let db = tinystore::Store::open("data", Default::default())?.database("app").open()?;
    /// # let prices = db.mirror::<Price>("prices").key(["shop", "sku"]).gone("gone_at").open()?;
    /// # let rows: Vec<Price> = Vec::new();
    /// let diff = prices.gone(&[(1, "c"), (1, "d")]).upsert(&rows)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn gone<K: Serialize>(&self, keys: &[K]) -> Delta<'_, T> {
        Delta::alone(self, keys)
    }

    /// The mirror's `replace` guarded against an answer that cannot be
    /// right: when the scope holds live rows and the list would leave fewer
    /// than `fraction` of them live, an empty list among them, it writes
    /// nothing and answers what it would have done, `suspect`. A fraction
    /// outside `(0, 1]` is `Invalid`.
    ///
    /// ```no_run
    /// # #[derive(serde::Serialize, serde::Deserialize)] struct Work { course_id: i64, id: String }
    /// # fn main() -> tinystore::Result<()> {
    /// # let db = tinystore::Store::open("data", Default::default())?.database("lms").open()?;
    /// # let works = db.mirror::<Work>("works").key(["course_id", "id"]).open()?;
    /// let diff = works.min_kept(0.5).replace(&[("course_id", 1)], &[])?;
    /// assert!(diff.suspect); // a course that held works: nothing was deleted
    /// # Ok(())
    /// # }
    /// ```
    pub fn min_kept(&self, fraction: f64) -> Guarded<'_, T> {
        Guarded::alone(self).min_kept(fraction)
    }

    /// The mirror's `replace` of one difference alone: when what it would
    /// change by now is another than `plan`, it fails `Conflict` and writes
    /// nothing. `plan` is what [`Mirror::diff`] answered, or its `tag` as a
    /// browser sent it back.
    pub fn if_same(&self, plan: impl AsRef<str>) -> Guarded<'_, T> {
        Guarded::alone(self).if_same(plan)
    }

    /// Begins a `replace` of the scope whose list comes in parts: each
    /// [`Run::add`] gives a part, and [`Run::commit`] makes the scope what
    /// every part listed, in one write, so that only what no part named is
    /// gone. A run dropped before its commit writes nothing. For a list too
    /// large for one call, or one read a page at a time from its source.
    ///
    /// ```no_run
    /// # #[derive(serde::Serialize, serde::Deserialize)] struct Work { course_id: i64, id: String }
    /// # fn main() -> tinystore::Result<()> {
    /// # let db = tinystore::Store::open("data", Default::default())?.database("lms").open()?;
    /// # let works = db.mirror::<Work>("works").key(["course_id", "id"]).open()?;
    /// # let pages: Vec<Vec<Work>> = Vec::new();
    /// let run = works.begin(&[("course_id", 1)])?;
    /// for page in &pages {
    ///     run.add(page)?;
    /// }
    /// let diff = run.commit()?; // gone: what no page named
    /// # Ok(())
    /// # }
    /// ```
    pub fn begin<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)]) -> Result<Run<T>> {
        self.begin_in(replace_of(scope, Guard::default()))
    }

    pub(crate) fn begin_in(&self, mode: Result<Mode>) -> Result<Run<T>> {
        let mode = mode.map_err(|error| error.within(self.describe()))?;
        let staged = Staged::begin(&self.db, Arc::clone(&self.shape), mode, self.describe())?;
        Ok(Run { staged: Arc::new(staged), row: PhantomData })
    }

    /// A call made: its rows checked and converted now, before it reaches
    /// the table, to be written, asked about or run in a transaction.
    pub(crate) fn prepare(&self, mode: Result<Mode>, rows: &[T]) -> Result<Prepared> {
        let given = mode.and_then(|mode| Ok((listed_of(rows)?, mode)));
        let (listed, mode) = given.map_err(|error| error.within(self.describe()))?;
        Prepared::new(&self.db, Arc::clone(&self.shape), listed, mode)
    }
}

/// Refuses a mirror's call on a copy of its database: it compares and writes
/// on the file's writer, which a copy has not, and it is no statement a copy
/// passes on to its home, as `exec` is. A copy otherwise ran it on a reader,
/// which answered a list held as it is and failed any other on its first
/// write.
fn refuse_on_a_copy(db: &Database, describe: &str) -> Result<()> {
    if !db.file().is_copy() {
        return Ok(());
    }
    let why =
        format!("{describe}: a mirror writes on its file's writer, which a copy has not: run it at the file's home");
    Err(Error::new(ErrorKind::Unavailable, why))
}

/// A mirror's `replace` whose list comes in parts; [`Mirror::begin`] makes
/// one. Its parts wait outside memory until the commit; a run dropped
/// before it, or that no call reached for five minutes, writes nothing.
pub struct Run<T> {
    staged: Arc<Staged>,
    row: PhantomData<fn() -> T>,
}

impl<T> Run<T> {
    /// What the async API's run sends its parts and its commit through.
    #[cfg(feature = "async")]
    pub(crate) fn staged(&self) -> &Arc<Staged> {
        &self.staged
    }
}

impl<T> std::fmt::Debug for Run<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Run")
    }
}

impl<T: Serialize + DeserializeOwned> Run<T> {
    /// Gives a part of the list, checked as a `replace`'s list is: rows of
    /// the first part's shape, inside the scope, each key once in the whole
    /// run. A part that fails ends the run.
    pub fn add(&self, rows: &[T]) -> Result<()> {
        let listed = listed_of(rows).map_err(|error| error.within(self.staged.describe()))?;
        self.staged.add(listed)
    }

    /// Makes the scope what every part listed, as [`Mirror::replace`] makes
    /// it of one list, and answers what changed.
    pub fn commit(self) -> Result<Diff<T>> {
        self.staged.commit().and_then(Diff::of)
    }
}

impl<T: DeserializeOwned> Diff<T> {
    pub(crate) fn of(found: Found) -> Result<Diff<T>> {
        let columns: Arc<[String]> = found.columns.into();
        let decode =
            |rows: Vec<Vec<Value>>| Rows::of(Arc::clone(&columns), rows.into_iter().flatten().collect()).decode();
        let (before, after): (Vec<_>, Vec<_>) = found.changed.into_iter().unzip();
        let changed = decode(before)?.into_iter().zip(decode(after)?).map(|(before, after)| Changed { before, after });
        let new = found.added.len() - found.returned.len();
        let before = std::iter::repeat_with(|| None).take(new).chain(decode(found.returned)?.into_iter().map(Some));
        let added = before.zip(decode(found.added)?).map(|(before, after)| Added { before, after });
        Ok(Diff {
            added: added.collect(),
            changed: changed.collect(),
            gone: decode(found.gone)?,
            same: found.same,
            suspect: found.suspect,
            tag: found.tag,
        })
    }
}

/// The scope's columns and values, each value as SQLite keeps it.
fn scope_of<S: AsRef<str>, V: Serialize>(scope: &[(S, V)]) -> Result<Vec<(String, Value)>> {
    let value = |(column, value): &(S, V)| {
        let column = column.as_ref();
        let kept = to_value(value).map_err(|why| Error::invalid(format!("the scope's {column}: {why}")))?;
        Ok((column.to_owned(), kept))
    };
    scope.iter().map(value).collect()
}

/// A replace of the scope, held back by `guard`.
pub(crate) fn replace_of<S: AsRef<str>, V: Serialize>(scope: &[(S, V)], guard: Guard) -> Result<Mode> {
    Ok(Mode::Replace { scope: scope_of(scope)?, guard })
}

/// The program's rows as cells: one shape, their columns once.
pub(crate) fn listed_of<T: Serialize>(rows: &[T]) -> Result<Listed> {
    let mut listed = Listed::default();
    for (at, row) in rows.iter().enumerate() {
        let fields = row_of(row).map_err(|why| Error::invalid(format!("row {}: {why}", at + 1)))?;
        let (columns, values): (Vec<String>, Vec<Value>) = fields.into_iter().unzip();
        if at == 0 {
            listed.columns = columns;
        } else if columns != listed.columns {
            return Err(Error::invalid(format!("row {}: not the first row's columns: give rows of one shape", at + 1)));
        }
        listed.rows.push(values);
    }
    Ok(listed)
}

#[cfg(test)]
#[path = "mirror_tests.rs"]
mod tests;
