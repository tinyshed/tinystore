use std::time::Instant;

use serde::Deserialize;

use super::*;
use crate::sql::RowOp;
use crate::{Options, Store, TestClock, sql};

const SCHEMA: &str = "
create table orders (id integer primary key, item text not null unique, held integer not null default 0);
create table seats (flight integer, seat text, who blob, primary key (flight, seat));
create table lines (id integer primary key, of_order integer not null references orders (id) on delete cascade);
";

/// Long enough for what another thread does, on a machine that is busy.
const SOON: Duration = Duration::from_secs(20);
/// Long enough to say that nothing comes.
const QUIET: Duration = Duration::from_millis(150);
const DAY: Duration = Duration::from_secs(86_400);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Edit {
    by: i64,
}

struct Fixture {
    db: Database,
    store: Store,
    clock: Arc<TestClock>,
    dir: tempfile::TempDir,
}

fn with(options: Options) -> Fixture {
    let (dir, clock) = (tempfile::tempdir().unwrap(), Arc::new(TestClock::new(SystemTime::now())));
    let store = Store::open(dir.path(), Options { clock: Some(clock.clone()), ..options }).unwrap();
    let db = store.database("app").migrations([("0001_orders.sql", SCHEMA)]).open().unwrap();
    Fixture { db, store, clock, dir }
}

fn fixture() -> Fixture {
    with(Options { background: false, ..Options::default() })
}

impl Fixture {
    fn edits(&self) -> Log<Edit> {
        self.db.log("edits").open().unwrap()
    }

    fn exec(&self, text: &str) {
        self.db.exec(text).unwrap();
    }

    fn rows(&self, table: &str) -> i64 {
        self.db.scalar(format!("select count(*) from _tinystore_log_{table}")).unwrap()
    }
}

fn by(by: i64) -> Edit {
    Edit { by }
}

fn numbers<V>(page: &LogPage<V>) -> Vec<u64> {
    page.items.iter().map(|entry| entry.seq).collect()
}

fn seq_of<V>(tailed: Tailed<V>) -> u64 {
    match tailed {
        Tailed::Entry(entry) => entry.seq,
        Tailed::Reset(reset) => panic!("a reset at {}", reset.seq),
    }
}

/// Sums the edits into one.
fn sum(state: Option<Edit>, entries: Vec<Entry<Edit>>) -> Result<Edit> {
    Ok(by(state.map_or(0, |state| state.by) + entries.iter().map(|entry| entry.value.by).sum::<i64>()))
}

// contract: SQL-70
#[test]
fn each_key_numbers_its_entries_from_one_without_a_hole() {
    let f = fixture();
    let edits = f.edits();
    assert_eq!(edits.append(7, &by(1)).unwrap(), 1);
    assert_eq!(edits.append(8, &by(2)).unwrap(), 1, "another key's");
    assert_eq!(edits.append("7", &by(3)).unwrap(), 2, "7 and \"7\" are one key");
    let rolled_back: Result<()> = f.db.tx(|tx| {
        assert_eq!(tx.with(&edits).append(7, &by(4))?, 3);
        Err(Error::invalid("no"))
    });
    assert!(rolled_back.is_err());
    assert_eq!(edits.append(7, &by(5)).unwrap(), 3, "the number a rollback gave back");
    let page = edits.list(7, 2, 0).unwrap();
    assert_eq!((numbers(&page), page.next, page.newest, page.reset), (vec![1, 2], Some(2), 3, None));
    let page = edits.list(7, 2, 2).unwrap();
    assert_eq!((numbers(&page), page.next), (vec![3], None));
    assert_eq!(page.items[0].value, by(5));
    assert_eq!(edits.list(9, 10, 0).unwrap(), LogPage { items: vec![], next: None, newest: 0, reset: None });
}

// contract: SQL-70
#[test]
fn appends_from_many_threads_share_commits_and_their_numbers_have_no_hole() {
    let f = fixture();
    let edits = f.edits();
    let before = f.db.file().commits();
    std::thread::scope(|scope| {
        for thread in 0..8 {
            let edits = &edits;
            scope.spawn(move || {
                (0..50).for_each(|_| {
                    edits.append(1, &by(thread)).unwrap();
                })
            });
        }
    });
    assert!(f.db.file().commits() - before < 400, "a commit an append");
    let page = edits.list(1, 1000, 0).unwrap();
    assert_eq!(numbers(&page), (1..=400).collect::<Vec<_>>());
}

// contract: SQL-71
#[test]
fn an_append_that_expects_a_number_conflicts_when_somebody_was_first() {
    let f = fixture();
    let edits = f.edits();
    assert_eq!(edits.append_if_seq(7, &by(1), 0).unwrap(), 1);
    assert_eq!(edits.append_if_seq(7, &by(2), 1).unwrap(), 2);
    let refused = edits.append_if_seq(7, &by(3), 1).unwrap_err();
    assert_eq!(refused.kind(), crate::ErrorKind::Conflict);
    assert_eq!(
        refused.to_string(),
        "sql app: log edits: key \"7\": its newest entry is 2, and 1 was expected: conflict"
    );
    f.db.tx(|tx| -> Result<()> {
        let inside = tx.with(&edits);
        assert_eq!(inside.append_if_seq(7, &by(3), 0).unwrap_err().kind(), crate::ErrorKind::Conflict);
        assert_eq!(inside.append_if_seq(7, &by(3), 2)?, 3, "a refusal leaves the transaction as it was");
        Ok(())
    })
    .unwrap();
}

#[test]
fn bytes_are_kept_as_they_are_and_json_as_sql_reads_it() {
    let f = fixture();
    let bytes = f.db.log::<Vec<u8>>("bytes").open().unwrap();
    bytes.append(1, &vec![0, 255, 7]).unwrap();
    assert_eq!(bytes.list(1, 1, 0).unwrap().items[0].value, [0, 255, 7]);
    let text = f.db.log::<String>("text").open().unwrap();
    text.append(1, &"[1]".to_owned()).unwrap();
    assert_eq!(text.list(1, 1, 0).unwrap().items[0].value, "[1]");
    let kept: Vec<(String, String)> =
        f.db.all("select typeof(value), hex(value) from _tinystore_log_entries order by key").unwrap();
    assert_eq!(kept, [("blob".into(), "00FF07".into()), ("text".into(), "225B315D22".into())]);
    let wrong = f.db.log::<Edit>("text").open().unwrap().list(1, 1, 0).unwrap_err();
    assert!(wrong.to_string().starts_with("sql app: log text: key \"1\": entry 1: its value"), "{wrong}");
    let large = text.append(1, &"x".repeat(1 << 20)).unwrap_err();
    assert_eq!(large.fact("limit"), Some("log entry bytes"));
}

// contract: SQL-72
#[test]
fn a_tail_reads_the_rows_and_goes_on_live_with_no_gap_and_none_twice() {
    let f = fixture();
    let edits = f.edits();
    (1..=5).for_each(|n| {
        edits.append(7, &by(n)).unwrap();
    });
    let mut tail = edits.tail(7, 2).unwrap();
    let mut next = || tail.next_within(SOON).unwrap().map(seq_of);
    assert_eq!([next(), next(), next()], [Some(3), Some(4), Some(5)]);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for n in 0..200 {
                edits.append(7, &by(n)).unwrap();
                edits.append(8, &by(n)).unwrap();
            }
        });
        for expected in 6..=205 {
            assert_eq!(next(), Some(expected));
        }
    });
    assert_eq!(tail.next_within(QUIET).unwrap(), None);
    f.db.tx(|tx| tx.with(&edits).append(7, &by(0))).unwrap();
    assert_eq!(tail.next_within(SOON).unwrap().map(seq_of), Some(206), "a transaction's");
}

// contract: SQL-72
#[test]
fn a_slow_reader_holds_its_place_and_reads_a_page_at_a_time() {
    let f = fixture();
    let edits = f.edits();
    let mut tail = edits.tail(7, 0).unwrap();
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                (0..320).for_each(|n| {
                    edits.append(7, &by(n)).unwrap();
                })
            });
        }
    });
    assert_eq!(tail.next_within(SOON).unwrap().map(seq_of), Some(1));
    assert_eq!(tail.ready.len(), PAGE_ENTRIES - 1, "a page, and the place after it");
    for expected in 2..=2560 {
        assert_eq!(tail.next_within(SOON).unwrap().map(seq_of), Some(expected));
    }
}

// contract: SQL-73
#[test]
fn compacting_puts_a_state_in_the_place_of_the_entries_and_a_reader_behind_begins_with_it() {
    let f = fixture();
    let edits = f.edits();
    assert_eq!(edits.compact(7, sum).unwrap(), Reset { seq: 0, state: None }, "nothing to compact");
    (1..=3).for_each(|n| {
        edits.append(7, &by(n)).unwrap();
    });
    let made = edits
        .compact(7, |state, entries| {
            edits.append(7, &by(100))?; // while the work runs: it stays
            sum(state, entries)
        })
        .unwrap();
    assert_eq!(made, Reset { seq: 3, state: Some(by(6)) });
    let page = edits.list(7, 10, 0).unwrap();
    assert_eq!((page.reset.clone(), numbers(&page)), (Some(made), vec![4]));
    assert_eq!(edits.list(7, 10, 3).unwrap().reset, None, "a reader that had them all");
    assert_eq!(edits.append(7, &by(5)).unwrap(), 5, "numbers go on");
    let mut tail = edits.tail(7, 1).unwrap();
    assert_eq!(tail.next_within(SOON).unwrap(), Some(Tailed::Reset(Reset { seq: 3, state: Some(by(6)) })));
    assert_eq!(tail.next_within(SOON).unwrap().map(seq_of), Some(4));
    assert_eq!(edits.compact(7, sum).unwrap(), Reset { seq: 5, state: Some(by(111)) }, "from the state before");
    f.db.expire_logs().unwrap();
    assert_eq!((f.rows("entries"), f.rows("states")), (0, 1));
    assert_eq!(edits.append(7, &by(1)).unwrap(), 6, "once the rows are out too");
}

// contract: SQL-73
#[test]
fn a_compaction_beaten_by_another_writes_nothing_and_one_that_fails_neither() {
    let f = fixture();
    let edits = f.edits();
    (1..=3).for_each(|n| {
        edits.append(7, &by(n)).unwrap();
    });
    let beaten = edits.compact(7, |state, entries| {
        edits.compact(7, sum)?;
        sum(state, entries)
    });
    assert_eq!(beaten.unwrap_err().kind(), crate::ErrorKind::Conflict);
    edits.append(7, &by(9)).unwrap();
    let failed = edits.compact(7, |_, _| Err::<Edit, _>(Error::invalid("no")));
    assert!(failed.is_err());
    let page = edits.list(7, 10, 0).unwrap();
    assert_eq!((page.reset.and_then(|reset| reset.state), page.items.len()), (Some(by(6)), 1));
}

// contract: SQL-73
#[test]
fn a_long_log_is_compacted_in_several_runs_and_ends_while_appends_go_on() {
    let f = fixture();
    let edits = f.edits();
    f.db.tx(|tx| (0..2500).try_for_each(|_| tx.with(&edits).append(7, &by(1)).map(|_| ()))).unwrap();
    let mut runs = Vec::new();
    let made = edits.compact(7, |state, entries| {
        runs.push(entries.len());
        edits.append(7, &by(1))?;
        sum(state, entries)
    });
    let made = made.unwrap();
    assert!((2500..=2503).contains(&made.seq), "{made:?}");
    assert_eq!(made.state, Some(by(made.seq as i64)));
    assert_eq!(runs.len(), 3, "{runs:?}");
}

// contract: SQL-74
// contract: SQL-78
#[test]
fn keep_drops_old_entries_says_so_to_a_reader_behind_and_gives_no_number_twice() {
    let f = fixture();
    let edits = f.db.log::<Edit>("edits").keep(2 * DAY).open().unwrap();
    (1..=3).for_each(|n| {
        edits.append(7, &by(n)).unwrap();
    });
    f.clock.advance(DAY);
    edits.append(7, &by(4)).unwrap();
    f.db.expire_logs().unwrap();
    assert_eq!(numbers(&edits.list(7, 10, 0).unwrap()), [1, 2, 3, 4]);
    f.clock.advance(DAY);
    f.db.expire_logs().unwrap();
    let page = edits.list(7, 10, 1).unwrap();
    assert_eq!((page.reset.clone(), numbers(&page)), (Some(Reset { seq: 3, state: None }), vec![4]));
    f.clock.advance(2 * DAY);
    f.db.expire_logs().unwrap();
    assert_eq!(f.rows("entries"), 0);
    assert_eq!(edits.append(7, &by(5)).unwrap(), 5);
    assert_eq!(edits.compact(7, sum).unwrap_err().kind(), crate::ErrorKind::Invalid);
    let forever = f.db.log::<Edit>("edits").open().unwrap();
    f.clock.advance(3 * DAY);
    f.db.expire_logs().unwrap();
    assert_eq!(forever.list(7, 10, 0).unwrap().items.len(), 0, "an open that says none changes nothing");
}

// contract: SQL-74
#[test]
fn a_number_past_the_newest_entry_begins_again_as_after_a_restored_backup() {
    let f = fixture();
    let edits = f.edits();
    edits.append(7, &by(1)).unwrap();
    let page = edits.list(7, 10, 40).unwrap();
    assert_eq!((page.reset.clone(), numbers(&page)), (Some(Reset { seq: 0, state: None }), vec![1]));
}

// contract: SQL-79
#[test]
fn a_deleted_key_keeps_no_row_and_a_reader_of_it_is_reset_even_one_that_held_everything() {
    let f = fixture();
    let edits = f.edits();
    (1..=4).for_each(|n| {
        edits.append(7, &by(n)).unwrap();
    });
    edits.append(8, &by(9)).unwrap();
    edits.compact(7, |state, entries| sum(state, entries[..2].to_vec())).unwrap();
    edits.append(7, &by(5)).unwrap();
    let (mut live, held) = (edits.tail(7, 5).unwrap(), edits.list(7, 10, 5).unwrap().newest);
    assert_eq!((live.next_within(QUIET).unwrap(), held), (None, 5));

    assert!(edits.delete(7).unwrap());
    assert_eq!((f.rows("entries"), f.rows("states"), f.rows("keys")), (1, 0, 2), "in that commit, with no upkeep");
    let gone = Reset { seq: 6, state: None };
    assert_eq!(live.next_within(SOON).unwrap(), Some(Tailed::Reset(gone.clone())), "it held every entry");
    assert_eq!(edits.append_if_seq(7, &by(6), 5).unwrap_err().kind(), crate::ErrorKind::Conflict);
    assert_eq!(edits.append(7, &by(6)).unwrap(), 7);
    assert_eq!(live.next_within(SOON).unwrap().map(seq_of), Some(7));
    for after in [0, 2, 5] {
        let page = edits.list(7, 10, after).unwrap();
        assert_eq!((page.reset.clone(), numbers(&page)), (Some(gone.clone()), vec![7]), "after {after}");
    }
    assert!(edits.delete(7).unwrap());
    assert!(!edits.delete(7).unwrap(), "nothing left, and no number taken");
    assert!(!edits.delete("never").unwrap());
    assert_eq!((edits.append(7, &by(1)).unwrap(), edits.list(8, 10, 0).unwrap().items.len()), (9, 1));
}

// contract: SQL-79
#[test]
fn a_delete_commits_with_its_row_or_not_at_all_and_beats_a_compaction_under_way() {
    let f = fixture();
    let edits = f.edits();
    f.exec("insert into orders (id, item) values (7, 'lamp')");
    edits.append(7, &by(1)).unwrap();
    let remove = |fails: bool| {
        f.db.tx(|tx| {
            tx.exec("delete from orders where id = 7")?;
            assert!(tx.with(&edits).delete(7)?);
            if fails { Err(Error::invalid("no")) } else { Ok(()) }
        })
    };
    assert!(remove(true).is_err());
    assert_eq!(edits.list(7, 10, 0).unwrap().items.len(), 1);
    let beaten = edits.compact(7, |state, entries| {
        remove(false)?;
        sum(state, entries)
    });
    assert_eq!(beaten.unwrap_err().kind(), crate::ErrorKind::Conflict, "what was deleted does not come back");
    assert_eq!((f.rows("entries"), f.rows("states")), (0, 0));
}

#[test]
fn a_dropped_log_is_gone_at_once_and_its_rows_at_upkeep() {
    let f = fixture();
    let edits = f.edits();
    (1..=3).for_each(|n| {
        edits.append(n, &by(n)).unwrap();
    });
    assert!(f.db.drop_log("edits").unwrap());
    assert!(!f.db.drop_log("edits").unwrap());
    assert_eq!(edits.append(1, &by(1)).unwrap_err().kind(), crate::ErrorKind::NotFound);
    assert_eq!(f.edits().append(1, &by(1)).unwrap(), 1, "another of its name");
    f.db.expire_logs().unwrap();
    assert_eq!((f.rows("entries"), f.rows("keys")), (1, 1));
}

// contract: SQL-72
#[test]
fn a_log_and_its_place_survive_a_restart_and_a_close_ends_its_readers() {
    let f = with(Options::default());
    let edits = f.edits();
    edits.append(7, &by(1)).unwrap();
    let mut tail = edits.tail(7, 1).unwrap();
    std::thread::scope(|scope| {
        let ended = scope.spawn(move || tail.next().is_none());
        while f.db.base().readers.waiting() == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        f.store.close().unwrap();
        assert!(ended.join().unwrap());
    });
    let store = Store::open(f.dir.path(), Options::default()).unwrap();
    let edits = store.database("app").open().unwrap().log::<Edit>("edits").open().unwrap();
    assert_eq!(edits.append(7, &by(2)).unwrap(), 2);
    assert_eq!(edits.tail(7, 1).unwrap().next_within(SOON).unwrap().map(seq_of), Some(2));
}

// contract: SQL-75
#[test]
fn another_process_s_appends_and_changes_reach_a_tail() {
    let f = with(Options::default());
    let (edits, orders) = (f.edits(), f.db.changes("orders").open().unwrap());
    edits.append(7, &by(1)).unwrap();
    let (mut tail, mut changes) = (edits.tail(7, 1).unwrap(), orders.tail(0).unwrap());
    assert_eq!(tail.next_within(QUIET).unwrap(), None);
    let beside = rusqlite::Connection::open(f.dir.path().join("sql/app.db")).unwrap();
    beside
        .execute_batch(
            "insert into _tinystore_log_entries (key, seq, at, value)
                select id, 2, 0, '{\"by\":2}' from _tinystore_log_keys where key = '7';
             insert into orders (id, item) values (1, 'lamp');",
        )
        .unwrap();
    assert_eq!(tail.next_within(SOON).unwrap().map(seq_of), Some(2));
    assert!(matches!(changes.next_within(SOON).unwrap(), Some(TableTailed::Change(change)) if change.seq == 1));
}

fn shown(page: &TableChangePage) -> Vec<(u64, &'static str, i64)> {
    page.items.iter().map(|change| (change.seq, change.op.name(), change.key.get().unwrap())).collect()
}

// contract: SQL-76
#[test]
fn a_tables_changes_are_every_row_written_in_the_order_of_the_commits() {
    let f = fixture();
    f.exec("insert into orders (id, item) values (1, 'before')");
    let orders = f.db.changes("ORDERS").open().unwrap();
    assert_eq!(orders.table(), "orders");
    let lines = f.db.changes("lines").open().unwrap();
    f.exec("insert into orders (id, item) values (2, 'lamp'), (3, 'desk')");
    f.exec("update orders set held = 1 where id = 2");
    f.exec("update orders set id = 30 where id = 3");
    f.exec("insert into lines values (10, 2)");
    f.exec("insert into orders (id, item) values (2, 'x') on conflict (id) do update set item = excluded.item");
    f.exec("delete from orders where id = 2");
    f.exec("update orders set held = 1 where id = 99");
    let page = orders.list(100, 0).unwrap();
    let expected = [
        (1, "insert", 2),
        (2, "insert", 3),
        (3, "update", 2),
        (4, "delete", 3),
        (5, "insert", 30),
        (6, "update", 2),
        (7, "delete", 2),
    ];
    assert_eq!(shown(&page), expected);
    assert_eq!((page.next, page.newest, page.reset), (None, 7, None));
    assert_eq!(shown(&lines.list(100, 0).unwrap()), [(1, "insert", 10), (2, "delete", 10)], "a cascade's");
    let refused: Result<()> = f.db.tx(|tx| {
        tx.exec("delete from orders")?;
        Err(Error::invalid("no"))
    });
    assert!(refused.is_err());
    assert_eq!(orders.list(100, 7).unwrap().items, [], "a rollback's");
}

// contract: SQL-76
#[test]
fn a_key_of_several_columns_keeps_every_value_s_kind() {
    let f = fixture();
    let seats = f.db.changes("seats").open().unwrap();
    f.exec("insert into seats values (7, 'it''s', x'00ff'), (1.5, x'0a', null), (-3, '[\"1\"]', null), (8, null, 1)");
    let keys: Vec<RowKeyValues> = seats.list(10, 0).unwrap().items.into_iter().map(|change| change.key.0).collect();
    let text = |text: &str| Value::Text(text.to_owned());
    assert_eq!(
        keys,
        [
            vec![Value::Integer(7), text("it's")],
            vec![Value::Real(1.5), Value::Blob(vec![10])],
            vec![Value::Integer(-3), text("[\"1\"]")],
            vec![Value::Integer(8), Value::Null],
        ]
    );
}
type RowKeyValues = Vec<Value>;

// contract: SQL-76
#[test]
fn a_tail_of_a_tables_changes_wakes_for_any_statement_and_not_for_another_table() {
    let f = fixture();
    let orders = f.db.changes("orders").open().unwrap();
    let mut tail = orders.tail(0).unwrap();
    f.exec("insert into seats values (1, 'A', null)");
    assert_eq!(tail.next_within(QUIET).unwrap(), None);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            f.exec("insert into orders (id, item) values (1, 'lamp')");
            f.db.tx(|tx| tx.exec("delete from orders")).unwrap();
        });
        let mut next = || match tail.next_within(SOON).unwrap() {
            Some(TableTailed::Change(change)) => (change.seq, change.op),
            other => panic!("{other:?}"),
        };
        assert_eq!([next(), next()], [(1, RowOp::Insert), (2, RowOp::Delete)]);
    });
}

// contract: SQL-77
#[test]
fn a_replace_is_one_insert_and_the_row_another_unique_value_removed_is_not_told() {
    let f = fixture();
    f.exec("insert into orders (id, item) values (1, 'lamp'), (2, 'desk')");
    let orders = f.db.changes("orders").open().unwrap();
    f.exec("replace into orders (id, item) values (1, 'chair')");
    f.exec("replace into orders (id, item) values (3, 'desk')");
    assert_eq!(shown(&orders.list(10, 0).unwrap()), [(1, "insert", 1), (2, "insert", 3)]);
    assert_eq!(f.db.all::<i64>("select id from orders order by id").unwrap(), [1, 3], "2 went without a word");
}

// contract: SQL-77
#[test]
fn a_table_rebuilt_by_a_migration_has_its_triggers_back_and_its_readers_begin_again() {
    let f = fixture();
    let orders = f.db.changes("orders").open().unwrap();
    f.exec("insert into orders (id, item) values (1, 'lamp')");
    let mut tail = orders.tail(1).unwrap();
    assert_eq!(tail.next_within(QUIET).unwrap(), None);
    let rebuilt = "create table new_orders (id integer primary key, item text, held integer, more text);
        insert into new_orders (id, item, held) select id, item, held from orders;
        drop table orders; alter table new_orders rename to orders;
        insert into orders (id, item) values (2, 'unseen');";
    f.store.database("app").migrations([("0001_orders.sql", SCHEMA), ("0002_more.sql", rebuilt)]).open().unwrap();
    assert_eq!(tail.next_within(SOON).unwrap(), Some(TableTailed::Reset { seq: 2 }), "without an open of its own");
    f.exec("delete from orders where id = 2");
    assert!(matches!(tail.next_within(SOON).unwrap(), Some(TableTailed::Change(change)) if change.seq == 3));
    assert_eq!(orders.list(10, 1).unwrap().reset, Some(2));
}

/// A table's index notes keys by triggers of its own, from the same module.
#[cfg(feature = "search")]
#[test]
fn a_table_with_an_index_and_a_log_of_its_changes_feeds_both_from_each_commit() {
    let f = fixture();
    let index = || f.db.search_index::<serde_json::Value>("found").table("orders").field("item", 1.0);
    let found = index().open().unwrap();
    let orders = f.db.changes("orders").open().unwrap();
    f.exec("insert into orders (id, item) values (1, 'lamp')");
    f.exec("update orders set item = 'desk' where id = 1");
    assert_eq!(found.search("desk").run().unwrap().hits.len(), 1);
    assert_eq!(shown(&orders.list(10, 0).unwrap()), [(1, "insert", 1), (2, "update", 1)]);
    assert!(f.db.drop_search_index("found").unwrap());
    f.exec("delete from orders");
    assert_eq!(orders.list(10, 2).unwrap().items.len(), 1, "one's drop leaves the other's triggers");
}

// contract: SQL-77
#[test]
fn a_dropped_log_of_changes_and_a_table_gone_leave_no_trigger_behind() {
    let f = fixture();
    let triggers = || f.db.scalar::<i64>("select count(*) from sqlite_schema where type = 'trigger'").unwrap();
    f.db.changes("orders").open().unwrap();
    f.db.changes("seats").open().unwrap();
    assert_eq!(triggers(), 6);
    assert!(f.db.drop_changes("Orders").unwrap());
    assert!(!f.db.drop_changes("orders").unwrap());
    assert_eq!(triggers(), 3);
    f.exec("insert into seats values (1, 'A', null)");
    f.exec("alter table seats rename to places");
    f.db.expire_logs().unwrap();
    assert_eq!((triggers(), f.rows("entries")), (0, 0));
    assert_eq!(
        f.db.changes("gone").open().unwrap_err().to_string(),
        "sql app: changes of gone: the database has no table gone: invalid"
    );
    f.exec("create table bare (a)");
    let refused = f.db.changes("bare").open().unwrap_err();
    assert!(refused.to_string().contains("no primary key"), "{refused}");
}

// contract: SQL-78
#[test]
fn a_tables_changes_are_kept_for_their_time_by_the_stores_clock() {
    let f = fixture();
    let orders = f.db.changes("orders").keep(10 * DAY).open().unwrap();
    f.exec("insert into orders (id, item) values (1, 'lamp')");
    f.db.expire_logs().unwrap();
    f.clock.advance(5 * DAY);
    f.exec("insert into orders (id, item) values (2, 'desk')");
    f.db.expire_logs().unwrap();
    f.clock.advance(5 * DAY - Duration::from_secs(1));
    f.db.expire_logs().unwrap();
    assert_eq!(orders.list(10, 0).unwrap().items.len(), 2);
    f.clock.advance(Duration::from_secs(1));
    f.db.expire_logs().unwrap();
    let page = orders.list(10, 0).unwrap();
    assert_eq!((page.reset, shown(&page)), (Some(1), vec![(2, "insert", 2)]));
    f.clock.advance(5 * DAY);
    f.db.expire_logs().unwrap();
    assert_eq!((f.rows("entries"), f.rows("marks")), (0, 0));
    f.exec("delete from orders where id = 1");
    assert_eq!(shown(&orders.list(10, 2).unwrap()), [(3, "delete", 1)]);
}

/// The frames of the write-ahead log that `calls` of `call` add, each a page
/// of 4 KiB that the commit's sync waits for.
fn frames(f: &Fixture, calls: u64, mut call: impl FnMut(u64)) -> f64 {
    let wal = f.dir.path().join("sql/app.db-wal");
    let size = || std::fs::metadata(&wal).unwrap().len();
    let before = size();
    (0..calls).for_each(&mut call);
    (size() - before) as f64 / 4120.0 / calls as f64
}

#[test]
fn an_append_writes_one_page_and_a_followed_insert_one_more_than_a_plain_one() {
    let f = fixture();
    let edits = f.edits();
    edits.append(3, &by(0)).unwrap();
    let appended = frames(&f, 200, |_| {
        edits.append(3, &by(1)).unwrap();
    });
    let insert = |n: u64| {
        f.db.exec(sql!("insert into lines (of_order) values (?)", n as i64)).unwrap();
    };
    f.exec("insert into orders (id, item) select value, value from json_each('[0,1,2,3,4,5,6,7,8,9]')");
    let plain = frames(&f, 200, |n| insert(n % 10));
    f.db.changes("lines").open().unwrap();
    let followed = frames(&f, 200, |n| insert(n % 10));
    assert!(appended < 1.2, "{appended} pages an append");
    assert!(followed - plain < 1.2, "{plain} pages an insert, {followed} with its change");
}

/// What an append costs, and what a log of its changes adds to an insert:
/// cargo test --release -p tinystore --lib log_costs -- --ignored --nocapture
#[test]
#[ignore = "a timing, run by hand"]
fn log_costs() {
    const ROWS: usize = 20_000;
    let insert = |f: &Fixture, from: usize| {
        let began = Instant::now();
        f.db.tx(|tx| {
            (from..from + ROWS).try_for_each(|n| {
                tx.exec(sql!("insert into orders (id, item) values (?, ?)", n as i64, n.to_string())).map(drop)
            })
        })
        .unwrap();
        began.elapsed().as_secs_f64() * 1e6 / ROWS as f64
    };
    let mut plain = Vec::new();
    let mut followed = Vec::new();
    for _ in 0..5 {
        plain.push(insert(&fixture(), 0));
        let f = fixture();
        f.db.changes("orders").open().unwrap();
        followed.push(insert(&f, 0));
    }
    plain.sort_by(f64::total_cmp);
    followed.sort_by(f64::total_cmp);
    println!("an insert in a transaction: {:.2} us, with a log of its changes {:.2} us", plain[2], followed[2]);
    let f = fixture();
    let edits = f.edits();
    let began = Instant::now();
    (0..2000).for_each(|n| {
        edits.append(3, &by(n)).unwrap();
    });
    println!("2000 appends one after another: {:.0} us each", began.elapsed().as_secs_f64() * 1e6 / 2000.0);
}
