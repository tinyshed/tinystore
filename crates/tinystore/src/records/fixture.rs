//! What records' tests share: a store with no background work, on a clock
//! the test moves, a look at what lies in records.db, and what events carry
//! counted from the events themselves.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::block;
use super::carried::{FieldInfo, Kind, NameCount, StreamFields};
use super::engine::Records;
use super::event::{Event, Fields};
use super::events::Events;
use super::head::Codec;
use super::segment::Schema;
use crate::{Options, Store, TestClock};

pub(crate) const SECOND: Duration = Duration::from_secs(1);
pub(crate) const DAY: Duration = Duration::from_secs(24 * 60 * 60);

pub(crate) struct Fixture {
    pub(crate) store: Store,
    pub(crate) clock: Arc<TestClock>,
    // Last: fields drop in order, and Windows removes no file the store still holds.
    pub(crate) dir: tempfile::TempDir,
}

/// A store without background work, on a clock the test moves.
pub(crate) fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock::new(UNIX_EPOCH + Duration::from_secs(1_800_000_000)));
    let store = open(dir.path(), &clock);
    Fixture { dir, store, clock }
}

/// A store on a copy of `records`, the bytes of a records.db, on a clock the
/// test moves from `at`.
pub(crate) fn fixture_of(records: &[u8], at: SystemTime) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("records.db"), records).unwrap();
    let clock = Arc::new(TestClock::new(at));
    let store = open(dir.path(), &clock);
    Fixture { dir, store, clock }
}

/// records.db as v0.1.0 (f11772d3) wrote and closed it, every block of
/// version 2. Four rounds an hour apart from 1_800_000_000 s, each packed an
/// hour on: api appends `api-r-0` at the round before's time, from round 1
/// on, and `api-r-a`, web `web-r`, then api `api-r-c`, at the round's time;
/// round 0 adds api's `late-0`, a minute behind. api's first four segments
/// merged into segment 1, and web's into 3. At the close `wait-api`,
/// `wait-web` and the late `wait-late` wait in their heads.
const V0_1_0: &[u8] = include_bytes!("../../../../testdata/records/v0.1.0.db");
/// Where v0.1.0's clock stood when it closed the file: four hours on.
const V0_1_0_CLOSED: Duration = Duration::from_secs(1_800_014_400);

/// A store on records.db as v0.1.0 left it, on a clock where it left it.
pub(crate) fn released() -> Fixture {
    fixture_of(V0_1_0, UNIX_EPOCH + V0_1_0_CLOSED)
}

fn open(dir: &Path, clock: &Arc<TestClock>) -> Store {
    Store::open(dir, Options { clock: Some(clock.clone()), background: false, ..Options::default() }).unwrap()
}

impl Fixture {
    /// The store closed and opened again on the same directory and clock, as
    /// a restart does.
    pub(crate) fn reopen(self) -> Fixture {
        self.store.close().unwrap();
        let store = open(self.dir.path(), &self.clock);
        Fixture { store, ..self }
    }

    pub(crate) fn events(&self, stream: &str) -> Events {
        self.store.events(stream).open().unwrap()
    }

    pub(crate) fn now(&self) -> SystemTime {
        self.store.now()
    }

    /// Moves the clock ahead.
    pub(crate) fn pass(&self, span: Duration) {
        self.clock.set(self.now() + span).unwrap();
    }

    pub(crate) fn records(&self) -> Arc<Records> {
        Records::of(&self.store).unwrap()
    }

    /// Holds the codec every append compresses with on a thread of its own,
    /// as an append compressing its rows does, until the sender it returns
    /// is dropped, or five seconds passed.
    #[cfg(feature = "async")]
    pub(crate) fn hold_codec(&self) -> (std::sync::mpsc::Sender<()>, std::thread::JoinHandle<()>) {
        let (records, (release, released), (holding, held)) =
            (self.records(), std::sync::mpsc::channel::<()>(), std::sync::mpsc::channel());
        let holder = std::thread::spawn(move || {
            let _codec = records.codec.lock().unwrap();
            holding.send(()).unwrap();
            let _ = released.recv_timeout(Duration::from_secs(5));
        });
        held.recv().unwrap();
        (release, holder)
    }

    /// Rows of a table of records.db, counted on a reader.
    pub(crate) fn rows(&self, table: &str) -> i64 {
        let sql = format!("select count(*) from {table}");
        self.records().file.read(|connection| Ok(connection.query_row(&sql, [], |row| row.get(0)).unwrap())).unwrap()
    }
}

/// Runs each read of a timing `passes` times, in turns, and prints the
/// median of what each took with what it found, the same every pass.
pub(crate) fn timed_in_turns(passes: usize, reads: &[(&str, &dyn Fn() -> u64)]) {
    let mut taken: Vec<Vec<f64>> = vec![Vec::new(); reads.len()];
    let mut found = vec![None; reads.len()];
    for _ in 0..passes {
        for (n, (name, read)) in reads.iter().enumerate() {
            let started = std::time::Instant::now();
            let count = read();
            taken[n].push(started.elapsed().as_secs_f64() * 1000.0);
            assert!(found[n].is_none_or(|before| before == count), "{name}");
            found[n] = Some(count);
        }
    }
    for (((name, _), mut passes), found) in reads.iter().zip(taken).zip(found) {
        passes.sort_by(f64::total_cmp);
        println!("{name:<52} {:>9.1} ms  {}", passes[passes.len() / 2], found.unwrap_or_default());
    }
}

/// Every block's segment, id, body and the row of its segment.
pub(crate) fn blocks(fixture: &Fixture) -> Vec<(i64, i64, Vec<u8>, Vec<u8>)> {
    let sql = "select b.segment, b.id, b.body, s.body from blocks b join segments s on s.id = b.segment order by b.id";
    let found = |connection: &rusqlite::Connection| {
        let mut select = connection.prepare(sql).unwrap();
        let rows = select.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)));
        Ok(rows.unwrap().map(Result::unwrap).collect())
    };
    fixture.records().file.read(found).unwrap()
}

/// Writes each block of `segment` again as `version`, which a release
/// before wrote.
pub(crate) fn write_as(fixture: &Fixture, segment: i64, version: u8) {
    let mut codec = Codec::default();
    for (_, id, body, row) in blocks(fixture).into_iter().filter(|(of, ..)| *of == segment) {
        let old = block::written_as(&Schema::parse(&row, &mut codec).unwrap(), &body, version);
        let write = move |tx: &crate::sqlite::Tx<'_>| {
            tx.execute("update blocks set body = ?1 where id = ?2", rusqlite::params![old, id]).unwrap();
            Ok(())
        };
        fixture.records().file.write(0, write).unwrap();
    }
}

/// The names of events, in their order.
pub(crate) fn names(events: &[Event]) -> Vec<&str> {
    events.iter().map(|event| event.name.as_str()).collect()
}

/// What events carry, counted from the events themselves as a program
/// reading them would count it: each key once an event, each value's kind as
/// serde_json reads it.
pub(crate) fn carried_by(events: &[Event]) -> StreamFields {
    let mut names: BTreeMap<&str, u64> = BTreeMap::new();
    events.iter().for_each(|event| *names.entry(&event.name).or_default() += 1);
    StreamFields {
        event_names: names.into_iter().map(|(name, count)| NameCount { name: name.to_owned(), count }).collect(),
        fields: keys_carried(events.iter().map(|event| &event.fields)),
        context: keys_carried(events.iter().map(|event| &event.context)),
    }
}

fn keys_carried<'e>(each: impl Iterator<Item = &'e Fields>) -> Vec<FieldInfo> {
    let mut keys: BTreeMap<String, (BTreeSet<Kind>, u64)> = BTreeMap::new();
    for pairs in each {
        let mut once: BTreeMap<&str, BTreeSet<Kind>> = BTreeMap::new();
        for (key, json) in pairs.iter() {
            once.entry(key).or_default().insert(kind_read(json));
        }
        for (key, kinds) in once {
            let (all, count) = keys.entry(key.to_owned()).or_default();
            all.extend(kinds);
            *count += 1;
        }
    }
    let info = |(name, (kinds, count)): (String, (BTreeSet<Kind>, u64))| FieldInfo {
        name,
        kinds: kinds.into_iter().collect(),
        count,
    };
    keys.into_iter().map(info).collect()
}

fn kind_read(json: &str) -> Kind {
    match serde_json::from_str(json).unwrap() {
        Value::Number(number) if number.is_f64() => Kind::Float,
        Value::Number(_) => Kind::Integer,
        Value::String(_) => Kind::Text,
        Value::Bool(_) => Kind::Bool,
        Value::Object(_) => Kind::Object,
        Value::Array(_) => Kind::List,
        Value::Null => Kind::Null,
    }
}
