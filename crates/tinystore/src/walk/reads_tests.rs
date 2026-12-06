//! The walk with a read of the test's own: numbers, one a part, a few a
//! snapshot.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{AHEAD, Cut, End, Out, Reader, Reads, Taken, Walk};
use crate::pool::Pool;
use crate::{Error, ErrorKind, Options, Result, Store, TestClock};

/// How long one snapshot of the test's read lasts by the store's clock.
const BOUND: Duration = Duration::from_secs(5);

/// The numbers below `upto`, `a_snapshot` of them a snapshot.
struct Numbers {
    upto: u32,
    a_snapshot: u32,
    /// The number whose snapshot fails, or is no walk's.
    fails_at: Option<u32>,
    other_at: Option<u32>,
    clock: Arc<TestClock>,
    seen: Arc<Seen>,
}

/// What a test reads of its walk's reader from outside.
#[derive(Default)]
struct Seen {
    snapshots: AtomicUsize,
    left: AtomicUsize,
    threads: Mutex<Vec<std::thread::ThreadId>>,
}

impl Reads for Numbers {
    type Part = u32;
    type Carried = u32;
    type Other = &'static str;

    fn begin(&self) -> u32 {
        0
    }

    fn snapshot(&self, next: &mut u32, out: &Out<'_, Self>) -> Result<Cut<&'static str>> {
        self.seen.snapshots.fetch_add(1, Ordering::SeqCst);
        self.seen.threads.lock().unwrap().push(std::thread::current().id());
        let deadline = self.now() + BOUND;
        for _ in 0..self.a_snapshot {
            if out.left() {
                self.seen.left.fetch_add(1, Ordering::SeqCst);
                return Ok(Cut::Left);
            }
            if *next == self.upto {
                return Ok(Cut::Done);
            }
            if self.fails_at == Some(*next) {
                return Err(Error::corrupt(format!("number {next}")));
            }
            if self.other_at == Some(*next) {
                return Ok(Cut::Other("no walk"));
            }
            out.push(*next, deadline);
            *next += 1;
        }
        Ok(if *next == self.upto { Cut::Done } else { Cut::Again })
    }

    fn now(&self) -> SystemTime {
        crate::Clock::now(&*self.clock)
    }

    fn failed(&self, error: Error) -> Error {
        error.within("numbers")
    }

    fn closed(&self) -> Error {
        Error::closed("numbers: the store closed")
    }
}

struct Fixture {
    store: Store,
    clock: Arc<TestClock>,
    seen: Arc<Seen>,
    // Last: fields drop in order, and Windows removes no file the store still holds.
    _dir: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock::new(UNIX_EPOCH + Duration::from_secs(1_791_547_200)));
    let options = Options { clock: Some(clock.clone()), background: false, ..Options::default() };
    let store = Store::open(dir.path(), options).unwrap();
    Fixture { store, clock, seen: Arc::default(), _dir: dir }
}

impl Fixture {
    fn numbers(&self, upto: u32, a_snapshot: u32) -> Numbers {
        let (clock, seen) = (Arc::clone(&self.clock), Arc::clone(&self.seen));
        Numbers { upto, a_snapshot, fails_at: None, other_at: None, clock, seen }
    }

    fn walk(&self, numbers: Numbers) -> (Walk<Numbers>, Reader<Numbers>) {
        Walk::of(numbers, Pool::of(&self.store).unwrap())
    }

    fn snapshots(&self) -> usize {
        self.seen.snapshots.load(Ordering::SeqCst)
    }
}

fn until(done: impl Fn() -> bool, what: &str) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Every part the walk gives, and how it ended.
fn taken(walk: &Walk<Numbers>) -> (Vec<u32>, End<&'static str>) {
    let mut parts = Vec::new();
    loop {
        match walk.wait() {
            Taken::Part(part) => parts.push(part),
            Taken::End(end) => return (parts, end),
            Taken::Pending => panic!("a wait gives a part or the end"),
        }
    }
}

#[test]
fn a_walk_gives_every_part_once_in_order_a_snapshot_after_another() {
    let fixture = fixture();
    let (walk, reader) = fixture.walk(fixture.numbers(10, 1));
    reader.spawn();
    let (parts, end) = taken(&walk);
    assert_eq!(parts, (0..10).collect::<Vec<_>>());
    assert!(matches!(end, End::Done), "{end:?}");
    assert_eq!(fixture.snapshots(), 10, "a snapshot a number, each from where the one before stood");
    assert!(matches!(walk.wait(), Taken::End(End::Done)), "an end taken stays an end");
}

#[test]
fn a_reader_waits_with_its_parts_ahead_and_reads_on_only_once_the_program_takes_one() {
    let fixture = fixture();
    let (walk, reader) = fixture.walk(fixture.numbers(40, 20));
    reader.spawn();
    until(|| walk.queued() == AHEAD, "the reader waits for room");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!((walk.queued(), fixture.snapshots()), (AHEAD, 1), "no part past those ahead, however long it waits");

    // its snapshot's time passes: the part it held goes in, and the walk stands where it reads on
    fixture.clock.advance(BOUND + Duration::from_secs(1));
    until(|| walk.resuming(), "the snapshot ends past its time");
    assert_eq!(fixture.snapshots(), 1, "no snapshot is begun where the program has no room for a part");

    let (parts, end) = taken(&walk);
    assert_eq!(parts, (0..40).collect::<Vec<_>>(), "each once, in order, across the snapshots");
    assert!(matches!(end, End::Done), "{end:?}");
    assert!(fixture.snapshots() >= 2);
}

#[test]
fn a_reader_takes_its_turn_on_the_pool_after_each_snapshot() {
    let fixture = fixture();
    let (walk, reader) = fixture.walk(fixture.numbers(3, 1));
    // run here, as the wire runs a walk's first snapshot on the thread that asked
    reader.run();
    // No count of snapshots here: the pool may have taken the next already.
    let (parts, end) = taken(&walk);
    assert_eq!(parts, [0, 1, 2]);
    assert!(matches!(end, End::Done), "{end:?}");
    let threads = fixture.seen.threads.lock().unwrap();
    assert_eq!(threads[0], std::thread::current().id(), "one snapshot on the thread that ran it");
    assert_eq!(threads.len(), 3, "a snapshot a part");
    assert!(threads[1..].iter().all(|thread| *thread != threads[0]), "the snapshots after it ran on the pool");
}

#[test]
fn a_walk_dropped_stops_its_reader_and_lets_go_what_it_read_ahead() {
    let fixture = fixture();
    let (walk, reader) = fixture.walk(fixture.numbers(1000, 1000));
    reader.spawn();
    until(|| walk.queued() == AHEAD, "the reader waits for room");
    drop(walk);
    until(|| fixture.seen.left.load(Ordering::SeqCst) == 1, "the reader finds its program gone");
    assert_eq!(fixture.snapshots(), 1);
}

#[test]
fn a_walk_ends_as_its_read_fails_or_turns_out_no_walk_after_the_parts_before() {
    let fixture = fixture();
    let (walk, reader) = fixture.walk(Numbers { fails_at: Some(3), ..fixture.numbers(10, 2) });
    reader.spawn();
    let (parts, end) = taken(&walk);
    assert_eq!(parts, [0, 1, 2], "the parts read before it come first");
    let End::Failed(error) = end else { panic!("{end:?}") };
    assert_eq!(error.kind(), ErrorKind::Corrupt);
    assert!(error.to_string().starts_with("numbers: "), "named by its read: {error}");

    let (walk, reader) = fixture.walk(Numbers { other_at: Some(0), ..fixture.numbers(10, 2) });
    reader.spawn();
    let (parts, end) = taken(&walk);
    assert!(parts.is_empty());
    assert!(matches!(end, End::Other("no walk")), "{end:?}");
}

#[test]
fn a_walk_whose_store_closed_before_its_reader_ran_ends_closed() {
    let fixture = fixture();
    let (walk, reader) = fixture.walk(fixture.numbers(10, 2));
    fixture.store.close().unwrap();
    reader.spawn();
    let (parts, end) = taken(&walk);
    assert!(parts.is_empty());
    let End::Failed(error) = end else { panic!("{end:?}") };
    assert_eq!(error.kind(), ErrorKind::Closed, "{error}");
    assert_eq!(fixture.snapshots(), 0, "the pool dropped it unrun");
}
