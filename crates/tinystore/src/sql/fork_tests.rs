//! Forks: what comes along, what stays apart, when one goes, and the jobs
//! copied with it.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use super::Database;
use crate::{ErrorKind, Options, Store, TestClock, sql};

const PAGES: &str = "create table pages (id integer primary key, title text not null, body text not null)";

struct Fixture {
    store: Store,
    clock: Arc<TestClock>,
    // Last: fields drop in order, and Windows removes no file the store still holds.
    dir: tempfile::TempDir,
}

fn options(clock: &Arc<TestClock>) -> Options {
    Options { clock: Some(clock.clone()), background: false, ..Options::default() }
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock::new(UNIX_EPOCH + Duration::from_secs(1_791_547_200)));
    let store = Store::open(dir.path(), options(&clock)).unwrap();
    Fixture { dir, store, clock }
}

impl Fixture {
    fn app(&self) -> Database {
        let db = self.store.database("app").migrations([("0001_pages.sql", PAGES)]).open().unwrap();
        db.exec("insert into pages (title, body) values ('one', 'first'), ('two', 'second')").unwrap();
        db
    }

    fn reopen(&mut self) {
        self.store.close().unwrap();
        self.store = Store::open(self.dir.path(), options(&self.clock)).unwrap();
    }

    /// What `local/` and the store's directory hold of `name`.
    fn left_of(&self, name: &str) -> Vec<String> {
        let listed = |folder: std::path::PathBuf| std::fs::read_dir(folder).into_iter().flatten().flatten();
        let all = listed(self.dir.path().join("local")).chain(listed(self.dir.path().to_owned()));
        let names = all.map(|entry| entry.file_name().to_string_lossy().into_owned());
        names.filter(|held| held.starts_with(name) || held.starts_with(".snapshot-")).collect()
    }
}

fn pages(db: &Database) -> i64 {
    db.scalar("select count(*) from pages").unwrap()
}

// contract: SQL-90
#[test]
fn a_fork_holds_the_database_as_it_stood_and_neither_sees_the_others_writes() {
    let f = fixture();
    let app = f.app();
    let trial = app.fork("app-trial").open().unwrap();
    trial.exec("delete from pages where id = 1").unwrap();
    app.exec("insert into pages (title, body) values ('three', 'third')").unwrap();
    assert_eq!((pages(&app), pages(&trial)), (3, 1));

    let again = f.store.database("app-trial").backup(false).migrations([("0001_pages.sql", PAGES)]).open().unwrap();
    assert_eq!(pages(&again), 1, "opened by its name, with the migrations it has applied");
    let of_a_fork = trial.fork("app-trial-2").open().unwrap();
    assert_eq!(pages(&of_a_fork), 1);
}

// contract: SQL-90
#[test]
fn what_lives_in_the_file_comes_along_and_a_drop_of_the_fork_touches_nothing_of_it() {
    let f = fixture();
    let app = f.app();
    let large = vec![7_u8; 200_000];
    app.files("covers").open().unwrap().put("1.png", &large).unwrap();
    app.bucket::<String>("drafts").open().unwrap().set("1", &"kept".to_owned()).unwrap();
    let sealed = app.bucket::<String>("sealed").encrypted().open().unwrap();
    sealed.set("1", &"secret".to_owned()).unwrap();
    let index = |db: &Database| {
        db.search_index::<serde_json::Value>("pages_search").table("pages").field("title", 1.0).open().unwrap()
    };
    index(&app).ready().unwrap();

    let trial = app.fork("trial").open().unwrap();
    let covers = trial.files("covers").open().unwrap();
    assert_eq!(covers.get("1.png").unwrap().unwrap().read_all().unwrap(), large);
    assert_eq!(trial.bucket::<String>("drafts").open().unwrap().get("1").unwrap().as_deref(), Some("kept"));
    assert_eq!(
        trial.bucket::<String>("sealed").encrypted().open().unwrap().get("1").unwrap().as_deref(),
        Some("secret")
    );
    assert_eq!(index(&trial).search("two").run().unwrap().hits.len(), 1);

    let of_the_fork = trial.fork("trial-2").open().unwrap().bucket::<String>("sealed").encrypted().open().unwrap();
    assert_eq!(of_the_fork.get("1").unwrap().as_deref(), Some("secret"), "a fork's fork opens what was sealed");

    covers.put("2.png", &large).unwrap();
    covers.delete("1.png").unwrap();
    assert_eq!(app.files("covers").open().unwrap().get("1.png").unwrap().unwrap().read_all().unwrap(), large);
    trial.drop().unwrap();
    assert!(!f.left_of("trial").iter().any(|name| !name.starts_with("trial-2")), "{:?}", f.left_of("trial"));
    assert_eq!(app.files("covers").open().unwrap().get("1.png").unwrap().unwrap().read_all().unwrap(), large);
    let closed = covers.get("2.png").unwrap_err();
    assert_eq!(closed.kind(), ErrorKind::Closed, "a handle of a dropped fork: {closed}");
}

// contract: SQL-90
#[test]
fn the_bytes_of_files_nobody_opened_since_the_store_did_come_along() {
    let mut f = fixture();
    let large = vec![3_u8; 200_000];
    f.app().files("covers").open().unwrap().put("1.png", &large).unwrap();
    f.reopen();
    let trial = f.store.database("app").open().unwrap().fork("trial").open().unwrap();
    assert_eq!(trial.files("covers").open().unwrap().get("1.png").unwrap().unwrap().read_all().unwrap(), large);
}

// contract: SQL-91
#[test]
fn a_name_the_store_holds_is_refused_and_one_a_fork_gave_back_is_free() {
    let f = fixture();
    let app = f.app();
    let refused = app.fork("app").open().unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Conflict, "{refused}");
    assert!(refused.to_string().contains("sql/app.db"), "{refused}");
    let trial = app.fork("trial").open().unwrap();
    assert_eq!(app.fork("trial").backup(true).open().unwrap_err().kind(), ErrorKind::Conflict);
    trial.drop().unwrap();
    // the handle of the dropped one is held still
    let again = app.fork("trial").open().unwrap();
    assert_eq!(pages(&again), 2);
    assert_eq!(trial.scalar::<i64>("select 1").unwrap_err().kind(), ErrorKind::Closed);
    let refused = app.drop().unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Invalid, "{refused}");
    assert_eq!(pages(&app), 2, "a database that is no fork stays");
}

#[test]
fn a_fork_from_inside_a_transaction_or_of_a_reader_of_several_is_refused() {
    let f = fixture();
    let app = f.app();
    let inside = app.tx(|_| app.fork("trial").open().map(|_| ())).unwrap_err();
    assert!(inside.to_string().contains("from inside a transaction"), "{inside}");
    assert_eq!(app.fork("No").open().unwrap_err().kind(), ErrorKind::Invalid);
    assert!(f.left_of("trial").is_empty());
}

// contract: SQL-91
#[test]
fn a_fork_past_its_ttl_goes_in_use_or_closed_and_its_name_opens_as_new() {
    let mut f = fixture();
    let app = f.app();
    let hour = Duration::from_secs(60 * 60);
    let used = app.fork("used").ttl(hour).open().unwrap();
    app.fork("kept").open().unwrap();
    app.fork("closed").ttl(2 * hour).open().unwrap();
    let databases = super::super::engine::Databases::of(&f.store).unwrap();
    databases.end_forks(&f.store);
    assert_eq!(pages(&used), 2, "its time has not come");
    f.clock.advance(hour);
    databases.end_forks(&f.store);
    assert_eq!(used.scalar::<i64>("select 1").unwrap_err().kind(), ErrorKind::Closed);
    assert!(f.left_of("used").is_empty(), "{:?}", f.left_of("used"));

    drop(databases);
    f.clock.advance(hour);
    f.reopen();
    f.store.database("app").open().unwrap();
    assert!(f.left_of("closed").is_empty(), "gone as the first database opens: {:?}", f.left_of("closed"));
    let kept = f.store.database("kept").backup(false).open().unwrap();
    assert_eq!(pages(&kept), 2, "one without a time stays until it is dropped");
}

// contract: SQL-91
#[test]
fn what_a_fork_cut_short_left_is_removed_and_opens_as_no_database() {
    let mut f = fixture();
    let app = f.app();
    let local = f.dir.path().join("local");
    std::fs::create_dir_all(local.join("trial.blobs").join("objects")).unwrap();
    std::fs::write(local.join("trial.fork"), b"").unwrap();
    std::fs::write(local.join("trial.blobs").join("objects").join("left"), b"half").unwrap();
    assert_eq!(pages(&app.fork("trial").open().unwrap()), 2, "a name a fork began with is free");

    std::fs::write(local.join("half.fork"), b"").unwrap();
    std::fs::create_dir_all(local.join("half.blobs")).unwrap();
    f.reopen();
    f.store.database("app").open().unwrap();
    assert!(f.left_of("half").is_empty(), "{:?}", f.left_of("half"));
    assert!(!f.left_of("trial").is_empty());
}

// contract: SQL-92
#[test]
fn a_forks_worker_takes_no_job_unless_the_fork_runs_them() {
    let f = fixture();
    let app = f.app();
    let mail = app.queue::<String>("mail").open().unwrap();
    mail.add(&"copied".to_owned()).unwrap();
    let ran = AtomicUsize::new(0);
    let run = |db: &Database| {
        let queue = db.queue::<String>("mail").open().unwrap();
        queue.add(&"added".to_owned()).unwrap();
        queue
            .run_due(|_: String, _| {
                ran.fetch_add(1, Ordering::SeqCst);
                Ok::<_, crate::Error>(())
            })
            .unwrap()
    };
    let trial = app.fork("trial").open().unwrap();
    assert_eq!(run(&trial), 0);
    assert_eq!(ran.load(Ordering::SeqCst), 0);
    assert_eq!(trial.queue::<String>("mail").open().unwrap().counts().unwrap().waiting, 2, "they wait as they lay");

    assert_eq!(run(&app.fork("running").run_jobs(true).open().unwrap()), 2);
    assert_eq!(run(&app), 2, "the database's own run where they were added");
}

// contract: SQL-93
#[cfg(feature = "backup")]
#[test]
fn a_backup_takes_no_fork_unless_it_was_asked_to() {
    let f = fixture();
    let app = f.app();
    app.fork("trial").open().unwrap();
    app.fork("shared").ttl(Duration::from_secs(60)).backup(true).open().unwrap();
    let zip = f.dir.path().join("b.zip");
    f.store.backup().write(&zip).unwrap();
    let restored = tempfile::tempdir().unwrap();
    crate::backup::restore(&zip, restored.path().join("data")).unwrap();
    let store = Store::open(restored.path().join("data"), options(&f.clock)).unwrap();
    let held = |name: &str, folder: &str| store.dir().join(folder).join(format!("{name}.db")).exists();
    assert!(!held("trial", "local") && !held("trial", "sql"));
    {
        let shared = store.database("shared").open().unwrap();
        assert_eq!(pages(&shared), 2);
        let queue = shared.queue::<String>("mail").open().unwrap();
        queue.add(&"x".to_owned()).unwrap();
        assert_eq!(queue.run_due(|_: String, _| Ok::<_, crate::Error>(())).unwrap(), 0, "it is a fork there too");
    }
    store.close().unwrap();
    drop(store);
    f.clock.advance(Duration::from_secs(61));
    let store = Store::open(restored.path().join("data"), options(&f.clock)).unwrap();
    let missing = store.database("shared").open().unwrap().scalar::<i64>("select count(*) from pages").unwrap_err();
    assert!(missing.to_string().contains("no such table"), "past its time there too: {missing}");
}

// contract: SQL-90
#[test]
fn a_fork_with_no_room_for_it_is_refused_before_a_byte_and_writes_go_on_while_one_is_made() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Options { keep_free: u64::MAX / 2, ..Options::default() }).unwrap();
    let app = store.database("app").migrations([("0001_pages.sql", PAGES)]).open().unwrap();
    let refused = app.fork("trial").open().unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Limit, "{refused}");
    assert!(!dir.path().join("local").exists());
    store.close().unwrap();

    let store = Store::open(dir.path(), Options { keep_free: 0, ..Options::default() }).unwrap();
    let app = store.database("app").open().unwrap();
    let trial = std::thread::scope(|scope| {
        let writing = scope.spawn(|| {
            for at in 0..200 {
                app.exec(sql!("insert into pages (title, body) values ('t', ?)", at)).unwrap();
            }
        });
        let trial = app.fork("trial").open().unwrap();
        writing.join().unwrap();
        trial
    });
    let bodies: Vec<String> = trial.all("select body from pages order by id").unwrap();
    let in_order = (0..bodies.len()).map(|at| at.to_string()).collect::<Vec<_>>();
    assert_eq!(bodies, in_order, "one moment of it: every write up to one, and none after");
    store.close().unwrap();
}
