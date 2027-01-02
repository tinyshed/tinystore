//! Which migrations may say they are additive, decided on what they do.

use super::super::applying::Applying;
use super::is_marked;
use crate::sqlite::{Migration, migrated};

const BEFORE: &str = "create table users (id integer primary key, email text not null);
    create table events (id integer primary key, day text, body text not null,
        user_id integer references users (id), check (length(day) > 2)) strict;
    create index events_day on events (day);
    create view days as select day from events;
    create trigger events_trim after insert on events begin update events set day = trim(day) where id = new.id; end;
    insert into events (day, body) values ('monday', 'x');";

/// What an open says to a migration of this text after the schema above.
fn said_of(step: &str) -> Result<(), String> {
    let steps = [BEFORE, step].into_iter().zip([1, 2]).map(|(sql, version)| Migration {
        version,
        name: format!("000{version}_step.sql").into(),
        sql: sql.to_owned().into(),
    });
    let applying = Applying::of("sql app");
    migrated("migrations", &steps.collect::<Vec<_>>(), &|tx, step| applying.run(tx, step))
        .map(drop)
        .map_err(|error| error.to_string())
}

fn additive(step: &str) -> Result<(), String> {
    said_of(&format!("-- additive\n{step}"))
}

// contract: SQL-95
#[test]
fn a_mark_stands_on_what_adds_and_a_program_without_it_may_go_on() {
    let adds = [
        "alter table events add column week integer",
        "alter table events add column kind text not null default 'note' check (kind in ('note', 'task'))",
        "alter table events add column a integer; alter table events add column \"b, c\" text default ','",
        "alter table events add column week integer; update events set week = id; create index w on events (week)",
        "create table notes (id integer primary key, event_id integer references events (id) on delete cascade)",
        "create table tags (name text primary key) strict; insert into tags values ('a'); delete from tags",
        "insert into users (email) values ('root@example.com')",
        "alter table events add column size integer generated always as (length(body)) virtual",
        "alter table events add column week integer;
            create trigger events_week after insert on events begin
                update events set week = 1 where id = new.id; end",
        "create view notes as select body from events",
    ];
    for step in adds {
        additive(step).unwrap_or_else(|why| panic!("{step}: {why}"));
    }
}

// contract: SQL-95
#[test]
fn a_mark_is_refused_on_what_a_program_without_it_would_miss() {
    let breaks = [
        ("alter table events drop column body", "it drops the column events.body"),
        ("drop table events", "it drops the table events"),
        ("alter table events rename to log", "it drops the table events"),
        ("alter table events rename column body to text", "it drops the column events.body"),
        ("drop index events_day", "it drops the index events_day"),
        ("drop view days; create view days as select id from events", "it changes the view days"),
        ("drop trigger events_trim", "it drops the trigger events_trim"),
        ("create unique index one_day on events (day)", "the unique index one_day refuses"),
        ("delete from events", "it deletes rows of events"),
        ("update events set body = upper(body)", "it updates events.body"),
        ("insert or replace into events (id, body) values (1, 'y')", "it deletes rows of events"),
        (
            "create table notes (id integer primary key, event_id integer references events (id))",
            "a row of notes holds its events back from a delete",
        ),
        (
            "create trigger no_events before insert on events begin select raise(abort, 'no'); end",
            "its trigger no_events refuses writes of events",
        ),
        (
            "create table t (id integer primary key, day text, body text not null, week integer not null,
                user_id integer references users (id), check (length(day) > 2)) strict;
            insert into t (id, day, body, week) select id, day, body, 1 from events;
            drop view days; drop table events; alter table t rename to events",
            "an insert must give events.week",
        ),
        (
            "create table t (id integer primary key, day text, body text not null,
                user_id integer references users (id), check (length(day) > 5)) strict;
            insert into t select * from events; drop view days; drop table events; alter table t rename to events;
            create view days as select day from events",
            "it changes what events is beside its new columns",
        ),
    ];
    for (step, why) in breaks {
        let said = additive(step).expect_err(step);
        assert!(said.contains(why), "{step}: {said}");
        assert!(said.contains("0002_step.sql: marked `-- additive`"), "{said}");
        said_of(step).unwrap_or_else(|why| panic!("unmarked, {step}: {why}"));
    }
}

#[test]
fn the_mark_is_a_comment_of_its_own_before_the_first_statement() {
    for marked in ["-- additive\nselect 1", "-- 0003_week.sql\n-- additive\r\nselect 1", "  --additive\n"] {
        assert!(is_marked(marked), "{marked}");
    }
    for plain in ["select 1 -- additive", "-- this is additive\nselect 1", "/* additive */ select 1", ""] {
        assert!(!is_marked(plain), "{plain}");
    }
}

#[test]
fn a_statement_that_does_not_run_fails_as_an_unmarked_one_does() {
    let why = additive("alter table nowhere add column a").unwrap_err();
    assert!(why.contains("no such table: nowhere"), "{why}");
    let why = additive("pragma user_version = 3").unwrap_err();
    assert!(why.contains("a statement sets no pragma"), "{why}");
}
