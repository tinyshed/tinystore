//! The application's current state: values by key in buckets, branches a user
//! clears in one call, expiry on the store's clock, versions for writes that
//! must not lose another's, and counters, rate limits, quotas and answers kept
//! once a key beside them.
//!
//! ```no_run
//! # use std::time::Duration;
//! # fn main() -> tinystore::Result<()> {
//! let store = tinystore::Store::open("data", Default::default())?;
//! let codes = store.bucket::<i64>("login-codes").ttl(Duration::from_mins(15)).open()?;
//! codes.set("481-205", &42)?;
//! assert_eq!(codes.take("481-205")?, Some(42)); // a code is used once
//! # Ok(())
//! # }
//! ```

mod allowance;
mod asked;
#[cfg(feature = "wire")]
mod batch;
mod bucket;
mod buffer;
mod cells;
mod counters;
mod encrypted;
mod engine;
#[cfg(test)]
pub(crate) mod fixture;
#[cfg(feature = "replication")]
pub(crate) mod forward;
mod fresh;
mod key_call;
#[cfg(feature = "locks")]
pub mod locks;
mod once;
mod once_tx;
mod path;
mod quota;
mod rate_limit;
mod renewals;
mod scope;
mod turns;
mod tx;
mod value;

pub use allowance::{Allowance, Window};
pub use bucket::{All, Bucket, BucketBuilder, Entry, PAGE_KEYS, Version};
pub use counters::{Counters, CountersBuilder};
pub use engine::Maintenance;
pub use fresh::{Fresh, FreshBuilder, FreshCall};
pub use key_call::KeyCall;
pub use once::{Fetched, Once, OnceBuilder, OnceCall};
pub use once_tx::TxOnce;
pub use path::Key;
pub use quota::{Quota, QuotaBuilder};
pub use rate_limit::{RateLimit, RateLimitBuilder, RateLimitKey};
pub use tx::{TxBucket, TxCounters};
pub use value::{Bytes, Value};

// A wait for a turn at a rate limit, which a connection keeps by its stream.
#[cfg(feature = "wire")]
pub(crate) use turns::{Turn, Waiting};
// What the wire takes of kv, and its calls of a bucket inside a database's transaction.
#[cfg(feature = "wire")]
pub(crate) use {
    asked::{Hand, Kept, OnceEnd, OnceWaiter},
    batch::{Batch, Outcome, Place},
    once::rows as once_rows,
    path::MAX_PATH as MAX_KEY,
    scope::{Kind, Scope},
};
// What keeps a config's live settings: kv.db, its versions and the configs open in the process.
#[cfg(feature = "config")]
pub(crate) use engine::{Kv, next_version};
// An answer just made, as the async API's runs give it.
#[cfg(feature = "async")]
pub(crate) use once::made;
// The tries of an update, which the async API awaits.
#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use bucket::Core;
#[cfg(feature = "async")]
pub(crate) use bucket::{Decode, Decoded, decoded, typed};
#[cfg(feature = "async")]
pub(crate) use bucket::{Proposed, kept};
#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use cells::{Cell, CellPage};
// A row's value, which the wire's calls and the async API's take and give.
#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use value::Raw;
// What the wire and the async API take of a write, and of a run of once.
#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use {
    asked::{Asked, Handed},
    bucket::{Put, Stamp, WriteOptions},
};
// What a run of once on a copy found at its home, which the async API awaits.
#[cfg(all(feature = "async", feature = "replication"))]
pub(crate) use once::AtHome;
#[cfg(all(feature = "sql", feature = "wire"))]
pub(crate) use {
    bucket::clear_work,
    once_tx::{claim_in, delete_in, keep_in, kept_in},
    tx::{call_on_branch, call_on_key},
};
// What a backup reads of its snapshot, to say a key it leaves out.
#[cfg(feature = "backup")]
#[cfg(feature = "backup")]
pub(crate) use encrypted::keys_sealed_in;
// What the command line lists of a store's names, and what each holds.
#[cfg(feature = "client")]
pub(crate) use engine::{buckets, held};

use crate::{Result, Store};

/// Writes what kv keeps in memory, then deletes what expired and what large
/// clears hid. The store runs it every minute, and writes memory every second;
/// a store opened without background work leaves both to the caller.
pub fn maintain(store: &Store) -> Result<Maintenance> {
    let kv = engine::Kv::of(store)?;
    crate::sqlite::own_work(|| kv.maintain())
}
