//! A read's rows as a walk passes them, and the counts they answer: a block
//! or a head row says how many events it holds and what times they span, so
//! a count of a range takes a row's own count where the range holds the row
//! whole, and reads the times alone of a row the range cuts.
//!
//! ```text
//! the range          ├──────────────────────────────┤
//! blocks        [  1  ][  2  ][  3  ][  4  ][  5  ]   head rows [6][7]
//! their count           2, 3 and 4, and 6: from their rows, no byte read
//! their times    1 and 5, and 7: read, and those in the range counted
//! ```
//!
//! An aggregate that only counts, a row a span of time, takes a row's count
//! the same way where one span holds the row whole.
//!
//! A count narrowed by a name or a level, a `top` and an aggregate by keys
//! read every row their range reaches, and of a block the columns they ask:
//! each different value of a key is read once a block, and an event is its
//! place among them, so none is built ([`Each`]).
//!
//! Packing and merging write rows anew, an event in a row of another id and
//! another first time, so no walk goes on after a row in a later snapshot: it
//! would meet an event twice, or never. A walk past its room is cut by time
//! instead, and each window of time is read whole in a snapshot of its own
//! ([`in_windows`]): an event's time never moves.
//!
//! A row's count is its events' only while the range holds it whole, its
//! stream still keeps its first event, no delete left a hole in its segment,
//! which a block's count goes on counting, and no read met it damaged: a
//! count over a row that no longer reads must fail as a list over it does
//! (REC-06). Any other row is read.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use super::block;
use super::count::{Number, number};
use super::engine::Records;
use super::event::{Kept, Level};
use super::head::{self, Codec};
use super::read::{Asked, List};
use super::repair::Part;
use super::segment::Schema;
use crate::limits::SNAPSHOT_MILLIS;
use crate::sqlite::{File, sql_error};
use crate::walk::fold::{Counted, Fold, Keeps, Room, Source, Stretch, Weighs, run_in_one, share};
use crate::{Error, Result};

/// The rows of a range of the streams read, after a place in their order: a
/// row's place is where its first event lies and its id, which their index
/// seeks by.
macro_rules! rows_after {
    ($table:literal, $segment:literal) => {
        concat!(
            "select id, stream, first_at, last_at, count, ",
            $segment,
            ", size from ",
            $table,
            " where last_at >= ?1 and first_at <= ?2 and (?3 is null or stream in (select value from json_each(?3)))
               and (first_at, id) > (?4, ?5) and (?6 = 0 or levels & ?6 != 0) order by first_at, id"
        )
    };
}

const BLOCKS_AFTER: &str = rows_after!("blocks", "segment");
const HEADS_AFTER: &str = rows_after!("heads", "0");
const BLOCK_BODY: &str = "select body from blocks where id = ?1";
const HEAD_BODY: &str = "select body from heads where id = ?1";
const SEGMENT_BODY: &str = "select body from segments where id = ?1";
/// Whether a segment holds an event of one of the names of a JSON list.
const NAMED: &str = "select exists (select 1 from segment_keys
    where segment = ?1 and kind = 0 and key in (select value from json_each(?2)))";
/// Whether a delete left a hole in a segment or in one merged into it.
const HOLED: &str = "select exists (select 1 from segments where (id = ?1 or holder = ?1) and erased > 0)";

/// What one snapshot of a count copies before the next: the rows a range
/// cuts are few, each a block's or a head row's bytes.
const ROOM: Room = Room { bytes: 4 << 20, time: std::time::Duration::from_millis(SNAPSHOT_MILLIS.bound), beside: 0 };

/// The rows a read's range reaches, the blocks and then the head rows: for a
/// fold whose answer no order of them changes.
#[derive(Clone, Copy)]
pub(super) struct Rows<'r> {
    pub(super) records: &'r Records,
    pub(super) asked: &'r Asked,
    /// Whether a block's bytes come with its segment's row, which says how
    /// its columns beyond its times are read.
    pub(super) with_segments: bool,
    /// The names a read asks for, none for any: a block of a segment that
    /// holds none of them is passed over.
    pub(super) names: &'r [String],
}

/// What a row says of the events it holds.
pub(super) struct RowKept {
    pub(super) stream: i64,
    pub(super) first_at: i64,
    pub(super) last_at: i64,
    /// Its events, when [`RowKept::exact`]; a block's slots otherwise, the
    /// holes a delete left among them.
    pub(super) count: u64,
    /// Whether `count` is the events the row holds, and the row reads.
    pub(super) exact: bool,
    /// The bytes of its body.
    size: usize,
}

/// A row's bytes.
pub(super) struct RowPiece {
    pub(super) head: bool,
    pub(super) id: i64,
    /// A block's segment, which names it when it no longer reads.
    pub(super) segment: i64,
    pub(super) stream: i64,
    pub(super) body: Vec<u8>,
    /// Its segment's row, when the walk reads them.
    pub(super) segment_row: Option<Arc<Vec<u8>>>,
}

impl Weighs for RowPiece {
    fn bytes(&self) -> usize {
        self.body.len()
    }
}

impl Rows<'_> {
    /// Gives `each` the rows of one table after `(first_at, id)`.
    fn table(
        &self,
        snapshot: &Connection,
        head: bool,
        after: (i64, i64),
        each: &mut dyn FnMut(Stretch<'_, Self>) -> Result<bool>,
    ) -> Result<bool> {
        let failed = |error| sql_error("pick the rows of a count", error);
        let (first, last, only) = self.asked.range();
        let mut select = snapshot.prepare_cached(if head { HEADS_AFTER } else { BLOCKS_AFTER }).map_err(failed)?;
        let levels = self.asked.levels();
        let mut rows = select.query(params![first, last, only, after.0, after.1, levels]).map_err(failed)?;
        let mut holed: HashMap<i64, bool> = HashMap::new();
        let mut segments: HashMap<i64, Arc<Vec<u8>>> = HashMap::new();
        let mut named: HashMap<i64, bool> = HashMap::new();
        let names = serde_json::to_string(self.names).map_err(|error| Error::internal(error.to_string()))?;
        while let Some(row) = rows.next().map_err(failed)? {
            let (id, stream): (i64, i64) = (row.get(0).map_err(failed)?, row.get(1).map_err(failed)?);
            let (first_at, last_at): (i64, i64) = (row.get(2).map_err(failed)?, row.get(3).map_err(failed)?);
            let (count, segment): (i64, i64) = (row.get(4).map_err(failed)?, row.get(5).map_err(failed)?);
            if !head && !self.names.is_empty() && !self.named(snapshot, segment, &names, &mut named)? {
                continue;
            }
            let exact = if head {
                !self.records.is_damaged(Part::HeadRow, id)
            } else {
                !self.records.is_damaged(Part::Segment, segment) && !self.holed(snapshot, segment, &mut holed)?
            };
            let size: i64 = row.get(6).map_err(failed)?;
            let (count, size) = (count.max(0) as u64, size.max(0) as usize);
            let kept = RowKept { stream, first_at, last_at, count, exact, size };
            let mut read = |_: RowKept| -> Result<RowPiece> {
                let body: Option<Vec<u8>> = snapshot
                    .prepare_cached(if head { HEAD_BODY } else { BLOCK_BODY })
                    .and_then(|mut select| select.query_row([id], |row| row.get(0)).optional())
                    .map_err(|error| sql_error("read a row of a count", error))?;
                let body = body.ok_or_else(|| Error::corrupt("a row its index names is gone"))?;
                let segment_row = match self.with_segments && !head {
                    true => Some(self.segment_row(snapshot, segment, &mut segments)?),
                    false => None,
                };
                Ok(RowPiece { head, id, segment, stream, body, segment_row })
            };
            if !each(Stretch { place: (head, first_at, id), kept, read: &mut read })? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Where a window of these rows ends, so that what it reads fits the
    /// room: the first time of the first row past it, a time after `start`;
    /// none when they all fit. A row that begins before the window reaches
    /// into it wherever it ends, so it never ends one.
    fn edge(&self, start: i64, reads: &dyn Fn(&Asked, &RowKept) -> bool) -> Result<Option<i64>> {
        let most = ROOM.bytes.min(share(&self.records.memory));
        let mut edge: Option<i64> = None;
        self.records.file.read(|snapshot| {
            for head in [false, true] {
                let mut bytes = 0;
                self.table(snapshot, head, (i64::MIN, i64::MIN), &mut |row| {
                    let row = row.kept;
                    if bytes >= most && row.first_at > start {
                        edge = Some(edge.map_or(row.first_at, |edge| edge.min(row.first_at)));
                        return Ok(false);
                    }
                    bytes += if reads(self.asked, &row) { row.size } else { 0 };
                    Ok(true)
                })?;
            }
            Ok(())
        })?;
        Ok(edge)
    }

    /// A segment's row, read once a scan of a table.
    fn segment_row(
        &self,
        snapshot: &Connection,
        segment: i64,
        known: &mut HashMap<i64, Arc<Vec<u8>>>,
    ) -> Result<Arc<Vec<u8>>> {
        if let Some(row) = known.get(&segment) {
            return Ok(Arc::clone(row));
        }
        let row: Option<Vec<u8>> = snapshot
            .prepare_cached(SEGMENT_BODY)
            .and_then(|mut select| select.query_row([segment], |row| row.get(0)).optional())
            .map_err(|error| sql_error("read a block's segment", error))?;
        let row =
            Arc::new(row.ok_or_else(|| Error::internal(format!("records: segment {segment} of a block is gone")))?);
        known.insert(segment, Arc::clone(&row));
        Ok(row)
    }

    /// Whether a segment holds an event of one of `names`, a JSON list.
    fn named(&self, snapshot: &Connection, segment: i64, names: &str, known: &mut HashMap<i64, bool>) -> Result<bool> {
        if let Some(named) = known.get(&segment) {
            return Ok(*named);
        }
        let named: bool = snapshot
            .prepare_cached(NAMED)
            .and_then(|mut select| select.query_row(params![segment, names], |row| row.get(0)))
            .map_err(|error| sql_error("read a segment's names", error))?;
        known.insert(segment, named);
        Ok(named)
    }

    fn holed(&self, snapshot: &Connection, segment: i64, known: &mut HashMap<i64, bool>) -> Result<bool> {
        if let Some(holed) = known.get(&segment) {
            return Ok(*holed);
        }
        let holed: bool = snapshot
            .prepare_cached(HOLED)
            .and_then(|mut select| select.query_row([segment], |row| row.get(0)))
            .map_err(|error| sql_error("read a segment's holes", error))?;
        known.insert(segment, holed);
        Ok(holed)
    }
}

impl Source for Rows<'_> {
    /// Whether it is a head row, which come after every block; where its
    /// first event lies; its id.
    type Place = (bool, i64, i64);
    type Kept = RowKept;
    type Piece = RowPiece;

    fn file(&self) -> &File {
        &self.records.file
    }

    fn scan(
        &self,
        snapshot: &Connection,
        from: Option<&Self::Place>,
        each: &mut dyn FnMut(Stretch<'_, Self>) -> Result<bool>,
    ) -> Result<()> {
        let start = (i64::MIN, i64::MIN);
        let (blocks, heads) = match from {
            None => (Some(start), start),
            Some((false, first_at, id)) => (Some((*first_at, *id)), start),
            Some((true, first_at, id)) => (None, (*first_at, *id)),
        };
        if let Some(after) = blocks
            && !self.table(snapshot, false, after, each)?
        {
            return Ok(());
        }
        self.table(snapshot, true, heads, each).map(drop)
    }
}

/// Runs `each` over the rows of a read, whole in one snapshot when they fit
/// the room, else a window of the read's range after another, each in a
/// snapshot of its own. `each` runs a fold over the rows it is given in one
/// snapshot of a room, and takes nothing of rows that do not fit it. `reads`
/// says whether that fold reads a row's bytes.
fn in_windows(
    rows: Rows<'_>,
    reads: &dyn Fn(&Asked, &RowKept) -> bool,
    each: &mut dyn FnMut(Rows<'_>, Room) -> Result<Option<Counted>>,
) -> Result<Counted> {
    if let Some(counted) = each(rows, ROOM)? {
        return Ok(counted);
    }
    let mut counted = Counted::default();
    let (mut start, last, _) = rows.asked.range();
    loop {
        let rest = rows.asked.narrowed((start, last));
        let edge = Rows { asked: &rest, ..rows }.edge(start, reads)?;
        let window = rest.narrowed((start, edge.map_or(last, |edge| edge - 1)));
        let read = each(Rows { asked: &window, ..rows }, Room::WHOLE)?;
        counted += read.ok_or_else(|| Error::internal("records: a window read whole did not fit"))?;
        match edge {
            Some(edge) => start = edge,
            None => return Ok(counted),
        }
    }
}

/// Whether a row's own count says how many of its events a read finds: the
/// read holds the row whole, or reads nothing of its stream.
fn counts_alone(asked: &Asked, row: &RowKept) -> bool {
    let whole = |(from, to)| row.exact && row.first_at >= from && row.last_at <= to;
    asked.kept_range(row.stream).is_none_or(whole)
}

/// How many events of a range its rows hold.
struct Count<'a> {
    records: &'a Records,
    asked: &'a Asked,
    events: u64,
}

impl Fold<Rows<'_>> for Count<'_> {
    type State = u64;
    type Answer = u64;

    fn kept(&self, kept: &RowKept) -> Option<u64> {
        self.asked.kept_range(kept.stream).map_or(Some(0), |_| counts_alone(self.asked, kept).then_some(kept.count))
    }

    fn fold(&self, piece: RowPiece) -> Result<u64> {
        Ok(times_in(self.records, self.asked, &piece)?.len() as u64)
    }

    fn join(&mut self, events: u64, _: &mut Keeps<'_>) -> Result<()> {
        self.events += events;
        Ok(())
    }

    fn finish(self) -> Result<u64> {
        Ok(self.events)
    }
}

/// The times of a row's events that its stream's range holds: a block's from
/// its times alone, a head row's from its events. A row that no longer reads
/// is named as a drop names it, and kept for one.
fn times_in(records: &Records, asked: &Asked, piece: &RowPiece) -> Result<Vec<i64>> {
    let Some((from, to)) = asked.kept_range(piece.stream) else { return Ok(Vec::new()) };
    let times = if piece.head {
        head::parse(&piece.body, &mut Codec::default()).map(|events| events.iter().map(|event| event.at).collect())
    } else {
        block::times(&piece.body).map_err(|error| error.within(format!("block {}", piece.id)))
    };
    let part = if piece.head { (Part::HeadRow, piece.id) } else { (Part::Segment, piece.segment) };
    let mut times: Vec<i64> = times.map_err(|error| records.met(part, asked.name_of(piece.stream), error))?;
    times.retain(|at| (from..=to).contains(at));
    Ok(times)
}

/// How many events of a range each span of time holds, given to `into` a
/// span and a count at a time; a span may be given more than once.
struct InSpans<'a> {
    records: &'a Records,
    asked: &'a Asked,
    /// The span that holds a time: where it begins, and where the next does.
    span_of: &'a dyn Fn(i64) -> (i64, i64),
    into: &'a mut dyn FnMut(i64, u64) -> Result<()>,
}

impl Fold<Rows<'_>> for InSpans<'_> {
    /// Spans by where they begin, and the events of each.
    type State = Vec<(i64, u64)>;
    type Answer = ();

    fn kept(&self, kept: &RowKept) -> Option<Vec<(i64, u64)>> {
        self.asked.kept_range(kept.stream).map_or(Some(Vec::new()), |_| {
            let (begins, ends) = (self.span_of)(kept.first_at);
            (counts_alone(self.asked, kept) && kept.last_at < ends).then(|| vec![(begins, kept.count)])
        })
    }

    fn fold(&self, piece: RowPiece) -> Result<Vec<(i64, u64)>> {
        let mut spans: Vec<(i64, u64)> = Vec::new();
        // a block's times only grow, so nearly every event is in the span of the one before it
        let mut span = (0, i64::MIN);
        for at in times_in(self.records, self.asked, &piece)? {
            if at < span.0 || at >= span.1 {
                span = (self.span_of)(at);
                spans.push((span.0, 0));
            }
            if let Some((_, events)) = spans.last_mut() {
                *events += 1;
            }
        }
        Ok(spans)
    }

    fn join(&mut self, spans: Vec<(i64, u64)>, _: &mut Keeps<'_>) -> Result<()> {
        spans.into_iter().filter(|(_, events)| *events > 0).try_for_each(|(begins, events)| (self.into)(begins, events))
    }

    fn finish(self) -> Result<()> {
        Ok(())
    }
}

/// A value as a count takes it: read once from the JSON it was written as,
/// with what every use of it needs.
pub(super) struct Entry {
    pub(super) value: Value,
    /// The value's JSON as an aggregate's key and a `distinct` hold it.
    pub(super) json: String,
    pub(super) number: Option<Number>,
}

impl Entry {
    pub(super) fn of(value: Value) -> Entry {
        Entry { json: value.to_string(), number: number(&value), value }
    }

    /// The value written as `json`, none of what is no JSON.
    fn read(json: &str) -> Option<Entry> {
        serde_json::from_str(json).ok().map(Entry::of)
    }
}

/// One event as a count sees it: its time, and its value of a key, a
/// field's or its context's, or its own stream, name, level or message.
pub(super) struct Seen<'e> {
    pub(super) at: i64,
    pub(super) entry: &'e dyn Fn(&str) -> Option<&'e Entry>,
}

/// Every event of a read whose conditions a block's columns decide, shown
/// to `each` with its values of `keys`: a block's from its columns with no
/// event built, a waiting row's from its events. In no order.
struct Each<'a> {
    list: &'a List,
    asked: &'a Asked,
    /// The keys of fields and contexts whose values `each` reads.
    keys: &'a [String],
    message: bool,
    /// The segments' rows read so far, each parsed once.
    schemas: RefCell<HashMap<i64, Rc<Schema>>>,
    codec: RefCell<Codec>,
    each: &'a mut dyn FnMut(&Seen<'_>) -> Result<()>,
}

/// A row's events as [`Each`] decoded them: their values read once each
/// different one, and each event's place among them.
struct Decoded {
    times: Vec<i64>,
    stream: Entry,
    /// The names and the levels the events have, and each event's among them.
    names: (Vec<Entry>, Vec<usize>),
    levels: (Vec<Entry>, Vec<Option<usize>>),
    /// Each event's message, of those that have one, when asked.
    messages: Vec<Option<Entry>>,
    /// For each key asked, the different values the events hold, and each
    /// event's among them.
    values: Vec<(Vec<Entry>, Vec<Option<usize>>)>,
}

/// The different values among `raw`, each read once, and each one's place
/// among them: none of an event without the key, or whose value is no JSON.
fn read_once<'r>(raw: impl Iterator<Item = Option<&'r str>>) -> (Vec<Entry>, Vec<Option<usize>>) {
    let (mut entries, mut seen): (Vec<Entry>, HashMap<&str, Option<usize>>) = (Vec::new(), HashMap::new());
    let places = raw.map(|raw| {
        let raw = raw?;
        *seen.entry(raw).or_insert_with(|| {
            let entry = Entry::read(raw)?;
            entries.push(entry);
            Some(entries.len() - 1)
        })
    });
    let places: Vec<Option<usize>> = places.collect();
    (entries, places)
}

/// What `texts` are as values, each different one once.
fn texts_once<'r>(texts: impl Iterator<Item = Option<&'r str>>) -> (Vec<Entry>, Vec<Option<usize>>) {
    let (mut entries, mut seen): (Vec<Entry>, HashMap<&str, usize>) = (Vec::new(), HashMap::new());
    let places = texts.map(|text| {
        let text = text?;
        Some(*seen.entry(text).or_insert_with(|| {
            entries.push(Entry::of(Value::String(text.to_owned())));
            entries.len() - 1
        }))
    });
    let places: Vec<Option<usize>> = places.collect();
    (entries, places)
}

impl Decoded {
    /// The value of `key` the event at `place` has.
    fn entry(&self, keys: &[String], place: usize, key: &str) -> Option<&Entry> {
        let held = |key: &str| {
            let (entries, places) = &self.values[keys.iter().position(|asked| asked == key)?];
            Some(&entries[places[place]?])
        };
        match key {
            "stream" => Some(&self.stream),
            "name" => Some(&self.names.0[self.names.1[place]]),
            "level" => Some(&self.levels.0[self.levels.1[place]?]),
            "message" => self.messages.get(place).and_then(Option::as_ref).or_else(|| held(key)),
            key => held(key),
        }
    }
}

impl Each<'_> {
    fn schema(&self, piece: &RowPiece) -> Result<Rc<Schema>> {
        if let Some(schema) = self.schemas.borrow().get(&piece.segment) {
            return Ok(Rc::clone(schema));
        }
        let row =
            piece.segment_row.as_ref().ok_or_else(|| Error::internal("records: a block read without its segment"))?;
        let schema = Rc::new(Schema::parse(row, &mut self.codec.borrow_mut())?);
        self.schemas.borrow_mut().insert(piece.segment, Rc::clone(&schema));
        Ok(schema)
    }

    fn decoded(&self, piece: &RowPiece, range: (i64, i64)) -> Result<Decoded> {
        let stream = Entry::of(Value::String(self.asked.name_of(piece.stream).to_owned()));
        let level = |level: Option<Level>| level.map(Level::name);
        if piece.head {
            let mut events = head::parse(&piece.body, &mut self.codec.borrow_mut())?;
            events.retain(|event| (range.0..=range.1).contains(&event.at) && self.list.keeps(event));
            return Ok(self.waiting(stream, &events));
        }
        let schema = self.schema(piece)?;
        let wanted = self.list.wanted(range);
        let asks = (self.keys, self.message);
        let columned = block::columned(&schema, &piece.body, &mut self.codec.borrow_mut(), &wanted, asks)
            .map_err(|error| error.within(format!("block {}", piece.id)))?;
        let values = columned.values.iter().map(|raw| read_once(raw.iter().map(Option::as_deref))).collect();
        let named = columned.names.iter().map(|id| Some(schema.names[*id].as_str()));
        let messages = columned.messages.into_iter().map(|said| said.map(|said| Entry::of(Value::String(said))));
        Ok(Decoded {
            stream,
            names: unplaced(texts_once(named)),
            levels: texts_once(columned.levels.iter().map(|at| level(*at))),
            messages: messages.collect(),
            values,
            times: columned.times,
        })
    }

    /// The events of a row that waits, as [`Decoded`] holds a block's.
    fn waiting(&self, stream: Entry, events: &[Kept]) -> Decoded {
        let held = |event: &'_ Kept, key: &str| -> Option<String> {
            event.fields.json(key).or_else(|| event.context.json(key)).map(str::to_owned)
        };
        let of_key = |key: &String| {
            let raw: Vec<Option<String>> = events.iter().map(|event| held(event, key)).collect();
            read_once(raw.iter().map(Option::as_deref))
        };
        let said = |event: &Kept| event.message.as_ref().map(|said| Entry::of(Value::String(said.clone())));
        Decoded {
            stream,
            names: unplaced(texts_once(events.iter().map(|event| Some(event.name.as_str())))),
            levels: texts_once(events.iter().map(|event| event.level.map(Level::name))),
            messages: if self.message { events.iter().map(said).collect() } else { Vec::new() },
            values: self.keys.iter().map(of_key).collect(),
            times: events.iter().map(|event| event.at).collect(),
        }
    }
}

/// Places every event has, which a name is.
fn unplaced((entries, places): (Vec<Entry>, Vec<Option<usize>>)) -> (Vec<Entry>, Vec<usize>) {
    (entries, places.into_iter().flatten().collect())
}

impl Fold<Rows<'_>> for Each<'_> {
    type State = Option<Decoded>;
    type Answer = ();

    fn kept(&self, _: &RowKept) -> Option<Option<Decoded>> {
        None
    }

    fn fold(&self, piece: RowPiece) -> Result<Option<Decoded>> {
        let Some(range) = self.asked.kept_range(piece.stream) else { return Ok(None) };
        let part = if piece.head { (Part::HeadRow, piece.id) } else { (Part::Segment, piece.segment) };
        let decoded = self.decoded(&piece, range);
        decoded.map(Some).map_err(|error| self.list.records().met(part, self.asked.name_of(piece.stream), error))
    }

    fn join(&mut self, decoded: Option<Decoded>, _: &mut Keeps<'_>) -> Result<()> {
        let Some(decoded) = decoded else { return Ok(()) };
        let keys = self.keys;
        decoded
            .times
            .iter()
            .enumerate()
            .try_for_each(|(place, at)| (self.each)(&Seen { at: *at, entry: &|key| decoded.entry(keys, place, key) }))
    }

    fn finish(self) -> Result<()> {
        Ok(())
    }
}

impl List {
    /// Shows `each` every event the read finds, with its values of `keys`,
    /// for a read that [narrows by columns](List::narrows_by_columns), in no
    /// order; and says what it read.
    pub(super) fn each_seen(&self, keys: &[String], each: &mut dyn FnMut(&Seen<'_>) -> Result<()>) -> Result<Counted> {
        let Some(asked) = self.asked()? else { return Ok(Counted::default()) };
        let records = self.records();
        let message = keys.iter().any(|key| key == "message");
        let rows = Rows { records, asked: &asked, with_segments: true, names: self.names_asked() };
        in_windows(rows, &|_, _| true, &mut |rows, room| {
            // a segment's row is kept for one snapshot: a merge writes another under its id
            let (schemas, codec) = (RefCell::new(HashMap::new()), RefCell::new(Codec::default()));
            let fold = Each { list: self, asked: rows.asked, keys, message, schemas, codec, each: &mut *each };
            let read = run_in_one(&rows, fold, room, &records.memory, "records: a count")?;
            Ok(read.map(|((), counted)| counted))
        })
    }

    /// Gives `into` how many events each span of time holds, of a read that
    /// asks a range alone, from its rows, and says what it read of them.
    pub(super) fn spans_by_rows(
        &self,
        span_of: &dyn Fn(i64) -> (i64, i64),
        into: &mut dyn FnMut(i64, u64) -> Result<()>,
    ) -> Result<Counted> {
        let Some(asked) = self.asked()? else { return Ok(Counted::default()) };
        let records = self.records();
        let rows = Rows { records, asked: &asked, with_segments: false, names: &[] };
        let reads = |asked: &Asked, row: &RowKept| !counts_alone(asked, row) || row.last_at >= span_of(row.first_at).1;
        in_windows(rows, &reads, &mut |rows, room| {
            let fold = InSpans { records, asked: rows.asked, span_of, into: &mut *into };
            let read = run_in_one(&rows, fold, room, &records.memory, "records: an aggregate")?;
            Ok(read.map(|((), counted)| counted))
        })
    }

    /// How many events a read that asks a range alone finds, from its rows,
    /// and what the count read of them.
    pub(super) fn count_by_rows(&self) -> Result<(u64, Counted)> {
        let Some(asked) = self.asked()? else { return Ok((0, Counted::default())) };
        let records = self.records();
        let rows = Rows { records, asked: &asked, with_segments: false, names: &[] };
        let mut events = 0;
        let counted = in_windows(rows, &|asked, row| !counts_alone(asked, row), &mut |rows, room| {
            let count = Count { records, asked: rows.asked, events: 0 };
            let read = run_in_one(&rows, count, room, &records.memory, "records: a count")?;
            Ok(read.map(|(found, counted)| {
                events += found;
                counted
            }))
        })?;
        Ok((events, counted))
    }
}

#[cfg(test)]
#[path = "rows_tests.rs"]
mod tests;
