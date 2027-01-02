//! The async API's handles of the SQL engine, beside the blocking ones of
//! [`crate::sql`](mod@crate::sql): a database's reads, writes, batches and
//! transactions, and its tables' queries, each awaited.
//!
//! ```no_run
//! # use tinystore::sql;
//! # #[derive(serde::Deserialize)]
//! # struct Note { id: String, title: String, done: bool }
//! # async fn example() -> tinystore::Result<()> {
//! # let user_id = 42;
//! let store = tinystore::aio::Store::open("data", Default::default())?;
//! let db = store.database("app").migrations("migrations").open()?; // plain: a first open migrates
//! db.exec(sql!("insert into notes (id, author_id, title) values (?, ?, ?)", "0192f2a4", user_id, "Buy milk")).await?;
//! let mine: Vec<Note> = db.all(sql!("select id, title, done from notes where author_id = ?", user_id)).await?;
//! # Ok(())
//! # }
//! ```
//!
//! The handles are new types with the blocking names; everything else is
//! [`crate::sql`](mod@crate::sql)'s, used as it is: [`sql!`](crate::sql!)
//! and [`Sql`], the pieces such as [`sql::eq`], [`Done`],
//! [`Upsert`], [`Direction`], a batch's [`Write`] and a transaction's [`Tx`].
//!
//! # Where the work runs
//!
//! | A call                         | Runs                                      | Its future dropped once polled   |
//! |--------------------------------|-------------------------------------------|----------------------------------|
//! | a read, `db.all`, `query.list` | on the store's pool                       | stops, its statement too         |
//! | a read whose statement writes  | read on the pool, which queues its write  | commits once its read found that |
//! | `each`, a `Stream`             | its parts on the pool, a row as polled    | stops, its reader given back     |
//! | a write, `db.exec`, `insert`   | queued in its first poll, led on the pool | commits                          |
//! | a transaction, `db.tx`         | its closure, on the pool, in a line       | runs to its end                  |
//!
//! A read is a database's `all`, `one` and `scalar`, and a query's `all`,
//! `one`, `scalar`, `count`, `explain` and `list`: dropped, its statement is
//! interrupted and its reader given back. A statement that writes, as one
//! with `returning` does, is queued at the writer by the read that finds it
//! writes, and from then on it commits as a write does; one the database
//! knows writes is queued in its first poll. A write is a database's `exec`
//! and `batch`, and a table's `insert`, `insert_all`, `upsert`,
//! `upsert_all`, `update` and `delete`: polled, it commits with its group
//! whether or not its future is still awaited.
//!
//! None commits, syncs the disk or waits on the thread that polls its
//! future: a commit's lead goes to the store's pool. A call converts its
//! arguments and clones its handle when it is made, so that its future
//! borrows nothing and a program can spawn it; it does nothing before its
//! first poll. Rows are decoded as `T` on the store's pool, a read's on the
//! thread that read them and a write's once its commit ended, so a row's
//! type is `Send + 'static`.

use std::fmt;
use std::future::Future;
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::oneshot::{Answer, Pending, pending};
use super::run;
use crate::polled;
use crate::pool::Pool;
use crate::sql::{self, Direction, Done, Edit, Migrations, Paging, Parts, Rows, Sees, Sql, Tx, Upsert, Wanted, Write};
use crate::{Durability, Error, Page, Result};
pub use each::Each;

impl super::Store {
    /// The application's database `name`, `sql/<name>.db` in the store's
    /// directory, as [`crate::Store::database`] opens it:
    ///
    /// ```no_run
    /// # async fn example() -> tinystore::Result<()> {
    /// # let store = tinystore::aio::Store::open("data", Default::default())?;
    /// let db = store.database("app").migrations("migrations").open()?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn database(&self, name: &str) -> DatabaseBuilder {
        DatabaseBuilder { builder: self.blocking().database(name), pool: Arc::clone(self.pool()) }
    }

    /// Reads several of the store's databases in one statement, each by its
    /// name as SQL's schema, as [`crate::Store::reader`] does: a plain call,
    /// made once beside the databases, whose reads are awaited.
    ///
    /// ```no_run
    /// # async fn example() -> tinystore::Result<()> {
    /// # let store = tinystore::aio::Store::open("data", Default::default())?;
    /// # let (lms, university) = (store.database("lms").open()?, store.database("university").open()?);
    /// let both = store.reader([&lms, &university])?;
    /// let enrolled: i64 = both
    ///     .scalar("select count(*) from lms.enrolments e join university.courses c on c.id = e.course_id")
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn reader<'a>(&self, databases: impl IntoIterator<Item = &'a Database>) -> Result<Reader> {
        let reader = self.blocking().reader(databases.into_iter().map(Database::blocking))?;
        Ok(Reader { db: Database { db: reader.database().clone(), pool: Arc::clone(self.pool()) } })
    }
}

/// How a database opens; [`Store::database`](super::Store::database) makes
/// one, with the blocking builder's options.
#[derive(Debug)]
#[must_use = "a database opens with `open`"]
pub struct DatabaseBuilder {
    builder: sql::DatabaseBuilder,
    pool: Arc<Pool>,
}

impl DatabaseBuilder {
    /// The migrations the file must have applied, as
    /// [`sql::DatabaseBuilder::migrations`] takes them.
    pub fn migrations(self, migrations: impl Into<Migrations>) -> Self {
        DatabaseBuilder { builder: self.builder.migrations(migrations), pool: self.pool }
    }

    /// How far its commits go before they return, as
    /// [`sql::DatabaseBuilder::durability`] says.
    pub fn durability(self, durability: Durability) -> Self {
        DatabaseBuilder { builder: self.builder.durability(durability), pool: self.pool }
    }

    /// Whether backups take the database, as
    /// [`sql::DatabaseBuilder::backup`] says: a fork opens again with `false`.
    pub fn backup(self, backup: bool) -> Self {
        DatabaseBuilder { builder: self.builder.backup(backup), pool: self.pool }
    }

    /// Keeps a copy of the database from before each migration an open
    /// applies, the newest so many, as
    /// [`sql::DatabaseBuilder::migration_copies`] does.
    pub fn migration_copies(self, copies: u32) -> Self {
        DatabaseBuilder { builder: self.builder.migration_copies(copies), pool: self.pool }
    }

    /// Opens the database as [`sql::DatabaseBuilder::open`] does: a plain
    /// call, made once at start, since a first open applies and checks the
    /// migrations.
    pub fn open(self) -> Result<Database> {
        self.builder.open().map(|db| Database { db, pool: self.pool })
    }
}

/// Several databases read by one statement, its calls awaited, from
/// [`Store::reader`](super::Store::reader). Clones share its connections.
#[derive(Clone)]
pub struct Reader {
    db: Database,
}

impl Reader {
    /// The rows a statement gives, as [`Database::all`] reads them.
    pub fn all<T>(&self, statement: impl Into<Sql>) -> impl Future<Output = Result<Vec<T>>> + Send + 'static
    where
        T: DeserializeOwned + Send + 'static,
    {
        self.db.all(statement)
    }

    /// The one row a statement gives, or none, as [`Database::one`] reads it.
    pub fn one<T>(&self, statement: impl Into<Sql>) -> impl Future<Output = Result<Option<T>>> + Send + 'static
    where
        T: DeserializeOwned + Send + 'static,
    {
        self.db.one(statement)
    }

    /// The one value of the one row a statement gives, as
    /// [`Database::scalar`] reads it.
    pub fn scalar<T>(&self, statement: impl Into<Sql>) -> impl Future<Output = Result<T>> + Send + 'static
    where
        T: DeserializeOwned + Send + 'static,
    {
        self.db.scalar(statement)
    }

    /// The rows a statement gives, one at a time, as [`Database::each`]
    /// walks them.
    pub fn each<T>(&self, statement: impl Into<Sql>) -> Each<T>
    where
        T: DeserializeOwned + Send + 'static,
    {
        self.db.each(statement)
    }

    /// The columns a statement answers, as [`Database::describe`] says them.
    pub fn describe(
        &self,
        statement: impl Into<Sql>,
    ) -> impl Future<Output = Result<Vec<sql::Column>>> + Send + 'static {
        self.db.describe(statement)
    }
}

impl fmt::Debug for Reader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Reader({})", self.db.name())
    }
}

/// An application's database whose calls are awaited: the same file,
/// writer and readers as [`sql::Database`], and the same database when one
/// is made from the other. Clones share it, and it closes with its store.
#[derive(Clone)]
pub struct Database {
    db: sql::Database,
    pool: Arc<Pool>,
}

impl Database {
    pub fn name(&self) -> &str {
        self.db.name()
    }

    /// The same database, for its blocking calls.
    pub fn blocking(&self) -> &sql::Database {
        &self.db
    }

    /// A statement bound to this database, for a stream's `where`, as
    /// [`sql::Database::statement`] binds one: nothing runs until a query
    /// reads it, as it starts on the store's pool.
    pub fn statement(&self, statement: impl Into<Sql>) -> sql::BoundStatement {
        self.db.statement(statement)
    }

    #[cfg(any(feature = "kv", feature = "jobs", feature = "blobs", feature = "records"))]
    pub(crate) fn pool(&self) -> &Arc<Pool> {
        &self.pool
    }

    /// The rows a statement gives, each read as a `T`, as
    /// [`sql::Database::all`] reads them. A statement that writes, as one
    /// with `returning` does, is queued at the writer by the read that finds
    /// it writes, and from then on it commits whether or not its future is
    /// still awaited.
    pub fn all<T>(&self, statement: impl Into<Sql>) -> impl Future<Output = Result<Vec<T>>> + Send + 'static
    where
        T: DeserializeOwned + Send + 'static,
    {
        self.rows(statement.into(), Wanted::All, Rows::decode::<T>)
    }

    /// The one row a statement gives, or none, as [`sql::Database::one`]
    /// reads it; it runs as [`Database::all`] does.
    pub fn one<T>(&self, statement: impl Into<Sql>) -> impl Future<Output = Result<Option<T>>> + Send + 'static
    where
        T: DeserializeOwned + Send + 'static,
    {
        self.rows(statement.into(), Wanted::One, |rows| Ok(rows.decode::<T>()?.into_iter().next()))
    }

    /// The one value of the one row a statement gives, as
    /// [`sql::Database::scalar`] reads it; it runs as [`Database::all`] does.
    pub fn scalar<T>(&self, statement: impl Into<Sql>) -> impl Future<Output = Result<T>> + Send + 'static
    where
        T: DeserializeOwned + Send + 'static,
    {
        self.rows(statement.into(), Wanted::Scalar, Rows::scalar::<T>)
    }

    /// The columns a statement answers, in its order, with the types their
    /// tables declare, as [`sql::Database::describe`] says them: compiled on
    /// a reader on the store's pool, and nothing of it run.
    pub fn describe(
        &self,
        statement: impl Into<Sql>,
    ) -> impl Future<Output = Result<Vec<sql::Column>>> + Send + 'static {
        let (db, statement) = (self.db.clone(), statement.into());
        run::read(&self.pool, self.what("a read"), move || db.describe(statement))
    }

    /// The rows a statement gives, one at a time, as [`sql::Database::each`]
    /// walks them: a `Stream` whose parts are read on the store's pool from
    /// one snapshot, each row decoded as it is polled, so that memory holds
    /// a part and not the rows. Its walk begins at its first poll; past five
    /// seconds of one snapshot it fails `limit`.
    pub fn each<T>(&self, statement: impl Into<Sql>) -> Each<T>
    where
        T: DeserializeOwned + Send + 'static,
    {
        Each::new(self.clone(), Ok(statement.into()), None, Arc::from([]))
    }

    /// Runs a write once it is durable, sharing a commit with the writes of
    /// other callers, as [`sql::Database::exec`] does. On a copy it is passed
    /// to the home from a thread of its own, which waits for the home's
    /// answer.
    pub fn exec(&self, statement: impl Into<Sql>) -> impl Future<Output = Result<Done>> + Send + 'static {
        self.exec_of(Ok(statement.into()))
    }

    /// Runs writes known before they run as one, all of them or none, as
    /// [`sql::Database::batch`] does: statements, and jobs' adds of queues
    /// opened from the database, `queue.adding(&job)`.
    pub fn batch<I>(&self, writes: I) -> impl Future<Output = Result<Vec<Done>>> + Send + 'static
    where
        I: IntoIterator,
        I::Item: Into<Write>,
    {
        let (db, writes) = (self.db.clone(), writes.into_iter().map(Into::into).collect::<Vec<Write>>());
        run::write(&self.pool, self.what("a batch"), move |answer| {
            db.batch_then(writes, move |done| answer.send(done));
        })
    }

    /// Runs `work` in a transaction that holds the writer, as
    /// [`sql::Database::tx`] does, on a thread of the store's pool: `work` is
    /// blocking, so it must not wait for the program's awaits, and it runs on
    /// no executor's thread. Inside, a bucket or a queue opened from the
    /// database joins it through `tx.with(&handle)`.
    ///
    /// The database's transactions wait in one line, one at a time in the
    /// order they were polled, whether awaited or asked for over the wire;
    /// those waiting hold no thread. Its five seconds count from its first
    /// poll, its wait in the line among them. A panic in `work` rolls the
    /// transaction back and is resumed at the `.await`.
    ///
    /// ```no_run
    /// # use tinystore::sql;
    /// # async fn example(db: tinystore::aio::sql::Database, flight_id: i64) -> tinystore::Result<()> {
    /// let booked = db
    ///     .tx(move |tx| -> tinystore::Result<bool> {
    ///         let left: i64 = tx.scalar(sql!("select seats_left from flights where id = ?", flight_id))?;
    ///         if left == 0 {
    ///             return Ok(false); // sold out: nothing is written
    ///         }
    ///         tx.exec(sql!("update flights set seats_left = seats_left - 1 where id = ?", flight_id))?;
    ///         Ok(true)
    ///     })
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn tx<T, E, F>(&self, work: F) -> impl Future<Output = Result<T, E>> + Send + 'static
    where
        F: FnOnce(&Tx<'_>) -> Result<T, E> + Send + 'static,
        T: Send + 'static,
        E: From<Error> + Send + 'static,
    {
        let database = self.clone();
        async move {
            let started = database.db.now();
            let ran = database.run_in_line("a transaction", move |db| Ok(db.tx_since(started, work)));
            ran.await.unwrap_or_else(|error| Err(E::from(error)))
        }
    }

    /// Runs `work` as a transaction, says every row it changed and rolls it
    /// back, as [`sql::Database::preview`] does: on the store's pool and in
    /// the line [`Database::tx`] waits in.
    ///
    /// ```no_run
    /// # async fn example(db: tinystore::aio::sql::Database) -> tinystore::Result<()> {
    /// let preview = db.preview(|tx| tx.exec("update tasks set status = 'done' where list = 4")).await?;
    /// println!("{} rows would change", preview.changes.len());
    /// # Ok(())
    /// # }
    /// ```
    pub fn preview<T, E, F>(&self, work: F) -> impl Future<Output = Result<sql::Preview<T>, E>> + Send + 'static
    where
        F: FnOnce(&Tx<'_>) -> Result<T, E> + Send + 'static,
        T: Send + 'static,
        E: From<Error> + Send + 'static,
    {
        let database = self.clone();
        async move {
            let started = database.db.now();
            let ran = database.run_in_line("a preview", move |db| Ok(db.preview_since(started, work)));
            ran.await.unwrap_or_else(|error| Err(E::from(error)))
        }
    }

    /// Takes back what the transaction that gave `undo` changed, as
    /// [`sql::Database::undo`] does, in the line [`Database::tx`] waits in;
    /// once polled it runs to its end.
    ///
    /// ```no_run
    /// # async fn example(db: tinystore::aio::sql::Database, undo: String) -> tinystore::Result<()> {
    /// let back = db.undo(&undo).await?;
    /// println!("{} rows went back, {} were changed since", back.undone, back.skipped.len());
    /// # Ok(())
    /// # }
    /// ```
    pub fn undo(&self, undo: &str) -> impl Future<Output = Result<sql::Undone>> + Send + 'static + use<> {
        let undo = undo.to_owned();
        self.run_in_line("an undo", move |db| db.undo(&undo))
    }

    /// [`Database::undo`] of all of it or none, as
    /// [`sql::Database::undo_if_unchanged`] does.
    pub fn undo_if_unchanged(&self, undo: &str) -> impl Future<Output = Result<sql::Undone>> + Send + 'static + use<> {
        let undo = undo.to_owned();
        self.run_in_line("an undo", move |db| db.undo_if_unchanged(&undo))
    }

    /// Runs `work` on the store's pool in the database's line, after what
    /// was polled before it, whether awaited or asked for over the wire:
    /// what holds the file's writer alone waits there on no thread, a
    /// transaction or a drop of a table's index. Once polled it runs to its
    /// end, whether or not its future is still awaited.
    pub(crate) fn run_in_line<T, F>(
        &self,
        call: &str,
        work: F,
    ) -> impl Future<Output = Result<T>> + Send + 'static + use<T, F>
    where
        F: FnOnce(&sql::Database) -> Result<T> + Send + 'static,
        T: Send + 'static,
    {
        let db = self.db.clone();
        run::blocking(&self.pool, Some(db.line()), self.what(call), move || work(&db))
    }

    /// A table of the database, typed where it opens, as
    /// [`sql::Database::table`] gives one: its inserts and upserts, and its
    /// queries, each awaited. It costs nothing until its first call.
    pub fn table<T>(&self, name: &str) -> Table<T> {
        Table { query: Query { database: self.clone(), parts: Parts::of_table(name), row: PhantomData } }
    }

    /// A statement's answer, which `finish` makes of its rows on the store's
    /// pool. A statement the database knows writes is queued at the writer
    /// in the first poll. Any other is read on the pool first, and the read
    /// that finds it writes queues it there and then: from that moment it
    /// commits whether or not its future is still awaited (DUR-11).
    fn rows<A, F>(&self, statement: Sql, wanted: Wanted, finish: F) -> impl Future<Output = Result<A>> + Send + 'static
    where
        A: Send + 'static,
        F: FnOnce(Rows) -> Result<A> + Send + 'static,
    {
        let start = if self.db.known_to_write(&statement) {
            Start::Written(self.written(statement, wanted, finish))
        } else {
            // made here, where the caller's tokens are, so that they reach the read on the pool
            let database = self.clone();
            let read = move || database.probed((statement, wanted), finish);
            Start::Read(run::read(&self.pool, self.what("a read"), read))
        };
        async move {
            match start {
                Start::Written(written) => written.await,
                Start::Read(read) => match read.await? {
                    Probed::Answered(answer) => Ok(answer),
                    Probed::Queued(written) => written.await,
                },
            }
        }
    }

    /// A statement known to write, queued at the writer in its first poll.
    fn written<A, F>(
        &self,
        statement: Sql,
        wanted: Wanted,
        finish: F,
    ) -> impl Future<Output = Result<A>> + Send + 'static
    where
        A: Send + 'static,
        F: FnOnce(Rows) -> Result<A> + Send + 'static,
    {
        let database = self.clone();
        let queue = move |answer| database.queue_write((statement, wanted), finish, answer);
        run::write(&self.pool, self.what("a write"), queue)
    }

    /// Reads a statement on a reader and makes its answer there; run on the
    /// pool. One that writes is queued at the writer from this thread, its
    /// commit led on the pool, before the read answers: a future dropped once
    /// its read found that it writes still commits it.
    fn probed<A, F>(&self, (statement, wanted): (Sql, Wanted), finish: F) -> Result<Probed<A>>
    where
        A: Send + 'static,
        F: FnOnce(Rows) -> Result<A> + Send + 'static,
    {
        let fail = self.db.failed_by(&statement);
        match self.db.probed::<Rows>(&statement, wanted) {
            Ok(Some(rows)) => finish(rows).map(Probed::Answered).map_err(fail),
            Ok(None) => {
                let (answer, answered) = pending(self.what("a write"));
                // a cancel stops reads alone: the token this read runs under stops nothing of the write
                polled::leading_on(&run::lead_on(&self.pool), || self.queue_write((statement, wanted), finish, answer));
                Ok(Probed::Queued(answered))
            }
            Err(error) => Err(fail(error)),
        }
    }

    /// Queues a statement that writes at the writer, and sends `answer` what
    /// `finish` makes of its rows once its commit ends. Called inside
    /// `polled::leading_on`, so that a commit it would lead goes to the pool.
    ///
    /// `finish` runs on the pool, never on the thread that led the commit:
    /// that thread answers every write of the commit before it leads the
    /// next, and it may be a blocking caller's, so decoding the rows of a
    /// large `insert_all` there would hold back every write queued behind
    /// them. The decoding runs even as the store closes, since the write it
    /// answers committed, and not at all once the future is gone.
    fn queue_write<A, F>(&self, (statement, wanted): (Sql, Wanted), finish: F, answer: Answer<A>)
    where
        A: Send + 'static,
        F: FnOnce(Rows) -> Result<A> + Send + 'static,
    {
        let (fail, pool) = (self.db.failed_by(&statement), Arc::clone(&self.pool));
        self.db.written_rows_then(statement, wanted, move |rows: Result<Rows>| match rows {
            Ok(rows) => pool.run_always(Box::new(move || {
                if !answer.is_awaited() {
                    return;
                }
                match catch_unwind(AssertUnwindSafe(|| finish(rows).map_err(fail))) {
                    Ok(made) => answer.send(made),
                    Err(payload) => answer.panicked(payload),
                }
            })),
            Err(error) => answer.send(Err(error)),
        });
    }

    /// A write that gives no rows, or what refused it before it was made,
    /// answered in its first poll.
    fn exec_of(&self, statement: Result<Sql>) -> impl Future<Output = Result<Done>> + Send + 'static {
        let db = self.db.clone();
        run::write(&self.pool, self.what("a write"), move |answer| match statement {
            Ok(statement) => db.exec_then(statement, move |done| answer.send(done)),
            Err(error) => answer.send(Err(error)),
        })
    }

    /// An edit of a table's rows, as [`sql::Query::update`] runs one: alone,
    /// or, with `if_version`, in a transaction in the database's line, with
    /// the read that tells why it changed no row; on a copy of a node,
    /// passed on to its home from a thread of its own, as `exec` is.
    fn edited(&self, edit: Result<Edit>) -> impl Future<Output = Result<Done>> + Send + 'static {
        let (alone, check) = match edit {
            Ok(edit) if edit.checks_version() && !self.db.file().is_copy() => {
                (None, Some(self.tx(move |tx| edit.run_in(tx))))
            }
            alone => {
                let db = self.db.clone();
                let written = run::write(&self.pool, self.what("a write"), move |answer| match alone {
                    Ok(edit) if edit.checks_version() => {
                        std::thread::spawn(move || answer.send(edit.passed_on(&db)));
                    }
                    Ok(edit) => db.exec_then(edit.into_statement(), move |done| answer.send(done)),
                    Err(error) => answer.send(Err(error)),
                });
                (Some(written), None)
            }
        };
        async move {
            match (alone, check) {
                (Some(alone), _) => alone.await,
                (None, Some(check)) => check.await,
                (None, None) => Err(Error::internal("an edit with nothing to run")),
            }
        }
    }

    /// A call of the database as its errors name it: `sql app: a read`.
    fn what(&self, call: &str) -> String {
        format!("{}: {call}", self.db.shown())
    }
}

/// How a statement's answer starts: a read on the pool, or, for a statement
/// the database knows writes, its write.
enum Start<R, W> {
    Read(R),
    Written(W),
}

/// What a read of a statement found: its answer, or that it writes, and the
/// answer of the write it queued.
enum Probed<A> {
    Answered(A),
    Queued(Pending<A>),
}

impl From<sql::Database> for Database {
    /// The same database, its calls awaited: a clone of its handle, never a
    /// second database. One whose store closed answers every call `Closed`.
    fn from(db: sql::Database) -> Database {
        let pool = db.store().map_or_else(|_| Pool::stopped(), |store| Pool::of_or_stopped(&store));
        Database { db, pool }
    }
}

impl fmt::Debug for Database {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.db, f)
    }
}

/// A query on a table whose calls are awaited, built as
/// [`sql::Query`] is: each step returns a new query, so that the first
/// stays as it was. `all`, `one`, `scalar`, `count`, `explain` and `list`
/// read on the store's pool; `update` and `delete` write.
///
/// ```no_run
/// # use tinystore::sql::{self, Direction};
/// # #[derive(serde::Serialize, serde::Deserialize)] struct Order { id: String }
/// # async fn example(db: tinystore::aio::sql::Database) -> tinystore::Result<()> {
/// let urgent: Vec<Order> = db
///     .table::<Order>("orders")
///     .filter(sql::eq("status", "pending"))
///     .order_by("created_at", Direction::Desc)
///     .limit(50)
///     .all()
///     .await?;
/// # Ok(())
/// # }
/// ```
pub struct Query<T> {
    database: Database,
    parts: Parts,
    row: PhantomData<fn() -> T>,
}

/// A table whose calls are awaited: its queries, and its rows' inserts and
/// upserts, as [`sql::Table`] has them. `Deref`s to the query of all its
/// rows.
pub struct Table<T> {
    query: Query<T>,
}

impl<T> std::ops::Deref for Table<T> {
    type Target = Query<T>;

    fn deref(&self) -> &Query<T> {
        &self.query
    }
}

impl<T> Table<T> {
    pub fn name(&self) -> &str {
        self.query.parts.table()
    }

    /// Marks a row deleted rather than deleting it, as [`sql::Table::deleted`] does.
    #[must_use]
    pub fn deleted(mut self, mark: impl Into<sql::Mark>) -> Self {
        self.query.parts.track_deleted(mark.into());
        self.declare();
        self
    }

    /// Counts a row's versions, as [`sql::Table::version`] does.
    #[must_use]
    pub fn version(mut self, column: &str) -> Self {
        self.query.parts.track_version(column);
        self.declare();
        self
    }

    /// Keeps each row as it was before an edit changed it, as
    /// [`sql::Table::keep_history`] does.
    #[must_use]
    pub fn keep_history(mut self, history: sql::History) -> Self {
        let clock = self.query.database.db.clock();
        self.query.parts.track_history(sql::Keeper { history, clock });
        self.declare();
        self
    }

    fn declare(&self) {
        self.query.parts.declare(self.query.database.db.row_changes());
    }
}

impl<T: DeserializeOwned + Send + 'static> Table<T> {
    /// The past versions of the row under `key`, the newest first, as
    /// [`sql::Table::history`] reads them, on the store's pool.
    pub fn history<K: Serialize + ?Sized>(
        &self,
        key: &K,
    ) -> impl Future<Output = Result<Vec<sql::Past<T>>>> + Send + 'static {
        let (parts, key, database) = (self.query.parts.clone(), sql::key_of(key), self.query.database.clone());
        let named = self.query.clone();
        async move {
            let columns = named.built(parts.key_sql())?;
            let columns = database.rows(columns, Wanted::All, Rows::decode::<String>).await?;
            let past = named.built(key.and_then(|key| parts.past_sql(&columns, key)))?;
            database.rows(past, Wanted::All, move |rows| parts.past(rows)).await
        }
    }
}

impl<T: Serialize + DeserializeOwned + Send + 'static> Table<T> {
    /// Inserts a row and gives it back as the file keeps it, as
    /// [`sql::Table::insert`] does. The row is encoded when the call is made.
    pub fn insert(&self, row: &T) -> impl Future<Output = Result<T>> + Send + 'static {
        let inserted = self.insert_all(std::slice::from_ref(row));
        async move { inserted.await?.pop().ok_or_else(|| Error::internal("an insert that gave back no row")) }
    }

    /// Inserts rows of one shape as one write, all of them or none, as
    /// [`sql::Table::insert_all`] does.
    pub fn insert_all(&self, rows: &[T]) -> impl Future<Output = Result<Vec<T>>> + Send + 'static {
        let statement = (!rows.is_empty()).then(|| sql::insert_sql(&self.query.parts, rows)).transpose();
        let written = statement.map(|statement| {
            statement.map(|statement| self.query.database.written(statement, Wanted::All, Rows::decode::<T>))
        });
        async move {
            match written? {
                Some(written) => written.await,
                None => Ok(Vec::new()),
            }
        }
    }

    /// Inserts a row, or updates the row that holds its key, as
    /// [`sql::Table::upsert`] does; `None` when the upsert's condition kept
    /// that row.
    pub fn upsert(&self, row: &T, upsert: Upsert) -> impl Future<Output = Result<Option<T>>> + Send + 'static {
        let statement = self.query.built(sql::upsert_sql(&self.query.parts, std::slice::from_ref(row), upsert));
        let written = statement.map(|statement| {
            self.query.database.written(statement, Wanted::One, |rows| Ok(rows.decode::<T>()?.into_iter().next()))
        });
        async move { written?.await }
    }

    /// Upserts rows of one shape as one statement, all of them or none, as
    /// [`sql::Table::upsert_all`] does. The rows are encoded when the call is
    /// made.
    pub fn upsert_all(&self, rows: &[T], upsert: Upsert) -> impl Future<Output = Result<Vec<T>>> + Send + 'static {
        let statement = upsert
            .check()
            .and_then(|()| (!rows.is_empty()).then(|| sql::upsert_sql(&self.query.parts, rows, upsert)).transpose());
        let statement = self.query.built(statement);
        let written = statement.map(|statement| {
            statement.map(|statement| self.query.database.written(statement, Wanted::All, Rows::decode::<T>))
        });
        async move {
            match written? {
                Some(written) => written.await,
                None => Ok(Vec::new()),
            }
        }
    }
}

impl<T> Query<T> {
    /// Adds a condition with `and`, as [`sql::Query::filter`] does.
    #[must_use]
    pub fn filter(&self, condition: impl Into<Sql>) -> Self {
        self.with(|parts| parts.filter(condition.into()))
    }

    /// The columns a row holds, as SQL text, and the shape of the row they
    /// make, as [`sql::Query::select`] says.
    pub fn select<S>(&self, columns: impl Into<Sql>) -> Query<S> {
        let mut parts = self.parts.clone();
        parts.select(columns.into());
        Query { database: self.database.clone(), parts, row: PhantomData }
    }

    /// Gives each row the rows of another query as a list under `name`, as
    /// [`sql::Query::include`] does, in the same statement.
    #[must_use]
    pub fn include<C>(&self, name: &str, query: &Query<C>) -> Self {
        self.with(|parts| parts.include(name, &query.parts))
    }

    /// Joins a table, by its name or by its handle, on a condition, as
    /// [`sql::Query::join`] does.
    #[must_use]
    pub fn join(&self, table: impl Into<sql::Joined>, on: impl Into<Sql>) -> Self {
        self.with(|parts| parts.join(table.into(), on.into(), Some(self.database.db.ruled())))
    }

    /// Joins a table whose columns may be null where no row of it meets the condition.
    #[must_use]
    pub fn left_join(&self, table: impl Into<sql::Joined>, on: impl Into<Sql>) -> Self {
        self.with(|parts| parts.left_join(table.into(), on.into(), Some(self.database.db.ruled())))
    }

    /// Groups the rows by columns, quoted as names.
    #[must_use]
    pub fn group_by<I: IntoIterator<Item = S>, S: AsRef<str>>(&self, columns: I) -> Self {
        self.with(|parts| parts.group_by(columns))
    }

    /// A condition on the groups, as `filter` takes one.
    #[must_use]
    pub fn having(&self, condition: impl Into<Sql>) -> Self {
        self.with(|parts| parts.having(condition.into()))
    }

    /// Orders the rows by a column, quoted as a name.
    #[must_use]
    pub fn order_by(&self, column: &str, direction: Direction) -> Self {
        self.with(|parts| parts.order_by(column, direction))
    }

    /// Orders the rows by a piece of SQL: `sql!("lower(title)")`.
    #[must_use]
    pub fn order_by_sql(&self, piece: impl Into<Sql>, direction: Direction) -> Self {
        self.with(|parts| parts.order_by_sql(piece.into(), direction))
    }

    #[must_use]
    pub fn limit(&self, rows: u64) -> Self {
        self.with(|parts| parts.limit(rows))
    }

    #[must_use]
    pub fn offset(&self, rows: u64) -> Self {
        self.with(|parts| parts.offset(rows))
    }

    /// The text and the values the query sends, to read or to log.
    pub fn to_sql(&self) -> Result<Sql> {
        self.parts.to_sql()
    }

    /// How many rows the conditions match, or how many groups, as
    /// [`sql::Query::count`] counts them.
    pub fn count(&self) -> impl Future<Output = Result<u64>> + Send + 'static {
        let counted =
            self.parts.count_sql().map(|statement| self.database.rows(statement, Wanted::Scalar, Rows::scalar));
        async move { counted?.await }
    }

    /// SQLite's plan for the query, a line a step.
    pub fn explain(&self) -> impl Future<Output = Result<Vec<String>>> + Send + 'static {
        let planned =
            self.parts.explain_sql().map(|statement| self.database.rows(statement, Wanted::All, sql::plan_of));
        async move { planned?.await }
    }

    /// Sets columns of the rows the conditions match, as
    /// [`sql::Query::update`] does, and says how many changed.
    pub fn update<I, S>(&self, sets: I) -> impl Future<Output = Result<Done>> + Send + 'static
    where
        I: IntoIterator<Item = (S, Sql)>,
        S: AsRef<str>,
    {
        self.database.edited(self.built(self.parts.update_sql(sets, None)))
    }

    /// Deletes the rows the conditions match, or marks them on a table with
    /// a deleted column, as [`sql::Query::delete`] does, and says how many.
    pub fn delete(&self) -> impl Future<Output = Result<Done>> + Send + 'static {
        self.database.edited(self.built(self.parts.delete_sql(|| self.database.db.now(), None)))
    }

    /// The query of every row, as [`sql::Query::with_deleted`] reads them.
    #[must_use]
    pub fn with_deleted(&self) -> Self {
        self.with(|parts| parts.sees(Sees::All))
    }

    /// The query of the marked rows alone, as [`sql::Query::deleted_only`] reads them.
    #[must_use]
    pub fn deleted_only(&self) -> Self {
        self.with(|parts| parts.sees(Sees::Deleted))
    }

    /// Clears the mark of the marked rows the conditions match, as
    /// [`sql::Query::restore`] does.
    pub fn restore(&self) -> impl Future<Output = Result<Done>> + Send + 'static {
        self.database.edited(self.built(self.parts.restore_sql()))
    }

    /// Deletes for good what the handle shows of the rows the conditions
    /// match, as [`sql::Query::purge`] does; refused on the live rows alone.
    pub fn purge(&self) -> impl Future<Output = Result<Done>> + Send + 'static {
        self.database.exec_of(self.built(self.parts.purge_sql()))
    }

    /// The edits made from `version`, as [`sql::Query::if_version`] gives them.
    pub fn if_version(&self, version: i64) -> AtVersion<T> {
        AtVersion { query: self.clone(), version }
    }

    /// What building a statement refused, named by the database on a
    /// handle that keeps a column.
    fn built<R>(&self, built: Result<R>) -> Result<R> {
        if self.parts.tracks() { built.map_err(|error| error.within(self.database.db.shown())) } else { built }
    }

    fn with(&self, change: impl FnOnce(&mut Parts)) -> Self {
        let mut parts = self.parts.clone();
        change(&mut parts);
        Query { database: self.database.clone(), parts, row: PhantomData }
    }
}

impl<T: DeserializeOwned + Send + 'static> Query<T> {
    pub fn all(&self) -> impl Future<Output = Result<Vec<T>>> + Send + 'static {
        let nested = self.parts.nested();
        self.read(Wanted::All, move |rows| rows.nesting(nested).decode())
    }

    pub fn one(&self) -> impl Future<Output = Result<Option<T>>> + Send + 'static {
        let nested = self.parts.nested();
        self.read(Wanted::One, move |rows| Ok(rows.nesting(nested).decode::<T>()?.into_iter().next()))
    }

    pub fn scalar<V: DeserializeOwned + Send + 'static>(&self) -> impl Future<Output = Result<V>> + Send + 'static {
        self.read(Wanted::Scalar, Rows::scalar::<V>)
    }

    /// A page after the last row of the one before, by the query's order, as
    /// [`sql::Query::list`] reads one; its `next` reads the next page, and
    /// only of this query.
    pub fn list(&self, limit: u64, after: Option<&str>) -> impl Future<Output = Result<Page<T>>> + Send + 'static {
        let page = self.parts.page_sql(limit, after).map(|(statement, paging): (Sql, Paging)| {
            self.database.rows(statement, Wanted::All, move |rows| paging.page(rows))
        });
        async move { page?.await }
    }

    /// The rows one at a time, as [`sql::Query::each`] walks them: a `Stream`
    /// whose parts are read on the store's pool, each row decoded as it is
    /// polled. Ordered by columns by their names, a unique one last, it reads
    /// on past one snapshot's five seconds.
    ///
    /// ```no_run
    /// # use tinystore::sql::Direction;
    /// # #[derive(serde::Deserialize)] struct Order { id: i64 }
    /// # mod futures {
    /// #     pub trait StreamExt: futures_core::Stream + Unpin + Sized {
    /// #         async fn next(&mut self) -> Option<Self::Item> {
    /// #             std::future::poll_fn(|cx| std::pin::Pin::new(&mut *self).poll_next(cx)).await
    /// #         }
    /// #     }
    /// #     impl<S: futures_core::Stream + Unpin> StreamExt for S {}
    /// # }
    /// # use futures::StreamExt;
    /// # async fn example(db: tinystore::aio::sql::Database) -> tinystore::Result<()> {
    /// let mut orders = db.table::<Order>("orders").order_by("id", Direction::Asc).each();
    /// while let Some(order) = orders.next().await {
    ///     let order = order?;
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn each(&self) -> Each<T> {
        let nested: Arc<[sql::Nested]> = self.parts.nested().into();
        Each::new(self.database.clone(), self.parts.to_sql(), self.parts.walk_key(), nested)
    }

    /// The query's statement read, `finish` making the answer of its rows.
    fn read<A, F>(&self, wanted: Wanted, finish: F) -> impl Future<Output = Result<A>> + Send + 'static
    where
        A: Send + 'static,
        F: FnOnce(Rows) -> Result<A> + Send + 'static,
    {
        let read = self.parts.to_sql().map(|statement| self.database.rows(statement, wanted, finish));
        async move { read?.await }
    }
}

/// The awaited edits made from a version a program saw, as
/// [`sql::AtVersion`] has them.
#[must_use = "an if_version is an edit's: update or delete"]
pub struct AtVersion<T> {
    query: Query<T>,
    version: i64,
}

impl<T> AtVersion<T> {
    /// An update of the rows at the version, all of them or none.
    pub fn update<I, S>(&self, sets: I) -> impl Future<Output = Result<Done>> + Send + 'static
    where
        I: IntoIterator<Item = (S, Sql)>,
        S: AsRef<str>,
    {
        let query = &self.query;
        query.database.edited(query.built(query.parts.update_sql(sets, Some(self.version))))
    }

    /// A delete, a mark on a table with a deleted column, of the rows at the
    /// version, all of them or none.
    pub fn delete(&self) -> impl Future<Output = Result<Done>> + Send + 'static {
        let query = &self.query;
        query.database.edited(query.built(query.parts.delete_sql(|| query.database.db.now(), Some(self.version))))
    }
}

impl<T> fmt::Debug for AtVersion<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AtVersion").field("query", &self.query).field("version", &self.version).finish()
    }
}

impl<T> Clone for Query<T> {
    fn clone(&self) -> Self {
        Query { database: self.database.clone(), parts: self.parts.clone(), row: PhantomData }
    }
}

impl<T> Clone for Table<T> {
    fn clone(&self) -> Self {
        Table { query: self.query.clone() }
    }
}

impl<T> fmt::Debug for Query<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Query").field("database", &self.database).field("parts", &self.parts).finish()
    }
}

impl<T> fmt::Debug for Table<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Table").field("query", &self.query).finish()
    }
}

#[path = "sql_each.rs"]
mod each;
#[path = "sql_fork.rs"]
mod fork;
#[path = "sql_live.rs"]
mod live;
#[path = "sql_log.rs"]
mod log;
#[path = "sql_mirror.rs"]
mod mirror;
#[path = "sql_visible.rs"]
mod visible;
pub use fork::ForkBuilder;
pub use live::{Changes, ChangesBuilder, Live};
pub use log::{Log, LogBuilder, TableChanges, TableChangesBuilder, TableTail, Tail};
pub use mirror::{Delta, Guarded, Mirror, MirrorBuilder, Run};
pub use visible::VisibleTable;

#[cfg(test)]
#[path = "sql_tests.rs"]
mod tests;
