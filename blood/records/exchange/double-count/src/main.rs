//! Counts events while they are packed and merged. Nothing is appended
//! meanwhile, so every answer must be the same number.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, UNIX_EPOCH};
use tinystore::records::{Aggregate, NewEvent, maintain};
use tinystore::{Options, Store, TestClock};

const STREAMS: u64 = 24;
const EVENTS: u64 = 250;

fn main() {
    let mut seed = 1_u64;
    let mut word = move || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        seed
    };
    let words: usize = std::env::args().nth(1).map_or(40, |words| words.parse().unwrap());
    for run in 0..4 {
        let dir = format!("/tmp/double-count-{run}");
        let _ = std::fs::remove_dir_all(&dir);
        let clock = Arc::new(TestClock::new(UNIX_EPOCH + Duration::from_secs(1_800_000_000)));
        let options = Options { clock: Some(clock.clone()), background: false, ..Options::default() };
        let store = Store::open(&dir, options).unwrap();
        for round in 0..4 {
            for stream in 0..STREAMS {
                let events = store.events(&format!("s{stream}")).open().unwrap();
                let text: Vec<String> =
                    (0..EVENTS).map(|_| (0..words).map(|_| format!("{:016x}", word())).collect()).collect();
                events.append_all(text.iter().enumerate().map(|(n, text)| {
                    NewEvent::new("line").message(text).fields(&serde_json::json!({ "user": n % 7 }))
                })).unwrap();
            }
            clock.advance(Duration::from_secs(3601));
            if round < 3 { maintain(&store).unwrap(); }
        }
        let expected = 4 * STREAMS * EVENTS;
        let all = store.all_events().unwrap();
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let reader = scope.spawn(|| {
                let (mut reads, mut wrong) = (0, Vec::new());
                while !done.load(Ordering::Acquire) {
                    reads += 1;
                    match all.list().top("user") {
                        Ok(tops) => {
                            let sum: u64 = tops.iter().map(|top| top.count).sum();
                            if sum != expected { wrong.push(format!("top {sum}")); }
                        }
                        Err(error) => wrong.push(format!("top failed: {error}")),
                    }
                    match all.list().names(["line"]).aggregate(&Aggregate::new()) {
                        Ok(rows) => {
                            let sum: u64 = rows.iter().map(|row| row.count).sum();
                            if sum != expected { wrong.push(format!("aggregate {sum}")); }
                        }
                        Err(error) => wrong.push(format!("aggregate failed: {error}")),
                    }
                }
                (reads, wrong)
            });
            let did = maintain(&store).unwrap();
            done.store(true, Ordering::Release);
            let (reads, wrong) = reader.join().unwrap();
            println!("run {run}: {did:?}, {reads} rounds of reads, expected {expected}, wrong: {wrong:?}");
        });
        let after: u64 = all.list().top("user").unwrap().iter().map(|top| top.count).sum();
        println!("   at rest: {after}, listed {}", all.list().all().count());
    }
}
