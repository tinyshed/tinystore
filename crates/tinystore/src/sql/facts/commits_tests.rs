use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use super::*;
use crate::sql::{self, Database, History};
use crate::{Options, Store};

const SCHEMA: &str = "
create table authors (id integer primary key, name text);
create table posts (id integer primary key, author_id integer references authors (id) on delete cascade, title text);
create table tally (posts integer);
create table pairs (a integer, b integer, primary key (a, b)) without rowid;
create table tasks (id integer primary key, title text, version integer not null default 1);
create table tasks_history (
    id integer, title text, version integer, changed_at integer, primary key (id, version)
);
create trigger counted after insert on posts begin insert into tally values (new.id); end;
create view named as select name from authors;
create trigger renamed instead of insert on named begin insert into authors (name) values (new.name); end;
insert into authors values (1, 'Ursula'), (2, 'Iain');
";

struct Fixture {
    db: Database,
    store: Store,
    told: Arc<Mutex<Vec<Tables>>>,
    dir: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Options { background: false, ..Options::default() }).unwrap();
    let db = store.database("app").migrations([("0001_all.sql", SCHEMA)]).open().unwrap();
    Fixture { db, store, told: Arc::default(), dir }
}

impl Fixture {
    fn listen(&self) -> Listening {
        let told = Arc::clone(&self.told);
        self.db.base().commits.listen(self.db.file(), move |wrote| told.lock().unwrap().push(wrote.clone()))
    }

    /// What was told since the last look.
    fn told(&self) -> Vec<Tables> {
        std::mem::take(&mut *self.told.lock().unwrap())
    }
}

fn tables<const N: usize>(names: [&str; N]) -> Tables {
    Tables::Named(names.into_iter().map(str::to_owned).collect::<BTreeSet<_>>())
}

// contract: SQL-32
#[test]
fn a_commit_tells_the_tables_any_statement_wrote_its_triggers_and_cascades_among_them() {
    let f = fixture();
    let _listening = f.listen();
    let writes = [
        ("insert into posts values (1, 1, 'Lathe')", tables(["posts", "tally"])),
        ("replace into posts values (1, 2, 'Lathe')", tables(["posts", "tally"])),
        ("insert into named values ('Octavia')", tables(["authors", "named"])),
        ("delete from authors where id = 2", tables(["authors", "posts"])),
        ("delete from tally", tables(["tally"])),
        ("insert into pairs values (1, 2)", tables(["pairs"])),
        ("update pairs set b = 3 where a = 1", tables(["pairs"])),
        (
            "insert into tasks (id, title) values (1, 'a') on conflict (id) do update set title = excluded.title",
            tables(["tasks"]),
        ),
        ("create table later (id integer)", Tables::Every),
    ];
    for (text, wrote) in writes {
        for run in ["compiled", "kept"] {
            if matches!(wrote, Tables::Every) && run == "kept" {
                continue;
            }
            let _ = f.db.exec(text);
            let told = f.told();
            // a write that failed alone left its commit empty, and is told as what it may have written
            assert_eq!(told, std::slice::from_ref(&wrote), "{text}, {run}");
        }
    }
}

// contract: SQL-32
#[test]
fn a_batch_and_a_transaction_are_told_once_and_a_rollback_never() {
    let f = fixture();
    let _listening = f.listen();
    f.db.batch(["insert into tally values (7)", "update authors set name = 'U' where id = 1"]).unwrap();
    assert_eq!(f.told(), [tables(["authors", "tally"])]);

    f.db.tx(|tx| -> crate::Result<()> {
        tx.exec("insert into tally values (8)")?;
        let _: i64 = tx.scalar("insert into authors (name) values ('x') returning id")?;
        let _: i64 = tx.scalar("select count(*) from posts")?;
        Ok(())
    })
    .unwrap();
    assert_eq!(f.told(), [tables(["authors", "tally"])]);

    let rolled_back = f.db.tx(|tx| -> crate::Result<()> {
        tx.exec("insert into tally values (9)")?;
        Err(crate::Error::invalid("changed my mind"))
    });
    assert!(rolled_back.is_err());
    assert_eq!(f.told(), []);
}

#[derive(Serialize, Deserialize)]
struct Task {
    id: i64,
    title: String,
}

// contract: SQL-32
#[test]
fn a_mirror_and_a_history_of_a_table_are_told() {
    let f = fixture();
    let tasks = f.db.table::<Task>("tasks").version("version").keep_history(History::table("tasks_history"));
    let mirror = f.db.mirror::<Task>("tasks").key(["id"]).open().unwrap();
    let _listening = f.listen();
    mirror.upsert(&[Task { id: 1, title: "a".to_owned() }]).unwrap();
    assert_eq!(f.told(), [tables(["tasks"])]);
    tasks.filter(sql::eq("id", &1)).update([("title", sql::value("b"))]).unwrap();
    assert_eq!(f.told(), [tables(["tasks", "tasks_history"])]);
    mirror.upsert(&[Task { id: 1, title: "b".to_owned() }]).unwrap();
    assert_eq!(f.told(), [tables([])], "a list that changes nothing writes nothing");
}

#[cfg(feature = "kv")]
#[test]
fn an_engines_own_tables_are_none_of_the_programs() {
    let f = fixture();
    let marks = f.db.bucket::<i64>("marks").open().unwrap();
    let _listening = f.listen();
    marks.set("a", &1).unwrap();
    assert_eq!(f.told(), [tables([])]);
}

// contract: SQL-32
#[test]
fn what_is_not_known_is_every_table() {
    let f = fixture();
    f.db.exec("insert into tally values (1)").unwrap();
    let listening = Mutex::new(None);
    f.db.tx(|tx| -> crate::Result<()> {
        tx.exec("insert into tally values (1)")?;
        *listening.lock().unwrap() = Some(f.listen());
        Ok(())
    })
    .unwrap();
    assert_eq!(f.told(), [Tables::Every], "a transaction begun before anybody listened");

    f.store
        .database("app")
        .migrations([("0001_all.sql", SCHEMA), ("0002_more.sql", "create table more (id)")])
        .open()
        .unwrap();
    assert!(f.told().contains(&Tables::Every), "a migration");

    f.db.base().commits.known().forget();
    f.db.exec("insert into tally values (1)").unwrap();
    assert_eq!(f.told(), [tables(["tally"])], "facts forgotten are learned again");
}

// contract: SQL-32
#[test]
fn a_commit_of_another_process_is_every_table_at_the_next_look() {
    let f = fixture();
    let commits = &f.db.base().commits;
    let _listening = f.listen();
    commits.look_beside(f.db.file()).unwrap();
    assert_eq!(f.told(), [Tables::Every], "the first look knows of nothing before it");
    f.db.exec("insert into tally values (1)").unwrap();
    assert_eq!(f.told(), [tables(["tally"])]);
    commits.look_beside(f.db.file()).unwrap();
    assert_eq!(f.told(), [], "the store's own commits are told already");

    let beside = rusqlite::Connection::open(f.dir.path().join("sql/app.db")).unwrap();
    beside.execute("insert into tally values (2)", []).unwrap();
    commits.look_beside(f.db.file()).unwrap();
    assert_eq!(f.told(), [Tables::Every]);
}

// contract: SQL-32
#[cfg(feature = "replication")]
#[test]
fn a_commit_of_its_home_applied_to_a_copy_is_every_table_of_that_copy_alone() {
    let f = fixture();
    let _listening = f.listen();
    f.store.applied("sql/other.db");
    assert_eq!(f.told(), []);
    f.store.applied("sql/app.db");
    assert_eq!(f.told(), [Tables::Every]);
}

#[test]
fn nobody_is_told_once_it_listens_no_more() {
    let f = fixture();
    drop(f.listen());
    f.db.exec("insert into tally values (1)").unwrap();
    assert_eq!(f.told(), []);
    assert!(!f.db.base().commits.listened());
}

/// What a write costs with nobody listening, somebody once, and somebody now:
/// `cargo test --release -- --ignored --nocapture a_writes_cost`.
#[test]
#[ignore = "a timing, run by hand"]
fn a_writes_cost_with_and_without_a_listener() {
    let f = fixture();
    let run = |what: &str| {
        let started = std::time::Instant::now();
        f.db.tx(|tx| -> crate::Result<()> {
            for _ in 0..200_000 {
                tx.exec("update tally set posts = 1 where rowid = 1")?;
            }
            Ok(())
        })
        .unwrap();
        println!("{what}: {:?} a statement", started.elapsed() / 200_000);
    };
    (0..2).for_each(|_| run("nobody listened yet"));
    let listening = f.listen();
    (0..2).for_each(|_| run("somebody listens"));
    drop(listening);
    (0..2).for_each(|_| run("nobody listens now"));
}
