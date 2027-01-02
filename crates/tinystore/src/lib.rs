//! TinyStore: an embedded data runtime on SQLite.
//!
//! One directory, held by one [`Store`] through its `LOCK`, a file per engine.
//! The store gives every engine the clock it reads, the memory budget its work
//! reserves from, the background work it runs and the errors they all share.

#[cfg(feature = "async")]
pub mod aio;
#[cfg(feature = "backup")]
pub mod backup;
#[cfg(feature = "blobs")]
pub mod blobs;
#[cfg(any(feature = "metrics", feature = "records", feature = "jobs", feature = "kv"))]
mod calendar;
#[cfg(any(feature = "store", feature = "mcp"))]
mod cancel;
#[cfg(feature = "channels")]
pub mod channels;
mod clock;
#[cfg(any(feature = "records", feature = "metrics", feature = "search", feature = "backup"))]
mod compress;
#[cfg(any(feature = "metrics", feature = "records"))]
mod condition;
#[cfg(feature = "config-load")]
pub mod config;
#[cfg(feature = "console")]
pub mod console;
// what the command line names a file it wrote whole with
#[cfg(any(feature = "kv", feature = "blobs", feature = "backup", feature = "replication", feature = "sql"))]
#[doc(hidden)]
pub mod durable;
#[cfg(feature = "kv")]
mod encryption;
#[cfg(feature = "store")]
pub mod engine;
mod error;
#[cfg(all(
    feature = "sql",
    any(feature = "kv", feature = "jobs", feature = "blobs", feature = "search", feature = "records")
))]
mod inside;
#[cfg(feature = "jobs")]
pub mod jobs;
mod key;
#[cfg(feature = "kv")]
pub mod kv;
pub mod limits;
#[cfg(feature = "local")]
#[doc(hidden)]
pub mod local;
#[cfg(all(feature = "records", feature = "config"))]
mod log_config;
#[cfg(feature = "mcp")]
pub mod mcp;
#[cfg(feature = "locks")]
pub use kv::locks;
#[cfg(feature = "store")]
mod memory;
#[cfg(feature = "metrics")]
pub mod metrics;
#[cfg(any(feature = "kv", feature = "blobs"))]
mod outcomes;
#[cfg(any(
    feature = "kv",
    feature = "blobs",
    feature = "jobs",
    feature = "records",
    feature = "metrics",
    feature = "sql"
))]
mod page;
#[cfg(feature = "wire")]
pub mod pipe;
#[cfg(feature = "store")]
mod polled;
#[cfg(any(feature = "kv", feature = "sql", feature = "s3", all(feature = "async", feature = "store")))]
mod pool;
#[cfg(feature = "store")]
mod probe;
#[cfg(any(feature = "kv", feature = "config-load"))]
mod race;
#[cfg(any(feature = "metrics", feature = "records"))]
mod rank;
#[doc(hidden)]
pub mod reason;
#[doc(hidden)]
#[rustfmt::skip]
pub mod reasons;
#[cfg(feature = "records")]
pub mod records;
#[cfg(feature = "replication")]
pub mod replication;
#[cfg(feature = "store")]
mod schedule;
#[cfg(feature = "search")]
pub mod search;
#[cfg(any(feature = "blobs", feature = "metrics", feature = "replication", feature = "backup", feature = "sql"))]
mod space;
#[cfg(feature = "sql")]
pub mod sql;
#[cfg(feature = "store")]
pub(crate) mod sqlite;
#[cfg(any(feature = "sql", feature = "backup"))]
mod staging;
#[doc(hidden)]
pub mod stdout;
#[cfg(feature = "store")]
mod store;
#[cfg(any(feature = "store", feature = "config-load", feature = "mcp"))]
mod sync;
#[cfg(any(
    feature = "testing",
    all(test, any(feature = "channels", feature = "locks", feature = "jobs", feature = "mcp"))
))]
pub mod testing;
mod text;
#[cfg(any(feature = "kv", feature = "sql", all(feature = "async", feature = "store")))]
mod timer;
#[cfg(any(feature = "s3", feature = "replication-tls"))]
mod tls;
#[cfg(any(feature = "search", feature = "sql"))]
mod touched;
#[cfg(any(feature = "kv", feature = "jobs", feature = "sql"))]
mod transaction;
#[cfg(feature = "typos")]
pub mod typos;
#[cfg(any(feature = "sql", feature = "records", feature = "metrics"))]
mod walk;
#[cfg(feature = "wire")]
pub(crate) mod wire;

#[cfg(feature = "client")]
#[doc(hidden)]
pub use wire::client;
#[cfg(all(any(test, feature = "fuzzing"), feature = "wire"))]
#[doc(hidden)]
pub use wire::fuzzing as wire_fuzzing;

#[cfg(any(feature = "metrics", feature = "records", feature = "jobs", feature = "kv"))]
pub use calendar::Calendar;
#[cfg(any(feature = "metrics", feature = "records"))]
pub use calendar::LocalDate;
#[cfg(any(feature = "store", feature = "mcp"))]
pub use cancel::CancellationToken;
#[cfg(any(feature = "kv", feature = "jobs"))]
pub use clock::When;
pub use clock::{Clock, SystemClock, TestClock, unix_millis, unix_nanos};
#[cfg(any(feature = "metrics", feature = "records"))]
pub use condition::{Not, Prefix};
pub use error::{Constraint, ConstraintKind, Error, ErrorKind, Result};
pub use key::Key;
#[cfg(feature = "store")]
pub use memory::{Memory, Reservation};
#[cfg(any(
    feature = "kv",
    feature = "blobs",
    feature = "jobs",
    feature = "records",
    feature = "metrics",
    feature = "sql"
))]
pub use page::Page;
#[cfg(feature = "store")]
pub use sqlite::Durability;
#[cfg(feature = "store")]
pub use store::{Options, Store};
#[cfg(any(feature = "kv", feature = "jobs"))]
pub use transaction::Tx;
#[cfg(any(feature = "kv", feature = "jobs", feature = "sql"))]
pub use transaction::{Transaction, TxHandle};
