//! What a page of a read takes of one snapshot: its series one after
//! another, each part of a series copied only once the page reaches it, and
//! where the page stopped. It stops before the part that would pass its
//! `limit` or a bound, and passes over a part whose samples its window falls
//! between.
//!
//! And the groups a page of a comparison holds, chosen from every series its
//! query finds.

use rusqlite::{Connection, OptionalExtension, params};

use super::chosen::{Choice, Chosen};
use super::{GROUPS, HEAD, Holds, Reading, State, Taken, TakenHead, Want, Window};
use crate::metrics::aggregate::Shape;
use crate::metrics::budget::Budget;
use crate::metrics::clock::{self, Times};
use crate::metrics::directory::{Group, Row};
use crate::metrics::engine::Engine;
use crate::metrics::head::{self, Chunk};
use crate::metrics::labels;
use crate::metrics::matching::{self, Found};
use crate::metrics::page::{Paging, Place};
use crate::metrics::query::Asked;
use crate::metrics::series::Labels;
use crate::sqlite::sql_error;
use crate::{Error, Result};

/// One group of an aggregate as a snapshot took it: its series.
#[derive(Debug)]
pub(in crate::metrics) struct TakenGroup {
    pub(in crate::metrics) name: String,
    pub(in crate::metrics) labels: Labels,
    pub(in crate::metrics) members: Vec<Taken>,
}

impl Holds for (Vec<Taken>, Option<Place>) {
    fn taken(&mut self) -> Vec<&mut Taken> {
        self.0.iter_mut().collect()
    }
}

impl Engine {
    /// What a page of a read takes, as [`Engine::take`] takes a read's, and
    /// where it stopped: the place the next page begins, none when it took
    /// the rest of the range.
    pub(in crate::metrics) fn take_page(
        &self,
        asked: &Asked,
        paging: &Paging,
        budget: &mut Budget,
    ) -> Result<(Vec<Taken>, Option<Place>)> {
        let from = paging.series_from();
        self.snapshot(asked, Want::Samples, budget, |reading, asked| {
            let (found, beyond) = matching::find_from(reading.connection, asked, from.series, reading.budget)?;
            reading.page(self, found, asked, paging.limit, from).map(|(taken, stopped)| {
                let past = beyond.map(|series| Place { series, at: i64::MIN });
                (taken, stopped.or(past))
            })
        })
    }
}

/// The groups of a comparison's page, from every series its query finds:
/// each is checked against the `op`, and those of groups before the one
/// where the page begins are left out.
pub(super) fn chosen(
    connection: &Connection,
    asked: &Asked,
    shape: &Shape,
    paging: &Paging,
    most: usize,
) -> Result<Choice<(String, Labels), Found>> {
    let begins = paging.group_from().map(|place| &place.group);
    let mut chosen = Chosen::new(most);
    matching::find_every(connection, asked, |found| {
        for series in found {
            shape.check(&series)?;
            let group = shape.group_of(&series).map_err(|error| error.within(&series.kept))?;
            if begins.is_none_or(|begins| group >= *begins) {
                chosen.add(group, series);
            }
        }
        Ok(())
    })?;
    Ok(chosen.choice())
}

/// A group as Prometheus prints a series: `rpc_ms{fn="lookup"}`.
pub(super) fn named((name, labels): &(String, Labels)) -> String {
    let mut named = String::new();
    labels::format(&mut named, name, labels.iter()).ok();
    named
}

impl Reading<'_, '_> {
    /// The series of a read's page in the order of their ids, each taken as
    /// far as the page has room; and where it stopped, before the part that
    /// would pass `limit` or a bound of the query.
    fn page(
        &mut self,
        engine: &Engine,
        found: Vec<Found>,
        asked: &Asked,
        limit: usize,
        from: Place,
    ) -> Result<(Vec<Taken>, Option<Place>)> {
        let mut taken = Vec::with_capacity(found.len());
        for found in found {
            let at = if found.id == from.series { from.at } else { i64::MIN };
            let mut series = Taken::of(engine, found, asked, at);
            let stopped = self.fill_lazily(&mut series, asked.now, limit);
            let stopped = stopped.map_err(|error| self.met(&series.found, error))?;
            let id = series.found.id;
            taken.push(series);
            if let Some(at) = stopped {
                return Ok((taken, Some(Place { series: id, at })));
            }
        }
        Ok((taken, None))
    }

    /// A series' blocks and head a page takes, while it has decoded fewer
    /// samples than `limit`, and the time it stopped at when it could not
    /// take them all.
    fn fill_lazily(&mut self, taken: &mut Taken, now: i64, limit: usize) -> Result<Option<i64>> {
        let (id, window) = (taken.found.id, taken.window);
        let state = self.state(id, window, now, -1)?;
        taken.trimmed = state.trimmed;
        // every block is older than the head, so a head that ends before the
        // window leaves it nothing
        if state.extent.count > 0 && state.extent.end < window.from {
            return Ok(None);
        }
        let stopped = match self.blocks_lazily(taken, limit)? {
            Some(at) => Some(at),
            None => self.head_lazily(taken, &state, limit)?,
        };
        taken.until = stopped.unwrap_or(window.to);
        Ok(stopped)
    }

    /// Whether a page lets a series take a part of these costs: while what
    /// it decoded is under `limit`, and always within the query's bounds.
    fn admits(&self, limit: usize, bytes: usize, decoded: usize) -> bool {
        self.budget.decoded < limit && self.budget.fits(bytes, decoded)
    }

    /// Whether a page lets a series take a group: its directory, and its
    /// clock, read here when it fits what the query has left and paid as
    /// long as it is, so that one that does not fit ends the page and never
    /// fails it. A clock the snapshot holds decoded costs nothing more.
    fn admits_group(&mut self, limit: usize, directory: usize, clock: i64) -> Result<bool> {
        if !self.admits(limit, directory, 0) {
            return Ok(false);
        }
        if self.clocks.iter().any(|(kept, _)| *kept == clock) {
            return Ok(true);
        }
        let left = self.budget.bytes_left().saturating_sub(directory);
        let (length, body) = clock::load(self.connection, clock, left)?;
        let Some(body) = body else { return Ok(false) };
        self.keep_clock(clock, length, &body).map(|_| true)
    }

    /// The live blocks of a series in its window, as [`Reading::blocks`]
    /// takes them, a group's directory and clock read only once the page
    /// reaches the group; and the time of the first block it could not take.
    fn blocks_lazily(&mut self, taken: &mut Taken, limit: usize) -> Result<Option<i64>> {
        let (id, window) = (taken.found.id, taken.window);
        let connection = self.connection;
        let failed = |error| sql_error("read a series' groups", error);
        let mut select = connection.prepare_cached(GROUPS).map_err(failed)?;
        let room_left = self.budget.bytes_left() as i64;
        let mut rows = select.query(params![id, window.from, window.to, window.cutoff, room_left]).map_err(failed)?;
        while let Some(row) = rows.next().map_err(failed)? {
            let start: i64 = row.get(0).map_err(failed)?;
            if start >= window.to {
                break;
            }
            let length = usize::try_from(row.get::<_, i64>(3).map_err(failed)?).unwrap_or(usize::MAX);
            if !self.admits_group(limit, length, row.get(2).map_err(failed)?)? {
                return Ok(Some(start.max(window.from)));
            }
            self.budget.take_bytes(length)?;
            let directory: Option<Vec<u8>> = row.get(4).map_err(failed)?;
            let directory = directory.ok_or_else(|| Error::corrupt("a group's directory past its length"))?;
            let (end, clock) = (row.get(1).map_err(failed)?, row.get(2).map_err(failed)?);
            let row = Row { series: id, start, end, clock, directory };
            if let Some(at) = self.group_lazily(taken, &row, limit)? {
                return Ok(Some(at));
            }
        }
        Ok(None)
    }

    /// The live blocks of one group a page takes, and the start of the
    /// first it could not take.
    fn group_lazily(&mut self, taken: &mut Taken, row: &Row, limit: usize) -> Result<Option<i64>> {
        let window = taken.window;
        let clock = self.clock(row.clock)?;
        let group = Group::decode(self.zstd, row, clock)?;
        for (slot, block) in group.blocks.into_iter().enumerate() {
            let outside = block.times.start >= window.to || block.times.end < window.from;
            // a read takes no block that holds none of its window's samples
            if group.live >> slot & 1 == 0 || outside || falls_between(&block.times, window)? {
                continue;
            }
            let bytes = if block.external() { block.body_len } else { 0 };
            if !self.admits(limit, bytes, block.times.count) {
                return Ok(Some(block.times.start.max(window.from)));
            }
            taken.blocks.push(self.part(block, false)?);
        }
        Ok(None)
    }

    /// A series' head a page takes, chunk by chunk, and the start of the
    /// first chunk it could not take. Its bytes are copied whole, once the
    /// page has room for them.
    fn head_lazily(&mut self, taken: &mut Taken, state: &State, limit: usize) -> Result<Option<i64>> {
        let (id, extent, window) = (taken.found.id, state.extent, taken.window);
        if extent.count == 0 || extent.end < window.from || extent.start >= window.to {
            return Ok(None);
        }
        if !self.admits(limit, state.head_len, 0) {
            return Ok(Some(extent.start.max(window.from)));
        }
        self.budget.take_bytes(state.head_len)?;
        let bytes = self.head_bytes(id, state.head_len)?;
        let chunks = head::parse(id, extent, &bytes)?;
        let mut stopped = None;
        for chunk in chunks.iter().filter(|chunk| chunk.overlaps(window.from, window.to)) {
            if self.chunk_falls_between(chunk, window)? {
                // the one chunk the window touches: the head holds none of a read's samples
                return Ok(None);
            }
            if !self.admits(limit, 0, chunk.head.count) {
                stopped = Some(chunk.head.start.max(window.from));
                break;
            }
            self.budget.take_decoded(chunk.head.count)?;
        }
        drop(chunks);
        taken.head = Some(TakenHead { extent, bytes, from: window.from });
        Ok(stopped)
    }

    /// Whether a read's window falls between two samples of a head's chunk
    /// that reaches across it, as [`falls_between`] asks of a block.
    fn chunk_falls_between(&mut self, chunk: &Chunk<'_>, window: Window) -> Result<bool> {
        if chunk.head.start >= window.from || chunk.head.end < window.to {
            return Ok(false);
        }
        let mut times = Vec::with_capacity(chunk.head.count);
        chunk.times(self.zstd, &mut times)?;
        Ok(!times.iter().any(|point| (window.from..window.to).contains(&point.at)))
    }

    /// A head's bytes, read apart from its state's row for a page, which
    /// copies them only once it reaches them.
    fn head_bytes(&self, id: i64, length: usize) -> Result<Vec<u8>> {
        let asked = params![id, i64::try_from(length).unwrap_or(i64::MAX)];
        let body: Option<Vec<u8>> = self
            .connection
            .prepare_cached(HEAD)
            .and_then(|mut select| select.query_row(asked, |row| row.get(0)).optional())
            .map_err(|error| sql_error("read a series' head", error))?;
        body.filter(|body| body.len() == length).ok_or_else(|| Error::corrupt("a head its state says it has"))
    }
}

/// Whether a read's window falls between two samples of a block it touches
/// that reaches across it, from before it to its end or past, so that the
/// block holds none of the window's samples. One that starts or ends inside
/// the window holds a sample there, its first or its last.
fn falls_between(times: &Times, window: Window) -> Result<bool> {
    if times.start >= window.from || times.end < window.to {
        return Ok(false);
    }
    let mut inside = false;
    times.walk(|_, at| inside |= (window.from..window.to).contains(&at))?;
    Ok(!inside)
}
