//! The Rust side of the exchange, see `run.sh`.
//!
//!     records-exchange write DIR ROUNDS   a store with everything an event may have
//!     records-exchange events DIR         prints every event
//!     records-exchange answers DIR        and what counting them answers
//!     records-exchange more DIR           appends and packs some more
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tinystore::records::{Level, List, NewEvent, Not, Prefix, SpanId, TraceId, maintain};
use tinystore::{Options, Store, TestClock, unix_nanos};

const START: Duration = Duration::from_millis(1_800_000_000_000);
const HOUR: Duration = Duration::from_secs(3600);

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let command = args[1].as_str();
    let begin = if command == "write" { START - HOUR * 48 } else { START + HOUR * 24 * 30 };
    let clock = Arc::new(TestClock::new(UNIX_EPOCH + begin));
    let options = Options { clock: Some(clock.clone()), background: false, ..Options::default() };
    let store = Store::open(&args[2], options).unwrap();
    match command {
        "write" => write(&store, &clock, args[3].parse().unwrap()),
        "events" => print_events(&store),
        "more" => go_on(&store, &clock),
        _ => {
            print_events(&store);
            print_counts(&store);
        }
    }
    assert!(store.all_events().unwrap().damaged().unwrap().is_empty());
}

fn go_on(store: &Store, clock: &TestClock) {
    let api = store.events("api").open().unwrap();
    for round in 0..6 {
        let at = |n: u64| UNIX_EPOCH + START + Duration::from_secs(n);
        let more = (round * 100..round * 100 + 100).map(|n| {
            NewEvent::new("more").at(at(n)).message("one more").fields(&serde_json::json!({ "user": n % 6 }))
        });
        api.append_all(more).unwrap();
        clock.advance(HOUR);
        maintain(store).unwrap();
    }
}

fn print_counts(store: &Store) {
    let all = || store.all_events().unwrap().list();
    let ago = |hours: u32| UNIX_EPOCH + START - HOUR * hours;
    let asked: [List; 11] = [
        all(),
        all().min_level(Level::of(4)),
        all().names(["request", "log"]),
        all().filter("user", &3),
        all().filter("user", &[1, 2]),
        all().filter("user", Not(1)),
        all().filter("route", Prefix("/p/1")),
        all().search("SIGNED"),
        all().search("é"),
        all().filter("user", &2).min_level(Level::of(0)),
        all().from(ago(40)).to(ago(30)),
    ];
    for (n, list) in asked.iter().enumerate() {
        println!("count {n}: {}", list.count().unwrap());
    }
    for key in ["stream", "name", "level", "message", "host", "user", "route", "ok", "none", "big", "nowhere"] {
        for list in [all(), all().min_level(Level::of(4))] {
            let tops = list.top(key).unwrap();
            let tops: Vec<String> = tops.iter().map(|top| format!("{} {}", top.value, top.count)).collect();
            println!("top {key}: {}", tops.join(", "));
        }
    }
}

struct Dice(u64);
impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % sides
    }
}

fn write(store: &Store, clock: &TestClock, rounds: u64) {
    let mut dice = Dice(1);
    for round in 0..rounds {
        for name in ["api", "web", "audit"] {
            let stream = store.events(name).keep(Duration::from_secs(365 * 86400)).open().unwrap();
            let events = if round == 7 { rounds * rounds * 2 } else { dice.roll(60) + 1 };
            let now = tinystore::Clock::now(clock);
            stream.append_all((0..events).map(|n| event(&mut dice, now, name, round, n))).unwrap();
        }
        clock.advance(Duration::from_secs(600 + dice.roll(3000)));
        maintain(store).unwrap();
    }
    // which leaves holes in blocks
    assert!(store.events("api").open().unwrap().list().filter("user", &1).delete().unwrap() > 0);
}

fn event(dice: &mut Dice, now: SystemTime, stream: &str, round: u64, n: u64) -> NewEvent {
    let at = now - Duration::from_millis(dice.roll(400) * if dice.roll(10) == 0 { 1000 } else { 10 });
    let ns = unix_nanos(at);
    let hex: String = (0..16).map(|_| format!("{:02x}", dice.roll(256))).collect();
    let shape = dice.roll(6);
    let user = dice.roll(6);
    let fields = match shape {
        0 => format!(r#"{{"user":{user},"ms":{},"route":"/p/{}"}}"#, dice.roll(5000), dice.roll(9)),
        1 => format!(r#"{{"user":{user},"ratio":{}.{}0,"big":9007199254740993{},"ok":{}}}"#, dice.roll(9), dice.roll(99), dice.roll(10), dice.roll(2) == 0),
        2 => format!(r#"{{"trace":"{hex}","request":"{}-{}-4{}-a{}-{}","none":null}}"#, &hex[..8], &hex[8..12], &hex[13..16], &hex[17..20], &hex[20..32]),
        3 => format!(r#"{{"deep":{{"a":[1,2,{{"b":"é\u00e9\n"}}]}},"user":"{user}","user":{user}}}"#),
        4 => format!(r#"{{"seen":"{}","unix":{},"text":"line {n} of a longer text that repeats a little"}}"#, stamp(ns), ns / 1_000_000_000),
        _ => "{}".to_owned(),
    };
    let fields: Box<serde_json::value::RawValue> = serde_json::value::RawValue::from_string(fields).unwrap();
    let mut event = NewEvent::new(["request", "log", "signed.in", "café"][dice.roll(4) as usize]).at(at).fields(&fields);
    if dice.roll(2) == 0 {
        event = event.level(Level::of([-8, -4, 0, 4, 8, 12, 17][dice.roll(7) as usize]));
    }
    if dice.roll(2) == 0 {
        event = event.message(&match dice.roll(4) {
            0 => format!("{} INFO started in {}ms", stamp(ns), dice.roll(100)),
            1 => "slow request\n\tat main".to_owned(),
            2 => String::new(),
            _ => format!("user {user} signed in"),
        });
    }
    if dice.roll(3) == 0 {
        event = event.id(format!("{stream}-{round}-{n}"));
    }
    if dice.roll(3) == 0 {
        event = event.context(&serde_json::json!({ "host": format!("h{}", dice.roll(3)), "user": dice.roll(4) }));
    }
    if dice.roll(4) == 0 {
        event = event.trace(TraceId(std::array::from_fn(|_| dice.roll(256) as u8)), SpanId([n as u8; 8]));
    }
    event
}

/// The time as programs print it.
fn stamp(ns: i64) -> String {
    let (days, rest) = (ns / 86_400_000_000_000, ns % 86_400_000_000_000);
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    let ms = rest / 1_000_000;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

fn print_events(store: &Store) {
    for event in store.all_events().unwrap().list().all() {
        let event = event.unwrap();
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let pairs = |fields: &tinystore::records::Fields| fields.iter().map(|(k, v)| format!("{k}={v};")).collect::<String>();
        println!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            event.stream,
            unix_nanos(event.at),
            event.name,
            event.id.as_deref().unwrap_or("-"),
            event.level.map_or("-".to_owned(), |level| level.number().to_string()),
            event.message.as_deref().map_or("-".to_owned(), |text| text.replace('\n', "~")),
            pairs(&event.fields),
            pairs(&event.context),
            event.trace_id.map_or("-".to_owned(), |id| hex(&id.0)),
            event.span_id.map_or("-".to_owned(), |id| hex(&id.0)),
        );
    }
}
