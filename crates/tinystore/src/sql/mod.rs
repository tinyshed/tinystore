//! The application's own SQLite databases: its tables, joins, reports and
//! transactions, in `sql/<name>.db`. SQL stays SQL; TinyStore does the work
//! around it: the file and its connections, migrations checked at every open,
//! writes from many callers sharing a commit, and values that come back as
//! they went in.
//!
//! ```no_run
//! # use tinystore::sql;
//! # #[derive(serde::Deserialize)]
//! # struct Note { id: String, title: String, done: bool }
//! # fn main() -> tinystore::Result<()> {
//! # let store = tinystore::Store::open("data", Default::default())?;
//! # let user_id = 42;
//! let db = store.database("app").migrations("migrations").open()?;
//! db.exec(sql!("insert into notes (id, author_id, title) values (?, ?, ?)", "0192f2a4", user_id, "Buy milk"))?;
//! let mine: Vec<Note> = db.all(sql!("select id, title, done from notes where author_id = ?", user_id))?;
//! # Ok(())
//! # }
//! ```
//!
//! docs/guides/sql/README.md is the guide: the TypeScript, Python and Go spellings, and
//! why each call is as it is.

mod batch;
#[cfg(feature = "wire")]
mod columns;
mod database;
mod describe;
mod each;
mod engine;
#[cfg(feature = "replication")]
pub(crate) mod forward;
mod history;
mod included;
mod mark;
mod migrations;
mod mirror;
mod pieces;
mod query;
mod reader;
mod rows;
mod run;
mod statement;
mod tx;
mod values;
mod walk;

pub use batch::Write;
pub use database::{Database, DatabaseBuilder, Done};
pub use describe::Column;
pub use each::Each;
pub use history::{History, Past};
pub use mark::Mark;
pub use migrations::Migrations;
pub use mirror::{Changed, Diff, Guarded, Mirror, MirrorBuilder, Run, TxMirror};
#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use mirror::{Found, Mode};
#[cfg(feature = "async")]
pub(crate) use mirror::{listed_of, scope_of};
pub use pieces::{and, eq, has, ident, is_in, json, list, or, value};
pub use query::{AtVersion, Direction, Page, Query, Table, Upsert};
pub use reader::Reader;
pub use statement::{BoundStatement, Sql};
pub use tx::Tx;

// What the wire takes of sql: its answers by rows and by columns, and their values.
#[cfg(feature = "wire")]
pub(crate) use {
    columns::{Columns, Packed},
    database::is_query,
    history::Keeping,
    mark::Unit,
    mirror::{Fits, Given, Listed, Shape, Staged, row_bytes},
    rows::{Answer, Held, Keep, Kept},
    tx::{BOUND as TX_BOUND, HELD as TX_HELD},
    values::Value,
    walk::{First, Part},
};

// What the wire and the async API both take: a statement's rows, what a call wants of them, and a walk of them.
#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use {
    rows::Rows,
    run::Wanted,
    walk::{End, Key, Taken, Walk, Walking, Writes},
};

// What the async API's queries are made of: the blocking builder's parts and statements, and a walk's rows.
#[cfg(feature = "async")]
pub(crate) use {
    each::PART_BYTES,
    history::{Keeper, key_of},
    query::{Edit, Paging, Parts, Sees, insert_sql, plan_of, upsert_sql},
    rows::{Decoding, Nested},
};

// What a table's search index reads of its hits' rows.
#[cfg(all(feature = "search", feature = "wire"))]
pub(crate) use run::{Cells, cells_on};
#[cfg(feature = "search")]
pub(crate) use run::{column_on, rows_on};

#[cfg(test)]
#[path = "database_tests.rs"]
mod database_tests;
#[cfg(test)]
#[path = "describe_tests.rs"]
mod describe_tests;
#[cfg(test)]
#[path = "query_tests.rs"]
mod query_tests;
