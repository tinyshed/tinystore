//! SPIKE: a count as it is against a count by the walk's stretches, on one stream.
use std::time::{Duration, Instant};

use tinystore::{Options, Store};

fn median<T>(run: impl Fn() -> tinystore::Result<T>) -> (f64, T) {
    let _ = run();
    let mut took: Vec<f64> = (0..5)
        .map(|_| {
            let started = Instant::now();
            let _ = run();
            started.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    took.sort_by(f64::total_cmp);
    (took[2], run().expect("the call"))
}

fn main() -> tinystore::Result<()> {
    let dir = std::env::args().nth(1).unwrap();
    let stream = std::env::args().nth(2).unwrap_or_else(|| "api".to_owned());
    let store = Store::open(&dir, Options { background: false, ..Options::default() })?;
    let events = store.events(&stream).open()?;
    println!("{:>8} {:>10} {:>10} {:>9} {:>7}  kept/read rows, bytes read, snapshots", "since", "as it is", "by walk", "events", "same");
    for (label, hours) in [("30d", 720), ("14d", 336), ("13d", 312), ("7d", 168), ("3d", 72), ("1d", 24), ("6h", 6), ("1h", 1)] {
        let span = Duration::from_secs(hours * 3600);
        let (old_ms, old) = median(|| events.list().since(span).count());
        let (new_ms, (new, counted)) = median(|| events.list().since(span).count_by_walk());
        println!(
            "{label:>8} {old_ms:>8.2}ms {new_ms:>8.2}ms {new:>9} {:>7}  {}/{} {} {}",
            old == new,
            counted[0],
            counted[1],
            counted[2],
            counted[3]
        );
    }
    Ok(())
}
