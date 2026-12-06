//! What a day by the hour costs to read and what the samples cost on disk:
//! 600 counters, a sample a minute for two days, as ramps or as noisy counts.
use std::time::{Duration, Instant, SystemTime};

use tinystore::metrics::{Op, Series};
use tinystore::{Options, Store};

const SERIES: usize = 600;
const MINUTES: u64 = 2 * 24 * 60;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let noisy = std::env::args().nth(1).as_deref() == Some("noisy");
    let dir = std::env::temp_dir().join(format!("ts-metrics-day-{}-{}", if noisy { "noisy" } else { "ramp" }, std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let holder = Store::open(&dir, Options::default())?;
    let metrics = holder.metrics()?;
    // whole hours, so that the two runs cut their blocks alike
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_secs() / 3600 * 3600;
    let start = SystemTime::UNIX_EPOCH + Duration::from_secs(now - MINUTES * 60);
    let mut totals = vec![0u64; SERIES];
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    for hour in 0..MINUTES / 60 {
        let mut batch = Vec::with_capacity(SERIES);
        for series in 0..SERIES {
            let mut one = Series::counter("bytes_total")
                .label("node", format!("node{}", series % 3))
                .label("domain", format!("domain{}.example", series / 3));
            for minute in hour * 60..(hour + 1) * 60 {
                let at = start + Duration::from_secs(minute * 60 + series as u64 % 60);
                let value = if noisy {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    totals[series] += seed % 5000;
                    totals[series]
                } else {
                    minute * (series as u64 % 7 + 1)
                };
                one = one.sample(at, value as f64);
            }
            batch.push(one);
        }
        metrics.ingest(&batch)?;
    }
    loop {
        let packed = tinystore::metrics::maintain(&holder)?;
        if packed.packed == 0 {
            break;
        }
    }
    let day = Duration::from_secs(24 * 3600);
    let hour = Duration::from_secs(3600);
    let reads = [
        ("day, one number, increase", metrics.query().name("bytes_total").since(day), Op::Increase),
        ("day by hour, increase", metrics.query().name("bytes_total").since(day).every(hour), Op::Increase),
        ("day by 4 hours, increase", metrics.query().name("bytes_total").since(day).every(4 * hour), Op::Increase),
        ("day by 5 min, increase", metrics.query().name("bytes_total").since(day).every(hour / 12), Op::Increase),
    ];
    for (what, query, op) in reads {
        let plan = query.explain(op)?;
        let mut took = Vec::new();
        for _ in 0..15 {
            let begun = Instant::now();
            let answer = query.aggregate(op)?;
            took.push(begun.elapsed());
            std::hint::black_box(answer);
        }
        took.sort();
        println!("{what:28} {:>6.1} ms  decoded {:>7}", took[took.len() / 2].as_secs_f64() * 1000.0, plan.decoded);
    }
    drop(metrics);
    holder.close()?;
    println!("{}", dir.display());
    Ok(())
}
