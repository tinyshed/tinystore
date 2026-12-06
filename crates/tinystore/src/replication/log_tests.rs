use std::fs;
use std::sync::Arc;

use super::entry::Kind;
use super::log::{segment_path, segments_in};
use super::*;
use crate::sqlite::{Config, File, sql_error};

#[test]
fn a_log_keeps_its_bounds_and_counts_on_past_the_segments_it_removed() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join(DIR).join("test.db");
    let bounds = Bounds { segment: 64 << 10, keep: 256 << 10, keep_free: 0 };
    let observer: Arc<dyn crate::sqlite::Observe> = Arc::new(Log::open(logs.clone(), bounds, Arc::default()).unwrap());
    let file = File::open_observed(dir.path().join("test.db"), Config::default(), Some(observer)).unwrap();
    file.transaction(|tx| tx.execute_batch("create table t (v text)").map_err(|error| sql_error("create", error)))
        .unwrap();
    for i in 0..600 {
        let value = format!("{i:04}{}", "y".repeat(1000));
        file.write(value.len(), move |tx| {
            tx.execute("insert into t (v) values (?1)", [&value]).map(drop).map_err(|error| sql_error("insert", error))
        })
        .unwrap();
    }
    file.close().unwrap();
    let segments: Vec<_> = fs::read_dir(&logs).unwrap().map(|found| found.unwrap().metadata().unwrap().len()).collect();
    let bytes: u64 = segments.iter().sum();
    assert!(segments.len() > 1 && bytes <= bounds.keep + bounds.segment, "{} segments, {bytes} bytes", segments.len());
    let mut sequences = Vec::new();
    let mut previous = None;
    Log::read(&logs, |entry| {
        assert!(previous.is_none_or(|check| check == entry.previous), "each entry names the one before");
        assert_eq!((entry.kind, entry.page_size), (Kind::Commit, 4096));
        assert!(entry.size > 0 && !entry.pages.is_empty());
        previous = Some(entry.check);
        sequences.push(entry.sequence);
        Ok(())
    })
    .unwrap();
    assert!(sequences[0] > 1, "the oldest segments went");
    assert!(sequences.windows(2).all(|pair| pair[1] == pair[0] + 1), "what is kept has no hole");
    assert_eq!(*sequences.last().unwrap(), 600 + 2, "a beginning, the table and each insert");
}

// contract: REPL-14
#[test]
fn a_commit_past_what_an_entry_holds_is_a_gap_the_log_reads_back() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join(DIR).join("test.db");
    let bounds = Bounds { segment: 64 << 10, keep: 256 << 10, keep_free: 0 };
    let log = Log::open(logs.clone(), bounds, Arc::default()).unwrap();
    let observer: &dyn crate::sqlite::Observe = &log;
    let position = |frame| crate::sqlite::Position { checkpoints: 1, salts: [7, 9], frame };
    let page = vec![5u8; 4096];
    let commit = |frame, pages: u32| crate::sqlite::Commit {
        position: position(frame),
        page_size: 4096,
        size: pages,
        pages: (1..=pages).map(|number| (number, page.as_slice())).collect(),
    };
    observer.begin(position(0), 0).unwrap();
    observer.committed(&commit(2, 2)).unwrap();
    // 262,144 pages of 4 KiB with their numbers are past 1 GiB: one buffer stands for each, and none is copied
    observer.committed(&commit(262_146, 262_144)).unwrap();
    observer.committed(&commit(262_147, 1)).unwrap();
    observer.sync().unwrap();
    assert_eq!(observer.last(), Some(position(262_147)), "the log stands where the commits end");
    let mut kinds = Vec::new();
    Log::read(&logs, |entry| {
        kinds.push((entry.sequence, entry.kind, entry.pages.len()));
        Ok(())
    })
    .unwrap();
    assert_eq!(kinds, [(1, Kind::Begin, 0), (2, Kind::Commit, 2), (3, Kind::Gap, 0), (4, Kind::Commit, 1)]);
}

// contract: REPL-04
#[test]
fn a_copy_takes_a_file_s_log_whole_with_no_engine_open() {
    let home = tempfile::tempdir().unwrap();
    let logs = home.path().join(DIR).join("test.db");
    let observer: Arc<dyn crate::sqlite::Observe> =
        Arc::new(Log::open(logs.clone(), Bounds::default(), Arc::default()).unwrap());
    let file = File::open_observed(home.path().join("test.db"), Config::default(), Some(observer)).unwrap();
    file.transaction(|tx| tx.execute_batch("create table t (v text)").map_err(|error| sql_error("create", error)))
        .unwrap();
    for i in 0..50 {
        let value = format!("row {i}");
        file.write(value.len(), move |tx| {
            tx.execute("insert into t (v) values (?1)", [&value]).map(drop).map_err(|error| sql_error("insert", error))
        })
        .unwrap();
    }
    file.close().unwrap();

    let there = tempfile::tempdir().unwrap();
    let options = crate::Options { node: Some(Node::default()), background: false, ..crate::Options::default() };
    let store = crate::Store::open(there.path(), options).unwrap();
    let copy = super::copy::Copy::start(&store, "test.db").unwrap();
    Log::read(&logs, |entry| copy.apply(&entry, None)).unwrap();
    assert_eq!(copy.applied(), 52, "a beginning, the table and each row");
    let read = File::open_copy(there.path().join("test.db"), Config::default()).unwrap();
    let rows: i64 = read
        .read(|connection| {
            connection.query_row("select count(*) from t", [], |row| row.get(0)).map_err(|e| sql_error("count", e))
        })
        .unwrap();
    assert_eq!(rows, 50);
    let refused = read.write(0, |tx| tx.execute("delete from t", []).map(drop).map_err(|e| sql_error("delete", e)));
    assert_eq!(refused.unwrap_err().kind(), crate::ErrorKind::Invalid);
}

#[test]
fn a_log_keeps_the_segments_a_node_linked_now_has_not_applied_within_four_times_its_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join(DIR).join("test.db");
    let bounds = Bounds { segment: 64 << 10, keep: 256 << 10, keep_free: 0 };
    let acks = Arc::new(super::log::Acks::default());
    acks.linked("behind", "eu:7444");
    acks.held("behind", "test.db", 1);
    let log = Log::open(logs.clone(), bounds, Arc::default()).unwrap().followed("test.db", Arc::clone(&acks));
    let observer: Arc<dyn crate::sqlite::Observe> = Arc::new(log);
    let file = File::open_observed(dir.path().join("test.db"), Config::default(), Some(observer)).unwrap();
    file.transaction(|tx| tx.execute_batch("create table t (v text)").map_err(|error| sql_error("create", error)))
        .unwrap();
    let write = |file: &File, from: usize, count: usize| {
        for i in from..from + count {
            let value = format!("{i:04}{}", "y".repeat(1000));
            file.write(value.len(), move |tx| {
                tx.execute("insert into t (v) values (?1)", [&value]).map(drop).map_err(|e| sql_error("insert", e))
            })
            .unwrap();
        }
    };
    let bytes = || fs::read_dir(&logs).unwrap().map(|found| found.unwrap().metadata().unwrap().len()).sum::<u64>();
    write(&file, 0, 600);
    assert!(bytes() > bounds.keep + bounds.segment, "kept for the node behind: {} bytes", bytes());
    write(&file, 600, 900);
    assert!(bytes() <= 4 * bounds.keep + bounds.segment, "within four times the bytes: {} bytes", bytes());

    acks.held("behind", "test.db", 10_000);
    write(&file, 1500, 100);
    assert!(bytes() <= bounds.keep + bounds.segment, "once applied, the bound again: {} bytes", bytes());
    file.close().unwrap();
}

#[test]
fn a_torn_tail_is_cut_and_damage_before_other_entries_is_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join(DIR).join("test.db");
    let observer: Arc<dyn crate::sqlite::Observe> =
        Arc::new(Log::open(logs.clone(), Bounds::default(), Arc::default()).unwrap());
    let file = File::open_observed(dir.path().join("test.db"), Config::default(), Some(observer)).unwrap();
    file.transaction(|tx| tx.execute_batch("create table t (v text)").map_err(|error| sql_error("create", error)))
        .unwrap();
    for i in 0..20 {
        let value = format!("row {i}");
        file.write(value.len(), move |tx| {
            tx.execute("insert into t (v) values (?1)", [&value]).map(drop).map_err(|error| sql_error("insert", error))
        })
        .unwrap();
    }
    file.close().unwrap();
    let segment = segment_path(&logs, segments_in(&logs).unwrap()[0]);
    let whole = fs::read(&segment).unwrap();
    let last = |bytes: &[u8]| {
        fs::write(&segment, bytes).unwrap();
        Log::last_in(&logs).map(|point| point.map(|point| point.sequence))
    };

    assert_eq!(last(&whole).unwrap(), Some(22), "a beginning, the table and each row");
    assert_eq!(last(&whole[..whole.len() - 10]).unwrap(), Some(21), "the last entry cut short");
    let grown = [&whole[..whole.len() - 10], &[0; 4096][..]].concat();
    assert_eq!(last(&grown).unwrap(), Some(21), "the zeros a file grew by");

    let mut damaged = whole.clone();
    damaged[whole.len() / 2] ^= 0xff;
    let refused = last(&damaged).unwrap_err();
    assert_eq!(refused.kind(), crate::ErrorKind::Corrupt);
    assert!(refused.to_string().contains(&segment.display().to_string()), "{refused}");
    let refused = Log::open(logs.clone(), Bounds::default(), Arc::default()).err().expect("damage is not an end");
    assert_eq!(refused.kind(), crate::ErrorKind::Corrupt);
    assert_eq!(fs::read(&segment).unwrap(), damaged, "nothing after the damage was cut");
}

// An append a full disk cut short leaves part of an entry, which a reader
// takes for damage once the entry sent again follows it.
#[test]
fn a_copy_s_append_that_fails_partway_leaves_a_log_that_reads_and_takes_the_entry_again() {
    let home = tempfile::tempdir().unwrap();
    let logs = home.path().join(DIR).join("test.db");
    let observer: Arc<dyn crate::sqlite::Observe> =
        Arc::new(Log::open(logs.clone(), Bounds::default(), Arc::default()).unwrap());
    let file = File::open_observed(home.path().join("test.db"), Config::default(), Some(observer)).unwrap();
    file.transaction(|tx| tx.execute_batch("create table t (v text)").map_err(|error| sql_error("create", error)))
        .unwrap();
    for i in 0..5 {
        let value = format!("row {i}");
        file.write(value.len(), move |tx| {
            tx.execute("insert into t (v) values (?1)", [&value]).map(drop).map_err(|error| sql_error("insert", error))
        })
        .unwrap();
    }
    file.close().unwrap();
    let segment = fs::read(segment_path(&logs, segments_in(&logs).unwrap()[0])).unwrap();
    let mut entries = Vec::new();
    let mut at = super::entry::MAGIC.len();
    while let Some((_, used)) = super::entry::decode(&segment[at..]).unwrap() {
        entries.push(segment[at..at + used].to_vec());
        at += used;
    }

    let there = tempfile::tempdir().unwrap();
    let kept = there.path().join(DIR).join("test.db");
    let copy = Log::open(kept.clone(), Bounds::default(), Arc::default()).unwrap();
    let keep = |bytes: &[u8]| copy.keep(&super::entry::decode(bytes).unwrap().unwrap().0, bytes);
    let (last, before) = entries.split_last().unwrap();
    before.iter().for_each(|bytes| keep(bytes).unwrap());
    copy.tear_next_append(last.len() / 2);
    assert_eq!(keep(last).unwrap_err().kind(), crate::ErrorKind::Io);
    keep(last).unwrap();
    let mut read = 0;
    Log::read(&kept, |_| {
        read += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(read, entries.len(), "every entry, each once");
}
