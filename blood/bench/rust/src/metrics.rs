use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tinystore::metrics::{Op, Series};
use tinystore::{Result, Store};

use crate::data::Random;
use crate::measure::{More, Times, file_bytes};

const SERIES: usize = 100;
const SAMPLES: usize = 20_000;
const STEP: u64 = 10;
/// Every scene reads up to here, so both programs see the same samples.
const SPAN: Duration = Duration::from_secs(SAMPLES as u64 * STEP + 7200);

/// The first sample, on a full hour some two days ago.
fn first() -> SystemTime {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let from = now - SAMPLES as u64 * STEP;
    UNIX_EPOCH + Duration::from_secs(from - from % 3600)
}

fn value(series: usize, i: usize, random: &mut Random) -> f64 {
    let wave = 50.0 + 40.0 * (i as f64 / 500.0 + series as f64).sin() + random.pick(100) as f64 / 50.0;
    (wave * 100.0).round() / 100.0
}

pub fn ingest(store: &Store, dir: &Path) -> Result<()> {
    let stats = store.metrics()?;
    let from = first();
    let mut random = Random::new(42);
    let times = Times::start("metrics-ingest");
    times.repeat(SERIES * SAMPLES / 100, |call| {
        let (start, number) = (call / SERIES * 100, call % SERIES);
        let mut series = Series::gauge("load").label("host", number);
        for i in start..start + 100 {
            series = series.sample(from + Duration::from_secs(i as u64 * STEP), value(number, i, &mut random));
        }
        stats.ingest(&[series]).unwrap();
    });
    tinystore::metrics::maintain(store)?;
    times.print(Some(SERIES * SAMPLES), More { check: 0, file_bytes: file_bytes(dir, "metrics.db") });
    Ok(())
}

pub fn read(store: &Store) -> Result<()> {
    let stats = store.metrics()?;
    let mut random = Random::new(42);
    let mut samples = 0;
    let from = first() + Duration::from_secs(3600);
    let times = Times::start("metrics-read");
    times.repeat(200, |_| {
        let host = random.pick(SERIES as u64).to_string();
        let start = from + Duration::from_secs(random.pick(40) * 3600);
        let query = stats.query().name("load").filter("host", host.as_str());
        let page = query.from(start).to(start + Duration::from_secs(6 * 3600)).read().unwrap();
        samples += page.series.iter().map(|series| series.samples().len() as u64).sum::<u64>();
    });
    times.print(None, More { check: samples, ..More::default() });
    Ok(())
}

pub fn sum(store: &Store) -> Result<()> {
    let stats = store.metrics()?;
    let mut total = 0.0;
    let times = Times::start("metrics-sum");
    times.repeat(20, |_| {
        let query = stats.query().name("load").since(SPAN).every(Duration::from_secs(3600));
        let groups = query.aggregate(Op::Sum).unwrap().groups;
        let buckets = groups.iter().flat_map(|group| &group.buckets);
        total = buckets.filter_map(|bucket| bucket.value.exact()).sum();
    });
    times.print(None, More { check: total as u64, ..More::default() });
    Ok(())
}
