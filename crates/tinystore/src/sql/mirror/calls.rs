//! A mirror's calls as they run: on the writer in a shared commit, on a
//! reader for a difference only asked about, or inside a transaction of its
//! database; and the handles that guard a replace, name what a delta drops
//! and join a transaction.

use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::list::{Compared, Fits, Found, Given, Guard, Listed, Mode, Running, Shape, Source, mirror_on};
use super::{Diff, Mirror, Run, refuse_on_a_copy, replace_of};
use crate::sql::database::Database;
use crate::sql::run::Writer;
use crate::sql::values::{Value, row_of, to_value};
use crate::transaction::sealed::Sealed;
use crate::{Error, Result, Transaction, TxHandle};

/// A mirror's call whose rows are checked, waiting for the writer or a
/// reader: the Rust handle's and the wire's alike.
pub(crate) struct Prepared {
    db: Database,
    shape: Arc<Shape>,
    given: Given,
    mode: Mode,
    /// What its answer must fit before anything is written, over the wire.
    answer: Option<Fits>,
    describe: String,
}

impl Prepared {
    pub(crate) fn new(db: &Database, shape: Arc<Shape>, listed: Listed, mode: Mode) -> Result<Prepared> {
        let describe = format!("{}: mirror {}", db.shown(), shape.table);
        let given = Given::checked(&shape, listed, &mode).map_err(|error| error.within(&describe))?;
        Ok(Prepared { db: db.clone(), shape, given, mode, answer: None, describe })
    }

    /// The call, its answer held within `answer`.
    #[cfg(feature = "wire")]
    pub(crate) fn within(self, answer: Fits) -> Prepared {
        Prepared { answer: Some(answer), ..self }
    }

    pub(super) fn write(self) -> Result<Found> {
        refuse_on_a_copy(&self.db, &self.describe)?;
        let (db, describe, weight) = (self.db.clone(), self.describe.clone(), self.given.weight(&self.mode));
        db.file().write(weight, self.writing()).map_err(|error| error.within(describe))
    }

    /// The write without waiting: `done` is called with what it found on
    /// the thread that commits it.
    #[cfg(any(feature = "wire", feature = "async"))]
    pub(crate) fn submit(self, done: impl FnOnce(Result<Found>) + Send + 'static) {
        if let Err(error) = refuse_on_a_copy(&self.db, &self.describe) {
            return done(Err(error));
        }
        let (db, describe, weight) = (self.db.clone(), self.describe.clone(), self.given.weight(&self.mode));
        db.file().submit(weight, self.writing(), move |found| done(found.map_err(|error| error.within(describe))));
    }

    /// Checks the table on a reader, as an open of the mirror checks it, so
    /// that a mirror that cannot open never takes the writer.
    #[cfg(feature = "wire")]
    pub(crate) fn checked_on_a_reader(self) -> Result<Prepared> {
        let checked = self.db.file().read(|connection| super::table::check(connection, &self.shape).map(drop));
        checked.map_err(|error| error.within(&self.describe))?;
        Ok(self)
    }

    /// What the write would find, and nothing is written: what the table
    /// holds is read in one snapshot, and compared once it ended.
    pub(crate) fn diff(self) -> Result<Found> {
        let (given, memory) = ((&self.given, &self.mode), self.db.memory());
        let read =
            self.db.file().read(|connection| Compared::read(Source::Reader(connection), &self.shape, given, memory));
        let found = read.and_then(|compared| compared.found(&self.shape, &self.mode, self.answer));
        found.map(|(_, found)| found).map_err(|error| error.within(&self.describe))
    }

    /// The write inside a transaction of the mirror's database, in a
    /// savepoint of its own: it sees what the transaction wrote.
    pub(crate) fn write_in(&self, tx: &Transaction<'_>) -> Result<Found> {
        self.on(tx, |writer| {
            let running = Running { now: self.now(), memory: self.db.memory(), answer: self.answer };
            mirror_on(writer, &self.shape, (&self.given, &self.mode), &running)
        })
    }

    /// [`Prepared::diff`] inside a transaction of the mirror's database.
    pub(crate) fn diff_in(&self, tx: &Transaction<'_>) -> Result<Found> {
        self.on(tx, |writer| {
            let given = (&self.given, &self.mode);
            let compared = Compared::read(Source::Writer(writer), &self.shape, given, self.db.memory())?;
            compared.found(&self.shape, &self.mode, self.answer).map(|(_, found)| found)
        })
    }

    fn on<A>(&self, tx: &Transaction<'_>, work: impl FnOnce(&Writer<'_>) -> Result<A>) -> Result<A> {
        let taken = tx.takes(self.db.file(), &self.db.shown());
        let ran = taken.and_then(|()| tx.call(|raw| work(&Writer::new(raw, &self.db.base().commits))));
        ran.map_err(|error| error.within(&self.describe))
    }

    fn writing(self) -> impl FnOnce(&crate::sqlite::Tx<'_>) -> Result<Found> + Send + 'static {
        let (now, commits) = (self.now(), Arc::clone(&self.db.base().commits));
        let memory = Arc::clone(self.db.memory());
        let Prepared { shape, given, mode, answer, .. } = self;
        move |tx| {
            let running = Running { now, memory: &memory, answer };
            mirror_on(&Writer::new(tx, &commits), &shape, (&given, &mode), &running)
        }
    }

    /// The store's time, in the unit of the mirror's mark.
    fn now(&self) -> i64 {
        self.shape.unit.of(self.db.now())
    }
}

/// Where a mirror's call runs: in a commit of its own, or in a transaction.
enum On<'m, T> {
    Alone(&'m Mirror<T>),
    InTx(TxMirror<'m, T>),
}

impl<T> Clone for On<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for On<'_, T> {}

impl<'m, T> On<'m, T> {
    fn mirror(&self) -> &'m Mirror<T> {
        match self {
            On::Alone(mirror) => mirror,
            On::InTx(joined) => joined.mirror,
        }
    }
}

impl<T: Serialize + DeserializeOwned> On<'_, T> {
    fn write(&self, mode: Result<Mode>, rows: &[T]) -> Result<Diff<T>> {
        let prepared = self.mirror().prepare(mode, rows)?;
        let found = match self {
            On::Alone(_) => prepared.write(),
            On::InTx(joined) => prepared.write_in(joined.tx),
        };
        found.and_then(Diff::of)
    }

    fn diff(&self, mode: Result<Mode>, rows: &[T]) -> Result<Diff<T>> {
        let prepared = self.mirror().prepare(mode, rows)?;
        let found = match self {
            On::Alone(_) => prepared.diff(),
            On::InTx(joined) => prepared.diff_in(joined.tx),
        };
        found.and_then(Diff::of)
    }
}

/// A mirror's `replace` that may write nothing: when too few rows would stay
/// live, from [`Mirror::min_kept`], or when its difference is not the one
/// expected, from [`Mirror::if_same`]; one may have both.
pub struct Guarded<'m, T> {
    on: On<'m, T>,
    guard: Guard,
}

impl<'m, T> Guarded<'m, T> {
    pub(super) fn alone(mirror: &'m Mirror<T>) -> Guarded<'m, T> {
        Guarded { on: On::Alone(mirror), guard: Guard::default() }
    }

    /// As [`Mirror::min_kept`] guards it.
    pub fn min_kept(mut self, fraction: f64) -> Self {
        self.guard.min_kept = Some(fraction);
        self
    }

    /// As [`Mirror::if_same`] guards it.
    pub fn if_same(mut self, plan: impl AsRef<str>) -> Self {
        self.guard.if_same = Some(plan.as_ref().to_owned());
        self
    }
}

impl<T: Serialize + DeserializeOwned> Guarded<'_, T> {
    /// [`Mirror::replace`], which writes nothing when a guard holds it back.
    pub fn replace<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)], rows: &[T]) -> Result<Diff<T>> {
        self.on.write(replace_of(scope, self.guard.clone()), rows)
    }

    /// [`Mirror::diff`], `suspect` when the guard would hold its replace back.
    pub fn diff<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)], rows: &[T]) -> Result<Diff<T>> {
        self.on.diff(replace_of(scope, self.guard.clone()), rows)
    }

    /// [`Mirror::begin`], whose commit writes nothing when a guard holds it
    /// back. A run commits on its own, so inside a transaction it is
    /// `Invalid`: a `replace` there takes the whole list.
    pub fn begin<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)]) -> Result<Run<T>> {
        match self.on {
            On::Alone(mirror) => mirror.begin_in(replace_of(scope, self.guard.clone())),
            On::InTx(joined) => {
                let why = "a run commits on its own, never inside a transaction: replace takes the whole list there";
                Err(Error::invalid(why).within(joined.mirror.describe()))
            }
        }
    }
}

impl<T> std::fmt::Debug for Guarded<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Guarded({})", self.on.mirror().describe())
    }
}

/// A delta of a source's that names what it dropped too; [`Mirror::gone`]
/// makes one.
pub struct Delta<'m, T> {
    on: On<'m, T>,
    gone: Result<Vec<Vec<Value>>>,
}

impl<'m, T> Delta<'m, T> {
    pub(super) fn alone<K: Serialize>(mirror: &'m Mirror<T>, keys: &[K]) -> Delta<'m, T> {
        Delta { on: On::Alone(mirror), gone: keys_of(mirror, keys) }
    }
}

impl<T: Serialize + DeserializeOwned> Delta<'_, T> {
    /// Writes what `rows` adds and changes and marks the delta's keys gone,
    /// in one write, as [`Mirror::gone`] says.
    pub fn upsert(self, rows: &[T]) -> Result<Diff<T>> {
        self.on.write(self.gone.map(|gone| Mode::Upsert { gone }), rows)
    }
}

impl<T> std::fmt::Debug for Delta<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Delta({})", self.on.mirror().describe())
    }
}

/// The values of each key in the order of the mirror's key.
pub(crate) fn keys_of<T, K: Serialize>(mirror: &Mirror<T>, keys: &[K]) -> Result<Vec<Vec<Value>>> {
    let columns = &mirror.shape.key;
    let key = |(at, key): (usize, &K)| {
        key_of(columns, key).map_err(|why| Error::invalid(format!("gone key {}: {why}", at + 1)))
    };
    keys.iter().enumerate().map(key).collect()
}

/// A key from a struct or a map that carries its columns, from a tuple of
/// them, or, for a key of one column, from its value.
fn key_of<K: Serialize>(columns: &[String], key: &K) -> std::result::Result<Vec<Value>, String> {
    if let Ok(fields) = row_of(key) {
        let value = |column: &String| {
            let found = fields.iter().find(|(name, _)| name == column).map(|(_, value)| value.clone());
            found.ok_or_else(|| format!("it carries no column {column:?} of the key"))
        };
        return columns.iter().map(value).collect();
    }
    if let [_] = columns
        && let Ok(value) = to_value(key)
    {
        return Ok(vec![value]);
    }
    let parts = serde_json::to_value(key).map_err(|why| why.to_string())?;
    let parts = parts.as_array().filter(|parts| parts.len() == columns.len());
    let parts = parts.ok_or_else(|| format!("not a value a column of the key ({})", columns.join(", ")))?;
    parts.iter().map(to_value).collect()
}

impl<T> Sealed for Mirror<T> {}

impl<T> TxHandle for Mirror<T> {
    type InTx<'t>
        = TxMirror<'t, T>
    where
        Self: 't;

    fn in_tx<'t>(&'t self, tx: &'t Transaction<'t>) -> TxMirror<'t, T> {
        TxMirror { mirror: self, tx }
    }
}

/// A mirror's calls inside a transaction of its database, `tx.with(&works)`:
/// what they write commits with the transaction or not at all, and they see
/// what it wrote.
pub struct TxMirror<'t, T> {
    mirror: &'t Mirror<T>,
    tx: &'t Transaction<'t>,
}

impl<T> Clone for TxMirror<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for TxMirror<'_, T> {}

impl<T> std::fmt::Debug for TxMirror<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TxMirror({})", self.mirror.shape.table)
    }
}

impl<'t, T> TxMirror<'t, T> {
    /// [`Mirror::min_kept`], inside the transaction.
    pub fn min_kept(&self, fraction: f64) -> Guarded<'t, T> {
        Guarded { on: On::InTx(*self), guard: Guard::default() }.min_kept(fraction)
    }

    /// [`Mirror::if_same`], inside the transaction.
    pub fn if_same(&self, plan: impl AsRef<str>) -> Guarded<'t, T> {
        Guarded { on: On::InTx(*self), guard: Guard::default() }.if_same(plan)
    }

    /// [`Mirror::gone`], inside the transaction.
    pub fn gone<K: Serialize>(&self, keys: &[K]) -> Delta<'t, T> {
        Delta { on: On::InTx(*self), gone: keys_of(self.mirror, keys) }
    }
}

impl<T: Serialize + DeserializeOwned> TxMirror<'_, T> {
    /// [`Mirror::replace`], inside the transaction.
    pub fn replace<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)], rows: &[T]) -> Result<Diff<T>> {
        On::InTx(*self).write(replace_of(scope, Guard::default()), rows)
    }

    /// [`Mirror::diff`], inside the transaction: against what it wrote so far.
    pub fn diff<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)], rows: &[T]) -> Result<Diff<T>> {
        On::InTx(*self).diff(replace_of(scope, Guard::default()), rows)
    }

    /// [`Mirror::upsert`], inside the transaction.
    pub fn upsert(&self, rows: &[T]) -> Result<Diff<T>> {
        On::InTx(*self).write(Ok(Mode::Upsert { gone: Vec::new() }), rows)
    }
}
