//! A table's history: what each edit of its handle keeps, what it merges and
//! trims, and what it refuses before it writes.

use std::time::{Duration, UNIX_EPOCH};

use serde::Deserialize;

use super::*;
use crate::sql::{Database, Mark, Sql, Table, Upsert};
use crate::{ErrorKind, Options, Store, TestClock, sql};

const MINUTE: Duration = Duration::from_secs(60);

struct Fixture {
    db: Database,
    clock: Arc<TestClock>,
    store: Store,
    // Last: fields drop in order, and Windows removes no file the store still holds.
    _dir: tempfile::TempDir,
}

/// The migrations docs/guides/sql/deleted-and-versions.md shows, by the name
/// each block's first line gives it, so that the table the guide makes is the
/// one tested here.
fn guide_migrations() -> Vec<(String, String)> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/guides/sql/deleted-and-versions.md");
    let page = std::fs::read_to_string(path).unwrap();
    let blocks = page.split("```sql\n").skip(1).map(|rest| rest.split("```").next().unwrap());
    let named = blocks.filter_map(|block| {
        let name = block.lines().next()?.strip_prefix("-- ")?;
        name.ends_with(".sql").then(|| (name.to_owned(), block.to_owned()))
    });
    named.collect()
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock::new(UNIX_EPOCH + Duration::from_secs(1_791_547_200)));
    let options = Options { clock: Some(clock.clone()), background: false, ..Options::default() };
    let store = Store::open(dir.path(), options).unwrap();
    let migrations = guide_migrations();
    let names: Vec<&str> = migrations.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["0001_tasks.sql", "0002_tasks_history.sql"]);
    let db = store.database("app").migrations(migrations).open().unwrap();
    Fixture { db, clock, store, _dir: dir }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Task {
    id: i64,
    title: String,
    updated_by: Option<String>,
    deleted_at: Option<i64>,
    version: i64,
}

fn task(id: i64, title: &str) -> Task {
    Task { id, title: title.to_owned(), updated_by: Some("ann".to_owned()), deleted_at: None, version: 0 }
}

impl Fixture {
    fn tasks(&self, history: History) -> Table<'static, Task> {
        self.db.table::<Task>("tasks").deleted("deleted_at").version("version").keep_history(history)
    }

    fn kept(&self) -> i64 {
        self.db.scalar("select count(*) from tasks_history").unwrap()
    }
}

fn all() -> History {
    History::table("tasks_history")
}

fn title(text: &str) -> [(&'static str, Sql); 1] {
    [("title", sql::value(text))]
}

fn seen(past: &[Past<Task>]) -> Vec<(i64, &str)> {
    past.iter().map(|past| (past.row.version, past.row.title.as_str())).collect()
}

// contract: SQL-29
#[test]
fn every_edit_of_a_handle_keeps_the_row_as_it_was_and_when_it_was_replaced() {
    let f = fixture();
    let tasks = f.tasks(all());
    tasks.insert(&task(1, "v0")).unwrap();
    assert_eq!(tasks.history(&1).unwrap(), [], "a row no edit changed has no past");
    let one = tasks.filter(sql::eq("id", &1));
    one.update(title("v1")).unwrap();
    let first = f.clock.now();
    f.clock.advance(MINUTE);
    one.if_version(1).update(title("v2")).unwrap();
    one.delete().unwrap();
    tasks.deleted_only().filter(sql::eq("id", &1)).restore().unwrap();
    let back = tasks.upsert(&task(1, "v5"), Upsert::on(["id"]).update(["title"])).unwrap().unwrap();
    assert_eq!((back.title.as_str(), back.version), ("v5", 5));

    let past = tasks.history(&1).unwrap();
    assert_eq!(seen(&past), [(4, "v2"), (3, "v2"), (2, "v2"), (1, "v1"), (0, "v0")]);
    assert!(past[1].row.deleted_at.is_some() && past[2].row.deleted_at.is_none(), "the mark is a version too");
    assert_eq!((past[4].at, past[3].at), (first, f.clock.now()));
}

// contract: SQL-29
#[test]
fn an_edit_that_writes_nothing_or_rolls_back_keeps_nothing_and_leaves_no_trigger() {
    let f = fixture();
    let tasks = f.tasks(all());
    tasks.insert(&task(1, "v0")).unwrap();
    let one = tasks.filter(sql::eq("id", &1));
    assert_eq!(one.if_version(7).update(title("late")).unwrap_err().kind(), ErrorKind::Conflict);
    assert_eq!(one.update([("title", tinystore_null())]).unwrap_err().kind(), ErrorKind::Invalid);
    assert_eq!(tasks.filter(sql::eq("id", &2)).update(title("no one's")).unwrap().changes, 0);
    let kept_by_its_owner = Upsert::on(["id"]).update(["title"]).only_if(sql::eq("updated_by", "ben"));
    assert_eq!(tasks.upsert(&task(1, "mine"), kept_by_its_owner).unwrap(), None);
    let undone = f.db.tx(|tx| -> Result<()> {
        let tasks = tx.table::<Task>("tasks").version("version").keep_history(all());
        tasks.filter(sql::eq("id", &1)).update(title("undone"))?;
        assert_eq!(seen(&tasks.history(&1)?), [(0, "v0")], "the transaction sees what it kept");
        Err(Error::invalid("changed my mind"))
    });
    assert!(undone.is_err());
    assert_eq!(f.kept(), 0);
    let left: i64 = f.db.scalar("select count(*) from sqlite_schema where type = 'trigger'").unwrap();
    assert_eq!(left, 0);
    f.db.exec("alter table tasks add column extra text").unwrap();
    f.db.exec("alter table tasks drop column extra").unwrap();
}

fn tinystore_null() -> Sql {
    Sql::new("null")
}

// contract: SQL-29
#[test]
fn a_statement_by_hand_a_batch_and_a_mirror_keep_what_they_change_as_an_edit_does() {
    let f = fixture();
    let tasks = f.tasks(all());
    tasks.insert(&task(1, "v0")).unwrap();
    f.db.exec("update tasks set title = 'by hand' where id = 1").unwrap();
    f.db.batch([sql!("update tasks set title = 'in a batch' where id = ?", 1)]).unwrap();
    let mirror = f.db.mirror::<Task>("tasks").key(["id"]).change_on(["title"]).open().unwrap();
    mirror.upsert(&[Task { version: 2, ..task(1, "mirrored") }]).unwrap();
    f.db.exec("update tasks set title = title where id = 1").unwrap();
    tasks.filter(sql::eq("id", &1)).update(title("v4")).unwrap();
    let wanted = [(3, "mirrored"), (2, "in a batch"), (1, "by hand"), (0, "v0")];
    assert_eq!(seen(&tasks.history(&1).unwrap()), wanted);
    let late = tasks.filter(sql::eq("id", &1)).if_version(2).update(title("late")).unwrap_err();
    assert_eq!(late.kind(), ErrorKind::Conflict, "an edit by hand is a newer version too");

    f.db.exec("replace into tasks (id, title) values (1, 'replaced')").unwrap();
    let now = tasks.filter(sql::eq("id", &1)).one().unwrap().unwrap();
    assert_eq!((now.title.as_str(), now.version), ("replaced", 5), "a version never goes back");
    assert_eq!(seen(&tasks.history(&1).unwrap())[0], (4, "v4"));
}

// contract: SQL-31
#[test]
fn a_write_that_names_no_author_is_nobody_s_and_merges_into_none() {
    let f = fixture();
    let tasks = f.tasks(all().merge(10 * MINUTE).by("updated_by"));
    tasks.insert(&task(1, "v0")).unwrap();
    let ann = [("title", sql::value("ann's")), ("updated_by", sql::value("ann"))];
    tasks.filter(sql::eq("id", &1)).update(ann).unwrap();
    f.db.exec("update tasks set title = 'by hand' where id = 1").unwrap();
    f.db.exec("update tasks set title = 'again' where id = 1").unwrap();
    let authors: Vec<(String, Option<String>)> =
        tasks.history(&1).unwrap().into_iter().map(|past| (past.row.title, past.row.updated_by)).collect();
    let ann = Some("ann".to_owned());
    assert_eq!(authors, [("by hand".to_owned(), None), ("ann's".to_owned(), ann.clone()), ("v0".to_owned(), ann)]);
    f.db.exec("update tasks set title = 'ben by hand', updated_by = 'ben' where id = 1").unwrap();
    let now = tasks.filter(sql::eq("id", &1)).one().unwrap().unwrap();
    assert_eq!(now.updated_by.as_deref(), Some("ben"));
}

/// The program's trigger updates the row the edit did, which fires the
/// history's own trigger again within the statement.
#[test]
fn a_trigger_of_the_program_s_that_updates_the_row_again_adds_no_version() {
    let f = fixture();
    f.db.exec(
        "create trigger tasks_touched after update of title on tasks begin
            update tasks set updated_by = 'the trigger' where id = new.id; end",
    )
    .unwrap();
    let tasks = f.tasks(all());
    tasks.insert(&task(1, "v0")).unwrap();
    let one = tasks.filter(sql::eq("id", &1));
    one.update(title("v1")).unwrap();
    assert_eq!(seen(&tasks.history(&1).unwrap()), [(0, "v0")]);
    one.update(title("v2")).unwrap();
    let past = tasks.history(&1).unwrap();
    assert_eq!(seen(&past), [(1, "v1"), (0, "v0")]);
    assert_eq!(past[0].row.updated_by.as_deref(), Some("the trigger"), "the row as the edit found it");
}

// contract: SQL-30
#[test]
fn a_history_keeps_the_newest_versions_it_was_asked_for_and_each_row_its_own() {
    let f = fixture();
    let tasks = f.tasks(all().keep(3));
    tasks.insert_all(&[task(1, "a0"), task(2, "b0")]).unwrap();
    for edit in 1..=5 {
        let both = tasks.filter(sql!("id in (1, 2)")).update(title(&format!("v{edit}"))).unwrap();
        assert_eq!(both.changes, 2, "the rows the edit names, and none the history took");
    }
    assert_eq!(seen(&tasks.history(&1).unwrap()), [(4, "v4"), (3, "v3"), (2, "v2")]);
    assert_eq!(f.kept(), 6);
    assert_eq!(f.tasks(all().keep(1)).filter(sql::eq("id", &1)).update(title("v6")).unwrap().changes, 1);
    assert_eq!(seen(&tasks.history(&1).unwrap()), [(5, "v5")]);
}

// contract: SQL-30
#[test]
fn a_row_deleted_for_good_takes_its_history_and_a_new_one_of_its_key_starts_clean() {
    let f = fixture();
    let tasks = f.tasks(all());
    tasks.insert_all(&[task(1, "a0"), task(2, "b0")]).unwrap();
    tasks.filter(sql!("id in (1, 2)")).update(title("v1")).unwrap();
    tasks.filter(sql::eq("id", &1)).delete().unwrap();
    assert_eq!(tasks.history(&1).unwrap().len(), 2, "a marked row keeps its past");
    tasks.deleted_only().filter(sql::eq("id", &1)).purge().unwrap();
    assert_eq!((tasks.history(&1).unwrap().len(), tasks.history(&2).unwrap().len()), (0, 1));

    f.db.exec("delete from tasks where id = 2").unwrap();
    assert_eq!(f.kept(), 0, "a delete by hand is for good too");
    tasks.insert(&task(2, "another")).unwrap();
    tasks.filter(sql::eq("id", &2)).update(title("another's")).unwrap();
    assert_eq!(seen(&tasks.history(&2).unwrap()), [(0, "another")]);

    let plain = f.db.table::<Task>("tasks").version("version").keep_history(all());
    plain.filter(sql::eq("id", &2)).delete().unwrap();
    assert_eq!(f.kept(), 0, "a delete of a table without a mark is for good");
}

// contract: SQL-31
#[test]
fn edits_close_together_by_the_same_one_leave_one_version() {
    let f = fixture();
    let tasks = f.tasks(all().merge(10 * MINUTE).by("updated_by"));
    tasks.insert(&task(1, "v0")).unwrap();
    let edit = |by: &str, text: &str| {
        let sets = [("title", sql::value(text)), ("updated_by", sql::value(by))];
        tasks.filter(sql::eq("id", &1)).update(sets).unwrap();
        f.clock.advance(MINUTE);
    };
    for text in ["ann 1", "ann 2", "ann 3"] {
        edit("ann", text);
    }
    assert_eq!(seen(&tasks.history(&1).unwrap()), [(0, "v0")], "what the burst began from");
    edit("ben", "ben 1");
    edit("ben", "ben 2");
    assert_eq!(seen(&tasks.history(&1).unwrap()), [(3, "ann 3"), (0, "v0")]);
    f.clock.advance(10 * MINUTE);
    edit("ben", "ben 3");
    assert_eq!(seen(&tasks.history(&1).unwrap()), [(5, "ben 2"), (3, "ann 3"), (0, "v0")]);
    tasks.filter(sql::eq("id", &1)).delete().unwrap();
    assert_eq!(seen(&tasks.history(&1).unwrap())[0], (6, "ben 3"), "a delete never merges");
}

// contract: SQL-31
#[test]
fn an_edit_that_leaves_its_author_unsaid_is_refused_on_a_history_told_by_authors() {
    let f = fixture();
    let tasks = f.tasks(all().by("updated_by"));
    tasks.insert(&task(1, "v0")).unwrap();
    let unsaid = tasks.filter(sql::eq("id", &1)).update(title("whose?")).unwrap_err();
    assert_eq!(unsaid.kind(), ErrorKind::Invalid);
    assert!(unsaid.to_string().contains("sql app: table tasks: an update sets updated_by"), "{unsaid}");
    let upsert = tasks.upsert(&task(1, "whose?"), Upsert::on(["id"]).update(["title"])).unwrap_err();
    assert!(upsert.to_string().contains("an upsert sets updated_by"), "{upsert}");
    assert_eq!(f.kept(), 0);
    tasks.filter(sql::eq("id", &1)).delete().unwrap();
}

#[test]
fn a_history_counts_in_the_unit_its_table_marks_in() {
    let f = fixture();
    let in_seconds = f.db.table::<Task>("tasks").deleted(Mark::seconds("deleted_at")).version("version");
    let tasks = in_seconds.keep_history(all().merge(MINUTE));
    tasks.insert(&task(1, "v0")).unwrap();
    let one = tasks.filter(sql::eq("id", &1));
    one.update(title("v1")).unwrap();
    let kept: i64 = f.db.scalar("select changed_at from tasks_history").unwrap();
    assert_eq!(kept, 1_791_547_200);
    assert_eq!(tasks.history(&1).unwrap()[0].at, UNIX_EPOCH + Duration::from_secs(1_791_547_200));
    f.clock.advance(30_000 * Duration::from_millis(1));
    one.update(title("v2")).unwrap();
    f.clock.advance(MINUTE);
    one.update(title("v3")).unwrap();
    assert_eq!(seen(&tasks.history(&1).unwrap()), [(2, "v2"), (0, "v0")]);
}

// contract: SQL-31
#[test]
fn a_history_that_cannot_hold_its_table_is_refused_before_the_edit_naming_what_lacks() {
    let f = fixture();
    let edit = |table: &str, history: &str| {
        let handle = f.db.table::<Task>(table).version("version").keep_history(History::table(history));
        let refused = handle.filter(sql::eq("id", &1)).update(title("new")).unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::Invalid);
        refused.to_string()
    };
    f.tasks(all()).insert(&task(1, "v0")).unwrap();
    f.db.exec("alter table tasks add column priority integer").unwrap();
    let lacks = edit("tasks", "tasks_history");
    assert!(lacks.contains("its history tasks_history has no column priority: add it in a migration"), "{lacks}");
    f.db.exec("alter table tasks_history add column priority integer").unwrap();
    assert!(edit("tasks", "nowhere").contains("no table nowhere"));
    f.db.exec("create table loose as select *, 0 as changed_at from tasks").unwrap();
    assert!(edit("tasks", "loose").contains("needs the primary key (id, version)"));
    assert!(edit("loose", "tasks_history").contains("a history needs a primary key"));
    assert_eq!(f.db.scalar::<String>("select title from tasks").unwrap(), "v0");

    let unversioned = f.db.table::<Task>("tasks").keep_history(all());
    let refused = unversioned.filter(sql::eq("id", &1)).update(title("new")).unwrap_err().to_string();
    assert!(refused.contains("open the table with a version column"), "{refused}");
    assert!(f.tasks(all().keep(0)).filter(sql::eq("id", &1)).update(title("new")).is_err());
    let plain = f.db.table::<Task>("tasks").version("version").history(&1).unwrap_err().to_string();
    assert!(plain.contains("open the table with keep_history"), "{plain}");
}

#[test]
fn a_key_of_several_columns_is_a_tuple_in_its_order() {
    let f = fixture();
    let grades = [
        "create table grades (student text, course integer, mark integer, version integer not null default 0,
            primary key (course, student)) strict",
        "create table grades_past (student text, course integer, mark integer, version integer, changed_at integer,
            primary key (course, student, version)) strict",
    ];
    for table in grades {
        f.db.exec(table).unwrap();
    }
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Grade {
        student: String,
        course: i64,
        mark: i64,
        version: i64,
    }
    let table = f.db.table::<Grade>("grades").version("version").keep_history(History::table("grades_past"));
    table.insert(&Grade { student: "ada".into(), course: 7, mark: 3, version: 0 }).unwrap();
    table.filter(sql::eq("student", "ada")).update([("mark", sql::value(&5))]).unwrap();
    assert_eq!(table.history(&(7, "ada")).unwrap()[0].row.mark, 3);
    assert_eq!(table.history(&("ada", 7)).unwrap().len(), 0);
    let short = table.history(&7).unwrap_err().to_string();
    assert!(short.contains("its key is (course, student), and history was given 1 values"), "{short}");
}

/// Three thousand rows of 4 KiB, old and new, are four times the store's
/// memory, and a trigger of the program's changes each of them twice.
// contract: SQL-29
#[test]
fn a_statement_of_more_rows_than_memory_holds_keeps_one_version_of_each() {
    let dir = tempfile::tempdir().unwrap();
    let options = Options { memory: Some(6 << 20), background: false, ..Options::default() };
    let store = Store::open(dir.path(), options).unwrap();
    let db = store.database("app").migrations(guide_migrations()).open().unwrap();
    let many = "with recursive ids (id) as (select 1 union all select id + 1 from ids where id < 3000)
        insert into tasks (id, title) select id, hex(zeroblob(2048)) from ids";
    db.exec(many).unwrap();
    db.exec(
        "create trigger tasks_touched after update of title on tasks begin
            update tasks set updated_by = 'the trigger' where id = new.id; end",
    )
    .unwrap();
    let _tasks = db.table::<Task>("tasks").version("version").keep_history(all());
    assert_eq!(db.exec("update tasks set title = title || '!'").unwrap().changes, 3000);
    let kept: (i64, i64, i64) =
        db.one("select count(*), max(version), sum(updated_by is null) from tasks_history").unwrap().unwrap();
    assert_eq!(kept, (3000, 0, 3000), "each as it was before the statement");
    assert_eq!(db.scalar::<i64>("select count(*) from tasks where version = 1").unwrap(), 3000);
    store.close().unwrap();
}

/// A row's past version is the history's row, not the statement's: its rowid
/// may be the one the connection's last insert left.
#[test]
fn an_update_reports_no_row_inserted_though_its_history_took_one() {
    let f = fixture();
    let tasks = f.tasks(all());
    tasks.insert(&task(1, "v0")).unwrap();
    let done = tasks.filter(sql::eq("id", &1)).update(title("v1")).unwrap();
    assert_eq!((done.changes, done.last_insert_rowid), (1, 0));
    f.store.close().unwrap();
}

#[test]
#[ignore = "a timing, run by hand"]
fn what_a_history_costs_an_edit() {
    let rows: Vec<Task> = (0..10_000).map(|id| task(id, "a task of some length")).collect();
    for name in ["plain", "with a history"] {
        // a store of its own: one handle with a history has every write of the table keep it
        let f = fixture();
        let plain = f.db.table::<Task>("tasks").version("version");
        // a statement binds 32,766 values at most
        rows.chunks(5000).for_each(|rows| drop(plain.insert_all(rows).unwrap()));
        let tasks = if name == "plain" { plain } else { f.tasks(all().keep(50)) };
        for _ in 0..3 {
            let started = std::time::Instant::now();
            tasks.filter(sql!("id >= ?", 0)).update(title("edited")).unwrap();
            let whole = started.elapsed();
            let started = std::time::Instant::now();
            let one_each = f.db.tx(|tx| -> Result<()> {
                for id in 0..1000 {
                    let table = tx.table::<Task>("tasks").version("version");
                    let table = if name == "plain" { table } else { table.keep_history(all().keep(50)) };
                    table.filter(sql::eq("id", &id)).update(title("again"))?;
                }
                Ok(())
            });
            one_each.unwrap();
            println!("{name}: 10,000 rows in one edit {whole:?}, 1,000 edits of one row {:?}", started.elapsed());
        }
    }
}
