//! A walk: long work done a piece at a time inside the core, what it holds
//! bounded by its pieces and never by the work.
//!
//! Two layers, each for what an engine's storage is:
//!
//! | Layer    | Reads                                                   | Used by                      |
//! |----------|---------------------------------------------------------|------------------------------|
//! | `reads`  | parts as they come, a snapshot after another, on the    | sql, whose rows are whatever |
//! |          | pool, while the program takes those read before         | a statement gives            |
//! | `fold`   | a storage a stretch at a time, each answered from what  | records and metrics, whose   |
//! |          | its row keeps of it, or from its bytes                  | rows say what they hold      |

#[cfg(any(feature = "records", feature = "metrics"))]
pub(crate) mod fold;
#[cfg(feature = "sql")]
mod reads;

#[cfg(all(feature = "sql", test))]
pub(crate) use reads::AHEAD;
#[cfg(all(feature = "sql", feature = "wire"))]
pub(crate) use reads::First;
#[cfg(feature = "sql")]
pub(crate) use reads::{Cut, End, Out, Reader, Reads, Taken, Walk};
