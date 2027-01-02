//! Migrations rehearsed on a copy: what each statement takes, what stays as
//! it was, and whether the program before could open the database after.

use super::{Rehearsal, TrialCopy};
use crate::{Options, Store};

const FIRST: (&str, &str) = (
    "0001_events.sql",
    "create table events (id integer primary key, day text, body text);
    create table users (id integer primary key, name text not null);
    create table loose (a text, b text);
    insert into events values (1, 'mon', 'a'), (2, 'tue', null), (3, null, 'c');
    insert into users values (1, 'ada'), (2, 'alan');
    insert into loose values ('x', 'y'), ('z', null)",
);

struct Fixture {
    store: Store,
    dir: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Options { background: false, ..Options::default() }).unwrap();
    store.database("app").migrations([FIRST]).open().unwrap();
    Fixture { store, dir }
}

impl Fixture {
    /// What a rehearsal of this one migration says.
    fn rehearsed(&self, sql: &str) -> Rehearsal {
        let copy = TrialCopy::of_store(&Store::open_beside(self.dir.path()).unwrap(), "app").unwrap();
        Rehearsal::of(&copy, [FIRST, ("0002_step.sql", sql)]).unwrap()
    }

    fn loses(&self, sql: &str) -> Vec<u64> {
        let rehearsal = self.rehearsed(sql);
        assert_eq!(rehearsal.failed, None, "{sql}");
        rehearsal.steps[0].statements.iter().map(|statement| statement.loses).collect()
    }
}

// contract: CLI-20
#[test]
fn a_rehearsal_counts_the_rows_that_lose_a_value_statement_by_statement() {
    let f = fixture();
    assert_eq!(f.loses("alter table events drop column body; create index by_day on events (day)"), [2, 0]);
    assert_eq!(f.loses("drop table users"), [2]);
    assert_eq!(f.loses("drop table loose; create table loose (a text)"), [2, 0], "made again with nothing in it");
    assert_eq!(f.loses("update events set body = 'b'"), [2], "a null overwritten is no loss");
    assert_eq!(f.loses("update events set day = day; delete from events where id = 2"), [0, 1]);
    assert_eq!(f.loses("insert or replace into users values (1, 'eve'); insert into users values (3, 'x')"), [1, 0]);
    assert_eq!(f.loses("alter table events rename column body to text; alter table events rename to log"), [0, 0]);
    assert_eq!(f.loses("alter table events add column week integer; update events set week = id"), [0, 0]);
}

// contract: CLI-20
#[test]
fn a_table_rebuilt_loses_what_it_does_not_hold_after() {
    let f = fixture();
    let rebuilt = |select: &str, columns: &str| {
        format!(
            "create table t ({columns}); insert into t select {select}; drop table events;
            alter table t rename to events"
        )
    };
    let same = "id integer primary key, day text not null, body text";
    assert_eq!(f.loses(&rebuilt("id, coalesce(day, ''), body from events", same)), [0, 0, 0, 0]);
    assert_eq!(f.loses(&rebuilt("id, coalesce(day, ''), body from events where id < 3", same)), [0, 0, 1, 0]);
    let less = "id integer primary key, day text";
    assert_eq!(f.loses(&rebuilt("id, day from events", less)), [0, 0, 2, 0]);
    let renamed = "alter table events rename to old; create table events (id integer primary key, day text, body text);
        insert into events select id, day, null from old; drop table old";
    assert_eq!(f.loses(renamed), [0, 0, 0, 2]);
}

// contract: CLI-20
#[test]
fn a_rehearsal_writes_nothing_of_the_store_and_says_who_could_open_it_after() {
    let f = fixture();
    let app = f.store.database("app").open().unwrap();
    let before = std::fs::read(f.dir.path().join("sql").join("app.db")).unwrap();
    let dropped = f.rehearsed("alter table events drop column body");
    assert_eq!(dropped.shuts_out.as_deref(), Some("0002_step.sql: it drops the column events.body"));
    assert_eq!((dropped.applied.as_slice(), dropped.loses()), (&["0001_events.sql".to_owned()][..], 2));
    assert!(dropped.held >= dropped.steps[0].took && dropped.bytes > 0);
    let adds = "create table more (id integer primary key, body text);
        with recursive n(i) as (select 1 union all select i + 1 from n where i < 2000)
        insert into more select i, hex(randomblob(100)) from n";
    let unmarked = f.rehearsed(adds);
    assert_eq!(unmarked.shuts_out.as_deref(), Some("0002_step.sql: it could, were it marked `-- additive`"));
    assert!(unmarked.steps[0].statements[1].grows > 300_000, "{unmarked:?}");
    assert_eq!(f.rehearsed(&format!("-- additive\n{adds}")).shuts_out, None);

    assert_eq!(app.scalar::<i64>("select count(body) from events").unwrap(), 2);
    assert_eq!(std::fs::read(f.dir.path().join("sql").join("app.db")).unwrap(), before);
    let left = std::fs::read_dir(std::env::temp_dir()).unwrap().flatten();
    let mine = format!("tinystore-rehearsal-{}-", std::process::id());
    let left = left.filter(|entry| entry.file_name().to_string_lossy().starts_with(&mine)).count();
    assert!(left <= 2, "copies of this test's own are gone, and at most the other tests' stay: {left}");
}

// contract: CLI-20
#[test]
fn a_migration_an_open_would_refuse_fails_its_rehearsal_in_the_same_words() {
    let f = fixture();
    let failed = |sql: &str| f.rehearsed(sql).failed.unwrap();
    assert!(failed("alter table nowhere add column a").contains("no such table: nowhere"));
    assert!(failed("-- additive\ndrop table users").contains("marked `-- additive`"));
    let orphan = "create table notes (id integer primary key, user integer references users (id));
        insert into notes values (1, 9)";
    let why = failed(orphan);
    assert!(why.contains("the migrations leave a row of notes whose users is missing"), "{why}");
    let changed = TrialCopy::of_store(&f.store, "app").unwrap();
    let refused = Rehearsal::of(&changed, [("0001_events.sql", "create table other (id integer)")]).unwrap_err();
    assert!(refused.to_string().contains("changed after it was applied"), "{refused}");
    assert!(TrialCopy::of_store(&f.store, "nowhere").is_err());
}

// contract: CLI-20
#[cfg(feature = "backup")]
#[test]
fn a_backup_is_rehearsed_on_as_a_store_is() {
    let f = fixture();
    let zip = f.dir.path().join("b.zip");
    f.store.backup().write(&zip).unwrap();
    let rehearsed = |copy: TrialCopy| Rehearsal::of(&copy, [FIRST, ("0002_step.sql", "drop table users")]).unwrap();
    assert_eq!(rehearsed(TrialCopy::of_backup(&zip, "app").unwrap()).loses(), 2);
    let missing = TrialCopy::of_backup(&zip, "nowhere").unwrap_err();
    assert!(missing.to_string().contains("it holds no sql/nowhere.db"), "{missing}");
    assert!(TrialCopy::of_backup("nowhere.zip".as_ref(), "app").is_err());
}

// contract: CLI-20
#[cfg(feature = "search")]
#[test]
fn a_rebuilt_table_says_which_of_its_indexes_reads_it_again() {
    let f = fixture();
    let app = f.store.database("app").open().unwrap();
    let index = app.search_index::<serde_json::Value>("people").table("users").field("name", 1.0).open().unwrap();
    index.ready().unwrap();
    let rebuilt = f.rehearsed(
        "create table t (id integer primary key, name text not null); insert into t select * from users;
        drop table users; alter table t rename to users",
    );
    assert_eq!(rebuilt.steps[0].rebuilds, ["people"]);
    assert!(f.rehearsed("alter table users add column age integer").steps[0].rebuilds.is_empty());
}
