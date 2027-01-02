use rusqlite::Connection;

use super::*;
use crate::sqlite::{Config, File};

fn notes(key: ByKey<'_>) -> Notes {
    let (new, old) = (key.read_of("new."), key.read_of("old."));
    Notes {
        insert: format!("insert into noted values ('insert', {new});"),
        update: format!("insert into noted values ('update', {new});"),
        delete: format!("insert into noted values ('delete', {old});"),
    }
}

fn file(tables: &'static str) -> (File, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let file = File::open(dir.path().join("rows.db"), Config::default()).unwrap();
    file.transaction(|tx| tx.execute_batch(tables).map_err(|error| sql_error("its tables", error))).unwrap();
    (file, dir)
}

fn noted(connection: &Connection) -> Vec<(String, String)> {
    let mut select = connection.prepare("select event, key from noted order by rowid").unwrap();
    let rows = select.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    rows.collect::<rusqlite::Result<_>>().unwrap()
}

#[test]
fn triggers_made_again_are_said_missing_only_when_they_were_gone() {
    let (file, _dir) = file(
        "create table noted (event text, key any);
         create table seats (flight integer, seat text, held integer, primary key (flight, seat)) strict;",
    );
    let key = ["flight".to_owned(), "seat".to_owned()];
    let follow_seats = |notes: Notes| file.transaction(|tx| follow(tx, "seats", triggers("_f", "seats", notes)));
    assert!(follow_seats(notes(ByKey(&key))).unwrap(), "the first time");
    assert!(!follow_seats(notes(ByKey(&key))).unwrap(), "they stand");
    let other = Notes { delete: "insert into noted values ('gone', old.seat);".to_owned(), ..notes(ByKey(&key)) };
    assert!(!follow_seats(other).unwrap(), "another text in the place of one is no gap");
    file.transaction(|tx| {
        tx.execute_batch("insert into seats values (7, 'A1', 0); delete from seats;")
            .map_err(|error| sql_error("writes", error))
    })
    .unwrap();
    let seen = file.read(|connection| Ok(noted(connection))).unwrap();
    assert_eq!(seen, [("insert".to_owned(), "[7,\"A1\"]".to_owned()), ("gone".to_owned(), "A1".to_owned())]);

    file.transaction(|tx| tx.execute_batch("drop trigger _f_update").map_err(|error| sql_error("a drop", error)))
        .unwrap();
    assert!(follow_seats(notes(ByKey(&key))).unwrap());
    file.transaction(|tx| unfollow(tx, "_f")).unwrap();
    assert!(follow_seats(notes(ByKey(&key))).unwrap(), "taken off");
}

#[cfg(feature = "sql")]
#[test]
fn a_tables_columns_are_read_with_its_primary_key_in_the_keys_order() {
    let (file, _dir) =
        file("create table seats (held integer, seat text, flight integer, primary key (flight, seat));");
    let (seats, gone) =
        file.read(|connection| Ok((columns_of(connection, "seats")?, has_table(connection, "gone")?))).unwrap();
    assert_eq!(seats.all, ["held", "seat", "flight"]);
    assert_eq!(seats.primary, ["flight", "seat"]);
    assert!(!gone);
}
