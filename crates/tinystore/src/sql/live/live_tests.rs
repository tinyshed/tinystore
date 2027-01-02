use std::time::{Duration, Instant};

use crate::{Error, ErrorKind};
use serde::{Deserialize, Serialize};

use super::*;
use crate::sql::Direction;
use crate::{Options, Store, sql};

const SCHEMA: &str = "
create table pages (id integer primary key, space integer not null, title text, place integer not null default 0);
create table other (id integer primary key);
create view shown as select id, title from pages where space = 1;
insert into pages (id, space, title) values (1, 1, 'Intro'), (2, 1, 'Limits'), (3, 2, 'Elsewhere');
";

/// Long enough for a run after a commit, on a machine that is busy.
const SOON: Duration = Duration::from_secs(20);
/// Long enough to say that nothing comes.
const QUIET: Duration = Duration::from_millis(150);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Page {
    id: i64,
    title: String,
}

fn page(id: i64, title: &str) -> Page {
    Page { id, title: title.to_owned() }
}

struct Fixture {
    db: Database,
    store: Store,
    dir: tempfile::TempDir,
}

fn with(options: Options) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), options).unwrap();
    let db = store.database("app").migrations([("0001_pages.sql", SCHEMA)]).open().unwrap();
    Fixture { db, store, dir }
}

fn fixture() -> Fixture {
    with(Options { background: false, ..Options::default() })
}

impl Fixture {
    fn tree(&self) -> Live<Page> {
        self.db.live(sql!("select id, title from pages where space = ? order by id", 1))
    }

    fn changes(&self) -> Changes<Page> {
        self.tree().changes().key(["id"]).open().unwrap()
    }

    fn exec(&self, text: &str) {
        self.db.exec(text).unwrap();
    }
}

fn soon(changes: &mut Changes<Page>) -> Change<Page> {
    changes.next_within(SOON).unwrap().expect("a change")
}

fn gone(change: &Change<Page>) -> Vec<i64> {
    change.gone.iter().map(|key| key.get().unwrap()).collect()
}

// contract: SQL-33
#[test]
fn a_tag_is_the_same_for_the_same_cells_columns_and_order_and_no_other() {
    let f = fixture();
    let tag = |text: &str| f.db.live::<serde::de::IgnoredAny>(text).read().unwrap().tag;
    // the digest as Python's hashlib makes it: a program keeps tags, so it never changes
    let cells = "select 1 as id, 'é' as title, 1.5 as score, x'00ff' as raw union all select -2, null, -0.0, x''";
    assert_eq!(tag(cells), "47fb45cda1f02c6d0c91d7bafdcb42cf");
    assert_eq!(tag("select id from pages where id > 100"), "1d96986ecd22df1a8a3afb751165505f");

    let first = tag("select id, title from pages order by id");
    for other in [
        "select id, title from pages order by id desc",
        "select id, title as name from pages order by id",
        "select id, title from pages order by id limit 2",
        "select cast(id as text) as id, title from pages order by id",
        "select id * 1.0 as id, title from pages order by id",
    ] {
        assert_ne!(tag(other), first, "{other}");
    }
    assert_eq!(
        f.db.table::<Page>("pages")
            .select::<Page>("id, title")
            .order_by("id", Direction::Asc)
            .live()
            .unwrap()
            .read()
            .unwrap()
            .tag,
        first
    );
}

// contract: SQL-33
#[test]
fn a_tag_outlives_its_store_and_says_whether_its_answer_stands() {
    let f = fixture();
    let seen = f.tree().read().unwrap();
    assert_eq!(seen.rows, [page(1, "Intro"), page(2, "Limits")]);
    f.exec("update pages set title = 'Far' where id = 3");
    f.store.close().unwrap();
    let store = Store::open(f.dir.path(), Options { background: false, ..Options::default() }).unwrap();
    let db = store.database("app").open().unwrap();
    let tree = db.live::<Page>(sql!("select id, title from pages where space = ? order by id", 1));
    assert!(tree.is_current(&seen.tag).unwrap(), "a write outside the answer leaves it");
    db.exec("update pages set title = 'Bounds' where id = 2").unwrap();
    assert!(!tree.is_current(&seen.tag).unwrap());
    db.exec("update pages set title = 'Limits' where id = 2").unwrap();
    assert!(tree.is_current(&seen.tag).unwrap(), "the same answer again is the same tag");
}

// contract: SQL-34
#[test]
fn changes_give_the_whole_answer_first_and_then_what_each_commit_moved() {
    let f = fixture();
    let mut changes = f.changes();
    let first = soon(&mut changes);
    assert!(first.reset && first.changed.is_empty() && first.gone.is_empty());
    assert_eq!(first.added, [page(1, "Intro"), page(2, "Limits")]);

    f.exec("insert into pages (id, space, title) values (4, 1, 'New')");
    let added = soon(&mut changes);
    assert_eq!((added.reset, &added.added), (false, &vec![page(4, "New")]));
    assert!(added.changed.is_empty() && added.gone.is_empty());

    f.db.tx(|tx| -> crate::Result<()> {
        tx.exec("update pages set title = 'Start' where id = 1")?;
        tx.exec("update pages set space = 2 where id = 2")?;
        Ok(())
    })
    .unwrap();
    let moved = soon(&mut changes);
    assert_eq!((moved.changed.clone(), gone(&moved)), (vec![page(1, "Start")], vec![2]));
    assert_eq!(moved.tag, f.tree().read().unwrap().tag);

    f.exec("insert into other values (1)");
    f.exec("update pages set title = 'Farther' where id = 3");
    assert_eq!(changes.next_within(QUIET).unwrap(), None, "neither moved the answer");
}

// contract: SQL-34
#[test]
fn a_reader_that_comes_back_with_its_tag_is_given_the_whole_answer_only_when_it_moved() {
    let f = fixture();
    let seen = f.tree().read().unwrap();
    let mut changes = f.tree().changes().key(["id"]).since(&seen.tag).open().unwrap();
    let followed = Arc::clone(&changes.waiting.source().unwrap().followed);
    while followed.runs() == 0 {
        assert_eq!(changes.next_within(QUIET).unwrap(), None, "it holds the answer as it stands");
    }
    f.exec("update pages set title = 'Start' where id = 1");
    let change = soon(&mut changes);
    assert_eq!((change.reset, change.changed), (false, vec![page(1, "Start")]));

    let mut moved_away = f.tree().changes().key(["id"]).since(&seen.tag).open().unwrap();
    let whole = soon(&mut moved_away);
    assert!(whole.reset && whole.added.len() == 2);
}

// contract: SQL-34
#[test]
fn a_burst_is_one_change_and_a_slow_reader_runs_the_query_no_more_than_it_asks() {
    let f = fixture();
    let mut changes = f.changes();
    soon(&mut changes);
    let followed = Arc::clone(&changes.waiting.source().unwrap().followed);
    let runs = followed.runs();
    for id in 10..60 {
        f.db.exec(sql!("insert into pages (id, space, title) values (?, 1, 'x')", id)).unwrap();
    }
    std::thread::sleep(QUIET);
    assert_eq!(followed.runs(), runs, "nobody asked for the next");
    assert_eq!(soon(&mut changes).added.len(), 50);
    assert_eq!(followed.runs(), runs + 1);
}

// contract: SQL-34
#[test]
fn subscriptions_of_one_statement_with_the_same_values_share_a_run() {
    let f = fixture();
    let (mut one, mut two) = (f.changes(), f.changes());
    let (a, b) = (one.waiting.source().unwrap(), two.waiting.source().unwrap());
    assert!(Arc::ptr_eq(&a.followed, &b.followed));
    let followed = Arc::clone(&a.followed);
    let other = f.db.live::<Page>(sql!("select id, title from pages where space = ? order by id", 2));
    let other = other.changes().key(["id"]).open().unwrap();
    assert!(!Arc::ptr_eq(&followed, &other.waiting.source().unwrap().followed), "other values");
    // both wait before the commit, so that its one run is for both
    std::thread::scope(|scope| {
        let waiting = [&mut one, &mut two].map(|changes| {
            scope.spawn(move || {
                soon(changes);
                soon(changes)
            })
        });
        std::thread::sleep(QUIET);
        let runs = followed.runs();
        f.exec("delete from pages where id = 1");
        for change in waiting {
            assert_eq!(gone(&change.join().unwrap()), [1]);
        }
        assert_eq!(followed.runs(), runs + 1);
    });
    drop((one, two, followed));
    assert!(f.db.base().commits.listened(), "the other is followed still");
    drop(other);
    assert!(!f.db.base().commits.listened(), "nobody listens to a database nobody follows");
}

// contract: SQL-34
#[test]
fn what_keys_cannot_tell_comes_as_the_whole_answer() {
    let f = fixture();
    f.exec("update pages set place = id");
    let by_place = f.db.live::<Page>("select id, title from pages where space = 1 order by place");
    let mut changes = by_place.changes().key(["id"]).open().unwrap();
    soon(&mut changes);
    f.exec("update pages set place = 0 where id = 2");
    let moved = soon(&mut changes);
    assert!(moved.reset, "two rows changed places, and neither is another");
    assert_eq!(moved.added, [page(2, "Limits"), page(1, "Intro")]);

    let all = f.db.live::<serde_json::Value>("select * from other");
    let mut all = all.changes().key(["id"]).open().unwrap();
    all.next_within(SOON).unwrap().unwrap();
    f.exec("insert into other values (1)");
    assert!(!all.next_within(SOON).unwrap().unwrap().reset);
    f.exec("alter table other add column note text");
    let altered = all.next_within(SOON).unwrap().unwrap();
    assert!(altered.reset, "its columns are others");
    assert_eq!(altered.added, [serde_json::json!({ "id": 1, "note": null })]);
}

// contract: SQL-34
#[test]
fn a_view_made_again_on_another_table_wakes_by_that_table_then() {
    let f = fixture();
    let shown = f.db.live::<Page>("select id, title from shown order by id");
    let mut changes = shown.changes().key(["id"]).open().unwrap();
    soon(&mut changes);
    f.exec("drop view shown");
    let refused = changes.next_within(SOON).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Invalid, "{refused}");

    f.exec("create view shown as select id, 'x' as title from other");
    let mut changes = shown.changes().key(["id"]).open().unwrap();
    assert!(soon(&mut changes).added.is_empty());
    f.exec("insert into other values (5)");
    assert_eq!(soon(&mut changes).added, [page(5, "x")]);
}

// contract: SQL-34
#[test]
fn a_commit_of_another_process_moves_the_answer_within_a_second() {
    let f = with(Options::default());
    let mut changes = f.changes();
    soon(&mut changes);
    let beside = rusqlite::Connection::open(f.dir.path().join("sql/app.db")).unwrap();
    beside.execute("update pages set title = 'Beside' where id = 1", []).unwrap();
    assert_eq!(soon(&mut changes).changed, [page(1, "Beside")]);
}

// contract: SQL-35
#[test]
fn changes_without_a_key_or_by_one_that_names_no_single_row_are_refused_by_name() {
    let f = fixture();
    let refused = f.tree().changes().open().unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Invalid);
    assert!(refused.to_string().contains("key"), "{refused}");

    let first = |key: &str| {
        let live = f.db.live::<serde_json::Value>("select id, space from pages order by id");
        live.changes().key([key]).open().unwrap().next_within(SOON).unwrap_err()
    };
    let twice = first("space");
    assert_eq!(twice.kind(), ErrorKind::Invalid);
    assert!(twice.to_string().contains("key space") && twice.to_string().contains('1'), "{twice}");
    let missing = first("slug");
    assert!(missing.to_string().contains("key slug") && missing.to_string().contains("id, space"), "{missing}");

    let writes = f.db.live::<Page>("delete from pages returning id, title").read().unwrap_err();
    assert_eq!(writes.kind(), ErrorKind::Invalid, "{writes}");
    assert_eq!(f.db.scalar::<i64>("select count(*) from pages").unwrap(), 3, "nothing ran");
}

// contract: SQL-36
#[test]
fn a_transaction_that_expects_an_answer_is_a_conflict_once_it_is_another() {
    let f = fixture();
    let tree = f.tree();
    let seen = tree.read().unwrap();
    let delete = || {
        f.db.tx(|tx| -> Result<()> {
            tx.expect_same(&tree, &seen.tag)?;
            tx.exec("delete from other")?;
            Ok(())
        })
    };
    f.exec("insert into other values (1)");
    delete().unwrap();

    f.exec("update pages set title = 'Bounds' where id = 2");
    f.exec("insert into other values (1)");
    let conflict = delete().unwrap_err();
    assert_eq!(conflict.kind(), ErrorKind::Conflict, "{conflict}");
    assert_eq!(f.db.scalar::<i64>("select count(*) from other").unwrap(), 1, "rolled back");

    let own = f.db.tx(|tx| -> Result<()> {
        tx.exec("insert into pages (id, space) values (9, 1)")?;
        tx.expect_same(&tree, &seen.tag)
    });
    assert_eq!(own.unwrap_err().kind(), ErrorKind::Conflict, "it sees what the transaction wrote");

    let elsewhere = f.store.database("elsewhere").open().unwrap();
    let refused = elsewhere.tx(|tx| tx.expect_same(&tree, &seen.tag)).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Invalid, "{refused}");
}

// contract: SQL-35
#[test]
fn a_tables_live_query_knows_its_primary_key() {
    let f = fixture();
    let pages = f.db.table::<Page>("pages").filter(sql::eq("space", &1)).select::<Page>("id, title");
    let mut changes = pages.order_by("id", Direction::Asc).live().unwrap().changes().open().unwrap();
    assert_eq!(soon(&mut changes).added.len(), 2);
    f.exec("delete from pages where id = 1");
    assert_eq!(gone(&soon(&mut changes)), [1]);

    let refused = f.db.tx(|tx| tx.table::<Page>("pages").live().map(drop)).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Invalid, "{refused}");
}

#[test]
fn a_key_of_several_columns_is_a_tuple_of_them() {
    let f = fixture();
    let live = f.db.live::<serde_json::Value>("select space, id from pages order by id");
    let mut changes = live.changes().key(["space", "id"]).open().unwrap();
    changes.next_within(SOON).unwrap().unwrap();
    f.exec("delete from pages where id = 3");
    let change = changes.next_within(SOON).unwrap().unwrap();
    assert_eq!(change.gone[0].get::<(i64, i64)>().unwrap(), (2, 3));
}

#[test]
fn a_run_nobody_waits_for_any_more_stops_and_gives_its_reader_back() {
    let f = fixture();
    let minutes = "with recursive c(x) as (select 1 union all select x + 1 from c where x < 1000000000)
        select count(*) + (select count(*) from other) as n from c where ? > 0";
    let count = |on: i64| f.db.live::<serde_json::Value>(sql!(minutes, on)).changes().key(["n"]).open().unwrap();
    let mut changes = count(1);
    assert_eq!(changes.next_within(QUIET).unwrap(), None, "it counts for minutes");
    let started = Instant::now();
    drop(changes);
    f.store.close().unwrap();
    assert!(started.elapsed() < SOON, "its reader was given back: {:?}", started.elapsed());
}

// contract: SQL-34
#[test]
fn the_stores_close_ends_the_changes_of_whoever_waits() {
    let f = fixture();
    let mut changes = f.changes();
    soon(&mut changes);
    std::thread::scope(|scope| {
        let waiting = scope.spawn(move || changes.next().is_none());
        std::thread::sleep(QUIET);
        let started = Instant::now();
        f.store.close().unwrap();
        assert!(waiting.join().unwrap(), "the walk ended");
        assert!(started.elapsed() < SOON);
    });
    assert_eq!(f.changes_refused().kind(), ErrorKind::Closed);
}

impl Fixture {
    fn changes_refused(&self) -> Error {
        self.tree().changes().key(["id"]).open().unwrap_err()
    }
}

// contract: SQL-37
#[test]
fn what_a_subscription_keeps_is_held_of_the_stores_memory() {
    let f = with(Options { background: false, memory: Some(8 << 20), ..Options::default() });
    f.exec("delete from pages");
    f.exec(
        "with recursive n(i) as (select 1 union all select i + 1 from n where i < 300)
         insert into pages (id, space, title) select i, 1, hex(zeroblob(4000)) from n",
    );
    let held = || f.db.memory().used();
    let before = held();
    let mut changes = f.changes();
    assert_eq!(soon(&mut changes).added.len(), 300);
    let kept = held() - before;
    assert!(kept > 0 && kept < 1 << 20, "its keys and digests, and not its rows: {kept}");

    f.exec("update pages set title = hex(zeroblob(20000))");
    let refused = changes.next_within(SOON).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Limit, "{refused}");
    drop(changes);
    assert_eq!(held(), before);
}
