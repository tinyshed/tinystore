use std::collections::BTreeSet;

use super::*;
use crate::sql::Database;
use crate::{Options, Store};

const SCHEMA: &str = "
create table authors (id integer primary key, name text, first text, full text as (first || ' ' || name));
create table posts (
    id integer primary key, author_id integer references authors (id) on delete cascade, title text, views integer
);
create table tally (posts integer);
create view titles as select p.title, a.name from posts p join authors a on a.id = p.author_id;
create trigger counted after insert on posts begin update tally set posts = posts + 1; end;
create virtual table words using fts5 (body);
";

fn app() -> (tempfile::TempDir, Store, Database) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Options { background: false, ..Options::default() }).unwrap();
    let db = store.database("app").migrations([("0001_all.sql", SCHEMA)]).open().unwrap();
    (dir, store, db)
}

fn facts(db: &Database, text: &str) -> Facts {
    db.file().read(|connection| Facts::of(connection, text)).unwrap()
}

fn named<'n>(names: impl IntoIterator<Item = &'n str>) -> BTreeSet<String> {
    names.into_iter().map(str::to_owned).collect()
}

fn tables<'n>(names: impl IntoIterator<Item = &'n str>) -> Tables {
    Tables::Named(named(names))
}

#[test]
fn a_read_names_each_table_and_column_it_reaches_through_a_view_too() {
    let (_dir, _store, db) = app();
    let read = facts(&db, "select title from posts where author_id = ? order by id");
    assert_eq!(read.reads["posts"], named(["author_id", "id", "title"]));
    assert!(read.writes.is_empty() && read.schema.is_empty(), "{read:?}");

    let viewed = facts(&db, "select title from titles");
    assert!(viewed.reads["posts"].contains("title"), "{viewed:?}");
    assert!(viewed.reads.contains_key("authors"), "{viewed:?}");

    let counted = facts(&db, "select count(*) from posts");
    assert_eq!(counted.reads["posts"], named([]), "a table only counted has no column read");
}

#[test]
fn a_write_names_what_its_triggers_and_cascades_write_and_how() {
    let (_dir, _store, db) = app();
    let inserted = facts(&db, "insert into posts (title) values (?)");
    assert!(inserted.writes["posts"].inserts && !inserted.writes["posts"].deletes, "{inserted:?}");
    assert_eq!(inserted.writes["tally"].updates, named(["posts"]), "its trigger");

    let deleted = facts(&db, "delete from authors where id = ?");
    assert!(deleted.writes["authors"].deletes && deleted.writes["posts"].deletes, "its cascade: {deleted:?}");

    let upserted =
        facts(&db, "insert into authors (id, name) values (?, ?) on conflict (id) do update set name = excluded.name");
    assert!(upserted.writes["authors"].inserts, "{upserted:?}");
    assert_eq!(upserted.writes["authors"].updates, named(["name"]));
    assert_eq!(upserted.wrote(), tables(["authors"]));
}

#[test]
fn a_statement_that_changes_the_schema_may_write_every_table() {
    let (_dir, _store, db) = app();
    for (text, name) in [
        ("create table notes (id integer primary key)", "notes"),
        ("alter table tally add column seen integer", "tally"),
        ("drop view titles", "titles"),
        ("create index by_title on posts (title)", "by_title"),
        ("drop trigger counted", "counted"),
    ] {
        let changed = facts(&db, text);
        assert!(changed.schema.contains(name), "{text}: {changed:?}");
        assert_eq!(changed.wrote(), Tables::Every, "{text}");
    }
}

#[test]
fn an_answer_comes_from_the_tables_read_and_from_every_one_where_sqlite_does_not_say_which() {
    let (_dir, _store, db) = app();
    let from = |text: &str| db.file().read(|connection| Facts::of(connection, text)?.answers_from(connection)).unwrap();
    let Tables::Named(viewed) = from("select * from titles") else { panic!("a view is its tables") };
    assert!(viewed.contains("posts") && viewed.contains("authors"), "{viewed:?}");
    assert_eq!(from("select value from json_each(?)"), tables([]), "it reads its argument alone");
    assert_eq!(from("select 1"), tables([]));
    for hidden in ["select rowid from words where words match ?", "select * from _tinystore_migrations"] {
        assert_eq!(from(hidden), Tables::Every, "{hidden}");
    }
}

#[test]
fn facts_are_kept_by_text_and_a_trigger_made_since_is_taken_in_when_the_statement_compiles_again() {
    let (_dir, _store, db) = app();
    let known = || db.base().commits.known().of(" insert into authors (name) values ('b')");
    let insert = || db.exec("insert into authors (name) values ('b')").unwrap();
    assert!(known().is_none());
    insert();
    assert_eq!(known().unwrap().wrote(), tables(["authors"]));
    db.exec("create trigger greeted after insert on authors begin update tally set posts = 0; end").unwrap();
    insert();
    assert_eq!(known().unwrap().wrote(), tables(["authors", "tally"]));
}

#[test]
fn a_text_that_does_not_compile_has_no_facts() {
    let (_dir, _store, db) = app();
    let refused = db.file().read(|connection| Facts::of(connection, "select nothing from posts")).unwrap_err();
    assert_eq!(refused.kind(), crate::ErrorKind::Invalid, "{refused}");
}
