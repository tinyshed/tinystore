use crate::pipe::fixture::Client;
use crate::wire::protocol::{
    Empty, Handle, SqlDone, SqlDropFork, SqlFork, SqlMigration, SqlOpen, SqlStatement, method,
};

fn opened(client: &mut Client, open: &SqlOpen) -> Result<u64, String> {
    client.call::<Handle>(method::SQL_OPEN, open).map(|open| open.handle).map_err(|failure| failure.code)
}

fn exec(client: &mut Client, handle: u64, text: &str) -> Result<u64, String> {
    let statement = SqlStatement { handle, text: text.to_owned(), ..SqlStatement::default() };
    client.call::<SqlDone>(method::SQL_EXEC, &statement).map(|done| done.changes).map_err(|failure| failure.code)
}

// contract: SQL-90, SQL-91
#[test]
fn a_fork_answers_by_its_own_handle_and_opens_again_as_a_fork_only_while_it_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let pages = "create table pages (id integer primary key); insert into pages values (1), (2)";
    let migration = SqlMigration { name: "0001_pages.sql".to_owned(), sql: pages.to_owned() };
    let open = SqlOpen { name: "app".to_owned(), migrations: Some(vec![migration]), ..SqlOpen::default() };
    let app = opened(&mut client, &open).unwrap();

    let asked = SqlFork { handle: app, name: "trial".to_owned(), ttl: Some(60_000), ..SqlFork::default() };
    let trial = client.call::<Handle>(method::SQL_FORK, &asked).unwrap().handle;
    assert_eq!(exec(&mut client, trial, "delete from pages"), Ok(2));
    assert_eq!(exec(&mut client, app, "delete from pages where id = 1"), Ok(1));
    let refused = client.call::<Handle>(method::SQL_FORK, &asked).unwrap_err();
    assert_eq!(refused.code, "conflict", "{}", refused.message);

    let again = SqlOpen { name: "trial".to_owned(), backup: Some(false), fork: true, ..SqlOpen::default() };
    let same = opened(&mut client, &again).unwrap();
    client.call::<Empty>(method::SQL_FORK_DROP, &SqlDropFork { handle: trial }).unwrap();
    assert_eq!(exec(&mut client, same, "delete from pages"), Err("closed".to_owned()));
    assert_eq!(opened(&mut client, &again), Err("not_found".to_owned()));
    assert!(!dir.path().join("local").join("trial.db").exists(), "none is made in its place");
    let no_fork = client.call::<Empty>(method::SQL_FORK_DROP, &SqlDropFork { handle: app }).unwrap_err();
    assert_eq!(no_fork.code, "invalid", "{}", no_fork.message);
}
