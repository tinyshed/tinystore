use std::time::{Duration, SystemTime};

use super::*;
use crate::ErrorKind;
use crate::Result;
use crate::metrics::fixture::{DAY, Fixture, HOUR, MINUTE, SECOND, fixture};
use crate::metrics::{AggregatePage, Query, Series, Value, maintain};

const WINDOW: Duration = Duration::from_mins(15);
const WEEK: Duration = Duration::from_hours(7 * 24);

/// A gauge of the call's time at `server`, a sample a minute from `first`.
fn calls(first: SystemTime, values: impl IntoIterator<Item = f64>) -> Series {
    let mut series = Series::gauge("call_ms").label("source", "server");
    series.extend(values.into_iter().zip(0_u32..).map(|(value, minute)| (first + MINUTE * minute, value)));
    series
}

fn compare(f: &Fixture, op: Op, window: Duration) -> Compare {
    f.metrics().query().name("call_ms").filter("source", "server").compare(op, window)
}

// contract: MET-33, MET-06
#[test]
fn the_usual_is_the_median_of_the_same_hours_of_the_days_before() {
    let f = fixture();
    let now = f.now();
    let mut series = Vec::new();
    for day in 1..=7_u32 {
        // the same quarter hour of each day, 310 to 370, and a spike six hours later
        let at = now - DAY * day - WINDOW;
        series.push(calls(at, (0..15).map(|_| 300.0 + 10.0 * f64::from(day))));
        series.push(calls(at + 6 * HOUR, (0..15).map(|_| 10_000.0)));
    }
    series.push(calls(now - WINDOW, (0..15).map(|_| 840.0)));
    for one in &series {
        f.metrics().ingest(std::slice::from_ref(one)).unwrap();
    }
    for packed in [false, true] {
        if packed {
            assert!(maintain(&f.store).unwrap().blocks > 0, "the days before are packed");
        }
        let now = compare(&f, Op::Percentile(50.0), WINDOW).against(WEEK).same_hour().run().unwrap();
        let expected =
            Compared { value: Some(840.0), usual: Some(340.0), ratio: Some(840.0 / 340.0), samples: 15, windows: 7 };
        assert_eq!(now, expected, "packed: {packed}");
        let avg = compare(&f, Op::Avg, WINDOW).against(WEEK).same_hour().run().unwrap();
        assert_eq!((avg.value, avg.usual), (Some(840.0), Some(340.0)), "a whole block answers from its summary");
    }
}

// contract: MET-33
#[test]
fn without_same_hour_every_window_before_counts_its_bounds_exact_and_an_empty_one_left_out() {
    let f = fixture();
    let now = f.now();
    let ingested = [
        // the newest window begins at now − 15m, which is its own and not the one before's,
        // and holds the call's own millisecond, as a read since 15m does
        calls(now - WINDOW, [50.0]),
        calls(now, [50.0]),
        calls(now - WINDOW - SECOND, [100.0]),
        // [now − 30m, now − 45m) is empty; then [now − 60m, now − 45m)
        calls(now - 4 * WINDOW, [200.0]),
        // before what `against` reaches back to
        calls(now - 4 * WINDOW - SECOND, [10_000.0]),
    ];
    f.metrics().ingest(&ingested).unwrap();
    let now = compare(&f, Op::Avg, WINDOW).against(HOUR).run().unwrap();
    let expected =
        Compared { value: Some(50.0), usual: Some(150.0), ratio: Some(50.0 / 150.0), samples: 2, windows: 2 };
    assert_eq!(now, expected);
}

// contract: MET-33
#[test]
fn a_window_without_samples_is_absent_rather_than_zero() {
    let f = fixture();
    let now = f.now();
    f.metrics().ingest(&[calls(now - 2 * MINUTE, [5.0, 7.0])]).unwrap();
    let alone = compare(&f, Op::Max, WINDOW).against(WEEK).same_hour().run().unwrap();
    let expected = Compared { value: Some(7.0), usual: None, ratio: None, samples: 2, windows: 0 };
    assert_eq!(alone, expected, "no window before holds a sample");
    f.pass(HOUR);
    let quiet = compare(&f, Op::Max, WINDOW).against(2 * HOUR).run().unwrap();
    let expected = Compared { value: None, usual: Some(7.0), ratio: None, samples: 0, windows: 1 };
    assert_eq!(quiet, expected, "the newest window holds none");
    f.metrics().ingest(&[calls(f.now() - MINUTE, [0.0])]).unwrap();
    f.pass(WINDOW);
    f.metrics().ingest(&[calls(f.now() - MINUTE, [3.0])]).unwrap();
    let over_zero = compare(&f, Op::Max, WINDOW).against(2 * WINDOW).run().unwrap();
    let expected = Compared { value: Some(3.0), usual: Some(0.0), ratio: None, samples: 1, windows: 1 };
    assert_eq!(over_zero, expected, "no ratio over a usual of zero");
}

// contract: MET-33
#[test]
fn a_nan_sample_in_any_window_is_invalid_unless_the_query_skips_nan() {
    let f = fixture();
    let now = f.now();
    let ingested = [
        calls(now - MINUTE, [50.0]),
        calls(now - WINDOW - MINUTE, [f64::NAN]),
        calls(now - 2 * WINDOW - MINUTE, [100.0]),
    ];
    f.metrics().ingest(&ingested).unwrap();
    let refused = compare(&f, Op::Avg, WINDOW).against(3 * WINDOW).run().unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Invalid, "{refused}");
    let skipping = f.metrics().query().name("call_ms").skip_nan().compare(Op::Avg, WINDOW).against(3 * WINDOW);
    let expected = Compared { value: Some(50.0), usual: Some(100.0), ratio: Some(0.5), samples: 1, windows: 1 };
    assert_eq!(skipping.run().unwrap(), expected, "no NaN reaches the median");
}

// contract: MET-33
#[test]
fn what_compare_cannot_answer_is_refused() {
    let f = fixture();
    f.metrics().ingest(&[calls(f.now() - MINUTE, [5.0])]).unwrap();
    let refused = |compare: Compare| {
        let error = compare.run().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Invalid, "{error}");
        error.to_string()
    };
    let gauge = |op| compare(&f, op, MINUTE);
    assert!(gauge(Op::Avg).against(MINUTE * 1001).run().is_ok(), "1000 windows");
    let many = refused(gauge(Op::Avg).against(MINUTE * 1002));
    assert!(many.contains("1001 windows to compare with, 1000 at most: a wider window"), "{many}");
    assert!(refused(gauge(Op::Avg)).contains("`against` says how far back"));
    assert!(refused(gauge(Op::Avg).against(MINUTE)).contains("reaches back two windows at least"));
    assert!(refused(gauge(Op::Avg).against(HOUR).same_hour()).contains("reaches back a day at least"));
    assert!(refused(compare(&f, Op::Avg, 2 * DAY).against(WEEK).same_hour()).contains("a window of a day at most"));
    assert!(refused(gauge(Op::Increase).against(HOUR)).contains("increase of a gauge"));
    let ranged = f.metrics().query().name("call_ms").since(HOUR).compare(Op::Avg, MINUTE).against(HOUR);
    assert!(refused(ranged).contains("compare chooses its windows"));
    let unnamed = f.metrics().query().filter("source", "server").compare(Op::Avg, MINUTE).against(HOUR);
    assert!(refused(unnamed).contains("the query gives `name`"));
    let grouped = f.metrics().query().name("call_ms").by(&["source"]).compare(Op::Avg, MINUTE).against(HOUR);
    assert!(refused(grouped.clone()).contains("`by`, `without`, `limit` and `after` are its `groups`'"));
    assert!(grouped.groups().is_ok(), "its groups take them");
    let filled = f.metrics().query().name("call_ms").fill().compare(Op::Avg, MINUTE).against(HOUR);
    assert!(filled.groups().unwrap_err().to_string().contains("compare chooses its windows"));
}

/// A gauge of `host`'s calls: `now` a minute before the clock, and twice
/// that the same minute of the day before.
fn host_calls(host: u32, now: SystemTime) -> Series {
    let value = f64::from(host + 1);
    let series = Series::gauge("call_ms").label("host", format!("{host:04}"));
    series.sample(now - DAY - MINUTE, 2.0 * value).sample(now - MINUTE, value)
}

/// What each group of a comparison's pages gives, walked by hand, each page
/// checked to hold at most `limit` groups and one unless it is the last.
fn walked(compare: impl Fn() -> Compare, limit: usize) -> Vec<ComparedGroup> {
    let mut page = compare().groups().unwrap();
    let mut groups = Vec::new();
    loop {
        assert!(page.groups.len() <= limit, "a page of {limit} holds {}", page.groups.len());
        let held = page.groups.len();
        groups.extend(page.groups);
        let Some(next) = page.next else { break };
        assert!(held > 0, "a page with next holds a group");
        page = compare().after(&next).groups().unwrap();
    }
    groups
}

// contract: MET-34, MET-33
#[test]
fn groups_compare_each_group_apart_as_run_compares_one() {
    let f = fixture();
    let now = f.now();
    let mut series: Vec<Series> = (0..10).map(|host| host_calls(host, now)).collect();
    // a host of the day before alone, and one before what `against` reaches
    series.push(Series::gauge("call_ms").label("host", "0010").sample(now - DAY - MINUTE, 1.0));
    series.push(Series::gauge("call_ms").label("host", "0011").sample(now - 3 * DAY, 1.0));
    f.metrics().ingest(&series).unwrap();
    let by_host = || f.metrics().query().name("call_ms").by(&["host"]);
    let compare = |query: Query| query.compare(Op::Avg, WINDOW).against(DAY).same_hour();
    let whole = compare(by_host()).groups().unwrap();
    assert_eq!((whole.groups.len(), whole.next.as_deref()), (11, None), "a group of no sample is left out");
    for group in &whole.groups {
        let host = &group.labels["host"];
        let alone = compare(f.metrics().query().name("call_ms").filter("host", host.as_str())).run().unwrap();
        let ComparedGroup { value, usual, ratio, samples, windows, .. } = group.clone();
        assert_eq!(Compared { value, usual, ratio, samples, windows }, alone, "{host}");
    }
    assert_eq!(whole.groups[3].ratio, Some(0.5));
    assert_eq!((whole.groups[10].value, whole.groups[10].usual), (None, Some(1.0)));
    for limit in [1, 3, 11, 100] {
        let paged = walked(|| compare(by_host().limit(limit)), limit);
        assert_eq!(paged, whole.groups, "limit {limit}");
        let all = compare(by_host().limit(limit)).groups().unwrap().all().collect::<Result<Vec<_>>>();
        assert_eq!(all.unwrap(), whole.groups, "limit {limit}, walked");
    }
    let next = compare(by_host().limit(2)).groups().unwrap().next.unwrap();
    let other = by_host().limit(2).after(&next).compare(Op::Avg, WINDOW).against(2 * DAY).same_hour();
    assert!(other.groups().unwrap_err().to_string().contains("another query"), "another windows' next");
}

// contract: MET-34, MET-20
#[test]
fn a_comparison_and_its_groups_read_any_number_of_series() {
    let f = fixture();
    let now = f.now();
    let series: Vec<Series> = (0..2500).map(|host| host_calls(host, now)).collect();
    f.metrics().ingest(&series).unwrap();
    let query = || f.metrics().query().name("call_ms");
    let compare = |query: Query, op| query.compare(op, WINDOW).against(DAY).same_hour();
    // one group of every series, past the series one statement finds: `run` answers it, and so do its groups
    let whole = compare(query(), Op::Avg).run().unwrap();
    assert_eq!((whole.value, whole.usual, whole.samples, whole.windows), (Some(1250.5), Some(2501.0), 2500, 1));
    let all = walked(|| compare(query().limit(10), Op::Avg), 10);
    assert_eq!(all.len(), 1);
    let (value, usual) = (all[0].value.unwrap(), all[0].usual.unwrap());
    assert_eq!((value, usual, all[0].samples, all[0].windows), (1250.5, 2501.0, 2500, 1));
    let sum = walked(|| compare(query().limit(10), Op::Sum), 10);
    assert_eq!((sum[0].value, sum[0].usual), (Some(3_126_250.0), Some(6_252_500.0)));
    // a percentile ranks every series of its group at once, whatever their number
    let ranked = walked(|| compare(query().limit(10), Op::Percentile(50.0)), 10);
    assert_eq!((ranked[0].value, ranked[0].usual, ranked[0].samples), (Some(1250.0), Some(2500.0), 2500));
    // a group a host: a page holds its `limit` of groups
    let by_host = || query().by(&["host"]);
    for limit in [7, 1000, 5000] {
        let hosts = walked(|| compare(by_host().limit(limit), Op::Avg), limit);
        assert_eq!(hosts.len(), 2500, "limit {limit}");
        let each = hosts.iter().zip(1..).all(|(host, n)| host.value == Some(f64::from(n)) && host.ratio == Some(0.5));
        assert!(each, "limit {limit}");
    }
}

// contract: MET-33
#[test]
fn a_timers_percentile_compares_its_estimate_only_when_asked() {
    let f = fixture();
    let now = f.now();
    let bucket = |le: &str, at, count| Series::histogram("rpc_ms_bucket").label("le", le).sample(at, count);
    let counted = |name: &str, at, count| Series::counter(name).sample(at, count);
    let mut series = Vec::new();
    for (at, count) in [(now - DAY - 20 * MINUTE, 0.0), (now - DAY - 5 * MINUTE, 4.0), (now - 2 * MINUTE, 8.0)] {
        series.extend([bucket("10", at, count), bucket("+Inf", at, count)]);
        series.extend([counted("rpc_ms_count", at, count), counted("rpc_ms_sum", at, count)]);
    }
    f.metrics().ingest(&series).unwrap();
    let query = || f.metrics().query().name("rpc_ms");
    let error = query().compare(Op::Percentile(50.0), WINDOW).against(DAY).same_hour().run().unwrap_err();
    assert!(error.to_string().contains("lies between 0 and 10, no one number: ask `estimate`"), "{error}");
    let estimated = query().estimate().compare(Op::Percentile(50.0), WINDOW).against(DAY).same_hour().run().unwrap();
    assert_eq!((estimated.value, estimated.usual, estimated.windows), (Some(5.0), Some(5.0), 1), "{estimated:?}");
}

// contract: ERR-05, MET-33, MET-07
#[test]
fn the_stores_memory_alone_refuses_a_comparison() {
    let f = crate::metrics::fixture::fixture_of(1 << 20);
    let at = f.now() - MINUTE;
    let many: Vec<Series> = (0..12_000).map(|n| Series::gauge("call_ms").label("n", n).sample(at, 1.0)).collect();
    many.chunks(300).for_each(|some| f.metrics().ingest(some).unwrap());
    let compare = |query: Query| query.compare(Op::Avg, WINDOW).against(HOUR);
    // 12,000 series found are more than a store of 1 MiB holds; a hundred of them it compares
    let refused = compare(f.metrics().query().name("call_ms")).run().unwrap_err();
    assert_eq!((refused.kind(), refused.fact("limit")), (ErrorKind::Limit, Some("store memory")), "{refused}");
    let some = compare(f.metrics().query().name("call_ms").filter("n", crate::metrics::Prefix("29"))).run().unwrap();
    assert_eq!((some.value, some.samples), (Some(1.0), 111));
    assert_eq!(f.store.memory().used(), 0, "a comparison gives back what it held");
}

#[test]
fn the_median_of_an_even_count_is_the_mean_of_the_middle_two() {
    assert_eq!(median(&mut [4.0, 1.0, 3.0, 2.0]), Some(2.5));
    assert_eq!(median(&mut [3.0, 1.0, 2.0]), Some(2.0));
    assert_eq!(median(&mut []), None);
}

#[test]
fn the_windows_are_the_same_hours_of_each_day_or_every_one_before() {
    let windows = Windows::of(WINDOW, Some(WEEK), true).unwrap();
    let (now, day, window) = (1_000_000_000_000, 86_400_000, 900_000);
    let ranges = windows.ranges(now);
    assert_eq!(ranges.len(), 8);
    assert_eq!(ranges[0], (now - window, now + 1), "the newest holds the call's millisecond");
    assert_eq!(ranges[7], (now - 7 * day - window, now - 7 * day));
    let ranges = Windows::of(WINDOW, Some(HOUR), false).unwrap().ranges(now);
    assert_eq!(
        ranges,
        [
            (now - window, now + 1),
            (now - 2 * window, now - window),
            (now - 3 * window, now - 2 * window),
            (now - 4 * window, now - 3 * window)
        ]
    );
}

/// The program's old way against `compare`, on ten gauges of one sample
/// every ten seconds for a week and a window, 605,700 samples, which one
/// query decodes within its 1,048,576: one aggregate of the week by 15
/// minutes and one of the newest window, the median of the same quarter
/// hour of each day taken by the program, against one compare. Both are
/// timed in turns, the median of several passes, once they agree. Run with
/// `--release -- --ignored --nocapture`.
#[test]
#[ignore = "a timing, run by hand"]
fn compare_against_the_week_bucketed() {
    let f = fixture();
    ingest_a_week_every_ten_seconds(&f);
    let compared = || compare(&f, Op::Percentile(50.0), WINDOW).against(WEEK).same_hour().run().unwrap();
    let expected = compared();
    assert_eq!((expected.windows, expected.samples), (7, 900), "{expected:?}");
    assert_eq!(the_old_way(&f), (expected.value, expected.usual), "both ways give the same usual");
    let passes = 7;
    let mut taken = [Vec::new(), Vec::new()];
    for pass in 0..passes {
        for turn in [pass % 2, 1 - pass % 2] {
            let started = std::time::Instant::now();
            if turn == 0 {
                compared();
            } else {
                the_old_way(&f);
            }
            taken[turn].push(started.elapsed());
        }
    }
    let [compared, bucketed] = taken.map(|mut taken| {
        taken.sort();
        (taken[passes / 2], taken[0], taken[passes - 1])
    });
    println!("compare p50 15m against 7d same hour: {:?} ({:?} to {:?})", compared.0, compared.1, compared.2);
    println!("a week by 15m and the newest window: {:?} ({:?} to {:?})", bucketed.0, bucketed.1, bucketed.2);
    println!("the median of {passes} passes each, in turns");
}

/// Ten gauges of one sample every ten seconds from a week and a window ago
/// to the clock, ingested six hours at a time and packed between, since a
/// series' head holds 16,384 samples unpacked at most.
fn ingest_a_week_every_ten_seconds(f: &Fixture) {
    let step = 10 * SECOND;
    let count = u32::try_from((WEEK + WINDOW).as_secs() / 10).unwrap();
    let first = f.now() - step * count;
    let chunk = 6 * 360_u32;
    for start in (0..count).step_by(chunk as usize) {
        let ticks = start..count.min(start + chunk);
        let series: Vec<Series> = (0..10_u32)
            .map(|n| {
                let mut one = Series::gauge("call_ms").label("source", "server").label("n", n);
                one.extend(ticks.clone().map(|at| (first + step * at, f64::from((at * 37 + n * 11) % 997))));
                one
            })
            .collect();
        f.metrics().ingest(&series).unwrap();
        maintain(&f.store).unwrap();
    }
}

/// The p50 of the newest window and the median of the same window of each
/// of the seven days before, as a program without `compare` takes them.
fn the_old_way(f: &Fixture) -> (Option<f64>, Option<f64>) {
    let query = || f.metrics().query().name("call_ms").filter("source", "server");
    let exact = |page: &AggregatePage, at: SystemTime| {
        let buckets = page.groups.iter().flat_map(|group| &group.buckets);
        buckets.filter(|bucket| bucket.at == at).find_map(|bucket| match bucket.value {
            Value::Exact(value) => Some(value),
            Value::Between { .. } | Value::Empty => None,
        })
    };
    let now = f.now();
    let week = query().since(WEEK + WINDOW).every(WINDOW).aggregate(Op::Percentile(50.0)).unwrap();
    let newest = query().since(WINDOW).aggregate(Op::Percentile(50.0)).unwrap();
    let mut days: Vec<f64> = (1..=7_u32).filter_map(|day| exact(&week, now - DAY * day - WINDOW)).collect();
    days.sort_by(f64::total_cmp);
    (exact(&newest, now - WINDOW), days.get(days.len() / 2).copied())
}
