//! Migrations applied with no store, their tables' columns and the notes
//! beside them.

use super::{Holds, Migrated, Note, Table, TableColumn};
use crate::ErrorKind;

fn migrated<const N: usize>(files: [(&str, &str); N]) -> Migrated {
    Migrated::of(files).unwrap()
}

fn column<'a>(tables: &'a [Table], table: &str, column: &str) -> &'a TableColumn {
    let table = tables.iter().find(|each| each.name == table).unwrap_or_else(|| panic!("no table {table}"));
    table.columns.iter().find(|each| each.name == column).unwrap_or_else(|| panic!("no column {column}"))
}

const FILES: &str = "create table files (
    id         integer primary key,
    name       varchar(80) not null,
    width      integer, -- pixels
    settings   text not null, -- json: Settings
    hidden     integer not null default 0, /* bool */
    created_at integer not null, -- time
    size       integer generated always as (length(name)) virtual,
    price      decimal(10, 2),
    extra,
    last       blob, -- json
    check (width > 0) -- bool
)";

// contract: CLI-16
#[test]
fn a_tables_columns_say_what_they_hold_whether_null_and_what_their_comment_says() {
    let tables = migrated([("0001_files.sql", FILES)]).tables().unwrap();
    assert_eq!(tables.len(), 1, "{tables:?}");
    let of = |name| column(&tables, "files", name);
    let holds: Vec<Holds> = tables[0].columns.iter().map(|column| column.holds).collect();
    use Holds::{Any, Blob, Integer, Numeric, Text};
    assert_eq!(holds, [Integer, Text, Integer, Text, Integer, Integer, Integer, Numeric, Any, Blob]);
    let nullable: Vec<&str> =
        tables[0].columns.iter().filter(|column| column.nullable()).map(|column| column.name.as_str()).collect();
    assert_eq!(nullable, ["width", "size", "price", "extra", "last"]);
    assert_eq!(of("settings").note, Some(Note::Json(Some("Settings".to_owned()))));
    assert_eq!(of("hidden").note, Some(Note::Bool));
    assert_eq!(of("created_at").note, Some(Note::Time));
    assert_eq!(of("last").note, Some(Note::Json(None)));
    assert_eq!(of("width").note, None, "prose is no note");
    assert!(of("size").generated && !of("name").generated);
}

#[test]
fn only_what_sqlite_keeps_from_null_is_not_null_and_a_key_is_expected_to_hold_none() {
    let tables = migrated([(
        "0001_keys.sql",
        "create table rowid_key (id integer primary key);
        create table descending (id integer primary key desc);
        create table loose (id text primary key);
        create table tight (id text primary key) strict;
        create table bare (a text, b text, primary key (a, b)) without rowid;
        create table plain (id int primary key);",
    )])
    .tables()
    .unwrap();
    let of = |table, name| column(&tables, table, name);
    assert!(of("rowid_key", "id").not_null);
    assert!(of("tight", "id").not_null && of("bare", "a").not_null && of("bare", "b").not_null);
    for loose in [of("descending", "id"), of("loose", "id"), of("plain", "id")] {
        assert!(!loose.not_null && loose.key && !loose.nullable(), "{loose:?}");
    }
}

// contract: CLI-16
#[test]
fn a_note_follows_its_column_through_what_later_migrations_do() {
    let steps = [
        ("0001_a.sql", "create table notes (id integer primary key, done integer not null -- bool\n);"),
        (
            "0002_b.sql",
            "alter table notes add column tags text; -- json: Tags\nalter table notes add due integer -- time\n;",
        ),
        ("0003_c.sql", "alter table notes rename column tags to labels; alter table notes rename due to due_at;"),
        ("0004_d.sql", "alter table notes add column gone text; -- json\nalter table notes drop column gone;"),
        ("0005_e.sql", "alter table notes add column gone text;\nalter table notes rename to tasks;"),
    ];
    let tables = migrated(steps).tables().unwrap();
    let of = |name| column(&tables, "tasks", name).note.clone();
    assert_eq!(of("done"), Some(Note::Bool));
    assert_eq!(of("labels"), Some(Note::Json(Some("Tags".to_owned()))));
    assert_eq!(of("due_at"), Some(Note::Time));
    assert_eq!(of("gone"), None, "the column with the note was dropped");
}

#[test]
fn a_views_columns_are_its_tables_with_their_notes_and_null_where_its_query_makes_them_so() {
    let create = "create table users (id text primary key, name text not null, seen integer not null -- time
        );
        create table notes (id integer primary key, user_id text not null);
        create view authors as select n.id, u.id as user_id, u.name, u.seen, 1 as one
            from notes n left join users u on u.id = n.user_id;
        create view people as select id, seen from users;";
    let tables = migrated([("0001_a.sql", create)]).tables().unwrap();
    let authors = |name| column(&tables, "authors", name);
    assert!(!authors("id").nullable() && authors("name").nullable() && authors("user_id").nullable());
    assert_eq!(authors("seen").note, Some(Note::Time));
    assert_eq!(
        (authors("id").holds, authors("one").holds, authors("one").nullable()),
        (Holds::Integer, Holds::Any, false)
    );
    assert!(!column(&tables, "people", "id").nullable(), "a key is as its table's");
}

#[test]
fn a_comment_that_begins_as_a_note_and_names_no_type_is_told() {
    let create = "create table notes (
        id   integer primary key, -- bool, or so
        tags text, -- json: a list of tags
        -- time
        due  integer
    )";
    let found = migrated([("0001_a.sql", create)]);
    let tables = found.tables().unwrap();
    assert!(tables[0].columns.iter().all(|column| column.note.is_none()), "{tables:?}");
    let unread = found.unread();
    assert_eq!(unread.len(), 1, "{unread:?}");
    assert_eq!((unread[0].column.as_str(), unread[0].comment.as_str()), ("tags", "-- json: a list of tags"));
}

// contract: CLI-16
#[test]
fn migrations_apply_as_a_store_applies_them_drafts_too_and_fail_in_its_words() {
    let steps = [
        ("0001_a.sql", "create table a (id integer primary key)"),
        (
            "0002_b.draft.sql",
            "create table b (a_id integer not null references a (id)); create view seen as select id from a",
        ),
    ];
    let tables = migrated(steps).tables().unwrap();
    let names: Vec<(&str, bool)> = tables.iter().map(|table| (table.name.as_str(), table.view)).collect();
    assert_eq!(names, [("a", false), ("b", false), ("seen", true)], "and none of the store's own");
    let refused = [
        ("create table a (", "its statements"),
        ("attach database 'x.db' as x", "attaches no file"),
        ("create table b (a integer references a (id)); insert into b values (7)", "whose a is missing"),
    ];
    for (step, why) in refused {
        let steps = [("0001_a.sql", "create table a (id integer primary key)"), ("0002_b.sql", step)];
        let error = Migrated::of(steps).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Invalid, "{error}");
        assert!(error.to_string().contains(why), "{error}");
    }
    assert!(Migrated::of([("0002_b.sql", "select 1")]).is_err(), "a history counts from 1");
}
