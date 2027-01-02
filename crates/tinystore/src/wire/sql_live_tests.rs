use crate::pipe::fixture::{Client, answered};
use crate::wire::codec::{Cell, Message};
use crate::wire::frame::{Frame, Kind};
use crate::wire::protocol::{
    Empty, Handle, SqlChange, SqlChanges, SqlCurrent, SqlDone, SqlExpect, SqlLive, SqlMigration, SqlOpen, SqlSeen,
    SqlStatement, SqlTxAnswer, SqlTxCall, SqlTxOpen, method,
};

const PAGES: &str = "create table pages (id integer primary key, title text not null);
    insert into pages values (1, 'Intro'), (2, 'Limits')";
const TREE: &str = "select id, title from pages order by id";

fn open(client: &mut Client) -> u64 {
    let migration = SqlMigration { name: "0001_pages.sql".to_owned(), sql: PAGES.to_owned() };
    let open = SqlOpen { name: "app".to_owned(), migrations: Some(vec![migration]), ..SqlOpen::default() };
    client.call::<Handle>(method::SQL_OPEN, &open).unwrap().handle
}

fn exec(client: &mut Client, handle: u64, sql: &str) {
    let statement = SqlStatement { handle, text: sql.to_owned(), ..SqlStatement::default() };
    client.call::<SqlDone>(method::SQL_EXEC, &statement).unwrap();
}

fn live(handle: u64, tag: &str) -> SqlLive {
    SqlLive { handle, text: TREE.to_owned(), values: Vec::new(), tag: tag.to_owned() }
}

fn by_id(handle: u64, since: Option<&str>) -> SqlChanges {
    let key = vec!["id".to_owned()];
    SqlChanges { handle, text: TREE.to_owned(), key, since: since.map(str::to_owned), ..SqlChanges::default() }
}

fn changes(client: &mut Client, asked: &SqlChanges) -> u32 {
    let stream = client.start(method::SQL_LIVE_CHANGES, asked);
    let begun = client.next_on(stream);
    assert_eq!((begun.kind, begun.flags), (Kind::Response, 0), "{:?}", answered::<Empty>(&begun));
    stream
}

/// The next change, its bytes given back: the client asks for the one after.
fn next(client: &mut Client, stream: u32) -> SqlChange {
    let frame = client.next_on(stream);
    assert_eq!((frame.kind, frame.flags), (Kind::Data, 0), "a change, the stream open");
    give_back(client, stream, &frame);
    SqlChange::decode(&frame.body).unwrap()
}

fn give_back(client: &mut Client, stream: u32, frame: &Frame) {
    let taken = u32::try_from(frame.body.len()).unwrap();
    client.write(Frame::new(Kind::Credit, stream, taken.to_le_bytes().to_vec()));
}

fn row(id: i64, title: &str) -> Vec<Cell> {
    vec![Cell::Int(id), Cell::Str(title.to_owned())]
}

// contract: SQL-33
#[test]
fn a_read_answers_its_rows_with_a_tag_that_says_later_whether_they_stand() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = open(&mut client);
    let seen: SqlSeen = client.call(method::SQL_LIVE_READ, &live(handle, "")).unwrap();
    assert_eq!((seen.rows.rows, seen.tag.len()), (vec![row(1, "Intro"), row(2, "Limits")], 32));
    let same = |client: &mut Client| {
        client.call::<SqlCurrent>(method::SQL_LIVE_CURRENT, &live(handle, &seen.tag)).unwrap().same
    };
    assert!(same(&mut client));
    exec(&mut client, handle, "update pages set title = 'Start' where id = 1");
    assert!(!same(&mut client));
    let writes = SqlLive { text: "delete from pages returning id".to_owned(), ..live(handle, "") };
    assert_eq!(client.call::<SqlSeen>(method::SQL_LIVE_READ, &writes).unwrap_err().code, "invalid");
}

// contract: SQL-34
#[test]
fn a_change_comes_once_the_client_gave_back_the_one_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = open(&mut client);
    let stream = changes(&mut client, &by_id(handle, None));
    let first = client.next_on(stream);
    let whole = SqlChange::decode(&first.body).unwrap();
    assert_eq!((whole.reset, whole.added.len(), whole.columns), (true, 2, vec!["id".to_owned(), "title".to_owned()]));

    // none of these is sent alone: the client holds the first change still
    exec(&mut client, handle, "insert into pages values (3, 'New')");
    exec(&mut client, handle, "update pages set title = 'Start' where id = 1");
    exec(&mut client, handle, "delete from pages where id = 2");
    give_back(&mut client, stream, &first);
    let moved = next(&mut client, stream);
    assert!(!moved.reset && !moved.more);
    assert_eq!(
        (moved.added, moved.changed, moved.gone),
        (vec![row(3, "New")], vec![row(1, "Start")], vec![vec![Cell::Int(2)]])
    );

    client.write(Frame::new(Kind::Cancel, stream, Vec::new()));
    assert_eq!(answered::<Empty>(&client.next_on(stream)).unwrap_err().code, "cancelled");
    assert_eq!(client.pipe.streams(), 0);
}

// contract: SQL-34
#[test]
fn a_client_goes_on_from_its_tag_and_a_change_past_one_message_goes_in_parts() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = open(&mut client);
    let seen: SqlSeen = client.call(method::SQL_LIVE_READ, &live(handle, "")).unwrap();
    let stream = changes(&mut client, &by_id(handle, Some(&seen.tag)));
    // long enough for the query to have run once
    assert!(client.silent_on(stream, std::time::Duration::from_millis(300)), "the answer it holds stands");
    exec(
        &mut client,
        handle,
        "with recursive n(i) as (select 10 union all select i + 1 from n where i < 3009)
         insert into pages select i, hex(zeroblob(1000)) from n",
    );
    let (mut added, mut parts) = (0, 0);
    loop {
        let part = next(&mut client, stream);
        assert!(!part.reset, "the answer it held stood: nothing came before this");
        assert_eq!((part.columns.is_empty(), part.tag.is_empty()), (parts > 0, part.more));
        added += part.added.len();
        parts += 1;
        if !part.more {
            break;
        }
    }
    assert_eq!(added, 3000);
    assert!(parts > 1, "six megabytes in one message");
}

// contract: SQL-35
#[test]
fn a_tables_primary_key_is_found_and_changes_without_a_key_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = open(&mut client);
    let of_table = SqlChanges { key: Vec::new(), table: "pages".to_owned(), ..by_id(handle, None) };
    let stream = changes(&mut client, &of_table);
    assert_eq!(next(&mut client, stream).added.len(), 2);
    let keyless = SqlChanges { table: String::new(), ..of_table };
    let refused = client.call::<Empty>(method::SQL_LIVE_CHANGES, &keyless).unwrap_err();
    assert_eq!(refused.code, "invalid");
    assert!(refused.message.contains("key"), "{}", refused.message);
}

// contract: SQL-36
#[test]
fn a_transaction_expects_an_answer_by_its_tag_and_nothing_outside_one_does() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = open(&mut client);
    let seen: SqlSeen = client.call(method::SQL_LIVE_READ, &live(handle, "")).unwrap();
    let expect = SqlExpect { text: TREE.to_owned(), values: Vec::new(), tag: seen.tag };
    assert_eq!(client.call::<Empty>(method::SQL_LIVE_EXPECT, &expect).unwrap_err().code, "invalid");

    let stream = client.open_stream(method::SQL_TX, &SqlTxOpen { handle, preview: false });
    client.next_on(stream);
    let mut ask = |call: SqlTxCall| {
        client.write(Frame::new(Kind::Data, stream, call.encode()));
        SqlTxAnswer::decode(&client.next_on(stream).body).unwrap()
    };
    let expecting = || SqlTxCall {
        want: "call".to_owned(),
        method: Some(u64::from(method::SQL_LIVE_EXPECT)),
        body: Some(expect.encode()),
        ..SqlTxCall::default()
    };
    assert_eq!(ask(expecting()).failure, None);
    let text = "delete from pages where id = 1".to_owned();
    ask(SqlTxCall { text, want: "exec".to_owned(), ..SqlTxCall::default() });
    assert_eq!(ask(expecting()).failure.unwrap().code, "conflict", "it sees the transaction's own write");
}

// contract: SQL-32, SEC-01
#[test]
fn a_read_connection_follows_what_the_program_writes_and_asks_nothing_that_writes() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::Store::open(dir.path(), crate::Options::default()).unwrap();
    store.database("app").migrations([("0001_pages.sql", PAGES)]).open().unwrap();
    store.close().unwrap();

    // the reader opens the file first, through a file of its own, which the program's writes reach at a look a second
    let store = crate::Store::open(dir.path(), crate::Options::default()).unwrap();
    let mut reader = Client::admitted(&store, crate::pipe::Capability::Read);
    let open = SqlOpen { name: "app".to_owned(), ..SqlOpen::default() };
    let handle = reader.call::<Handle>(method::SQL_OPEN, &open).unwrap().handle;
    let stream = changes(&mut reader, &by_id(handle, None));
    assert!(next(&mut reader, stream).reset);
    let db = store.database("app").open().unwrap();
    db.exec("insert into pages values (3, 'New')").unwrap();
    assert_eq!(next(&mut reader, stream).added, [row(3, "New")]);

    for text in ["delete from pages returning id", "pragma user_version"] {
        let asked = SqlLive { text: text.to_owned(), ..live(handle, "") };
        let refused = reader.call::<SqlSeen>(method::SQL_LIVE_READ, &asked).unwrap_err();
        assert_eq!(refused.code, "permission", "{text}: {}", refused.message);
    }
}
