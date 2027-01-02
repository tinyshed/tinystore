//! Migrations an older program goes on beside, and the copies kept for the
//! ones it cannot.

use std::time::Duration;

use super::WayBack;
use crate::sql::{Database, History};
use crate::{ErrorKind, Options, Result, Store, sql};

type Files = &'static [(&'static str, &'static str)];

const FIRST: (&str, &str) = (
    "0001_tasks.sql",
    "create table tasks (id integer primary key, title text not null, version integer not null default 1);
    create table tasks_history (id integer, title text, version integer, changed_at integer not null,
        primary key (id, version))",
);
const DROPS: (&str, &str) = ("0002_drop.sql", "alter table tasks rename column title to name");
const ADDS: (&str, &str) = (
    "0002_week.sql",
    "-- additive\nalter table tasks add column week integer; alter table tasks_history add column week integer",
);
const ADDS_MORE: (&str, &str) =
    ("0003_tags.sql", "-- additive\r\ncreate table tags (name text primary key); insert into tags values ('a')");

struct Fixture {
    store: Store,
    // Last: fields drop in order, and Windows removes no file the store still holds.
    dir: tempfile::TempDir,
}

fn options() -> Options {
    Options { background: false, ..Options::default() }
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    Fixture { store: Store::open(dir.path(), options()).unwrap(), dir }
}

impl Fixture {
    fn opened(&self, files: Files, copies: u32) -> Result<Database> {
        let files = files.iter().map(|(name, sql)| ((*name).to_owned(), (*sql).to_owned())).collect::<Vec<_>>();
        self.store.database("app").migrations(files).migration_copies(copies).open()
    }

    fn reopen(&mut self) {
        self.store.close().unwrap();
        self.store = Store::open(self.dir.path(), options()).unwrap();
    }

    fn copies(&self) -> Vec<String> {
        let held = std::fs::read_dir(self.dir.path().join("sql")).unwrap().flatten();
        let names = held.map(|entry| entry.file_name().to_string_lossy().into_owned());
        let mut copies: Vec<String> = names.filter(|name| name.contains(".before-")).collect();
        copies.sort();
        copies
    }
}

fn titles(db: &Database) -> Vec<String> {
    db.all("select title from tasks order by id").unwrap()
}

// contract: SQL-94
#[test]
fn an_open_keeps_the_newest_copies_from_before_its_migrations_and_the_newest_takes_the_database_back() {
    const MORE: (&str, &str) = ("0003_more.sql", "create table more (id integer primary key)");
    let mut f = fixture();
    #[cfg(feature = "blobs")]
    let large = vec![9_u8; 200_000];
    let app = f.opened(&[FIRST], 2).unwrap();
    assert!(f.copies().is_empty(), "a database just made has nothing to go back to");
    app.exec("insert into tasks (title) values ('before')").unwrap();
    #[cfg(feature = "blobs")]
    app.files("covers").open().unwrap().put("1.png", &large).unwrap();
    f.reopen();

    let app = f.opened(&[FIRST, DROPS], 1).unwrap();
    app.exec("insert into tasks (name) values ('since')").unwrap();
    app.exec("update tasks set name = 'changed' where id = 1").unwrap();
    #[cfg(feature = "blobs")]
    app.files("covers").open().unwrap().delete("1.png").unwrap();
    // applied beside the handles open
    f.opened(&[FIRST, DROPS, MORE], 1).unwrap();
    assert!(f.copies().iter().all(|name| name.starts_with("app.before-0003")), "the newest one: {:?}", f.copies());
    f.opened(&[FIRST, DROPS, MORE, ("0004_last.sql", "drop table more")], 2).unwrap();
    assert!(f.copies().contains(&"app.before-0003".to_owned()) && f.copies().contains(&"app.before-0004".to_owned()));
    f.reopen();

    let back = WayBack::of(&f.store, "app", true).unwrap();
    assert_eq!((back.undone.as_slice(), back.older), (&["0004_last.sql".to_owned()][..], 1));
    assert!(back.made.elapsed().unwrap() < Duration::from_secs(600));
    back.take().unwrap();
    let back = WayBack::of(&f.store, "app", true).unwrap();
    assert_eq!(back.undone, ["0003_more.sql"]);
    let rows: Vec<_> = back.tables.iter().map(|rows| (rows.table.as_str(), rows.now, rows.then)).collect();
    assert_eq!(rows, [("more", Some(0), None), ("tasks", Some(2), Some(2)), ("tasks_history", Some(0), Some(0))]);
    back.take().unwrap();
    assert_eq!(WayBack::of(&f.store, "app", true).unwrap_err().kind(), ErrorKind::NotFound);
    assert!(f.copies().is_empty(), "{:?}", f.copies());
    f.reopen();
    f.opened(&[FIRST, DROPS], 0).unwrap();
}

// contract: SQL-94
#[test]
#[cfg(feature = "blobs")]
fn the_files_a_database_deleted_since_come_back_with_it() {
    let mut f = fixture();
    let large = vec![9_u8; 200_000];
    f.opened(&[FIRST], 1).unwrap().files("covers").open().unwrap().put("1.png", &large).unwrap();
    f.reopen();
    let app = f.opened(&[FIRST, DROPS], 1).unwrap();
    let covers = app.files("covers").open().unwrap();
    covers.delete("1.png").unwrap();
    covers.put("2.png", [8_u8; 200_000]).unwrap();
    f.reopen();
    WayBack::of(&f.store, "app", true).unwrap().take().unwrap();
    f.reopen();
    let covers = f.opened(&[FIRST], 1).unwrap().files("covers").open().unwrap();
    assert_eq!(covers.get("1.png").unwrap().unwrap().read_all().unwrap(), large);
    assert!(covers.get("2.png").unwrap().is_none());
    covers.put("3.png", &large).unwrap();
    assert_eq!(covers.get("3.png").unwrap().unwrap().read_all().unwrap(), large);
}

// contract: SQL-94
#[test]
fn an_open_with_no_room_for_its_copy_applies_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Options { keep_free: u64::MAX / 2, ..options() }).unwrap();
    store.database("app").migrations([FIRST]).open().unwrap();
    let refused = store.database("app").migrations([FIRST, DROPS]).migration_copies(1).open().unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Limit, "{refused}");
    assert!(refused.to_string().contains("copying the database before migration 0002"), "{refused}");
    let app = store.database("app").migrations([FIRST]).open().unwrap();
    assert!(titles(&app).is_empty());
    store.close().unwrap();
}

// contract: SQL-96
#[test]
fn a_program_that_lacks_additive_migrations_alone_opens_the_file_and_works_on() {
    let mut f = fixture();
    f.opened(&[FIRST, ADDS, ADDS_MORE], 0).unwrap().exec("insert into tasks (title, week) values ('new', 7)").unwrap();
    f.reopen();
    let app = f.opened(&[FIRST], 2).unwrap();
    assert!(f.copies().is_empty(), "nothing is applied, and nothing copied");
    app.exec("insert into tasks (title) values ('old')").unwrap();
    assert_eq!(titles(&app), ["new", "old"]);

    #[derive(serde::Serialize, serde::Deserialize)]
    struct Task {
        id: i64,
        title: String,
        version: i64,
    }
    let tasks = app.table::<Task>("tasks").version("version").keep_history(History::table("tasks_history"));
    tasks.filter(sql::eq("id", &1)).update([("title", sql::value(&"edited"))]).unwrap();
    let kept: (String, i64) = app.one("select title, week from tasks_history where id = 1").unwrap().unwrap();
    assert_eq!(kept, ("new".to_owned(), 7), "a column the program does not know is kept all the same");

    f.opened(&[FIRST, ADDS], 0).unwrap();
    f.opened(&[FIRST, ADDS, ADDS_MORE], 0).unwrap();
}

// contract: SQL-96
#[test]
fn one_migration_lacked_that_is_not_additive_or_whose_mark_nobody_checked_refuses_the_file() {
    let mut f = fixture();
    f.opened(&[FIRST, ADDS, ("0003_drop.sql", "drop table tasks_history")], 0).unwrap();
    f.reopen();
    let refused = f.opened(&[FIRST], 0).unwrap_err().to_string();
    assert!(refused.contains("applied 0003_drop.sql, which this program does not have"), "{refused}");

    let f = fixture();
    let app = f.opened(&[FIRST, ADDS], 0).unwrap();
    // as a release before the mark left it: the text says so, and no note beside it
    app.exec("delete from _tinystore_migrations where history = 'migrations: additive'").unwrap();
    let refused = f.opened(&[FIRST], 0).unwrap_err().to_string();
    assert!(refused.contains("applied 0002_week.sql"), "{refused}");
}

// contract: SQL-96
#[test]
fn an_edited_mark_is_an_edited_migration_and_another_second_migration_is_refused() {
    let f = fixture();
    f.opened(&[FIRST, ADDS], 0).unwrap();
    let unmarked = [FIRST, ("0002_week.sql", ADDS.1.trim_start_matches("-- additive\n"))];
    let refused = f.store.database("app").migrations(unmarked).open().unwrap_err().to_string();
    assert!(refused.contains("0002_week.sql changed after it was applied"), "{refused}");
    let other = f.opened(&[FIRST, DROPS], 0).unwrap_err().to_string();
    assert!(other.contains("the file applied 0002_week.sql as step 2"), "{other}");
}

// contract: SQL-96
#[cfg(feature = "console")]
#[test]
fn a_file_that_a_newer_program_migrated_opens_with_one_warning() {
    let mut f = fixture();
    f.opened(&[FIRST, ADDS], 0).unwrap();
    f.reopen();
    // said once before it is listened for: tracing keeps whether anybody hears a
    // line as its first use finds it, and another test's may be that first use
    f.opened(&[FIRST], 0).unwrap();
    f.reopen();
    let ((), said) = crate::sql::heard::hearing(|_| {
        f.opened(&[FIRST], 0).unwrap();
        f.opened(&[FIRST], 0).unwrap();
    });
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("the file applied 0002_week.sql, which this program does not have"), "{said:?}");
}

/// What a fork and a copy from before a migration cost a database of each
/// size, and how long a write beside the fork waits at most:
///
/// ```text
/// cargo test --release -p tinystore --lib what_a_fork_and_a_kept_copy -- --ignored --nocapture
/// ```
#[test]
#[ignore = "a timing, run by hand"]
fn what_a_fork_and_a_kept_copy_of_a_database_cost() {
    const MIB: u64 = 1 << 20;
    for size in [100, 1024] {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), options()).unwrap();
        let rows = "create table events (id integer primary key, day text, body blob)";
        let app = store.database("app").migrations([("0001_events.sql", rows)]).open().unwrap();
        // 64 MiB a commit
        for part in 0..size / 64 + i64::from(size % 64 > 0) {
            let fill = "with recursive n(i) as (select 1 union all select i + 1 from n where i < ?)
                insert into events (day, body) select 'day ' || i, randomblob(1000) from n";
            app.exec(sql!(fill, 60_000 * (size - part * 64).min(64) / 64)).unwrap();
        }
        let weighs = || std::fs::metadata(dir.path().join("sql").join("app.db")).unwrap().len() / MIB;
        let over = std::sync::atomic::AtomicBool::new(false);
        let (forked, slowest) = std::thread::scope(|scope| {
            let (over, app) = (&over, &app);
            let writing = scope.spawn(move || {
                let mut slowest = Duration::ZERO;
                while !over.load(std::sync::atomic::Ordering::SeqCst) {
                    let began = std::time::Instant::now();
                    app.exec("insert into events (day) values ('beside')").unwrap();
                    slowest = slowest.max(began.elapsed());
                }
                slowest
            });
            let began = std::time::Instant::now();
            let trial = app.fork("trial").open().unwrap();
            let forked = began.elapsed();
            over.store(true, std::sync::atomic::Ordering::SeqCst);
            trial.drop().unwrap();
            (forked, writing.join().unwrap())
        });
        let applied = |copies: u32, files: Vec<(String, String)>| {
            let began = std::time::Instant::now();
            store.database("app").migrations(files).migration_copies(copies).open().unwrap();
            began.elapsed()
        };
        let mut files = vec![("0001_events.sql".to_owned(), rows.to_owned())];
        files.push(("0002_a.sql".to_owned(), "create table a (id integer)".to_owned()));
        let plain = applied(0, files.clone());
        files.push(("0003_b.sql".to_owned(), "create table b (id integer)".to_owned()));
        let kept = applied(1, files);
        println!(
            "{} MiB: a fork {forked:.2?}, a write beside it {slowest:.2?} at most; an open that applies a \
             migration {plain:.2?}, and {kept:.2?} keeping a copy",
            weighs()
        );
        store.close().unwrap();
    }
}
