use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use super::*;
use crate::ErrorKind;
use crate::kv::fixture::*;

/// A function that counts its runs and answers with the count.
fn counting(runs: &AtomicUsize) -> impl Fn() -> Result<String> + '_ {
    move || Ok(format!("receipt {}", runs.fetch_add(1, Ordering::SeqCst) + 1))
}

// contract: KV-11
#[test]
fn a_run_keeps_its_answer_and_runs_a_key_once() {
    let f = fixture();
    let charges = f.store.once::<String>("charges").open().unwrap();
    let runs = AtomicUsize::new(0);
    let charge = counting(&runs);
    assert_eq!(charges.run("req-7", &charge).unwrap(), "receipt 1");
    assert_eq!(charges.run("req-7", &charge).unwrap(), "receipt 1", "the kept answer; nothing ran");
    assert_eq!(charges.get("req-7").unwrap().as_deref(), Some("receipt 1"));

    f.clock.advance(DAY - Duration::from_millis(1));
    assert_eq!(charges.run("req-7", &charge).unwrap(), "receipt 1");
    f.clock.advance(Duration::from_millis(1));
    assert_eq!(charges.run("req-7", &charge).unwrap(), "receipt 2", "kept a day");

    assert!(charges.delete("req-7").unwrap());
    assert_eq!(charges.run("req-7", &charge).unwrap(), "receipt 3");
    assert_eq!(charges.under("tenant-7").run("req-7", &charge).unwrap(), "receipt 4", "a branch keeps its own");
    assert_eq!(charges.under("tenant-7").run("req-7", &charge).unwrap(), "receipt 4");

    let hourly = f.store.once::<String>("hourly").keep(HOUR).open().unwrap();
    assert_eq!(hourly.run("req-7", &charge).unwrap(), "receipt 5");
    f.clock.advance(HOUR);
    assert_eq!(hourly.run("req-7", &charge).unwrap(), "receipt 6");
    assert_eq!(f.store.bucket::<String>("charges").open().unwrap_err().kind(), ErrorKind::Invalid);
}

// contract: KV-11
#[test]
fn an_error_keeps_nothing_and_a_panic_lets_its_key_go() {
    let f = fixture();
    let imports = f.store.once::<i64>("imports").open().unwrap();
    let declined = imports.run("file-1", || Err(Error::invalid("the provider said no"))).unwrap_err();
    assert_eq!(declined.to_string(), "the provider said no: invalid", "the function's error, as it was");
    assert_eq!(imports.get("file-1").unwrap(), None);

    let panicked = catch_unwind(AssertUnwindSafe(|| imports.run("file-1", || -> Result<i64> { panic!("a bug") })));
    assert!(panicked.is_err());
    assert_eq!(imports.run("file-1", || Ok::<_, Error>(7)).unwrap(), 7, "the run after an error and a panic");
}

/// A function that tells the test it started, then waits for its word.
fn slow(started: mpsc::Sender<()>, release: mpsc::Receiver<()>, answer: Result<i64>) -> impl FnOnce() -> Result<i64> {
    move || {
        started.send(()).unwrap();
        release.recv().unwrap();
        answer
    }
}

// contract: KV-11
#[test]
fn a_run_waits_for_the_run_of_its_key_and_takes_its_answer() {
    let f = fixture();
    let imports = f.store.once::<i64>("imports").open().unwrap();
    let (started, starting) = mpsc::channel();
    let (release, released) = mpsc::channel();
    thread::scope(|scope| {
        let first = scope.spawn(|| imports.run("file-1", slow(started, released, Ok(7))));
        starting.recv().unwrap();
        let second = scope.spawn(|| imports.run("file-1", || -> Result<i64> { panic!("ran beside its key's run") }));
        assert_eq!(imports.run("file-2", || Ok::<_, Error>(9)).unwrap(), 9, "a key apart runs at once");
        thread::sleep(Duration::from_millis(20));
        assert!(!second.is_finished(), "the second run waits");
        release.send(()).unwrap();
        assert_eq!(first.join().unwrap().unwrap(), 7);
        assert_eq!(second.join().unwrap().unwrap(), 7, "and returns the first one's answer");
    });
}

// contract: KV-11
#[test]
fn an_answer_too_large_to_keep_still_reaches_the_runs_that_waited_for_it() {
    // past the 1 MiB a value of kv.db holds: before, each waiter woke to
    // nothing kept and ran the function itself, one after another
    let f = fixture();
    let panels = f.store.once::<String>("panels").open().unwrap();
    let table = "x".repeat(2 << 20);
    let (started, starting) = mpsc::channel();
    let (release, released) = mpsc::channel();
    thread::scope(|scope| {
        let (panels, table) = (&panels, &table);
        let first = scope.spawn(move || {
            panels.run("panel-7", move || {
                started.send(()).unwrap();
                released.recv().unwrap();
                Ok::<_, Error>(table.clone())
            })
        });
        starting.recv().unwrap();
        let waiting: Vec<_> = (0..3)
            .map(|_| scope.spawn(|| panels.run("panel-7", || -> Result<String> { panic!("ran beside its key's run") })))
            .collect();
        thread::sleep(Duration::from_millis(100));
        assert!(waiting.iter().all(|run| !run.is_finished()), "the runs wait");
        release.send(()).unwrap();
        assert_eq!(first.join().unwrap().unwrap().len(), table.len());
        for run in waiting {
            assert_eq!(run.join().unwrap().unwrap().len(), table.len(), "the answer of the run it waited for");
        }
    });
    let runs = AtomicUsize::new(0);
    assert_eq!(panels.run("panel-7", counting(&runs)).unwrap(), "receipt 1", "nothing was kept: the next run runs");
}

// contract: KV-11
#[test]
fn a_run_after_one_that_failed_runs_its_own_function() {
    let f = fixture();
    let imports = f.store.once::<i64>("imports").open().unwrap();
    let (started, starting) = mpsc::channel();
    let (release, released) = mpsc::channel();
    thread::scope(|scope| {
        let gone = Err(Error::not_found("the file is gone"));
        let first = scope.spawn(|| imports.run("file-3", slow(started, released, gone)));
        starting.recv().unwrap();
        let second = scope.spawn(|| imports.run("file-3", || Ok::<_, Error>(8)));
        release.send(()).unwrap();
        assert_eq!(first.join().unwrap().unwrap_err().kind(), ErrorKind::NotFound);
        assert_eq!(second.join().unwrap().unwrap(), 8);
    });
}

#[test]
fn a_run_takes_the_callers_own_error_type() {
    #[derive(Debug)]
    enum Payment {
        Declined,
        Store(Error),
    }
    impl From<Error> for Payment {
        fn from(error: Error) -> Self {
            Payment::Store(error)
        }
    }
    let f = fixture();
    let charges = f.store.once::<String>("charges").open().unwrap();
    let declined = charges.run("req-1", || Err(Payment::Declined));
    assert!(matches!(declined, Err(Payment::Declined)));
    let refused = charges.under("").run("req-1", || Ok::<_, Payment>("never".to_owned()));
    assert!(matches!(refused, Err(Payment::Store(error)) if error.kind() == ErrorKind::Invalid));
}

// contract: DUR-07
#[test]
fn a_run_of_a_key_inside_its_own_run_fails_rather_than_waits() {
    let f = fixture();
    let imports = f.store.once::<i64>("imports").open().unwrap();
    let inner = imports.run("file-1", || imports.run("file-1", || Ok::<_, Error>(1)));
    let error = inner.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Invalid, "{error}");
    assert_eq!(imports.run("file-1", || Ok::<_, Error>(2)).unwrap(), 2, "the outer run let its key go");
}

// contract: STORE-10
#[cfg(feature = "async")]
#[test]
fn a_run_tried_in_a_point_read_is_refused_before_it_claims_its_key() {
    let f = fixture();
    let charges = f.store.once::<String>("charges").open().unwrap();
    let runs = AtomicUsize::new(0);
    let charge = counting(&runs);
    assert!(charges.get("req-0").unwrap().is_none(), "a reader left idle: the refusal is the run's");
    let tried = crate::polled::without_waiting(|| charges.run("req-7", &charge));
    assert!(tried.is_none(), "a run may wait for another under way");
    assert_eq!(runs.load(Ordering::SeqCst), 0, "nothing ran");
    assert_eq!(charges.run("req-7", &charge).unwrap(), "receipt 1", "nor was its key claimed");
}

// contract: KV-30
#[test]
fn a_key_run_with_another_input_is_a_conflict_while_its_answer_is_kept_and_while_it_runs() {
    let f = fixture();
    let orders = f.store.once::<i64>("orders").open().unwrap();
    let place = |item: &str, id: i64| orders.key("key-1").input(&item).run(|| Ok::<_, Error>(id));
    assert_eq!(place("lamp", 1).unwrap(), 1);
    assert_eq!(place("lamp", 2).unwrap(), 1, "the same request again");
    let refused = place("chair", 3).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Conflict);
    assert_eq!(refused.to_string(), "kv once orders: key \"key-1\": the key was run with another input: conflict");
    assert_eq!(orders.run("key-1", || Ok::<_, Error>(4)).unwrap(), 1, "no input asks for the key's answer");
    assert_eq!(orders.get("key-1").unwrap(), Some(1));
    f.clock.advance(DAY);
    assert_eq!(place("chair", 5).unwrap(), 5, "past keep the key is free");

    orders.run("key-2", || Ok::<_, Error>(6)).unwrap();
    assert_eq!(orders.key("key-2").input("lamp").run(|| Ok::<_, Error>(7)).unwrap(), 6, "kept without an input");

    let (started, starting) = mpsc::channel();
    let (release, released) = mpsc::channel();
    thread::scope(|scope| {
        let first = scope.spawn(|| orders.key("key-3").input("lamp").run(slow(started, released, Ok(8))));
        starting.recv().unwrap();
        let other = orders.key("key-3").input("chair").run(|| -> Result<i64> { panic!("ran beside its key's run") });
        assert_eq!(other.unwrap_err().kind(), ErrorKind::Conflict, "at once, waiting for nothing");
        release.send(()).unwrap();
        assert_eq!(first.join().unwrap().unwrap(), 8);
    });
}

// contract: KV-30
#[test]
fn an_input_is_kept_for_any_answer_encrypted_ones_and_ones_of_the_largest_size_too() {
    let f = fixture();
    let sealed = f.store.once::<Option<String>>("sealed").encrypted().open().unwrap();
    for answer in [None, Some("receipt".to_owned())] {
        let key = format!("{answer:?}");
        let run = |input: i64| sealed.key(&key).input(&input).run(|| Ok::<_, Error>(answer.clone()));
        assert_eq!(run(1).unwrap(), answer);
        assert_eq!(run(1).unwrap(), answer);
        assert_eq!(run(2).unwrap_err().kind(), ErrorKind::Conflict);
    }
    let counts = f.store.once::<i64>("counts").open().unwrap();
    assert_eq!(counts.key("n").input(&1).run(|| Ok::<_, Error>(-7)).unwrap(), -7);
    assert_eq!(counts.get("n").unwrap(), Some(-7));
    // a text's row is its bytes and one that says it is text
    let largest = "x".repeat((1 << 20) - 1);
    let pages = f.store.once::<String>("pages").open().unwrap();
    pages.key("p").input(&1).run(|| Ok::<_, Error>(largest.clone())).unwrap();
    assert_eq!(pages.get("p").unwrap(), Some(largest), "the input takes none of the answer's room");
}

// contract: KV-30
#[test]
fn an_input_that_is_not_json_fails_the_run_before_anything_runs() {
    let f = fixture();
    let orders = f.store.once::<i64>("orders").open().unwrap();
    let no_json = std::collections::HashMap::from([((1, 2), 3)]);
    let refused = orders.key("key-1").input(&no_json).run(|| -> Result<i64> { panic!("ran") }).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Invalid, "{refused}");
}

// contract: STORE-11, KV-30
#[test]
fn answers_of_the_release_before_answer_any_input_and_it_refuses_a_file_this_one_opened() {
    let f = fixture();
    let orders = f.store.once::<i64>("orders").open().unwrap();
    orders.run("key-1", || Ok::<_, Error>(1)).unwrap();
    drop(orders);
    let path = f.dir.path().join("kv.db");
    f.store.close().unwrap();
    // 0.15 wrote an answer's row as a bucket's, which one without an input still is, and knows its first step alone
    let file = crate::sqlite::File::open(&path, crate::sqlite::Config::default()).unwrap();
    let first = &crate::kv::engine::MIGRATIONS[..1];
    let refused = file.migrate("kv", first).unwrap_err();
    assert!(refused.to_string().contains("a newer program migrated it"), "{refused}");
    let back = "delete from _tinystore_migrations where history = 'kv' and version >= 2";
    file.transaction(|tx| tx.execute_batch(back).map_err(|error| crate::sqlite::sql_error("a test", error))).unwrap();
    file.migrate("kv", first).unwrap();
    file.close().unwrap();

    let f = f.reopen();
    let orders = f.store.once::<i64>("orders").open().unwrap();
    let again = orders.key("key-1").input("lamp").run(|| -> Result<i64> { panic!("its work is done") });
    assert_eq!(again.unwrap(), 1);
}
