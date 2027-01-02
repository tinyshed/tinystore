use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::SystemTime;

use super::*;
use crate::ErrorKind;
use crate::kv::Allowance;
use crate::kv::{self, fixture::*};

fn allowed(left: u64) -> Allowance {
    Allowance { ok: true, left, retry_at: None, windows: Vec::new() }
}

// contract: KV-09
#[test]
fn a_rate_limit_lets_a_burst_through_then_its_rate() {
    let f = fixture();
    let api = f.store.rate_limit("api").rate(3, 3 * SECOND).burst(3).open().unwrap().under("tenant-7");
    for left in [2, 1, 0] {
        assert_eq!(api.allow("user-1").unwrap(), allowed(left));
    }
    let refused = api.allow("user-1").unwrap();
    assert!(!refused.ok);
    assert_eq!(refused.retry_at, Some(f.store.now() + SECOND));
    assert!(api.allow("user-2").unwrap().ok, "another key has its own burst");

    f.clock.advance(SECOND);
    assert_eq!(api.allow("user-1").unwrap(), allowed(0), "a second later, one more");
    assert!(!api.allow("user-1").unwrap().ok, "but not two");
}

// contract: KV-09
#[test]
fn requests_asked_together_pass_together_or_not_at_all() {
    let f = fixture();
    let uploads = f.store.rate_limit("uploads").rate(10, SECOND).open().unwrap();
    assert_eq!(uploads.allow_n("k", 7).unwrap(), allowed(3));
    let refused = uploads.allow_n("k", 4).unwrap();
    assert_eq!((refused.ok, refused.left), (false, 3));
    assert_eq!(refused.retry_at, Some(f.store.now() + std::time::Duration::from_millis(100)));
    assert_eq!(uploads.allow_n("k", 3).unwrap(), allowed(0));
    assert_eq!(uploads.allow_n("k", 11).unwrap_err().kind(), ErrorKind::Invalid, "past the burst never passes");
    assert_eq!(uploads.allow_n("k", 0).unwrap_err().kind(), ErrorKind::Invalid);
}

#[test]
fn a_rate_limits_times_outlive_a_restart() {
    let f = fixture();
    let login = f.store.rate_limit("login").rate(2, MINUTE).open().unwrap();
    assert!(login.allow("ip").unwrap().ok && login.allow("ip").unwrap().ok);
    let f = f.reopen();
    let login = f.store.rate_limit("login").rate(2, MINUTE).open().unwrap();
    let refused = login.allow("ip").unwrap();
    assert_eq!((refused.ok, refused.retry_at), (false, Some(f.store.now() + 30 * SECOND)));
}

#[test]
fn a_quiet_key_is_forgotten_once_its_time_has_come() {
    let f = fixture();
    let api = f.store.rate_limit("api").rate(1, SECOND).burst(5).open().unwrap();
    api.allow_n("k", 5).unwrap();
    kv::maintain(&f.store).unwrap();
    assert_eq!(f.rows("_tinystore_kv_cells"), 1);
    f.clock.advance(5 * SECOND);
    kv::maintain(&f.store).unwrap();
    assert_eq!(f.rows("_tinystore_kv_cells"), 0, "maintenance deleted the quiet key");
    assert_eq!(api.allow("k").unwrap(), allowed(4), "a whole burst again");
}

// contract: KV-09
#[test]
fn requests_racing_for_a_key_pass_no_more_than_the_burst() {
    let f = fixture();
    let race = f.store.rate_limit("race").rate(50, HOUR).open().unwrap();
    let passed = AtomicU64::new(0);
    thread::scope(|scope| {
        for _ in 0..16 {
            scope.spawn(|| {
                for _ in 0..20 {
                    if race.allow("k").unwrap().ok {
                        passed.fetch_add(1, Ordering::SeqCst);
                    }
                }
            });
        }
    });
    assert_eq!(passed.load(Ordering::SeqCst), 50);
}

#[test]
fn a_rate_limit_without_a_rate_does_not_open() {
    let f = fixture();
    let cases = [
        f.store.rate_limit("bad"),
        f.store.rate_limit("bad").rate(0, SECOND),
        f.store.rate_limit("bad").rate(5, std::time::Duration::ZERO),
        f.store.rate_limit("bad").rate(2, std::time::Duration::from_nanos(1)),
        f.store.rate_limit("bad").rate(1, SECOND).burst(0),
        f.store.rate_limit("bad").rate(1, 100 * 365 * DAY),
    ];
    for builder in cases {
        let error = builder.open().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Invalid, "{error}");
    }
    f.store.bucket::<i64>("taken").open().unwrap();
    assert!(f.store.rate_limit("taken").rate(1, SECOND).open().is_err(), "a bucket's name");
}

// contract: KV-09
#[test]
fn peek_uses_nothing_and_reset_gives_a_key_its_whole_burst() {
    let f = fixture();
    let login = f.store.rate_limit("login").rate(3, MINUTE).open().unwrap();
    assert_eq!(login.peek("ip").unwrap(), allowed(2), "the answer one request would get");
    assert_eq!(login.peek("ip").unwrap(), allowed(2), "and nothing was used");
    login.allow_n("ip", 3).unwrap();
    assert!(!login.peek("ip").unwrap().ok);
    login.reset("ip").unwrap();
    assert_eq!(login.allow("ip").unwrap(), allowed(2));
}

#[test]
fn a_key_due_past_a_smaller_burst_has_none_left() {
    let f = fixture();
    let wide = f.store.rate_limit("api").rate(1, SECOND).burst(5).open().unwrap();
    for _ in 0..5 {
        assert!(wide.allow("k").unwrap().ok);
    }
    drop(wide);
    let narrow = f.store.rate_limit("api").rate(1, SECOND).burst(2).open().unwrap();
    let refused = narrow.allow("k").unwrap();
    assert!(!refused.ok);
    assert_eq!(refused.left, 0, "a key due past the burst has no spare capacity");
}

#[test]
fn a_damaged_time_lets_nothing_through() {
    let f = fixture();
    let api = f.store.rate_limit("api").rate(1, SECOND).burst(5).open().unwrap();
    let (allowance, due) = api.decide(i64::MAX - 1, f.store.now(), 1);
    assert_eq!((allowance.ok, allowance.left, due), (false, 0, i64::MAX - 1));
}

fn refused_until(until: SystemTime) -> Allowance {
    Allowance { ok: false, left: 0, retry_at: Some(until), windows: Vec::new() }
}

// contract: KV-22
#[test]
fn a_paused_key_passes_nothing_until_its_pause_ends_then_one_request_and_its_rate() {
    let f = fixture();
    let api = f.store.rate_limit("api").rate(20, SECOND).burst(20).open().unwrap();
    let until = f.store.now() + MINUTE;
    assert!(api.allow("account-1").unwrap().ok);
    api.pause("account-1", until).unwrap();
    assert_eq!(api.allow("account-1").unwrap(), refused_until(until));
    assert_eq!(api.peek("account-1").unwrap(), refused_until(until));
    assert!(api.allow("account-2").unwrap().ok, "another key is not paused");
    assert!(api.under("eu").allow("account-1").unwrap().ok, "nor the same key in another branch");

    f.clock.advance(MINUTE - std::time::Duration::from_millis(1));
    assert_eq!(api.allow("account-1").unwrap(), refused_until(until), "a millisecond before");
    f.clock.advance(std::time::Duration::from_millis(1));
    assert_eq!(api.peek("account-1").unwrap(), allowed(0));
    assert_eq!(api.allow("account-1").unwrap(), allowed(0), "one as the pause ends");
    let next = api.allow("account-1").unwrap();
    assert_eq!(next, refused_until(until + std::time::Duration::from_millis(50)), "and the next at the rate");
}

// contract: KV-22
#[test]
fn a_pause_only_grows_and_a_reset_ends_it() {
    let f = fixture();
    let api = f.store.rate_limit("api").rate(5, SECOND).open().unwrap();
    let start = f.store.now();
    api.pause("k", MINUTE).unwrap();
    api.pause("k", SECOND).unwrap();
    api.pause("k", start - HOUR).unwrap();
    assert_eq!(api.allow("k").unwrap(), refused_until(start + MINUTE), "a shorter pause changes nothing");
    api.pause("k", start + HOUR).unwrap();
    assert_eq!(api.allow("k").unwrap(), refused_until(start + HOUR), "a longer one counts");
    api.reset("k").unwrap();
    assert_eq!(api.allow("k").unwrap(), allowed(4), "a reset key has its whole burst");
    api.pause("fresh", start).unwrap();
    assert_eq!(api.allow("fresh").unwrap(), allowed(4), "a pause that ended pauses nothing");
}

// contract: KV-22
#[test]
fn a_pause_and_its_end_are_on_disk_as_their_calls_return() {
    let f = fixture();
    let api = f.store.rate_limit("api").rate(5, SECOND).open().unwrap();
    api.allow("k").unwrap();
    assert_eq!(f.rows("_tinystore_kv_cells"), 0, "a request waits for the next flush");
    let until = f.store.now() + HOUR;
    api.pause("k", until).unwrap();
    let on_disk = || {
        let path = api.scope.path("k").unwrap();
        let now = unix_millis(f.store.now());
        let read =
            |connection: &rusqlite::Connection| super::super::counters::live(connection, api.scope.id, &path, now);
        Due::of(api.scope.kv.file().read(read).unwrap()).paused
    };
    assert_eq!(on_disk(), Some(unix_millis(until)));
    api.reset("k").unwrap();
    assert_eq!(f.rows("_tinystore_kv_cells"), 0, "no crash brings an ended pause back");

    api.pause("k", until).unwrap();
    let f = f.reopen();
    let api = f.store.rate_limit("api").rate(5, SECOND).open().unwrap();
    assert_eq!(api.allow("k").unwrap(), refused_until(until));
}

// contract: KV-22
#[test]
fn a_pause_ends_no_earlier_for_a_limit_opened_with_another_rate_or_burst() {
    let f = fixture();
    let opened = |count, per, burst| f.store.rate_limit("api").rate(count, per).burst(burst).open().unwrap();
    let until = f.store.now() + 10 * MINUTE;
    opened(60, MINUTE, 60).pause("k", until).unwrap();
    for wider in [opened(3600, HOUR, 3600), opened(1, HOUR, 50), opened(60, MINUTE, 60)] {
        assert_eq!(wider.allow("k").unwrap(), refused_until(until));
        assert_eq!(wider.peek("k").unwrap(), refused_until(until));
    }
    let narrower = opened(60, MINUTE, 1).allow("k").unwrap();
    assert_eq!(
        narrower,
        refused_until(until + 59 * SECOND),
        "later by the burst it was paused at, as its own times are"
    );
    f.clock.advance(10 * MINUTE);
    assert!(opened(3600, HOUR, 3600).allow("k").unwrap().ok);
}

// contract: KV-22
#[test]
fn a_key_past_its_burst_waits_for_the_later_of_its_rate_and_its_pause() {
    let f = fixture();
    let slow = f.store.rate_limit("slow").rate(2, 2 * MINUTE).open().unwrap();
    let start = f.store.now();
    slow.allow_n("k", 2).unwrap();
    slow.pause("k", 30 * SECOND).unwrap();
    assert_eq!(slow.allow("k").unwrap(), refused_until(start + MINUTE), "its rate lets none through before");
    slow.pause("k", 90 * SECOND).unwrap();
    assert_eq!(slow.allow("k").unwrap(), refused_until(start + 90 * SECOND));
    let together = slow.allow_n("k", 2).unwrap();
    assert_eq!(together, refused_until(start + 150 * SECOND), "two at once take one more of the rate");
}

#[test]
fn a_pause_past_what_a_time_holds_is_refused_and_one_between_milliseconds_ends_after_it() {
    let f = fixture();
    let api = f.store.rate_limit("api").rate(5, SECOND).open().unwrap();
    for until in [When::After(300 * 365 * DAY), When::After(std::time::Duration::MAX)] {
        let error = api.pause("k", until).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Invalid, "{error}");
    }
    assert_eq!(api.allow("k").unwrap(), allowed(4), "a refused pause changes nothing");
    let start = f.store.now();
    api.pause("k", start + std::time::Duration::from_micros(1_500)).unwrap();
    assert_eq!(api.allow("k").unwrap(), refused_until(start + std::time::Duration::from_millis(2)));
}

#[test]
fn a_counter_keeps_a_due_time_and_a_pause_and_reads_any_two_numbers() {
    let until = 1_800_000_000_000;
    for (at, paused) in [
        (until * NANOS_A_MILLI, Some(until)),
        (until * NANOS_A_MILLI + 1, Some(until)),
        ((until + 19_000) * NANOS_A_MILLI, Some(until)),
        (until * NANOS_A_MILLI + 7, None),
    ] {
        let due = Due { at, paused };
        assert_eq!(Due::of(Some(due.kept())), due);
    }
    let older = Live { value: 7 * NANOS_A_MILLI + 1, expires: Some(8) };
    assert_eq!(Due::of(Some(older)).paused, None, "what a release without pauses wrote");
    for (value, expires) in [(i64::MIN, i64::MAX), (i64::MAX, i64::MIN), (i64::MIN, i64::MIN), (0, i64::MAX)] {
        let damaged = Due::of(Some(Live { value, expires: Some(expires) }));
        assert!(damaged.paused.is_none_or(|until| until <= millis_after(value)), "{damaged:?}");
    }
}
