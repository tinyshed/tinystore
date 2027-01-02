//! Rows that somebody may see, over a real database: one rule, asked by every
//! way to read and write the table.

use serde::{Deserialize, Serialize};

use super::super::{Database, Direction, History, Sql, Table, Upsert, VisibleTable};
use crate::{Error, ErrorKind, Options, Result, Store, sql};

const PAGES: &str = "create table pages (
    id         integer primary key,
    book       integer not null,
    title      text not null,
    closed     integer not null default 0,
    deleted_at integer,
    version    integer not null default 0
) strict;
create table pages_history (
    id         integer not null,
    book       integer not null,
    title      text not null,
    closed     integer not null,
    deleted_at integer,
    version    integer not null,
    changed_at integer not null,
    primary key (id, version)
) strict;
create table members (book integer not null, user integer not null) strict;
create table notes (id integer primary key, page integer not null) strict;
create index pages_by_book on pages (book);";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Page {
    id: i64,
    book: i64,
    title: String,
    closed: i64,
    deleted_at: Option<i64>,
    version: i64,
}

fn page(id: i64, title: &str, closed: i64) -> Page {
    Page { id, book: 1, title: title.to_owned(), closed, deleted_at: None, version: 0 }
}

struct Viewer {
    editor: bool,
}

const READER: Viewer = Viewer { editor: false };
const EDITOR: Viewer = Viewer { editor: true };

/// The rule has an `or` of its own, which must widen nothing beside it.
fn rule(who: &Viewer) -> Sql {
    if who.editor { sql!("1") } else { sql!("closed = ? or closed = ?", 0, -1) }
}

struct Fixture {
    db: Database,
    _store: Store,
    // Last: fields drop in order, and Windows removes no file the store still holds.
    _dir: tempfile::TempDir,
}

impl Fixture {
    /// Pages 1 and 2 of book 1, open, and page 3, closed.
    fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), Options { background: false, ..Options::default() }).unwrap();
        let db = store.database("app").migrations([("0001_pages.sql", PAGES)]).open().unwrap();
        let fixture = Fixture { db, _store: store, _dir: dir };
        let rows = [page(1, "Limits", 0), page(2, "Series", 0), page(3, "Answers", 1)];
        fixture.pages().unscoped().insert_all(&rows).unwrap();
        fixture
    }

    fn pages(&self) -> VisibleTable<'static, Page, Viewer> {
        self.db.table::<Page>("pages").deleted("deleted_at").version("version").visible(rule)
    }

    fn held(&self, id: i64) -> Page {
        self.pages().unscoped().with_deleted().filter(sql::eq("id", &id)).one().unwrap().unwrap()
    }
}

fn ids(rows: &[Page]) -> Vec<i64> {
    rows.iter().map(|row| row.id).collect()
}

fn refusal<T: std::fmt::Debug>(asked: Result<T>) -> String {
    let error = asked.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Invalid, "{error}");
    error.to_string()
}

// contract: SQL-81
#[test]
fn every_read_of_a_viewer_s_finds_what_the_rule_shows_and_no_more() {
    let f = Fixture::new();
    let pages = f.pages().for_viewer(&READER);
    let wide = pages.filter("book = 1 or 1").order_by("id", Direction::Asc);
    assert_eq!(ids(&wide.all().unwrap()), [1, 2], "an or of the query's own");
    assert!(pages.filter(sql::eq("id", &3)).one().unwrap().is_none());
    assert_eq!(pages.count().unwrap(), 2);
    assert_eq!(pages.select::<i64>("sum(id)").scalar::<i64>().unwrap(), 3, "an aggregate");
    assert_eq!(pages.group_by(["book"]).having("count(*) > 2").count().unwrap(), 0, "the groups of what is seen");
    assert_eq!(wide.each().unwrap().map(|row| row.unwrap().id).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(ids(&wide.live().unwrap().read().unwrap().rows), [1, 2]);

    assert_eq!(f.pages().for_viewer(&EDITOR).count().unwrap(), 3, "a rule that says 1");
    assert_eq!(f.pages().unscoped().count().unwrap(), 3);
    let by_hand: i64 = f.db.scalar("select count(*) from pages").unwrap();
    assert_eq!(by_hand, 3, "a statement by hand is not rewritten");
}

// contract: SQL-80
#[test]
fn a_rule_that_gives_no_sql_is_refused_by_every_call_and_shows_nothing() {
    let f = Fixture::new();
    for empty in ["", " \n"] {
        let pages = f.db.table::<Page>("pages").deleted("deleted_at").version("version");
        let pages = pages.keep_history(History::table("pages_history")).visible(move |_: &Viewer| empty);
        let pages = pages.for_viewer(&READER);
        let one = pages.filter(sql::eq("id", &1));
        let upsert = Upsert::on(["id"]).update(["title"]);
        let refusals = [
            refusal(pages.all()),
            refusal(pages.count()),
            refusal(pages.history(&1)),
            refusal(one.live().map(drop)),
            refusal(one.update([("title", sql::value("x"))])),
            refusal(one.delete()),
            refusal(one.restore()),
            refusal(one.with_deleted().purge()),
            refusal(pages.insert(&page(9, "x", 0))),
            refusal(pages.upsert(&page(1, "x", 0), upsert)),
            refusal(f.db.table::<i64>("notes").select::<i64>("page").join(&pages, "pages.id = notes.page").all()),
        ];
        for why in refusals {
            assert!(why.contains("a rule that shows every row says 1"), "{why}");
        }
    }
    assert_eq!(f.held(1).version, 0, "nothing was written");
    let lacking = f.db.table::<Page>("pages").visible(|_: &Viewer| sql!("book = ?"));
    assert!(refusal(lacking.for_viewer(&READER).all()).contains("1 placeholders and 0 values"));
}

// contract: SQL-82
#[test]
fn a_viewer_s_writes_leave_a_row_they_may_not_see_as_it_was() {
    let f = Fixture::new();
    let pages = f.pages().for_viewer(&READER);
    let before = f.held(3);
    let closed = pages.filter(sql::eq("id", &3));
    assert_eq!(closed.update([("title", sql::value("seen"))]).unwrap().changes, 0);
    assert_eq!(closed.delete().unwrap().changes, 0);
    assert_eq!(closed.with_deleted().purge().unwrap().changes, 0);
    assert_eq!(closed.if_version(9).update([("title", sql::value("seen"))]).unwrap().changes, 0, "no conflict");
    assert_eq!(closed.if_version(0).delete().unwrap().changes, 0);
    let upsert = || Upsert::on(["id"]).update(["title"]);
    assert_eq!(pages.upsert(&page(3, "seen", 0), upsert()).unwrap(), None, "as one its condition kept");
    assert_eq!(f.held(3), before);

    let all = pages.filter("id > 0");
    assert_eq!(all.update([("title", sql::value("read"))]).unwrap().changes, 2);
    f.pages().unscoped().filter(sql::eq("id", &3)).delete().unwrap();
    assert_eq!(closed.restore().unwrap().changes, 0);
    assert!(f.held(3).deleted_at.is_some());

    let conflict = pages.filter(sql::eq("id", &1)).if_version(9).delete().unwrap_err();
    assert_eq!(conflict.kind(), ErrorKind::Conflict, "a row they see is at another version");
}

// contract: SQL-82
#[test]
fn an_insert_gives_back_a_row_its_writer_may_not_see_and_a_write_may_take_one_out_of_sight() {
    let f = Fixture::new();
    let pages = f.pages().for_viewer(&READER);
    let handed_in = pages.insert(&page(4, "For the teacher", 1)).unwrap();
    assert_eq!((handed_in.id, handed_in.closed), (4, 1));
    let upserted = pages.upsert(&page(5, "Also", 1), Upsert::on(["id"]).update(["title"])).unwrap();
    assert_eq!(upserted.unwrap().id, 5);
    assert_eq!(pages.filter(sql::eq("id", &1)).update([("closed", sql::value(&1))]).unwrap().changes, 1);
    assert_eq!(ids(&pages.all().unwrap()), [2], "none of them is there for its writer now");
    assert_eq!(pages.insert(&page(4, "again", 0)).unwrap_err().kind(), ErrorKind::Conflict, "its key is taken");
}

// contract: SQL-81
#[test]
fn a_join_and_an_include_take_the_rule_by_the_handle_and_a_join_by_name_is_refused() {
    #[derive(Debug, PartialEq, Deserialize)]
    struct Note {
        id: i64,
        title: Option<String>,
    }
    #[derive(Debug, Deserialize)]
    struct Book {
        pages: Vec<Title>,
    }
    #[derive(Debug, PartialEq, Deserialize)]
    struct Title {
        title: String,
    }
    let f = Fixture::new();
    f.db.exec("insert into notes (id, page) values (1, 1), (3, 3)").unwrap();
    let notes = f.db.table::<Note>("notes");
    let pages = f.pages();
    let on = "pages.id = notes.page";
    let seen = notes.select::<Note>("notes.id, pages.title").order_by("notes.id", Direction::Asc);
    let note = |id, title: Option<&str>| Note { id, title: title.map(str::to_owned) };
    assert_eq!(seen.join(&pages.for_viewer(&READER), on).all().unwrap(), [note(1, Some("Limits"))]);
    let left = seen.left_join(&pages.for_viewer(&READER), on).all().unwrap();
    assert_eq!(left, [note(1, Some("Limits")), note(3, None)], "a hidden row is as one that is not there");
    assert_eq!(seen.join(&pages.unscoped(), on).count().unwrap(), 2);

    for named in ["pages", "Pages as p", "main.pages"] {
        let why = refusal(seen.join(named, "1").all());
        assert!(why.contains("by its name"), "{why}");
        assert!(refusal(seen.left_join(named, "1").count()).contains("by its name"));
    }
    let narrowed = pages.unscoped().filter(sql::eq("id", &1));
    assert!(refusal(seen.join(&narrowed, on).all()).contains("say them in the query that joins it"));

    let aliased = f.db.table::<Page>("pages as p").visible(rule).for_viewer(&READER);
    let titles = aliased.select::<Title>("p.title").filter("p.book = b.book").order_by("p.id", Direction::Asc).limit(9);
    f.db.exec("insert into members (book, user) values (1, 7)").unwrap();
    let book = f.db.table::<Book>("members as b").select::<Book>("b.book").include("pages", &titles).one().unwrap();
    let book: Vec<String> = book.unwrap().pages.into_iter().map(|page| page.title).collect();
    assert_eq!(book, ["Limits", "Series"]);
}

// contract: SQL-81
#[test]
fn a_rule_reads_other_tables_and_its_own_by_name_under_an_alias_too_and_by_an_index() {
    let f = Fixture::new();
    f.db.exec("insert into members (book, user) values (1, 7)").unwrap();
    let member =
        |user: &i64| sql!("exists (select 1 from members where members.book = pages.book and user = ?)", *user);
    for name in ["pages", "pages as p"] {
        let pages = f.db.table::<Page>(name).visible(member);
        assert_eq!(pages.for_viewer(&7).count().unwrap(), 3, "{name}");
        assert_eq!(pages.for_viewer(&8).count().unwrap(), 0, "{name}");
    }
    let pages = f.db.table::<Page>("pages as p").visible(rule).for_viewer(&READER);
    let plan = pages.filter("p.book = 1").explain().unwrap().join("\n");
    assert!(plan.contains("pages_by_book"), "the query around reads by its index: {plan}");
    let notes = f.db.table::<Page>("notes").left_join(&pages, "p.id = notes.page").select::<i64>("p.book");
    let notes = notes.explain().unwrap().join("\n");
    assert!(notes.contains("SEARCH pages USING INTEGER PRIMARY KEY"), "and so does a join: {notes}");
}

// contract: SQL-83
#[test]
fn a_history_shows_a_viewer_the_versions_they_might_have_seen_of_a_row_they_see() {
    let f = Fixture::new();
    let pages = f.db.table::<Page>("pages").deleted("deleted_at").version("version");
    let pages = pages.keep_history(History::table("pages_history")).visible(rule);
    let (all, reader) = (pages.unscoped(), pages.for_viewer(&READER));
    let edit = |id: i64, title: &str, closed: i64| {
        let sets = [("title", sql::value(title)), ("closed", sql::value(&closed))];
        all.filter(sql::eq("id", &id)).update(sets).unwrap();
    };
    edit(3, "Answers, open", 0);
    edit(3, "Answers, better", 0);
    edit(1, "Limits, closed", 1);
    let titles = |table: &Table<'_, Page>, id: i64| {
        table.history(&id).unwrap().into_iter().map(|past| past.row.title).collect::<Vec<_>>()
    };
    assert_eq!(titles(&all, 3), ["Answers, open", "Answers"]);
    assert_eq!(titles(&reader, 3), ["Answers, open"], "not what it said while it was closed");
    assert_eq!(titles(&all, 1), ["Limits"]);
    assert!(titles(&reader, 1).is_empty(), "nothing of a row closed now");
    all.filter(sql::eq("id", &3)).delete().unwrap();
    assert_eq!(titles(&reader, 3).len(), 2, "a marked row's history reads on");
}

// contract: SQL-84
#[test]
fn a_cursor_reads_on_when_the_rule_gives_another_time_by_then() {
    let f = Fixture::new();
    let clock = std::sync::atomic::AtomicI64::new(0);
    let pages =
        f.db.table::<Page>("pages")
            .visible(move |_: &Viewer| sql!("closed <= ?", clock.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let page = |after: Option<&str>| {
        pages.for_viewer(&READER).filter("id <> 1").order_by("id", Direction::Desc).list(1, after).unwrap()
    };
    let first = page(None);
    assert_eq!((ids(&first.items), first.next.clone()), (vec![2], None), "page 3 opens at 1");
    let second = page(None);
    assert_eq!(ids(&second.items), [3]);
    assert_eq!(ids(&page(second.next.as_deref()).items), [2], "the same query, its rule at another time");
}

// contract: SQL-84
#[test]
fn a_handle_taken_into_a_transaction_keeps_its_rule_and_what_its_table_was_opened_with() {
    let f = Fixture::new();
    let pages = f.pages();
    f.db.tx(|tx| -> Result<()> {
        let inside = tx.with(&pages);
        let reader = inside.for_viewer(&READER);
        reader.insert(&page(4, "Inside", 0))?;
        assert_eq!(reader.count()?, 3, "it sees the transaction's write");
        assert_eq!(reader.filter(sql::eq("id", &3)).delete()?.changes, 0);
        let mine = pages.for_viewer(&READER);
        assert_eq!(tx.with(&mine).filter(sql::eq("id", &1)).delete()?.changes, 1, "marked, not deleted");
        assert_eq!(tx.with(&inside.unscoped()).with_deleted().count()?, 4, "one of the transaction's again");
        assert!(refusal(tx.table::<Page>("notes").join("pages", "1").count()).contains("by its name"));
        Ok(())
    })
    .unwrap();
    assert!(f.held(1).deleted_at.is_some());

    let other = f._store.database("other").open().unwrap();
    let why = other.tx(|tx| -> Result<String> { Ok(refusal(tx.with(&pages).unscoped().count())) }).unwrap();
    assert!(why.contains("kept in sql app, outside this transaction of sql other"), "{why}");
    let rolled_back = f.db.tx(|tx| -> Result<()> {
        tx.with(&pages.unscoped()).filter("id > 0").delete()?;
        Err(Error::invalid("changed my mind"))
    });
    assert!(rolled_back.is_err());
    assert_eq!(f.pages().unscoped().count().unwrap(), 3);
}

// contract: SQL-81
#[cfg(feature = "search")]
#[test]
fn a_search_of_the_table_s_index_keeps_to_what_a_viewer_s_query_finds() {
    use crate::search::is_in;
    let f = Fixture::new();
    let index = f.db.search_index::<Page>("pages_search").table("pages").field("title", 1.0).open().unwrap();
    index.ready().unwrap();
    let found = |query: &super::super::Query<'_, i64>| {
        let found = index.search("answers").filter(is_in("id", query)).run();
        found.map(|found| found.hits.len())
    };
    assert_eq!(index.search("answers").run().unwrap().hits.len(), 1, "the index knows no rule of itself");
    assert_eq!(found(&f.pages().for_viewer(&READER).select("id")).unwrap(), 0);
    assert_eq!(found(&f.pages().for_viewer(&EDITOR).select("id")).unwrap(), 1);
    let nothing = f.db.table::<Page>("pages").visible(|_: &Viewer| "").for_viewer(&READER);
    assert!(refusal(found(&nothing.select("id"))).contains("a rule that shows every row says 1"));
}
