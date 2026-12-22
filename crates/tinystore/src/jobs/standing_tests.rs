//! How queues and schedules stand as a reader beside sees them, held to what
//! the store that holds them counts.

use super::*;
use crate::jobs::fixture::{HOUR, MINUTE, fixture};

fn exactly(count: u64) -> Counted {
    Counted { count, at_least: false }
}

#[test]
fn a_queues_standing_is_what_its_counts_say_with_the_jobs_a_worker_has_apart() {
    let f = fixture();
    let emails = f.store.queue::<u32>("emails").attempts(1).open().unwrap();
    f.store.queue::<u32>("idle").open().unwrap();
    for n in 0..5 {
        emails.add(&n).unwrap();
    }
    emails.delay(HOUR).add(&9).unwrap();
    let due = f.now();
    f.advance(MINUTE);
    let claimed = emails.claim().unwrap().unwrap();
    emails.claim().unwrap().unwrap().settle(crate::jobs::Outcome::fail_with("smtp 421".into())).unwrap();
    let stood = standings(&f.store).unwrap();
    assert_eq!(stood.queues_with_jobs, 1, "a queue without a job is not shown");
    let queue = &stood.queues[0];
    assert_eq!((queue.waiting, queue.scheduled, queue.failed), (exactly(3), exactly(1), exactly(1)));
    assert_eq!((queue.taken, queue.oldest_due), (1, Some(due)));
    assert_eq!(queue.last_failure.as_ref().map(|(_, error)| error.as_str()), Some("smtp 421"));
    drop(claimed);
}

#[test]
fn failing_queues_come_first_and_schedules_say_how_their_last_run_went() {
    let f = fixture();
    let quiet = f.store.queue::<u32>("a-quiet").open().unwrap();
    quiet.add(&1).unwrap();
    let failing = f.store.queue::<u32>("z-failing").attempts(1).open().unwrap();
    failing.add(&1).unwrap();
    failing.run_due(|_, _| Err::<(), _>("no")).unwrap();
    let nightly = f.store.schedule("nightly").every(HOUR).open().unwrap();
    f.store.schedule("weekly").every(7 * 24 * HOUR).open().unwrap();
    f.advance(HOUR);
    nightly.run_due(|_| Ok::<_, String>(())).unwrap();
    let stood = standings(&f.store).unwrap();
    let names: Vec<&str> = stood.queues.iter().map(|queue| queue.name.as_str()).collect();
    assert_eq!(names, ["z-failing", "a-quiet"]);
    assert_eq!((stood.schedules_held, stood.schedules[0].name.as_str()), (2, "nightly"));
    assert!(stood.schedules[0].last_run.is_some() && stood.schedules[1].last_run.is_none());
    assert!(stood.schedules[0].repeat.as_deref().unwrap().starts_with("@every 1h"), "{stood:?}");
}

#[test]
fn a_long_side_is_exact_while_the_other_is_short_and_says_at_least_when_neither_is() {
    let never = || panic!("one short side says both");
    assert_eq!(split(1_000_000, 3, never).unwrap(), (exactly(999_997), exactly(3)));
    assert_eq!(split(5_000, COUNTED + 1, || Ok(2)).unwrap(), (exactly(2), exactly(4_998)));
    let at_least = Counted { count: COUNTED, at_least: true };
    assert_eq!(split(5_000, COUNTED + 1, || Ok(COUNTED + 1)).unwrap(), (at_least, at_least));
}

#[cfg(feature = "sql")]
#[test]
fn a_databases_queues_stand_as_the_stores_own_do_and_one_without_any_has_none() {
    let f = fixture();
    let db = f.store.database("app").open().unwrap();
    assert!(standings_in(&db).unwrap().queues.is_empty());
    db.queue::<u32>("emails").open().unwrap().add(&1).unwrap();
    assert_eq!(standings_in(&db).unwrap().queues[0].waiting, exactly(1));
    assert!(standings(&f.store).unwrap().queues.is_empty());
}

#[test]
#[ignore = "a timing, run by hand"]
fn how_long_ten_thousand_queues_take() {
    let f = fixture();
    f.store
        .tx(|tx| -> Result<()> {
            for n in 0..10_000 {
                let queue = f.store.queue::<u32>(&format!("q{n}")).open()?;
                tx.with(&queue).delay(HOUR).add(&n).map(drop)?;
            }
            Ok(())
        })
        .unwrap_or_else(|error| println!("filled apart: {error}"));
    for _ in 0..5 {
        let started = std::time::Instant::now();
        let stood = standings(&f.store).unwrap();
        println!("{} queues in {:?}", stood.queues_with_jobs, started.elapsed());
    }
}
