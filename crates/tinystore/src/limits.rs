//! The bounds one call meets, each by the name a `limit` error gives it. The
//! error carries three facts a program reads without parsing its text:
//! `limit`, the bound's name; `wanted`, what the call would have taken of it;
//! and `bound`, the most it takes.
//!
//! ```no_run
//! # use tinystore::limits::SET_MANY_DOCUMENTS;
//! # fn main() -> tinystore::Result<()> {
//! # let store = tinystore::Store::open("data", Default::default())?;
//! # let catalogue: Vec<(String, String)> = Vec::new();
//! let courses = store.index::<String>("courses").open()?;
//! for batch in catalogue.chunks(SET_MANY_DOCUMENTS.bound as usize) {
//!     courses.set_many(batch.iter().map(|(id, name)| (id, name)))?;
//! }
//! # Ok(())
//! # }
//! ```
//!
//! Each SDK exports the same table, which `testdata/wire/limits.json` holds.
//! A bound the store's options set, as its memory or `max_series`, is named
//! here too, and takes its number where the option is read.
//!
//! Every bound is declared in this file, with its kind: a `Limit` has no
//! other maker, so an engine cannot bound a call on its own. A call's work,
//! what it holds by a constant of its own, and what its answer holds are
//! kinds no bound is added to: the tests keep the list of those there are,
//! and it only shrinks.

#[cfg(any(feature = "store", feature = "config-load"))]
use crate::Error;

/// A bound by its name, which a `limit` error's `limit` fact gives, and the
/// most it takes, its `bound` fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Limit {
    pub name: &'static str,
    pub bound: u64,
    kind: Kind,
}

/// What a bound limits.
///
/// | Kind     | Limits                                               | A caller past it                         |
/// |----------|------------------------------------------------------|------------------------------------------|
/// | `Item`   | one value, one message, one write, one question      | makes it smaller or keeps it elsewhere   |
/// | `Format` | what a file's layout can number or hold              | meets it through damage or a counter out |
/// | `Option` | what the program's options or the moment set         | sets the option                          |
/// | `Alive`  | things alive at once: waiters, subscriptions, runs   | ends one, or asks again later            |
/// | `Time`   | how long something is held                           | holds it for less                        |
/// | `Memory` | what one call holds, by a constant of its own        | owed the store's memory instead          |
/// | `Answer` | how much one answer holds                            | owed the answer whole, or as it comes    |
/// | `Work`   | how much one call reads or computes                  | owed nothing: work is cancelled, not cut |
#[allow(dead_code, reason = "a build of one engine declares bounds of a few kinds alone")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Item,
    Format,
    Option,
    Alive,
    Time,
    Memory,
    Answer,
    Work,
}

impl Limit {
    #[cfg(any(feature = "store", feature = "config-load"))]
    const fn of(name: &'static str, bound: u64, kind: Kind) -> Limit {
        Limit { name, bound, kind }
    }

    /// This bound at the number an option set, a connection agreed or the
    /// moment gives.
    #[cfg(feature = "store")]
    pub(crate) const fn at(self, bound: u64) -> Limit {
        Limit { bound, ..self }
    }

    /// The `limit` error of a call that wanted `wanted` of this bound, said
    /// as `what` says it, with the three facts every SDK reads.
    #[cfg(any(feature = "store", feature = "config-load"))]
    pub(crate) fn refuse(self, wanted: u64, what: impl Into<String>) -> Error {
        self.run_out(what).naming("wanted", wanted.to_string())
    }

    /// The `limit` error of a bound that has run out, as a counter that cannot
    /// move once more: its name and its bound, with no number wanted.
    #[cfg(any(feature = "store", feature = "config-load"))]
    pub(crate) fn run_out(self, what: impl Into<String>) -> Error {
        Error::limit(what).naming("limit", self.name).naming("bound", self.bound.to_string())
    }
}

/// A bucket's value, as it is stored.
#[cfg(feature = "kv")]
pub const VALUE_BYTES: Limit = Limit::of("value bytes", 1 << 20, Kind::Item);

/// A live setting's change, as JSON.
#[cfg(feature = "config-load")]
pub const SETTING_BYTES: Limit = Limit::of("setting bytes", 16 << 10, Kind::Item);
/// Every change a config keeps, together.
#[cfg(feature = "config")]
pub const CONFIG_BYTES: Limit = Limit::of("config bytes", 256 << 10, Kind::Item);

/// The callers that wait for one lock or semaphore at once.
#[cfg(feature = "locks")]
pub const LOCK_WAITERS: Limit = Limit::of("lock waiters", 10_000, Kind::Alive);

/// The subscriptions to the store's channels at once.
#[cfg(feature = "channels")]
pub const SUBSCRIPTIONS: Limit = Limit::of("subscriptions", 10_000, Kind::Alive);

/// A job's payload, its result or a step's answer, as JSON.
#[cfg(feature = "jobs")]
pub const JOB_BYTES: Limit = Limit::of("job bytes", 1 << 20, Kind::Item);
/// A run's progress, as JSON.
#[cfg(feature = "jobs")]
pub const PROGRESS_BYTES: Limit = Limit::of("progress bytes", 4 << 10, Kind::Item);

/// The values one call reads from a database: past them, read a page at a
/// time or a row at a time.
#[cfg(feature = "sql")]
pub const ROWS_BYTES: Limit = Limit::of("bytes of a call's rows", 64 << 20, Kind::Memory);
/// The rows of a mirror's list, and those its scope holds.
#[cfg(feature = "sql")]
pub const MIRROR_ROWS: Limit = Limit::of("mirror rows", 100_000, Kind::Memory);

/// One event, its name, fields and text together.
#[cfg(feature = "records")]
pub const EVENT_BYTES: Limit = Limit::of("event bytes", 256 << 10, Kind::Item);
/// The events of one append together.
#[cfg(feature = "records")]
pub const APPEND_BYTES: Limit = Limit::of("append bytes", 4 << 20, Kind::Item);
/// The rows one `aggregate` answers.
#[cfg(feature = "records")]
pub const AGGREGATE_ROWS: Limit = Limit::of("aggregate rows", 10_000, Kind::Answer);
/// The different values one `top` or `distinct` holds, as JSON.
#[cfg(feature = "records")]
pub const COUNT_BYTES: Limit = Limit::of("count bytes", 64 << 20, Kind::Memory);
/// The sessions one `sessions` holds while it cuts them, those still open
/// among them, and answers.
#[cfg(feature = "records")]
pub const SESSIONS: Limit = Limit::of("sessions", 10_000, Kind::Answer);
/// What one `sessions` holds: the events each session keeps, and its values
/// of `by`.
#[cfg(feature = "records")]
pub const SESSION_BYTES: Limit = Limit::of("session bytes", 64 << 20, Kind::Memory);
/// A value a `where`'s statement gives, as JSON.
#[cfg(feature = "records")]
pub const WHERE_VALUE_BYTES: Limit = Limit::of("where value bytes", 4 << 10, Kind::Item);
/// The bits an aggregate row's sum of integers is held in, its sign among
/// them: a sum is exact, and past them `limit` rather than a float.
#[cfg(feature = "records")]
pub const SUM_RANGE: Limit = Limit::of("sum range", 128, Kind::Format);

/// The samples of one `ingest`, written in one write: what one exporter's
/// text takes.
#[cfg(feature = "metrics")]
pub const INGEST_SAMPLES: Limit = Limit::of("ingest samples", 100_000, Kind::Item);
/// The bytes of one `ingest`'s samples, each with its labels.
#[cfg(feature = "metrics")]
pub const INGEST_BYTES: Limit = Limit::of("ingest bytes", 32 << 20, Kind::Item);
/// The samples of one gauge's `replace`, which decodes and cuts the blocks
/// its range reaches.
#[cfg(feature = "metrics")]
pub const REPLACE_SAMPLES: Limit = Limit::of("replace samples", 10_000, Kind::Item);
/// The bytes of one `replace`'s samples, with the series' labels.
#[cfg(feature = "metrics")]
pub const REPLACE_BYTES: Limit = Limit::of("replace bytes", 4 << 20, Kind::Item);
/// The samples of one exporter's text.
#[cfg(feature = "metrics")]
pub const TEXT_SAMPLES: Limit = Limit::of("text samples", 100_000, Kind::Item);
/// One exporter's text, and the bytes of its samples.
#[cfg(feature = "metrics")]
pub const TEXT_BYTES: Limit = Limit::of("text bytes", 32 << 20, Kind::Item);
/// The series a read, a `latest` or a comparison finds; an aggregate reads
/// any number.
#[cfg(feature = "metrics")]
pub const QUERY_SERIES: Limit = Limit::of("series", 1000, Kind::Work);
/// What a read or a comparison reads from the file: labels, directories,
/// payloads, heads.
#[cfg(feature = "metrics")]
pub const QUERY_BYTES: Limit = Limit::of("bytes read", 16 << 20, Kind::Work);
/// The samples a read or a comparison decodes.
#[cfg(feature = "metrics")]
pub const QUERY_SAMPLES: Limit = Limit::of("samples decoded", 1 << 20, Kind::Work);
/// The samples one read answers, and the most a page asks.
#[cfg(feature = "metrics")]
pub const QUERY_ANSWER: Limit = Limit::of("answer", 100_000, Kind::Answer);

/// The documents of one `set_many`.
#[cfg(feature = "search")]
pub const SET_MANY_DOCUMENTS: Limit = Limit::of("set_many documents", 1000, Kind::Item);
/// The documents of one `set_many` as JSON.
#[cfg(feature = "search")]
pub const SET_MANY_BYTES: Limit = Limit::of("set_many bytes", 16 << 20, Kind::Item);
/// One document as JSON, or a table's row as its index reads it.
#[cfg(feature = "search")]
pub const DOCUMENT_BYTES: Limit = Limit::of("document bytes", 1 << 20, Kind::Item);
/// The hits a search reaches, its offset and its limit together.
#[cfg(feature = "search")]
pub const SEARCH_HITS: Limit = Limit::of("search hits", 1000, Kind::Item);
/// A search's text, in bytes.
#[cfg(feature = "search")]
pub const SEARCH_TEXT: Limit = Limit::of("search text", 1 << 10, Kind::Item);
/// The conditions of one search's filter.
#[cfg(feature = "search")]
pub const FILTER_CONDITIONS: Limit = Limit::of("filter conditions", 8, Kind::Item);
/// The values the lists of one search's conditions hold together.
#[cfg(feature = "search")]
pub const FILTER_VALUES: Limit = Limit::of("filter values", 1000, Kind::Item);
/// The rows a statement of a `where` gives: a table's index's, or a stream's.
#[cfg(any(feature = "search", feature = "records"))]
pub const FILTER_ROWS: Limit = Limit::of("filter rows", 100_000, Kind::Memory);
/// A text a filter keeps or asks for, in bytes.
#[cfg(feature = "search")]
pub const FILTER_TEXT: Limit = Limit::of("filter text", 256, Kind::Item);
/// A vector's dimensions.
#[cfg(feature = "search")]
pub const VECTOR_DIMENSIONS: Limit = Limit::of("vector dimensions", 4096, Kind::Item);

/// One request over the wire, its message sent in several frames past one,
/// as every SDK and the command line agree it at their HELLO: a call whose
/// message is larger fails before it is sent. Against a server that agrees no
/// max message, one released before multi-frame messages, it is one frame's
/// body, 2 MiB.
#[cfg(feature = "wire")]
pub const REQUEST_BYTES: Limit = Limit::of("request bytes", 64 << 20, Kind::Item);
/// One answer over the wire, agreed as a request is.
#[cfg(feature = "wire")]
pub const ANSWER_BYTES: Limit = Limit::of("answer bytes", 64 << 20, Kind::Item);

/// The bytes all engines' work holds at once, its number the store's
/// `memory`, when one call alone passes it: `wanted` is what the call would
/// have held.
#[cfg(feature = "store")]
pub(crate) const STORE_MEMORY: Limit = Limit::of("store memory", u64::MAX, Kind::Option);
/// The store's memory when the calls under way pass it together: `wanted`
/// is what every call would have held.
#[cfg(feature = "store")]
pub(crate) const STORE_MEMORY_NOW: Limit = Limit::of("store memory, now", u64::MAX, Kind::Option);
/// What the disk has free past what the store keeps of it, `keep_free`.
#[cfg(any(feature = "blobs", feature = "backup"))]
pub(crate) const DISK_SPACE: Limit = Limit::of("disk space", u64::MAX, Kind::Option);

/// A counter's value: an `i64`.
#[cfg(feature = "kv")]
pub(crate) const COUNTER_RANGE: Limit = Limit::of("counter range", i64::MAX as u64, Kind::Format);

/// The jobs a queue holds waiting, its `max_waiting`.
#[cfg(feature = "jobs")]
pub(crate) const WAITING_JOBS: Limit = Limit::of("waiting jobs", u64::MAX, Kind::Option);

/// How long a transaction holds a database's writer before it rolls back.
#[cfg(feature = "sql")]
pub(crate) const TRANSACTION_MILLIS: Limit = Limit::of("transaction millis", 5000, Kind::Time);
/// How long a walk holds one snapshot: of a statement's rows, past it,
/// `limit` unless it reads on by its key.
#[cfg(any(feature = "sql", feature = "records", feature = "metrics"))]
pub(crate) const SNAPSHOT_MILLIS: Limit = Limit::of("snapshot millis", 5000, Kind::Time);
/// How long a mirror's run waits for its next call.
#[cfg(feature = "sql")]
pub(crate) const MIRROR_IDLE_MILLIS: Limit = Limit::of("mirror run idle millis", 5 * 60 * 1000, Kind::Time);
/// The mirror's runs one connection holds open at once.
#[cfg(all(feature = "sql", feature = "wire"))]
pub(crate) const MIRROR_RUNS: Limit = Limit::of("mirror runs", 64, Kind::Alive);
/// One row a walk sends, its number what one message of its connection
/// carries.
#[cfg(all(feature = "sql", feature = "wire"))]
pub(crate) const ROW_BYTES: Limit = Limit::of("row bytes", u64::MAX, Kind::Item);

/// The events of one time a page holds, its number the page's `limit`: a
/// page ends between two times.
#[cfg(feature = "records")]
pub(crate) const EVENTS_AT_ONE_TIME: Limit = Limit::of("page events", u64::MAX, Kind::Item);

/// The samples of one series not packed yet, which a write adds to.
#[cfg(feature = "metrics")]
pub(crate) const HEAD_SAMPLES: Limit = Limit::of("head samples", 16_384, Kind::Item);
/// What the row of a series' samples not packed yet holds.
#[cfg(feature = "metrics")]
pub(crate) const HEAD_BYTES: Limit = Limit::of("head bytes", 1 << 20, Kind::Item);
/// What the row of a group's directory holds.
#[cfg(feature = "metrics")]
pub(crate) const DIRECTORY_BYTES: Limit = Limit::of("directory bytes", 8192, Kind::Format);
/// A series' version, which every write moves.
#[cfg(feature = "metrics")]
pub(crate) const SERIES_VERSIONS: Limit = Limit::of("series versions", i64::MAX as u64, Kind::Format);
/// The ids of the payloads every series' blocks share.
#[cfg(feature = "metrics")]
pub(crate) const PAYLOAD_IDS: Limit = Limit::of("payload ids", i64::MAX as u64, Kind::Format);
/// The series a store holds, its `max_series`.
#[cfg(feature = "metrics")]
pub(crate) const STORE_SERIES: Limit = Limit::of("series in a store", u64::MAX, Kind::Option);

/// The numbers an index gives its documents.
#[cfg(feature = "search")]
pub(crate) const DOCUMENT_NUMBERS: Limit = Limit::of("document numbers", u32::MAX as u64 - 1, Kind::Format);

/// One file: what its set takes, `max_file_size`, and at most what a file's
/// size is kept in.
#[cfg(feature = "blobs")]
pub(crate) const FILE_BYTES: Limit = Limit::of("file bytes", i64::MAX as u64, Kind::Option);
/// What a set of files holds, its `max_size`.
#[cfg(feature = "blobs")]
pub(crate) const SET_BYTES: Limit = Limit::of("set bytes", u64::MAX, Kind::Option);
/// What a copy's upload gathers before its home takes the file.
#[cfg(all(feature = "blobs", feature = "replication"))]
pub(crate) const FILE_BYTES_ON_A_COPY: Limit = Limit::of("file bytes on a copy", 256 << 20, Kind::Memory);

/// The room one body's lists may take of the store's memory as they are read.
#[cfg(feature = "wire")]
pub(crate) const BODY_MEMORY: Limit = Limit::of("body memory", u64::MAX, Kind::Option);

/// The bounds every SDK exports, which testdata/wire/limits.json holds.
#[cfg(all(
    test,
    feature = "config",
    feature = "locks",
    feature = "channels",
    feature = "jobs",
    feature = "sql",
    feature = "records",
    feature = "metrics",
    feature = "search",
    feature = "wire"
))]
const ALL: &[Limit] = &[
    VALUE_BYTES,
    SETTING_BYTES,
    CONFIG_BYTES,
    LOCK_WAITERS,
    SUBSCRIPTIONS,
    JOB_BYTES,
    PROGRESS_BYTES,
    ROWS_BYTES,
    MIRROR_ROWS,
    EVENT_BYTES,
    APPEND_BYTES,
    AGGREGATE_ROWS,
    COUNT_BYTES,
    SESSIONS,
    SESSION_BYTES,
    WHERE_VALUE_BYTES,
    SUM_RANGE,
    INGEST_SAMPLES,
    INGEST_BYTES,
    REPLACE_SAMPLES,
    REPLACE_BYTES,
    TEXT_SAMPLES,
    TEXT_BYTES,
    QUERY_SERIES,
    QUERY_BYTES,
    QUERY_SAMPLES,
    QUERY_ANSWER,
    SET_MANY_DOCUMENTS,
    SET_MANY_BYTES,
    DOCUMENT_BYTES,
    SEARCH_HITS,
    SEARCH_TEXT,
    FILTER_CONDITIONS,
    FILTER_VALUES,
    FILTER_ROWS,
    FILTER_TEXT,
    VECTOR_DIMENSIONS,
    REQUEST_BYTES,
    ANSWER_BYTES,
];

/// The bounds a `limit` error names that no SDK's table holds yet.
#[cfg(all(
    test,
    feature = "config",
    feature = "locks",
    feature = "channels",
    feature = "jobs",
    feature = "sql",
    feature = "blobs",
    feature = "records",
    feature = "metrics",
    feature = "search",
    feature = "replication",
    feature = "wire"
))]
const INNER: &[Limit] = &[
    STORE_MEMORY,
    STORE_MEMORY_NOW,
    DISK_SPACE,
    COUNTER_RANGE,
    WAITING_JOBS,
    TRANSACTION_MILLIS,
    SNAPSHOT_MILLIS,
    MIRROR_IDLE_MILLIS,
    MIRROR_RUNS,
    ROW_BYTES,
    EVENTS_AT_ONE_TIME,
    HEAD_SAMPLES,
    HEAD_BYTES,
    DIRECTORY_BYTES,
    SERIES_VERSIONS,
    PAYLOAD_IDS,
    STORE_SERIES,
    DOCUMENT_NUMBERS,
    FILE_BYTES,
    SET_BYTES,
    FILE_BYTES_ON_A_COPY,
    BODY_MEMORY,
];

#[cfg(all(test, feature = "store"))]
mod tests {
    use super::*;

    // contract: ERR-05
    #[test]
    fn a_refusal_names_its_bound_what_was_wanted_and_the_bound() {
        let refused = Limit::of("widgets", 3, Kind::Item).refuse(4, "4 widgets, past 3");
        assert_eq!(refused.to_string(), "4 widgets, past 3: limit");
        let facts = (refused.fact("limit"), refused.fact("wanted"), refused.fact("bound"));
        assert_eq!(facts, (Some("widgets"), Some("4"), Some("3")));
        let gone = Limit::of("ids", 9, Kind::Format).run_out("ids run out");
        assert_eq!((gone.fact("limit"), gone.fact("wanted"), gone.fact("bound")), (Some("ids"), None, Some("9")));
    }

    /// Every SDK reads the same table from testdata/wire/limits.json.
    #[test]
    #[cfg(all(
        feature = "config",
        feature = "locks",
        feature = "channels",
        feature = "jobs",
        feature = "sql",
        feature = "records",
        feature = "metrics",
        feature = "search",
        feature = "wire"
    ))]
    fn the_table_every_sdk_reads_is_every_bound() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/wire/limits.json");
        let mut written = String::from("{\n");
        for (at, limit) in ALL.iter().enumerate() {
            let comma = if at + 1 < ALL.len() { "," } else { "" };
            written.push_str(&format!("  {:?}: {}{comma}\n", limit.name, limit.bound));
        }
        written.push_str("}\n");
        let kept = std::fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n");
        assert_eq!(kept, written, "testdata/wire/limits.json is every bound: write the right side to it");
        let names: std::collections::HashSet<_> = ALL.iter().map(|limit| limit.name).collect();
        assert_eq!(names.len(), ALL.len(), "each bound has a name of its own");
    }

    /// The bounds on a call's work, on what it holds by a constant of its
    /// own, and on what its answer holds: each is one a real program met on
    /// small data and could only page past. Long work runs in pieces inside
    /// the core and holds the store's memory, so none is added: a new bound
    /// is an item's, a format's, an option's, of things alive or of a time
    /// held, or it is no bound. A name leaves this list with its bound.
    #[cfg(all(
        feature = "config",
        feature = "locks",
        feature = "channels",
        feature = "jobs",
        feature = "sql",
        feature = "blobs",
        feature = "records",
        feature = "metrics",
        feature = "search",
        feature = "replication",
        feature = "wire"
    ))]
    const LEAVING: &[&str] = &[
        "bytes of a call's rows",
        "mirror rows",
        "aggregate rows",
        "count bytes",
        "sessions",
        "session bytes",
        "series",
        "bytes read",
        "samples decoded",
        "answer",
        "filter rows",
        "file bytes on a copy",
    ];

    #[test]
    #[cfg(all(
        feature = "config",
        feature = "locks",
        feature = "channels",
        feature = "jobs",
        feature = "sql",
        feature = "blobs",
        feature = "records",
        feature = "metrics",
        feature = "search",
        feature = "replication",
        feature = "wire"
    ))]
    fn no_bound_on_work_on_memory_of_its_own_or_on_an_answer_is_added() {
        let every = || ALL.iter().chain(INNER);
        let owed = |limit: &&Limit| matches!(limit.kind, Kind::Work | Kind::Memory | Kind::Answer);
        let leaving: Vec<&str> = every().filter(owed).map(|limit| limit.name).collect();
        assert_eq!(leaving, LEAVING, "a bound of a kind that only leaves: see the list's comment");
        let names: std::collections::HashSet<_> = every().map(|limit| limit.name).collect();
        assert_eq!(names.len(), ALL.len() + INNER.len(), "each bound has a name of its own");
    }

    /// How a caller goes on past each bound, or why it is owed no way: a
    /// ceiling with neither is one a real program meets and cannot pass.
    ///
    /// | Shape     | Means                                                         |
    /// |-----------|---------------------------------------------------------------|
    /// | `page:`   | the same call in pages with `limit` and `next`                |
    /// | `parts:`  | one call whose list or answer travels in parts, still whole   |
    /// | `split:`  | several calls, each whole on its own                          |
    /// | `item:`   | one value's size: a larger one belongs elsewhere              |
    /// | `memory:` | working memory one call holds, which no cut of it shrinks     |
    /// | `later:`  | a page owed and not built yet, with the release it is planned |
    #[cfg(all(
        feature = "config",
        feature = "locks",
        feature = "channels",
        feature = "jobs",
        feature = "sql",
        feature = "records",
        feature = "metrics",
        feature = "search",
        feature = "wire"
    ))]
    const WAYS: &[(Limit, &str)] = &[
        (VALUE_BYTES, "item: a larger value is a file in blobs"),
        (SETTING_BYTES, "item: a setting, not data"),
        (CONFIG_BYTES, "item: settings, not data"),
        (LOCK_WAITERS, "memory: callers at once; one past them asks again later"),
        (SUBSCRIPTIONS, "memory: listeners at once, not data"),
        (JOB_BYTES, "item: a larger payload is a file in blobs, its path in the job"),
        (PROGRESS_BYTES, "item: a run's progress, not its result"),
        (ROWS_BYTES, "page: a query's list with limit and after, or each a row at a time"),
        (MIRROR_ROWS, "parts: a mirror's run, begin, add and commit"),
        (EVENT_BYTES, "item: one event"),
        (APPEND_BYTES, "split: appends, each whole"),
        (AGGREGATE_ROWS, "later: 0.14.0 pages an aggregate's rows"),
        (COUNT_BYTES, "memory: top counts its whole range first; a shorter range or a where"),
        (SESSIONS, "later: 0.14.0 pages sessions"),
        (SESSION_BYTES, "memory: the sessions open within one gap; fewer max_events or a where"),
        (WHERE_VALUE_BYTES, "item: one value a statement gives"),
        (SUM_RANGE, "item: an exact sum, never a float"),
        (INGEST_SAMPLES, "split: ingests, each whole"),
        (INGEST_BYTES, "split: ingests, each whole"),
        (REPLACE_SAMPLES, "split: shorter ranges, each replaced whole"),
        (REPLACE_BYTES, "split: shorter ranges, each replaced whole"),
        (TEXT_SAMPLES, "item: one exporter's scrape"),
        (TEXT_BYTES, "item: one exporter's scrape"),
        (QUERY_SERIES, "page: read, and compare's groups a group at a time; an aggregate meets none; latest later"),
        (QUERY_BYTES, "page: read with limit; an aggregate meets none"),
        (QUERY_SAMPLES, "page: read with limit; an aggregate meets none"),
        (QUERY_ANSWER, "page: read with limit; an aggregate meets none, its answer the store's memory to hold"),
        (SET_MANY_DOCUMENTS, "split: set_many calls, each whole"),
        (SET_MANY_BYTES, "split: set_many calls, each whole"),
        (DOCUMENT_BYTES, "item: one document"),
        (SEARCH_HITS, "memory: a ranking's depth; a narrower text or a filter"),
        (SEARCH_TEXT, "item: one query's text"),
        (FILTER_CONDITIONS, "item: one filter's shape"),
        (FILTER_VALUES, "item: one filter's lists; a table's index takes a where's statement"),
        (FILTER_ROWS, "memory: the ids a statement gives, held while it searches"),
        (FILTER_TEXT, "item: one value a filter keeps"),
        (VECTOR_DIMENSIONS, "item: one vector"),
        (REQUEST_BYTES, "parts: frames joined into one message, up to it"),
        (ANSWER_BYTES, "parts: frames joined into one message, up to it"),
    ];

    #[test]
    #[cfg(all(
        feature = "config",
        feature = "locks",
        feature = "channels",
        feature = "jobs",
        feature = "sql",
        feature = "records",
        feature = "metrics",
        feature = "search",
        feature = "wire"
    ))]
    fn every_bound_says_how_a_caller_goes_on_past_it_or_why_it_is_owed_none() {
        const SHAPES: [&str; 6] = ["page: ", "parts: ", "split: ", "item: ", "memory: ", "later: "];
        for limit in ALL {
            let way = WAYS.iter().find(|(named, _)| named == limit).map(|(_, way)| *way);
            let way = way.unwrap_or_else(|| panic!("{}: say in WAYS how a caller goes on past it", limit.name));
            assert!(SHAPES.iter().any(|shape| way.starts_with(shape)), "{}: {way}", limit.name);
        }
        assert_eq!(WAYS.len(), ALL.len(), "WAYS names a bound ALL does not");
    }
}
