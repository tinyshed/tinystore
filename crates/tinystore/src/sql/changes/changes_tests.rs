//! What a transaction changed as it is seen: undone by column, redone,
//! previewed, whatever statement wrote.

use std::time::{Duration, UNIX_EPOCH};

use super::cell::Bytes;
use super::saved::{Tables, read_step, write_step};
use super::*;
use crate::sql::{Database, Sql};
use crate::{ErrorKind, Options, Store, TestClock, sql};

const HOUR: Duration = Duration::from_secs(3600);

pub(super) struct Fixture {
    pub(super) db: Database,
    pub(super) clock: Arc<TestClock>,
    pub(super) store: Store,
    // Last: fields drop in order, and Windows removes no file the store still holds.
    _dir: tempfile::TempDir,
}

pub(super) fn fixture(schema: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock::new(UNIX_EPOCH + Duration::from_secs(1_798_800_000)));
    let options = Options { clock: Some(clock.clone()), background: false, ..Options::default() };
    let store = Store::open(dir.path(), options).unwrap();
    let migrations = vec![("0001_schema.sql".to_owned(), schema.to_owned())];
    let db = store.database("app").migrations(migrations).open().unwrap();
    Fixture { db, clock, store, _dir: dir }
}

const TASKS: &str = "create table tasks (id integer primary key, title text, status text, list integer);
    insert into tasks values (1, 'Read chapter 1', 'open', 4), (2, 'Write', 'open', 4), (3, 'Rest', 'open', 5);";

impl Fixture {
    fn exec(&self, statement: impl Into<Sql>) {
        self.db.exec(statement).unwrap();
    }

    /// Runs the statements as one transaction that can be taken back.
    fn undoable(&self, statements: &[&str]) -> String {
        let ran = self.db.tx(|tx| -> Result<String> {
            let undo = tx.undoable(HOUR)?;
            statements.iter().try_for_each(|statement| tx.exec(*statement).map(drop))?;
            Ok(undo)
        });
        ran.unwrap()
    }

    /// A table's rows, each its cells by their types and as SQL writes them.
    fn rows(&self, table: &str) -> Vec<String> {
        let columns: Vec<String> = self.db.all(format!("select name from pragma_table_info('{table}')")).unwrap();
        let cells: Vec<String> =
            columns.iter().map(|column| format!("typeof({column}) || ' ' || quote({column})")).collect();
        self.db.all(format!("select {} from {table} order by 1", cells.join(" || ', ' || "))).unwrap()
    }

    fn preview(&self, statement: &str) -> Vec<RowChange> {
        self.db.preview(|tx| tx.exec(statement)).unwrap().changes
    }
}

fn skipped(undone: &Undone) -> Vec<(&str, i64, Vec<&str>)> {
    let of = |one: &'_ Skipped| (one.key.get::<i64>().unwrap(),);
    undone
        .skipped
        .iter()
        .map(|one| (one.table.as_str(), of(one).0, one.columns.iter().map(String::as_str).collect()))
        .collect()
}

// contract: SQL-60
#[test]
fn an_undo_takes_back_the_columns_nobody_changed_since_and_leaves_the_others() {
    let f = fixture(TASKS);
    let undo = f.undoable(&["update tasks set status = 'done', title = title || '!' where list = 4"]);
    f.exec("update tasks set title = 'Read chapters 1 and 2' where id = 1");
    let back = f.db.undo(&undo).unwrap();
    assert_eq!((back.undone, skipped(&back)), (2, vec![("tasks", 1, vec!["title"])]));
    let now: Vec<(i64, String, String)> = f.db.all("select id, title, status from tasks order by id").unwrap();
    let wanted = [(1, "Read chapters 1 and 2", "open"), (2, "Write", "open"), (3, "Rest", "open")];
    assert_eq!(now, wanted.map(|(id, title, status)| (id, title.to_owned(), status.to_owned())));
}

// contract: SQL-61
#[test]
fn an_inserted_row_goes_and_a_deleted_one_comes_back_unless_somebody_touched_them() {
    let f = fixture(TASKS);
    let undo = f.undoable(&[
        "insert into tasks values (7, 'New', 'open', 4), (8, 'Also new', 'open', 4)",
        "delete from tasks where id in (1, 2)",
    ]);
    f.exec("update tasks set title = 'Mine now' where id = 8");
    f.exec("insert into tasks values (2, 'Another', 'open', 9)");
    let back = f.db.undo(&undo).unwrap();
    assert_eq!((back.undone, skipped(&back)), (2, vec![("tasks", 8, vec!["title"]), ("tasks", 2, vec![])]));
    let titles: Vec<String> = f.db.all("select title from tasks order by id").unwrap();
    assert_eq!(titles, ["Read chapter 1", "Another", "Rest", "Mine now"]);
}

// contract: SQL-62
#[test]
fn a_second_undo_changes_nothing_and_an_undo_of_an_undo_redoes() {
    let f = fixture(TASKS);
    let before = f.rows("tasks");
    let undo = f.undoable(&["update tasks set status = 'done'", "delete from tasks where id = 3"]);
    let after = f.rows("tasks");
    let back = f.db.undo(&undo).unwrap();
    assert_eq!((back.undone, f.rows("tasks")), (3, before.clone()));
    assert_eq!(f.db.undo(&undo).unwrap(), Undone::default());
    let redone = f.db.undo(back.redo.as_deref().unwrap()).unwrap();
    assert_eq!((redone.undone, f.rows("tasks")), (3, after));
    f.db.undo(redone.redo.as_deref().unwrap()).unwrap();
    assert_eq!(f.rows("tasks"), before);
}

// contract: SQL-63
#[test]
fn an_undo_if_unchanged_takes_back_all_of_it_or_none() {
    let f = fixture(TASKS);
    let undo = f.undoable(&["update tasks set status = 'done' where list = 4"]);
    f.exec("update tasks set status = 'late' where id = 2");
    let moved = f.rows("tasks");
    let refused = f.db.undo_if_unchanged(&undo).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Conflict);
    assert!(refused.to_string().contains("1 row was changed since, tasks 2 (status) the first of them"), "{refused}");
    assert_eq!(f.rows("tasks"), moved);
    f.exec("update tasks set status = 'done' where id = 2");
    assert_eq!(f.db.undo_if_unchanged(&undo).unwrap().undone, 2);
}

// contract: SQL-62
#[test]
fn an_undo_is_kept_for_its_time_and_upkeep_takes_it_out() {
    let f = fixture(TASKS);
    let kept = || f.db.scalar::<i64>("select count(*) from _tinystore_undo_steps").unwrap();
    let undo = f.undoable(&["update tasks set status = 'done'"]);
    f.db.expire_undos().unwrap();
    assert_eq!(kept(), 1);
    f.clock.advance(HOUR);
    assert_eq!(f.db.undo(&undo).unwrap_err().kind(), ErrorKind::NotFound);
    f.db.expire_undos().unwrap();
    assert_eq!(kept(), 0);
    assert_eq!(f.db.undo("never").unwrap_err().kind(), ErrorKind::NotFound);
    assert_eq!(f.db.tx(|tx| tx.undoable(Duration::ZERO)).unwrap_err().kind(), ErrorKind::Invalid);
    f.store.close().unwrap();
}

/// Every cell as SQLite had it: an integer no real, a real its sign, text
/// that is not UTF-8, a blob no text.
// contract: SQL-60
#[test]
fn a_cell_goes_back_as_the_type_and_the_bytes_it_was() {
    let f = fixture(
        "create table cells (id integer primary key, cell);
        insert into cells values (1, 1), (2, 1.0), (3, -0.0), (4, 'text'), (5, x'74657874'), (6, null),
            (7, cast(x'ff00fe' as text)), (8, 9223372036854775807), (9, 1e300), (10, '');",
    );
    let before = f.rows("cells");
    let undo = f.undoable(&["update cells set cell = 'x'", "delete from cells where id % 2 = 0"]);
    assert_eq!(f.db.undo(&undo).unwrap().undone, 10);
    assert_eq!(f.rows("cells"), before);
    // 1 and 1.0 are equal to SQLite, and another type is another's change
    let undo = f.undoable(&["update cells set cell = 7 where id = 1"]);
    f.exec("update cells set cell = 7.0 where id = 1");
    assert_eq!(f.db.undo(&undo).unwrap().undone, 0);
}

const FAMILY: &str = "create table lists (id integer primary key, name text unique, tasks integer not null default 0);
    create table tasks (id integer primary key, list integer references lists (id) on delete cascade, title text);
    create trigger counted after insert on tasks begin update lists set tasks = tasks + 1 where id = new.list; end;
    create trigger uncounted after delete on tasks begin update lists set tasks = tasks - 1 where id = old.list; end;
    insert into lists (id, name) values (4, 'School'), (5, 'Home');
    insert into tasks values (1, 4, 'Read'), (2, 4, 'Write'), (3, 5, 'Rest');";

// contract: SQL-64
#[test]
fn what_triggers_cascades_and_replaces_change_goes_back_too() {
    let f = fixture(FAMILY);
    let before = || (f.rows("lists"), f.rows("tasks"));
    let was = before();
    for statements in [
        vec!["delete from lists where id = 4"],
        vec!["insert into tasks values (9, 5, 'Sleep')", "delete from tasks where id = 1"],
        vec!["replace into lists (id, name) values (6, 'School')"],
        vec!["insert or replace into tasks values (2, 5, 'Write more')"],
        vec!["update or replace lists set name = 'Home' where id = 4"],
        vec!["delete from tasks"],
        vec!["insert into lists (id, name) values (7, 'New')", "insert into tasks values (10, 7, 'First')"],
        vec!["update tasks set id = id + 100", "update tasks set title = 'moved' where id = 101"],
        vec![
            "update lists set name = 'between' where id = 4",
            "update lists set name = 'School' where id = 5",
            "update lists set name = 'Home' where id = 4",
        ],
    ] {
        let undo = f.undoable(&statements);
        assert_ne!(before(), was, "{statements:?}");
        let back = f.db.undo(&undo).unwrap();
        assert_eq!(back.skipped, [], "{statements:?}");
        assert_eq!(before(), was, "{statements:?}");
        f.db.undo(back.redo.as_deref().unwrap())
            .map(|redone| f.db.undo(redone.redo.as_deref().unwrap()))
            .unwrap()
            .unwrap();
        assert_eq!(before(), was, "redone and undone: {statements:?}");
    }
}

// contract: SQL-64
#[test]
fn a_row_others_refer_to_or_whose_place_is_taken_stays_and_takes_nothing_with_it() {
    let f = fixture(FAMILY);
    let undo = f.undoable(&["insert into lists (id, name) values (7, 'New')"]);
    f.exec("insert into tasks values (10, 7, 'Mine')");
    let back = f.db.undo(&undo).unwrap();
    assert_eq!((back.undone, back.redo.is_none()), (0, true));
    assert_eq!(back.skipped.len(), 1);
    assert_eq!(f.db.scalar::<String>("select title from tasks where id = 10").unwrap(), "Mine");

    let undo = f.undoable(&["delete from tasks where id = 3", "update tasks set title = 'x' where id = 1"]);
    f.exec("delete from lists where id = 5");
    let back = f.db.undo(&undo).unwrap();
    assert_eq!(
        (back.undone, skipped(&back)),
        (1, vec![("tasks", 3, vec![]), ("lists", 5, vec!["tasks"])]),
        "its list is gone"
    );

    let undo = f.undoable(&["update lists set name = 'Uni' where id = 4"]);
    f.exec("insert into lists (id, name) values (8, 'School')");
    assert_eq!(skipped(&f.db.undo(&undo).unwrap()), [("lists", 4, vec![])], "its old name is another's");
}

/// A count that triggers keep stands right when others added to it meanwhile.
// contract: SQL-64
#[test]
fn a_count_the_program_s_triggers_keep_ends_right_whoever_wrote_since() {
    let f = fixture(FAMILY);
    let undo = f.undoable(&["insert into tasks values (9, 4, 'Ann''s')"]);
    f.exec("insert into tasks values (10, 4, 'Ben''s')");
    let back = f.db.undo(&undo).unwrap();
    assert_eq!((back.undone, back.skipped), (1, vec![]));
    assert_eq!(f.db.scalar::<i64>("select tasks from lists where id = 4").unwrap(), 3);
}

// contract: SQL-60
#[test]
fn a_call_that_failed_a_batch_and_a_table_without_a_key_are_seen_as_they_ended() {
    let f = fixture(
        "create table notes (body text); insert into notes values ('a'), ('b');
        create table pairs (a text, b integer, n real, primary key (b, a)) without rowid;
        insert into pairs values ('x', 1, 0.5);",
    );
    let was = (f.rows("notes"), f.rows("pairs"));
    let undo = f.db.tx(|tx| -> Result<String> {
        tx.exec("insert into notes values ('before it asked')")?;
        let undo = tx.undoable(HOUR)?;
        assert!(tx.exec("insert into pairs values ('y', 2, 1), ('x', 1, 2)").is_err());
        tx.exec("update pairs set n = 2, a = 'z'")?;
        tx.exec("delete from notes where body = 'a'")?;
        assert_eq!(tx.undoable(2 * HOUR)?, undo, "one undo a transaction");
        Ok(undo)
    });
    f.clock.advance(HOUR);
    let back = f.db.undo(&undo.unwrap()).unwrap();
    assert_eq!((back.undone, back.skipped), (2, vec![]));
    f.exec("delete from notes where body = 'before it asked'");
    assert_eq!((f.rows("notes"), f.rows("pairs")), was);
}

// contract: SQL-60
#[test]
fn a_transaction_that_rolled_back_or_changed_the_schema_leaves_no_trace_in_the_way() {
    let f = fixture(TASKS);
    let failed = f.db.tx(|tx| -> Result<()> {
        tx.undoable(HOUR)?;
        tx.exec("update tasks set status = 'done'")?;
        Err(Error::invalid("changed my mind"))
    });
    assert!(failed.is_err());
    let undo = f.undoable(&[
        "update tasks set status = 'done' where id = 1",
        "alter table tasks add column due integer",
        "alter table tasks drop column list",
        "update tasks set due = 5, title = 'due' where id = 2",
    ]);
    f.exec("alter table tasks drop column due");
    let left: i64 = f.db.scalar("select count(*) from sqlite_schema where type = 'trigger'").unwrap();
    assert_eq!(left, 0);
    let back = f.db.undo(&undo).unwrap();
    assert_eq!((back.undone, skipped(&back)), (2, vec![("tasks", 2, vec!["due"])]));
    let now: Vec<(String, String)> = f.db.all("select title, status from tasks where id < 3 order by id").unwrap();
    assert_eq!(now, [("Read chapter 1".to_owned(), "open".to_owned()), ("Write".to_owned(), "open".to_owned())]);
}

// contract: SQL-66
#[test]
fn a_preview_says_every_row_and_changes_none() {
    let f = fixture(FAMILY);
    let was = (f.rows("lists"), f.rows("tasks"));
    let changes = f.preview("delete from lists where id = 4");
    let named: Vec<(&str, i64, RowOp)> =
        changes.iter().map(|one| (one.table.as_str(), one.key.get().unwrap(), one.op)).collect();
    assert_eq!(named, [("tasks", 1, RowOp::Delete), ("tasks", 2, RowOp::Delete), ("lists", 4, RowOp::Delete)]);
    let changes = f.preview("update tasks set title = 'Read on', list = list where id = 1");
    let (before, after) = (changes[0].before.as_ref().unwrap(), changes[0].after.as_ref().unwrap());
    assert_eq!(
        (before.columns(), before.get::<String>("title").unwrap()),
        (["title".to_owned()].as_slice(), "Read".to_owned())
    );
    assert_eq!(after.get::<String>("title").unwrap(), "Read on");
    assert_eq!(f.preview("update tasks set title = title"), []);
    assert_eq!((f.rows("lists"), f.rows("tasks")), was);
    let failed = f.db.preview(|tx| tx.exec("insert into lists (name) values ('Home')")).unwrap_err();
    assert_eq!(failed.kind(), ErrorKind::Conflict);
    f.exec("insert into tasks values (11, 4, 'after it')");
}

// contract: SQL-65
#[test]
fn a_version_goes_up_at_an_undo_and_a_history_keeps_what_it_undid() {
    let f = fixture(
        "create table tasks (id integer primary key, title text, version integer not null default 0);
        create table tasks_past (id integer, title text, version integer, changed_at integer,
            primary key (id, version));
        insert into tasks (id, title) values (1, 'v0'), (2, 'kept');",
    );
    let versions =
        || f.db.all::<(i64, String)>("select version, title from tasks_past where id = 1 order by version").unwrap();
    let history = crate::sql::History::table("tasks_past");
    let _tasks = f.db.table::<(i64, String, i64)>("tasks").version("version").keep_history(history);
    let undo = f.undoable(&["update tasks set title = 'v1' where id = 1"]);
    assert_eq!(f.db.undo(&undo).unwrap().undone, 1);
    assert_eq!(
        f.db.one::<(String, i64)>("select title, version from tasks where id = 1").unwrap(),
        Some(("v0".to_owned(), 2))
    );
    assert_eq!(versions(), [(0, "v0".to_owned()), (1, "v1".to_owned())]);

    let undo = f.undoable(&["delete from tasks where id = 1"]);
    assert_eq!(versions(), []);
    let back = f.db.undo(&undo).unwrap();
    assert_eq!(back.skipped, []);
    assert_eq!(versions(), [(0, "v0".to_owned()), (1, "v1".to_owned())], "a row that comes back has its past");
}

#[test]
fn an_undos_tables_read_back_as_they_were_written() {
    let columns = ["id", "title", "rowid"].map(str::to_owned).to_vec();
    let tables = Tables {
        layouts: vec![Layout { table: "a \"quoted\" table".into(), columns, key: vec![2], by_rowid: true }],
        versions: BTreeMap::from([("tasks".into(), BTreeSet::from(["version".into()]))]),
        authors: BTreeMap::from([("tasks".into(), "updated_by".into())]),
    };
    let mut json = tables.to_json();
    assert_eq!(Tables::of_json(&json), Some(tables));
    json["layouts"][0]["key"] = serde_json::json!([3]);
    assert_eq!(Tables::of_json(&json), None, "a key past its table's columns");
}

#[test]
fn a_step_reads_back_as_it_was_written_and_broken_bytes_say_so() {
    let columns = ["id", "a", "b"].map(str::to_owned).to_vec();
    let layouts = [Layout { table: "t".into(), columns, key: vec![0], by_rowid: false }];
    let long = Cell::Text(vec![b'x'; 300]);
    let row = |b: Cell| vec![Some(Cell::Integer(-7)), Some(long.clone()), Some(b)];
    let steps = [
        Step { layout: 0, old: None, new: Some(row(Cell::Null)) },
        Step { layout: 0, old: Some(row(Cell::Null)), new: Some(row(Cell::Real(-0.0))) },
        Step { layout: 0, old: Some(row(Cell::Blob(vec![0, 255]))), new: None },
    ];
    let mut bytes = Vec::new();
    steps.iter().for_each(|step| write_step(&mut bytes, &layouts[0], step));
    let mut from = Bytes(&bytes);
    assert_eq!(read_step(&mut from, &layouts).unwrap(), steps[0]);
    let slim = read_step(&mut from, &layouts).unwrap();
    assert_eq!(
        slim.new,
        Some(vec![Some(Cell::Integer(-7)), None, Some(Cell::Real(-0.0))]),
        "a cell that stayed is left out"
    );
    assert_eq!(read_step(&mut from, &layouts).unwrap(), steps[2]);
    assert!(from.is_empty());
    for end in 0..bytes.len() {
        let mut cut = Bytes(&bytes[..end]);
        while !cut.is_empty() {
            match read_step(&mut cut, &layouts) {
                Ok(_) => {}
                Err(error) => {
                    assert_eq!(error.kind(), ErrorKind::Corrupt);
                    break;
                }
            }
        }
    }
}

#[test]
#[ignore = "a timing, run by hand"]
fn what_undoable_costs_a_transaction() {
    let f = fixture("create table tasks (id integer primary key, title text, status text, list integer, n integer);");
    f.exec(
        "with recursive ids (id) as (select 1 union all select id + 1 from ids where id < 10000)
        insert into tasks select id, 'a task of some length ' || id, 'open', id % 10, 0 from ids",
    );
    for rows in [1, 100, 10_000] {
        let one = sql!("update tasks set n = n + 1, status = 'done' where id <= ?", rows);
        let timed = |undoable: bool, each: bool| {
            let mut times = Vec::new();
            for _ in 0..15 {
                let started = std::time::Instant::now();
                let ran = f.db.tx(|tx| -> Result<()> {
                    if undoable {
                        tx.undoable(HOUR)?;
                    }
                    if !each {
                        return tx.exec(one.clone()).map(drop);
                    }
                    (1..=rows).try_for_each(|id| tx.exec(sql!("update tasks set n = n + 1 where id = ?", id)).map(drop))
                });
                ran.unwrap();
                times.push(started.elapsed());
            }
            times.sort();
            times[times.len() / 2]
        };
        let (plain, undoable) = (timed(false, false), timed(true, false));
        let (each, each_undoable) = (timed(false, true), timed(true, true));
        println!(
            "{rows} rows: one statement {plain:?}, undoable {undoable:?}; a statement a row {each:?}, undoable {each_undoable:?}"
        );
    }
    let undo = f.undoable(&["update tasks set n = n + 1"]);
    let bytes: i64 =
        f.db.scalar(
            "select sum(length(steps)) from _tinystore_undo_steps where undo = (select max(id) from _tinystore_undos)",
        )
        .unwrap();
    let started = std::time::Instant::now();
    assert_eq!(f.db.undo(&undo).unwrap().undone, 10_000);
    println!("10,000 rows kept in {bytes} bytes, undone in {:?}", started.elapsed());
}
