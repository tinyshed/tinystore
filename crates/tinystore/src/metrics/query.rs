//! A query: the series of a name, of labels under conditions, or of both,
//! over a range of time. `read` gives their samples, `aggregate` their
//! buckets, `latest` the newest sample of each, and `explain` what a read or
//! an aggregate would cost.
//!
//! ```no_run
//! # use std::time::Duration;
//! # fn f(stats: tinystore::metrics::Metrics) -> tinystore::Result<()> {
//! use tinystore::metrics::{Not, Prefix};
//! let failing = stats
//!     .query()
//!     .name("http_requests_total")
//!     .since(Duration::from_hours(1))
//!     .filter("status", ["500", "502"])
//!     .filter("env", Not("dev"))
//!     .filter("host", Prefix("api-"))
//!     .read()?;
//! # Ok(())
//! # }
//! ```

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

use super::aggregate::{Asking, Op, Shape};
use super::compare::{self, Compare, Compared, ComparedGroup, Windows};
use super::engine::Engine;
use super::explain::Plan;
use super::labels::{MOST_LABELS, MOST_NAME_BYTES, MOST_VALUE_BYTES, NAME};
use super::latest::Latest;
use super::page::{AggregatePage, ComparePage, Cursor, MOST, Paging, SeriesPage, Start};
use crate::calendar::Calendar;
use crate::{Error, Not, Prefix, Result, unix_millis};

/// The values a list of a condition holds at most.
const MOST_VALUES: usize = 1000;

/// What a label's value must be for a query to take a series.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Condition {
    /// One of these values.
    OneOf(Vec<String>),
    /// None of these values, or no such label at all.
    NoneOf(Vec<String>),
    /// A value that starts with this text.
    Prefix(String),
}

/// The values a condition lists: text, or a number or a boolean as its text,
/// as a label keeps them.
pub trait Values {
    fn values(self) -> Vec<String>;
}

impl Values for &str {
    fn values(self) -> Vec<String> {
        vec![self.to_owned()]
    }
}

impl Values for String {
    fn values(self) -> Vec<String> {
        vec![self]
    }
}

impl Values for &String {
    fn values(self) -> Vec<String> {
        vec![self.clone()]
    }
}

impl<T: Values, const N: usize> Values for [T; N] {
    fn values(self) -> Vec<String> {
        self.into_iter().flat_map(Values::values).collect()
    }
}

impl<T: Values> Values for Vec<T> {
    fn values(self) -> Vec<String> {
        self.into_iter().flat_map(Values::values).collect()
    }
}

impl<T: Values + Clone> Values for &[T] {
    fn values(self) -> Vec<String> {
        self.iter().cloned().flat_map(Values::values).collect()
    }
}

macro_rules! values_as_text {
    ($($kind:ty),*) => {$(
        impl Values for $kind {
            fn values(self) -> Vec<String> {
                vec![self.to_string()]
            }
        }
    )*};
}
values_as_text!(i8, i16, i32, i64, u8, u16, u32, u64, usize, bool);

impl<T: Values> From<T> for Condition {
    fn from(values: T) -> Condition {
        Condition::OneOf(values.values())
    }
}

impl<T: Values> From<Not<T>> for Condition {
    fn from(Not(values): Not<T>) -> Condition {
        Condition::NoneOf(values.values())
    }
}

impl<T: Into<String>> From<Prefix<T>> for Condition {
    fn from(Prefix(prefix): Prefix<T>) -> Condition {
        Condition::Prefix(prefix.into())
    }
}

/// A call of a query checked, to run: what `read`, `aggregate`, `latest` or
/// `explain` gives once its query passed its checks.
pub(crate) type Checked<T> = Box<dyn FnOnce() -> Result<T> + Send>;

/// Whether a call sees what the instruments counted before it (MET-24).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fresh {
    /// Their totals are written first, when one changed.
    Written,
    /// As the file holds them.
    AsItIs,
}

/// A query being asked: its name, conditions and range, and for an
/// aggregate its buckets and groups.
#[derive(Clone)]
pub struct Query {
    pub(super) engine: Arc<Engine>,
    name: Option<String>,
    conditions: Vec<(String, Condition)>,
    since: Option<Duration>,
    from: Option<SystemTime>,
    to: Option<SystemTime>,
    every: Option<Duration>,
    calendar: Option<(Calendar, String)>,
    by: Option<Vec<String>>,
    without: Option<Vec<String>>,
    estimate: bool,
    skip_nan: bool,
    fill: bool,
    limit: Option<usize>,
    after: Option<String>,
}

impl fmt::Debug for Query {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Query")
            .field("name", &self.name)
            .field("conditions", &self.conditions)
            .field("since", &self.since)
            .field("from", &self.from)
            .field("to", &self.to)
            .field("every", &self.every)
            .field("calendar", &self.calendar)
            .field("by", &self.by)
            .field("without", &self.without)
            .field("estimate", &self.estimate)
            .field("skip_nan", &self.skip_nan)
            .field("fill", &self.fill)
            .field("limit", &self.limit)
            .field("after", &self.after)
            .finish()
    }
}

/// A query checked: its conditions on labels, the name among them as
/// `__name__`, and its range in unix milliseconds, `[from, to)`.
#[derive(Clone, Debug)]
pub(super) struct Asked {
    /// The name it asked for, which a timer's query reads as the series the
    /// timer writes.
    pub(super) name: Option<String>,
    pub(super) conditions: Vec<(String, Condition)>,
    pub(super) from: i64,
    pub(super) to: i64,
    /// The store's clock, read once a query.
    pub(super) now: i64,
}

impl Query {
    pub(super) fn of(engine: Arc<Engine>) -> Query {
        Query {
            engine,
            name: None,
            conditions: Vec::new(),
            since: None,
            from: None,
            to: None,
            every: None,
            calendar: None,
            by: None,
            without: None,
            estimate: false,
            skip_nan: false,
            fill: false,
            limit: None,
            after: None,
        }
    }

    /// The series of this name.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// A label's value under a condition: a value, a list of them, a
    /// [`Not`] or a [`Prefix`].
    pub fn filter(mut self, label: impl Into<String>, condition: impl Into<Condition>) -> Self {
        self.conditions.push((label.into(), condition.into()));
        self
    }

    /// The span before now the range covers; or `from` and `to`.
    pub fn since(mut self, span: Duration) -> Self {
        self.since = Some(span);
        self
    }

    /// The range's start, which is in it.
    pub fn from(mut self, at: SystemTime) -> Self {
        self.from = Some(at);
        self
    }

    /// The range's end, which is not in it; now unless given, a sample taken
    /// now in the range.
    pub fn to(mut self, at: SystemTime) -> Self {
        self.to = Some(at);
        self
    }

    /// An aggregate's buckets: spans this long, each beginning at a whole
    /// number of them since 1970 in UTC, the range cutting the first and the
    /// last. Without it the range is one bucket.
    pub fn every(mut self, span: Duration) -> Self {
        self.every = Some(span);
        self
    }

    /// An aggregate's buckets on the calendar of a time zone, its IANA name:
    /// `calendar(Calendar::Day, "Europe/Moscow")` begins each at a local
    /// midnight, a day 23 or 25 hours long when the clock moves. A bucket's
    /// `at` is the instant it begins, and a rate counts its own seconds.
    pub fn calendar(mut self, unit: Calendar, zone: &str) -> Self {
        self.calendar = Some((unit, zone.to_owned()));
        self
    }

    /// The labels an aggregate keeps: the series of a name that share them
    /// are one group. Without `by` and `without`, every series of a name is
    /// one group.
    pub fn by(mut self, labels: &[&str]) -> Self {
        self.by.get_or_insert_default().extend(labels.iter().map(|label| (*label).to_owned()));
        self
    }

    /// The labels an aggregate leaves out, keeping every other: `&[]` keeps
    /// every series apart.
    pub fn without(mut self, labels: &[&str]) -> Self {
        self.without.get_or_insert_default().extend(labels.iter().map(|label| (*label).to_owned()));
        self
    }

    /// A timer's percentile also gives a point between the bounds of the
    /// bucket of its spread that holds the rank, interpolated as Prometheus'
    /// `histogram_quantile` does: an estimate, which no measurement gave.
    pub fn estimate(mut self) -> Self {
        self.estimate = true;
        self
    }

    /// An aggregate passes a NaN sample over rather than refuse it: the
    /// sample counts in no value, and its bucket's `skipped` says how many
    /// it passed over. A bucket of NaN alone is left out, as one without
    /// samples is. An infinity is still refused, since it is a value.
    pub fn skip_nan(mut self) -> Self {
        self.skip_nan = true;
        self
    }

    /// An aggregate gives every bucket of the range that retention keeps, a
    /// bucket without samples [`Value::Empty`](super::Value::Empty), with
    /// no samples and `partial` as its span gives it: a chart draws every
    /// hour of a day, an empty one as it chooses. A group without a sample
    /// is still left out, since nothing names it. It takes `since` or
    /// `from`. Without `limit`, more buckets a group than the store's memory
    /// holds is `limit`, before anything is read; with `limit` each page
    /// fills the stretch of each group it holds, and its `limit` counts the
    /// empty buckets too, so that the pages give the buckets one call gives.
    ///
    /// ```no_run
    /// # use std::time::Duration;
    /// # fn f(stats: tinystore::metrics::Metrics) -> tinystore::Result<()> {
    /// use tinystore::metrics::Op;
    /// let day = stats.query().name("errors_total").since(Duration::from_hours(24)).every(Duration::from_hours(1));
    /// let hours = day.fill().aggregate(Op::Increase)?.items;
    /// let drawn: Vec<f64> = hours[0].buckets.iter().map(|hour| hour.value.exact().unwrap_or(0.0)).collect();
    /// # Ok(())
    /// # }
    /// ```
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    /// A read in pages: each at most this many samples, 100,000 at most, and
    /// its `next` while there is more.
    pub fn limit(mut self, samples: usize) -> Self {
        self.limit = Some(samples);
        self
    }

    /// The page after the one whose `next` this is, read with the same query
    /// and `limit`: the range, and the clock, the first page read.
    pub fn after(mut self, next: &str) -> Self {
        self.after = Some(next.to_owned());
        self
    }

    /// The samples of each series the query finds, in its range: a series
    /// without one is left out. It reads any number of series and samples,
    /// a few megabytes of them at a time. Without `limit` the page is the
    /// whole answer, held of the store's memory while it is built, 32 bytes
    /// a sample: past that it is a `limit` error naming `store memory`,
    /// never fewer series or samples. With `limit` it is a page, which stops
    /// before what would pass `limit` and gives `next`; it may hold fewer
    /// samples than `limit` and still have one.
    pub fn read(&self) -> Result<SeriesPage> {
        self.checked_read().and_then(|read| read())
    }

    /// `read` in its two steps: the query checked now, its `since` an
    /// absolute start from the store's clock, and the read it gives, which
    /// the async API runs on the store's pool.
    pub(crate) fn checked_read(&self) -> Result<Checked<SeriesPage>> {
        let check = |query: &Query| query.plain("read").and_then(|()| query.paged(None));
        let query = self.clone();
        self.once_checked(Fresh::Written, check, move |engine, (asked, paging)| {
            let (series, place) = engine.read(&asked, paging.as_ref())?;
            let next = place.zip(paging).map(|(place, paging)| Cursor::after(&asked, &paging, Start::Series(place)));
            Ok(SeriesPage::of(series, next.map(|next| next.written()), query))
        })
    }

    /// The buckets of each group of the series the query finds, each one
    /// exact value of `op`, rounded once: a group without a sample in the
    /// range is left out, and so is a bucket without one. An `op` a series'
    /// kind has not is `invalid`, and so is a bucket over a NaN, unless the
    /// query passes NaN over with `skip_nan`, an infinity or a counter below
    /// zero. It reads any number of series and samples, a few megabytes of
    /// them at a time. Without `limit` the page is the whole answer, held
    /// of the store's memory while it is built: past that it is a `limit`
    /// error naming `store memory`, never fewer buckets. With `limit` it is a page of that many
    /// buckets, fewer only on the last, a stretch without samples costing it
    /// nothing, which ends between two whole buckets of a group and gives
    /// `next`. A page reads the series of its own groups over the stretch of
    /// the range its buckets cover, and nothing the pages before it read.
    pub fn aggregate(&self, op: Op) -> Result<AggregatePage> {
        self.checked_aggregate(op).and_then(|aggregate| aggregate())
    }

    /// `aggregate` in its two steps, as [`Query::checked_read`] is `read`.
    pub(crate) fn checked_aggregate(&self, op: Op) -> Result<Checked<AggregatePage>> {
        let check = move |query: &Query| {
            let shape = query.shape(op)?;
            let (asked, paging) = query.paged(Some(op))?;
            shape.check_fill(asked.from, asked.to, paging.is_some(), query.engine.memory.limit())?;
            Ok(((asked, paging), shape))
        };
        let query = self.clone();
        self.once_checked(Fresh::Written, check, move |engine, ((asked, paging), shape)| {
            let (groups, place) = engine.aggregate(&asked, &shape, paging.as_ref())?;
            let next = place.zip(paging).map(|(place, paging)| Cursor::after(&asked, &paging, Start::Group(place)));
            Ok(AggregatePage::of(groups, next.map(|next| next.written()), query, op))
        })
    }

    /// An aggregate as [`Query::aggregate`] answers it, a page's `next`, and
    /// what it read: a test holds a call to what it costs.
    #[cfg(test)]
    pub(super) fn aggregate_costing(
        &self,
        op: Op,
    ) -> Result<(Vec<super::Aggregate>, Option<String>, super::counting::Cost)> {
        let shape = self.shape(op)?;
        let (asked, paging) = self.paged(Some(op))?;
        let Some(paging) = paging else {
            let (groups, cost) = self.engine.aggregate_whole(&asked, &shape)?;
            return Ok((groups, None, cost));
        };
        let (groups, place, cost) = self.engine.aggregate_page(&asked, &shape, &paging)?;
        let next = place.map(|place| Cursor::after(&asked, &paging, Start::Group(place)).written());
        Ok((groups, next, cost))
    }

    /// The `op` over the newest `window` against the median of the windows
    /// before it, which [`Compare::against`] reaches back over: the query's
    /// name and conditions, and its `estimate` and `skip_nan`, as an
    /// aggregate takes them; no range, buckets or `fill`. Its `by`,
    /// `without`, `limit` and `after` are [`Compare::groups`]'s.
    pub fn compare(&self, op: Op, window: Duration) -> Compare {
        Compare::of(self.clone(), op, window)
    }

    /// `compare` in its two steps, as [`Query::checked_read`] is `read`:
    /// every window's aggregate from one snapshot, the newest first.
    pub(super) fn checked_compare(&self, op: Op, windows: Windows) -> Result<Checked<Compared>> {
        let check = move |query: &Query| {
            query.uncut()?;
            let shape = query.shape(op)?;
            Ok((query.asked()?, shape))
        };
        let estimate = self.estimate;
        self.once_checked(Fresh::Written, check, move |engine, (asked, shape)| {
            let ranges = windows.ranges(asked.now);
            compare::compared(engine.aggregate_ranges(&asked, &shape, &ranges)?, estimate)
        })
    }

    /// [`Compare::groups`] in its two steps, as [`Query::checked_read`] is
    /// `read`: a page's groups, each window's aggregate of each group.
    pub(super) fn checked_compare_groups(
        &self,
        compare: Compare,
        op: Op,
        windows: Windows,
    ) -> Result<Checked<ComparePage>> {
        let check = move |query: &Query| {
            query.windowed()?;
            let shape = query.shape(op)?;
            Ok((query.paged_as(Some(op), &format!("compare~{windows:?}"))?, shape))
        };
        let estimate = self.estimate;
        self.once_checked(Fresh::Written, check, move |engine, ((asked, paging), shape)| {
            let ranges = windows.ranges(asked.now);
            let (groups, place) = engine.compare_groups(&asked, &shape, &ranges, paging.as_ref())?;
            let groups = groups.into_iter().map(|(group, windows)| {
                compare::compared_buckets(windows, estimate).map(|compared| ComparedGroup::of(group, compared))
            });
            let groups = groups.collect::<Result<Vec<_>>>()?;
            let next = place.zip(paging).map(|(place, paging)| Cursor::after(&asked, &paging, Start::Group(place)));
            Ok(ComparePage::of(groups, next.map(|next| next.written()), compare))
        })
    }

    /// The newest sample of each series the query finds, when it has one in
    /// the range: a series that stopped writing leaves the answer rather
    /// than show its last value for ever. It answers any number of series,
    /// held of the store's memory, which alone refuses them, `limit`.
    pub fn latest(&self) -> Result<Vec<Latest>> {
        self.checked_latest().and_then(|latest| latest())
    }

    /// `latest` in its two steps, as [`Query::checked_read`] is `read`.
    pub(crate) fn checked_latest(&self) -> Result<Checked<Vec<Latest>>> {
        let check =
            |query: &Query| query.plain("latest").and_then(|()| query.unpaged("latest")).and_then(|()| query.asked());
        self.once_checked(Fresh::Written, check, |engine, asked| engine.latest(&asked))
    }

    /// What `read`, or `aggregate` when given its `op`, would read, and the
    /// store's memory where its answer whole is more than that holds: the
    /// call would fail `limit`, and its pages answer. It decodes no block.
    ///
    /// ```no_run
    /// # use std::time::Duration;
    /// # fn f(stats: tinystore::metrics::Metrics) -> tinystore::Result<()> {
    /// use tinystore::metrics::Op;
    /// let month = stats.query().name("cpu").since(Duration::from_hours(30 * 24));
    /// let plan = month.clone().every(Duration::from_hours(1)).explain(Op::Avg)?;
    /// assert!(plan.exceeds.is_none(), "whole hours answer from their summaries");
    /// let read = month.explain(None)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn explain(&self, op: impl Into<Option<Op>>) -> Result<Plan> {
        self.checked_explain(op.into()).and_then(|explain| explain())
    }

    /// `explain` in its two steps, as [`Query::checked_read`] is `read`.
    pub(crate) fn checked_explain(&self, op: Option<Op>) -> Result<Checked<Plan>> {
        let check = move |query: &Query| {
            let shape = query.unpaged("explain").and_then(|()| match op {
                Some(op) => query.shape(op).map(Some),
                None => query.plain("a read").map(|()| None),
            });
            shape.and_then(|shape| Ok((query.asked()?, shape)))
        };
        // it decodes nothing, so it writes nothing
        self.once_checked(Fresh::AsItIs, check, |engine, (asked, shape)| engine.explain(&asked, shape.as_ref()))
    }

    /// What runs a query once `check` passed, on the engine, its errors and
    /// those of the check named as the engine's. A query that sees the
    /// instruments writes their totals first when it finds one that
    /// changed, and is checked again after, since its range ends at the
    /// clock and the write's samples lie at it: its own write's, or those of
    /// a write under way it waited for. A page after the first writes
    /// nothing: it keeps the first page's clock, which a write's samples lie
    /// past.
    fn once_checked<C: Send + 'static, T: 'static>(
        &self,
        fresh: Fresh,
        check: impl Fn(&Query) -> Result<C> + Send + 'static,
        run: impl FnOnce(&Engine, C) -> Result<T> + Send + 'static,
    ) -> Result<Checked<T>> {
        let checked = check(self).map_err(|error| error.within("metrics"))?;
        let query = self.clone();
        let call = move || -> Result<T> {
            let sees = fresh == Fresh::Written && query.after.is_none();
            let checked = if sees {
                query.engine.write_before_read(query.name.as_deref())?;
                check(&query)?
            } else {
                checked
            };
            run(&query.engine, checked)
        };
        Ok(Box::new(move || call().map_err(|error| error.within("metrics"))))
    }

    /// An aggregate's buckets and groups, checked.
    fn shape(&self, op: Op) -> Result<Shape> {
        let asking = Asking {
            every: self.every,
            calendar: self.calendar.as_ref().map(|(unit, zone)| (*unit, zone.as_str())),
            by: self.by.as_deref(),
            without: self.without.as_deref(),
            name: self.name.as_deref(),
            estimate: self.estimate,
            skip_nan: self.skip_nan,
            fill: self.fill,
        };
        Shape::of(op, asking)
    }

    /// Refuses what only an aggregate takes, for a call that is none.
    fn plain(&self, call: &str) -> Result<()> {
        let asks = self.every.is_some() || self.calendar.is_some() || self.by.is_some() || self.without.is_some();
        if asks || self.estimate || self.skip_nan || self.fill {
            let fields = "`every`, `calendar`, `by`, `without`, `estimate`, `skip_nan` and `fill`";
            return Err(Error::invalid(format!("{fields} are an aggregate's: {call} takes none")));
        }
        Ok(())
    }

    /// Refuses what a comparison chooses itself, its windows, and asks for
    /// the name whose series it compares.
    fn windowed(&self) -> Result<()> {
        let ranged = self.since.is_some() || self.from.is_some() || self.to.is_some();
        if ranged || self.every.is_some() || self.calendar.is_some() || self.fill {
            return Err(Error::invalid(
                "compare chooses its windows: no `since`, `from`, `to`, `every`, `calendar` or `fill`",
            ));
        }
        if self.name.is_none() {
            return Err(Error::invalid("compare answers one name's series: the query gives `name`"));
        }
        Ok(())
    }

    /// Refuses what a comparison chooses itself, and what only its `groups`
    /// take: `run` answers one group of every series it finds, whole.
    fn uncut(&self) -> Result<()> {
        self.windowed()?;
        if self.by.is_some() || self.without.is_some() || self.limit.is_some() || self.after.is_some() {
            return Err(Error::invalid(
                "compare's `run` answers one group: `by`, `without`, `limit` and `after` are its `groups`'",
            ));
        }
        Ok(())
    }

    /// Refuses `limit` and `after`, which only a call that answers pages
    /// takes.
    fn unpaged(&self, call: &str) -> Result<()> {
        if self.limit.is_some() || self.after.is_some() {
            return Err(Error::invalid(format!(
                "`limit` and `after` are those of a read, an aggregate and compare's groups: {call} takes neither"
            )));
        }
        Ok(())
    }

    /// The query checked, and the page it asks for when given `limit`, a
    /// read's or the aggregate's of `op`: the first, or the one `after`
    /// names, whose range and clock replace those the query would read now.
    pub(super) fn paged(&self, op: Option<Op>) -> Result<(Asked, Option<Paging>)> {
        self.paged_as(op, "")
    }

    /// `paged` for a call that names itself in the cursor, `call`, so that
    /// another call's `next` is refused: latest's, a comparison's with its
    /// windows.
    fn paged_as(&self, op: Option<Op>, call: &str) -> Result<(Asked, Option<Paging>)> {
        let mut asked = self.asked()?;
        let Some(limit) = self.limit else {
            if self.after.is_some() {
                return Err(Error::invalid("`after` goes on from a page: a call takes it with `limit`"));
            }
            return Ok((asked, None));
        };
        if limit == 0 || limit > MOST {
            return Err(Error::invalid(format!("a page of 1 to {MOST} samples or buckets, not {limit}")));
        }
        let query = self.digest(&asked, op, call);
        let Some(after) = &self.after else { return Ok((asked, Some(Paging { limit, query, from: Start::First }))) };
        let cursor = Cursor::read(after)?;
        if cursor.query != query {
            return Err(
                crate::reasons::PAGE_WRONG_CURSOR.error(format!("after {after:?}: a page's next of another query"))
            );
        }
        (asked.from, asked.to, asked.now) = (cursor.from, cursor.to, cursor.now);
        Ok((asked, Some(Paging { limit, query, from: cursor.start })))
    }

    /// The query a cursor goes on with, as its conditions, its range and an
    /// aggregate's `op` and buckets were given, before `since` was read
    /// against the clock: sixteen hex digits of their SHA-256.
    fn digest(&self, asked: &Asked, op: Option<Op>, call: &str) -> String {
        let (from, to) = (self.from.map(unix_millis), self.to.map(unix_millis));
        let mut given = format!("{:?}~{from:?}~{to:?}~{op:?}~{:?}~{:?}", self.since, self.every, self.calendar);
        given.push_str(&format!("~{:?}~{:?}~{}", self.by, self.without, self.estimate));
        if self.skip_nan {
            // only when given, so that a cursor written before it was goes on
            given.push_str("~skip_nan");
        }
        if self.fill {
            given.push_str("~fill");
        }
        if !call.is_empty() {
            given.push_str(&format!("~{call}"));
        }
        for (label, condition) in &asked.conditions {
            given.push_str(&format!("~{label:?}={condition:?}"));
        }
        let hash = Sha256::digest(given.as_bytes());
        hash[..8].iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// The query checked against what a read may ask, at the store's time.
    pub(super) fn asked(&self) -> Result<Asked> {
        let now = self.engine.now();
        let from = match (self.since, self.from) {
            (Some(_), Some(_)) => {
                return Err(Error::invalid("a query starts `since` before now or `from` a time, not both"));
            }
            (Some(span), None) => now.saturating_sub(crate::clock::millis(span)),
            (None, Some(from)) => unix_millis(from),
            (None, None) => i64::MIN,
        };
        // a range that starts after now and says no end is empty, not inverted
        let to = self.to.map_or(now.saturating_add(1).max(from), unix_millis);
        if to < from {
            return Err(Error::invalid("a query whose range ends before it starts"));
        }
        let mut conditions = Vec::with_capacity(self.conditions.len() + 1);
        if let Some(name) = &self.name {
            conditions.push((NAME.to_owned(), Condition::OneOf(vec![name.clone()])));
        }
        for (label, condition) in &self.conditions {
            conditions.push((label.clone(), check(label, condition)?));
        }
        if conditions.is_empty() {
            return Err(Error::invalid(
                "a query finds its series by `name` or by a label's value, list or prefix: this one gives neither",
            ));
        }
        if conditions.iter().all(|(_, condition)| matches!(condition, Condition::NoneOf(_))) {
            return Err(Error::invalid(
                "a query finds its series by a name, or a label's value, list or prefix: `Not` alone would read every \
                 series",
            ));
        }
        if conditions.len() > MOST_LABELS {
            return Err(Error::invalid(format!("a query of more than {MOST_LABELS} conditions")));
        }
        Ok(Asked { name: self.name.clone(), conditions, from, to, now })
    }
}

/// A condition as a query keeps it: its values sorted and each once; one on
/// a label of the store's own, of no values or of too many is refused.
fn check(label: &str, condition: &Condition) -> Result<Condition> {
    let condition_of = || format!("label {label:?}");
    if super::labels::is_own(label) {
        return Err(Error::invalid(format!("{}: a name beginning with __ is the store's own", condition_of())));
    }
    if label.is_empty() || label.len() > MOST_NAME_BYTES {
        return Err(Error::invalid(format!("{}: a name of 1 to {MOST_NAME_BYTES} bytes", condition_of())));
    }
    let checked = |values: &Vec<String>| -> Result<Vec<String>> {
        if values.is_empty() || values.len() > MOST_VALUES {
            return Err(Error::invalid(format!("{}: a condition lists 1 to {MOST_VALUES} values", condition_of())));
        }
        if values.iter().any(|value| value.len() > MOST_VALUE_BYTES) {
            return Err(Error::invalid(format!("{}: a value of {MOST_VALUE_BYTES} bytes at most", condition_of())));
        }
        let mut values = values.clone();
        values.sort_unstable();
        values.dedup();
        Ok(values)
    };
    Ok(match condition {
        Condition::OneOf(values) => Condition::OneOf(checked(values)?),
        Condition::NoneOf(values) => Condition::NoneOf(checked(values)?),
        Condition::Prefix(prefix) if prefix.is_empty() || prefix.len() > MOST_VALUE_BYTES => {
            return Err(Error::invalid(format!("{}: a prefix of 1 to {MOST_VALUE_BYTES} bytes", condition_of())));
        }
        Condition::Prefix(prefix) => Condition::Prefix(prefix.clone()),
    })
}

#[cfg(test)]
#[path = "query_tests.rs"]
mod tests;
