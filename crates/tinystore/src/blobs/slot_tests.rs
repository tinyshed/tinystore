//! Places held for files whose bytes come later: what a reservation counts
//! toward, what lands in it, how it ends, and the bound of a folder.

use std::io::Write as _;
use std::sync::Barrier;
use std::time::Duration;

use crate::blobs::fixture::{Fixture, HOUR, bytes, fixture};
use crate::blobs::upload::INLINE;
use crate::blobs::{Files, WhenFull, maintain};
use crate::{ErrorKind, Result};

/// A body past what stays inline, so that it is an object.
const BODY: usize = INLINE + 100;

fn is<T: std::fmt::Debug>(kind: ErrorKind, result: Result<T>) {
    assert_eq!(result.unwrap_err().kind(), kind);
}

fn paths(files: &Files) -> Vec<String> {
    files.list().page().unwrap().files.into_iter().map(|info| info.path).collect()
}

// contract: BLOB-29
#[test]
fn a_slots_commit_publishes_exactly_the_bytes_put_whole() {
    let f = fixture();
    let docs = f.files("docs");
    docs.put("report.pdf", b"the old one").unwrap();
    let call = docs.key("report.pdf").content_type("application/pdf").meta("by", "ann");
    let slot = call.reserve(BODY as u64, HOUR).unwrap();
    assert_eq!((slot.path(), slot.size(), slot.content_type()), ("report.pdf", BODY as u64, "application/pdf"));
    is(ErrorKind::Invalid, slot.commit());
    is(ErrorKind::Invalid, slot.put(bytes(BODY - 1)));
    is(ErrorKind::Invalid, slot.put(bytes(BODY + 1)));
    slot.put(vec![7; BODY]).unwrap();
    let put = slot.put(bytes(BODY)).unwrap();
    assert_eq!(docs.get("report.pdf").unwrap().unwrap().read_all().unwrap(), b"the old one");
    assert_eq!(f.objects().len(), 1, "the second put let the first's bytes go");
    let report = slot.commit().unwrap();
    assert_eq!((&report.etag, report.size, report.meta["by"].as_str()), (&put.etag, BODY as u64, "ann"));
    let mut read = docs.get("report.pdf").unwrap().unwrap();
    assert_eq!(read.info().content_type, "application/pdf");
    assert_eq!(read.read_all().unwrap(), bytes(BODY));
    is(ErrorKind::Lost, slot.commit());
    is(ErrorKind::Lost, slot.put(bytes(BODY)));
    slot.cancel().unwrap();
    assert_eq!(paths(&docs), ["report.pdf"], "a slot that is over cancels nothing");
    assert_eq!((f.objects().len(), f.uploads().len()), (1, 0));
}

#[test]
fn a_body_goes_into_a_slot_a_piece_at_a_time_and_stays_inline_when_small() {
    let f = fixture();
    let docs = f.files("docs");
    let slot = docs.key("a").reserve(10, HOUR).unwrap();
    let mut upload = slot.upload().unwrap();
    upload.write_all(b"01234").unwrap();
    upload.write_all(b"56789").unwrap();
    upload.commit().unwrap();
    slot.commit().unwrap();
    assert_eq!(docs.get("a").unwrap().unwrap().read_all().unwrap(), b"0123456789");
    assert_eq!((f.objects().len(), f.rows("bodies")), (0, 1));
    let nothing = docs.key("empty").reserve(0, HOUR).unwrap();
    nothing.put(b"").unwrap();
    assert_eq!(nothing.commit().unwrap().size, 0);
}

#[test]
fn a_file_committed_takes_its_own_term_from_the_commit() {
    let f = fixture();
    let docs = f.store.files("docs").ttl(3 * HOUR).open().unwrap();
    let own = docs.key("own").ttl(HOUR).reserve(1, 2 * HOUR).unwrap();
    let handles = docs.key("handles").reserve(1, 2 * HOUR).unwrap();
    own.put(b"1").unwrap();
    handles.put(b"1").unwrap();
    f.clock.advance(HOUR);
    let (own, handles) = (own.commit().unwrap(), handles.commit().unwrap());
    assert_eq!(own.expires.unwrap().duration_since(own.last_modified).unwrap(), HOUR);
    assert_eq!(handles.expires.unwrap().duration_since(handles.last_modified).unwrap(), 3 * HOUR);
}

#[test]
fn a_path_holds_one_reservation_which_its_path_finds() {
    let f = fixture();
    let docs = f.files("docs").folder("42");
    assert!(docs.slot("a").unwrap().is_none());
    let slot = docs.key("a").meta("by", "ann").reserve(3, HOUR).unwrap();
    is(ErrorKind::Conflict, docs.key("a").reserve(3, HOUR));
    let found = docs.slot("a").unwrap().unwrap();
    assert_eq!((found.path(), found.size(), found.expires()), ("a", 3, slot.expires()));
    found.put(b"abc").unwrap();
    // a write and a delete of the path go their own way
    docs.put("a", b"meanwhile").unwrap();
    docs.delete("a").unwrap();
    assert_eq!(slot.commit().unwrap().meta["by"], "ann");
    let stale = slot;
    let next = docs.key("a").reserve(3, HOUR).unwrap();
    is(ErrorKind::Lost, stale.put(b"old"));
    stale.cancel().unwrap();
    next.put(b"new").unwrap();
    next.cancel().unwrap();
    assert!(docs.slot("a").unwrap().is_none());
    is(ErrorKind::Invalid, docs.key("b").reserve(3, Duration::ZERO));
    is(ErrorKind::Invalid, docs.key("b").if_match("x").reserve(3, HOUR));
    let small = f.store.files("docs").max_file_size(10).open().unwrap();
    is(ErrorKind::Limit, small.key("b").reserve(11, HOUR));
}

// contract: BLOB-26
#[test]
fn of_reservations_and_writes_made_at_once_those_that_succeed_fit_together() {
    let f = fixture();
    let docs = f.store.files("docs").max_size(100).when_full(WhenFull::Refuse).open().unwrap();
    let start = Barrier::new(8);
    let took: usize = std::thread::scope(|scope| {
        let race = |n: usize| {
            let (docs, start) = (&docs, &start);
            move || {
                start.wait();
                let path = n.to_string();
                let took = if n.is_multiple_of(2) {
                    docs.key(&path).reserve(30, HOUR).map(drop)
                } else {
                    docs.put(&path, bytes(30)).map(drop)
                };
                match took {
                    Ok(()) => 1,
                    Err(error) => {
                        assert_eq!((error.kind(), error.fact("limit")), (ErrorKind::Limit, Some("set bytes")));
                        0
                    }
                }
            }
        };
        let running: Vec<_> = (0..8).map(|n| scope.spawn(race(n))).collect();
        running.into_iter().map(|one| one.join().unwrap()).sum()
    });
    assert_eq!(took, 3);
    let usage = docs.usage().unwrap();
    assert_eq!(usage.size + usage.reserved, 90);
}

// contract: BLOB-28
#[test]
fn a_hold_that_ran_out_gives_its_place_to_the_next_write_that_needs_it() {
    let f = fixture();
    let docs = f.store.files("docs").max_size(100).when_full(WhenFull::Refuse).open().unwrap();
    let slot = docs.key("a").reserve(80, HOUR).unwrap();
    slot.put(bytes(80)).unwrap();
    is(ErrorKind::Limit, docs.put("b", bytes(30)));
    f.clock.advance(HOUR);
    // nothing ran maintenance: the write itself ended the hold
    docs.put("b", bytes(30)).unwrap();
    assert_eq!((f.rows("holds"), f.rows("contents")), (0, 1));
    is(ErrorKind::Lost, slot.commit());
    is(ErrorKind::Lost, slot.put(bytes(80)));
    assert!(docs.slot("a").unwrap().is_none());
}

#[test]
fn maintenance_ends_the_holds_that_ran_out_and_removes_their_bytes() {
    let f = fixture();
    let docs = f.files("docs");
    for n in 0..3 {
        docs.key(&n.to_string()).reserve(BODY as u64, HOUR).unwrap().put(bytes(BODY)).unwrap();
    }
    docs.key("later").reserve(1, 3 * HOUR).unwrap();
    f.clock.advance(2 * HOUR);
    assert_eq!(docs.usage().unwrap().reserved, 1, "one that ran out is reserved no more");
    assert_eq!(maintain(&f.store).unwrap().reservations, 3);
    assert_eq!((f.rows("holds"), f.objects().len()), (1, 0));
}

#[test]
fn a_place_evicts_files_and_nothing_evicts_a_place() {
    let f = fixture();
    let thumbs = f.store.files("thumbs").max_size(100).open().unwrap();
    for name in ["a", "b", "c"] {
        thumbs.put(name, bytes(30)).unwrap();
        f.clock.advance(Duration::from_secs(1));
    }
    let slot = thumbs.key("new").reserve(60, HOUR).unwrap();
    assert_eq!(paths(&thumbs), ["c"]);
    let refused = thumbs.key("more").reserve(50, HOUR).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Limit);
    assert!(refused.to_string().contains("60 bytes of the set are reserved"), "{refused}");
    assert_eq!(paths(&thumbs), ["c"], "a refused place evicts nothing");
    // a ceiling lowered under the place evicts the files, and the place stays
    thumbs.set_max_size(50).apply().unwrap();
    assert_eq!(paths(&thumbs), Vec::<String>::new());
    slot.put(bytes(60)).unwrap();
    slot.commit().unwrap();
    assert_eq!(paths(&thumbs), ["new"], "its place was held");
}

// contract: BLOB-27
#[test]
fn a_write_that_grows_a_folder_past_its_bound_is_refused_and_removes_nothing() {
    let f = fixture();
    let all = f.files("spaces");
    // written before any handle bounds a folder
    all.put("1/a", bytes(40)).unwrap();
    all.put("1/deep/b", bytes(20)).unwrap();
    all.key("1/held").reserve(10, HOUR).unwrap();
    let spaces = f.store.files("spaces").max_folder_size(100).open().unwrap();
    let refused = spaces.folder(1).put("c", bytes(31)).unwrap_err();
    assert_eq!((refused.kind(), refused.fact("limit")), (ErrorKind::Limit, Some("folder bytes")));
    assert_eq!((refused.fact("wanted"), refused.fact("bound")), (Some("101"), Some("100")));
    spaces.folder(1).put("c", bytes(30)).unwrap();
    is(ErrorKind::Limit, spaces.key("1/d").reserve(1, HOUR));
    spaces.put("2/a", bytes(90)).unwrap();
    spaces.put("of-no-folder", bytes(500)).unwrap();
    is(ErrorKind::Limit, spaces.copy("2/a", "1/copied"));
    is(ErrorKind::Limit, spaces.rename("2/a", "1/moved"));
    spaces.rename("1/a", "1/renamed").unwrap();
    // past the bound through a handle without it, a write that grows nothing goes on
    all.put("1/more", bytes(50)).unwrap();
    spaces.put("1/more", bytes(50)).unwrap();
    is(ErrorKind::Limit, spaces.put("1/more", bytes(51)));
    spaces.folder(1).clear().unwrap();
    spaces.put("1/a", bytes(100)).unwrap();
}

// contract: BLOB-25
#[test]
fn a_clear_of_a_folder_ends_the_reservations_in_it() {
    let f = fixture();
    let docs = f.files("docs");
    let inside = docs.folder("1").key("a").reserve(BODY as u64, HOUR).unwrap();
    inside.put(bytes(BODY)).unwrap();
    let beside = docs.folder("2").key("a").reserve(5, HOUR).unwrap();
    assert_eq!((docs.usage().unwrap().reserved, docs.folder("2").usage().unwrap().reserved), (BODY as u64 + 5, 5));
    docs.folder("1").clear().unwrap();
    is(ErrorKind::Lost, inside.commit());
    assert_eq!((docs.usage().unwrap().reserved, f.objects().len()), (5, 0));
    beside.put(b"12345").unwrap();
    beside.commit().unwrap();
}

// contract: BLOB-30
#[test]
fn a_slot_whose_bytes_landed_is_found_after_a_restart() {
    let f = fixture();
    f.files("docs").key("a").reserve(BODY as u64, HOUR).unwrap().put(bytes(BODY)).unwrap();
    let f = f.reopen();
    maintain(&f.store).unwrap();
    let docs = f.files("docs");
    docs.slot("a").unwrap().unwrap().commit().unwrap();
    assert_eq!(docs.get("a").unwrap().unwrap().read_all().unwrap(), bytes(BODY));
    let f = f.reopen();
    f.clock.advance(HOUR);
    assert_eq!(f.files("docs").get("a").unwrap().unwrap().read_all().unwrap(), bytes(BODY));
}

// contract: BLOB-30
#[test]
#[cfg(feature = "sql")]
fn a_place_a_commit_and_a_cancel_go_with_the_databases_rows_or_not_at_all() {
    use crate::sql;
    let f = fixture();
    let db = f.store.database("app").migrations([("0001_uploads.sql", "create table uploads (path text)")]);
    let db = db.open().unwrap();
    let files = db.files("spaces").max_folder_size(BODY as u64).open().unwrap();
    let row = sql!("insert into uploads (path) values ('a')");
    let undone = || crate::Error::invalid("undone");
    let rolled_back = db.tx(|tx| -> Result<()> {
        tx.with(&files).key("1/a").reserve(1, HOUR)?;
        Err(undone())
    });
    is(ErrorKind::Invalid, rolled_back);
    assert!(files.slot("1/a").unwrap().is_none());
    let slot = db.tx(|tx| tx.with(&files).key("1/a").reserve(BODY as u64, HOUR)).unwrap();
    is(ErrorKind::Limit, files.key("1/b").reserve(1, HOUR));
    slot.put(bytes(BODY)).unwrap();
    for end in [true, false] {
        let rolled_back = db.tx(|tx| -> Result<()> {
            tx.exec(row.clone())?;
            if end {
                tx.with(&slot).commit().map(drop)?
            } else {
                tx.with(&slot).cancel()?
            }
            Err(undone())
        });
        is(ErrorKind::Invalid, rolled_back);
        assert!(files.head("1/a").unwrap().is_none());
    }
    db.tx(|tx| -> Result<()> {
        tx.with(&slot).commit()?;
        assert!(tx.with(&files).head("1/a")?.is_some(), "the transaction sees the file it commits");
        tx.exec(row.clone())?;
        Ok(())
    })
    .unwrap();
    assert_eq!(files.get("1/a").unwrap().unwrap().read_all().unwrap(), bytes(BODY));
    assert_eq!(db.one::<i64>(sql!("select count(*) from uploads")).unwrap(), Some(1));
}

/// What a step of [`the_totals_are_what_the_rows_hold`] does to a path.
#[derive(Clone, Debug)]
enum Step {
    Put(usize),
    Reserve(usize),
    Commit,
    Cancel,
    Delete,
    Rename(usize),
    Clear,
    Wait,
    Maintain,
}

const PATHS: [&str; 6] = ["a", "1/a", "1/b", "1/c/d", "2/a", "2/b"];

/// The next of a run of numbers under `below`, the same for a seed every run.
fn next(state: &mut u64, below: usize) -> usize {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 33) as usize % below
}

fn step(state: &mut u64) -> Step {
    match next(state, 17) {
        0..4 => Step::Put(next(state, 60)),
        4..8 => Step::Reserve(next(state, 60)),
        8..10 => Step::Commit,
        10 => Step::Cancel,
        11 => Step::Delete,
        12..14 => Step::Rename(next(state, PATHS.len())),
        14 => Step::Clear,
        15 => Step::Wait,
        _ => Step::Maintain,
    }
}

/// Takes `step` at `path`; whether it was refused is the bounds' business.
fn take(f: &Fixture, files: &Files, path: &str, step: &Step) {
    let slot = || files.slot(path).unwrap();
    let _ = match step {
        Step::Put(size) => files.put(path, bytes(*size)).map(drop),
        Step::Reserve(size) => files.key(path).reserve(*size as u64, HOUR).map(drop),
        Step::Commit => {
            slot().map_or(Ok(()), |slot| slot.put(bytes(slot.size() as usize)).and_then(|_| slot.commit()).map(drop))
        }
        Step::Cancel => slot().map_or(Ok(()), |slot| slot.cancel()),
        Step::Delete => files.delete(path),
        Step::Rename(to) => files.rename(path, PATHS[*to]).map(drop),
        Step::Clear => files.folder("1").clear(),
        Step::Wait => {
            f.clock.advance(HOUR / 2);
            Ok(())
        }
        Step::Maintain => maintain(&f.store).map(drop),
    };
}

/// The bytes the rows under `folder` hold, of files and of holds.
fn held(f: &Fixture, folder: &str) -> i64 {
    let sum = |table: &str| {
        let sql = format!("select coalesce(sum(size), 0) from _tinystore_blobs_{table} where path like ?1");
        let like = format!("{folder}%");
        f.blobs().file.read(|c| Ok(c.query_row(&sql, [&like], |row| row.get::<_, i64>(0)).unwrap())).unwrap()
    };
    sum("files") + sum("holds")
}

// contract: BLOB-26
#[test]
fn the_totals_are_what_the_rows_hold_whatever_came_before() {
    for seed in 1..=24_u64 {
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let f = fixture();
        let opening = f.store.files("docs").max_size(150).when_full(WhenFull::Refuse).max_folder_size(100);
        let files = opening.open().unwrap();
        for n in 0..60 {
            let (path, step) = (PATHS[next(&mut state, PATHS.len())], step(&mut state));
            take(&f, &files, path, &step);
            assert!(held(&f, "") <= 150, "seed {seed}, step {n}: the set past its ceiling after {step:?}");
            for folder in ["1/", "2/"] {
                assert!(held(&f, folder) <= 100, "seed {seed}, step {n}: {folder} past its bound after {step:?}");
            }
        }
        #[cfg(feature = "client")]
        assert_eq!(crate::blobs::miscounted(f.dir.path()).unwrap(), Vec::<String>::new(), "seed {seed}");
    }
}
