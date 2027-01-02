use super::entry_parts;
use crate::pipe::fixture::{Client, answered};
use crate::sql::{RawEntry, RawPage, RawReset, Value};
use crate::wire::codec::{Cell, Message};
use crate::wire::frame::{Frame, Kind};
use crate::wire::protocol::{
    Empty, Handle, SqlDone, SqlDropped, SqlLogAppend, SqlLogAppended, SqlLogCompact, SqlLogDelete, SqlLogDrop,
    SqlLogOpen, SqlLogPage, SqlLogRead, SqlLogReset, SqlMigration, SqlOpen, SqlStatement, SqlTableChanges,
    SqlTableFollow, SqlTableRead, SqlTableUnfollow, SqlTxAnswer, SqlTxCall, SqlTxOpen, method,
};

/// A database's handle, and its log's.
fn open(client: &mut Client) -> (u64, u64) {
    let sql = "create table orders (id integer primary key, item text)".to_owned();
    let migration = SqlMigration { name: "0001_orders.sql".to_owned(), sql };
    let open = SqlOpen { name: "app".to_owned(), migrations: Some(vec![migration]), ..SqlOpen::default() };
    let handle = client.call::<Handle>(method::SQL_OPEN, &open).unwrap().handle;
    let log = SqlLogOpen { handle, log: "edits".to_owned(), keep: None };
    (handle, client.call::<Handle>(method::SQL_LOG_OPEN, &log).unwrap().handle)
}

fn append(log: u64, value: Cell) -> SqlLogAppend {
    SqlLogAppend { log, key: "7".to_owned(), value: Some(value), if_seq: None }
}

fn json(text: &str) -> Cell {
    Cell::Str(text.to_owned())
}

fn appended(client: &mut Client, asked: &SqlLogAppend) -> u64 {
    client.call::<SqlLogAppended>(method::SQL_LOG_APPEND, asked).unwrap().seq
}

fn after(log: u64, after: u64) -> SqlLogRead {
    SqlLogRead { log, key: "7".to_owned(), after, limit: 100 }
}

fn start(client: &mut Client, called: u16, asked: &impl Message) -> u32 {
    let stream = client.start(called, asked);
    let begun = client.next_on(stream);
    assert_eq!((begun.kind, begun.flags), (Kind::Response, 0), "{:?}", answered::<Empty>(&begun));
    stream
}

fn next<M: Message>(client: &mut Client, stream: u32) -> M {
    let frame = client.next_on(stream);
    assert_eq!((frame.kind, frame.flags), (Kind::Data, 0), "a page, the stream open");
    let taken = u32::try_from(frame.body.len()).unwrap();
    client.write(Frame::new(Kind::Credit, stream, taken.to_le_bytes().to_vec()));
    M::decode(&frame.body).unwrap()
}

fn numbers(page: &SqlLogPage) -> Vec<u64> {
    page.entries.iter().map(|entry| entry.seq).collect()
}

// contract: SQL-70
// contract: SQL-71
#[test]
fn an_append_answers_its_number_and_refuses_a_number_somebody_passed() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let (_, log) = open(&mut client);
    assert_eq!(appended(&mut client, &append(log, json("{\"by\":1}"))), 1);
    assert_eq!(appended(&mut client, &append(log, Cell::Bin(vec![0, 255]))), 2);
    assert_eq!(appended(&mut client, &append(log, Cell::Bin(Vec::new()))), 3);
    let late = SqlLogAppend { if_seq: Some(1), ..append(log, json("1")) };
    assert_eq!(client.call::<SqlLogAppended>(method::SQL_LOG_APPEND, &late).unwrap_err().code, "conflict");
    for refused in [json("{not json"), Cell::Int(7), Cell::Nil] {
        let refused = append(log, refused);
        assert_eq!(client.call::<SqlLogAppended>(method::SQL_LOG_APPEND, &refused).unwrap_err().code, "invalid");
    }
    let page: SqlLogPage = client.call(method::SQL_LOG_LIST, &after(log, 0)).unwrap();
    let values: Vec<Cell> = page.entries.into_iter().filter_map(|entry| entry.value).collect();
    let expected = vec![json("{\"by\":1}"), Cell::Bin(vec![0, 255]), Cell::Bin(Vec::new())];
    assert_eq!((values, page.next, page.newest), (expected, None, 3));
}

// contract: SQL-72
#[test]
fn a_tail_gives_the_rows_then_each_commit_and_the_next_once_the_last_was_given_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let (handle, log) = open(&mut client);
    (1..=3).for_each(|n| assert_eq!(appended(&mut client, &append(log, json("0"))), n));
    let stream = start(&mut client, method::SQL_LOG_TAIL, &after(log, 1));
    assert_eq!(numbers(&next(&mut client, stream)), [2, 3]);
    appended(&mut client, &append(log, json("0")));
    assert_eq!(numbers(&next(&mut client, stream)), [4]);

    let tx = start(&mut client, method::SQL_TX, &SqlTxOpen { handle, preview: false });
    let call = SqlTxCall {
        want: "call".to_owned(),
        method: Some(u64::from(method::SQL_LOG_APPEND)),
        body: Some(append(log, json("0")).encode()),
        ..SqlTxCall::default()
    };
    client.write(Frame::new(Kind::Data, tx, call.encode()));
    let answer = loop {
        let frame = client.next_on(tx);
        if frame.kind == Kind::Data {
            break SqlTxAnswer::decode(&frame.body).unwrap();
        }
    };
    assert_eq!(SqlLogAppended::decode(&answer.body.unwrap()).unwrap().seq, 5);
    let commit = SqlTxCall { commit: true, ..SqlTxCall::default() };
    client.write(Frame::new(Kind::Data, tx, commit.encode()).ending());
    assert_eq!(numbers(&next(&mut client, stream)), [5]);
}

// contract: SQL-73
#[test]
fn a_reader_behind_a_compaction_is_given_the_state_and_a_second_one_conflicts() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let (_, log) = open(&mut client);
    (1..=3).for_each(|n| assert_eq!(appended(&mut client, &append(log, json("0"))), n));
    let compact = SqlLogCompact { log, key: "7".to_owned(), began: 0, through: 2, state: Some(Cell::Bin(vec![1, 2])) };
    client.call::<Empty>(method::SQL_LOG_COMPACT, &compact).unwrap();
    assert_eq!(client.call::<Empty>(method::SQL_LOG_COMPACT, &compact).unwrap_err().code, "conflict");
    let stream = start(&mut client, method::SQL_LOG_TAIL, &after(log, 0));
    let page: SqlLogPage = next(&mut client, stream);
    assert_eq!(page.reset, Some(SqlLogReset { seq: 2, state: Some(vec![1, 2]), bytes: true }));
    assert_eq!(numbers(&page), [3]);
}

// contract: SQL-73
#[test]
fn a_state_and_entries_past_one_message_go_in_parts_that_join_to_what_they_were() {
    let state: Vec<u8> = (0..2500u32).map(|n| n as u8).collect();
    let entry = |seq| RawEntry { seq, at: 1, op: None, value: Value::Blob(vec![7; 400]) };
    let page = RawPage {
        reset: Some(RawReset { seq: 2, state: Some(Value::Blob(state.clone())) }),
        entries: (3..8).map(entry).collect(),
        newest: 7,
        ..RawPage::default()
    };
    let parts = entry_parts(page, 1000).unwrap();
    assert!(parts.iter().all(|part| part.len() <= 1000), "{:?}", parts.iter().map(Vec::len).collect::<Vec<_>>());
    let parts: Vec<SqlLogPage> = parts.iter().map(|part| SqlLogPage::decode(part).unwrap()).collect();
    let pieces = parts.iter().filter_map(|part| part.reset.clone()?.state);
    assert_eq!(pieces.collect::<Vec<_>>().concat(), state);
    assert_eq!(parts.iter().flat_map(numbers).collect::<Vec<_>>(), [3, 4, 5, 6, 7]);
    let first_entry = parts.iter().position(|part| !part.entries.is_empty()).unwrap();
    assert!(
        parts
            .iter()
            .enumerate()
            .all(|(at, part)| part.more == (at < parts.iter().rposition(|part| part.reset.is_some()).unwrap()))
    );
    assert!(first_entry > 0);
    let refused = entry_parts(RawPage { entries: vec![entry(1)], ..RawPage::default() }, 300).unwrap_err();
    assert_eq!(refused.fact("limit"), Some("row bytes"));
}

// contract: SQL-79
#[test]
fn a_delete_answers_whether_there_was_anything_and_resets_a_tail_that_had_it_all() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let (_, log) = open(&mut client);
    appended(&mut client, &append(log, json("0")));
    let stream = start(&mut client, method::SQL_LOG_TAIL, &after(log, 1));
    let delete = SqlLogDelete { log, key: "7".to_owned() };
    assert!(client.call::<SqlDropped>(method::SQL_LOG_DELETE, &delete).unwrap().dropped);
    let page: SqlLogPage = next(&mut client, stream);
    assert_eq!(page.reset, Some(SqlLogReset { seq: 2, state: None, bytes: false }));
    assert!(!client.call::<SqlDropped>(method::SQL_LOG_DELETE, &delete).unwrap().dropped);
}

// contract: SQL-76
#[test]
fn a_followed_tables_changes_come_as_a_page_and_as_a_tail() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let (handle, log) = open(&mut client);
    let follow = SqlTableFollow { handle, table: "Orders".to_owned(), keep: Some(60_000) };
    let changes = client.call::<Handle>(method::SQL_TABLE_FOLLOW, &follow).unwrap().handle;
    let exec = |client: &mut Client, text: &str| {
        let statement = SqlStatement { handle, text: text.to_owned(), ..SqlStatement::default() };
        client.call::<SqlDone>(method::SQL_EXEC, &statement).unwrap();
    };
    let read = SqlTableRead { changes, after: 0, limit: 10 };
    let stream = start(&mut client, method::SQL_TABLE_TAIL, &read);
    exec(&mut client, "insert into orders values (7, 'lamp')");
    let page: SqlTableChanges = next(&mut client, stream);
    assert_eq!((page.changes[0].op.as_str(), &page.changes[0].key), ("insert", &vec![Cell::Int(7)]));
    exec(&mut client, "delete from orders");
    let page: SqlTableChanges = next(&mut client, stream);
    assert_eq!((page.changes[0].seq, page.changes[0].op.as_str()), (2, "delete"));
    let listed: SqlTableChanges = client.call(method::SQL_TABLE_CHANGES, &read).unwrap();
    assert_eq!((listed.changes.len(), listed.newest, listed.reset), (2, 2, None));
    let unfollow = SqlTableUnfollow { handle, table: "orders".to_owned() };
    assert!(client.call::<SqlDropped>(method::SQL_TABLE_UNFOLLOW, &unfollow).unwrap().dropped);
    let drop = SqlLogDrop { handle, log: "edits".to_owned() };
    assert!(client.call::<SqlDropped>(method::SQL_LOG_DROP, &drop).unwrap().dropped);
    assert_eq!(client.call::<SqlLogPage>(method::SQL_LOG_LIST, &after(log, 0)).unwrap_err().code, "not_found");
}
