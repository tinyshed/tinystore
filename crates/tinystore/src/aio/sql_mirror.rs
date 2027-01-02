//! A mirror whose calls are awaited: the blocking one's list, compared on
//! the writer in a shared commit, its answer decoded on the store's pool.

use std::future::Future;
use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::super::run;
use super::Database;
use crate::pool::Pool;
use crate::sql::{self, Diff, Found, Guard, Mode};
use crate::{Error, Result};

impl Database {
    /// A table that mirrors another system, as [`sql::Database::mirror`]
    /// opens one: its `replace` and `upsert` awaited.
    pub fn mirror<T>(&self, table: &str) -> MirrorBuilder<T> {
        MirrorBuilder { builder: self.db.mirror(table), pool: Arc::clone(&self.pool) }
    }
}

/// How an awaited mirror opens, with the blocking builder's options.
#[derive(Debug)]
#[must_use = "a mirror opens with `open`"]
pub struct MirrorBuilder<T> {
    builder: sql::MirrorBuilder<T>,
    pool: Arc<Pool>,
}

impl<T> MirrorBuilder<T> {
    /// The columns that name a row at the source, as [`sql::MirrorBuilder::key`] takes them.
    pub fn key<I: IntoIterator<Item = S>, S: Into<String>>(self, columns: I) -> Self {
        MirrorBuilder { builder: self.builder.key(columns), pool: self.pool }
    }

    /// The column that marks what the source dropped, as [`sql::MirrorBuilder::gone`] says.
    pub fn gone(self, mark: impl Into<sql::Mark>) -> Self {
        MirrorBuilder { builder: self.builder.gone(mark), pool: self.pool }
    }

    /// The columns whose change makes a row changed, as [`sql::MirrorBuilder::change_on`] says.
    pub fn change_on<I: IntoIterator<Item = S>, S: Into<String>>(self, columns: I) -> Self {
        MirrorBuilder { builder: self.builder.change_on(columns), pool: self.pool }
    }

    /// Opens the mirror as [`sql::MirrorBuilder::open`] does: a plain call,
    /// which reads the table's columns and indexes.
    pub fn open(self) -> Result<Mirror<T>> {
        self.builder.open().map(|mirror| Mirror { mirror, pool: self.pool })
    }
}

/// A table that mirrors another system whose calls are awaited, the same
/// mirror as [`sql::Mirror`]. Each call checks and converts its rows when it
/// is made, so that its future borrows nothing, and writes in its first poll.
#[derive(Clone, Debug)]
pub struct Mirror<T> {
    mirror: sql::Mirror<T>,
    pool: Arc<Pool>,
}

impl<T: Serialize + DeserializeOwned + Send + 'static> Mirror<T> {
    /// The scope made what `rows` lists, as [`sql::Mirror::replace`] makes it.
    pub fn replace<S: AsRef<str>, V: Serialize>(
        &self,
        scope: &[(S, V)],
        rows: &[T],
    ) -> impl Future<Output = Result<Diff<T>>> + Send + 'static {
        self.write(sql::replace_of(scope, Guard::default()), rows)
    }

    /// What `replace` would change by now, nothing written, as
    /// [`sql::Mirror::diff`] answers it.
    pub fn diff<S: AsRef<str>, V: Serialize>(
        &self,
        scope: &[(S, V)],
        rows: &[T],
    ) -> impl Future<Output = Result<Diff<T>>> + Send + 'static {
        self.ask(sql::replace_of(scope, Guard::default()), rows)
    }

    /// `replace` with its min_kept guard, as [`sql::Mirror::min_kept`] guards it.
    pub fn min_kept(&self, fraction: f64) -> Guarded<'_, T> {
        Guarded { mirror: self, guard: Guard::default() }.min_kept(fraction)
    }

    /// `replace` of one difference alone, as [`sql::Mirror::if_same`] guards it.
    pub fn if_same(&self, plan: impl AsRef<str>) -> Guarded<'_, T> {
        Guarded { mirror: self, guard: Guard::default() }.if_same(plan)
    }

    /// A `replace` whose list comes in parts, as [`sql::Mirror::begin`]
    /// begins one: its table checked now, its parts and commit awaited.
    pub fn begin<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)]) -> Result<Run<T>> {
        Ok(Run { run: self.mirror.begin(scope)?, pool: Arc::clone(&self.pool) })
    }

    /// What `rows` adds and changes, as [`sql::Mirror::upsert`] writes it.
    pub fn upsert(&self, rows: &[T]) -> impl Future<Output = Result<Diff<T>>> + Send + 'static {
        self.write(Ok(Mode::Upsert { gone: Vec::new() }), rows)
    }

    /// An upsert that marks the rows of `keys` gone in the same write, as
    /// [`sql::Mirror::gone`] says.
    pub fn gone<K: Serialize>(&self, keys: &[K]) -> Delta<'_, T> {
        Delta { mirror: self, mode: sql::keys_of(&self.mirror, keys).map(|gone| Mode::Upsert { gone }) }
    }

    /// Reads and compares on the store's pool, a dropped future's read
    /// stopped.
    fn ask(&self, mode: Result<Mode>, rows: &[T]) -> impl Future<Output = Result<Diff<T>>> + Send + 'static {
        let prepared = self.mirror.prepare(mode, rows);
        run::read(&self.pool, self.mirror.describe(), move || prepared?.diff().and_then(Diff::of))
    }

    fn write(&self, mode: Result<Mode>, rows: &[T]) -> impl Future<Output = Result<Diff<T>>> + Send + 'static {
        let (prepared, decoding) = (self.mirror.prepare(mode, rows), Arc::clone(&self.pool));
        run::write(&self.pool, self.mirror.describe(), move |answer| {
            let decode = move |found: Result<Found>| {
                // decoded on the pool, never on the thread that commits every write of the group
                decoding.run_always(Box::new(move || {
                    if answer.is_awaited() {
                        answer.send(found.and_then(Diff::of));
                    }
                }));
            };
            match prepared {
                Ok(prepared) => prepared.submit(decode),
                Err(error) => decode(Err::<Found, Error>(error)),
            }
        })
    }
}

/// A mirror a transaction of its database takes in, as the blocking one.
impl<T> crate::TxHandle for Mirror<T> {
    type InTx<'t>
        = sql::TxMirror<'t, T>
    where
        Self: 't;

    fn in_tx<'t>(&'t self, tx: &'t crate::Transaction<'t>) -> sql::TxMirror<'t, T> {
        crate::TxHandle::in_tx(&self.mirror, tx)
    }
}

impl<T> crate::transaction::sealed::Sealed for Mirror<T> {}

/// An awaited delta that names what the source dropped too, as
/// [`sql::Delta`]; [`Mirror::gone`] makes one.
#[derive(Debug)]
pub struct Delta<'m, T> {
    mirror: &'m Mirror<T>,
    mode: Result<Mode>,
}

impl<T: Serialize + DeserializeOwned + Send + 'static> Delta<'_, T> {
    /// Writes what `rows` adds and changes and marks the delta's keys gone,
    /// in one write.
    pub fn upsert(self, rows: &[T]) -> impl Future<Output = Result<Diff<T>>> + Send + 'static {
        self.mirror.write(self.mode, rows)
    }
}

/// An awaited mirror's `replace` with its guards, as [`sql::Guarded`];
/// [`Mirror::min_kept`] and [`Mirror::if_same`] make one.
#[derive(Debug)]
pub struct Guarded<'m, T> {
    mirror: &'m Mirror<T>,
    guard: Guard,
}

impl<T> Guarded<'_, T> {
    /// As [`sql::Mirror::min_kept`] guards it.
    pub fn min_kept(mut self, fraction: f64) -> Self {
        self.guard.min_kept = Some(fraction);
        self
    }

    /// As [`sql::Mirror::if_same`] guards it.
    pub fn if_same(mut self, plan: impl AsRef<str>) -> Self {
        self.guard.if_same = Some(plan.as_ref().to_owned());
        self
    }
}

impl<T: Serialize + DeserializeOwned + Send + 'static> Guarded<'_, T> {
    /// [`Mirror::replace`], which writes nothing when a guard holds it back.
    pub fn replace<S: AsRef<str>, V: Serialize>(
        &self,
        scope: &[(S, V)],
        rows: &[T],
    ) -> impl Future<Output = Result<Diff<T>>> + Send + 'static {
        self.mirror.write(sql::replace_of(scope, self.guard.clone()), rows)
    }

    /// [`Mirror::diff`], `suspect` when the guard would hold its replace back.
    pub fn diff<S: AsRef<str>, V: Serialize>(
        &self,
        scope: &[(S, V)],
        rows: &[T],
    ) -> impl Future<Output = Result<Diff<T>>> + Send + 'static {
        self.mirror.ask(sql::replace_of(scope, self.guard.clone()), rows)
    }

    /// [`Mirror::begin`], whose commit writes nothing when a guard holds it back.
    pub fn begin<S: AsRef<str>, V: Serialize>(&self, scope: &[(S, V)]) -> Result<Run<T>> {
        let run = self.mirror.mirror.begin_in(sql::replace_of(scope, self.guard.clone()))?;
        Ok(Run { run, pool: Arc::clone(&self.mirror.pool) })
    }
}

/// An awaited mirror's `replace` in parts, the same run as [`sql::Run`].
#[derive(Debug)]
pub struct Run<T> {
    run: sql::Run<T>,
    pool: Arc<Pool>,
}

impl<T: Serialize + DeserializeOwned + Send + 'static> Run<T> {
    /// Gives a part of the list, as [`sql::Run::add`] does, checked when
    /// the call is made.
    pub fn add(&self, rows: &[T]) -> impl Future<Output = Result<()>> + Send + 'static {
        let staged = Arc::clone(self.run.staged());
        let listed = sql::listed_of(rows).map_err(|error| error.within(staged.describe()));
        run::write(&self.pool, staged.describe().to_owned(), move |answer| match listed {
            Ok(listed) => staged.add_then(listed, move |kept| answer.send(kept)),
            Err(error) => answer.send(Err(error)),
        })
    }

    /// Makes the scope what every part listed, as [`sql::Run::commit`]
    /// does, its answer decoded on the store's pool.
    pub fn commit(self) -> impl Future<Output = Result<Diff<T>>> + Send + 'static {
        let (staged, decoding) = (Arc::clone(self.run.staged()), Arc::clone(&self.pool));
        run::write(&self.pool, staged.describe().to_owned(), move |answer| {
            let ran = Arc::clone(&staged);
            ran.commit_then(None, move |found: Result<Found>| {
                decoding.run_always(Box::new(move || {
                    drop(staged);
                    if answer.is_awaited() {
                        answer.send(found.and_then(Diff::of));
                    }
                }));
            });
        })
    }
}
