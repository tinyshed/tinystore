//! Times one aggregate of the VPN dump, split by labels and merged, a page at a time.
use std::time::{Duration, Instant, UNIX_EPOCH};

use tinystore::metrics::Op;
use tinystore::{Options, Store};

fn main() -> tinystore::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let dir = &args[1];
    let days: u64 = args.get(2).and_then(|d| d.parse().ok()).unwrap_or(7);
    let node = args.get(3).cloned();
    let store = Store::open(dir, Options { background: false, ..Options::default() })?;
    let stats = store.metrics()?;
    // the data ends 2026-12-06 10:14 UTC
    let to = UNIX_EPOCH + Duration::from_secs(1_796_552_100);
    let from = to - Duration::from_secs(days * 86_400);
    for by in [vec!["domain", "node"], vec!["category"], vec![]] {
        for limit in [Some(1000usize), Some(100_000), None] {
            let mut query = stats
                .query()
                .name("vpn_bytes_down_total")
                .from(from)
                .to(to)
                .every(Duration::from_secs(3600))
                .by(&by);
            if let Some(node) = &node {
                query = query.filter("node", node.as_str());
            }
            if let Some(limit) = limit {
                query = query.limit(limit);
            }
            let started = Instant::now();
            let (mut pages, mut groups, mut buckets, mut total) = (0, 0, 0usize, 0.0f64);
            let mut after: Option<String> = None;
            let outcome = loop {
                let asked = match &after {
                    Some(next) => query.clone().after(next),
                    None => query.clone(),
                };
                let page = match asked.aggregate(Op::Increase) {
                    Ok(page) => page,
                    Err(error) => break Err(error),
                };
                pages += 1;
                for group in &page.groups {
                    groups += usize::from(!group.more);
                    buckets += group.buckets.len();
                    total += group.buckets.iter().filter_map(|b| b.value.exact()).sum::<f64>();
                }
                match page.next {
                    Some(next) => after = Some(next),
                    None => break Ok(()),
                }
            };
            let took = started.elapsed().as_secs_f64();
            let by = if by.is_empty() { "-".to_owned() } else { by.join(",") };
            match outcome {
                Ok(()) => println!(
                    "by={by:12} limit={limit:?} {took:8.3}s pages={pages} groups={groups} buckets={buckets} total={:.1} GB",
                    total / 1e9
                ),
                Err(error) => println!("by={by:12} limit={limit:?} {took:8.3}s after {pages} pages: ERROR {error}"),
            }
        }
    }
    Ok(())
}
