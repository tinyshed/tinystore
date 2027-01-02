//! Alerts: when they fire and clear, and what a crash, a full queue, another
//! open and a check that fails leave of them.

use std::time::Duration;

use super::*;
use crate::jobs::State;
use crate::jobs::fixture::{Fixture, HOUR, MINUTE, SECOND, fixture};

type Checked = std::result::Result<bool, String>;

fn notices(f: &Fixture) -> Queue<Notice> {
    f.store.queue::<Notice>("notices").open().unwrap()
}

fn five_minutes(f: &Fixture) -> Alert {
    f.store.alert("slow").every(MINUTE).held_for(5 * MINUTE).notify(&notices(f)).open().unwrap()
}

/// Moves the clock to the next check and answers it.
fn check(f: &Fixture, alert: &Alert, holds: Checked) {
    let next = alert.get().unwrap().unwrap().next;
    f.advance(next.duration_since(f.now()).unwrap_or_default());
    assert_eq!(alert.run_due(|_| holds.clone()).unwrap(), 1);
}

fn told(f: &Fixture) -> Vec<Notice> {
    let page = notices(f).list(&crate::jobs::Filter::default()).unwrap();
    page.items.into_iter().map(|job| job.value).collect()
}

fn state(alert: &Alert) -> AlertState {
    alert.get().unwrap().unwrap().state
}

// contract: JOB-26
#[test]
fn an_alert_fires_once_its_condition_held_long_enough_and_clears_once() {
    let f = fixture();
    let alert = five_minutes(&f);
    check(&f, &alert, Ok(false));
    assert_eq!(state(&alert), AlertState::Clear);
    check(&f, &alert, Ok(true));
    let since = f.now();
    for _ in 0..4 {
        check(&f, &alert, Ok(true));
        assert_eq!((state(&alert), told(&f)), (AlertState::Pending, vec![]));
    }
    check(&f, &alert, Ok(true));
    let fired = Notice { alert: "slow".into(), firing: true, since, at: f.now() };
    assert_eq!(told(&f), std::slice::from_ref(&fired));
    for _ in 0..3 {
        check(&f, &alert, Ok(true));
    }
    let status = alert.get().unwrap().unwrap();
    assert_eq!((status.state, status.since, status.checked_at), (AlertState::Firing, Some(since), Some(f.now())));
    check(&f, &alert, Ok(false));
    let cleared = Notice { firing: false, at: f.now(), ..fired.clone() };
    check(&f, &alert, Ok(false));
    assert_eq!(told(&f), [fired, cleared]);
    assert_eq!(alert.get().unwrap().unwrap().since, None);
}

// contract: JOB-26
#[test]
fn a_condition_that_stops_before_its_time_tells_nobody_and_starts_again_from_nothing() {
    let f = fixture();
    let alert = five_minutes(&f);
    for holds in [true, true, true, true, false, true, true, true, true, true] {
        check(&f, &alert, Ok(holds));
    }
    assert_eq!((state(&alert), told(&f)), (AlertState::Pending, vec![]));
    check(&f, &alert, Ok(true));
    assert_eq!(told(&f).len(), 1);
}

#[test]
fn an_alert_that_waits_for_nothing_fires_at_the_first_check_that_finds_it() {
    let f = fixture();
    let alert = f.store.alert("disk").every(MINUTE).notify(&notices(&f)).open().unwrap();
    check(&f, &alert, Ok(true));
    let told = told(&f);
    assert_eq!((told.len(), told[0].since), (1, told[0].at));
}

// contract: JOB-27
#[test]
fn a_check_that_fails_leaves_its_alert_as_it_was_and_says_why() {
    let f = fixture();
    let alert = five_minutes(&f);
    check(&f, &alert, Ok(true));
    let since = alert.get().unwrap().unwrap().since;
    f.advance(MINUTE);
    assert_eq!(alert.run_due(|_| Err::<bool, _>("the disk is asleep")).unwrap(), 1);
    let status = alert.get().unwrap().unwrap();
    assert_eq!((status.state, status.since), (AlertState::Pending, since));
    assert!(status.error.as_deref().is_some_and(|error| error.contains("the disk is asleep")), "{status:?}");
    f.advance(4 * MINUTE + SECOND);
    alert.run_due(|_| Ok::<_, String>(true)).unwrap();
    assert_eq!((state(&alert), told(&f).len()), (AlertState::Firing, 1));
    assert_eq!(alert.get().unwrap().unwrap().error, None);
}

// contract: JOB-26, JOB-28
#[test]
fn a_restart_keeps_where_an_alert_stood_and_one_firing_tells_nobody_again() {
    let mut f = fixture();
    let alert = five_minutes(&f);
    check(&f, &alert, Ok(true));
    let since = alert.get().unwrap().unwrap().since;
    f.reopen();
    f.advance(HOUR);
    let alert = five_minutes(&f);
    check(&f, &alert, Ok(true));
    let first = told(&f);
    assert_eq!((first.len(), Some(first[0].since)), (1, since), "the hour down counts, the condition held after it");
    f.reopen();
    let alert = f.store.alert("slow").every(10 * MINUTE).held_for(HOUR).notify(&notices(&f)).open().unwrap();
    assert_eq!(state(&alert), AlertState::Firing);
    check(&f, &alert, Ok(true));
    check(&f, &alert, Ok(true));
    assert_eq!(told(&f), first);
    check(&f, &alert, Ok(false));
    assert_eq!(told(&f).len(), 2);
}

// contract: JOB-28
#[test]
fn an_alert_that_fires_clears_to_the_queue_its_last_open_named() {
    let f = fixture();
    let alert = f.store.alert("disk").every(MINUTE).notify(&notices(&f)).open().unwrap();
    check(&f, &alert, Ok(true));
    let other = f.store.queue::<Notice>("other").open().unwrap();
    let alert = f.store.alert("disk").every(MINUTE).notify(&other).open().unwrap();
    check(&f, &alert, Ok(false));
    assert_eq!((told(&f).len(), other.counts().unwrap().waiting), (1, 1));
}

// contract: JOB-26
#[test]
fn an_open_while_a_check_runs_changes_the_next_and_loses_nothing_the_check_finds() {
    let f = fixture();
    let alert = f.store.alert("disk").every(MINUTE).notify(&notices(&f)).open().unwrap();
    f.advance(MINUTE);
    let opened = || f.store.alert("disk").every(HOUR).held_for(HOUR).notify(&notices(&f)).open().unwrap();
    alert
        .run_due(|_| {
            opened();
            Ok::<_, String>(true)
        })
        .unwrap();
    let status = alert.get().unwrap().unwrap();
    assert_eq!(status.state, AlertState::Pending, "the check ended under the new held_for");
    assert!(status.next.duration_since(f.now()).unwrap() > MINUTE, "{status:?}");
}

// contract: JOB-27
#[test]
fn a_queue_with_no_room_makes_the_notice_later_and_never_lost() {
    let f = fixture();
    let full = f.store.queue::<Notice>("full").max_waiting(1).open().unwrap();
    let there = Notice { alert: "other".into(), firing: true, since: f.now(), at: f.now() };
    full.id("there").add(&there).unwrap();
    let alert = f.store.alert("disk").every(MINUTE).notify(&full).open().unwrap();
    check(&f, &alert, Ok(true));
    let status = alert.get().unwrap().unwrap();
    assert_eq!(status.state, AlertState::Clear);
    assert!(status.error.as_deref().is_some_and(|error| error.contains("max_waiting")), "{status:?}");
    assert!(full.cancel("there").unwrap());
    check(&f, &alert, Ok(true));
    assert_eq!((state(&alert), full.counts().unwrap().waiting), (AlertState::Firing, 1));
}

// contract: JOB-26, JOB-27
#[test]
fn a_check_whose_lease_another_took_changes_nothing() {
    let f = fixture();
    let alert = f.store.alert("disk").every(MINUTE).notify(&notices(&f)).open().unwrap();
    f.advance(MINUTE);
    let late = alert.queue.claim().unwrap().unwrap();
    late.run().lease.begin(crate::clock::unix_millis(f.now()));
    f.advance(HOUR);
    alert.run_due(|_| Ok::<_, String>(false)).unwrap();
    assert_eq!(late.settle(Outcome::checked(true)).unwrap_err().kind(), ErrorKind::Conflict);
    assert_eq!((state(&alert), told(&f)), (AlertState::Clear, vec![]));
}

#[test]
fn a_cancelled_alert_is_forgotten_until_the_program_opens_it_again() {
    let f = fixture();
    let alert = f.store.alert("disk").every(MINUTE).notify(&notices(&f)).open().unwrap();
    check(&f, &alert, Ok(true));
    assert!(alert.cancel().unwrap());
    assert_eq!(alert.get().unwrap(), None);
    assert_eq!(alert.run_now().unwrap_err().kind(), ErrorKind::NotFound);
    let alert = f.store.alert("disk").every(MINUTE).notify(&notices(&f)).open().unwrap();
    assert_eq!(state(&alert), AlertState::Clear);
}

#[test]
fn what_an_alert_lacks_or_cannot_tell_is_refused_naming_it() {
    let f = fixture();
    let refused = |builder: AlertBuilder| {
        let error = builder.open().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Invalid);
        error.to_string()
    };
    assert_eq!(
        refused(f.store.alert("disk").notify(&notices(&f))),
        "jobs alert disk: an alert needs every or cron: invalid"
    );
    let untold = refused(f.store.alert("disk").every(MINUTE));
    assert!(untold.contains("needs notify"), "{untold}");
    let as_a_queue = f.store.queue::<Notice>("disk").open();
    drop(as_a_queue);
    let taken = refused(f.store.alert("disk").every(MINUTE).notify(&notices(&f)));
    assert!(taken.contains("open in this process as a queue"), "{taken}");
}

#[cfg(feature = "sql")]
#[test]
fn a_queue_kept_in_a_database_is_refused_since_it_commits_in_another_file() {
    let f = fixture();
    let db = f.store.database("app").open().unwrap();
    let kept = db.queue::<Notice>("notices").open().unwrap();
    let refused = f.store.alert("disk").every(MINUTE).notify(&kept).open().unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Invalid);
    assert!(refused.to_string().contains("sql app: jobs queue notices"), "{refused}");
}

#[test]
fn a_notice_is_the_same_json_every_language_reads() {
    let since = std::time::UNIX_EPOCH + Duration::from_millis(1_791_547_200_012);
    let notice = Notice { alert: "lms-slow".into(), firing: true, since, at: since + 5 * MINUTE };
    let json = serde_json::to_string(&notice).unwrap();
    let written =
        r#"{"alert":"lms-slow","firing":true,"since":"2026-10-09T12:00:00.012Z","at":"2026-10-09T12:05:00.012Z"}"#;
    assert_eq!(json, written);
    assert_eq!(serde_json::from_str::<Notice>(&json).unwrap(), notice);
}

#[cfg(feature = "mcp")]
#[test]
fn the_alerts_a_store_keeps_are_listed_by_name_and_say_which_no_program_checks() {
    let f = fixture();
    assert!(alerts(&f.store).unwrap().is_empty());
    let slow = five_minutes(&f);
    f.store.alert("disk").every(MINUTE).notify(&notices(&f)).open().unwrap();
    f.store.schedule("nightly").every(MINUTE).open().unwrap();
    check(&f, &slow, Ok(true));
    f.advance(HOUR);
    let listed = alerts(&f.store).unwrap();
    let names: Vec<&str> = listed.iter().map(|standing| standing.name.as_str()).collect();
    assert_eq!(names, ["disk", "slow"]);
    assert!(listed.iter().all(|standing| standing.overdue.is_some_and(|late| late > 50 * MINUTE)));
    assert_eq!((listed[1].status.state, listed[1].held_for), (AlertState::Pending, 5 * MINUTE));
    assert_eq!(listed[1].notify, "notices");
}

#[test]
fn a_worker_checks_an_alert_and_the_queue_s_worker_hears_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Default::default()).unwrap();
    let notices = store.queue::<Notice>("notices").open().unwrap();
    let (say, heard) = std::sync::mpsc::channel();
    let _hearing = notices
        .work(move |notice: Notice, _run| {
            say.send(notice.firing).unwrap();
            Ok::<_, String>(())
        })
        .unwrap();
    let alert = store.alert("disk").every(HOUR).notify(&notices).work(|_| Ok::<_, String>(true)).unwrap();
    alert.run_now().unwrap();
    assert_eq!(heard.recv_timeout(Duration::from_secs(10)), Ok(true), "the notice wakes its worker");
    assert_eq!(notices.get("none").unwrap().map(|job| job.state), None::<State>);
    store.close().unwrap();
}
