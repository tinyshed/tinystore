//! Counts: how many events a read finds, the most frequent values of a key,
//! and rows of counts and of what fields' numbers add up to, a row a span of
//! time and a value of the keys asked; and what a store holds, its streams.
//!
//! ```text
//! api.list().since(DAY).count()                                   → 42
//! api.list().since(HOUR).top("route")                             → "/notes" 12, "/login" 7, …
//! api.list().since(DAY).aggregate(&Aggregate::new().every(HOUR).by(["level"]))
//!                                                                 → 13:00 error 3, 13:00 warn 41, …
//! ```
//!
//! Each walks every event the read finds, a page at a time, so that what it
//! holds is its answer and never the events. Where a block's columns decide
//! what a read keeps, a range, names, a level, a trace, no event is built
//! at all (`rows.rs`): a count of a range alone, and an aggregate of one
//! that only counts, take their rows' own counts; any other count, a top
//! and an aggregate read of each block the columns of the keys they ask,
//! each different value once. A condition on a field or a text walks the
//! events, built of the parts the call asks alone.

use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};
use std::time::{Duration, SystemTime};

use rusqlite::params;
use serde_json::Value;

use super::engine::{Records, nanos};
use super::event::{Event, Fields};
use super::events::AllEvents;
use super::read::{EVENT_HELD, List, OWN};
use super::rows::Entry;
use crate::calendar::{Calendar, LocalDate, Zoned};
use crate::limits::{AGGREGATE_ROWS, COUNT_BYTES, SUM_RANGE};
use crate::sqlite::sql_error;
use crate::{Error, Reservation, Result, unix_nanos};

/// The values `top` and the events `largest` give unless its read's limit
/// says, and at most.
const TOP: usize = 10;
const MOST_TOP: usize = 1000;
/// The rows `aggregate` gives at most.
const MOST_ROWS: usize = AGGREGATE_ROWS.bound as usize;
/// What the different values a count holds may weigh at most: of the key
/// `top` counts, or of every field `distinct` names in every row, each its
/// JSON and what its map spends on it.
///
/// It bounds working memory, about a million short values, and is owed no
/// page: `top` must count every value of its range before it knows the
/// first, and two ranges' tops do not add up to the top of both, so a
/// shorter range or a `where` is the way on, as it is for `distinct`.
const MOST_HELD: usize = COUNT_BYTES.bound as usize;
const HELD_EACH: usize = 64;

/// A value of a key and how many events hold it.
#[derive(Clone, Debug, PartialEq)]
pub struct Top {
    pub value: Value,
    pub count: u64,
}

/// A number a field holds: an integer exactly, however large a sum of them
/// grows, or a float.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Number {
    Integer(i128),
    Float(f64),
}

impl Number {
    pub fn as_f64(self) -> f64 {
        match self {
            Number::Integer(integer) => integer as f64,
            Number::Float(float) => float,
        }
    }
}

/// What a row says of the numbers a field holds; a field with no number in
/// a row has none there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    /// The row's events whose value there is a number, which `avg` divides
    /// `sum` by.
    pub samples: u64,
    pub sum: Number,
    pub min: Number,
    pub max: Number,
    pub avg: f64,
}

/// A row of `aggregate`: a span of time and a value of each key `by` named.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Where the span begins, counted from 1970 in UTC.
    pub at: SystemTime,
    pub count: u64,
    /// Each key `by` named, as it was written, with its value; null for
    /// events without it.
    pub by: BTreeMap<String, Value>,
    pub stats: BTreeMap<String, Stats>,
    /// How many different values each field `distinct` named has.
    pub distinct: BTreeMap<String, u64>,
    /// The local date a calendar's span begins on, `2026-11-19`: a week's
    /// Monday, a month's first; none without a calendar.
    pub date: Option<LocalDate>,
}

/// What `aggregate` makes rows of: spans of `every` or of a calendar, the
/// values of the keys in `by`, and of the fields in `stats` and `distinct`.
#[derive(Clone, Debug, Default)]
pub struct Aggregate {
    every: Option<Duration>,
    calendar: Option<(Calendar, String)>,
    by: Vec<String>,
    stats: Vec<String>,
    distinct: Vec<String>,
    fill: bool,
}

impl Aggregate {
    pub fn new() -> Aggregate {
        Aggregate::default()
    }

    /// A row a span this long, each beginning at a whole number of them
    /// since 1970; the whole range is one span without it.
    pub fn every(mut self, span: Duration) -> Self {
        self.every = Some(span);
        self
    }

    /// A row a span of the calendar of a time zone, its IANA name:
    /// `calendar(Calendar::Day, "Europe/Moscow")` begins each at a local
    /// midnight, a day 23 or 25 hours long when the clock moves; a row's `at`
    /// is the instant its span begins.
    pub fn calendar(mut self, unit: Calendar, zone: &str) -> Self {
        self.calendar = Some((unit, zone.to_owned()));
        self
    }

    /// A row a value of each key: a field's, or `stream`, `name`, `level` or
    /// `message`, which are the event's own before a field of that name.
    pub fn by<S: Into<String>>(mut self, keys: impl IntoIterator<Item = S>) -> Self {
        self.by.extend(keys.into_iter().map(Into::into));
        self
    }

    /// The count, sum, least, most and mean of each field's numbers.
    pub fn stats<S: Into<String>>(mut self, keys: impl IntoIterator<Item = S>) -> Self {
        self.stats.extend(keys.into_iter().map(Into::into));
        self
    }

    /// How many different values each field has.
    pub fn distinct<S: Into<String>>(mut self, keys: impl IntoIterator<Item = S>) -> Self {
        self.distinct.extend(keys.into_iter().map(Into::into));
        self
    }

    /// Every key whose value its rows read.
    fn keys(&self) -> Vec<&str> {
        self.by.iter().chain(&self.stats).chain(&self.distinct).map(String::as_str).collect()
    }

    /// Whether its rows are spans of time and their counts alone.
    fn only_counts(&self) -> bool {
        self.by.is_empty() && self.stats.is_empty() && self.distinct.is_empty()
    }

    /// A row for every span of the range the stream keeps, of each value of
    /// `by` the answer has, an empty one counting 0: the read needs a start,
    /// `since` or `from`, and the rows, filled ones too, are 10,000 at most.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }
}

/// What a store holds of a stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamInfo {
    pub name: String,
    /// How long it keeps its events.
    pub keep: Duration,
    /// Where what it keeps begins: its oldest event's time, or where its
    /// `keep` begins while it holds events from before, which no read finds.
    pub retained_from: SystemTime,
    pub newest: SystemTime,
}

impl List {
    /// How many events the read finds.
    pub fn count(&self) -> Result<u64> {
        let events = self.walk_for("count", &[])?;
        if self.asks_a_range_alone() {
            // from the rows' own counts, the times alone of those the range cuts
            return self.count_by_rows().map(|(found, _)| found).map_err(|error| self.within(error));
        }
        let mut found = 0;
        if self.narrows_by_columns() {
            // a name, a level, a trace: each block's columns say which events, and none is built
            let seen = self.each_seen(&[], &mut |_| {
                found += 1;
                Ok(())
            });
            return seen.map(|_| found).map_err(|error| self.within(error));
        }
        for event in events {
            event?;
            found += 1;
        }
        Ok(found)
    }

    /// The most frequent values of `key` and how many events hold each, the
    /// most first and those as frequent in the order of their JSON: ten
    /// unless the read's limit says, 1000 at most. The key is a field's or a
    /// context's, or `stream`, `name`, `level` or `message`.
    pub fn top(&self, key: &str) -> Result<Vec<Top>> {
        let limit = self.given_limit().unwrap_or(TOP);
        if !(1..=MOST_TOP).contains(&limit) {
            return Err(Error::invalid(format!("top {limit} values: it gives 1 to {MOST_TOP}")));
        }
        let (mut counts, mut held): (HashMap<String, Top>, Held) = (HashMap::new(), Held::default());
        let mut count = |entry: Option<&Entry>| -> Result<()> {
            let Some(entry) = entry else { return Ok(()) };
            if !counts.contains_key(entry.json.as_str()) {
                held.add(&entry.json, true).map_err(|error| error.within(key))?;
                counts.insert(entry.json.clone(), Top { value: entry.value.clone(), count: 0 });
            }
            if let Some(top) = counts.get_mut(entry.json.as_str()) {
                top.count += 1;
            }
            Ok(())
        };
        let events = self.walk_for("top", &[key])?;
        if self.narrows_by_columns() {
            // each block's column of the key, each different value read once, and no event built
            let seen = self.each_seen(&columns_of(&[key]), &mut |seen| count((seen.entry)(key)));
            seen.map_err(|error| self.within(error))?;
        } else {
            for event in events {
                count(value_of(&event?, key).map(Entry::of).as_ref())?;
            }
        }
        let mut top: Vec<Top> = counts.into_values().collect();
        top.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.value.to_string().cmp(&b.value.to_string())));
        top.truncate(limit);
        Ok(top)
    }

    /// The events whose value at `key` is a JSON number, the largest first:
    /// what sorting every event the read finds by that number would give
    /// first, ten unless the read's limit says, 1000 at most. The key is a
    /// field's, else a context's; an event without a number there is passed
    /// over, and events of one number come in the read's order. It walks
    /// the read as `count` does and holds the events it gives, of the
    /// store's memory: past it the answer is `limit`, never a shorter list.
    pub fn largest(&self, key: &str) -> Result<Vec<Event>> {
        let limit = self.given_limit().unwrap_or(TOP);
        if !(1..=MOST_TOP).contains(&limit) {
            return Err(Error::invalid(format!("largest {limit} events: it gives 1 to {MOST_TOP}")));
        }
        let mut largest = Largest { kept: BinaryHeap::new(), limit, held: self.nothing_held(), bytes: 0 };
        for (place, event) in self.walk("largest")?.enumerate() {
            let event = event?;
            if let Some(number) = value_of(&event, key).as_ref().and_then(number) {
                largest.offer(Ranked { number, place, event }).map_err(|error| error.within(key))?;
            }
        }
        Ok(largest.kept.into_sorted_vec().into_iter().map(|Reverse(ranked)| ranked.event).collect())
    }

    /// A row for each span and each value of the keys `by` names, in the
    /// order of their spans: an answer whole, or an error of kind `limit`
    /// past 10,000 rows.
    pub fn aggregate(&self, aggregate: &Aggregate) -> Result<Vec<Row>> {
        let spans = Spans::of(aggregate)?;
        let (first, _) = self.span()?;
        let filled =
            if aggregate.fill { self.kept_span()?.map(|kept| spans.within(kept, first)).transpose()? } else { None };
        let mut rows =
            Rows { asked: aggregate, rows: HashMap::new(), count: 0, held: Held::default(), key: String::new() };
        let events = self.walk_for("aggregate", &aggregate.keys())?;
        if aggregate.only_counts() && self.asks_a_range_alone() {
            // from the rows' own counts where a span holds a row whole, its times alone otherwise
            let span_of = |at: i64| {
                let begins = spans.start(at, first);
                (begins, spans.end(begins))
            };
            let counted = self.spans_by_rows(&span_of, &mut |begins, events| rows.add_events(begins, events));
            counted.map_err(|error| self.within(error))?;
        } else if self.narrows_by_columns() {
            // each block's columns give its events' values of the keys asked, and none is built
            let keys = columns_of(&aggregate.keys());
            let counted = self.each_seen(&keys, &mut |seen| rows.add(spans.start(seen.at, first), seen.entry));
            counted.map_err(|error| self.within(error))?;
        } else {
            let keys = aggregate.keys();
            for event in events {
                let event = event?;
                let held = keys.iter().filter_map(|key| Some((*key, Entry::of(value_of(&event, key)?))));
                let held: Vec<(&str, Entry)> = held.collect();
                let entry_of = |key: &str| held.iter().find(|(held, _)| *held == key).map(|(_, entry)| entry);
                rows.add(spans.start(unix_nanos(event.at), first), &entry_of)?;
            }
        }
        if let Some(starts) = filled {
            rows.fill(&starts)?;
        }
        Ok(rows.finish(&spans))
    }
}

/// What an aggregate's rows span, in nanoseconds since 1970.
enum Spans {
    /// The whole range, one row.
    Range,
    /// A width counted from 1970 in UTC.
    Every(i64),
    /// A span of a calendar in a time zone.
    Calendar(Zoned),
}

impl Spans {
    fn of(aggregate: &Aggregate) -> Result<Spans> {
        match (aggregate.every, &aggregate.calendar) {
            (Some(_), Some(_)) => Err(Error::invalid("an aggregate's rows are `every` or `calendar`, not both")),
            (Some(span), None) if span.is_zero() => Err(Error::invalid("every: a span longer than none")),
            (Some(span), None) => Ok(Spans::Every(nanos(span))),
            (None, Some((unit, zone))) => Ok(Spans::Calendar(Zoned::of(*unit, zone)?)),
            (None, None) => Ok(Spans::Range),
        }
    }

    /// Where the row of an event at `at` begins; `first`, the range's start,
    /// when the range is one row.
    fn start(&self, at: i64, first: i64) -> i64 {
        match self {
            Spans::Range => first,
            Spans::Every(every) => at.div_euclid(*every) * every,
            Spans::Calendar(zoned) => zoned.start_nanos(at),
        }
    }

    /// Where every span of the range from `kept`'s first to its last begins,
    /// the spans that cut it included: refused before a read once they are
    /// more than an aggregate's rows. `first` is the one row's start.
    fn within(&self, (from, to): (i64, i64), first: i64) -> Result<Vec<i64>> {
        let mut starts = Vec::new();
        let mut at = self.start(from, first);
        while at <= to {
            if starts.len() == MOST_ROWS {
                return Err(past_rows());
            }
            starts.push(at);
            if matches!(self, Spans::Range) {
                break;
            }
            at = self.end(at);
        }
        Ok(starts)
    }

    /// Where the span after the one that begins at `start` begins; never,
    /// when the range is one row.
    fn end(&self, start: i64) -> i64 {
        match self {
            Spans::Range => i64::MAX,
            Spans::Every(every) => start.saturating_add(*every),
            Spans::Calendar(zoned) => zoned.end_nanos(start),
        }
    }

    /// The local date a calendar's span that begins at `start` begins on.
    fn date(&self, start: i64) -> Option<LocalDate> {
        match self {
            Spans::Calendar(zoned) => zoned.date_nanos(start),
            Spans::Range | Spans::Every(_) => None,
        }
    }
}

/// An aggregate's answer past the rows it gives, which no smaller answer
/// stands for.
fn past_rows() -> Error {
    let refused = format!("past the {MOST_ROWS} rows an aggregate gives: ask a shorter range or a wider every");
    AGGREGATE_ROWS.refuse(MOST_ROWS as u64 + 1, refused)
}

impl AllEvents {
    /// Every stream with events, by name: what it keeps, where what it keeps
    /// begins, and its newest event's time.
    pub fn streams(&self) -> Result<Vec<StreamInfo>> {
        self.records.streams_held()
    }
}

/// The times of a stream's rows that reach past `?2`: of a segment a delete
/// left holes in, its blocks', which hold its events alone, since its own
/// span keeps the times of its holes for keep.
const TIMES_HELD: &str = "select min(first_at), max(last_at) from
    (select first_at, last_at from heads where stream = ?1 and last_at >= ?2
     union all select first_at, last_at from segments as s where stream = ?1 and holder is null and last_at >= ?2
        and not exists (select 1 from segments as p where (p.id = s.id or p.holder = s.id) and p.erased > 0)
     union all select b.first_at, b.last_at from blocks as b where b.segment in
        (select s.id from segments as s where stream = ?1 and holder is null and last_at >= ?2
            and exists (select 1 from segments as p where (p.id = s.id or p.holder = s.id) and p.erased > 0)))";
/// The events of a stream's rows that `TIMES_HELD` reads, and what the head
/// rows' bodies, the segments' with their blocks' and the events' ids weigh.
/// A merge's places hold none of either: their holder counts and keeps them,
/// less the holes a delete left among their slots.
#[cfg(feature = "client")]
const EVENTS_HELD: &str = "select coalesce(sum(events), 0), coalesce(sum(bytes), 0) from
    (select count as events, size as bytes from heads where stream = ?1 and last_at >= ?2
     union all select s.held - (select sum(p.erased) from segments as p where p.id = s.id or p.holder = s.id),
        length(s.body) + (select coalesce(sum(b.size), 0) from blocks as b where b.segment = s.id)
        from segments as s where s.stream = ?1 and s.holder is null and s.last_at >= ?2
     union all select 0, coalesce(sum(octet_length(id)), 0) from event_ids where stream = ?1)";

impl Records {
    fn streams_held(&self) -> Result<Vec<StreamInfo>> {
        let now = self.now();
        let mut held = Vec::new();
        for stream in self.every_stream() {
            let cutoff = now.saturating_sub(nanos(stream.keeps()));
            if let Some((oldest, newest)) = self.times_held(stream.id, cutoff)? {
                let time = crate::clock::from_unix_nanos;
                let info = StreamInfo {
                    name: stream.name.to_string(),
                    keep: stream.keeps(),
                    retained_from: time(oldest.max(cutoff)),
                    newest: time(newest),
                };
                held.push(info);
            }
        }
        held.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(held)
    }

    /// What each stream with events holds of what it keeps, as `streams`
    /// finds them: its events and what they weigh, a stream a read, so that
    /// a big store keeps no reader open for long.
    #[cfg(feature = "client")]
    pub(crate) fn held(&self) -> Result<Vec<crate::engine::Held>> {
        let now = self.now();
        let mut held = Vec::new();
        for stream in self.every_stream() {
            let cutoff = now.saturating_sub(nanos(stream.keeps()));
            let (count, bytes): (i64, i64) = self
                .file
                .read(|connection| {
                    let select = connection.prepare_cached(EVENTS_HELD);
                    let row = select.and_then(|mut select| {
                        select.query_row(params![stream.id, cutoff], |row| Ok((row.get(0)?, row.get(1)?)))
                    });
                    row.map_err(|error| sql_error("read what a stream holds", error))
                })
                .map_err(|error| error.within(format!("stream {}", stream.name)))?;
            if count > 0 {
                let name = stream.name.to_string();
                held.push(crate::engine::Held { name, count: count.unsigned_abs(), bytes: bytes.unsigned_abs() });
            }
        }
        held.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(held)
    }

    /// The times of a stream's oldest and newest rows that reach past
    /// `cutoff`; none when it has none.
    fn times_held(&self, stream: i64, cutoff: i64) -> Result<Option<(i64, i64)>> {
        let failed = |error| sql_error("read the times a stream holds", error);
        self.file.read(|connection| {
            let held = connection.prepare_cached(TIMES_HELD).and_then(|mut select| {
                select.query_row(params![stream, cutoff], |row| Ok((row.get::<_, Option<i64>>(0)?, row.get(1)?)))
            });
            let (oldest, newest) = held.map_err(failed)?;
            Ok(oldest.zip(newest))
        })
    }
}

/// The events `largest` keeps while it walks, the least of them on top.
struct Largest {
    kept: BinaryHeap<Reverse<Ranked>>,
    limit: usize,
    held: Reservation,
    /// What each event kept weighs, together.
    bytes: u64,
}

impl Largest {
    /// Keeps an event among the largest, letting the least go past the limit.
    fn offer(&mut self, ranked: Ranked) -> Result<()> {
        if self.kept.len() == self.limit && self.kept.peek().is_some_and(|Reverse(least)| ranked <= *least) {
            return Ok(());
        }
        let heavy = weight(&ranked.event);
        self.held.grow(heavy, "records: largest")?;
        self.bytes += heavy;
        self.kept.push(Reverse(ranked));
        if self.kept.len() > self.limit
            && let Some(Reverse(least)) = self.kept.pop()
        {
            self.bytes -= weight(&least.event);
            self.held.shrink(self.bytes);
        }
        Ok(())
    }
}

/// What an event kept in memory weighs, about: its text and what holds it.
pub(super) fn weight(event: &Event) -> u64 {
    let fields = |fields: &Fields| fields.iter().map(|(key, json)| key.len() + json.len()).sum::<usize>();
    let text = event.message.as_ref().map_or(0, String::len) + event.name.len() + event.stream.len();
    (EVENT_HELD as usize + text + fields(&event.fields) + fields(&event.context)) as u64
}

/// An event by its number, and of one number the earlier in the read the
/// greater, so that it is kept and comes first.
struct Ranked {
    number: Number,
    place: usize,
    event: Event,
}

impl Ord for Ranked {
    fn cmp(&self, other: &Ranked) -> Ordering {
        compare(self.number, other.number).then_with(|| other.place.cmp(&self.place))
    }
}

impl PartialOrd for Ranked {
    fn partial_cmp(&self, other: &Ranked) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Ranked {
    fn eq(&self, other: &Ranked) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Ranked {}

/// Two numbers in their order, an integer against a float exactly: no
/// integer is rounded to a float to be compared, past 2⁵³ included.
fn compare(a: Number, b: Number) -> Ordering {
    match (a, b) {
        (Number::Integer(a), Number::Integer(b)) => a.cmp(&b),
        (Number::Float(a), Number::Float(b)) => a.total_cmp(&b),
        (Number::Integer(a), Number::Float(b)) => integer_against(a, b),
        (Number::Float(a), Number::Integer(b)) => integer_against(b, a).reverse(),
    }
}

/// An integer against a float, by the float's whole part and then its
/// fraction.
fn integer_against(integer: i128, float: f64) -> Ordering {
    // 2¹²⁷, which no i128 reaches and every float at or past it passes
    const PAST: f64 = 1.701_411_834_604_692_3e38;
    if float.is_nan() || float >= PAST {
        return Ordering::Less;
    }
    if float < -PAST {
        return Ordering::Greater;
    }
    let whole = float.trunc();
    match integer.cmp(&(whole as i128)) {
        Ordering::Equal if float > whole => Ordering::Less,
        Ordering::Equal if float < whole => Ordering::Greater,
        order => order,
    }
}

/// What the different values a count holds weigh, and the most they may.
struct Held {
    bytes: usize,
    most: usize,
}

impl Default for Held {
    fn default() -> Held {
        Held { bytes: 0, most: MOST_HELD }
    }
}

impl Held {
    /// Counts a value's JSON in when it is a new one: past the most a count
    /// may hold, `limit`.
    fn add(&mut self, json: &str, new: bool) -> Result<()> {
        self.bytes += if new { json.len() + HELD_EACH } else { 0 };
        if self.bytes > self.most {
            let refused = format!("past the {} bytes of different values one count holds", self.most);
            return Err(COUNT_BYTES.at(self.most as u64).refuse(self.bytes as u64, refused));
        }
        Ok(())
    }
}

/// The value of a key an event holds: its stream's name, its name or its
/// level's, its message, or a field's, else its context's. An event without
/// a message gives a field's or a context's `message`, as a program that
/// kept its message in a field read it before.
pub(super) fn value_of(event: &Event, key: &str) -> Option<Value> {
    let held = |key: &str| {
        event.fields.json(key).or_else(|| event.context.json(key)).and_then(|json| serde_json::from_str(json).ok())
    };
    match key {
        "stream" => Some(Value::String(event.stream.clone())),
        "name" => Some(Value::String(event.name.clone())),
        "level" => event.level.map(|level| Value::String(level.name().to_owned())),
        "message" => event.message.clone().map(Value::String).or_else(|| held(key)),
        key => held(key),
    }
}

/// The keys among `keys` that a block's columns hold: those that are not an
/// event's own name, level or stream.
fn columns_of(keys: &[&str]) -> Vec<String> {
    keys.iter().filter(|key| !OWN.contains(key)).map(|key| (*key).to_owned()).collect()
}

/// The number a value is, an integer while it is one.
pub(super) fn number(value: &Value) -> Option<Number> {
    let Value::Number(number) = value else { return None };
    match (number.as_i64(), number.as_u64()) {
        (Some(integer), _) => Some(Number::Integer(i128::from(integer))),
        (_, Some(integer)) => Some(Number::Integer(i128::from(integer))),
        _ => number.as_f64().map(Number::Float),
    }
}

/// The rows of an aggregate as they fill.
struct Rows<'a> {
    asked: &'a Aggregate,
    /// By the start of a row's span, then by its keys' values as JSON.
    rows: HashMap<i64, HashMap<String, Filling>>,
    /// How many rows there are.
    count: usize,
    held: Held,
    /// The JSON of its keys' values of the event being counted, written
    /// here so that an event of a row there is makes no string.
    key: String,
}

/// A row being filled.
struct Filling {
    by: Vec<Value>,
    count: u64,
    stats: Vec<Summing>,
    distinct: Vec<HashSet<String>>,
}

impl Filling {
    /// A row of no event yet, of the values `by` of its keys.
    fn empty(asked: &Aggregate, by: Vec<Value>) -> Filling {
        Filling {
            by,
            count: 0,
            stats: asked.stats.iter().map(|_| Summing::default()).collect(),
            distinct: asked.distinct.iter().map(|_| HashSet::new()).collect(),
        }
    }
}

/// A field's numbers in a row, summed as they come.
#[derive(Default)]
struct Summing {
    samples: u64,
    integers: i128,
    floats: f64,
    float: bool,
    least: Option<Number>,
    most: Option<Number>,
}

impl Rows<'_> {
    /// Counts `events` more in the row of a span, of an aggregate that only
    /// counts.
    fn add_events(&mut self, at: i64, events: u64) -> Result<()> {
        self.key.clear();
        self.key.push_str("[]");
        self.row(at, &|_| None)?.count += events;
        Ok(())
    }

    /// The row of a span and of the keys' values written in `self.key`, made
    /// of `entry_of`'s values when there is none yet.
    fn row<'e>(&mut self, at: i64, entry_of: &dyn Fn(&str) -> Option<&'e Entry>) -> Result<&mut Filling> {
        let asked = self.asked;
        let span = self.rows.entry(at).or_default();
        if !span.contains_key(self.key.as_str()) {
            if self.count == MOST_ROWS {
                return Err(past_rows());
            }
            self.count += 1;
            let value = |key: &String| entry_of(key).map_or(Value::Null, |entry| entry.value.clone());
            span.insert(self.key.clone(), Filling::empty(asked, asked.by.iter().map(value).collect()));
        }
        span.get_mut(self.key.as_str()).ok_or_else(|| Error::internal("records: an aggregate's row is gone"))
    }

    /// Counts an event in the row of its span and of its values of `by`,
    /// `entry_of` giving its value of a key.
    fn add<'e>(&mut self, at: i64, entry_of: &dyn Fn(&str) -> Option<&'e Entry>) -> Result<()> {
        let asked = self.asked;
        self.key.clear();
        self.key.push('[');
        for (place, key) in asked.by.iter().enumerate() {
            if place > 0 {
                self.key.push(',');
            }
            self.key.push_str(entry_of(key).map_or("null", |entry| entry.json.as_str()));
        }
        self.key.push(']');
        let mut held = std::mem::take(&mut self.held);
        let counted = self.row(at, entry_of).and_then(|row| {
            row.count += 1;
            for (summing, key) in row.stats.iter_mut().zip(&asked.stats) {
                if let Some(number) = entry_of(key).and_then(|entry| entry.number) {
                    summing.add(number).map_err(|error| error.within(key.as_str()))?;
                }
            }
            for (values, key) in row.distinct.iter_mut().zip(&asked.distinct) {
                if let Some(entry) = entry_of(key).filter(|entry| !values.contains(entry.json.as_str())) {
                    held.add(&entry.json, true).map_err(|error| error.within(key.as_str()))?;
                    values.insert(entry.json.clone());
                }
            }
            Ok(())
        });
        self.held = held;
        counted
    }

    /// Gives every span that begins at one of `starts` a row of each value
    /// of `by` the rows hold, an empty one where none is: with no `by`, the
    /// one value of none.
    fn fill(&mut self, starts: &[i64]) -> Result<()> {
        let rows = self.rows.values().flat_map(|span| span.iter());
        let mut values: HashMap<String, Vec<Value>> =
            rows.map(|(json, filling)| (json.clone(), filling.by.clone())).collect();
        if self.asked.by.is_empty() {
            values.entry(Value::Array(Vec::new()).to_string()).or_default();
        }
        for (json, by) in values {
            for at in starts {
                let span = self.rows.entry(*at).or_default();
                if !span.contains_key(&json) {
                    if self.count == MOST_ROWS {
                        return Err(past_rows());
                    }
                    self.count += 1;
                    span.insert(json.clone(), Filling::empty(self.asked, by.clone()));
                }
            }
        }
        Ok(())
    }

    fn finish(self, spans: &Spans) -> Vec<Row> {
        let asked = self.asked;
        let spans_rows = self.rows.into_iter();
        let mut rows: Vec<((i64, String), Filling)> = spans_rows
            .flat_map(|(at, span)| span.into_iter().map(move |(json, filling)| ((at, json), filling)))
            .collect();
        rows.sort_by(|(a, _), (b, _)| a.cmp(b));
        let row = |((at, _), filling): ((i64, String), Filling)| Row {
            at: crate::clock::from_unix_nanos(at),
            date: spans.date(at),
            count: filling.count,
            by: asked.by.iter().cloned().zip(filling.by).collect(),
            stats: asked
                .stats
                .iter()
                .cloned()
                .zip(filling.stats)
                .filter_map(|(key, summing)| Some((key, summing.stats()?)))
                .collect(),
            distinct: asked
                .distinct
                .iter()
                .cloned()
                .zip(filling.distinct.iter().map(|values| values.len() as u64))
                .collect(),
        };
        rows.into_iter().map(row).collect()
    }
}

impl Summing {
    /// Adds a number; a sum of integers past what 128 bits hold is `limit`,
    /// never one less exact.
    fn add(&mut self, number: Number) -> Result<()> {
        self.samples += 1;
        match number {
            Number::Integer(integer) => {
                let sum = self.integers.checked_add(integer);
                // its bound in bits, since 2¹²⁷ is no number a fact holds: two such sums add up to 129 at most
                let past = || SUM_RANGE.refuse(SUM_RANGE.bound + 1, "a sum of integers past what 128 bits hold");
                self.integers = sum.ok_or_else(past)?;
            }
            Number::Float(float) => (self.floats, self.float) = (self.floats + float, true),
        }
        let less = |a: Number, b: Number| compare(a, b) == Ordering::Less;
        if self.least.is_none_or(|least| less(number, least)) {
            self.least = Some(number);
        }
        if self.most.is_none_or(|most| less(most, number)) {
            self.most = Some(number);
        }
        Ok(())
    }

    /// What the numbers add up to; none when there were none.
    fn stats(self) -> Option<Stats> {
        let (min, max) = (self.least?, self.most?);
        let sum =
            if self.float { Number::Float(self.integers as f64 + self.floats) } else { Number::Integer(self.integers) };
        Some(Stats { samples: self.samples, sum, min, max, avg: sum.as_f64() / self.samples as f64 })
    }
}

#[cfg(test)]
#[path = "count_tests.rs"]
mod tests;
