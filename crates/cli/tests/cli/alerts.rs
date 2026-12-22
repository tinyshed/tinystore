//! `tinystore alerts` as a shell runs it: where a program's alerts stand,
//! read beside the program that checks them.

use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, UNIX_EPOCH};

use serde_json::Value;
use tinystore::jobs::{Notice, Run};
use tinystore::{Options, Store, TestClock};

const BINARY: &str = env!("CARGO_BIN_EXE_tinystore");
const MINUTE: Duration = Duration::from_secs(60);

fn tinystore(args: &[&dyn AsRef<std::ffi::OsStr>]) -> Output {
    Command::new(BINARY).args(args).output().unwrap()
}

fn said(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

/// A store that keeps three alerts, held by this process: one that fires, one
/// whose check failed, and one whose program stopped checking it an hour ago.
fn a_store_with_alerts(dir: &Path) -> Store {
    let ago = |past: Duration| std::sync::Arc::new(TestClock::new(std::time::SystemTime::now() - past));
    let clock = ago(65 * MINUTE);
    let options = Options { clock: Some(clock.clone()), background: false, ..Options::default() };
    let store = Store::open(dir, options).unwrap();
    let notices = store.queue::<Notice>("notices").open().unwrap();
    let left = store.alert("old-rule").every(MINUTE).notify(&notices).open().unwrap();
    clock.advance(MINUTE);
    left.run_due(|_: &Run| Ok::<_, String>(true)).unwrap();
    clock.advance(62 * MINUTE);
    let slow = store.alert("lms-slow").every(MINUTE).held_for(Duration::ZERO).notify(&notices).open().unwrap();
    let disk = store.alert("disk-low").every(MINUTE).held_for(5 * MINUTE).notify(&notices).attempts(1).open().unwrap();
    clock.advance(MINUTE);
    slow.run_due(|_: &Run| Ok::<_, String>(true)).unwrap();
    disk.run_due(|_: &Run| Err::<bool, _>("the disk timed out")).unwrap();
    store
}

// contract: CLI-12
#[test]
fn alerts_say_which_fire_which_check_failed_and_which_no_program_checks() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    let store = a_store_with_alerts(&data);
    let shown = tinystore(&[&"alerts", &data]);
    let text = said(&shown);
    assert!(shown.status.success(), "{text}");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    let holds = |line: &str, words: &[&str]| words.iter().all(|word| line.contains(word));
    assert!(holds(lines[0], &["disk-low", "clear", "for 5m → notices", "its last check failed: the disk"]), "{text}");
    assert!(holds(lines[1], &["lms-slow", "firing", "since ", "→ notices"]), "{text}");
    assert!(!lines[1].contains("no program"), "{text}");
    assert!(holds(lines[2], &["old-rule", "firing", "no program checks it, due 1h ago"]), "{text}");

    let json = tinystore(&[&"alerts", &data, &"--json"]);
    let alerts: Vec<Value> = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(alerts[1]["state"], "firing");
    assert_eq!(alerts[0]["for"], 300_000);
    let since: String = serde_json::from_value(alerts[1]["since"].clone()).unwrap();
    assert!(since.ends_with('Z'), "{since}");
    assert!(alerts[2]["overdue"].as_u64().unwrap() > 3_600_000, "{}", alerts[2]);

    let status = said(&tinystore(&[&"status", &data]));
    assert!(status.contains("1 firing: lms-slow · 1 whose check fails · 1 no program checks"), "{status}");
    let status = tinystore(&[&"status", &data, &"--json"]);
    let status: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(status["alerts"].as_array().unwrap().len(), 3);
    assert_eq!(status["names"]["queues"], serde_json::json!(["notices"]), "an alert is no queue");
    store.close().unwrap();
}

// contract: CLI-12
#[test]
fn a_store_without_an_alert_says_so_and_status_leaves_the_line_out() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    let options = Options { clock: Some(std::sync::Arc::new(TestClock::new(UNIX_EPOCH))), ..Options::default() };
    Store::open(&data, options).unwrap().close().unwrap();
    let none = tinystore(&[&"alerts", &data]);
    assert!(none.status.success() && said(&none).contains("no alert is kept in"), "{}", said(&none));
    assert_eq!(String::from_utf8_lossy(&tinystore(&[&"alerts", &data, &"--json"]).stdout).trim(), "[]");
    assert!(!said(&tinystore(&[&"status", &data])).contains("alerts"));
    assert!(!data.join("jobs.db").exists(), "a read makes no file");
}
