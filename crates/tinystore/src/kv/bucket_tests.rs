use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;

use super::*;
use crate::Options;
use crate::kv::engine::Kv;
use crate::kv::fixture::{Fixture, MINUTE, SECOND, Session, fixture, session};
use crate::kv::path::Branch;
use crate::kv::{self, Bytes};
use crate::race::{LEAST_TRIES, give_up_early};

// contract: KV-01
#[test]
fn a_value_comes_back_as_its_type() {
    let f = fixture();
    let sessions = f.store.bucket::<Session>("sessions").open().unwrap();
    sessions.set("token", &session(42)).unwrap();
    assert_eq!(sessions.get("token").unwrap(), Some(session(42)));
    assert!(sessions.has("token").unwrap());
    assert_eq!(sessions.get("other").unwrap(), None);

    let counts = f.store.bucket::<i64>("counts").open().unwrap();
    counts.set(7, &-3).unwrap();
    assert_eq!(counts.get("7").unwrap(), Some(-3), "an integer key is its decimal spelling");

    let prices = f.store.bucket::<f64>("prices").open().unwrap();
    prices.set("zero", &-0.0).unwrap();
    assert_eq!(prices.get("zero").unwrap().unwrap().to_bits(), (-0.0f64).to_bits());
}

// contract: KV-01, ERR-03
#[test]
fn a_nested_option_that_holds_nothing_is_refused_when_it_is_written() {
    let f = fixture();
    let maybe = f.store.bucket::<Option<Option<i64>>>("maybe").open().unwrap();
    let error = maybe.set("k", &Some(None)).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Invalid, "{error}");
    assert_eq!(maybe.get("k").unwrap(), None, "nothing was written");
    maybe.set("k", &Some(Some(7))).unwrap();
    assert_eq!(maybe.get("k").unwrap(), Some(Some(Some(7))), "a Some that holds a value reads back as it was");
}

#[test]
fn delete_removes_a_key_and_says_whether_it_was_there() {
    let f = fixture();
    let sessions = f.store.bucket::<Session>("sessions").open().unwrap();
    sessions.set("token", &session(1)).unwrap();
    assert!(sessions.delete("token").unwrap());
    assert!(!sessions.delete("token").unwrap());
    assert_eq!(sessions.get("token").unwrap(), None);
}

#[test]
fn create_writes_only_a_key_that_is_not_there() {
    let f = fixture();
    let seen = f.store.bucket::<()>("stripe-events").ttl(MINUTE).open().unwrap();
    assert!(seen.add("evt_1").unwrap());
    assert!(!seen.add("evt_1").unwrap(), "a key that is there is false, never an error");
    f.clock.advance(2 * MINUTE);
    assert!(seen.add("evt_1").unwrap(), "an expired key is not there");
}

#[test]
fn of_two_takes_of_one_key_one_gets_the_value() {
    let f = fixture();
    let codes = f.store.bucket::<i64>("login-codes").open().unwrap();
    codes.set("code", &42).unwrap();
    let start = Arc::new(Barrier::new(8));
    let takers: Vec<_> = (0..8)
        .map(|_| {
            let (codes, start) = (codes.clone(), Arc::clone(&start));
            thread::spawn(move || {
                start.wait();
                codes.take("code").unwrap()
            })
        })
        .collect();
    let taken: Vec<i64> = takers.into_iter().filter_map(|taker| taker.join().unwrap()).collect();
    assert_eq!(taken, [42]);
    assert_eq!(codes.get("code").unwrap(), None);
}

// contract: KV-05
#[test]
fn a_write_at_a_stale_version_is_a_conflict_naming_its_key() {
    let f = fixture();
    let settings = f.store.bucket::<String>("settings").open().unwrap();
    settings.set("home", &"a".to_owned()).unwrap();
    let seen = settings.entry("home").unwrap().unwrap();
    settings.set("home", &"b".to_owned()).unwrap();

    let error = settings.key("home").if_version(seen.version).set(&"c".to_owned()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Conflict);
    assert!(error.to_string().starts_with(r#"kv bucket settings: key "home": "#), "{error}");
    assert_eq!(settings.get("home").unwrap().as_deref(), Some("b"));

    let current = settings.entry("home").unwrap().unwrap();
    settings.key("home").if_version(current.version).set(&"c".to_owned()).unwrap();
    assert_eq!(settings.get("home").unwrap().as_deref(), Some("c"));
}

// contract: KV-05
#[test]
fn a_version_never_repeats_across_a_delete_and_a_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let first = {
        let store = Store::open(dir.path(), Options::default()).unwrap();
        let settings = store.bucket::<i64>("settings").open().unwrap();
        settings.set("a", &1).unwrap();
        let version = settings.entry("a").unwrap().unwrap().version;
        settings.delete("a").unwrap();
        store.close().unwrap();
        version
    };
    let store = Store::open(dir.path(), Options::default()).unwrap();
    let settings = store.bucket::<i64>("settings").open().unwrap();
    settings.set("a", &1).unwrap();
    assert_ne!(settings.entry("a").unwrap().unwrap().version, first);
    store.close().unwrap();
}

/// The revision kv.db keeps, and the highest version its cells hold.
fn revisions(f: &Fixture) -> (i64, i64) {
    let kv = Kv::of(&f.store).unwrap();
    kv.file()
        .read(|connection| {
            let highest = connection.query_row("select max(version) from _tinystore_kv_cells", [], |row| row.get(0));
            Ok((cells::revision(connection)?, highest.unwrap()))
        })
        .unwrap()
}

// contract: KV-05
#[test]
fn a_commit_of_many_sets_keeps_the_highest_version_they_took() {
    let f = fixture();
    let settings = f.store.bucket::<i64>("settings").open().unwrap();
    let start = Arc::new(Barrier::new(16));
    let threads: Vec<_> = (0..16)
        .map(|thread| {
            let (settings, start) = (settings.clone(), Arc::clone(&start));
            thread::spawn(move || {
                start.wait();
                (0..20).map(|n| settings.set(format!("{thread}-{n}"), &n)).collect::<Result<Vec<()>>>().unwrap();
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    let (kept, highest) = revisions(&f);
    assert_eq!(kept, highest, "in {} commits for 320 sets", f.commits());

    settings.delete("15-19").unwrap();
    let f = f.reopen();
    let settings = f.store.bucket::<i64>("settings").open().unwrap();
    settings.set("15-19", &0).unwrap();
    assert!(settings.entry("15-19").unwrap().unwrap().version.0 > highest, "a reopened file goes on past it");
}

/// What a student keeps across devices, as issue 41 reported it.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Shared {
    pinned: Vec<i64>,
    read: Vec<i64>,
}

/// A phone pinning a course while a laptop marks a page read, both updates
/// of `key` at once: each change waits at its first run for the other's, so
/// that both read the same version. Says how many times the changes ran.
fn raced_updates(states: &Bucket<Shared>, key: &str) -> usize {
    let (both_read, runs) = (Arc::new(Barrier::new(2)), Arc::new(AtomicUsize::new(0)));
    let device = |change: fn(&mut Shared)| {
        let (states, key) = (states.clone(), key.to_owned());
        let (both_read, runs) = (Arc::clone(&both_read), Arc::clone(&runs));
        thread::spawn(move || {
            let mut first = true;
            let changed = states.update(key.as_str(), |state| {
                runs.fetch_add(1, Ordering::Relaxed);
                if std::mem::take(&mut first) {
                    both_read.wait();
                }
                let mut state = state.unwrap_or_default();
                change(&mut state);
                Some(state)
            });
            changed.unwrap()
        })
    };
    let phone = device(|state| state.pinned.push(2518));
    let laptop = device(|state| state.read.push(105_564));
    phone.join().unwrap();
    laptop.join().unwrap();
    runs.load(Ordering::Relaxed)
}

// contract: KV-14
#[test]
fn updates_racing_on_a_key_keep_both_changes() {
    let f = fixture();
    let states = f.store.bucket::<Shared>("user-state").open().unwrap();
    let both = Shared { pinned: vec![2518], read: vec![105_564] };

    states.set("97516", &Shared::default()).unwrap();
    assert_eq!(raced_updates(&states, "97516"), 3, "the change written second ran again");
    assert_eq!(states.get("97516").unwrap(), Some(both.clone()));

    assert_eq!(raced_updates(&states, "41207"), 3, "of two creates, the one refused ran again");
    assert_eq!(states.get("41207").unwrap(), Some(both));
}

/// One more than the count there, a key not there counting nothing.
fn one_more(count: Option<i64>) -> Option<i64> {
    Some(count.unwrap_or(0) + 1)
}

// contract: KV-14
#[test]
fn two_hundred_updates_of_one_key_at_once_all_count_and_one_that_panics_stops_no_other() {
    let f = fixture();
    let sold = f.store.bucket::<i64>("sold").open().unwrap();
    let start = Barrier::new(201);
    thread::scope(|scope| {
        let buyers: Vec<_> = (0..200)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    sold.update("pen", one_more)
                })
            })
            .collect();
        let broken = scope.spawn(|| {
            start.wait();
            sold.update("pen", |_| panic!("a change of the program's own"))
        });
        for buyer in buyers {
            buyer.join().unwrap().unwrap();
        }
        assert!(broken.join().is_err());
    });
    assert_eq!(sold.get("pen").unwrap(), Some(200));
}

// contract: KV-14
#[test]
fn an_update_inside_anothers_change_of_the_same_key_waits_for_no_turn_and_both_count() {
    let f = fixture();
    let sold = f.store.bucket::<i64>("sold").open().unwrap();
    let mut runs = 0;
    let outer = sold.update("pen", |count| {
        runs += 1;
        if runs == 1 {
            assert_eq!(sold.update("pen", one_more).unwrap(), Some(1), "the one inside is written first");
        }
        one_more(count)
    });
    assert_eq!((outer.unwrap(), runs), (Some(2), 2), "the one outside ran again on it");
}

// contract: KV-14
#[test]
fn a_cancel_ends_an_update_that_other_writes_keep_coming_before() {
    let f = fixture();
    let sold = f.store.bucket::<i64>("sold").open().unwrap();
    let (token, mut runs) = (crate::CancellationToken::new(), 0);
    let given_up = token.run(|| {
        sold.update("pen", |count| {
            runs += 1;
            sold.set("pen", &-runs).unwrap();
            if runs == 3 {
                token.cancel();
            }
            one_more(count)
        })
    });
    assert_eq!((given_up.unwrap_err().kind(), runs), (ErrorKind::Cancelled, 3));
}

// contract: KV-14
#[test]
fn an_update_whose_change_returns_none_writes_nothing() {
    let f = fixture();
    let pinned = f.store.bucket::<Vec<i64>>("pinned").open().unwrap();
    pinned.set("97516", &vec![2518]).unwrap();
    let pin = |course: i64| {
        move |courses: Option<Vec<i64>>| {
            let mut courses = courses.unwrap_or_default();
            if courses.contains(&course) {
                return None;
            }
            courses.push(course);
            Some(courses)
        }
    };
    let before = (pinned.entry("97516").unwrap().unwrap().version, f.commits());
    assert_eq!(pinned.update("97516", pin(2518)).unwrap(), Some(vec![2518]), "the value there");
    assert_eq!((pinned.entry("97516").unwrap().unwrap().version, f.commits()), before, "nothing written");

    assert_eq!(pinned.update("80211", |_| None).unwrap(), None);
    assert!(!pinned.has("80211").unwrap(), "a key the change left out is not made");
    assert_eq!(pinned.update("97516", pin(3307)).unwrap(), Some(vec![2518, 3307]));
}

// contract: KV-14
#[test]
fn an_update_creates_a_key_not_there_and_keeps_the_expiry_of_one_there() {
    let f = fixture();
    let visits = f.store.bucket::<i64>("visits").ttl(MINUTE).open().unwrap();
    let counted = |visits: Option<i64>| Some(visits.unwrap_or(0) + 1);
    visits.key("ann").ttl(30 * MINUTE).set(&1).unwrap();
    assert_eq!(visits.update("ann", counted).unwrap(), Some(2));
    assert_eq!(visits.entry("ann").unwrap().unwrap().expires_at, Some(f.store.now() + 30 * MINUTE));

    assert_eq!(visits.update("bob", counted).unwrap(), Some(1), "created");
    assert_eq!(visits.entry("bob").unwrap().unwrap().expires_at, Some(f.store.now() + MINUTE), "the bucket's");

    assert_eq!(visits.under(42).update("ann", counted).unwrap(), Some(1), "a branch's own key");
    assert_eq!(visits.get("ann").unwrap(), Some(2));
}

// contract: KV-14
#[test]
fn an_update_another_write_comes_before_each_try_gives_up_as_a_conflict() {
    let f = fixture();
    let visits = f.store.bucket::<i64>("visits").open().unwrap();
    let (other, mut runs) = (visits.clone(), 0);
    give_up_early();
    let error = visits
        .update("ann", |count| {
            runs += 1;
            other.set("ann", &-runs).unwrap();
            Some(count.unwrap_or(0) + 1)
        })
        .unwrap_err();
    assert_eq!(runs, i64::from(LEAST_TRIES));
    assert_eq!(error.kind(), ErrorKind::Conflict);
    let said =
        r#"kv bucket visits: key "ann": other writes came first each time it was tried, for 30 seconds: conflict"#;
    assert_eq!(error.to_string(), said);
    assert_eq!(visits.get("ann").unwrap(), Some(-8), "the other writes stay");
}

/// The stamp a set leaves, what the wire answers a set with.
fn stamped(bucket: &Bucket<i64>, key: &str, options: WriteOptions) -> Stamp {
    let (bytes, work) = bucket.put_work(key, bucket.encode(key, &1).unwrap(), options, Put::Always).unwrap();
    let stamp = bucket.scope.write(key, bytes, work).unwrap();
    let entry = bucket.entry(key).unwrap().unwrap();
    assert_eq!((entry.version, entry.expires_at.map(unix_millis)), (stamp.version, stamp.expires), "{key}");
    stamp
}

// contract: KV-03
#[test]
fn a_set_keeps_the_expiry_of_a_live_key_unless_it_gives_one_and_a_key_gone_takes_its_buckets() {
    let f = fixture();
    let (plain, ttl, idle) = (
        f.store.bucket::<i64>("plain").open().unwrap(),
        f.store.bucket::<i64>("ttl").ttl(10 * MINUTE).open().unwrap(),
        f.store.bucket::<i64>("idle").idle(30 * MINUTE).open().unwrap(),
    );
    let (none, a_minute) = (WriteOptions::default(), WriteOptions::default().ttl(MINUTE));
    let at = |since_now: Duration| Some(unix_millis(f.store.now() + since_now));

    assert_eq!(stamped(&plain, "a", none).expires, None, "a new key of a bucket whose keys never expire");
    assert_eq!(stamped(&plain, "b", a_minute).expires, at(MINUTE));
    let first = at(MINUTE);
    assert_eq!(stamped(&plain, "b", none).expires, first, "a live key keeps its own");
    assert_eq!(stamped(&ttl, "c", none).expires, at(10 * MINUTE));
    let c = at(10 * MINUTE);
    f.clock.advance(2 * MINUTE);
    assert_eq!(stamped(&plain, "b", none).expires, None, "a key gone takes its bucket's: none");
    assert_eq!(stamped(&ttl, "c", none).expires, c, "a key with a ttl keeps its own");
    assert_eq!(stamped(&ttl, "c", a_minute).expires, at(MINUTE), "an expiry given wins over the key's");
    assert_eq!(stamped(&idle, "d", none).expires, at(30 * MINUTE));
    f.clock.advance(2 * MINUTE);
    assert_eq!(stamped(&ttl, "c", none).expires, at(10 * MINUTE), "a key gone takes its bucket's ttl");
    assert_eq!(stamped(&idle, "d", none).expires, at(30 * MINUTE), "an idle key lives on from its write");
}

// contract: KV-03
#[test]
fn a_set_of_a_key_a_large_clear_hid_keeps_nothing_of_the_cell_it_writes_over() {
    let f = fixture();
    let items = f.store.bucket::<i64>("items").open().unwrap();
    let (kv, id) = (Kv::of(&f.store).unwrap(), items.scope.id);
    let (revision, expires) = (kv.revision(), unix_millis(f.store.now() + MINUTE));
    let paths: Vec<Vec<u8>> =
        (0..=CLEAR_BOUND).map(|n| Branch::default().under("big").unwrap().path(&n.to_string()).unwrap()).collect();
    kv.file()
        .transaction(|tx| -> Result<()> {
            for path in &paths {
                cells::put(tx, id, path, (next_version(&revision, tx)?, Some(expires)), &Raw::Int(1), None)?;
            }
            Ok(())
        })
        .unwrap();
    items.under("big").clear().unwrap();
    assert_eq!(f.rows("_tinystore_kv_branches"), 1, "marked rather than deleted");

    assert_eq!(stamped(&items.under("big"), "7", WriteOptions::default()).expires, None, "not the hidden cell's");
    assert_eq!(items.under("big").get("7").unwrap(), Some(1));
    assert_eq!(items.under("big").get("8").unwrap(), None);
}

#[test]
fn a_key_expires_on_the_stores_clock_and_maintenance_deletes_its_row() {
    let f = fixture();
    let codes = f.store.bucket::<i64>("codes").ttl(15 * MINUTE).open().unwrap();
    codes.set("code", &42).unwrap();
    f.clock.advance(14 * MINUTE);
    assert_eq!(codes.get("code").unwrap(), Some(42));
    f.clock.advance(2 * MINUTE);
    assert_eq!(codes.get("code").unwrap(), None);
    assert_eq!(f.rows("_tinystore_kv_cells"), 1, "the row stays until maintenance");
    assert_eq!(kv::maintain(&f.store).unwrap().expired, 1);
    assert_eq!(f.rows("_tinystore_kv_cells"), 0);
}

#[test]
fn a_set_keeps_the_expiry_a_live_key_has_and_expire_gives_a_new_one() {
    let f = fixture();
    let codes = f.store.bucket::<i64>("codes").ttl(10 * MINUTE).open().unwrap();
    codes.set("code", &1).unwrap();
    let first = codes.entry("code").unwrap().unwrap().expires_at;
    f.clock.advance(MINUTE);
    codes.set("code", &2).unwrap();
    assert_eq!(codes.entry("code").unwrap().unwrap().expires_at, first);

    assert!(codes.expire("code", MINUTE).unwrap());
    f.clock.advance(2 * MINUTE);
    assert_eq!(codes.get("code").unwrap(), None, "expire can shorten a key's life");
    assert!(!codes.expire("code", MINUTE).unwrap(), "an expired key is not there to expire");
}

// contract: ERR-03, ERR-06, KV-03
#[test]
fn a_write_with_a_ttl_of_zero_is_refused_and_one_at_a_time_past_is_gone_at_once() {
    let f = fixture();
    let codes = f.store.bucket::<i64>("codes").open().unwrap();
    // a span the program wrote, never right, as a bucket's own ttl of zero is
    let zero = codes.key("a").ttl(Duration::ZERO).set(&1).unwrap_err();
    assert_eq!(zero.kind(), ErrorKind::Invalid, "{zero}");
    assert_eq!(f.rows("_tinystore_kv_cells"), 0, "no row was written");

    // a time is data: one a moment ahead when the program took it may be past when the store reads it
    codes.key("a").expires_at(f.store.now() - MINUTE).set(&1).unwrap();
    assert!(codes.key("b").expires_at(f.store.now()).create(&2).unwrap());
    assert_eq!((codes.get("a").unwrap(), codes.has("b").unwrap()), (None, false), "each gone at once");

    codes.set("c", &3).unwrap();
    assert!(codes.expire("c", Duration::ZERO).unwrap(), "an expire to now ends a key that is there");
    assert_eq!(codes.get("c").unwrap(), None);
    assert!(!codes.expire("c", Duration::ZERO).unwrap(), "and finds none the second time");
}

#[test]
fn an_idle_key_lives_on_while_it_is_read() {
    let f = fixture();
    let sessions = f.store.bucket::<Session>("sessions").idle(30 * MINUTE).open().unwrap();
    sessions.set("token", &session(1)).unwrap();
    for _ in 0..4 {
        f.clock.advance(20 * MINUTE);
        assert!(sessions.get("token").unwrap().is_some());
        assert_eq!(kv::maintain(&f.store).unwrap().renewed, 1, "the flush writes the renewal the read asked for");
    }
    f.clock.advance(31 * MINUTE);
    assert_eq!(sessions.get("token").unwrap(), None);
}

#[test]
fn a_read_of_an_idle_key_waits_for_no_commit() {
    let f = fixture();
    let sessions = f.store.bucket::<Session>("sessions").idle(30 * MINUTE).open().unwrap();
    sessions.set("token", &session(1)).unwrap();
    let commits = f.commits();
    f.clock.advance(5 * MINUTE);
    for _ in 0..100 {
        assert!(sessions.get("token").unwrap().is_some());
        assert!(sessions.has("token").unwrap());
    }
    assert_eq!(f.commits(), commits, "two hundred reads wrote nothing");
    assert_eq!(kv::maintain(&f.store).unwrap().renewed, 1, "they asked for one renewal");
}

// contract: KV-07
#[test]
fn an_idle_key_read_in_its_last_minute_is_renewed_before_the_read_returns() {
    let f = fixture();
    let sessions = f.store.bucket::<Session>("sessions").idle(30 * MINUTE).open().unwrap();
    sessions.set("token", &session(1)).unwrap();
    f.clock.advance(29 * MINUTE + 30 * SECOND);
    let entry = sessions.entry("token").unwrap().unwrap();
    assert_eq!(entry.expires_at, Some(f.store.now() + 30 * MINUTE));
    f.clock.advance(2 * MINUTE);
    assert!(sessions.get("token").unwrap().is_some(), "renewed with no flush between");
}

// contract: KV-07
#[test]
fn a_renewal_never_extends_a_key_written_again_since_its_read() {
    let f = fixture();
    let sessions = f.store.bucket::<Session>("sessions").idle(30 * MINUTE).open().unwrap();
    sessions.set("token", &session(1)).unwrap();
    f.clock.advance(20 * MINUTE);
    sessions.get("token").unwrap();
    sessions.delete("token").unwrap();
    sessions.key("token").ttl(MINUTE).create(&session(2)).unwrap();
    assert_eq!(kv::maintain(&f.store).unwrap().renewed, 0, "the renewal was the deleted key's");
    f.clock.advance(2 * MINUTE);
    assert_eq!(sessions.get("token").unwrap(), None);
}

// contract: KV-03
#[test]
fn a_renewal_written_after_its_key_expired_leaves_it_expired() {
    let f = fixture();
    let sessions = f.store.bucket::<Session>("sessions").idle(30 * MINUTE).open().unwrap();
    sessions.set("token", &session(1)).unwrap();
    f.clock.advance(27 * MINUTE);
    assert!(sessions.get("token").unwrap().is_some(), "three minutes left: its renewal waits for the flush");
    f.clock.advance(4 * MINUTE);
    assert_eq!(sessions.get("token").unwrap(), None, "it expired before the flush");
    assert_eq!(kv::maintain(&f.store).unwrap().renewed, 0, "the renewal brings back no expired key");
    assert_eq!(sessions.get("token").unwrap(), None);
}

#[test]
fn a_write_of_an_idle_key_is_a_use_and_a_ttl_key_keeps_its_expiry() {
    let f = fixture();
    let sessions = f.store.bucket::<Session>("sessions").idle(30 * MINUTE).open().unwrap();
    sessions.set("token", &session(1)).unwrap();
    f.clock.advance(20 * MINUTE);
    sessions.set("token", &session(2)).unwrap();
    f.clock.advance(20 * MINUTE);
    assert_eq!(sessions.get("token").unwrap(), Some(session(2)), "it lives thirty minutes from its last write");
}

#[test]
fn a_take_whose_value_no_longer_reads_keeps_it() {
    let f = fixture();
    f.store.bucket::<String>("mixed").open().unwrap().set("a", &"text".to_owned()).unwrap();
    let as_numbers = f.store.bucket::<i64>("mixed").open().unwrap();
    assert_eq!(as_numbers.take("a").unwrap_err().kind(), ErrorKind::Corrupt);
    assert_eq!(f.store.bucket::<String>("mixed").open().unwrap().get("a").unwrap().as_deref(), Some("text"));
}

// contract: KV-06
#[test]
fn clearing_a_branch_removes_the_branches_under_it_and_no_other() {
    let f = fixture();
    let sessions = f.store.bucket::<Session>("sessions").open().unwrap();
    sessions.under(1).set("phone", &session(1)).unwrap();
    sessions.under(1).under("old").set("tablet", &session(1)).unwrap();
    sessions.under(2).set("phone", &session(2)).unwrap();
    sessions.under("1\0x").set("laptop", &session(3)).unwrap();

    sessions.under(1).clear().unwrap();
    assert_eq!(sessions.under(1).get("phone").unwrap(), None);
    assert_eq!(sessions.under(1).under("old").get("tablet").unwrap(), None);
    assert!(sessions.under(2).has("phone").unwrap());
    assert!(sessions.under("1\0x").has("laptop").unwrap(), "an owner that starts like another is not under it");
}

// contract: KV-06
#[test]
fn a_large_clear_hides_its_keys_at_once_and_maintenance_deletes_them() {
    let f = fixture();
    let items = f.store.bucket::<i64>("items").open().unwrap();
    let kv = Kv::of(&f.store).unwrap();
    let id = items.scope.id;
    let paths: Vec<Vec<u8>> =
        (0..CLEAR_BOUND + 5).map(|n| Branch::default().under("big").unwrap().path(&n.to_string()).unwrap()).collect();
    let revision = kv.revision();
    kv.file()
        .transaction(|tx| -> Result<()> {
            for path in &paths {
                let version = next_version(&revision, tx)?;
                cells::put(tx, id, path, (version, None), &Raw::Int(1), None)?;
            }
            Ok(())
        })
        .unwrap();
    items.under("small").set("a", &1).unwrap();

    items.under("big").clear().unwrap();
    assert_eq!(items.under("big").get("7").unwrap(), None, "hidden at once");
    assert_eq!(f.rows("_tinystore_kv_branches"), 1, "marked rather than deleted");
    items.under("big").set("7", &2).unwrap();
    assert_eq!(items.under("big").get("7").unwrap(), Some(2), "a key written after the clear is a new key");

    let done = kv::maintain(&f.store).unwrap();
    assert_eq!(done.cleared, CLEAR_BOUND + 4, "every hidden row but the one written again");
    assert_eq!(f.rows("_tinystore_kv_branches"), 0);
    assert_eq!(items.under("big").get("7").unwrap(), Some(2));
    assert!(items.under("small").has("a").unwrap());
}

// contract: KV-15
#[test]
fn a_count_is_the_keys_all_walks_and_never_an_expired_or_a_cleared_one() {
    let f = fixture();
    let sessions = f.store.bucket::<i64>("sessions").open().unwrap();
    assert_eq!(sessions.count().unwrap(), 0, "an empty bucket");
    sessions.set("a", &1).unwrap();
    sessions.set("b", &2).unwrap();
    sessions.key("short").ttl(SECOND).set(&3).unwrap();
    sessions.under(42).set("phone", &4).unwrap();
    sessions.under(42).under("old").set("tablet", &5).unwrap();
    assert_eq!(sessions.count().unwrap(), 3, "the root's own keys, not its branches'");
    assert_eq!(sessions.under(42).count().unwrap(), 1);

    f.clock.advance(2 * SECOND);
    assert_eq!(f.rows("_tinystore_kv_cells"), 5, "the expired key is not swept yet");
    assert_eq!(sessions.count().unwrap(), 2);
    assert_eq!(sessions.count().unwrap(), sessions.all().count() as u64);

    sessions.under(42).clear().unwrap();
    assert_eq!(sessions.under(42).count().unwrap(), 0, "a cleared branch");

    let idle = f.store.bucket::<i64>("idle").idle(MINUTE).open().unwrap();
    idle.set("a", &1).unwrap();
    f.clock.advance(MINUTE - SECOND);
    assert_eq!(idle.count().unwrap(), 1);
    f.clock.advance(2 * SECOND);
    assert_eq!(idle.count().unwrap(), 0, "a count renews no idle key");
}

// contract: KV-15
#[test]
fn a_count_of_a_branch_past_one_read_goes_on_and_counts_none_a_large_clear_hid() {
    let f = fixture();
    let items = f.store.bucket::<i64>("items").open().unwrap();
    let (kv, id) = (Kv::of(&f.store).unwrap(), items.scope.id);
    let big = Branch::default().under("big").unwrap();
    let revision = kv.revision();
    kv.file()
        .transaction(|tx| -> Result<()> {
            for n in 0..COUNT_KEYS + 3 {
                let version = next_version(&revision, tx)?;
                cells::put(tx, id, &big.path(&n.to_string())?, (version, None), &Raw::Int(1), None)?;
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(items.under("big").count().unwrap(), COUNT_KEYS as u64 + 3);

    items.under("big").clear().unwrap();
    assert_eq!(f.rows("_tinystore_kv_branches"), 1, "marked, its rows still there");
    assert_eq!(items.under("big").count().unwrap(), 0);
    items.under("big").set("7", &2).unwrap();
    assert_eq!(items.under("big").count().unwrap(), 1, "a key written after the clear is a new key");
}

// contract: KV-03
#[test]
fn a_clear_marked_again_at_an_earlier_version_keeps_hidden_what_the_later_mark_hid() {
    let f = fixture();
    let items = f.store.bucket::<i64>("items").open().unwrap();
    let (kv, id) = (Kv::of(&f.store).unwrap(), items.scope.id);
    let prefix = Branch::default().under("big").unwrap().prefix().to_vec();
    kv.file()
        .transaction(|tx| -> Result<()> {
            cells::mark_cleared(tx, id, &prefix, 40)?;
            cells::mark_cleared(tx, id, &prefix, 20)
        })
        .unwrap();
    let marks = kv.file().read(cells::marks).unwrap();
    assert_eq!(marks.iter().map(|mark| mark.cleared).collect::<Vec<_>>(), [40]);
}

// contract: KV-13
#[test]
fn a_branch_reads_in_pages_in_the_order_of_its_keys() {
    let f = fixture();
    let items = f.store.bucket::<i64>("items").open().unwrap();
    for n in 0..2500 {
        items.under("list").set(format!("{n:05}"), &n).unwrap();
    }
    items.under("list").under("deeper").set("x", &-1).unwrap();

    let first = items.under("list").list(1000, None).unwrap();
    assert_eq!(first.items.len(), 1000);
    assert_eq!(first.items[0].key, "00000");
    assert_eq!(first.next.as_deref(), Some("00999"));
    let second = items.under("list").list(1000, first.next.as_deref()).unwrap();
    assert_eq!(second.items[0].key, "01000");

    let all: Vec<i64> = items.under("list").all().map(|entry| entry.unwrap().value).collect();
    assert_eq!(all, (0..2500).collect::<Vec<_>>(), "a branch's own keys, not those of the branches under it");
}

// contract: KV-13
#[test]
fn a_page_ends_before_the_value_that_passes_its_bytes_and_the_next_begins_with_it() {
    let f = fixture();
    let files = f.store.bucket::<Bytes>("files").open().unwrap();
    for n in 0..10_u8 {
        files.set(n.to_string(), &Bytes(vec![n; 1_000_000])).unwrap();
    }
    // four of a million bytes fit into 4 MiB
    let keys = |page: &Page<Entry<Bytes>>| page.items.iter().map(|entry| entry.key.clone()).collect::<String>();
    let first = files.list(1000, None).unwrap();
    assert_eq!((keys(&first).as_str(), first.next.as_deref()), ("0123", Some("3")));
    let last = files.list(1000, Some("7")).unwrap();
    assert_eq!((keys(&last).as_str(), last.next), ("89", None));
    let inside = f.store.tx(|tx| tx.with(&files).list(1000, Some("3"))).unwrap();
    assert_eq!((keys(&inside).as_str(), inside.next.as_deref()), ("4567", Some("7")));

    let walked: Vec<u8> = files.all().map(|entry| entry.unwrap().value.0[0]).collect();
    assert_eq!(walked, (0..10).collect::<Vec<_>>(), "all goes on past each page");
}

#[test]
fn a_large_value_lives_in_a_row_of_its_own_until_it_is_replaced() {
    let f = fixture();
    let files = f.store.bucket::<Bytes>("files").open().unwrap();
    let big = Bytes(vec![7; 10_000]);
    files.set("a", &big).unwrap();
    assert_eq!(f.rows("_tinystore_kv_spilled"), 1);
    assert_eq!(files.get("a").unwrap(), Some(big));
    files.set("a", &Bytes(vec![1, 2])).unwrap();
    assert_eq!(f.rows("_tinystore_kv_spilled"), 0);
    files.set("b", &Bytes(vec![9; 600])).unwrap();
    files.delete("b").unwrap();
    assert_eq!(f.rows("_tinystore_kv_spilled"), 0);
}

#[test]
fn a_value_over_a_mebibyte_is_refused() {
    let f = fixture();
    let files = f.store.bucket::<Bytes>("files").open().unwrap();
    let error = files.set("a", &Bytes(vec![0; MAX_VALUE + 1])).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Limit);
}

#[test]
fn a_bad_name_or_key_is_refused() {
    let f = fixture();
    let error = f.store.bucket::<i64>("Sessions").open().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Invalid);
    let items = f.store.bucket::<i64>("items").open().unwrap();
    assert_eq!(items.set("", &1).unwrap_err().kind(), ErrorKind::Invalid);
    assert_eq!(items.under("").set("a", &1).unwrap_err().kind(), ErrorKind::Invalid);
}

#[test]
fn a_value_of_another_type_is_corrupt_rather_than_misread() {
    let f = fixture();
    f.store.bucket::<String>("mixed").open().unwrap().set("a", &"text".to_owned()).unwrap();
    let error = f.store.bucket::<i64>("mixed").open().unwrap().get("a").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Corrupt);
}

#[test]
fn values_outlive_the_store_that_wrote_them() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Options::default()).unwrap();
    store.bucket::<Session>("sessions").open().unwrap().under(5).set("t", &session(5)).unwrap();
    store.close().unwrap();
    let store = Store::open(dir.path(), Options::default()).unwrap();
    let sessions = store.bucket::<Session>("sessions").open().unwrap();
    assert_eq!(sessions.under(5).get("t").unwrap(), Some(session(5)));
    store.close().unwrap();
}

// contract: KV-05
#[test]
fn a_key_call_says_its_expiry_and_version_before_its_last_step() {
    let f = fixture();
    let notes = f.store.bucket::<String>("notes").open().unwrap();
    notes.key("a").ttl(MINUTE).set(&"one".to_owned()).unwrap();
    let seen = notes.entry("a").unwrap().unwrap();
    assert_eq!(seen.expires_at, Some(f.store.now() + MINUTE));
    assert_eq!(notes.key("a").if_version(seen.version).take().unwrap().as_deref(), Some("one"));
    let taken = notes.key("a").if_version(seen.version).delete().unwrap_err();
    assert_eq!(taken.kind(), ErrorKind::Conflict, "the key was taken since its version was read");

    notes.set("b", &"two".to_owned()).unwrap();
    assert!(notes.key("b").expires_at(f.store.now() + 2 * MINUTE).expire().unwrap());
    assert_eq!(notes.key("b").ttl(MINUTE).delete().unwrap_err().kind(), ErrorKind::Invalid, "a ttl on a delete");
    assert_eq!(notes.key("b").expire().unwrap_err().kind(), ErrorKind::Invalid, "an expiry needs a ttl or a time");
    assert!(!notes.key("b").create(&"three".to_owned()).unwrap(), "create writes only a key that is not there");
}

// contract: KV-03
#[test]
fn an_expired_key_is_absent_to_every_call() {
    let f = fixture();
    let codes = f.store.bucket::<i64>("codes").ttl(MINUTE).open().unwrap();
    codes.set("gone", &1).unwrap();
    let version = codes.entry("gone").unwrap().unwrap().version;
    f.clock.advance(MINUTE);
    assert_eq!(codes.get("gone").unwrap(), None);
    assert_eq!(codes.entry("gone").unwrap(), None);
    assert!(!codes.has("gone").unwrap());
    assert_eq!(codes.list(10, None).unwrap().items, []);
    assert_eq!(codes.take("gone").unwrap(), None);
    assert!(!codes.delete("gone").unwrap());
    assert!(!codes.expire("gone", MINUTE).unwrap());
    let stale = codes.key("gone").if_version(version).set(&2).unwrap_err();
    assert_eq!(stale.kind(), ErrorKind::Conflict, "a version of an expired key no longer holds");
    assert!(codes.create("gone", &3).unwrap(), "create takes an expired key");
    assert_eq!(codes.get("gone").unwrap(), Some(3));
}

/// SQLite's `synchronous` on a file's writer: 2 syncs each commit, 1 leaves
/// the sync to checkpoints.
fn synchronous(file: &crate::sqlite::File) -> i64 {
    file.transaction(|tx| -> crate::Result<i64> {
        tx.pragma_query_value(None, "synchronous", |row| row.get(0))
            .map_err(|error| crate::sqlite::sql_error("synchronous", error))
    })
    .unwrap()
}

// contract: DUR-01
#[test]
fn kv_db_commits_as_far_as_its_store_says_and_syncs_each_commit_unless_told() {
    for (durability, level) in [(None, 2), (Some(crate::Durability::Full), 2), (Some(crate::Durability::Os), 1)] {
        let dir = tempfile::tempdir().unwrap();
        let options = crate::Options { durability, background: false, ..crate::Options::default() };
        let store = crate::Store::open(dir.path(), options).unwrap();
        let hits = store.bucket::<i64>("hits").open().unwrap();
        hits.set("a", &1).unwrap();
        assert_eq!(synchronous(Kv::of(&store).unwrap().file()), level, "{durability:?}");
        assert_eq!(hits.get("a").unwrap(), Some(1));
        store.close().unwrap();
    }
}

/// Sets of 128-byte values over 100,000 keys at durability `os`, as issue 7's
/// program makes them from Bun, by callers that each wait on a thread of their
/// own. A line a run: sets a second, the 99th percentile of a set's wait, and
/// the writes a commit held. `TINYSTORE_CALLERS`, `1,8,64,256` unless it says,
/// and `TINYSTORE_SECONDS`, 3, change the runs.
#[test]
#[ignore = "a timing, not a check"]
fn sets_from_many_callers() {
    let seconds = std::env::var("TINYSTORE_SECONDS").ok().and_then(|seconds| seconds.parse().ok()).unwrap_or(3);
    let callers = std::env::var("TINYSTORE_CALLERS").unwrap_or_else(|_| "1,8,64,256".to_owned());
    let dir = tempfile::tempdir().unwrap();
    let options = Options { durability: Some(crate::Durability::Os), ..Options::default() };
    let store = Store::open(dir.path(), options).unwrap();
    let sessions = store.bucket::<String>("sessions").open().unwrap();
    let span = Duration::from_secs(seconds);
    let commits = || Kv::of(&store).unwrap().file().commits();
    for callers in callers.split(',').map(|callers| callers.trim().parse::<usize>().unwrap()) {
        let before = commits();
        let mut waits = sets_waiting(&sessions, callers, span);
        let commits = commits() - before;
        waits.sort();
        let p99 = waits.get(waits.len() * 99 / 100).copied().unwrap_or_default();
        println!(
            "kv sets, {callers} callers: {:.0} a second, p99 {:.2} ms, {:.1} writes a commit",
            waits.len() as f64 / span.as_secs_f64(),
            p99.as_secs_f64() * 1000.0,
            waits.len() as f64 / commits.max(1) as f64,
        );
    }
    store.close().unwrap();
}

/// How long each set waited, of those `callers` threads made for `span`, each
/// stepping over the keys by a prime from a key of its own.
fn sets_waiting(sessions: &Bucket<String>, callers: usize, span: Duration) -> Vec<Duration> {
    let until = std::time::Instant::now() + span;
    let threads: Vec<_> = (0..callers)
        .map(|caller| {
            let (sessions, value, mut n) = (sessions.clone(), "v".repeat(128), caller);
            thread::spawn(move || {
                let mut waits = Vec::new();
                while std::time::Instant::now() < until {
                    n = (n + 7919) % 100_000;
                    let (key, before) = (format!("k{n}"), std::time::Instant::now());
                    sessions.set(&key, &value).unwrap();
                    waits.push(before.elapsed());
                }
                waits
            })
        })
        .collect();
    threads.into_iter().flat_map(|thread| thread.join().unwrap()).collect()
}
