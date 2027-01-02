use crate::pipe::fixture::{Client, answered};
use crate::wire::codec::{Cell, Message};
use crate::wire::frame::{Frame, Kind};
use crate::wire::protocol::{
    Empty, Handle, Hello, SqlDone, SqlHistory, SqlMigration, SqlOpen, SqlRowChanges, SqlStatement, SqlTrack,
    SqlTracked, SqlTxAnswer, SqlTxCall, SqlTxOpen, SqlUndo, SqlUndoId, SqlUndoable, SqlUndone, method,
};

const TASKS: &str = "create table tasks (id integer primary key, title text, version integer not null default 0);
    create table tasks_past (id integer, title text, version integer, changed_at integer, primary key (id, version));
    insert into tasks (id, title) values (1, 'Read'), (2, 'Write')";

fn open(client: &mut Client) -> u64 {
    let migration = SqlMigration { name: "0001_tasks.sql".to_owned(), sql: TASKS.to_owned() };
    let open = SqlOpen { name: "app".to_owned(), migrations: Some(vec![migration]), ..SqlOpen::default() };
    client.call::<Handle>(method::SQL_OPEN, &open).unwrap().handle
}

fn begin(client: &mut Client, handle: u64, preview: bool) -> u32 {
    let stream = client.open_stream(method::SQL_TX, &SqlTxOpen { handle, preview });
    let begun = client.next_on(stream);
    assert_eq!((begun.kind, begun.flags), (Kind::Response, 0), "{:?}", answered::<Empty>(&begun));
    stream
}

/// Sends a call of a transaction and reads its answers, as many as say more.
fn call(client: &mut Client, stream: u32, call: SqlTxCall) -> Vec<SqlTxAnswer> {
    client.write(Frame::new(Kind::Data, stream, call.encode()));
    let mut answers = vec![SqlTxAnswer::decode(&client.next_on(stream).body).unwrap()];
    while answers.last().unwrap().more {
        answers.push(SqlTxAnswer::decode(&client.next_on(stream).body).unwrap());
    }
    answers
}

fn nested(client: &mut Client, stream: u32, called: u16, request: &impl Message) -> Vec<SqlTxAnswer> {
    let (method, body) = (Some(u64::from(called)), Some(request.encode()));
    call(client, stream, SqlTxCall { want: "call".to_owned(), method, body, ..SqlTxCall::default() })
}

fn exec(client: &mut Client, stream: u32, text: &str) {
    let asked = SqlTxCall { want: "exec".to_owned(), text: text.to_owned(), ..SqlTxCall::default() };
    assert!(call(client, stream, asked)[0].failure.is_none());
}

fn commit(client: &mut Client, stream: u32) {
    let last = SqlTxCall { commit: true, ..SqlTxCall::default() };
    client.write(Frame::new(Kind::Data, stream, last.encode()).ending());
    answered::<Empty>(&client.next_on(stream)).unwrap();
}

// contract: SQL-60, SQL-63, SQL-65
#[test]
fn a_transaction_is_taken_back_by_the_id_it_answered_and_its_versions_go_up() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = open(&mut client);
    let history = SqlHistory {
        table: "tasks".to_owned(),
        history: "tasks_past".to_owned(),
        version: "version".to_owned(),
        ..SqlHistory::default()
    };
    let tasks = SqlTracked { table: "tasks".to_owned(), version: "version".to_owned(), history: Some(history) };
    client.call::<Empty>(method::SQL_TRACK, &SqlTrack { handle, tables: vec![tasks] }).unwrap();

    let stream = begin(&mut client, handle, false);
    let id = nested(&mut client, stream, method::SQL_UNDOABLE, &SqlUndoable { keep: 60_000 }).remove(0);
    let undo = SqlUndoId::decode(&id.body.unwrap()).unwrap().undo;
    exec(&mut client, stream, "update tasks set title = 'Done: ' || title");
    let refused = nested(&mut client, stream, method::SQL_PREVIEW, &Empty {}).remove(0).failure.unwrap();
    assert_eq!(refused.code, "invalid");
    commit(&mut client, stream);

    let theirs = SqlStatement {
        handle,
        text: "update tasks set title = 'Mine' where id = 2".to_owned(),
        ..SqlStatement::default()
    };
    client.call::<SqlDone>(method::SQL_EXEC, &theirs).unwrap();
    let asked = SqlUndo { handle, undo, if_unchanged: true };
    assert_eq!(client.call::<SqlUndone>(method::SQL_UNDO, &asked).unwrap_err().code, "conflict");
    let back: SqlUndone = client.call(method::SQL_UNDO, &SqlUndo { if_unchanged: false, ..asked.clone() }).unwrap();
    assert_eq!((back.undone, back.redo.is_some()), (1, true));
    assert_eq!((&back.skipped[0].key, &back.skipped[0].columns), (&vec![Cell::Int(2)], &vec!["title".to_owned()]));
    let again: SqlUndone = client.call(method::SQL_UNDO, &SqlUndo { if_unchanged: false, ..asked.clone() }).unwrap();
    assert_eq!(again, SqlUndone::default());
    let never = SqlUndo { undo: "never".to_owned(), ..asked };
    assert_eq!(client.call::<SqlUndone>(method::SQL_UNDO, &never).unwrap_err().code, "not_found");

    let version = SqlStatement {
        handle,
        text: "update tasks set title = 'x' where id = 1 and version = 2".to_owned(),
        ..SqlStatement::default()
    };
    assert_eq!(client.call::<SqlDone>(method::SQL_EXEC, &version).unwrap().changes, 1, "raised twice, never back");
}

// contract: SQL-66
#[test]
fn a_preview_answers_what_it_changed_in_parts_and_never_commits() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::connect(dir.path());
    client.greet(Hello { protocol: 1, stream_credit: Some(64 << 10), ..Hello::default() }).unwrap();
    let handle = open(&mut client);
    let stream = begin(&mut client, handle, true);
    exec(&mut client, stream, "delete from tasks where id = 1");
    exec(&mut client, stream, "update tasks set title = 'On' where id = 2");
    let many = "with recursive ids (id) as (select 10 union all select id + 1 from ids where id < 309)
        insert into tasks (id, title) select id, 'a task of this length, a hundred and some bytes of it, or so' from ids";
    exec(&mut client, stream, many);
    let answers = nested(&mut client, stream, method::SQL_PREVIEW, &Empty {});
    assert!(answers.len() > 1, "the changes do not fit one answer");
    let parts = answers.iter().map(|answer| SqlRowChanges::decode(answer.body.as_ref().unwrap()).unwrap());
    let changes: Vec<_> = parts.flat_map(|part| part.changes).collect();
    assert_eq!(changes.len(), 302);
    assert_eq!((changes[0].op.as_str(), &changes[0].after, changes[0].columns.len()), ("delete", &None, 3));
    let (on, was) = (vec![Cell::Str("On".to_owned())], vec![Cell::Str("Write".to_owned())]);
    assert_eq!(
        (&changes[1].columns, &changes[1].before, &changes[1].after),
        (&vec!["title".to_owned()], &Some(was), &Some(on))
    );
    assert_eq!((changes[2].op.as_str(), &changes[2].before), ("insert", &None));
    commit(&mut client, stream);
    let gone = SqlStatement { handle, text: "delete from tasks".to_owned(), ..SqlStatement::default() };
    assert_eq!(client.call::<SqlDone>(method::SQL_EXEC, &gone).unwrap().changes, 2);
    let outside = client.call::<SqlRowChanges>(method::SQL_PREVIEW, &Empty {}).unwrap_err();
    assert_eq!(outside.code, "invalid");
}
