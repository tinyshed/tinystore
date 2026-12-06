use super::*;
use crate::ErrorKind;
use crate::metrics::fixture::{HOUR, MINUTE, SECOND, fixture};
use crate::metrics::{Op, Series, maintain};

// contract: MET-06, MET-07
#[test]
fn a_plan_says_what_the_call_spends_and_whole_blocks_decode_nothing() {
    let f = fixture();
    let now = f.now();
    // eight hours of three hosts, packed an hour a block
    let hosts = ["a", "b", "c"].map(|host| f.gauge("cpu", 1921, 15 * SECOND, |index| index as f64).label("host", host));
    f.metrics().ingest(&hosts).unwrap();
    assert_eq!(maintain(&f.store).unwrap().blocks, 24);
    let hours = || f.metrics().query().name("cpu").from(now - 8 * HOUR).to(now);
    let hourly = hours().every(HOUR).explain(Op::Avg).unwrap();
    assert_eq!((hourly.series, hourly.decoded, &hourly.exceeds), (3, 0, &None), "every hour from its summary");
    let fine = hours().every(7 * MINUTE).explain(Op::Avg).unwrap();
    assert_eq!(fine.decoded, 3 * 1920, "a bucket finer than a block decodes it");
    let read = hours().explain(None).unwrap();
    assert_eq!(read.decoded, 3 * 1920);
    assert!(hourly.bytes < read.bytes, "a block answered from its summary leaves its payload in the file");
    // an hour that the range cuts decodes, the others still answer whole
    let cut = hours().from(now - 8 * HOUR + MINUTE).every(HOUR).explain(Op::Avg).unwrap();
    assert_eq!(cut.decoded, 3 * 240);
    // a first step begins at the last sample of the hour before the range, which its directory holds
    let stepped = hours().from(now - 7 * HOUR).every(HOUR).explain(Op::Delta).unwrap();
    assert_eq!(stepped.decoded, 0);
    let moved = hours().from(now - 7 * HOUR).every(HOUR).filter("host", "a").aggregate(Op::Delta).unwrap().groups;
    assert_eq!(moved[0].buckets.iter().map(|hour| hour.value.exact()).collect::<Vec<_>>(), [Some(240.0); 7]);
    // what each plan says is what its call reads
    let asked = hours().asked().unwrap();
    let (_, spent) = f.engine().read_walked(&asked, None).unwrap();
    assert_eq!((read.series, read.bytes as usize, read.decoded as usize), (3, spent.bytes, spent.decoded));
    for (plan, every) in [(&hourly, HOUR), (&fine, 7 * MINUTE)] {
        let (_, _, cost) = hours().every(every).aggregate_costing(Op::Avg).unwrap();
        assert_eq!((plan.series as usize, plan.decoded as usize), (cost.kept + cost.read, cost.decoded), "{every:?}");
    }
    // and the aggregates it planned answer
    assert_eq!(hours().every(HOUR).aggregate(Op::Avg).unwrap().groups[0].buckets.len(), 8);
}

// contract: MET-07
#[test]
fn a_plan_counts_every_series_and_sample_a_call_would_read_and_no_bound_of_a_query_stops_it() {
    let f = fixture();
    let now = f.now();
    let series: Vec<Series> = (0..1001).map(|n| Series::gauge("wide").label("n", n).sample(now, 1.0)).collect();
    f.metrics().ingest(&series).unwrap();
    let plan = f.metrics().query().name("wide").explain(None).unwrap();
    assert_eq!((plan.series, plan.decoded, &plan.exceeds), (1001, 1001, &None), "a read reads them all");
    assert_eq!(f.metrics().query().name("wide").read().unwrap().series.len(), 1001, "as the call does");
    let summed = f.metrics().query().name("wide").since(HOUR).explain(Op::Sum).unwrap();
    assert_eq!((summed.series, summed.decoded, &summed.exceeds), (1001, 1001, &None), "and so does an aggregate");
    assert_eq!(
        f.metrics().query().name("wide").since(HOUR).aggregate(Op::Sum).unwrap().groups[0].buckets[0].samples,
        1001
    );
    let invalid = f.metrics().query().name("wide").filter("n", "7").explain(Op::Increase).unwrap_err();
    assert_eq!(invalid.kind(), ErrorKind::Invalid, "an `op` a gauge has not, as the call refuses it");
    let nothing = f.metrics().query().name("nothing").since(HOUR).explain(Op::Count).unwrap();
    assert_eq!((nothing.series, nothing.bytes, nothing.decoded, nothing.exceeds), (0, 0, 0, None));
}

// contract: ERR-05, MET-07
#[test]
fn a_plan_names_the_stores_memory_where_the_calls_answer_is_more_than_it_holds() {
    let f = crate::metrics::fixture::fixture_of(2 << 20);
    // 80,001 samples a second apart, packed a minute a block but for the newest
    let first = f.now() - 80_000 * SECOND;
    for part in 0..=8_u32 {
        let mut series = Series::gauge("fine");
        let indices = part * 10_000..(part * 10_000 + 10_000).min(80_001);
        series.extend(indices.map(|index| (first + index * SECOND, f64::from(index))));
        f.metrics().ingest(&[series]).unwrap();
        maintain(&f.store).unwrap();
    }
    let all = || f.metrics().query().name("fine");
    let read = all().explain(None).unwrap();
    let held = 160 + "__name__fine".len() as u64 + 32 * 80_001;
    let memory = Some(Exceeds { limit: "store memory", wanted: held, bound: 2 << 20 });
    assert_eq!((read.series, read.decoded, &read.exceeds), (1, 80_001, &memory));
    let refused = all().read().unwrap_err();
    assert_eq!((refused.kind(), refused.fact("limit")), (ErrorKind::Limit, Some("store memory")), "as the call stops");
    let seconds = all().every(SECOND).explain(Op::Avg).unwrap();
    assert_eq!(seconds.exceeds.as_ref().map(|exceeds| exceeds.limit), Some("store memory"), "80,001 buckets");
    assert_eq!(all().every(SECOND).aggregate(Op::Avg).unwrap_err().fact("limit"), Some("store memory"));
    assert_eq!(all().every(MINUTE).explain(Op::Avg).unwrap().exceeds, None);
    assert_eq!(all().every(MINUTE).aggregate(Op::Avg).unwrap().groups[0].buckets.len(), 1335);
    // a range the newest samples cut fits
    let cut = all().from(f.now() - HOUR).explain(None).unwrap();
    assert_eq!((cut.decoded >= 3600, cut.exceeds), (true, None));
    assert_eq!(all().from(f.now() - HOUR).read().unwrap().series[0].samples().len(), 3601);
}
