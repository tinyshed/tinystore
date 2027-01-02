//! What a file is made from, old files served, failures kept and the bound of
//! a set's builds.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::blobs::fixture::*;
use crate::blobs::upload::INLINE;
use crate::blobs::{Builds, Files, Fill, StoredFile};
use crate::{Error, ErrorKind, Result};

fn text(mut file: StoredFile) -> String {
    String::from_utf8(file.read_all().unwrap()).unwrap()
}

/// A call of `path` from `input` whose function, should it run, gives `made`.
fn made(files: &Files, path: &str, input: i32, made: &'static str) -> String {
    text(files.key(path).input(&input).get_or_create(|| Ok::<_, Error>(made)).unwrap())
}

/// Waits until `f` has `runs` runs under way and `waiters` calls waiting for one.
fn until_under_way(f: &Fixture, runs: usize, waiters: usize) {
    let started = Instant::now();
    while f.blobs().fills.under_way() != (runs, waiters) {
        assert!(started.elapsed() < Duration::from_secs(10), "under way: {:?}", f.blobs().fills.under_way());
        thread::sleep(Duration::from_millis(1));
    }
}

// contract: BLOB-40
#[test]
fn a_file_is_made_again_when_its_input_differs_and_read_when_it_does_not() {
    let f = fixture();
    let pdfs = f.files("pdfs");
    assert_eq!(made(&pdfs, "book.pdf", 1, "one"), "one");
    assert_eq!(made(&pdfs, "book.pdf", 1, "never"), "one");
    assert_eq!(made(&pdfs, "book.pdf", 2, "two"), "two", "made again over the old file");
    assert_eq!(text(pdfs.key("book.pdf").get_or_create(|| Ok::<_, Error>("never")).unwrap()), "two", "no input asks");

    pdfs.put("book.pdf", b"by hand").unwrap();
    assert_eq!(text(pdfs.key("book.pdf").get_or_create(|| Ok::<_, Error>("never")).unwrap()), "by hand");
    assert_eq!(made(&pdfs, "book.pdf", 2, "two again"), "two again", "nothing says what a put's file is made from");

    pdfs.copy("book.pdf", "copy.pdf").unwrap();
    assert_eq!(made(&pdfs, "copy.pdf", 2, "never"), "two again", "the same bytes, made from the same input");
    let f = f.reopen();
    assert_eq!(made(&f.files("pdfs"), "book.pdf", 2, "never"), "two again", "kept in the file");
}

// contract: BLOB-40
#[test]
fn a_call_with_another_input_waits_for_the_run_under_way_and_then_makes_its_own() {
    let f = fixture();
    let pdfs = f.files("pdfs");
    let (started, starting) = mpsc::channel();
    let (go, wait) = mpsc::channel::<()>();
    thread::scope(|scope| {
        let pdfs = &pdfs;
        let first = scope.spawn(move || {
            pdfs.key("book.pdf").input(&1).get_or_create(|| {
                started.send(()).unwrap();
                wait.recv().unwrap();
                Err::<&str, _>(Error::not_found("line 12"))
            })
        });
        starting.recv().unwrap();
        let second = scope.spawn(move || made(pdfs, "book.pdf", 2, "two"));
        until_under_way(&f, 1, 1);
        go.send(()).unwrap();
        assert_eq!(first.join().unwrap().unwrap_err().kind(), ErrorKind::NotFound);
        assert_eq!(second.join().unwrap(), "two", "the failure of another input is not its own");
    });
}

// contract: BLOB-41
#[test]
fn a_stale_file_is_served_at_once_while_one_build_makes_the_new_one() {
    let f = fixture();
    let pdfs = f.files("pdfs");
    made(&pdfs, "book.pdf", 1, "one");
    let (started, starting) = mpsc::channel();
    let (go, wait) = mpsc::channel::<()>();
    let builds = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&builds);
    let slow = move || {
        counted.fetch_add(1, Ordering::SeqCst);
        started.send(()).unwrap();
        wait.recv().unwrap();
        Ok::<_, Error>("two")
    };
    let stale = pdfs.key("book.pdf").input(&2).serve_stale().get_or_create(slow).unwrap();
    assert!(stale.stale());
    assert_eq!(text(stale), "one");
    starting.recv().unwrap();
    for _ in 0..3 {
        let beside = pdfs.key("book.pdf").input(&2).serve_stale();
        let beside = beside.get_or_create(|| -> Result<&str> { panic!("a second build") }).unwrap();
        assert!(beside.stale());
    }
    go.send(()).unwrap();
    until_under_way(&f, 0, 0);
    let fresh = pdfs.key("book.pdf").input(&2).serve_stale().get_or_create(|| Ok::<_, Error>("never")).unwrap();
    assert!(!fresh.stale());
    assert_eq!((text(fresh), builds.load(Ordering::SeqCst)), ("two".to_owned(), 1));

    let refused = pdfs.key("book.pdf").serve_stale().get_or_create(|| Ok::<_, Error>("never")).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Invalid, "{refused}");
}

// contract: BLOB-41
#[test]
fn a_build_behind_a_stale_file_that_fails_keeps_it() {
    let f = fixture();
    let pdfs = f.files("pdfs");
    made(&pdfs, "book.pdf", 1, "one");
    let call = |work: fn() -> Result<&'static str>| {
        let call = pdfs.key("book.pdf").input(&2).backoff(Duration::from_secs(600));
        call.serve_stale().get_or_create(work).unwrap()
    };
    assert_eq!(text(call(|| panic!("a bug"))), "one");
    until_under_way(&f, 0, 0);
    assert_eq!(text(call(|| panic!("ran within its backoff"))), "one");
    assert_eq!(f.blobs().fills.under_way(), (0, 0), "no build before then");
    f.clock.advance(Duration::from_secs(600));
    assert!(call(|| Ok("two")).stale());
    until_under_way(&f, 0, 0);
    assert_eq!(text(call(|| panic!("a hit"))), "two");
}

// contract: BLOB-42
#[test]
fn a_kept_failure_answers_its_input_until_its_time_across_a_restart() {
    let f = fixture();
    let minutes = Duration::from_secs(600);
    let broken = |files: &Files, input: i32| {
        let call = files.key("broken.pdf").input(&input).backoff(minutes);
        call.get_or_create(|| Err::<&str, _>(Error::not_found("line 12: undefined command"))).unwrap_err()
    };
    let first = broken(&f.files("pdfs"), 1);
    assert_eq!(first.to_string(), "line 12: undefined command: not found", "its own caller gets its own error");
    let f = f.reopen();
    let pdfs = f.files("pdfs");
    let kept = pdfs.key("broken.pdf").input(&1).get_or_create(|| -> Result<&str> { panic!("built again") });
    let kept = kept.unwrap_err();
    assert_eq!(kept.kind(), ErrorKind::NotFound);
    assert!(kept.to_string().starts_with("files pdfs: \"broken.pdf\": line 12: undefined command"), "{kept}");
    assert!(kept.fact("retryAt").is_some());
    assert_eq!(made(&pdfs, "broken.pdf", 2, "fixed"), "fixed", "another input is another build");
    assert_eq!(f.rows("failures"), 0, "a file there says that the failure is past");

    broken(&pdfs, 3);
    pdfs.delete("broken.pdf").unwrap();
    assert_eq!(made(&pdfs, "broken.pdf", 3, "fixed"), "fixed", "a delete forgets the failure");
    broken(&pdfs, 4);
    f.clock.advance(minutes);
    assert_eq!(made(&pdfs, "broken.pdf", 4, "fixed"), "fixed", "its time is over");
    broken(&pdfs, 5);
    f.clock.advance(minutes);
    crate::blobs::maintain(&f.store).unwrap();
    assert_eq!(f.rows("failures"), 0, "upkeep forgets those that are over");
}

// contract: BLOB-43
#[test]
fn a_file_not_to_be_kept_reaches_every_call_that_waited_and_is_written_nowhere() {
    let f = fixture();
    let pdfs = f.files("pdfs");
    let large = bytes(3 * INLINE);
    let (started, starting) = mpsc::channel();
    let (go, wait) = mpsc::channel::<()>();
    thread::scope(|scope| {
        let (pdfs, large) = (&pdfs, &large);
        let first = scope.spawn(move || {
            pdfs.key("book.pdf").content_type("application/pdf").get_or_create(|| {
                started.send(()).unwrap();
                wait.recv().unwrap();
                Ok::<_, Error>(Fill::reader(std::io::Cursor::new(large.clone())).cache(false))
            })
        });
        starting.recv().unwrap();
        let waiting: Vec<_> = (0..3)
            .map(|_| scope.spawn(|| pdfs.key("book.pdf").get_or_create(|| -> Result<&str> { panic!("ran again") })))
            .collect();
        until_under_way(&f, 1, 3);
        go.send(()).unwrap();
        for call in waiting.into_iter().chain([first]) {
            let mut given = call.join().unwrap().unwrap();
            assert_eq!(given.info().content_type, "application/pdf");
            assert_eq!(&given.read_all().unwrap(), large);
        }
    });
    assert!(pdfs.head("book.pdf").unwrap().is_none());
    assert!(f.uploads().is_empty());
    assert_eq!(made(&pdfs, "book.pdf", 1, "real"), "real", "the next call makes its own");

    let stand_in = pdfs.key("book.pdf").input(&2).get_or_create(|| Ok::<_, Error>(Fill::bytes("later").cache(false)));
    assert_eq!(text(stand_in.unwrap()), "later");
    assert_eq!(text(pdfs.get("book.pdf").unwrap().unwrap()), "real", "the older file stays as it was");
    assert_eq!(made(&pdfs, "book.pdf", 1, "again"), "real", "and is still the one of its input");
}

// contract: BLOB-44
#[test]
fn a_build_past_its_set_s_bound_waits_its_turn_and_past_that_fails_at_once() {
    let f = fixture();
    let pdfs = f.store.files("pdfs").builds(Builds { concurrency: 2, max_waiting: Some(1) }).open().unwrap();
    let (started, starting) = mpsc::channel();
    let (now, peak) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let (gate, open) = mpsc::channel::<()>();
    let open = std::sync::Mutex::new(open);
    let build = |path: &str| {
        let made = pdfs.key(path).get_or_create(|| {
            peak.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            started.send(()).unwrap();
            open.lock().unwrap().recv().unwrap();
            now.fetch_sub(1, Ordering::SeqCst);
            Ok::<_, Error>("made")
        });
        made.map(text)
    };
    thread::scope(|scope| {
        let build = &build;
        let running: Vec<_> = ["a", "b"].map(|path| scope.spawn(move || build(path))).into();
        starting.recv().unwrap();
        starting.recv().unwrap();
        let queued = scope.spawn(move || build("c"));
        until_under_way(&f, 3, 0);
        let refused = build("d").unwrap_err();
        assert_eq!((refused.kind(), refused.fact("limit")), (ErrorKind::Limit, Some("waiting builds")), "{refused}");
        let joined = scope.spawn(move || build("c"));
        until_under_way(&f, 3, 1);
        (0..3).for_each(|_| gate.send(()).unwrap());
        for call in running.into_iter().chain([queued, joined]) {
            assert_eq!(call.join().unwrap().unwrap(), "made");
        }
    });
    assert_eq!(peak.load(Ordering::SeqCst), 2);
    let refused = f.store.files("pdfs").builds(Builds { concurrency: 0, max_waiting: None }).open().unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Invalid, "{refused}");
}

// contract: STORE-11, BLOB-40
#[test]
fn files_of_the_release_before_are_read_and_made_again_only_for_an_input() {
    let f = fixture();
    f.files("pdfs").put("book.pdf", b"of 0.15").unwrap();
    let path = f.dir.path().join("blobs/blobs.db");
    f.store.close().unwrap();
    // as 0.15 left it: its getOrCreate's claims in a table, and no input beside a file
    let back = "alter table _tinystore_blobs_files drop column input; drop table _tinystore_blobs_failures;
        create table _tinystore_blobs_filling (set_id integer not null, path text not null, owner integer not null,
            until integer not null, primary key (set_id, path)) strict, without rowid;
        insert into _tinystore_blobs_filling values (1, 'left.pdf', 7, 9000000000000);
        delete from _tinystore_migrations where history = 'blobs' and version >= 8";
    let file = crate::sqlite::File::open(&path, crate::sqlite::Config::default()).unwrap();
    let before = &crate::blobs::engine::MIGRATIONS[..7];
    let refused = file.migrate("blobs", before).unwrap_err();
    assert!(refused.to_string().contains("a newer program migrated it"), "{refused}");
    file.transaction(|tx| tx.execute_batch(back).map_err(|error| crate::sqlite::sql_error("a test", error))).unwrap();
    file.migrate("blobs", before).unwrap();
    file.close().unwrap();

    let f = f.reopen();
    let pdfs = f.files("pdfs");
    let read = pdfs.key("book.pdf").get_or_create(|| -> Result<&str> { panic!("a hit") }).unwrap();
    assert_eq!(text(read), "of 0.15");
    assert_eq!(made(&pdfs, "left.pdf", 1, "made"), "made", "a claim a dead process left holds nothing");
    assert_eq!(made(&pdfs, "book.pdf", 1, "made again"), "made again");
}
