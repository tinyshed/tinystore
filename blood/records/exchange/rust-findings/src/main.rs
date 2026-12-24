//! Shows on the unmodified crate what the review found, see `run.sh`.
use std::collections::BTreeMap;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tinystore::records::{NewEvent, maintain};
use tinystore::{Clock, Options, Store, TestClock};

const HOUR: Duration = Duration::from_secs(3600);
const DAY: Duration = Duration::from_secs(86_400);

struct Home {
    dir: String,
    clock: Arc<TestClock>,
    store: Store,
}

fn open(dir: &str, clock: &Arc<TestClock>) -> Store {
    let options = Options { clock: Some(clock.clone()), background: false, ..Options::default() };
    Store::open(dir, options).unwrap()
}

fn home(name: &str) -> Home {
    let dir = format!("/tmp/rust-findings-{name}");
    let _ = std::fs::remove_dir_all(&dir);
    let clock = Arc::new(TestClock::new(UNIX_EPOCH + Duration::from_secs(1_800_000_000)));
    let store = open(&dir, &clock);
    Home { dir, clock, store }
}

/// What SQLite's own command line says about the file.
fn sql(dir: &str, statement: &str) -> String {
    let output = Command::new("sqlite3").args([&format!("{dir}/records.db"), statement]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn main() {
    before_1970();
    deleted_and_expired();
    full_last_page();
    unmerged_after_a_crash();
    append_while_a_pack_ends();
}

fn before_1970() {
    println!("5. an event from before 1970");
    let Home { store, clock, .. } = home("5");
    let ages = store.events("ages").keep(DAY * 36_500).open().unwrap();
    let appended = ages.append_all([NewEvent::new("early").at(UNIX_EPOCH - Duration::from_secs(1))]);
    println!("   append: {appended:?}");
    println!("   list:   {:?}", ages.list().page().map(|page| page.events.len()));
    clock.advance(HOUR);
    println!("   pack:   {:?}", maintain(&store));
}

fn deleted_and_expired() {
    println!("6. a segment whose events were all deleted, past what its stream keeps");
    let Home { store, clock, dir } = home("6");
    let api = store.events("api").keep(DAY).open().unwrap();
    api.append_all([NewEvent::new("push").id("a").fields(&BTreeMap::from([("user", 1)]))]).unwrap();
    clock.advance(HOUR);
    maintain(&store).unwrap();
    println!("   deleted: {}", api.list().filter("user", &1).delete().unwrap());
    clock.advance(DAY * 100);
    println!("   100 days later: {:?}", maintain(&store).unwrap());
    let again = api.append_all([NewEvent::new("push").id("a")]).unwrap();
    println!("   events written when its id comes again: {again}");
    println!("   segments: {}, ids: {}", sql(&dir, "select count(*) from segments"), sql(&dir, "select count(*) from event_ids"));
}

fn full_last_page() {
    println!("7. a last page that is full");
    let Home { store, clock, .. } = home("7");
    let api = store.events("api").open().unwrap();
    for name in ["a", "a", "a", "a", "b"] {
        clock.advance(Duration::from_secs(1));
        api.append_all([NewEvent::new(name)]).unwrap();
    }
    let page = api.list().names(["a"]).limit(4).page().unwrap();
    let next = page.next.clone().map(|next| api.list().names(["a"]).limit(4).after(&next).page().unwrap());
    println!("   first: {} events, next: {}", page.events.len(), page.next.is_some());
    println!("   then:  {:?}", next.map(|page| (page.events.len(), page.next)));
}

fn unmerged_after_a_crash() {
    println!("10. four small segments that a crash left unmerged");
    let Home { store, clock, dir } = home("10");
    let append = |store: &Store, name: &str| store.events("api").open().unwrap().append_all([NewEvent::new(name)]).unwrap();
    for round in 0..3 {
        append(&store, &round.to_string());
        clock.advance(HOUR);
        maintain(&store).unwrap();
    }
    // Three segments that look too heavy to merge while the fourth is packed.
    // Afterwards the file is as if the program had ended between the two.
    let weights = sql(&dir, "select max(weight) from segments");
    store.close().unwrap();
    sql(&dir, "update segments set weight = 3000000");
    let store = open(&dir, &clock);
    append(&store, "3");
    clock.advance(HOUR);
    println!("   pack:   {:?}", maintain(&store).unwrap());
    store.close().unwrap();
    sql(&dir, &format!("update segments set weight = {weights}"));
    let store = open(&dir, &clock);
    for _ in 0..3 {
        clock.advance(HOUR);
        println!("   later:  {:?}", maintain(&store).unwrap());
    }
    println!("   segments that hold events: {}", sql(&dir, "select count(*) from segments where holder is null"));
}

/// One pass packs two hundred streams while another thread appends once to each,
/// in an order of its own. Two more writers keep the file busy, so that an append
/// and a pack of one stream now and then share a commit.
fn append_while_a_pack_ends() {
    println!("11. an append while a pack ends");
    let Home { store, clock, dir } = home("11");
    const STREAMS: u64 = 200;
    const ROUNDS: u64 = 60;
    let streams: Vec<_> = (0..STREAMS).map(|n| store.events(&format!("s{n}")).open().unwrap()).collect();
    let (mut wrong, mut right) = (0, 0);
    for round in 0..ROUNDS {
        streams.iter().for_each(|stream| drop(stream.append_all([NewEvent::new("old")]).unwrap()));
        clock.advance(HOUR);
        let now: SystemTime = clock.now();
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            for other in 0..2 {
                let (store, done) = (&store, &done);
                scope.spawn(move || {
                    let others = store.events(&format!("z{other}")).open().unwrap();
                    while !done.load(Ordering::Acquire) {
                        others.append_all([NewEvent::new("busy")]).unwrap();
                    }
                });
            }
            scope.spawn(|| {
                // 200 and 77 have no common divisor, so every stream comes once
                for n in 0..STREAMS {
                    let stream = &streams[((n * 77 + round) % STREAMS) as usize];
                    stream.append_all([NewEvent::new("now").at(now)]).unwrap();
                }
            });
            maintain(&store).unwrap();
            done.store(true, Ordering::Release);
        });
        // a minute behind, so it is late where the event of now still waits
        let behind = || NewEvent::new("behind").at(now - Duration::from_secs(60));
        streams.iter().for_each(|stream| drop(stream.append_all([behind()]).unwrap()));
        let ours = "stream in (select id from streams where name like 's%')";
        wrong += sql(&dir, &format!("select count(*) from (select stream from heads where late = 0 and {ours}
            group by stream having max(last_at) - min(first_at) = 60000000000)")).parse::<u64>().unwrap();
        right += sql(&dir, &format!("select count(*) from heads where late = 1 and {ours}")).parse::<u64>().unwrap();
        // pack all of it before the next round
        clock.advance(HOUR);
        maintain(&store).unwrap();
    }
    println!("   an event a minute late waits with one on time: {wrong} times");
    println!("   it waits apart, as it should: {right} times");
}
