//! The block row: up to 1024 of a segment's events in the order of their
//! times, a column a kind of value, each column on its own:
//!
//! ```text
//! version | count | columns | each column's length | the columns | crc-32
//!
//! times      every event's
//! arrivals   every event's, which orders those of one time as the store wrote them
//! names      every event's, as its segment numbers them; none of a segment of one name
//! shapes     every event's; none of a segment of one shape
//! contexts   of the events that have one, as their segment numbers them
//! levels     of the events that have one
//! messages   of the events that have one
//! traces     of the events that have one, sixteen bytes each
//! spans      of the events that have one, eight bytes each
//! whole      the fields of the events whose shape has no columns, as an object's JSON
//! ids        of the events that have one
//! holes      the slots of the block that hold no event, which a delete left
//! then a column a key: the values of the events whose shape has the key
//! ```
//!
//! A column is read with its segment's row and its own bytes, and with no
//! other column: what a read does not ask for is not expanded.
//!
//! An event's arrival is its head row's id and its place in that row (see
//! `head::arrival`). A packed segment's events of one time lie in arrival
//! order, and a merged one's may not where one member ends and the next
//! begins: a read orders them by it. Version 2, which v0.1.0 wrote, has no
//! arrivals: its events take one made of where they lie, before every
//! arrival a head row gives, so that they keep the order v0.1.0 read them in.
//!
//! ```text
//! version 3  times 5 5 5   arrivals 1025 1027 2048    as head rows 1 and 2 held them
//! version 2  times 5 5 5   block 9: 9 × 1024 + 0, + 1, + 2, less 2⁶²
//! ```
//!
//! Versions 2 and 3, which v0.1.1 and those before it wrote, have no ids.
//!
//! A block counts slots, not events: a segment's places and a poll's cursor
//! name events by where they lie among the slots, and a delete leaves the
//! slot of each event it takes out as a hole, so that every other event
//! keeps its place. Version 5 writes the holes; versions 2 to 4, which
//! v0.10.0 and those before it wrote, have none.
//!
//! ```text
//! slots   a b c d e      a delete of b and d
//! block   a c e          holes 1 3: a cursor at slot 3 still has e next
//! ```

use std::collections::BTreeSet;

use super::condition::{Among, Matching};
use super::event::{Fields, Kept, Level, SpanId, TraceId};
use super::head::{self, Codec, ROW_EVENTS, Row};
use super::ints::{put_ints, read_ints};
use super::segment::{HAS_CONTEXT, HAS_ID, HAS_LEVEL, HAS_MESSAGE, HAS_SPAN, HAS_TRACE, Schema, Shape, WHOLE_FIELDS};
use super::text::{Decoder, Keep, put_texts, read_texts, wants};
use super::values::{put_values, read_values, values_equal};
use crate::compress::checksum::crc32;
use crate::compress::varint::{Reader, put_count, put_int};
use crate::{Error, Result};

/// A block's first byte, which no head row has.
pub(super) const VERSION: u8 = 5;
/// v0.10.0's blocks, which have no holes and read forever.
pub(super) const VERSION_4: u8 = 4;
/// v0.1.1's blocks, which have no ids and read forever.
pub(super) const VERSION_3: u8 = 3;
/// v0.1.0's blocks, which have no arrivals either.
pub(super) const VERSION_2: u8 = 2;

const TIMES: usize = 0;
const ARRIVALS: usize = 1;
const NAMES: usize = 2;
const SHAPES: usize = 3;
const CONTEXTS: usize = 4;
const LEVELS: usize = 5;
const MESSAGES: usize = 6;
const TRACES: usize = 7;
const SPANS: usize = 8;
const WHOLE: usize = 9;
const IDS: usize = 10;
const HOLES: usize = 11;
/// The columns every block has before its keys'.
const FIXED: usize = 12;

/// The text a block's columns may expand to, all together.
const BLOCK_TEXT: usize = 4 << 20;
/// The holes a block holds at most: a segment's slots.
const MOST_HOLES: usize = super::pack::SEGMENT_EVENTS;

/// A slot of a block: an event with its arrival, or the hole a delete left.
pub(super) type Slot = Option<(i64, Kept)>;

/// The block of `events`, which are in the order of their times, each with
/// its arrival in `arrivals`, and of `holes`, the places among its slots
/// that hold none, in their order; `ids` say which of the segment's names,
/// shapes and contexts each event has.
pub(super) fn encode(
    schema: &Schema,
    (events, arrivals, holes): (&[Kept], &[i64], &[usize]),
    ids: [&[i64]; 3],
    codec: &mut Codec,
) -> Result<Row> {
    let [names, shapes, contexts] = ids;
    let mut columns = vec![Vec::new(); FIXED + schema.columns];
    put_ints(&mut columns[TIMES], &events.iter().map(|event| event.at).collect::<Vec<_>>());
    put_arrivals(&mut columns[ARRIVALS], arrivals);
    if schema.names.len() > 1 {
        put_ints(&mut columns[NAMES], names);
    }
    if schema.shapes.len() > 1 {
        put_ints(&mut columns[SHAPES], shapes);
    }
    let shape_of = |place: usize| &schema.shapes[shapes[place] as usize];
    let with = |part: u8| (0..events.len()).filter(move |place| shape_of(*place).has(part));
    put_ints(&mut columns[CONTEXTS], &with(HAS_CONTEXT).map(|place| contexts[place]).collect::<Vec<_>>());
    let levels = events.iter().filter_map(|event| event.level).map(|level| i64::from(level.number()));
    put_ints(&mut columns[LEVELS], &levels.collect::<Vec<_>>());
    let said = events.iter().filter_map(|event| Some((event.message.as_deref()?, event.at)));
    let (messages, said_at): (Vec<&str>, Vec<i64>) = said.unzip();
    put_values(&mut columns[MESSAGES], &messages, &said_at, codec)?;
    events.iter().filter_map(|event| event.trace_id).for_each(|trace| columns[TRACES].extend_from_slice(&trace.0));
    events.iter().filter_map(|event| event.span_id).for_each(|span| columns[SPANS].extend_from_slice(&span.0));
    let whole: Vec<String> = with(WHOLE_FIELDS).map(|place| events[place].fields.object()).collect();
    put_texts(&mut columns[WHOLE], &whole.iter().map(String::as_str).collect::<Vec<_>>(), codec)?;
    let ids: Vec<&str> = events.iter().filter_map(|event| event.id.as_deref()).collect();
    put_texts(&mut columns[IDS], &ids, codec)?;
    put_holes(&mut columns[HOLES], holes);

    let mut values: Vec<(Vec<&str>, Vec<i64>)> = vec![Default::default(); schema.columns];
    for (place, event) in events.iter().enumerate() {
        for (column, (_, json)) in shape_of(place).columns.iter().zip(event.fields.iter()) {
            values[*column].0.push(json);
            values[*column].1.push(event.at);
        }
    }
    for (column, (values, times)) in values.iter().enumerate() {
        put_values(&mut columns[FIXED + column], values, times, codec)?;
    }

    let body = framed(VERSION, events.len(), &columns);
    let (first, last) = (events.first().map_or(0, |event| event.at), events.last().map_or(0, |event| event.at));
    let levels = events.iter().filter_map(|event| event.level).fold(0, |bits, level| bits | level.bit());
    let weight = events.iter().map(Kept::weight).sum();
    Ok(Row { first, last, levels, count: events.len() + holes.len(), weight, body })
}

/// A block row of `count` events and their columns, as `Opened::of` reads one.
fn framed<C: AsRef<[u8]>>(version: u8, count: usize, columns: &[C]) -> Vec<u8> {
    let mut body = vec![version];
    put_count(&mut body, count as u64);
    put_count(&mut body, columns.len() as u64);
    columns.iter().for_each(|column| put_count(&mut body, column.as_ref().len() as u64));
    columns.iter().for_each(|column| body.extend_from_slice(column.as_ref()));
    let sum = crc32(&body);
    body.extend_from_slice(&sum.to_le_bytes());
    body
}

/// The block `body` as a release before wrote it, for the tests of what one
/// wrote: of version 4, without the column of holes, and of version 3
/// without the ids' too. The block holds no hole, nor an id for version 3.
#[cfg(test)]
pub(super) fn written_as(schema: &Schema, body: &[u8], version: u8) -> Vec<u8> {
    let opened = Opened::of(schema, body).unwrap();
    assert!(opened.holes.is_empty(), "a release before wrote no hole");
    let mut columns = opened.columns;
    columns.remove(HOLES);
    match version {
        VERSION_4 => {}
        VERSION_3 => {
            assert!(columns[IDS].is_empty(), "v0.1.1 wrote no id");
            columns.remove(IDS);
        }
        _ => panic!("version {version}, which no test writes"),
    }
    framed(version, opened.count, &columns)
}

/// Holes as how many and their places; of none, nothing.
fn put_holes(out: &mut Vec<u8>, holes: &[usize]) {
    if holes.is_empty() {
        return;
    }
    put_count(out, holes.len() as u64);
    put_ints(out, &holes.iter().map(|place| *place as i64).collect::<Vec<_>>());
}

/// The holes `put_holes` wrote in a block of `count` events: each a place
/// among its slots, in their order.
fn read_holes(column: &[u8], count: usize) -> Result<Vec<usize>> {
    if column.is_empty() {
        return Ok(Vec::new());
    }
    let mut reader = Reader::new(column);
    let holes = reader.count(MOST_HOLES);
    let places = read_ints(&mut reader, holes);
    reader.finish()?;
    let slots = (count + holes) as i64;
    let in_order = places.windows(2).all(|pair| pair[0] < pair[1]);
    if holes == 0 || places.len() != holes || !in_order || places.iter().any(|place| !(0..slots).contains(place)) {
        return Err(Error::corrupt("a block's holes, which are not places among its slots in their order"));
    }
    Ok(places.into_iter().map(|place| place as usize).collect())
}

/// Arrivals as the first and the steps from each to the next. Events appended
/// in the order of their times each arrive a place after the one before, or
/// at the start of the next row, so that `put_ints` writes the step most of
/// them share once and the few others apart:
///
/// ```text
/// arrivals  1024 1025 … 2023 2048 2049 …    rows of 1000 events
/// written   1024; steps of 1, and 25 at place 999
/// ```
fn put_arrivals(out: &mut Vec<u8>, arrivals: &[i64]) {
    let Some(first) = arrivals.first() else { return };
    put_int(out, *first);
    put_ints(out, &arrivals.windows(2).map(|pair| pair[1].wrapping_sub(pair[0])).collect::<Vec<_>>());
}

/// `count` arrivals as `put_arrivals` wrote them.
fn read_arrivals(reader: &mut Reader<'_>, count: usize) -> Vec<i64> {
    let mut arrival = reader.int();
    let mut arrivals = Vec::with_capacity(count);
    arrivals.push(arrival);
    for step in read_ints(reader, count.saturating_sub(1)) {
        arrival = arrival.wrapping_add(step);
        arrivals.push(arrival);
    }
    arrivals
}

/// A block's columns, checked and not read yet: those of version 2 with no
/// arrivals, of versions 2 and 3 with no ids and of versions 2 to 4 with no
/// holes, which read as empty. `count` is its events, and `holes` the slots
/// beside them.
struct Opened<'b> {
    count: usize,
    columns: Vec<&'b [u8]>,
    has_arrivals: bool,
    holes: Vec<usize>,
}

impl<'b> Opened<'b> {
    /// A block's columns by its header: the one parser of a block row.
    fn of(schema: &Schema, body: &'b [u8]) -> Result<Opened<'b>> {
        let Some((framed, sum)) = body.split_last_chunk::<4>() else {
            return Err(Error::corrupt("a block shorter than its checksum"));
        };
        let (has_arrivals, has_ids, has_holes) = match framed.first() {
            Some(&VERSION) => (true, true, true),
            Some(&VERSION_4) => (true, true, false),
            Some(&VERSION_3) => (true, false, false),
            Some(&VERSION_2) => (false, false, false),
            _ => return Err(Error::corrupt("a block's version")),
        };
        if crc32(framed) != u32::from_le_bytes(*sum) {
            return Err(Error::corrupt("a block's checksum"));
        }
        let missing = [has_arrivals, has_ids, has_holes].iter().filter(|has| !**has).count();
        let written = FIXED - missing + schema.columns;
        let mut reader = Reader::new(&framed[1..]);
        let count = reader.count(ROW_EVENTS);
        if reader.count(written) != written {
            reader.fail("a block whose columns are not its segment's");
        }
        let lengths: Vec<usize> = (0..written).map(|_| reader.count(framed.len())).collect();
        let mut columns: Vec<&[u8]> = lengths.into_iter().map(|length| reader.take(length)).collect();
        reader.finish()?;
        if count == 0 {
            return Err(Error::corrupt("a block of no event"));
        }
        if !has_arrivals {
            columns.insert(ARRIVALS, &[]);
        }
        if !has_ids {
            columns.insert(IDS, &[]);
        }
        if !has_holes {
            columns.insert(HOLES, &[]);
        }
        let holes = read_holes(columns[HOLES], count)?;
        Ok(Opened { count, columns, has_arrivals, holes })
    }

    /// Each event's arrival: the block's own, or one made of where it lies
    /// in `block`, the block's id, for a block of version 2.
    fn arrivals(&self, block: i64) -> Result<Vec<i64>> {
        if !self.has_arrivals {
            return Ok((0..self.count).map(|place| head::arrival(block, place).wrapping_sub(1 << 62)).collect());
        }
        let mut reader = Reader::new(self.columns[ARRIVALS]);
        let read = read_arrivals(&mut reader, self.count);
        reader.finish()?;
        if read.len() == self.count { Ok(read) } else { Err(Error::corrupt("a block's arrivals")) }
    }

    fn ints(&self, column: usize, count: usize, what: &'static str) -> Result<Vec<i64>> {
        let mut reader = Reader::new(self.columns[column]);
        let read = read_ints(&mut reader, count);
        reader.finish()?;
        if read.len() == count { Ok(read) } else { Err(Error::corrupt(what)) }
    }

    /// A column of texts, those `keep` drops left empty.
    fn texts(
        &self,
        (column, what): (usize, &'static str),
        count: usize,
        decoder: &mut Decoder<'_>,
        keep: Keep<'_>,
    ) -> Result<Vec<String>> {
        let mut reader = Reader::new(self.columns[column]);
        let read = read_texts(&mut reader, count, decoder, keep);
        reader.finish()?;
        if read.len() == count { Ok(read) } else { Err(Error::corrupt(what)) }
    }

    /// A column of values, one a time of `times`, their events', those
    /// `keep` drops left empty.
    fn values(
        &self,
        (column, what): (usize, &'static str),
        times: &[i64],
        decoder: &mut Decoder<'_>,
        keep: Keep<'_>,
    ) -> Result<Vec<String>> {
        let mut reader = Reader::new(self.columns[column]);
        let read = read_values(&mut reader, times, decoder, keep);
        reader.finish()?;
        if read.len() == times.len() { Ok(read) } else { Err(Error::corrupt(what)) }
    }

    /// Which values of a column, one a time of `times`, are written as one
    /// of `among`.
    fn equal(&self, column: usize, times: &[i64], decoder: &mut Decoder<'_>, among: &Among) -> Result<Vec<bool>> {
        let mut reader = Reader::new(self.columns[column]);
        let equal = values_equal(&mut reader, times, decoder, among);
        reader.finish()?;
        if equal.len() == times.len() { Ok(equal) } else { Err(Error::corrupt("a block's values")) }
    }

    /// The id in its segment of each event's name or shape: a segment of one
    /// writes no column of them.
    fn segment_ids(&self, column: usize, of: usize, what: &'static str) -> Result<Vec<i64>> {
        match of {
            1 => self.ints(column, 0, what).map(|_| vec![0; self.count]),
            _ => self.ints(column, self.count, what),
        }
    }

    /// `count` values of `N` bytes each: trace or span ids.
    fn fixed<const N: usize>(&self, column: usize, count: usize, what: &'static str) -> Result<Vec<[u8; N]>> {
        let (ids, rest) = self.columns[column].as_chunks::<N>();
        if ids.len() == count && rest.is_empty() { Ok(ids.to_vec()) } else { Err(Error::corrupt(what)) }
    }
}

/// The events of the block `block` in their order, each with its arrival.
pub(super) fn parse(schema: &Schema, (block, body): (i64, &[u8]), codec: &mut Codec) -> Result<Vec<(i64, Kept)>> {
    let opened = Opened::of(schema, body)?;
    rebuild(schema, &opened, block, codec, None, None)
}

/// The `held` slots of a segment's blocks, each with its id, in their order:
/// a segment of holes alone has no block, and its row counts its slots.
pub(super) fn segment_slots(
    schema: &Schema,
    blocks: &[(i64, Vec<u8>)],
    held: usize,
    codec: &mut Codec,
) -> Result<Vec<Slot>> {
    let mut slots = Vec::with_capacity(held);
    for (block, body) in blocks {
        slots.extend(parse_slots(schema, (*block, body), codec)?);
    }
    match slots.len() {
        0 => slots.resize_with(held, || None),
        read if read != held => return Err(Error::corrupt("a segment whose blocks hold other than its slots")),
        _ => {}
    }
    Ok(slots)
}

/// The slots of the block `block` in their order: each event with its
/// arrival, and a hole where a delete took one out.
pub(super) fn parse_slots(schema: &Schema, (block, body): (i64, &[u8]), codec: &mut Codec) -> Result<Vec<Slot>> {
    let opened = Opened::of(schema, body)?;
    let mut events = rebuild(schema, &opened, block, codec, None, None)?.into_iter();
    let mut holes = opened.holes.iter().peekable();
    let slots = (0..opened.count + opened.holes.len()).map(|place| match holes.next_if_eq(&&place) {
        Some(_) => None,
        None => events.next(),
    });
    Ok(slots.collect())
}

/// The events of the block `block` that `keep` keeps, every one without it,
/// each with its arrival: each column is read whole, and an event dropped is
/// never built. With `asks`, the columns it does not name are not expanded,
/// and the events come without what those hold.
fn rebuild(
    schema: &Schema,
    opened: &Opened<'_>,
    block: i64,
    codec: &mut Codec,
    keep: Keep<'_>,
    asks: Option<&Asks>,
) -> Result<Vec<(i64, Kept)>> {
    let arrivals = opened.arrivals(block)?;
    let mut columns = Columns::read(schema, opened, codec, keep, Takes::of(schema, asks))?;
    let mut events = Vec::with_capacity(keep.map_or(opened.count, |keep| keep.iter().filter(|kept| **kept).count()));
    for (place, arrival) in arrivals.into_iter().enumerate() {
        if keep.is_none_or(|keep| keep[place]) {
            events.push((arrival, columns.event(place)?));
        } else {
            columns.pass(place)?;
        }
    }
    Ok(events)
}

/// A block's columns, read whole and taken an event at a time.
struct Columns<'s> {
    schema: &'s Schema,
    times: Vec<i64>,
    names: Vec<i64>,
    shapes: Vec<&'s Shape>,
    contexts: std::vec::IntoIter<i64>,
    levels: std::vec::IntoIter<i64>,
    messages: std::vec::IntoIter<String>,
    traces: std::vec::IntoIter<[u8; 16]>,
    spans: std::vec::IntoIter<[u8; 8]>,
    whole: std::vec::IntoIter<String>,
    ids: std::vec::IntoIter<String>,
    values: Vec<std::vec::IntoIter<String>>,
    takes: Takes,
}

/// What a call asks of its events, when it does not ask them whole: a count
/// by a field needs that field and no message. The columns it does not ask
/// are not expanded, and its events come without them: a field it did not
/// name is not among an event's fields, and a part it did not ask is none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Asks {
    /// The keys whose values it reads, of fields and of contexts.
    pub(super) keys: Vec<String>,
    pub(super) message: bool,
    pub(super) trace: bool,
}

/// The columns of a block a read expands and takes, by what its call asks.
struct Takes {
    /// Each column of the shapes' keys.
    values: Vec<bool>,
    /// The fields of the shapes that keep theirs whole, and the contexts.
    fields: bool,
    message: bool,
    trace: bool,
    /// The spans' ids and the events' ids, which only a whole event has.
    whole: bool,
}

impl Takes {
    fn of(schema: &Schema, asks: Option<&Asks>) -> Takes {
        let Some(asks) = asks else {
            return Takes { values: vec![true; schema.columns], fields: true, message: true, trace: true, whole: true };
        };
        let mut values = vec![false; schema.columns];
        for shape in &schema.shapes {
            for (key, column) in shape.keys.iter().zip(&shape.columns) {
                if asks.keys.contains(key) {
                    values[*column] = true;
                }
            }
        }
        let fields = !asks.keys.is_empty();
        Takes { values, fields, message: asks.message, trace: asks.trace, whole: false }
    }
}

impl<'s> Columns<'s> {
    /// A block's columns, those of the events `keep` drops left empty, and
    /// those `takes` leaves out not expanded at all.
    fn read(
        schema: &'s Schema,
        opened: &Opened<'_>,
        codec: &mut Codec,
        keep: Keep<'_>,
        takes: Takes,
    ) -> Result<Columns<'s>> {
        let count = opened.count;
        let mut decoder = Decoder { codec, left: BLOCK_TEXT };
        let times = opened.ints(TIMES, count, "a block's times")?;
        let names = opened.segment_ids(NAMES, schema.names.len(), "a block's names")?;
        let shapes = shapes_of(schema, &opened.segment_ids(SHAPES, schema.shapes.len(), "a block's shapes")?)?;
        let with = |part: u8| shapes.iter().filter(|shape| shape.has(part)).count();
        // the times, and what a read keeps, of the events that have a value in a column
        let of = |has: &dyn Fn(&Shape) -> bool| {
            let places = (0..count).filter(|place| has(shapes[*place]));
            let (at, kept): (Vec<i64>, Vec<bool>) = places.map(|place| (times[place], wants(keep, place))).unzip();
            (at, keep.map(|_| kept))
        };
        let (said_at, said) = of(&|shape| shape.has(HAS_MESSAGE));
        let (_, whole) = of(&|shape| shape.has(WHOLE_FIELDS));
        let (_, named) = of(&|shape| shape.has(HAS_ID));
        let mut values = Vec::with_capacity(schema.columns);
        for (column, taken) in takes.values.iter().enumerate() {
            if !taken {
                values.push(Vec::new().into_iter());
                continue;
            }
            let (at, kept) = of(&|shape| shape.columns.contains(&column));
            values.push(
                opened.values((FIXED + column, "a block's values"), &at, &mut decoder, kept.as_deref())?.into_iter(),
            );
        }
        let messages = match takes.message {
            true => opened.values((MESSAGES, "a block's messages"), &said_at, &mut decoder, said.as_deref())?,
            false => Vec::new(),
        };
        let whole = match takes.fields {
            true => {
                opened.texts((WHOLE, "a block's whole fields"), with(WHOLE_FIELDS), &mut decoder, whole.as_deref())?
            }
            false => Vec::new(),
        };
        let ids = match takes.whole {
            true => opened.texts((IDS, "a block's ids"), with(HAS_ID), &mut decoder, named.as_deref())?,
            false => Vec::new(),
        };
        let contexts = match takes.fields {
            true => opened.ints(CONTEXTS, with(HAS_CONTEXT), "a block's contexts")?,
            false => Vec::new(),
        };
        let traces = match takes.trace {
            true => opened.fixed::<16>(TRACES, with(HAS_TRACE), "a block's traces")?,
            false => Vec::new(),
        };
        let spans = match takes.whole {
            true => opened.fixed::<8>(SPANS, with(HAS_SPAN), "a block's spans")?,
            false => Vec::new(),
        };
        Ok(Columns {
            schema,
            contexts: contexts.into_iter(),
            levels: opened.ints(LEVELS, with(HAS_LEVEL), "a block's levels")?.into_iter(),
            messages: messages.into_iter(),
            traces: traces.into_iter(),
            spans: spans.into_iter(),
            whole: whole.into_iter(),
            ids: ids.into_iter(),
            values,
            times,
            names,
            shapes,
            takes,
        })
    }

    /// Takes the values of the event at `place` without building it.
    fn pass(&mut self, place: usize) -> Result<()> {
        let shape = self.shapes[place];
        let takes = &self.takes;
        let has = |part: u8, taken: bool| shape.has(part) && taken;
        let taken = [
            !has(HAS_CONTEXT, takes.fields) || self.contexts.next().is_some(),
            !shape.has(HAS_LEVEL) || self.levels.next().is_some(),
            !has(HAS_MESSAGE, takes.message) || self.messages.next().is_some(),
            !has(HAS_TRACE, takes.trace) || self.traces.next().is_some(),
            !has(HAS_SPAN, takes.whole) || self.spans.next().is_some(),
            !has(WHOLE_FIELDS, takes.fields) || self.whole.next().is_some(),
            !has(HAS_ID, takes.whole) || self.ids.next().is_some(),
        ];
        let asked = shape.columns.iter().filter(|column| takes.values[**column]);
        let fields = asked.copied().all(|column| self.values[column].next().is_some());
        if taken.contains(&false) || !fields {
            return Err(broken());
        }
        Ok(())
    }

    /// The event at `place`, built of its values.
    fn event(&mut self, place: usize) -> Result<Kept> {
        let shape = self.shapes[place];
        let schema = self.schema;
        let name = usize::try_from(self.names[place]).ok().and_then(|id| schema.names.get(id)).ok_or_else(broken)?;
        let takes = &self.takes;
        let has = |part: u8, taken: bool| shape.has(part) && taken;
        let context = if has(HAS_CONTEXT, takes.fields) {
            let id = self.contexts.next().and_then(|id| usize::try_from(id).ok());
            id.and_then(|id| schema.contexts.get(id)).cloned().ok_or_else(broken)?
        } else {
            Fields::default()
        };
        let level = if shape.has(HAS_LEVEL) {
            Some(self.levels.next().and_then(|number| i32::try_from(number).ok()).ok_or_else(broken)?)
        } else {
            None
        };
        let fields = if shape.has(WHOLE_FIELDS) {
            match takes.fields {
                true => Fields::read(&self.whole.next().ok_or_else(broken)?).map_err(|_| broken())?,
                false => Fields::default(),
            }
        } else {
            let values = &mut self.values;
            let asked = shape.keys.iter().zip(&shape.columns).filter(|(_, column)| takes.values[**column]);
            let pairs = asked.map(|(key, column)| Some((key.clone(), values[*column].next()?)));
            Fields::from_pairs(pairs.collect::<Option<_>>().ok_or_else(broken)?)
        };
        if self.times[place] < 0 {
            return Err(Error::corrupt("an event's time before 1970"));
        }
        Ok(Kept {
            at: self.times[place],
            id: if has(HAS_ID, takes.whole) { Some(self.ids.next().ok_or_else(broken)?) } else { None },
            name: name.clone(),
            level: level.map(Level::of),
            message: if has(HAS_MESSAGE, takes.message) {
                Some(self.messages.next().ok_or_else(broken)?)
            } else {
                None
            },
            fields,
            context,
            trace_id: if has(HAS_TRACE, takes.trace) {
                Some(TraceId(self.traces.next().ok_or_else(broken)?))
            } else {
                None
            },
            span_id: if has(HAS_SPAN, takes.whole) {
                Some(SpanId(self.spans.next().ok_or_else(broken)?))
            } else {
                None
            },
        })
    }
}

fn broken() -> Error {
    Error::corrupt("a block whose columns do not hold its events")
}

/// What a read asks of a block's events, which the block answers from the
/// columns it names before it reads the others.
pub(super) struct Wanted<'q> {
    /// The range in nanoseconds, both ends in it.
    pub(super) first: i64,
    pub(super) last: i64,
    pub(super) names: &'q [String],
    pub(super) min_level: Option<Level>,
    pub(super) trace: Option<TraceId>,
    /// Each a key and what a field or the context holds it with.
    pub(super) filters: &'q [(String, Matching)],
    /// What the call reads of its events, when not all of them.
    pub(super) asks: Option<&'q Asks>,
}

/// The events of the block `block` a read may keep, each with its arrival.
/// The times and the columns the read asks about are read first; when they
/// leave no event, the block's other columns are never expanded:
///
/// ```text
/// context host = "nowhere"   times, shapes, contexts → none left → no message or field read
/// ```
pub(super) fn parse_wanted(
    schema: &Schema,
    (block, body): (i64, &[u8]),
    codec: &mut Codec,
    wanted: &Wanted<'_>,
) -> Result<Vec<(i64, Kept)>> {
    let opened = Opened::of(schema, body)?;
    let keep = kept(schema, &opened, codec, wanted)?;
    if !keep.contains(&true) {
        return Ok(Vec::new());
    }
    rebuild(schema, &opened, block, codec, Some(&keep), wanted.asks)
}

/// Which of a block's events may meet what a read asks, by the columns it
/// names; the read checks those it keeps whole.
fn kept(schema: &Schema, opened: &Opened<'_>, codec: &mut Codec, wanted: &Wanted<'_>) -> Result<Vec<bool>> {
    let times = opened.ints(TIMES, opened.count, "a block's times")?;
    let mut keep: Vec<bool> = times.iter().map(|at| (wanted.first..=wanted.last).contains(at)).collect();
    if !wanted.names.is_empty() {
        let names = opened.segment_ids(NAMES, schema.names.len(), "a block's names")?;
        let name = |id: &i64| usize::try_from(*id).ok().and_then(|id| schema.names.get(id));
        both(&mut keep, names.iter().map(|id| name(id).is_some_and(|name| wanted.names.contains(name))));
    }
    if (wanted.min_level.is_none() && wanted.trace.is_none() && wanted.filters.is_empty()) || !keep.contains(&true) {
        return Ok(keep);
    }
    let shapes = shapes_of(schema, &opened.segment_ids(SHAPES, schema.shapes.len(), "a block's shapes")?)?;
    let with = |part: u8| shapes.iter().filter(|shape| shape.has(part)).count();
    if let Some(least) = wanted.min_level {
        let mut levels = opened.ints(LEVELS, with(HAS_LEVEL), "a block's levels")?.into_iter();
        let grave =
            |shape: &&Shape| shape.has(HAS_LEVEL) && levels.next().is_some_and(|n| n >= i64::from(least.number()));
        both(&mut keep, shapes.iter().map(grave).collect::<Vec<_>>());
    }
    if let Some(trace) = wanted.trace {
        let mut traces = opened.fixed::<16>(TRACES, with(HAS_TRACE), "a block's traces")?.into_iter();
        both(
            &mut keep,
            shapes.iter().map(|shape| shape.has(HAS_TRACE) && traces.next() == Some(trace.0)).collect::<Vec<_>>(),
        );
    }
    // a `Not` or a prefix narrows nothing here: the read checks what it keeps whole
    let lists = wanted.filters.iter().filter_map(|(key, matching)| Some((key.as_str(), matching.one_of()?)));
    let lists: Vec<(&str, &Among)> = lists.collect();
    if !lists.is_empty() {
        let contexts = opened.ints(CONTEXTS, with(HAS_CONTEXT), "a block's contexts")?;
        let mut decoder = Decoder { codec, left: BLOCK_TEXT };
        for filter in lists {
            let column = Column { opened, schema, shapes: &shapes, times: &times };
            both(&mut keep, column.holding(&contexts, filter, &mut decoder)?);
        }
    }
    Ok(keep)
}

/// What a count reads of the events of a block: one entry an event, in
/// their order, of those a read keeps, with no event built.
#[derive(Default)]
pub(super) struct Columned {
    pub(super) times: Vec<i64>,
    /// Each event's name, as its segment numbers them.
    pub(super) names: Vec<usize>,
    pub(super) levels: Vec<Option<Level>>,
    /// Each event's message, when asked; none of them otherwise.
    pub(super) messages: Vec<Option<String>>,
    /// For each key asked, each event's value as it was written: its
    /// field's, the last of a key written twice, else its context's.
    pub(super) values: Vec<Vec<Option<String>>>,
}

/// The events of a block that `wanted` keeps, as a count reads them: their
/// times, names and levels, their messages when `message` asks, and their
/// values of `keys`. `wanted` narrows by what its columns decide exactly, a
/// range, names, a level and a trace: it takes no condition on a field.
pub(super) fn columned(
    schema: &Schema,
    body: &[u8],
    codec: &mut Codec,
    wanted: &Wanted<'_>,
    (keys, message): (&[String], bool),
) -> Result<Columned> {
    let opened = Opened::of(schema, body)?;
    let keep = kept(schema, &opened, codec, wanted)?;
    if !keep.contains(&true) {
        return Ok(Columned::default());
    }
    let times = opened.ints(TIMES, opened.count, "a block's times")?;
    let names = opened.segment_ids(NAMES, schema.names.len(), "a block's names")?;
    let shapes = shapes_of(schema, &opened.segment_ids(SHAPES, schema.shapes.len(), "a block's shapes")?)?;
    let reading = Reading { schema, opened: &opened, shapes: &shapes, times: &times, keep: &keep };
    let mut decoder = Decoder { codec, left: BLOCK_TEXT };
    let name = |place: &usize| usize::try_from(names[*place]).ok().filter(|id| *id < schema.names.len());
    let kept_places: Vec<usize> = (0..opened.count).filter(|place| keep[*place]).collect();
    let of_kept = |all: Vec<Option<String>>| -> Vec<Option<String>> {
        let mut all = all;
        kept_places.iter().map(|place| all[*place].take()).collect()
    };
    let levels = reading.levels()?;
    let values = keys.iter().map(|key| reading.values_of(key, &mut decoder).map(of_kept)).collect::<Result<_>>()?;
    let messages = if message { of_kept(reading.messages(&mut decoder)?) } else { Vec::new() };
    Ok(Columned {
        names: kept_places.iter().map(name).collect::<Option<_>>().ok_or_else(broken)?,
        levels: kept_places.iter().map(|place| levels[*place]).collect(),
        times: kept_places.iter().map(|place| times[*place]).collect(),
        messages,
        values,
    })
}

/// A block being read a column at a time, for the events `keep` keeps.
struct Reading<'a, 'b, 's> {
    schema: &'s Schema,
    opened: &'a Opened<'b>,
    shapes: &'a [&'s Shape],
    times: &'a [i64],
    keep: &'a [bool],
}

impl Reading<'_, '_, '_> {
    /// How many events have `part`.
    fn with(&self, part: u8) -> usize {
        self.shapes.iter().filter(|shape| shape.has(part)).count()
    }

    /// Each event's level, none of one without.
    fn levels(&self) -> Result<Vec<Option<Level>>> {
        let mut numbers = self.opened.ints(LEVELS, self.with(HAS_LEVEL), "a block's levels")?.into_iter();
        let level = |shape: &&Shape| match shape.has(HAS_LEVEL) {
            true => numbers.next().and_then(|number| i32::try_from(number).ok()).map(|number| Some(Level::of(number))),
            false => Some(None),
        };
        self.shapes.iter().map(level).collect::<Option<_>>().ok_or_else(broken)
    }

    /// Each kept event's message, none of one without or not kept.
    fn messages(&self, decoder: &mut Decoder<'_>) -> Result<Vec<Option<String>>> {
        let said: Vec<usize> = (0..self.shapes.len()).filter(|place| self.shapes[*place].has(HAS_MESSAGE)).collect();
        let at: Vec<i64> = said.iter().map(|place| self.times[*place]).collect();
        let kept: Vec<bool> = said.iter().map(|place| self.keep[*place]).collect();
        let read = self.opened.values((MESSAGES, "a block's messages"), &at, decoder, Some(&kept))?;
        let mut messages = vec![None; self.shapes.len()];
        for (place, message) in said.into_iter().zip(read) {
            messages[place] = self.keep[place].then_some(message);
        }
        Ok(messages)
    }

    /// Each kept event's value of `key` as it was written, as an event
    /// built whole gives it: its field's, from the last column its shape
    /// keeps the key in or from its fields kept whole, else its context's.
    fn values_of(&self, key: &str, decoder: &mut Decoder<'_>) -> Result<Vec<Option<String>>> {
        let count = self.shapes.len();
        let mut values: Vec<Option<String>> = vec![None; count];
        let last_column = |shape: &Shape| {
            shape.keys.iter().zip(&shape.columns).rev().find(|(name, _)| *name == key).map(|(_, column)| *column)
        };
        let columns: BTreeSet<usize> = self.shapes.iter().filter_map(|shape| last_column(shape)).collect();
        for column in columns {
            let places: Vec<usize> = (0..count).filter(|place| self.shapes[*place].columns.contains(&column)).collect();
            let at: Vec<i64> = places.iter().map(|place| self.times[*place]).collect();
            let kept: Vec<bool> = places.iter().map(|place| self.keep[*place]).collect();
            let read = self.opened.values((FIXED + column, "a block's values"), &at, decoder, Some(&kept))?;
            for (place, value) in places.into_iter().zip(read) {
                if self.keep[place] && last_column(self.shapes[place]) == Some(column) {
                    values[place] = Some(value);
                }
            }
        }
        self.whole_fields(key, decoder, &mut values)?;
        self.contexts(key, &mut values)?;
        Ok(values)
    }

    /// Gives the kept events whose shape keeps its fields whole their value
    /// of `key`.
    fn whole_fields(&self, key: &str, decoder: &mut Decoder<'_>, values: &mut [Option<String>]) -> Result<()> {
        let whole: Vec<usize> = (0..self.shapes.len()).filter(|place| self.shapes[*place].has(WHOLE_FIELDS)).collect();
        if whole.is_empty() {
            return Ok(());
        }
        let kept: Vec<bool> = whole.iter().map(|place| self.keep[*place]).collect();
        let what = (WHOLE, "a block's whole fields");
        let read = self.opened.texts(what, whole.len(), decoder, Some(&kept))?;
        for (place, object) in whole.into_iter().zip(read) {
            if self.keep[place] {
                let fields = Fields::read(&object).map_err(|_| broken())?;
                values[place] = fields.json(key).map(str::to_owned);
            }
        }
        Ok(())
    }

    /// Gives the kept events without a field `key` their context's value of
    /// it.
    fn contexts(&self, key: &str, values: &mut [Option<String>]) -> Result<()> {
        let mut ids = self.opened.ints(CONTEXTS, self.with(HAS_CONTEXT), "a block's contexts")?.into_iter();
        for (place, shape) in self.shapes.iter().enumerate() {
            if !shape.has(HAS_CONTEXT) {
                continue;
            }
            let id = ids.next().and_then(|id| usize::try_from(id).ok());
            let context = id.and_then(|id| self.schema.contexts.get(id)).ok_or_else(broken)?;
            if self.keep[place] && values[place].is_none() {
                values[place] = context.json(key).map(str::to_owned);
            }
        }
        Ok(())
    }
}

/// A block's times alone, each event's in their order, read by the block's
/// own header: its other columns are neither expanded nor counted, and its
/// segment's row is not asked.
pub(super) fn times(body: &[u8]) -> Result<Vec<i64>> {
    let Some((framed, sum)) = body.split_last_chunk::<4>() else {
        return Err(Error::corrupt("a block shorter than its checksum"));
    };
    let versions = [VERSION, VERSION_4, VERSION_3, VERSION_2];
    if !framed.first().is_some_and(|version| versions.contains(version)) {
        return Err(Error::corrupt("a block's version"));
    }
    if crc32(framed) != u32::from_le_bytes(*sum) {
        return Err(Error::corrupt("a block's checksum"));
    }
    let mut reader = Reader::new(&framed[1..]);
    let count = reader.count(ROW_EVENTS);
    let columns = reader.count(framed.len());
    let lengths: Vec<usize> = (0..columns).map(|_| reader.count(framed.len())).collect();
    let mut column = Reader::new(reader.take(lengths.first().copied().unwrap_or(0)));
    let times = read_ints(&mut column, count);
    column.finish()?;
    if count > 0 && times.len() == count { Ok(times) } else { Err(Error::corrupt("a block's times")) }
}

/// A block's columns as a narrowing reads them.
struct Column<'a, 'b> {
    opened: &'a Opened<'b>,
    schema: &'a Schema,
    shapes: &'a [&'a Shape],
    times: &'a [i64],
}

impl Column<'_, '_> {
    /// Which events hold `key` with one of the values `among`: in a field or
    /// in their context, or maybe in fields kept whole, which the read
    /// checks whole.
    /// A key written twice is held by its last value, as a read gives it.
    ///
    /// A column is a key's place in the shapes that have it, so one column
    /// may hold the last `tag` of one shape and the first of another: its
    /// values are read for every event that has it, and only the events
    /// whose last `tag` it is are found by them.
    fn holding(&self, contexts: &[i64], (key, among): (&str, &Among), decoder: &mut Decoder<'_>) -> Result<Vec<bool>> {
        let mut context_ids = contexts.iter();
        let context =
            |id: Option<&i64>| id.and_then(|id| usize::try_from(*id).ok()).and_then(|id| self.schema.contexts.get(id));
        let mut holds: Vec<bool> = self
            .shapes
            .iter()
            .map(|shape| {
                let in_context = shape.has(HAS_CONTEXT)
                    && context(context_ids.next())
                        .is_some_and(|fields| fields.json(key).is_some_and(|json| among.holds(json)));
                shape.has(WHOLE_FIELDS) || in_context
            })
            .collect();
        let last_column = |shape: &Shape| {
            shape.keys.iter().zip(&shape.columns).rev().find(|(name, _)| *name == key).map(|(_, column)| *column)
        };
        let columns: BTreeSet<usize> = self.shapes.iter().filter_map(|shape| last_column(shape)).collect();
        for column in columns {
            let places: Vec<usize> =
                (0..self.shapes.len()).filter(|place| self.shapes[*place].columns.contains(&column)).collect();
            let at: Vec<i64> = places.iter().map(|place| self.times[*place]).collect();
            let equal = self.opened.equal(FIXED + column, &at, decoder, among)?;
            for (place, equal) in places.into_iter().zip(equal) {
                holds[place] |= equal && last_column(self.shapes[place]) == Some(column);
            }
        }
        Ok(holds)
    }
}

/// Keeps what `keep` and `has` both say.
fn both(keep: &mut [bool], has: impl IntoIterator<Item = bool>) {
    keep.iter_mut().zip(has).for_each(|(keep, has)| *keep &= has);
}

/// Each column of a block, for the tests that check its layout.
#[cfg(test)]
fn columns_of<'b>(schema: &Schema, body: &'b [u8]) -> Result<Vec<&'b [u8]>> {
    Ok(Opened::of(schema, body)?.columns)
}

/// The shape of each event, by its id in the segment.
fn shapes_of<'s>(schema: &'s Schema, ids: &[i64]) -> Result<Vec<&'s Shape>> {
    let shape = |id: &i64| usize::try_from(*id).ok().and_then(|id| schema.shapes.get(id));
    ids.iter().map(shape).collect::<Option<_>>().ok_or_else(|| Error::corrupt("a block's shape past its segment's"))
}

#[cfg(test)]
#[path = "block_tests.rs"]
mod tests;
