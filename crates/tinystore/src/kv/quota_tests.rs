use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, SystemTime};

use crate::Calendar::{Day, Month, Week};
use crate::ErrorKind;
use crate::kv::Allowance;
use crate::kv::fixture::*;

/// Whether a use passed, how many more would, and each window's use, in the
/// order of the quota's windows.
fn expect(usage: &Allowance, ok: bool, left: u64, used: &[u64]) {
    assert_eq!((usage.ok, usage.left), (ok, left), "{usage:?}");
    let windows: Vec<u64> = usage.windows.iter().map(|window| window.used).collect();
    assert_eq!(windows, used, "{usage:?}");
    for window in &usage.windows {
        assert_eq!(window.left, window.limit - window.used, "{window:?}");
    }
}

// contract: KV-10
#[test]
fn a_use_counts_in_every_window_or_in_none() {
    let f = fixture();
    let ai = f.store.quota("ai").window("session", 3, 5 * HOUR).window("weekly", 5, 7 * DAY).open().unwrap();
    for used in 1..=3 {
        expect(&ai.allow("user-1").unwrap(), true, 3 - used, &[used, used]);
    }
    let refused = ai.allow("user-1").unwrap();
    expect(&refused, false, 0, &[3, 3]);
    assert_eq!(refused.retry_at, Some(f.store.now() + 5 * HOUR), "until the session resets");

    f.clock.advance(5 * HOUR);
    for used in 1..=2 {
        expect(&ai.allow("user-1").unwrap(), true, 2 - used, &[used, used + 3]);
    }
    let refused = ai.allow("user-1").unwrap();
    expect(&refused, false, 0, &[2, 5]);
    assert_eq!(refused.retry_at, Some(f.store.now() + 7 * DAY - 5 * HOUR), "until the week resets");

    assert!(ai.allow("user-2").unwrap().ok, "another key");
    assert!(ai.under("tenant-7").allow("user-1").unwrap().ok, "the same key in another branch");
}

// contract: KV-10
#[test]
fn a_window_of_the_largest_limit_refuses_a_use_past_it() {
    let f = fixture();
    let all = f.store.quota("all").window("ever", u64::MAX, 7 * DAY).open().unwrap();
    expect(&all.allow_n("user-1", u64::MAX).unwrap(), true, 0, &[u64::MAX]);
    expect(&all.allow("user-1").unwrap(), false, 0, &[u64::MAX]);
    assert!(!all.peek("user-1").unwrap().ok, "one more would not pass");
}

#[test]
fn a_window_starts_at_the_first_use_after_the_last_ended() {
    let f = fixture();
    let ai = f.store.quota("ai").window("session", 100, 5 * HOUR).open().unwrap();
    let start = f.store.now();
    let first = ai.allow("user-1").unwrap();
    assert_eq!(first.window("session").unwrap().resets_at, Some(start + 5 * HOUR));
    f.clock.advance(5 * HOUR + 25 * MINUTE);
    let next = ai.allow("user-1").unwrap();
    let session = next.window("session").unwrap();
    assert_eq!((session.used, session.resets_at), (1, Some(start + 10 * HOUR + 25 * MINUTE)));
}

#[test]
fn a_window_too_long_for_a_time_to_end_never_resets() {
    let f = fixture();
    let trial = f.store.quota("trial").window("ever", 2, std::time::Duration::MAX).open().unwrap();
    expect(&trial.allow("user-1").unwrap(), true, 1, &[1]);
    expect(&trial.allow("user-1").unwrap(), true, 0, &[2]);
    f.clock.advance(1000 * DAY);
    expect(&trial.allow("user-1").unwrap(), false, 0, &[2]);
}

// contract: KV-10
#[test]
fn peek_counts_nothing_and_a_refund_never_goes_below_nothing() {
    let f = fixture();
    let tokens = f.store.quota("tokens").window("hour", 1000, HOUR).window("day", 5000, DAY).open().unwrap();
    let never_used = tokens.peek("user-1").unwrap();
    expect(&never_used, true, 1000, &[0, 0]);
    assert_eq!(never_used.window("hour").unwrap().resets_at, None, "a window not started");

    expect(&tokens.allow_n("user-1", 800).unwrap(), true, 200, &[800, 800]);
    expect(&tokens.allow_n("user-1", 300).unwrap(), false, 200, &[800, 800]);
    expect(&tokens.peek("user-1").unwrap(), true, 200, &[800, 800]);
    tokens.refund_n("user-1", 300, None).unwrap();
    tokens.refund_n("user-1", 600, None).unwrap();
    expect(&tokens.peek("user-1").unwrap(), true, 1000, &[0, 0]);
    assert_eq!(tokens.allow_n("user-1", 1001).unwrap_err().kind(), ErrorKind::Invalid);
    tokens.reset("user-1").unwrap();
    expect(&tokens.peek("user-1").unwrap(), true, 1000, &[0, 0]);
}

// contract: KV-10
#[test]
fn a_quotas_windows_outlive_a_restart_and_follow_its_new_windows() {
    let f = fixture();
    let tokens = f.store.quota("tokens").window("hour", 1000, HOUR).window("day", 5000, DAY).open().unwrap();
    tokens.allow_n("user-1", 900).unwrap();
    let f = f.reopen();
    let tokens = f.store.quota("tokens").window("hour", 2000, HOUR).window("week", 9000, 7 * DAY).open().unwrap();
    expect(&tokens.peek("user-1").unwrap(), true, 1100, &[900, 0]);
    tokens.reset("user-1").unwrap();
    expect(&tokens.peek("user-1").unwrap(), true, 2000, &[0, 0]);
}

// contract: KV-10
#[test]
fn uses_racing_for_a_key_pass_no_more_than_its_limit() {
    let f = fixture();
    let ai = f.store.quota("ai").window("hour", 10, HOUR).window("day", 25, DAY).open().unwrap();
    let passed = AtomicU64::new(0);
    thread::scope(|scope| {
        for _ in 0..40 {
            scope.spawn(|| {
                if ai.allow("user-1").unwrap().ok {
                    passed.fetch_add(1, Ordering::SeqCst);
                }
            });
        }
    });
    assert_eq!(passed.load(Ordering::SeqCst), 10);
}

#[test]
fn a_quota_that_cannot_count_does_not_open() {
    let f = fixture();
    let quota = || f.store.quota("bad");
    let hours = (b'a'..=b'i').fold(quota(), |quota, name| quota.window(&(name as char).to_string(), 1, HOUR));
    let cases = [
        quota(),
        quota().window("Session", 1, HOUR),
        quota().window("session", 0, HOUR),
        quota().window("session", 1, std::time::Duration::from_micros(1)),
        quota().window("session", 1, HOUR).window("session", 2, 2 * HOUR),
        hours,
    ];
    for builder in cases {
        let error = builder.open().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Invalid, "{error}");
    }
    f.store.bucket::<String>("values").open().unwrap();
    assert!(f.store.quota("values").window("hour", 1, HOUR).open().is_err(), "a bucket's name");
}

#[test]
fn a_sign_in_admits_no_more_password_checks_than_its_quotas() {
    let f = fixture();
    let attempts =
        f.store.quota("signin-attempts").window("burst", 5, 15 * MINUTE).window("day", 50, DAY).open().unwrap();
    let (login, address) = (attempts.under("login"), attempts.under("address"));
    let checked = AtomicU64::new(0);
    thread::scope(|scope| {
        for _ in 0..20 {
            scope.spawn(|| {
                let admitted = login.allow("ann").unwrap().ok && address.allow("192.0.2.1").unwrap().ok;
                if admitted {
                    checked.fetch_add(1, Ordering::SeqCst);
                }
            });
        }
    });
    assert_eq!(checked.load(Ordering::SeqCst), 5, "twenty attempts ran five password checks");
}

fn time(text: &str) -> SystemTime {
    text.parse::<jiff::Timestamp>().unwrap().into()
}

// contract: KV-23
#[test]
fn a_calendars_window_resets_for_every_key_as_its_local_unit_ends() {
    let f = fixture();
    let tokens = f.store.quota("tokens").calendar("daily", 1000, Day, "Europe/Moscow");
    let tokens = tokens.calendar("weekly", 5000, Week, "Europe/Moscow").calendar("monthly", 20_000, Month, "UTC");
    let tokens = tokens.open().unwrap();
    f.clock.set(time("2027-01-31T20:50:00Z")).unwrap(); // a Sunday, 23:50 in Moscow
    let unused = tokens.peek("team-1").unwrap();
    expect(&unused, true, 1000, &[0, 0, 0]);
    assert_eq!(unused.window("daily").unwrap().resets_at, Some(time("2027-01-31T21:00:00Z")), "known before a use");

    tokens.allow_n("team-1", 1000).unwrap();
    f.clock.advance(5 * MINUTE);
    tokens.allow_n("team-2", 1000).unwrap();
    let refused = tokens.allow("team-1").unwrap();
    assert_eq!((refused.ok, refused.retry_at), (false, Some(time("2027-01-31T21:00:00Z"))));
    let resets: Vec<_> = refused.windows.iter().map(|window| window.resets_at.unwrap()).collect();
    assert_eq!(resets, ["2027-01-31T21:00:00Z", "2027-01-31T21:00:00Z", "2027-02-01T00:00:00Z"].map(time));

    f.clock.set(time("2027-01-31T21:00:00Z")).unwrap();
    for team in ["team-1", "team-2"] {
        let used = tokens.allow_n(team, 10).unwrap();
        expect(&used, true, 990, &[10, 10, 1010]);
        let resets: Vec<_> = used.windows.iter().map(|window| window.resets_at.unwrap()).collect();
        assert_eq!(resets, ["2027-02-01T21:00:00Z", "2027-02-07T21:00:00Z", "2027-02-01T00:00:00Z"].map(time));
    }
}

// contract: KV-23
#[test]
fn a_local_day_is_23_or_25_hours_where_the_clock_moves() {
    let f = fixture();
    let daily = f.store.quota("daily").calendar("day", 10, Day, "Europe/Berlin").open().unwrap();
    for (begins, ends) in
        [("2027-03-27T23:00:00Z", "2027-03-28T22:00:00Z"), ("2027-10-30T22:00:00Z", "2027-10-31T23:00:00Z")]
    {
        f.clock.set(time(begins)).unwrap();
        assert_eq!(daily.allow_n("k", 10).unwrap().window("day").unwrap().resets_at, Some(time(ends)));
        f.clock.set(time(ends) - SECOND).unwrap();
        assert!(!daily.allow("k").unwrap().ok, "the day's last second");
        f.clock.advance(SECOND);
        assert!(daily.allow("k").unwrap().ok, "the next day's first");
    }
}

// contract: KV-23
#[test]
fn a_window_turned_from_a_span_or_a_longer_unit_to_a_day_resets_at_midnight_all_the_same() {
    let f = fixture();
    f.clock.set(time("2027-01-31T20:50:00Z")).unwrap();
    f.store.quota("tokens").window("daily", 1000, DAY).open().unwrap().allow_n("team-1", 900).unwrap();
    f.store.quota("tokens").calendar("daily", 1000, Month, "UTC").open().unwrap().allow_n("team-2", 900).unwrap();
    let tokens = f.store.quota("tokens").calendar("daily", 1000, Day, "Europe/Moscow").open().unwrap();
    for team in ["team-1", "team-2"] {
        let turned = tokens.allow_n(team, 300).unwrap();
        expect(&turned, true, 700, &[300]);
        assert_eq!(turned.window("daily").unwrap().resets_at, Some(time("2027-01-31T21:00:00Z")));
    }
    f.clock.set(time("2027-01-31T21:00:00Z")).unwrap();
    expect(&tokens.peek("team-1").unwrap(), true, 1000, &[0]);
}

// contract: KV-24
#[test]
fn a_charge_counts_past_a_limit_and_the_next_use_waits_for_the_window() {
    let f = fixture();
    let tokens = f.store.quota("tokens").window("hour", 1000, HOUR).window("day", 5000, DAY).open().unwrap();
    let start = f.store.now();
    expect(&tokens.charge("team-1", 900).unwrap(), true, 100, &[900, 900]);

    let over = tokens.charge("team-1", 250).unwrap();
    assert_eq!((over.ok, over.left, over.retry_at), (false, 0, Some(start + HOUR)));
    let used: Vec<_> = over.windows.iter().map(|window| (window.used, window.left)).collect();
    assert_eq!(used, [(1150, 0), (1150, 3850)]);
    assert_eq!(tokens.peek("team-1").unwrap(), over);
    assert_eq!(tokens.allow("team-1").unwrap(), over, "refused, and nothing counted");
    assert_eq!(tokens.charge("team-1", 0).unwrap(), over, "a cost of nothing counts nothing");

    let larger = tokens.charge("team-2", 9000).unwrap();
    assert_eq!((larger.ok, larger.retry_at), (false, Some(start + DAY)), "past every window at once");
    let exactly = tokens.charge("team-3", 1000).unwrap();
    assert_eq!((exactly.ok, exactly.left), (false, 0), "a full window lets no more through");
    f.clock.advance(HOUR);
    expect(&tokens.allow("team-1").unwrap(), true, 999, &[1, 1151]);
    assert_eq!(tokens.charge("team-1", u64::MAX).unwrap().window("hour").unwrap().used, u64::MAX, "held at the most");
}

// contract: KV-24
#[test]
fn charges_racing_for_a_key_are_all_counted() {
    let f = fixture();
    let tokens = f.store.quota("tokens").window("hour", 10, HOUR).open().unwrap();
    thread::scope(|scope| {
        for _ in 0..40 {
            scope.spawn(|| tokens.charge("team-1", 3).unwrap());
        }
    });
    assert_eq!(tokens.peek("team-1").unwrap().window("hour").unwrap().used, 120);
}

/// A refund knows no use, so that one counted before a reset is taken from
/// what the new window counted.
#[test]
fn a_refund_after_a_reset_takes_from_the_new_windows_uses() {
    let f = fixture();
    let messages = f.store.quota("messages").window("hour", 10, HOUR).window("day", 50, DAY).open().unwrap();
    messages.allow_n("user-1", 4).unwrap();
    f.clock.advance(HOUR);
    messages.refund_n("user-1", 1, None).unwrap();
    expect(&messages.peek("user-1").unwrap(), true, 10, &[0, 3]);
    messages.allow_n("user-1", 2).unwrap();
    messages.refund_n("user-1", 1, None).unwrap();
    expect(&messages.peek("user-1").unwrap(), true, 9, &[1, 4]);
}

// contract: KV-25
#[test]
fn a_refund_of_an_answer_goes_to_the_windows_it_was_counted_in() {
    let f = fixture();
    let tokens = f.store.quota("tokens").window("hour", 1000, HOUR).window("day", 5000, DAY).open().unwrap();
    let held = tokens.allow_n("team-1", 400).unwrap();
    tokens.refund_n("team-1", 150, &held).unwrap();
    expect(&tokens.peek("team-1").unwrap(), true, 750, &[250, 250]);

    f.clock.advance(HOUR);
    tokens.allow_n("team-1", 300).unwrap();
    tokens.refund_n("team-1", 100, &held).unwrap();
    expect(&tokens.peek("team-1").unwrap(), true, 700, &[300, 450]);
    let over = tokens.charge("team-1", 900).unwrap();
    tokens.refund_n("team-1", 5000, &over).unwrap();
    expect(&tokens.peek("team-1").unwrap(), true, 1000, &[0, 0]);

    let before = tokens.peek("team-2").unwrap();
    tokens.allow_n("team-2", 10).unwrap();
    tokens.refund_n("team-2", 10, &before).unwrap();
    expect(&tokens.peek("team-2").unwrap(), true, 990, &[10, 10]);
}

// contract: KV-25
#[test]
fn a_refund_of_an_answer_knows_a_calendars_window_and_one_that_never_ends() {
    let f = fixture();
    f.clock.set(time("2027-01-31T20:50:00Z")).unwrap();
    let ever = Duration::from_millis(i64::MAX as u64);
    let tokens = f.store.quota("tokens").calendar("daily", 1000, Day, "Europe/Moscow").window("ever", 9000, ever);
    let tokens = tokens.open().unwrap();
    let held = tokens.allow_n("team-1", 400).unwrap();
    f.clock.set(time("2027-01-31T21:00:00Z")).unwrap();
    tokens.allow_n("team-1", 50).unwrap();
    tokens.refund_n("team-1", 400, &held).unwrap();
    expect(&tokens.peek("team-1").unwrap(), true, 950, &[50, 50]);

    let limited = f.store.rate_limit("api").rate(1, SECOND).open().unwrap().allow("team-1").unwrap();
    let refused = tokens.refund_n("team-1", 1, &limited).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Invalid, "a rate limit's answer names no window: {refused}");
}

#[test]
fn a_calendar_no_one_has_does_not_open() {
    let f = fixture();
    let refused = f.store.quota("bad").calendar("daily", 1, Day, "Mars/Olympus").open().unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Invalid, "{refused}");
    assert!(refused.to_string().contains(r#"kv quota bad: window "daily": time zone "Mars/Olympus""#), "{refused}");
    assert!(f.store.quota("bad").calendar("daily", 0, Day, "UTC").open().is_err(), "a limit of none");
}
