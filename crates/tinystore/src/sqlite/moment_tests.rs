//! Files copied at one moment of them all: a row of one that follows a row of
//! another is copied with it, whichever is named first, a transaction that
//! holds one writer and waits for another's goes on through the moment, as
//! one that waits for another thread's commit does, and each copy is a file
//! of one piece with no free page.

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use super::*;
use crate::sqlite::{File, read_copy};

fn with_a_table(dir: &Path, name: &str, gate: &Arc<Gate>) -> File {
    let config = Config { gate: Some(Arc::clone(gate)), ..Config::default() };
    let file = File::open(dir.join(name), config).unwrap();
    file.transaction(|tx| {
        tx.execute_batch("create table t (id integer primary key, v blob)").map_err(|error| sql_error("t", error))
    })
    .unwrap();
    file
}

fn insert(file: &File, id: i64) {
    let insert = move |tx: &crate::sqlite::Tx<'_>| {
        tx.execute("insert into t (id) values (?1)", [id]).map(drop).map_err(|error| sql_error("insert", error))
    };
    file.write(8, insert).unwrap();
}

/// The highest id a copy holds, -1 for none.
fn newest(copy: &Path) -> i64 {
    read_copy(copy, |connection| connection.query_row("select coalesce(max(id), -1) from t", [], |row| row.get(0)))
        .unwrap()
}

fn within_a_minute<T: Send + 'static>(scenario: impl FnOnce() -> T + Send + 'static) -> T {
    let (sent, answered) = mpsc::channel();
    thread::spawn(move || sent.send(scenario()));
    answered.recv_timeout(Duration::from_secs(60)).expect("the scenario ended within a minute")
}

#[test]
fn a_row_that_follows_one_of_another_file_is_copied_with_it_whichever_is_named_first() {
    let dir = tempfile::tempdir().unwrap();
    let gate = Arc::new(Gate::default());
    let (first, then) = (with_a_table(dir.path(), "first.db", &gate), with_a_table(dir.path(), "then.db", &gate));
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            for id in 0.. {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                insert(&first, id);
                insert(&then, id);
            }
        });
        for n in 0..10 {
            thread::sleep(Duration::from_millis(10));
            let into = dir.path().join(format!("copy-{n}"));
            fs::create_dir(&into).unwrap();
            let mut files =
                vec![(first.source().unwrap(), into.join("first.db")), (then.source().unwrap(), into.join("then.db"))];
            if n % 2 == 1 {
                files.reverse();
            }
            copy_at_one_moment(&gate, &files, || ()).unwrap();
            let (first, then) = (newest(&into.join("first.db")), newest(&into.join("then.db")));
            assert!(first == then || first == then + 1, "copy {n}: first.db up to {first}, then.db up to {then}");
        }
        stop.store(true, Ordering::Relaxed);
    });
}

#[test]
fn a_transaction_that_waits_for_another_files_writer_goes_on_through_the_moment() {
    within_a_minute(|| {
        let dir = tempfile::tempdir().unwrap();
        let gate = Arc::new(Gate::default());
        let held = Arc::new(with_a_table(dir.path(), "held.db", &gate));
        let wanted = Arc::new(with_a_table(dir.path(), "wanted.db", &gate));
        let (began, beginning) = mpsc::channel();
        let transaction = {
            let (held, wanted) = (Arc::clone(&held), Arc::clone(&wanted));
            thread::spawn(move || {
                held.transaction(|tx| {
                    tx.execute("insert into t (id) values (1)", []).map_err(|error| sql_error("insert", error))?;
                    began.send(()).unwrap();
                    // the moment shuts the gate and tries both writers meanwhile
                    thread::sleep(Duration::from_millis(100));
                    insert(&wanted, 1);
                    Ok::<_, crate::Error>(())
                })
            })
        };
        beginning.recv().unwrap();
        let into = dir.path().join("copy");
        fs::create_dir(&into).unwrap();
        // the wanted file first, so that the moment holds it while it waits
        let files =
            [(wanted.source().unwrap(), into.join("wanted.db")), (held.source().unwrap(), into.join("held.db"))];
        copy_at_one_moment(&gate, &files, || ()).unwrap();
        transaction.join().unwrap().unwrap();
        assert_eq!((newest(&into.join("held.db")), newest(&into.join("wanted.db"))), (1, 1), "after the transaction");
    });
}

#[test]
fn a_transaction_that_waits_for_a_commit_the_gate_holds_back_goes_on_through_the_moment() {
    within_a_minute(|| {
        let dir = tempfile::tempdir().unwrap();
        let gate = Arc::new(Gate::default());
        let held = Arc::new(with_a_table(dir.path(), "held.db", &gate));
        let wanted = Arc::new(with_a_table(dir.path(), "wanted.db", &gate));
        let (began, beginning) = mpsc::channel();
        let transaction = {
            let (held, wanted, gate) = (Arc::clone(&held), Arc::clone(&wanted), Arc::clone(&gate));
            thread::spawn(move || {
                held.transaction(|tx| {
                    tx.execute("insert into t (id) values (1)", []).map_err(|error| sql_error("insert", error))?;
                    began.send(()).unwrap();
                    while gate.shut.load(Ordering::Acquire) == 0 {
                        thread::sleep(Duration::from_millis(1));
                    }
                    // as an SDK's transaction awaits a write to another file, which another thread commits
                    thread::spawn(move || insert(&wanted, 1)).join().unwrap();
                    Ok::<_, crate::Error>(())
                })
            })
        };
        beginning.recv().unwrap();
        let into = dir.path().join("copy");
        fs::create_dir(&into).unwrap();
        let files =
            [(held.source().unwrap(), into.join("held.db")), (wanted.source().unwrap(), into.join("wanted.db"))];
        copy_at_one_moment(&gate, &files, || ()).unwrap();
        transaction.join().unwrap().unwrap();
        assert_eq!((newest(&into.join("held.db")), newest(&into.join("wanted.db"))), (1, 1), "after the transaction");
    });
}

#[test]
fn a_copy_is_a_file_of_one_piece_with_no_free_page() {
    let dir = tempfile::tempdir().unwrap();
    let gate = Arc::new(Gate::default());
    let file = with_a_table(dir.path(), "test.db", &gate);
    file.write(0, |tx| {
        let fill = "with recursive n(i) as (select 1 union all select i + 1 from n where i < 2000) \
                    insert into t (id, v) select i, randomblob(500) from n";
        tx.execute_batch(fill).map_err(|error| sql_error("fill", error))?;
        tx.execute_batch("delete from t where id > 10").map_err(|error| sql_error("empty", error))
    })
    .unwrap();
    let target = dir.path().join("copy.db");
    copy_at_one_moment(&gate, &[(file.source().unwrap(), target.clone())], || ()).unwrap();

    let header = fs::read(&target).unwrap();
    assert_eq!((header[18], header[19]), (1, 1), "a file of one piece, not a WAL's");
    let free: i64 = read_copy(&target, |c| c.query_row("pragma freelist_count", [], |row| row.get(0))).unwrap();
    assert_eq!((free, newest(&target)), (0, 10));
    let left: Vec<_> = fs::read_dir(dir.path()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert!(!left.iter().any(|name| name.to_string_lossy().starts_with("copy.db.")), "nothing beside it: {left:?}");
}

/// Writes `times` commits that each give every row the next value, and
/// checkpoints as hard as it can beside them, while `work` runs.
#[cfg(feature = "sql")]
fn while_written_hard(file: &File, work: impl FnOnce()) {
    use std::sync::atomic::{AtomicBool, Ordering};

    let over = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            while !over.load(Ordering::SeqCst) {
                let sql = "update t set v = v + 1, pad = randomblob(400)";
                file.write(0, move |tx| tx.execute_batch(sql).map_err(|error| sql_error("write", error))).unwrap();
            }
        });
        scope.spawn(|| {
            let beside = Connection::open(file.path()).unwrap();
            let modes = ["passive", "full", "restart", "truncate"];
            for mode in modes.iter().cycle().take_while(|_| !over.load(Ordering::SeqCst)) {
                let _ = beside.query_row(&format!("pragma wal_checkpoint({mode})"), [], |_| Ok(()));
            }
        });
        struct Ends<'o>(&'o AtomicBool);
        impl Drop for Ends<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let _ends = Ends(&over);
        work();
    });
}

#[cfg(feature = "sql")]
const SEEN: &str = "select min(v), max(v), count(*) from t";

#[cfg(feature = "sql")]
fn rows_to_rewrite(gate: &Arc<Gate>, dir: &Path) -> File {
    let file = File::open(dir.join("test.db"), Config { gate: Some(Arc::clone(gate)), ..Config::default() }).unwrap();
    file.write(0, |tx| {
        let made = "create table t (id integer primary key, v integer not null, pad blob);
            with recursive n(i) as (select 1 union all select i + 1 from n where i < 2000)
            insert into t select i, 0, randomblob(400) from n";
        tx.execute_batch(made).map_err(|error| sql_error("make", error))
    })
    .unwrap();
    file
}

// contract: SQL-90
#[cfg(feature = "sql")]
#[test]
fn a_file_copied_while_it_is_written_and_checkpointed_hard_is_its_moment_whole() {
    let dir = tempfile::tempdir().unwrap();
    let gate = Arc::new(Gate::default());
    let file = rows_to_rewrite(&gate, dir.path());
    let seen = |connection: &Connection| {
        connection.query_row(SEEN, [], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?)))
    };
    while_written_hard(&file, || {
        let (mut with_a_wal, mut alone) = (0, 0);
        for at in 0..25 {
            let target = dir.path().join(format!("copy-{at}.db"));
            let source = file.source().unwrap();
            let (read, beside) = (Read::open(file.path()).unwrap(), Read::open(file.path()).unwrap());
            let frames = {
                let writer = source.writer.as_deref().unwrap();
                let _still = hold_still(&gate, &[writer]);
                read.begin_seeing(&beside).unwrap().expect("nobody else commits while the writer is held")
            };
            as_a_file(&source, &target, (frames, &read.connection)).unwrap();
            *(if frames > 0 { &mut with_a_wal } else { &mut alone }) += 1;
            let moment = seen(&read.connection).unwrap();
            let copy = one_piece(&target).unwrap();
            assert_eq!(seen(&copy).unwrap(), moment, "copy {at}, {frames} frames");
            assert_eq!((moment.0, moment.2), (moment.1, 2000), "one commit, whole");
            let sound: String = copy.query_row("pragma integrity_check", [], |row| row.get(0)).unwrap();
            assert_eq!(sound, "ok", "copy {at}, {frames} frames");
        }
        assert!(with_a_wal > 0, "{with_a_wal} copies took frames of the WAL, {alone} the file alone");
    });
}

// contract: SQL-90
#[cfg(feature = "sql")]
#[test]
fn a_file_others_write_is_copied_whole_by_its_path_alone() {
    let dir = tempfile::tempdir().unwrap();
    let gate = Arc::new(Gate::default());
    let file = rows_to_rewrite(&gate, dir.path());
    while_written_hard(&file, || {
        for at in 0..8 {
            let target = dir.path().join(format!("copy-{at}.db"));
            copy_one(&Gate::default(), &Source::unheld(file.path().to_owned()), &target, || ()).unwrap();
            let (low, high, sound): (i64, i64, String) = read_copy(&target, |copy| {
                let sound = copy.query_row("pragma integrity_check", [], |row| row.get(0))?;
                copy.query_row(SEEN, [], |row| Ok((row.get(0)?, row.get(1)?, sound)))
            })
            .unwrap();
            assert_eq!((low, sound.as_str()), (high, "ok"), "copy {at}");
        }
    });
}

/// What a copy of a file costs as one file, a page at a time, and a page at a
/// time and then packed, as a backup's is, where a tenth of its pages are
/// free; and what each takes of the disk:
///
/// ```text
/// cargo test --release -p tinystore --lib what_a_copy_costs_each_way -- --ignored --nocapture
/// ```
#[cfg(feature = "sql")]
#[test]
#[ignore = "a timing, run by hand"]
fn what_a_copy_costs_each_way() {
    const MIB: u64 = 1 << 20;
    for size in [100, 1024] {
        let dir = tempfile::tempdir().unwrap();
        let file = with_a_table(dir.path(), "test.db", &Arc::new(Gate::default()));
        for part in 0..size / 32 {
            let fill = format!(
                "with recursive n(i) as (select 1 union all select i + 1 from n where i <= 28000)
                insert into t select {part} * 100000 + i, randomblob(1100) from n"
            );
            file.write(0, move |tx| tx.execute_batch(&fill).map_err(|error| sql_error("fill", error))).unwrap();
        }
        let freed = "delete from t where id % 100000 < 2800";
        file.write(0, move |tx| tx.execute_batch(freed).map_err(|error| sql_error("free", error))).unwrap();
        let free = || crate::space::available(dir.path()).unwrap();
        let measured = |how: &str, copy: &dyn Fn(&Path)| {
            let target = dir.path().join("copy.db");
            let (before, began) = (free(), std::time::Instant::now());
            copy(&target);
            fs::File::options().write(true).open(&target).unwrap().sync_all().unwrap();
            let took = began.elapsed();
            let taken = before.saturating_sub(free()) / MIB;
            println!("  {how:<14} {took:>8.2?}, {taken} MiB less free");
            fs::remove_file(&target).unwrap();
        };
        println!("{} MiB:", fs::metadata(file.path()).unwrap().len() / MIB);
        let gate = Gate::default();
        for _ in 0..3 {
            measured("as one file", &|target| {
                copy_one(&gate, &file.source().unwrap(), target, || ()).unwrap();
            });
            measured("by its pages", &|target| {
                let read = Read::open(file.path()).unwrap();
                read.begin().unwrap();
                read.pages_into(target).unwrap();
            });
            measured("and packed", &|target| {
                copy_at_one_moment(&gate, &[(file.source().unwrap(), target.to_owned())], || ()).unwrap();
            });
        }
    }
}
