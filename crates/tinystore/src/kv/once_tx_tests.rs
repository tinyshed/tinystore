use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::json;

use super::*;
use crate::kv::fixture::*;

/// Answers kept in kv.db, run in a transaction of the store.
fn orders(f: &Fixture) -> Once<i64> {
    f.store.once::<i64>("orders").open().unwrap()
}

// contract: KV-32
#[test]
fn an_answer_commits_with_what_its_transaction_wrote_or_neither_does() {
    let f = fixture();
    let (orders, rows) = (orders(&f), f.store.bucket::<String>("rows").open().unwrap());
    let place = |item: &str, fails: bool| {
        f.store.tx(|tx| {
            let id = tx.with(&orders).key("key-1").input(&json!({ "item": item })).run(|| {
                tx.with(&rows).set("1", &item.to_owned())?;
                Ok::<_, Error>(1)
            })?;
            if fails { Err(Error::invalid("the process died here")) } else { Ok(id) }
        })
    };
    place("lamp", true).unwrap_err();
    assert_eq!((orders.get("key-1").unwrap(), rows.get("1").unwrap()), (None, None), "neither was kept");
    assert_eq!(place("lamp", false).unwrap(), 1);
    assert_eq!((orders.get("key-1").unwrap(), rows.get("1").unwrap().as_deref()), (Some(1), Some("lamp")));
    rows.delete("1").unwrap();
    assert_eq!(place("lamp", false).unwrap(), 1, "the kept answer");
    assert_eq!(rows.get("1").unwrap(), None, "and nothing ran");
    let refused = place("chair", false).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Conflict, "{refused}");
    assert!(refused.to_string().contains("key-1"), "{refused}");
}

// contract: KV-32
#[test]
fn a_run_outside_waits_for_the_transaction_that_runs_its_key_to_commit() {
    let f = fixture();
    let orders = orders(&f);
    let (started, starting) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    thread::scope(|scope| {
        let (store, orders) = (&f.store, &orders);
        let inside = scope.spawn(move || {
            store.tx(|tx| {
                let id = tx.with(orders).run("key-1", || Ok::<_, Error>(1))?;
                started.send(()).unwrap();
                released.recv().unwrap();
                Ok::<_, Error>(id)
            })
        });
        starting.recv().unwrap();
        let outside = scope.spawn(|| orders.run("key-1", || -> Result<i64> { panic!("ran beside the transaction") }));
        thread::sleep(Duration::from_millis(20));
        assert!(!outside.is_finished(), "the answer is not there to read before the commit");
        release.send(()).unwrap();
        assert_eq!((inside.join().unwrap().unwrap(), outside.join().unwrap().unwrap()), (1, 1));
    });
}

// contract: KV-32
#[test]
fn a_run_under_way_outside_is_a_conflict_inside_and_one_inside_itself_is_invalid() {
    let f = fixture();
    let orders = orders(&f);
    let refused = orders.run("key-1", || {
        let inside = thread::scope(|scope| {
            scope.spawn(|| f.store.tx(|tx| tx.with(&orders).run("key-1", || Ok::<_, Error>(2)))).join().unwrap()
        });
        assert_eq!(inside.unwrap_err().kind(), ErrorKind::Conflict);
        Ok::<_, Error>(1)
    });
    assert_eq!(refused.unwrap(), 1);
    let nested = f.store.tx(|tx| tx.with(&orders).run("key-2", || tx.with(&orders).run("key-2", || Ok::<_, Error>(3))));
    assert_eq!(nested.unwrap_err().kind(), ErrorKind::Invalid);
    assert_eq!(orders.run("key-2", || Ok::<_, Error>(4)).unwrap(), 4, "the transaction let its key go");
}

// contract: KV-32
#[test]
fn a_function_that_failed_inside_lets_the_transaction_run_it_again() {
    let f = fixture();
    let orders = orders(&f);
    let placed = f.store.tx(|tx| {
        let first = tx.with(&orders).run("key-1", || Err::<i64, _>(Error::invalid("no stock")));
        assert_eq!(first.unwrap_err().kind(), ErrorKind::Invalid);
        let second = tx.with(&orders).run("key-1", || Ok::<_, Error>(7))?;
        assert_eq!(tx.with(&orders).get("key-1")?, Some(7), "the transaction sees what it kept");
        assert_eq!(tx.with(&orders).run("key-1", || Ok::<_, Error>(8))?, 7);
        Ok::<_, Error>(second)
    });
    assert_eq!(placed.unwrap(), 7);
    let reports = f.store.once::<String>("reports").open().unwrap();
    let large = f.store.tx(|tx| tx.with(&reports).run("r", || Ok::<_, Error>("x".repeat(2 << 20))).map(drop));
    assert_eq!(large.unwrap_err().kind(), ErrorKind::Limit, "rows never commit without their answer");
}
