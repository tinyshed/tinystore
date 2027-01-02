//! That the core says the reasons a program meets, where it meets them. Each
//! is raised through a program's own calls.

use crate::sql::Direction;
use crate::{Error, Options, Store, sql};

fn reason(error: &Error) -> &str {
    assert!(error.fix().is_some(), "a reason of the core has a fix in Rust: {error:?}");
    error.reason().unwrap_or_else(|| panic!("no reason: {error:?}"))
}

/// A store in a directory of its own, and its database of one table.
fn store() -> (tempfile::TempDir, Store, sql::Database) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Options::default()).unwrap();
    let db = store.database("app").migrations([("0001_notes.sql", "create table notes (id integer primary key)")]);
    let db = db.open().unwrap();
    (dir, store, db)
}

// contract: ERR-08
#[test]
fn a_call_around_a_transaction_says_to_go_through_it() {
    let (_dir, store, db) = store();
    let around = db.tx(|_| db.exec("insert into notes values (1)")).unwrap_err();
    assert_eq!(reason(&around), "tx/bypassed");
    let notes = store.bucket::<String>("notes").open().unwrap();
    let elsewhere = db.tx(|tx| tx.with(&notes).get("a")).unwrap_err();
    assert_eq!(reason(&elsewhere), "tx/other-file");
}

// contract: ERR-08
#[test]
fn a_statement_says_what_it_got_wrong() {
    let (_dir, _store, db) = store();
    let failed = |statement: &str| db.exec(statement).unwrap_err();
    assert_eq!(reason(&failed("insert into nots values (1)")), "sql/missing-table");
    assert_eq!(reason(&failed("update notes set titel = 1")), "sql/missing-column");
    assert_eq!(reason(&failed("insert into notes (titel) values (1)")), "sql/missing-column");
    assert_eq!(reason(&failed("begin")), "sql/shared-connection");
    assert_eq!(reason(&failed("insert into notes values (?)")), "sql/placeholders");
    let notes = db.table::<serde_json::Value>("notes");
    assert_eq!(reason(&notes.delete().unwrap_err()), "sql/no-condition");
    let paged = notes.order_by("id", Direction::Asc).list(10, Some("00"));
    assert_eq!(reason(&paged.unwrap_err()), "page/wrong-cursor");
    let syntax = failed("insrt into notes values (1)");
    assert_eq!((syntax.reason(), syntax.fix()), (None, None), "SQLite's own words say it");
}

// contract: ERR-08
#[test]
fn a_changed_migration_says_to_write_the_next_one() {
    let (dir, store, _db) = store();
    store.close().unwrap();
    let store = Store::open(dir.path(), Options::default()).unwrap();
    let edited = store.database("app").migrations([("0001_notes.sql", "create table notes (id text)")]).open();
    assert_eq!(reason(&edited.unwrap_err()), "sql/edited-migration");
    let other = store.database("app").migrations([("0001_pages.sql", "create table pages (id text)")]).open();
    assert_eq!(reason(&other.unwrap_err()), "sql/moved-migration");
}

// contract: ERR-08
#[test]
fn a_migration_named_by_its_number_alone_says_how_one_is_named() {
    let (_dir, store, _db) = store();
    for name in ["0001", "0001.sql", "notes.sql", "0001_notes.txt"] {
        let named = store.database("named").migrations([(name, "create table notes (id text)")]).open();
        let refused = named.unwrap_err();
        assert_eq!(reason(&refused), "sql/migration-name", "{name}");
        assert!(refused.fix().unwrap().contains(r#".migrations([("0001_notes.sql", "create table …")])"#));
    }
}

// contract: ERR-08
#[test]
fn a_held_directory_a_bad_name_and_a_bound_say_their_fix() {
    let (dir, store, _db) = store();
    let held = Store::open(dir.path(), Options::default()).unwrap_err();
    assert_eq!(reason(&held), "store/in-use");
    assert_eq!(reason(&store.bucket::<String>("My Notes").open().unwrap_err()), "name/invalid");
    let notes = store.bucket::<String>("notes").open().unwrap();
    let large = notes.set("a", &"a".repeat(2 << 20)).unwrap_err();
    assert_eq!((reason(&large), large.fact("limit")), ("limit/value-bytes", Some("value bytes")));
}
