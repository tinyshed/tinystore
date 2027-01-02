//! How a job ended: its result, the queue its failure goes to, a check asked
//! before a run that may make its work twice, a person's answer, and the runs
//! a schedule keeps.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use super::claim::{Claiming, How, claim, settle};
use super::doubt::Doubt;
use super::fixture::{DAY, Fixture, HOUR, MINUTE, SECOND, fixture};
use super::{Concurrency, Failed, Filter, Found, Gather, Outcome, Queue, Run, RunFilter, RunOutcome, State};
use crate::{ErrorKind, Result};

/// Runs what is due, each job failing with `error`.
fn throws(queue: &Queue<Value>, error: &'static str) -> usize {
    queue.run_due(move |_: Value, _run| -> Result<(), &str> { Err(error) }).unwrap()
}

/// Claims a job and lets its process die with it in hand.
fn dies_running(f: &mut Fixture, queue: Queue<Value>) {
    std::mem::forget(queue.claim().unwrap().expect("a job is due"));
    drop(queue);
    f.reopen();
}

fn state(queue: &Queue<Value>, id: &str) -> State {
    queue.get(id).unwrap().expect("the job is there").state
}

/// A check that answers `found`, and how often it was asked.
fn answers(found: Found) -> (Arc<AtomicUsize>, impl Fn(Value, &Run) -> Result<Found, String> + Send + Sync + 'static) {
    let asked = Arc::new(AtomicUsize::new(0));
    let counting = Arc::clone(&asked);
    let check = move |_: Value, _: &Run| {
        counting.fetch_add(1, Ordering::SeqCst);
        Ok(found.clone())
    };
    (asked, check)
}

// contract: JOB-29
#[test]
fn a_done_jobs_result_is_kept_as_long_as_the_done_job_is() {
    let f = fixture();
    let synced = |_: Value, run: &Run| run.done_with(&json!({ "rows": 812 }));
    for queue in [
        f.store.queue::<Value>("dedupe").dedupe(HOUR).open().unwrap(),
        f.store.queue::<Value>("keep-done").keep_done(HOUR).open().unwrap(),
    ] {
        queue.id("account-1").add(&json!(1)).unwrap();
        queue.add(&json!("no id, so nothing could ask for it")).unwrap();
        queue.run_due(synced).unwrap();
        let job = queue.get("account-1").unwrap().unwrap();
        assert_eq!((job.state, job.result), (State::Done, Some(json!({ "rows": 812 }))));
        let listed = queue.list(&Filter::default().state(State::Done)).unwrap();
        assert_eq!((listed.items.len(), listed.next), (1, None));
        assert!(queue.list(&Filter::default()).unwrap().items.is_empty(), "a done job has left its queue");
        f.clock.advance(HOUR);
        assert!(queue.get("account-1").unwrap().is_none());
    }
    assert_eq!(super::maintain(&f.store).unwrap().done, 2);
}

// contract: JOB-29
#[test]
fn a_long_result_reads_back_and_goes_with_its_job() {
    let f = fixture();
    let queue = f.store.queue::<Value>("sync").keep_done(HOUR).open().unwrap();
    let long = json!("x".repeat(100_000));
    for _ in 0..2 {
        queue.id("a").add(&long).unwrap();
        queue.run_due(|value: Value, run: &Run| run.done_with(&value)).unwrap();
        assert_eq!(queue.get("a").unwrap().unwrap().result, Some(long.clone()));
    }
    f.clock.advance(HOUR);
    super::maintain(&f.store).unwrap();
    let left = |c: &rusqlite::Connection| {
        c.query_row("select count(*) from _tinystore_jobs_spilled", [], |row| row.get::<_, i64>(0))
            .map_err(|error| crate::sqlite::sql_error("what is left", error))
    };
    assert_eq!(queue.jobs.file().read(left).unwrap(), 0);
    let refused = f.store.queue::<Value>("sync").keep_done(HOUR).open().unwrap();
    refused.id("big").add(&json!(1)).unwrap();
    refused
        .run_due(|_: Value, run: &Run| -> Result<Outcome> {
            let error = run.done_with(&"x".repeat(2 << 20)).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Limit);
            Ok(run.done())
        })
        .unwrap();
}

// contract: JOB-29, JOB-03
#[test]
fn a_job_kept_done_to_be_read_holds_no_id_and_dedupe_holds_it_for_its_own_span() {
    let f = fixture();
    let queue = f.store.queue::<Value>("sync").keep_done(HOUR).open().unwrap();
    let both = f.store.queue::<Value>("both").dedupe(MINUTE).keep_done(HOUR).open().unwrap();
    for queue in [&queue, &both] {
        queue.id("a").add(&json!(1)).unwrap();
        queue.run_due(|_: Value, _run| -> Result<()> { Ok(()) }).unwrap();
    }
    assert!(!both.id("a").add(&json!(2)).unwrap(), "its dedupe holds the id");
    f.clock.advance(MINUTE);
    for queue in [&queue, &both] {
        assert_eq!(state(queue, "a"), State::Done);
        assert!(queue.id("a").add(&json!(2)).unwrap());
        assert_eq!(state(queue, "a"), State::Waiting);
        assert!(queue.list(&Filter::default().state(State::Done)).unwrap().items.is_empty(), "it gave way");
    }
}

/// The done jobs in the queue's file, and the long values and results there.
fn rows_kept(queue: &Queue<Value>) -> (i64, i64) {
    let count = |c: &rusqlite::Connection| {
        let both = "select (select count(*) from _tinystore_jobs_done), (select count(*) from _tinystore_jobs_spilled)";
        c.query_row(both, [], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|error| crate::sqlite::sql_error("what is kept", error))
    };
    queue.jobs.file().read(count).unwrap()
}

/// A job whose queue says nothing of done ones is kept an hour with its
/// result, whoever said it is done, and not at all without one.
fn keeps_a_result_for_an_hour(f: &Fixture, queue: &Queue<Value>) {
    queue.id("no-result").add(&json!("x".repeat(1000))).unwrap();
    queue.add(&json!("no id")).unwrap();
    queue.run_due(|_: Value, _run| -> Result<()> { Ok(()) }).unwrap();
    assert!(queue.get("no-result").unwrap().is_none());
    assert_eq!(rows_kept(queue), (0, 0), "a job without a result leaves no row");

    queue.id("lost").add(&json!(2)).unwrap();
    queue.id("asked").add(&json!(3)).unwrap();
    queue.check_unknown().run_due(|_: Value, _run| Err::<(), _>("socket closed")).unwrap();
    assert!(queue.settle("lost", Found::done(42).unwrap()).unwrap());
    f.clock.advance(HOUR);
    queue.check(answers(Found::Done(json!(42))).1).run_due(|_: Value, _run| Err::<(), _>("ran again")).unwrap();
    assert!(queue.get("lost").unwrap().is_none(), "its hour is over");
    queue.id("run").add(&json!("x".repeat(1000))).unwrap();
    queue.add(&json!("no id")).unwrap();
    queue.run_due(|_: Value, run: &Run| run.done_with(&42)).unwrap();

    f.clock.advance(HOUR - SECOND);
    for id in ["asked", "run"] {
        let job = queue.get(id).unwrap().unwrap();
        assert_eq!((job.state, job.result), (State::Done, Some(json!(42))), "{id}");
    }
    assert!(queue.id("asked").add(&json!(3)).unwrap(), "it holds no id");
    f.clock.advance(SECOND);
    assert!(queue.get("run").unwrap().is_none());
    super::maintain::run(&queue.jobs).unwrap();
    assert_eq!(rows_kept(queue), (0, 0), "upkeep takes what no queue named a span for");
}

// contract: JOB-29
#[test]
fn a_result_is_kept_an_hour_where_the_queue_says_nothing() {
    let f = fixture();
    keeps_a_result_for_an_hour(&f, &f.store.queue::<Value>("sums").open().unwrap());
}

// contract: JOB-29
#[cfg(feature = "sql")]
#[test]
fn a_databases_queue_keeps_a_result_as_the_stores_own_does() {
    let f = fixture();
    let db = f.store.database("app").open().unwrap();
    keeps_a_result_for_an_hour(&f, &db.queue::<Value>("sums").open().unwrap());
}

// contract: JOB-29
#[test]
fn a_span_the_queue_gives_stands_for_a_result_too() {
    let f = fixture();
    let queue = |name: &str| f.store.queue::<Value>(name);
    let spans = [
        (queue("none").keep_done(Duration::ZERO).open().unwrap(), Duration::ZERO),
        (queue("minute").keep_done(MINUTE).open().unwrap(), MINUTE),
        (queue("dedupe").dedupe(MINUTE).open().unwrap(), MINUTE),
        (queue("no-dedupe").dedupe(Duration::ZERO).open().unwrap(), HOUR),
    ];
    for (queue, span) in spans {
        queue.id("a").add(&json!(1)).unwrap();
        queue.run_due(|_: Value, run: &Run| run.done_with(&42)).unwrap();
        if !span.is_zero() {
            f.clock.advance(span - SECOND);
            assert_eq!(queue.get("a").unwrap().unwrap().result, Some(json!(42)), "{queue:?}");
            f.clock.advance(SECOND);
        }
        assert!(queue.get("a").unwrap().is_none(), "{queue:?}");
        super::maintain(&f.store).unwrap();
        assert_eq!(rows_kept(&queue), (0, 0));
    }
}

// contract: JOB-29
#[test]
fn a_watcher_sees_the_result_of_a_job_nothing_keeps() {
    let f = fixture();
    let queue = f.store.queue::<Value>("sync").keep_done(Duration::ZERO).open().unwrap();
    queue.id("a").add(&json!(1)).unwrap();
    let mut watch = queue.watch("a");
    assert_eq!(watch.next().unwrap().unwrap().state, State::Waiting);
    queue.run_due(|_: Value, run: &Run| run.done_with(&42)).unwrap();
    let last = watch.next().unwrap().unwrap();
    assert_eq!((last.state, last.result), (State::Done, Some(json!(42))));
    assert!(watch.next().is_none());
    assert!(queue.get("a").unwrap().is_none());
}

// contract: JOB-30
#[test]
fn a_job_that_failed_for_good_is_added_to_the_queue_for_it_whichever_way_it_failed() {
    let mut f = fixture();
    let open = |f: &Fixture| {
        // a queue for failures at its bound takes them all the same
        let failed = f.store.queue::<Failed<Value>>("failed").max_waiting(1).open().unwrap();
        (f.store.queue::<Value>("imports").attempts(1).failed_to(&failed).open().unwrap(), failed)
    };
    let (imports, _) = open(&f);
    imports.id("throws").add(&json!({ "id": 1 })).unwrap();
    throws(&imports, "no such file");
    imports.add(&json!(2)).unwrap();
    imports.run_due(|_: Value, run: &Run| -> Result<Outcome> { Ok(run.fail("refused")) }).unwrap();
    imports.id("dies").keep(Duration::ZERO).add(&json!(3)).unwrap();
    dies_running(&mut f, imports);
    let (imports, failed) = open(&f);
    assert_eq!(throws(&imports, "a second run of a job of one attempt"), 0);
    imports.id("asked").add(&json!(4)).unwrap();
    imports.check(answers(Found::NotDone).1).run_due(|_: Value, _run| Err::<(), _>("lost")).unwrap();
    f.clock.advance(HOUR);
    imports.check(answers(Found::NotDone).1).run_due(|_: Value, _run| Err::<(), _>("ran again")).unwrap();

    let told: Vec<Failed<Value>> =
        failed.list(&Filter::default()).unwrap().items.into_iter().map(|j| j.value).collect();
    let died =
        "each of its 1 attempts ended without a settlement: its process died or its worker vanished while it ran";
    let said = |id: Option<&str>, value: Value, error: &str| Failed {
        id: id.map(str::to_owned),
        queue: "imports".to_owned(),
        value,
        error: error.to_owned(),
        attempts: 1,
    };
    assert_eq!(
        told,
        [
            said(Some("throws"), json!({ "id": 1 }), "no such file"),
            said(None, json!(2), "refused"),
            said(Some("dies"), json!(3), died),
            said(Some("asked"), json!(4), "lost"),
        ]
    );
}

// contract: JOB-30
#[test]
fn a_retry_and_a_repeat_that_goes_on_are_no_failure_for_good() {
    let f = fixture();
    let failed = f.store.queue::<Failed<Value>>("failed").open().unwrap();
    let queue = f.store.queue::<Value>("imports").attempts(2).failed_to(&failed).open().unwrap();
    queue.add(&json!(1)).unwrap();
    throws(&queue, "once");
    queue.id("nightly").every(DAY).at(f.now()).set(&json!(2)).unwrap();
    f.clock.advance(MINUTE);
    queue.cancel("none").unwrap();
    for _ in 0..3 {
        queue
            .run_due(|value: Value, run: &Run| -> Result<Outcome> {
                Ok(if value == json!(2) { run.fail("tonight") } else { run.done() })
            })
            .unwrap();
    }
    assert_eq!(failed.counts().unwrap(), super::Counts::default());
}

// contract: JOB-30
#[test]
fn a_queue_for_failures_lies_in_the_same_file_and_is_another_queue() {
    let f = fixture();
    let same = f.store.queue::<Failed<Value>>("imports").open().unwrap();
    let itself = f.store.queue::<Value>("imports").failed_to(&same).open().unwrap_err();
    assert_eq!(itself.kind(), ErrorKind::Invalid);
    assert!(itself.to_string().contains("and not to itself"), "{itself}");
}

// contract: JOB-31
#[test]
fn a_check_is_asked_before_a_job_runs_again_and_ends_it_when_its_work_was_done() {
    let f = fixture();
    let queue = f.store.queue::<Value>("courses").keep_done(HOUR).open().unwrap();
    queue.id("physics").add(&json!("physics")).unwrap();
    let made = Arc::new(AtomicUsize::new(0));
    let (asked, _) = answers(Found::NotDone);
    let run = || {
        let (made, asked) = (Arc::clone(&made), Arc::clone(&asked));
        queue
            .check(move |_: Value, _run: &Run| {
                asked.fetch_add(1, Ordering::SeqCst);
                Found::done(41)
            })
            .run_due(|_: Value, _run| {
                made.fetch_add(1, Ordering::SeqCst);
                Err::<(), _>("socket closed")
            })
            .unwrap()
    };
    run();
    assert_eq!((made.load(Ordering::SeqCst), asked.load(Ordering::SeqCst)), (1, 0), "a first run asks nothing");
    f.clock.advance(MINUTE);
    run();
    assert_eq!((made.load(Ordering::SeqCst), asked.load(Ordering::SeqCst)), (1, 1));
    let job = queue.get("physics").unwrap().unwrap();
    assert_eq!((job.state, job.result), (State::Done, Some(json!(41))));
}

// contract: JOB-31
#[test]
fn a_clear_no_of_the_handlers_asks_no_check() {
    let f = fixture();
    let queue = f.store.queue::<Value>("courses").open().unwrap();
    queue.add(&json!("retry")).unwrap();
    queue.add(&json!("snooze")).unwrap();
    queue.add(&json!("fail")).unwrap();
    let (asked, _) = answers(Found::NotDone);
    for _ in 0..3 {
        let counting = Arc::clone(&asked);
        queue
            .check(move |_: Value, _run: &Run| -> Result<Found> {
                counting.fetch_add(1, Ordering::SeqCst);
                Ok(Found::NotDone)
            })
            .run_due(|value: Value, run: &Run| -> Result<Outcome> {
                Ok(match value.as_str() {
                    Some("retry") => run.retry(SECOND),
                    Some("snooze") => run.snooze(SECOND),
                    _ => run.fail("403"),
                })
            })
            .unwrap();
        f.clock.advance(SECOND);
    }
    assert_eq!(asked.load(Ordering::SeqCst), 0);
}

// contract: JOB-31
#[test]
fn a_process_that_died_running_a_job_has_its_check_asked_by_the_next() {
    let mut f = fixture();
    let queue = f.store.queue::<Value>("courses").attempts(1).open().unwrap();
    queue.id("a").add(&json!(1)).unwrap();
    dies_running(&mut f, queue);
    let queue = f.store.queue::<Value>("courses").attempts(1).keep_done(HOUR).open().unwrap();
    let (asked, check) = answers(Found::Done(json!("found")));
    queue.check(check).run_due(|_: Value, _run| -> Result<()> { panic!("it ran twice") }).unwrap();
    assert_eq!((asked.load(Ordering::SeqCst), state(&queue, "a")), (1, State::Done));
}

// contract: JOB-32
#[test]
fn an_unknown_job_holds_its_id_and_no_place_and_a_person_settles_it_once() {
    let f = fixture();
    let queue = f
        .store
        .queue::<Value>("pushes")
        .concurrency(Concurrency::total(1).group(1))
        .attempts(2)
        .keep_done(HOUR)
        .open()
        .unwrap();
    queue.id("a").group("ada").add(&json!(1)).unwrap();
    let ran = Arc::new(AtomicUsize::new(0));
    let send = |fails: bool| {
        let ran = Arc::clone(&ran);
        queue.check_unknown().run_due(move |_: Value, _run| {
            ran.fetch_add(1, Ordering::SeqCst);
            if fails { Err("timed out") } else { Ok(()) }
        })
    };
    send(true).unwrap();
    let job = queue.get("a").unwrap().unwrap();
    assert_eq!((job.state, job.attempt, job.error.as_deref()), (State::Unknown, 1, Some("timed out")));
    assert!(!queue.id("a").add(&json!(1)).unwrap(), "adding it again would send it twice");
    queue.id("b").group("ada").add(&json!(2)).unwrap();
    send(false).unwrap();
    assert!(queue.get("b").unwrap().unwrap().state == State::Done, "its group's place is free");
    for _ in 0..3 {
        f.clock.advance(DAY);
        send(false).unwrap();
        throws(&queue, "a worker without a check");
    }
    assert_eq!((ran.load(Ordering::SeqCst), state(&queue, "a")), (2, State::Unknown), "nobody runs it");
    let counts = queue.counts().unwrap();
    assert_eq!((counts.unknown, counts.scheduled, counts.waiting), (1, 0, 0));
    assert_eq!(queue.list(&Filter::default().state(State::Unknown)).unwrap().items.len(), 1);

    assert_eq!(queue.settle("a", Found::Unknown).unwrap_err().kind(), ErrorKind::Invalid);
    assert!(queue.settle("a", Found::done(42).unwrap()).unwrap());
    let job = queue.get("a").unwrap().unwrap();
    assert_eq!((job.state, job.result), (State::Done, Some(json!(42))));
    assert!(!queue.settle("a", Found::NotDone).unwrap(), "somebody settled it first");
    assert!(!queue.settle("none", Found::NotDone).unwrap());
}

// contract: JOB-32
#[test]
fn a_job_settled_as_not_done_runs_again_or_fails_with_no_attempt_left() {
    let f = fixture();
    let queue = f.store.queue::<Value>("pushes").attempts(2).open().unwrap();
    queue.id("a").add(&json!(1)).unwrap();
    for left in [1, 0] {
        queue.check_unknown().run_due(|_: Value, _run| Err::<(), _>("timed out")).unwrap();
        assert_eq!(state(&queue, "a"), State::Unknown);
        assert!(queue.settle("a", Found::NotDone).unwrap());
        assert_eq!(state(&queue, "a"), if left > 0 { State::Waiting } else { State::Failed });
    }
    assert_eq!(queue.get("a").unwrap().unwrap().error.as_deref(), Some("timed out"));
}

// contract: JOB-31, JOB-32
#[test]
fn a_check_that_cannot_say_is_asked_again_later_and_later_until_it_can() {
    let f = fixture();
    let queue = f.store.queue::<Value>("courses").attempts(2).backoff(SECOND, MINUTE).keep_done(DAY).open().unwrap();
    queue.id("a").add(&json!(1)).unwrap();
    throws_asking(&queue, |_| Ok(Found::Unknown));
    let mut waits = Vec::new();
    for round in 0..5 {
        let job = queue.get("a").unwrap().unwrap();
        waits.push(job.at.duration_since(f.now()).unwrap());
        f.clock.advance(job.at.duration_since(f.now()).unwrap());
        throws_asking(&queue, move |_| if round % 2 == 0 { Ok(Found::Unknown) } else { Err("remote down".into()) });
        assert_eq!(state(&queue, "a"), State::Unknown);
    }
    assert!(waits.windows(2).skip(1).all(|pair| pair[1] > pair[0]), "{waits:?}");
    assert_eq!(queue.get("a").unwrap().unwrap().attempt, 1, "a check counts no attempt");
    f.clock.advance(MINUTE * 2);
    throws_asking(&queue, |_| Found::done("there it is").map_err(|error| error.to_string()));
    assert_eq!(state(&queue, "a"), State::Done);
}

/// Runs what is due with a handler that fails and the check `says`.
fn throws_asking(queue: &Queue<Value>, says: impl Fn(Value) -> Result<Found, String> + Send + Sync + 'static) {
    queue.check(move |value: Value, _run: &Run| says(value)).run_due(|_: Value, _run| Err::<(), _>("lost")).unwrap();
}

/// A worker with a check claims what is due, and its process dies before the
/// check answers; says how many jobs it was to ask about.
fn dies_asking(f: &mut Fixture, queue: Queue<Value>) -> usize {
    let (state, now) = (Arc::clone(&queue.state), queue.jobs.now());
    let asking = move |tx: &crate::sqlite::Tx<'_>| {
        claim(tx, Claiming { queue: &state, now, until: now + 30_000, limit: 9, doubt: Doubt::Ask })
    };
    let leased = queue.jobs.file().write(0, asking).unwrap().leases.len();
    drop(queue);
    f.reopen();
    leased
}

// contract: JOB-31, JOB-07
#[test]
fn a_check_that_kills_its_process_leaves_its_job_unknown_and_is_not_asked_at_each_start() {
    let mut f = fixture();
    let open = |f: &Fixture| f.store.queue::<Value>("courses").attempts(1).open().unwrap();
    let queue = open(&f);
    queue.id("a").add(&json!(1)).unwrap();
    dies_running(&mut f, queue);
    let queue = open(&f);
    assert_eq!(dies_asking(&mut f, queue), 1, "the last run ended without an answer");
    let queue = open(&f);
    assert_eq!(dies_asking(&mut f, queue), 0, "its check ended so too");
    assert_eq!(state(&open(&f), "a"), State::Unknown);
    f.clock.advance(HOUR);
    let queue = open(&f);
    assert_eq!(dies_asking(&mut f, queue), 1, "asked again later");
    let queue = open(&f);
    assert_eq!(dies_asking(&mut f, queue), 0, "and not at once by the next process");
    assert_eq!(state(&open(&f), "a"), State::Unknown);
}

// contract: JOB-22, JOB-31
#[test]
fn what_is_gathered_after_a_run_nobody_knows_the_end_of_is_the_next_runs_alone_once_its_check_says_done() {
    let f = fixture();
    let queue = f.store.queue::<Value>("notify").backoff(MINUTE, HOUR).open().unwrap();
    let gather = Gather::settle(SECOND);
    queue.gather("g", &json!([1]), gather).unwrap();
    f.clock.advance(SECOND);
    throws_asking(&queue, |_| Ok(Found::NotDone));
    queue.gather("g", &json!([2]), gather).unwrap();
    f.clock.advance(MINUTE * 2);
    throws_asking(&queue, |list| {
        assert_eq!(list, json!([1]), "the check is asked of what the run read");
        Ok(Found::Unknown)
    });
    assert_eq!(state(&queue, "g"), State::Unknown);
    let gathered = queue.gather("g", &json!([3]), gather).unwrap();
    assert_eq!(gathered.count, 2, "what the next run takes");
    f.clock.advance(HOUR);
    assert!(queue.settle("g", Found::done(Value::Null).unwrap()).unwrap());
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    queue
        .run_due(|list: Value, _run| -> Result<()> {
            seen.lock().unwrap().push(list);
            Ok(())
        })
        .unwrap();
    assert_eq!(*seen.lock().unwrap(), [json!([2, 3])]);
}

// contract: JOB-31, JOB-11
#[test]
fn a_job_given_back_before_its_check_was_asked_is_still_to_be_asked_about() {
    let f = fixture();
    let queue = f.store.queue::<Value>("notify").backoff(MINUTE, MINUTE).keep_done(DAY).open().unwrap();
    let gather = Gather::settle(SECOND);
    queue.gather("g", &json!([1]), gather).unwrap();
    f.clock.advance(SECOND);
    throws_asking(&queue, |_| Ok(Found::NotDone));
    queue.gather("g", &json!([2]), gather).unwrap();
    f.clock.advance(MINUTE * 2);
    let (state, now) = (Arc::clone(&queue.state), queue.jobs.now());
    let stops = move |tx: &crate::sqlite::Tx<'_>| {
        let claiming = Claiming { queue: &state, now, until: now + 30_000, limit: 1, doubt: Doubt::Ask };
        let claimed = claim(tx, claiming)?;
        settle(tx, &state, &claimed.leases[0], &How::GiveBack, now)
    };
    assert!(!queue.jobs.file().write(0, stops).unwrap().lost);
    let (asked, check) = answers(Found::NotDone);
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    queue
        .check(check)
        .run_due(|list: Value, _run| -> Result<()> {
            seen.lock().unwrap().push(list);
            Ok(())
        })
        .unwrap();
    assert_eq!((asked.load(Ordering::SeqCst), seen.lock().unwrap().clone()), (1, vec![json!([1]), json!([2])]));
}

/// A refund that pays once, then waits for a person, and answers what it was told.
fn refund(paid: &AtomicUsize, run: &Run, timeout: Option<Duration>) -> Result<Outcome> {
    run.step("quote", || -> Result<usize> { Ok(paid.fetch_add(1, Ordering::SeqCst)) })?;
    let told: Option<Value> = run.wait_for("approval", timeout)?;
    run.done_with(&told)
}

// contract: JOB-33
#[test]
fn a_run_that_waits_ends_and_starts_again_with_the_answer_its_steps_kept_and_no_attempt_counted() {
    let mut f = fixture();
    let open = |f: &Fixture| f.store.queue::<Value>("refunds").attempts(1).keep_done(DAY).open().unwrap();
    let (queue, paid) = (open(&f), AtomicUsize::new(0));
    queue.id("41").add(&json!(1)).unwrap();
    queue.run_due(|_: Value, run: &Run| refund(&paid, run, Some(7 * DAY))).unwrap();
    let job = queue.get("41").unwrap().unwrap();
    assert_eq!((job.state, job.waits_for.as_deref(), job.attempt), (State::Blocked, Some("approval"), 0));
    assert_eq!(job.at, f.now() + 7 * DAY);
    let counts = queue.counts().unwrap();
    assert_eq!((counts.blocked, counts.scheduled), (1, 0));
    drop(queue);
    f.reopen();

    let queue = open(&f);
    f.clock.advance(DAY);
    assert_eq!(queue.run_due(|_: Value, run: &Run| refund(&paid, run, Some(7 * DAY))).unwrap(), 0);
    assert!(queue.answer("41", "approval", &json!({ "approved": true })).unwrap());
    assert!(!queue.answer("41", "approval", &json!({ "approved": false })).unwrap(), "the first answer counts");
    queue.run_due(|_: Value, run: &Run| refund(&paid, run, Some(7 * DAY))).unwrap();
    let job = queue.get("41").unwrap().unwrap();
    assert_eq!((job.state, job.result), (State::Done, Some(json!({ "approved": true }))));
    assert_eq!(paid.load(Ordering::SeqCst), 1, "its step ran once");
    assert_eq!(queue.answer("41", "approval", &1).unwrap_err().kind(), ErrorKind::NotFound, "its job is done");
}

// contract: JOB-33
#[test]
fn a_wait_that_is_over_gives_none_from_its_first_deadline_and_takes_no_answer_after() {
    let f = fixture();
    let queue = f.store.queue::<Value>("refunds").keep_done(DAY).open().unwrap();
    let paid = AtomicUsize::new(0);
    queue.id("41").add(&json!(1)).unwrap();
    queue.run_due(|_: Value, run: &Run| refund(&paid, run, Some(HOUR))).unwrap();
    f.clock.advance(HOUR);
    assert!(!queue.answer("41", "approval", &true).unwrap(), "the wait was over first");
    let seen = Arc::new(AtomicUsize::new(0));
    queue
        .run_due(|_: Value, run: &Run| {
            seen.fetch_add(1, Ordering::SeqCst);
            // a longer timeout in new code does not begin the wait again
            refund(&paid, run, Some(DAY))
        })
        .unwrap();
    assert_eq!(seen.load(Ordering::SeqCst), 1);
    assert_eq!(queue.get("41").unwrap().unwrap().result, Some(Value::Null));
}

// contract: JOB-33
#[test]
fn an_answer_that_comes_before_the_wait_or_as_the_run_ends_is_kept_for_it() {
    let f = fixture();
    let queue = f.store.queue::<Value>("refunds").keep_done(DAY).open().unwrap();
    queue.id("early").add(&json!(1)).unwrap();
    assert!(queue.answer("early", "approval", &"yes").unwrap());
    let paid = AtomicUsize::new(0);
    queue.run_due(|_: Value, run: &Run| refund(&paid, run, None)).unwrap();
    assert_eq!(queue.get("early").unwrap().unwrap().result, Some(json!("yes")));

    queue.id("meanwhile").add(&json!(1)).unwrap();
    let answering = queue.clone();
    queue
        .run_due(|_: Value, run: &Run| -> Result<Outcome> {
            let told: Result<Option<Value>> = run.wait_for("approval", None);
            if told.is_err() {
                assert!(answering.answer("meanwhile", "approval", &"just now")?);
            }
            run.done_with(&told?)
        })
        .unwrap();
    assert_eq!(queue.get("meanwhile").unwrap().unwrap().result, Some(json!("just now")));
}

// contract: JOB-33
#[test]
fn a_handler_that_swallows_the_end_of_its_wait_fails_its_attempt_loudly() {
    let f = fixture();
    let queue = f.store.queue::<Value>("refunds").attempts(1).open().unwrap();
    queue.id("41").add(&json!(1)).unwrap();
    queue
        .run_due(|_: Value, run: &Run| -> Result<()> {
            let _ = run.wait_for::<Value>("approval", None);
            Ok(())
        })
        .unwrap();
    let job = queue.get("41").unwrap().unwrap();
    assert_eq!(job.state, State::Failed);
    assert!(job.error.unwrap().contains("the handler caught what its wait"), "it never settles the job as done");
}

// contract: JOB-33
#[test]
fn an_answer_goes_with_the_value_it_was_given_for() {
    let f = fixture();
    let queue = f.store.queue::<Value>("refunds").open().unwrap();
    queue.id("41").add(&json!({ "cents": 100 })).unwrap();
    assert!(queue.answer("41", "approval", &true).unwrap());
    assert!(queue.update("41", &json!({ "cents": 1_000_000 })).unwrap());
    let paid = AtomicUsize::new(0);
    queue.run_due(|_: Value, run: &Run| refund(&paid, run, None)).unwrap();
    assert_eq!(state(&queue, "41"), State::Blocked, "a yes to the old value is no yes to the new one");
}

// contract: JOB-33
#[test]
fn a_programs_own_loop_settles_a_job_that_waits() {
    let f = fixture();
    let queue = f.store.queue::<Value>("refunds").open().unwrap();
    queue.id("41").add(&json!(1)).unwrap();
    let claimed = queue.claim().unwrap().unwrap();
    assert!(claimed.run().waiting().is_none());
    assert!(claimed.run().wait_for::<bool>("approval", HOUR).is_err());
    let waits = claimed.run().waiting().unwrap();
    claimed.settle(waits).unwrap();
    assert_eq!(state(&queue, "41"), State::Blocked);
}

// contract: JOB-34
#[test]
fn a_schedules_runs_hold_each_end_and_the_run_whose_process_died() {
    let mut f = fixture();
    let open = |f: &Fixture| f.store.schedule("sync").every(HOUR).attempts(1).keep_runs(DAY).open().unwrap();
    let schedule = open(&f);
    f.advance(HOUR);
    schedule.run_due(|run: &Run| run.done_with(&json!({ "rows": 812 }))).unwrap();
    let went_well = schedule.get().unwrap().unwrap().last_run.unwrap();
    f.advance(HOUR);
    schedule.run_due(|_run| Err::<(), _>("the remote is down")).unwrap();
    f.advance(HOUR);
    std::mem::forget(schedule.queue().claim().unwrap().expect("its third run"));
    let page = schedule.runs(&RunFilter::default().limit(1)).unwrap();
    assert_eq!((page.items[0].outcome, page.items[0].ended_at), (RunOutcome::Running, None));
    drop(schedule);
    f.reopen();

    let schedule = open(&f);
    let runs = schedule.runs(&RunFilter::default()).unwrap().items;
    let ends: Vec<_> = runs.iter().map(|run| (run.outcome, run.error.as_deref(), run.result.clone())).collect();
    assert_eq!(ends[0].0, RunOutcome::Died);
    assert!(runs[0].ended_at.is_some());
    assert_eq!(ends[1], (RunOutcome::Failed, Some("the remote is down"), None));
    assert_eq!(ends[2], (RunOutcome::Done, None, Some(json!({ "rows": 812 }))));
    let rest = schedule.runs(&RunFilter::default().after(page.next.unwrap())).unwrap();
    assert_eq!(rest.items, runs[1..], "a page goes on where the one before ended");
    let job = schedule.get().unwrap().unwrap();
    assert_eq!(job.last_success, Some(went_well), "a run that failed since leaves it");
    f.advance(2 * DAY);
    assert_eq!(super::maintain(&f.store).unwrap().runs, 3);
}

// contract: JOB-34
#[test]
fn a_queues_runs_are_read_by_id_and_a_queue_that_keeps_none_has_none() {
    let f = fixture();
    let queue = f.store.queue::<Value>("imports").backoff(SECOND, SECOND).keep_runs(DAY).open().unwrap();
    let plain = f.store.queue::<Value>("plain").open().unwrap();
    for queue in [&queue, &plain] {
        queue.id("a").add(&json!(1)).unwrap();
        queue.id("b").add(&json!(2)).unwrap();
        throws(queue, "once");
        f.clock.advance(MINUTE);
        queue.run_due(|_: Value, _run| -> Result<()> { Ok(()) }).unwrap();
    }
    assert!(plain.runs(&RunFilter::default()).unwrap().items.is_empty());
    let of_a = queue.runs(&RunFilter::id("a")).unwrap().items;
    let ends: Vec<_> = of_a.iter().map(|run| (run.id.as_deref(), run.attempt, run.outcome)).collect();
    assert_eq!(ends, [(Some("a"), 2, RunOutcome::Done), (Some("a"), 1, RunOutcome::Retried)]);
}

#[test]
fn a_run_says_whether_it_is_its_jobs_last_attempt() {
    let f = fixture();
    let queue = f.store.queue::<Value>("imports").attempts(2).backoff(SECOND, SECOND).open().unwrap();
    queue.add(&json!(1)).unwrap();
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    for _ in 0..2 {
        queue
            .run_due(|_: Value, run: &Run| {
                seen.lock().unwrap().push(run.last_attempt());
                Err::<(), _>("again")
            })
            .unwrap();
        f.clock.advance(MINUTE);
    }
    assert_eq!(*seen.lock().unwrap(), [false, true]);
}

/// The rows 0.15.0 wrote of a queue with a job of each kind: one waiting,
/// one running as its process died, one failed, one done and held by dedupe.
const WRITTEN_BY_V0_15: &str = "
insert into _tinystore_jobs_queues (id, name, kind, in_group) values (1, 'imports', 'queue', 0);
insert into _tinystore_jobs (queue, next, id, key, at, attempt, value) values
    (1, 1791547200000, 1, 'waits', 1791547200000, 0, x'7b226964223a317d'),
    (1, 1791547200001, 2, 'ran', 1791547200001, 0, x'32');
insert into _tinystore_jobs_keys (queue, key, next, id) values
    (1, 'waits', 1791547200000, 1), (1, 'ran', 1791547200001, 2);
insert into _tinystore_jobs_leases (id, queue, next, attempt, until) values (2, 1, 1791547200001, 1, 1791547230001);
insert into _tinystore_jobs_steps (job, name, answer, at) values (2, 'charge', x'3431', 1791547200002);
insert into _tinystore_jobs_failed (queue, id, key, at, attempt, failed, error, value) values
    (1, 3, 'failed', 1791547100000, 1, 1791547100005, 'down', x'33');
insert into _tinystore_jobs_done (queue, key, until, at, attempt, value, ran, took) values
    (1, 'done', 1791633600000, 1791547100000, 1, x'34', 1791547100000, 7);
update _tinystore_jobs_meta set value = 4 where name = 'ids';";

// contract: STORE-11, JOB-31
#[test]
fn a_store_0_15_wrote_opens_with_its_jobs_as_they_were() {
    let mut f = fixture();
    f.store.close().unwrap();
    let path = f.dir.path().join("jobs.db");
    let file = crate::sqlite::File::open(&path, crate::sqlite::Config::default()).unwrap();
    file.migrate("jobs", &super::engine::MIGRATIONS[..4]).unwrap();
    let written = |tx: &rusqlite::Connection| {
        tx.execute_batch(WRITTEN_BY_V0_15).map_err(|error| crate::sqlite::sql_error("a test", error))
    };
    file.transaction(|tx| written(tx)).unwrap();
    file.close().unwrap();
    f.reopen();

    let queue = f.store.queue::<Value>("imports").attempts(3).dedupe(DAY).open().unwrap();
    f.clock.advance(SECOND);
    assert_eq!(state(&queue, "waits"), State::Waiting);
    assert_eq!(state(&queue, "failed"), State::Failed);
    let done = queue.get("done").unwrap().unwrap();
    assert_eq!((done.state, done.result), (State::Done, None));
    assert!(!queue.id("done").add(&json!(5)).unwrap(), "its dedupe holds it as 0.15 promised");
    let (asked, check) = answers(Found::NotDone);
    let steps = Arc::new(AtomicUsize::new(0));
    queue
        .check(check)
        .run_due(|_: Value, run: &Run| -> Result<()> {
            if run.id() == Some("ran") {
                let kept: u64 = run.step("charge", || -> Result<u64> { panic!("the step was kept") })?;
                steps.fetch_add(usize::try_from(kept).unwrap(), Ordering::SeqCst);
            }
            Ok(())
        })
        .unwrap();
    assert_eq!((asked.load(Ordering::SeqCst), steps.load(Ordering::SeqCst)), (1, 41));

    // and 0.15, which lacks the step, refuses the file
    f.store.close().unwrap();
    let file = crate::sqlite::File::open(&path, crate::sqlite::Config::default()).unwrap();
    let refused = file.migrate("jobs", &super::engine::MIGRATIONS[..4]).unwrap_err();
    assert!(refused.to_string().contains("a newer program migrated it"), "{refused}");
}
