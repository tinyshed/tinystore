use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use crate::kv::fixture::*;
use crate::kv::{Allowance, RateLimit};
use crate::{CancellationToken, ErrorKind, Options, Result, Store};

/// A limit of one request a second, its one of now used.
fn used_up(f: &Fixture) -> RateLimit {
    let api = f.store.rate_limit("remote").rate(1, SECOND).open().unwrap();
    assert!(api.allow("account-1").unwrap().ok);
    api
}

/// An `allow` that waits on a thread of its own, in line as this returns.
fn in_line(api: &RateLimit, wait: Duration, token: &CancellationToken) -> Receiver<Result<Allowance>> {
    let before = api.scope.kv.turns().waiting();
    let (answered, answer) = channel();
    let (limit, token) = (api.clone(), token.clone());
    thread::spawn(move || answered.send(token.run(|| limit.key("account-1").wait(wait).allow())));
    eventually("the caller is in line", || api.scope.kv.turns().waiting() == before + 1);
    answer
}

fn waiting(api: &RateLimit, wait: Duration) -> Receiver<Result<Allowance>> {
    in_line(api, wait, &CancellationToken::new())
}

/// The answer a caller in line gets within a time no test of a moved clock takes.
fn answered(answer: &Receiver<Result<Allowance>>) -> Result<Allowance> {
    answer.recv_timeout(Duration::from_secs(20)).expect("an answer")
}

fn advance(f: &Fixture, by: Duration) {
    f.clock.advance(by);
    f.store.clock_moved();
}

// contract: KV-26
#[test]
fn callers_pass_in_the_order_they_came_and_one_that_does_not_wait_passes_behind_them() {
    let f = fixture();
    let api = used_up(&f);
    let callers: Vec<_> = (0..3).map(|_| waiting(&api, MINUTE)).collect();
    let (asked, after) = (f.store.now(), |n: u32| Some(f.store.now() + n * SECOND));
    let refused = api.allow("account-1").unwrap();
    assert_eq!((refused.ok, refused.left, refused.retry_at), (false, 0, after(4)), "behind the three");
    assert_eq!(api.peek("account-1").unwrap(), refused);
    assert!(api.allow("account-2").unwrap().ok, "another key has no line");

    for (place, caller) in callers.iter().enumerate() {
        assert!(callers[place..].iter().all(|later| later.try_recv().is_err()), "nobody passes early");
        advance(&f, SECOND);
        assert!(answered(caller).unwrap().ok, "{place} passes as its turn comes");
    }
    assert_eq!(f.store.now(), asked + 3 * SECOND);
    assert!(!api.allow("account-1").unwrap().ok, "each used its one");
    advance(&f, SECOND);
    assert!(api.allow("account-1").unwrap().ok, "the line is gone");
}

// contract: KV-26
#[test]
fn a_turn_that_cannot_come_within_the_wait_is_refused_at_once() {
    let f = fixture();
    let api = used_up(&f);
    let first = waiting(&api, 5 * SECOND);
    let refused = api.key("account-1").wait(Duration::from_millis(1500)).allow().unwrap();
    assert_eq!((refused.ok, refused.retry_at), (false, Some(f.store.now() + 2 * SECOND)), "the second's turn");
    assert!(first.try_recv().is_err(), "the first waits on");
    advance(&f, SECOND);
    assert!(answered(&first).unwrap().ok);
}

// contract: KV-27
#[test]
fn a_caller_that_cancels_leaves_its_turn_to_the_next() {
    let f = fixture();
    let api = used_up(&f);
    let token = CancellationToken::new();
    let gone = in_line(&api, MINUTE, &token);
    let next = waiting(&api, MINUTE);
    token.cancel();
    let cancelled = answered(&gone).unwrap_err();
    assert_eq!(cancelled.kind(), ErrorKind::Cancelled, "{cancelled}");
    advance(&f, SECOND);
    assert!(answered(&next).unwrap().ok, "the first turn is the next caller's");

    let timed = CancellationToken::timeout(Duration::from_millis(20));
    let late = timed.run(|| api.key("account-1").wait(MINUTE).allow()).unwrap_err();
    assert_eq!(late.kind(), ErrorKind::Cancelled, "a token's timeout ends the wait: {late}");
    advance(&f, SECOND);
    assert!(api.key("account-1").wait(SECOND).allow().unwrap().ok, "and it used nothing");
}

// contract: KV-27
#[test]
fn a_pause_set_while_callers_wait_holds_the_patient_and_refuses_the_others() {
    let f = fixture();
    let api = used_up(&f);
    let hurried = waiting(&api, 10 * SECOND);
    let patient = waiting(&api, 5 * MINUTE);
    let ends = f.store.now() + MINUTE;
    api.pause("account-1", ends).unwrap();
    let refused = answered(&hurried).unwrap();
    assert_eq!((refused.ok, refused.retry_at), (false, Some(ends)), "refused now, and not ten seconds later");
    advance(&f, 59 * SECOND);
    thread::sleep(Duration::from_millis(20));
    assert!(patient.try_recv().is_err(), "nothing passes before the pause ends");
    advance(&f, SECOND);
    assert!(answered(&patient).unwrap().ok);

    api.pause("account-1", MINUTE).unwrap();
    let freed = waiting(&api, 5 * MINUTE);
    api.reset("account-1").unwrap();
    assert!(answered(&freed).unwrap().ok, "a reset lets the first in line through at once");
}

// contract: KV-27
#[test]
fn a_close_answers_everybody_in_line_and_a_transaction_never_waits() {
    let f = fixture();
    let api = used_up(&f);
    let refused = f.store.tx(|_| api.key("account-1").wait(SECOND).allow()).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Invalid, "{refused}");
    assert_eq!(refused.reason(), Some("tx/slow-call"));
    let never = api.key("account-1").wait(SECOND).allow_n(2).unwrap_err();
    assert_eq!(never.kind(), ErrorKind::Invalid, "past the burst, which no wait helps: {never}");

    let callers = [waiting(&api, MINUTE), waiting(&api, MINUTE)];
    f.store.close().unwrap();
    for caller in &callers {
        let closed = answered(caller).unwrap_err();
        assert_eq!(closed.kind(), ErrorKind::Closed, "{closed}");
    }
    assert_eq!(api.key("account-1").wait(SECOND).allow().unwrap_err().kind(), ErrorKind::Closed);
}

// contract: KV-09, KV-26
#[test]
fn many_callers_on_the_systems_clock_all_pass_and_no_faster_than_the_rate() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Options { background: false, ..Options::default() }).unwrap();
    let api = store.rate_limit("remote").rate(200, SECOND).burst(10).open().unwrap();
    let began = std::time::Instant::now();
    thread::scope(|scope| {
        for _ in 0..60 {
            scope.spawn(|| assert!(api.key("k").wait(MINUTE).allow().unwrap().ok));
        }
    });
    let least = Duration::from_millis(5 * (60 - 10));
    assert!(began.elapsed() >= least, "sixty in {:?}, a burst of ten and one every 5 ms", began.elapsed());
    assert_eq!(api.scope.kv.turns().waiting(), 0);
    store.close().unwrap();
}
