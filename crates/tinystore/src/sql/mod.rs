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

mod additive;
mod applying;
mod batch;
mod changes;
#[cfg(feature = "wire")]
mod columns;
mod copies;
mod database;
mod describe;
mod digest;
mod each;
mod engine;
pub(crate) mod facts;
mod fork;
#[cfg(feature = "replication")]
pub(crate) mod forward;
#[cfg(all(test, feature = "console"))]
mod heard;
mod history;
mod included;
mod live;
mod log;
mod mark;
#[doc(hidden)]
pub mod migrated;
mod migrations;
mod mirror;
mod pieces;
mod query;
mod reader;
#[doc(hidden)]
pub mod rehearsal;
mod rows;
mod run;
mod statement;
mod tokens;
mod tx;
mod values;
mod visible;
mod waiting;
mod walk;
#[doc(hidden)]
pub mod way_back;

#[doc(hidden)]
pub use applying::Applied;
pub use batch::Write;
pub use changes::{Preview, RowChange, RowOp, RowValues, Skipped, Undone};
pub use database::{Database, DatabaseBuilder, Done};
pub use describe::Column;
pub use each::Each;
pub use fork::ForkBuilder;
pub use history::{History, Past};
#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use live::Moved;
#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use live::Subscription;
pub use live::{Change, Changes, ChangesBuilder, Live, RowKey, Seen};
#[cfg(feature = "wire")]
pub(crate) use live::{RowsKey, Tag, Tagged};
#[doc(hidden)]
pub use log::KeptLog;
#[cfg(all(test, feature = "wire"))]
pub(crate) use log::RawReset;
#[cfg(feature = "wire")]
pub(crate) use log::{Asked, Compacting, PAGE_ENTRIES, RawEntry, RawPage, change_of, check_entry};
pub use log::{
    Entry, Log, LogBuilder, LogPage, Reset, TableChange, TableChangePage, TableChanges, TableChangesBuilder, TableTail,
    TableTailed, Tail, Tailed, TxLog,
};
#[cfg(feature = "async")]
pub(crate) use log::{Folded, entries_of, tailed_of};
#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use log::{LogCall, Tailing};
pub use mark::Mark;
pub use migrations::Migrations;
pub use mirror::{Added, Changed, Delta, Diff, Guarded, Mirror, MirrorBuilder, Run, TxMirror};
#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use mirror::{Found, Guard, Mode};
#[cfg(feature = "async")]
pub(crate) use mirror::{keys_of, listed_of, replace_of};
pub use pieces::{and, eq, has, ident, is_in, json, list, or, value};
pub use query::{AtVersion, Direction, Query, Table, Upsert};
pub use reader::Reader;
pub use statement::{BoundStatement, Sql};
pub use tx::Tx;
pub use visible::{Joined, VisibleTable};
#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use waiting::{Source, Waker};

// What the wire takes of sql: its answers by rows and by columns, and their values.
#[cfg(feature = "wire")]
pub(crate) use {
    columns::{Columns, Packed},
    database::is_query,
    history::Keeping,
    mark::Unit,
    mirror::{Fits, Listed, Prepared, Shape, Staged, row_bytes},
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
    visible::Rule,
};

// What a tool prints of a row a preview would change.
#[cfg(all(feature = "mcp", not(feature = "wire")))]
pub(crate) use values::Value;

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
