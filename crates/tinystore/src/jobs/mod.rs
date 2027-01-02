//! Work an application must do later, or now but outside the request that
//! asked for it: queues of jobs in the order of their time in jobs.db, a
//! handler run on each as it falls due, retries, repeats, and ids that find a
//! job again.
//!
//! ```no_run
//! # use std::time::Duration;
//! # #[derive(serde::Serialize, serde::Deserialize)]
//! # struct Reminder { user: i64, text: String }
//! # fn push(_: i64, _: &str) -> std::io::Result<()> { Ok(()) }
//! # fn main() -> tinystore::Result<()> {
//! let store = tinystore::Store::open("data", Default::default())?;
//! let reminders = store.queue::<Reminder>("reminders").open()?;
//! reminders.delay(Duration::from_hours(1)).add(&Reminder { user: 42, text: "Call mom".into() })?;
//! let worker = reminders.work(|reminder: Reminder, _run| push(reminder.user, &reminder.text))?;
//! # Ok(())
//! # }
//! ```
//!
//! A job runs at least once: a process that dies after the work and before
//! the job was marked done runs it again, so a handler keys its effect by what
//! the job names.

mod alarm;
mod alert;
mod answers;
mod call;
mod claim;
mod cron;
mod dedupe;
mod doubt;
mod engine;
mod failures;
#[cfg(test)]
mod fixture;
#[cfg(feature = "replication")]
pub(crate) mod forward;
mod gather;
mod maintain;
mod measure;
mod policy;
mod queue;
mod quiet;
mod rate;
mod read;
mod repeat;
mod rows;
mod run;
mod runs;
mod schedule;
#[cfg(feature = "client")]
pub(crate) mod standing;
mod state;
mod steps;
mod tx;
mod values;
mod watch;
mod work;
mod write;

pub use crate::clock::When;
pub use alert::{Alert, AlertBuilder, AlertState, AlertStatus, Notice};
pub use call::JobCall;
pub use dedupe::Dedupe;
pub use doubt::Found;
pub use failures::Failed;
pub use gather::{Gather, Gathered};
pub use maintain::{Maintenance, maintain};
pub use policy::Concurrency;
pub use queue::{All, Claimed, Queue, QueueBuilder, Workers};
pub use quiet::Quiet;
pub use read::{Counts, Filter, Job, JobRef, LastRun, PAGE_JOBS, State};
pub use run::{Outcome, Run};
pub use runs::{PastRun, RunFilter, RunOutcome};
pub use schedule::{Schedule, ScheduleBuilder};
pub use tx::TxQueue;
pub use watch::Watch;
pub use work::Worker;

// What the wire and the async API take of jobs: a worker whose handlers run
// elsewhere, a client's or a future's, its watches, its steps.
#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use {
    answers::awaited,
    claim::{How, Lease},
    doubt::Doubt,
    queue::answer_json,
    steps::kept,
    watch::{Report, Seen, Subscription},
    work::{Answers, Ended, Hand, Remote, RemoteWork, read_value, start_remote},
};

#[cfg(feature = "wire")]
pub(crate) use {
    answers::{Awaited, Waiting},
    claim::Ended as RunEnded,
    doubt::{Told, begins},
    read::Row,
    read::named::Which,
    steps::keep_encoded,
    watch::Hears,
};

// A schedule's run now without waiting, which the wire and the async API answer through.
#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use schedule::run_now_then;

// What the async API alone takes: a claim, a settlement and a step's keep
// that answer through a completion.
#[cfg(feature = "async")]
pub(crate) use {
    queue::{Settling, Took},
    schedule::refuse_on_a_copy,
    steps::{answer_of, cancelled_step, encoded, keep_then},
    work::{answered, checked, value_or_how},
};

// What a job's call writes: the wire's calls, the async API's, and a
// database's batch.
#[cfg(any(feature = "wire", feature = "sql", feature = "async"))]
pub(crate) use queue::Change;

// What the command line lists of a store's names, and what each holds.
#[cfg(feature = "client")]
pub(crate) use engine::{held, queues};

// What the command line and a program's MCP server read of every alert, and
// what the wire and the async API take of one.
#[cfg(feature = "mcp")]
#[doc(hidden)]
pub use alert::Standing;
#[cfg(feature = "async")]
pub(crate) use alert::Watched;
#[cfg(feature = "mcp")]
pub(crate) use alert::alerts;
#[cfg(any(feature = "wire", feature = "async"))]
pub(crate) use alert::status_of;
#[cfg(feature = "wire")]
pub(crate) use state::Kind;

#[cfg(test)]
#[path = "gather_tests.rs"]
mod gather_tests;
#[cfg(test)]
#[path = "outcome_tests.rs"]
mod outcome_tests;
#[cfg(test)]
#[path = "queue_tests.rs"]
mod queue_tests;
#[cfg(test)]
#[path = "quiet_tests.rs"]
mod quiet_tests;
#[cfg(test)]
#[path = "watch_tests.rs"]
mod watch_tests;
#[cfg(test)]
#[path = "work_tests.rs"]
mod work_tests;
