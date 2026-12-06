//! What an aggregate reads on its walk: what it answers, whatever lies
//! beside it and whatever the pages before it read.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::Cost;
use crate::metrics::fixture::{Fixture, HOUR, MINUTE, SECOND, fixture};
use crate::metrics::{Op, Query, Series, maintain};

/// `hosts` counters of one name, each a sample every 15 seconds over `hours`
/// that end an hour ago, packed but for the newest of each, which wait in
/// its head; and where the first head begins.
fn packed(f: &Fixture, hosts: u32, hours: u32) -> SystemTime {
    let first = f.now() - HOUR * (hours + 1);
    let series: Vec<Series> = (0..hosts)
        .map(|host| {
            let mut series = Series::counter("requests_total").label("host", host);
            series.extend((0..hours * 240).map(|index| (first + 15 * SECOND * index, f64::from(index * (host + 1)))));
            series
        })
        .collect();
    f.metrics().ingest(&series).unwrap();
    maintain(&f.store).unwrap();
    let head = f.value("select min(head_start) from series_state where head_count > 0");
    assert!(f.rows("groups") >= i64::from(hosts) && head > 0, "blocks, and a head after them");
    UNIX_EPOCH + Duration::from_millis(head as u64)
}

/// What each page of an aggregate read, in pages of `limit`, and the buckets
/// they held together.
fn pages(query: &Query, op: Op, limit: usize) -> (Vec<Cost>, usize) {
    let paged = query.clone().limit(limit);
    let (mut costs, mut buckets, mut after) = (Vec::new(), 0, None::<String>);
    loop {
        let asked = after.as_ref().map_or_else(|| paged.clone(), |next| paged.clone().after(next));
        let (groups, next, cost) = asked.aggregate_costing(op).unwrap();
        buckets += groups.iter().map(|group| group.buckets.len()).sum::<usize>();
        costs.push(cost);
        match next {
            Some(next) => after = Some(next),
            None => return (costs, buckets),
        }
    }
}

// contract: MET-17
#[test]
fn a_page_reads_what_it_answers_whatever_the_range_holds_and_whatever_the_pages_before_it_read() {
    let mut most_a_page = Vec::new();
    for hours in [3, 12] {
        let f = fixture();
        packed(&f, 4, hours);
        let query = f.metrics().query().name("requests_total").since(HOUR * (hours + 2)).every(MINUTE);
        let (whole, _, _) = query.aggregate_costing(Op::Increase).unwrap();
        let minutes = whole[0].buckets.len();
        assert_eq!(minutes, hours as usize * 60, "a bucket a minute of samples");
        let (costs, buckets) = pages(&query, Op::Increase, 10);
        assert_eq!((costs.len(), buckets), (minutes / 10, minutes), "every page full: no page ends at what it read");
        let decoded: Vec<usize> = costs.iter().map(|cost| cost.decoded).collect();
        let most = *decoded.iter().max().unwrap();
        assert!(decoded.iter().all(|page| *page > 0), "{decoded:?}");
        // a page of ten minutes and the minute after it cut two blocks of an hour at most, of each series
        assert!(most <= 4 * 2 * 240, "a page decodes the blocks its stretch cuts, and no more: {decoded:?}");
        most_a_page.push(most);
    }
    assert_eq!(most_a_page[0], most_a_page[1], "what a page reads is its stretch's, not its range's");
}

// contract: MET-20
#[test]
fn a_page_of_one_group_reads_each_series_once_however_many_they_are() {
    let mut decoded_a_series = Vec::new();
    for hosts in [4, 16] {
        let f = fixture();
        packed(&f, hosts, 3);
        let query = f.metrics().query().name("requests_total").since(5 * HOUR).every(10 * MINUTE);
        let (whole, _, whole_cost) = query.aggregate_costing(Op::Increase).unwrap();
        assert_eq!((whole.len(), whole[0].buckets.len()), (1, 18));
        let (costs, buckets) = pages(&query, Op::Increase, 100);
        assert_eq!((costs.len(), buckets), (1, 18), "one page holds the group, whatever its series");
        assert_eq!(costs[0], whole_cost, "and reads what the call without pages reads");
        assert_eq!(costs[0].read, hosts as usize, "each series once");
        decoded_a_series.push(costs[0].decoded / hosts as usize);
    }
    assert_eq!(decoded_a_series[0], decoded_a_series[1], "what a group costs grows with its series, and no faster");
}

// contract: MET-06
#[test]
fn a_series_whose_blocks_lie_whole_in_their_buckets_is_answered_with_no_sample_read() {
    for hosts in [4, 16] {
        let f = fixture();
        let head = packed(&f, hosts, 3);
        let blocks = f.metrics().query().name("requests_total").from(f.now() - Duration::from_hours(24)).to(head);
        let (whole, _, cost) = blocks.aggregate_costing(Op::Increase).unwrap();
        assert!(whole[0].buckets[0].samples > u64::from(hosts) * 240, "{:?}", whole[0].buckets[0]);
        let from_rows = Cost { kept: hosts as usize, snapshots: 1, ..Cost::default() };
        assert_eq!(cost, from_rows, "every block from its summary: no payload copied, no sample decoded");

        // a bucket's edge inside a block has the block decoded, and no other
        let (_, _, cut) = blocks.clone().every(45 * MINUTE).aggregate_costing(Op::Increase).unwrap();
        assert_eq!((cut.kept, cut.read), (0, hosts as usize));
        assert!(cut.decoded > 0 && cut.decoded <= hosts as usize * 720, "{cut:?}");
        // a statement a series cost a chart of a day a third of its time
        assert_eq!(cut.copies, 1, "the payloads of every series a snapshot reads, in one statement");
    }
}

// contract: MET-21
#[test]
fn a_page_passes_a_stretch_without_samples_by_its_rows_and_joins_no_more_than_it_answers() {
    let mut decoded = Vec::new();
    for days in [2, 20] {
        let f = fixture();
        packed(&f, 4, 3);
        // the range begins days before the first sample: thousands of empty minutes come first
        let query = f.metrics().query().name("requests_total").since(HOUR * 24 * days).every(MINUTE);
        let (costs, buckets) = pages(&query, Op::Increase, 10);
        assert_eq!((costs.len(), buckets), (18, 180), "every page full, the empty days on none");
        decoded.push(costs.iter().map(|cost| cost.decoded).collect::<Vec<_>>());
        assert!(costs.iter().all(|cost| cost.snapshots <= 2), "a stretch or two a page: {costs:?}");
    }
    assert_eq!(decoded[0], decoded[1], "what a page reads is its buckets', however long the empty stretch before");
}
