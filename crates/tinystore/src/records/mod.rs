//! An application's logs and events: named streams of events in
//! `records.db`, written whole, read back by time and by what they hold.
//!
//! ```no_run
//! # fn main() -> tinystore::Result<()> {
//! let store = tinystore::Store::open("data", Default::default())?;
//! let audit = store.events("audit").open()?;
//! audit.append("role.changed", &serde_json::json!({ "user": 42 }))?;
//! let page = audit.list().filter("user", &42).newest().limit(50).page()?;
//! assert_eq!(page.events[0].name, "role.changed");
//! # Ok(())
//! # }
//! ```

mod ahead;
mod block;
mod bloom;
mod buffer;
mod carried;
mod condition;
mod count;
mod delete;
mod engine;
mod event;
mod events;
#[cfg(test)]
pub(crate) mod fixture;
#[cfg(any(test, feature = "fuzzing"))]
#[doc(hidden)]
pub mod fuzzing;
mod head;
mod ints;
mod level;
mod lines;
mod logfmt;
mod logger;
mod maintain;
mod merge;
#[cfg(feature = "sql")]
mod outbox;
mod pack;
mod poll;
mod read;
mod repair;
mod rows;
mod segment;
mod sessions;
mod stamp;
mod tail;
mod text;
#[cfg(feature = "sql")]
mod tx;
mod values;

pub use crate::{Not, Prefix};
pub use carried::{FieldInfo, Kind, NameCount, StreamFields};
pub use condition::Condition;
pub use count::{Aggregate, Number, Percentile, Row, Stats, StreamInfo, Top};
pub use event::{Event, Fields, Level, NewEvent, SpanId, TraceId};
pub use events::{AllEvents, EventCall, Events, EventsBuilder};
pub use lines::Lines;
pub use logger::{Levels, LoggerBuilder};
pub use maintain::{Maintenance, maintain};
pub use poll::PollBatch;
pub use read::{All, List, PAGE_EVENTS, Page};
pub use repair::{Damage, Part};
pub use sessions::{Session, Sessions};
pub use tail::{Tail, TailBatch};
#[cfg(feature = "sql")]
pub use tx::TxEvents;

use crate::{Result, Store};

impl Store {
    /// A logger of the stream `stream`: a `tracing` layer that prints each
    /// line as it is logged, and keeps it within a second without ever
    /// making its caller wait.
    ///
    /// ```no_run
    /// # fn main() -> tinystore::Result<()> {
    /// use tracing_subscriber::layer::SubscriberExt;
    /// use tracing_subscriber::util::SubscriberInitExt;
    ///
    /// let store = tinystore::Store::open("data", Default::default())?;
    /// tracing_subscriber::registry().with(store.logger("api").layer()?).init();
    /// tracing::info!(user = 42, "signed in");
    /// # Ok(())
    /// # }
    /// ```
    pub fn logger(&self, stream: &str) -> LoggerBuilder<'_> {
        LoggerBuilder::new(self, stream)
    }

    /// The stream of events `stream`, made the first time it opens: events
    /// appended whole, and read back by time and by what they hold.
    pub fn events(&self, stream: &str) -> EventsBuilder<'_> {
        EventsBuilder::new(self, stream)
    }

    /// Every stream's events, to read.
    pub fn all_events(&self) -> Result<AllEvents> {
        Ok(AllEvents { records: engine::Records::of(self)? })
    }

    /// Every stream's events as the store holds them, for a connection that
    /// may only read: a store without records.db is `NotFound` rather than
    /// given one.
    #[cfg(feature = "wire")]
    pub(crate) fn all_events_as_it_is(&self) -> Result<AllEvents> {
        self.holds(engine::FILE)?;
        self.all_events()
    }
}

/// What each stream with events holds, for the command line. None while the
/// store has no records.db, which a read beside would otherwise try to make.
#[cfg(feature = "client")]
pub(crate) fn held(store: &Store) -> Result<Vec<crate::engine::Held>> {
    if !store.dir().join("records.db").exists() {
        return Ok(Vec::new());
    }
    engine::Records::of(store)?.held()
}
