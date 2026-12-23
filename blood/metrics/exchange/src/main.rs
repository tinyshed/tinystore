//! The Rust side of the exchange: the same samples and questions as
//! steps.blood.in makes, on a store of its own or on one somebody else wrote.
//!
//!     metrics-exchange write DIR ROUND...    adds these rounds of samples
//!     metrics-exchange answers DIR ROUND     prints what reads answer after it

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tinystore::metrics::{Aggregate, Op, Series, maintain};
use tinystore::{Durability, Options, Result, Store, TestClock, unix_millis};

const START: i64 = 1_800_000_000_000;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const SERIES: u64 = 32;
/// The last round stays in the heads until somebody else packs it.
const UNPACKED: i64 = 2;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rounds: Vec<i64> = args[2..].iter().map(|round| round.parse().unwrap()).collect();
    let clock = Arc::new(TestClock::new(time(end_of(rounds[0]))));
    let options = Options {
        background: false,
        durability: Some(Durability::Os),
        clock: Some(Arc::clone(&clock) as Arc<dyn tinystore::Clock>),
        ..Options::default()
    };
    let store = Store::open(&args[1], options)?;
    if args[0] == "answers" {
        answers(&store, end_of(rounds[0]))?;
        return store.close();
    }
    for round in rounds {
        clock.set(time(end_of(round)))?;
        write(&store, round)?;
        if round != UNPACKED {
            maintain(&store)?;
        }
    }
    store.close()
}

fn end_of(round: i64) -> i64 {
    START + round * 12 * DAY
}

fn time(millis: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(millis as u64)
}

fn write(store: &Store, round: i64) -> Result<()> {
    let mut random = Random(round as u64);
    let all: Vec<Vec<(i64, f64)>> = (0..SERIES).map(|n| samples(&mut random, n, end_of(round))).collect();
    for part in 0..3 {
        let batch: Vec<Series> = all
            .iter()
            .enumerate()
            .map(|(n, samples)| {
                let mut series = empty(n as u64);
                let cut = |part: usize| samples.len() * part / 3;
                series.extend(samples[cut(part)..cut(part + 1)].iter().map(|(at, value)| (time(*at), *value)));
                series
            })
            .collect();
        // Rust gives the new series of one call their ids in any order, so the
        // first samples of each go in alone.
        if part == 0 {
            batch.iter().try_for_each(|one| store.metrics()?.ingest(std::slice::from_ref(one)))?;
        } else {
            store.metrics()?.ingest(&batch)?;
        }
    }
    Ok(())
}

fn empty(n: u64) -> Series {
    let name = format!("m{}", n % 8);
    let series = if n % 8 == 2 { Series::counter(name) } else { Series::gauge(name) };
    let series = series.label("times", (n / 8).to_string()).label("zone", (n % 3).to_string());
    if n % 8 == 4 { series.keep(Duration::from_secs(11 * 86_400)) } else { series }
}

fn samples(random: &mut Random, n: u64, end: i64) -> Vec<(i64, f64)> {
    let times = n / 8;
    let count = if times == 2 { 250 } else { 3000 };
    let gaps: Vec<i64> = (0..count)
        .map(|_| match times {
            0 => 15_000,
            1 => 15_000 + random.below(200) as i64,
            2 => HOUR,
            _ => 1 + random.below(40) as i64,
        })
        .collect();
    let mut at = end - gaps.iter().sum::<i64>();
    let mut walk = 0.0;
    let mut samples = Vec::new();
    for (i, gap) in gaps.into_iter().enumerate() {
        at += gap;
        let value = match n % 8 {
            0 => random.below(1000) as f64 / 10.0,
            1 => i as f64 * 0.25,
            2 => ((i % 700) * 15) as f64,
            3 => f64::from_bits(random.next()),
            4 => 42.5,
            5 => (random.below(2001) as f64 - 1000.0) / 7.0,
            6 => {
                walk += random.below(11) as f64 - 5.0;
                walk
            }
            _ if random.below(50) == 0 => f64::NAN,
            _ => random.below(100_000) as f64 / 100.0,
        };
        samples.push((at, value));
    }
    samples
}

fn answers(store: &Store, now: i64) -> Result<()> {
    let mut random = Random(99);
    let stats = store.metrics()?;
    for n in 0..8 {
        let name = format!("m{n}");
        for series in stats.query().name(&name).read()?.series {
            let mut hash = Hash(0);
            for sample in series.samples() {
                hash.add(unix_millis(sample.at) as u64);
                hash.add(sample.value.to_bits());
            }
            println!("{name} {} read {} {}", told(series.labels().iter()), series.samples().len(), hash.0);
        }
        for latest in stats.query().name(&name).latest()? {
            let labels = told(latest.labels.iter());
            println!("{name} {labels} latest {} {}", unix_millis(latest.at), latest.value.to_bits());
        }
        if n == 3 {
            continue;
        }
        let ops: &[(&str, Op)] = if n == 2 {
            &[("count", Op::Count), ("increase", Op::Increase), ("rate", Op::Rate), ("first", Op::First), ("last", Op::Last)]
        } else {
            &[
                ("count", Op::Count),
                ("sum", Op::Sum),
                ("avg", Op::Avg),
                ("min", Op::Min),
                ("max", Op::Max),
                ("delta", Op::Delta),
                ("first", Op::First),
                ("last", Op::Last),
            ]
        };
        for every in [0, DAY, HOUR, 7 * MINUTE] {
            let from = now - 32 * DAY + random.below(30 * 86_400_000) as i64;
            let to = from + random.below(12 * 86_400_000) as i64;
            for whole in [true, false] {
                for (op_name, op) in ops {
                    let mut query = stats.query().name(&name).by(&["zone"]).skip_nan();
                    if every > 0 {
                        query = query.every(Duration::from_millis(every as u64));
                    }
                    if !whole {
                        query = query.from(time(from)).to(time(to));
                    }
                    for group in query.aggregate(*op)?.groups {
                        println!("{name} {every} {whole} {op_name} {}", group_line(&group));
                    }
                }
            }
        }
    }
    Ok(())
}

fn group_line(group: &Aggregate) -> String {
    let mut hash = Hash(0);
    for bucket in &group.buckets {
        hash.add(unix_millis(bucket.at) as u64);
        hash.add(bucket.value.exact().unwrap().to_bits());
        hash.add(bucket.samples);
        hash.add(bucket.resets);
        hash.add(bucket.skipped);
        hash.add(u64::from(bucket.gap) * 2 + u64::from(bucket.partial));
    }
    let first = group.buckets[0].value.exact().unwrap();
    format!("{} {} {} {}", told(group.labels.iter()), group.buckets.len(), first.to_bits(), hash.0)
}

fn told<'a>(labels: impl Iterator<Item = (&'a String, &'a String)>) -> String {
    labels.map(|(label, value)| format!("{label}={value}")).collect::<Vec<_>>().join(",")
}

/// One number for many, so that the answers stay readable.
struct Hash(u64);

impl Hash {
    fn add(&mut self, value: u64) {
        self.0 = (self.0 ^ value).wrapping_mul(0x0000_0100_0000_01b3).rotate_left(23);
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}
