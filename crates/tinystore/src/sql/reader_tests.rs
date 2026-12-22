//! Several databases read by one statement.

use std::time::Duration;

use super::*;
use crate::sql::Done;
use crate::{CancellationToken, ErrorKind, Options, sql};

const COURSES: &str = "create table courses (id integer primary key, title text not null) strict";
const ENROLMENTS: &str = "create table enrolments (user_id integer not null, course_id integer not null) strict";

struct Fixture {
    lms: Database,
    university: Database,
    store: Store,
    // Last: fields drop in order, and Windows removes no file the store still holds.
    dir: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Options { background: false, ..Options::default() }).unwrap();
    let lms = store.database("lms").migrations([("0001_enrolments.sql", ENROLMENTS)]).open().unwrap();
    let university = store.database("university").migrations([("0001_courses.sql", COURSES)]).open().unwrap();
    university.exec("insert into courses values (1, 'Algebra'), (2, 'Physics')").unwrap();
    lms.exec("insert into enrolments values (7, 2), (7, 1), (8, 1)").unwrap();
    Fixture { lms, university, store, dir }
}

const TITLES: &str = "select c.title from lms.enrolments e join university.courses c on c.id = e.course_id
    where e.user_id = ? order by c.title";

// contract: SQL-28
#[test]
fn a_statement_joins_two_databases_by_their_names_and_sees_what_each_committed() {
    let f = fixture();
    let both = f.store.reader([&f.lms, &f.university]).unwrap();
    let titles = |user: i64| -> Vec<String> { both.all(sql!(TITLES, user)).unwrap() };
    assert_eq!(titles(7), ["Algebra", "Physics"]);
    f.lms.exec("insert into enrolments values (8, 2)").unwrap();
    f.university.exec("update courses set title = 'Optics' where id = 2").unwrap();
    assert_eq!(titles(8), ["Algebra", "Optics"]);
    assert_eq!(both.each::<String>(sql!(TITLES, 7)).unwrap().collect::<Result<Vec<_>>>().unwrap().len(), 2);
    assert_eq!(both.scalar::<i64>("select count(*) from courses").unwrap(), 2, "a table one of them has");
}

// contract: SQL-28
#[test]
fn a_reader_of_several_databases_writes_nothing_however_it_is_asked() {
    let f = fixture();
    let both = f.store.reader([&f.lms, &f.university]).unwrap();
    for write in [
        "delete from lms.enrolments returning user_id",
        "insert into university.courses values (3, 'Art') returning id",
        "create table lms.other (id integer)",
        "attach database 'elsewhere.db' as elsewhere",
        "detach database lms",
        "pragma lms.user_version = 3",
    ] {
        let refused = both.all::<i64>(write).unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::Invalid, "{write}: {refused}");
        assert!(refused.to_string().starts_with("sql lms, university: "), "{refused}");
    }
    let told = both.all::<i64>("delete from lms.enrolments returning user_id").unwrap_err().to_string();
    assert!(told.contains("only reads"), "{told}");
    let walked = both.each::<i64>("delete from lms.enrolments returning user_id").unwrap_err().to_string();
    assert!(walked.contains("only reads"), "{walked}");
    assert_eq!(f.lms.scalar::<i64>("select count(*) from enrolments").unwrap(), 3);
}

#[test]
fn a_migration_and_a_new_column_of_either_database_reach_a_reader_open_before_them() {
    let f = fixture();
    let both = f.store.reader([&f.lms, &f.university]).unwrap();
    let named = |both: &Reader| -> Vec<String> {
        let columns = both.describe("select * from university.courses").unwrap();
        columns.into_iter().map(|column| column.name).collect()
    };
    assert_eq!(named(&both), ["id", "title"]);
    let more = [("0001_courses.sql", COURSES), ("0002_room.sql", "alter table courses add column room text")];
    f.store.database("university").migrations(more).open().unwrap();
    assert_eq!(named(&both), ["id", "title", "room"]);
    assert_eq!(
        both.one::<(i64, String, Option<String>)>("select * from courses where id = 1").unwrap().unwrap().2,
        None
    );
}

#[test]
fn the_same_databases_share_one_reader_and_their_order_says_whose_table_an_unnamed_one_is() {
    let f = fixture();
    f.lms.exec("create table shared (n integer)").unwrap();
    f.university.exec("create table shared (n integer)").unwrap();
    f.lms.exec("insert into shared values (1)").unwrap();
    f.university.exec("insert into shared values (2)").unwrap();
    let first = f.store.reader([&f.lms, &f.university]).unwrap();
    let again = f.store.reader([&f.lms, &f.university]).unwrap();
    let turned = f.store.reader([&f.university, &f.lms]).unwrap();
    assert!(Arc::ptr_eq(first.db.base(), again.db.base()));
    assert_eq!(first.scalar::<i64>("select n from shared").unwrap(), 1);
    assert_eq!(turned.scalar::<i64>("select n from shared").unwrap(), 2);
}

#[test]
fn names_a_statement_must_quote_and_a_database_called_main_are_read_beside_others() {
    let f = fixture();
    let open = |name: &str| {
        let db = f.store.database(name).open().unwrap();
        db.exec("create table t (name text not null)").unwrap();
        db.exec(sql!("insert into t values (?)", name)).unwrap();
        db
    };
    let (main, dashed, digit) = (open("main"), open("my-app"), open("2024"));
    let all = f.store.reader([&dashed, &main, &digit]).unwrap();
    let names: Vec<String> = all
        .all("select name from main.t union all select name from \"my-app\".t union all select name from \"2024\".t")
        .unwrap();
    assert_eq!(names, ["main", "my-app", "2024"]);
}

#[test]
fn what_cannot_be_read_together_is_refused_naming_it() {
    let f = fixture();
    let refused = |databases: &[&Database]| f.store.reader(databases.iter().copied()).unwrap_err();
    assert_eq!(refused(&[]).kind(), ErrorKind::Invalid);
    let twice = refused(&[&f.lms, &f.lms]).to_string();
    assert!(twice.contains("lms is given twice"), "{twice}");
    let temp = f.store.database("temp").open().unwrap();
    assert_eq!(refused(&[&f.lms, &temp]).kind(), ErrorKind::Invalid);
    let many: Vec<Database> = (0..11).map(|n| f.store.database(&format!("many{n}")).open().unwrap()).collect();
    let ten = f.store.reader(&many[..10]).unwrap();
    assert_eq!(ten.scalar::<i64>("select 1").unwrap(), 1);
    let past = f.store.reader(&many).unwrap_err();
    assert_eq!((past.kind(), past.fact("wanted"), past.fact("bound")), (ErrorKind::Limit, Some("11"), Some("10")));
    let other = Store::open(f.dir.path().join("other"), Options::default()).unwrap();
    let theirs = other.database("lms").open().unwrap();
    assert_eq!(refused(&[&f.university, &theirs]).kind(), ErrorKind::Invalid);
}

// contract: SQL-28
#[test]
fn a_read_of_both_from_inside_a_transaction_of_one_is_refused_and_a_closed_store_ends_it() {
    let f = fixture();
    let both = f.store.reader([&f.lms, &f.university]).unwrap();
    let inside = f.university.tx(|tx| -> Result<Done> {
        assert_eq!(both.scalar::<i64>("select 1").unwrap_err().kind(), ErrorKind::Invalid);
        tx.exec("delete from courses where id = 1")
    });
    assert_eq!(inside.unwrap().changes, 1);
    assert_eq!(both.scalar::<i64>("select count(*) from courses").unwrap(), 1);
    f.store.close().unwrap();
    assert_eq!(both.scalar::<i64>("select 1").unwrap_err().kind(), ErrorKind::Closed);
    let wal = f.dir.path().join("sql/lms.db-wal");
    assert!(std::fs::metadata(wal).map_or(0, |wal| wal.len()) == 0, "the last checkpoint found no reader of the file");
}

#[test]
fn a_long_read_of_both_stops_when_its_call_is_cancelled() {
    let f = fixture();
    let both = f.store.reader([&f.lms, &f.university]).unwrap();
    let endless =
        "with recursive n(i) as (select 1 union all select i + 1 from n) select count(*) from n, lms.enrolments";
    let token = CancellationToken::new();
    let read = {
        let (both, token) = (both.clone(), token.clone());
        std::thread::spawn(move || token.run(|| both.scalar::<i64>(endless)))
    };
    std::thread::sleep(Duration::from_millis(100));
    token.cancel();
    assert_eq!(read.join().unwrap().unwrap_err().kind(), ErrorKind::Cancelled);
}
