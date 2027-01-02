//! What a statement's columns are said to be, held to what SQLite answers:
//! each statement runs over the same tables empty, full of nulls and full of
//! values, so that what is never null is null in no row, and what may be
//! null is null in one.

use rusqlite::Connection;
use rusqlite::types::ValueRef;

use super::super::super::describe::compiled_columns;
use super::{Answered, Nulls, answers};

const SCHEMA: &str = "
    create table users (id integer primary key, name text not null, age integer) strict;
    create table notes (
        id      integer primary key,
        user_id integer references users (id),
        title   text not null,
        body    text,
        size    integer not null,
        rate    real not null
    ) strict;
    create table tags (tag text primary key, note_id integer not null);
    create table pairs (a text, b text, c integer, primary key (a, b)) without rowid;
    create view authors as select u.id, u.name, n.title as latest from users u left join notes n on n.user_id = u.id;
    create view named (who, years) as select name, age from users where age is not null;
";

/// The tables' rows: none, then some that hold a null wherever one may be,
/// then some that hold none, and last a note of nobody.
const ROWS: [&str; 4] = [
    "",
    "insert into users values (1, 'ada', null), (2, 'bob', 40), (9, 'eve', 3);
     insert into notes values (1, 1, 'a', null, 0, 9e999), (2, null, '', 'b', 3, -9e999), (3, 7, 'c', null, 1, 1.5);
     insert into tags values (null, 1), ('x', 9);
     insert into pairs values ('a', 'b', null);",
    "insert into users values (1, 'ada', 36);
     insert into notes values (1, 1, 'a', 'b', 1, 1.5), (2, 1, 'c', 'd', 2, 2.5);
     insert into tags values ('x', 1);
     insert into pairs values ('a', 'b', 1);",
    "insert into notes values (1, null, 'a', null, 1, 1.5)",
];

fn databases() -> Vec<Connection> {
    crate::sqlite::give_mutexes();
    let filled = |rows: &&str| {
        let connection = Connection::open_in_memory().unwrap();
        connection.execute_batch(SCHEMA).unwrap();
        connection.pragma_update(None, "foreign_keys", false).unwrap();
        connection.execute_batch(rows).unwrap();
        connection
    };
    ROWS.iter().map(filled).collect()
}

fn said(connection: &Connection, text: &str) -> Vec<Answered> {
    let prepared = connection.prepare(text).unwrap_or_else(|error| panic!("{text}: {error}"));
    let compiled = compiled_columns(&prepared).unwrap();
    let named: Vec<(&str, Option<&str>)> = compiled.iter().map(|(name, typed)| (&**name, typed.as_deref())).collect();
    answers(connection, text, &named)
}

/// Whether each column of `text` was null in some row of some database.
fn nulls_found(databases: &[Connection], text: &str) -> Vec<bool> {
    let mut found = Vec::new();
    for connection in databases {
        let mut prepared = connection.prepare(text).unwrap();
        found.resize(prepared.column_count(), false);
        // a `?` left without a value is null
        let mut rows = prepared.raw_query();
        while let Some(row) = rows.next().unwrap() {
            for (at, found) in found.iter_mut().enumerate() {
                *found |= matches!(row.get_ref(at).unwrap(), ValueRef::Null);
            }
        }
    }
    found
}

/// Checks what is said of `text`, `-` a column never null, `?` one the
/// statement does not tell of and any other word why it may be, and runs it.
fn check(databases: &[Connection], text: &str, expected: &str) {
    let said: Vec<Nulls> = said(&databases[0], text).into_iter().map(|answered| answered.nulls).collect();
    let words: Vec<String> = said.iter().map(word).collect();
    assert_eq!(words.join(" "), expected, "{text}");
    for ((said, found), at) in said.iter().zip(nulls_found(databases, text)).zip(1..) {
        match said {
            Nulls::Never => assert!(!found, "{text}: column {at} is said never null, and SQLite gave one"),
            Nulls::May(_) => assert!(found, "{text}: column {at} is said null at times, and no row held one"),
            Nulls::Unknown => {}
        }
    }
}

fn word(nulls: &Nulls) -> String {
    match nulls {
        Nulls::Never => "-".to_owned(),
        Nulls::Unknown => "?".to_owned(),
        Nulls::May(why) => format!("{why:?}").to_lowercase(),
    }
}

// contract: SQL-38
#[test]
fn a_tables_own_columns_are_null_where_the_table_takes_it_and_a_condition_keeps_it_out() {
    let all = databases();
    for (text, expected) in [
        ("select id, name, age from users", "- - column"),
        ("select * from users", "- - column"),
        ("select u.*, rowid, oid from users u", "- - column - -"),
        // an ordinary table's key takes a null, and no program means it to
        ("select tag, note_id from tags", "? -"),
        ("select a, b, c from pairs", "- - column"),
        ("select age from users where age is not null", "-"),
        ("select age from users where age > 3 and name = 'bob'", "-"),
        ("select age from users where not age < 3", "-"),
        ("select age from users where age + 1 between 3 and 90", "-"),
        ("select age from users where age in (40, 36)", "-"),
        ("select age from users where age is 40", "-"),
        ("select age from users where age", "-"),
        ("select age from users where age > 3 or age < 1", "-"),
        ("select age from users where age is null or name = 'bob'", "?"),
        ("select age from users where coalesce(age, 1) > 3", "?"),
        ("select age from users where age not in (select 1)", "?"),
        ("select age as a from users where a is not null", "-"),
        ("select u.age, n.body from users u join notes n on n.body = u.age", "- -"),
        ("select id, name from users where id = ?1 or 1", "- -"),
    ] {
        check(&all, text, expected);
    }
}

// contract: SQL-38
#[test]
fn a_join_that_may_find_no_row_makes_nulls_of_what_it_reads() {
    let all = databases();
    for (text, expected) in [
        ("select n.title, u.name from notes n join users u on u.id = n.user_id", "- -"),
        ("select n.title, u.name, u.id from notes n left join users u on u.id = n.user_id", "- join join"),
        ("select * from notes n left join users u on u.id = n.user_id", "- column - column - - join join column"),
        ("select u.name from notes n left join users u on u.id = n.user_id where u.id > 0", "-"),
        ("select u.name from notes n left join users u on u.id = n.user_id where coalesce(u.age, 50) > 3", "?"),
        ("select u.name from notes n left join users u on u.id = n.user_id where n.size > 0", "join"),
        ("select u.name, n.title from notes n right join users u on u.id = n.user_id", "- join"),
        ("select u.name, n.title from notes n full join users u on u.id = n.user_id", "join join"),
        (
            "select u.name, t.note_id from notes n \
             left join (users u join tags t on t.note_id = u.id) on u.id = n.user_id",
            "join join",
        ),
        (
            "select u.name, t.note_id from users u left join notes n on n.user_id = u.id \
             join tags t on t.note_id = n.id",
            "- -",
        ),
        ("select n.id, t.note_id from notes n left join tags t on t.note_id = n.id and t.tag = 'x'", "- join"),
        ("select id, name, title from users join notes using (id)", "- - -"),
        ("select id, name, title from users right join notes using (id)", "? join -"),
        ("select * from users left join notes using (id)", "- - column column join column join join"),
        ("select * from users natural left join notes", "- - column column join column join join"),
        ("select name, latest from authors", "- join"),
        ("select who, years from named", "- -"),
        ("select a.latest from notes n left join authors a on a.id = n.user_id", "join"),
        ("select q.name from notes n left join (select id, name from users) q on q.id = n.user_id", "join"),
    ] {
        check(&all, text, expected);
    }
}

// contract: SQL-38
#[test]
fn an_aggregate_over_no_rows_is_null_and_one_of_a_group_is_what_its_rows_are() {
    let all = databases();
    for (text, expected) in [
        ("select count(*), count(age), total(id), max(id), sum(id) from users", "- - - norows norows"),
        ("select id, count(*) from users", "norows -"),
        (
            "select name, max(id), min(age), sum(id), avg(id), group_concat(name) from users group by name",
            "- - column - - -",
        ),
        ("select sum(rate), total(rate) from notes group by title", "? ?"),
        ("select max(size) filter (where size > 1) from notes group by title", "filter"),
        ("select max(id) from users having count(*) > 0", "?"),
        ("select max(id, 1), min(age, 3) from users", "- column"),
        ("select json_group_array(name), json_object('n', name) from users", "- -"),
        ("select max(id) + 1 from users", "norows"),
        ("select row_number() over (order by id), rank() over (order by id) from users", "- -"),
        ("select lag(id) over (order by id), sum(size) over (order by id) from notes", "? -"),
        ("select max(size) over (order by id rows between 2 preceding and 1 preceding) from notes", "?"),
        ("select max(age) over () from users", "?"),
    ] {
        check(&all, text, expected);
    }
}

// contract: SQL-38
#[test]
fn a_query_that_gives_a_value_is_null_where_it_finds_no_row() {
    let all = databases();
    for (text, expected) in [
        ("select (select name from users u where u.id = n.user_id) from notes n", "subquery"),
        ("select (select name from users u where u.id = n.user_id limit 1) from notes n", "subquery"),
        ("select (select count(*) from users u where u.id = n.user_id) from notes n", "-"),
        ("select (select max(id) from users u where u.id = n.user_id) from notes n", "norows"),
        ("select (select count(*) from users u group by u.id) from notes n", "subquery"),
        ("select (select 1), (values (2)), exists (select 1 from users)", "- - -"),
        ("select (select n.title) from notes n", "-"),
        ("select 1 in (select id from users), age in (1, 2) from users", "- column"),
        ("select (select 1 union select 2)", "?"),
    ] {
        check(&all, text, expected);
    }
}

// contract: SQL-38
#[test]
fn an_expression_is_null_as_its_parts_and_its_operator_make_it() {
    let all = databases();
    for (text, expected) in [
        ("select name || '!', name || age, id + 1, age * 2, -id from users", "- column - column -"),
        ("select rate + rate, rate - rate, size - 1 from notes", "? ? -"),
        ("select size / 2, size / size, size % 2, size / 0 from notes", "- ? - ?"),
        (
            "select age = 1, age is 1, age is null, not age, name like 'a%', age between 1 and 2 from users",
            "column - - column - column",
        ),
        ("select id = 1 and age = 2, id or name from users", "column -"),
        ("select case when id = 1 then name end, case id when 1 then name else '' end from users", "case -"),
        (
            "select case when age is not null then age else 0 end, \
             case when age is null then 0 else age end from users",
            "- -",
        ),
        (
            "select case when age is null or id = 9 then 0 else age end, \
             case when id = 1 then age else 0 end from users",
            "- column",
        ),
        ("select case when age > 1 then age else 0 end, case when id > 1 then age end from users", "- column"),
        ("select iif(age is null, 0, age), iif(id = 1, age, 0), iif(id = 1, 2) from users", "- column case"),
        ("select coalesce(age, 0), ifnull(age, null), coalesce(age, ?1) from users", "- written ?"),
        (
            "select nullif(name, 'ada'), cast(age as text), cast(id as text), name collate nocase from users",
            "equal column - -",
        ),
        ("select null, 1, 'a', x'00', ?1, current_timestamp, true from users", "written - - - ? - -"),
        ("select lower(name), length(age), abs(users.id), round(rate) from users, notes", "- column - -"),
        (
            "select json_extract(body, '$.a'), body ->> '$.a', substr(title, 1), substr(body, 1) \
             from notes where body is null",
            "column column ? column",
        ),
        ("select unixepoch(), unixepoch('now'), datetime(body) from notes", "- ? column"),
    ] {
        check(&all, text, expected);
    }
}

// contract: SQL-38
#[test]
fn queries_within_queries_and_unions_answer_what_each_part_may() {
    let all = databases();
    for (text, expected) in [
        ("select name from users union select body from notes", "column"),
        ("select name, 1 from users union all select title, null from notes", "- written"),
        ("with a as (select id, age from users), b (x, y) as (select * from a) select y, x from b", "column -"),
        (
            "with recursive n (i, was) as (select 1, 2 union all select i + 1, null from n where i < 3) \
             select i, was from n",
            "- written",
        ),
        ("with recursive n (i) as (select 1 union all select i + 1 from n where i < 3) select i from n", "-"),
        ("select q.most from (select max(id) as most from users group by name) q", "-"),
        ("values (1, 'a'), (2, null)", "- written"),
        ("select value, key from json_each('[1, null]')", "? ?"),
        ("select * from json_each('[1]') limit 1", "? ? ? ? ? ? ? ?"),
    ] {
        check_without_finding(&all, text, expected);
    }
}

/// [`check`], where what may be null need not be in these few rows.
fn check_without_finding(databases: &[Connection], text: &str, expected: &str) {
    let said: Vec<Nulls> = said(&databases[0], text).into_iter().map(|answered| answered.nulls).collect();
    assert_eq!(said.iter().map(word).collect::<Vec<_>>().join(" "), expected, "{text}");
    for (said, found) in said.iter().zip(nulls_found(databases, text)) {
        assert!(*said != Nulls::Never || !found, "{text}");
    }
}

// contract: SQL-38
#[test]
fn a_column_names_its_table_through_views_queries_and_aliases_and_an_expression_none() {
    let all = databases();
    let from = |text: &str| -> Vec<String> {
        let named =
            |answered: Answered| answered.from.map_or("-".to_owned(), |(table, column)| format!("{table}.{column}"));
        said(&all[0], text).into_iter().map(named).collect()
    };
    assert_eq!(from("select u.name as who, upper(name), rowid from USERS u"), ["users.name", "-", "users.id"]);
    assert_eq!(from("select latest from authors"), ["notes.title"]);
    assert_eq!(
        from("with a (x) as (select name from users) select (select x from a) as y, x from a"),
        ["users.name", "users.name"]
    );
    assert_eq!(
        from("insert into users values (1, 'a', 2) returning id, age + 1, name as n"),
        ["users.id", "-", "users.name"]
    );
}

// contract: SQL-38
#[test]
fn what_a_write_returns_is_said_as_its_tables_columns_are() {
    let all = databases();
    let nulls = |text: &str| -> String {
        said(&all[0], text).iter().map(|answered| word(&answered.nulls)).collect::<Vec<_>>().join(" ")
    };
    assert_eq!(nulls("insert into users (name) values ('a') returning *"), "- - column");
    assert_eq!(nulls("insert or ignore into users as u (name) select title from notes returning age"), "column");
    assert_eq!(nulls("update users set age = 1 where id in (select id from notes) returning name, age"), "- column");
    assert_eq!(nulls("with a as (select 1) delete from main.users returning coalesce(age, 1)"), "-");
}

/// Each function held to what SQLite gives it: one said never null for any
/// of these values, whatever they are, and one said null where an argument is
/// null and only there.
#[test]
fn each_function_known_gives_a_null_where_it_is_said_to_and_nowhere_else() {
    use super::functions::{Gives, aggregates, gives};
    let values: Vec<&str> =
        "null '' 'a' '1.5' 'inf' x'' x'00' 0 1 -7 1.5 9e999 -9e999 9223372036854775807".split(' ').collect();
    let connection = Connection::open_in_memory().unwrap();
    let names = scalar_functions(&connection);
    let mut called = 0;
    for (name, arguments) in names {
        let counts = if arguments < 0 { 1..=3 } else { arguments..=arguments };
        for count in counts.filter(|count| *count <= 3 && !aggregates(&name, *count as usize)) {
            let said = gives(&name, count as usize);
            if !matches!(said, Gives::Never | Gives::Strict | Gives::StrictOrMore) {
                continue;
            }
            for given in every(&values, count as usize) {
                let text = format!("select {name}({})", given.join(", "));
                // one SQLite refuses, as a like of a blob too long, answers nothing at all
                let Ok(null) = connection.query_row(&text, [], |row| Ok(row.get_ref(0)? == ValueRef::Null)) else {
                    continue;
                };
                called += 1;
                let of_null = given.contains(&"null");
                match said {
                    Gives::Never => assert!(!null, "{text} is null"),
                    Gives::Strict => assert_eq!(null, of_null, "{text}"),
                    _ => assert!(null || !of_null, "{text} is not null"),
                }
            }
        }
    }
    assert!(called > 10_000, "{called} calls");
}

/// Each function of SQLite's that takes a row's values, with how many it
/// takes, below 0 for any.
fn scalar_functions(connection: &Connection) -> Vec<(String, i64)> {
    let list = "select distinct name, narg from pragma_function_list where type = 's'";
    let mut prepared = connection.prepare(list).unwrap();
    let rows = prepared.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    rows.map(Result::unwrap).collect()
}

/// Every way to take `count` of `values`, in order.
fn every<'a>(values: &[&'a str], count: usize) -> Vec<Vec<&'a str>> {
    (0..count).fold(vec![Vec::new()], |taken, _| {
        let more = |one: &Vec<&'a str>| {
            values.iter().map(|value| one.iter().copied().chain([*value]).collect()).collect::<Vec<Vec<&'a str>>>()
        };
        taken.iter().flat_map(more).collect()
    })
}

/// A random text built of pieces, so that they meet as no list above has
/// them meet.
struct Random(u64);

impl Random {
    fn below(&mut self, count: usize) -> usize {
        // xorshift64
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % count as u64) as usize
    }

    fn of<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.below(all.len())]
    }

    fn column(&mut self) -> &'static str {
        self.of(&["u.id", "u.name", "u.age", "n.id", "n.user_id", "n.title", "n.body", "n.size", "n.rate"])
    }

    fn expression(&mut self, deep: usize) -> String {
        if deep == 0 || self.below(4) == 0 {
            return if self.below(6) == 0 {
                self.of(&["1", "0", "'a'", "null"]).to_owned()
            } else {
                self.column().to_owned()
            };
        }
        let (a, b, c) = (self.expression(deep - 1), self.expression(deep - 1), self.expression(deep - 1));
        match self.below(16) {
            0 => format!("({a} + {b})"),
            1 => format!("({a} || {b})"),
            2 => format!("coalesce({a}, {b})"),
            3 => format!("case when {a} then {b} else {c} end"),
            4 => format!("case when {a} is null then {b} else {a} end"),
            5 => format!("({a} = {b})"),
            6 => format!("({a} and {b})"),
            7 => format!("({a} or {b})"),
            8 => format!("(not {a})"),
            9 => format!("({a} in ({b}, {c}))"),
            10 => format!("iif({a} is not null, {a}, {b})"),
            11 => format!("lower({a})"),
            12 => format!("(select x.age from users x where x.id = {a})"),
            13 => format!("(select count(*) from tags t where t.note_id = {a})"),
            14 => format!("max({a}, {b})"),
            _ => format!("({a} / {b})"),
        }
    }

    fn condition(&mut self, deep: usize) -> String {
        let (a, b) = (self.expression(1), self.column());
        match self.below(if deep == 0 { 5 } else { 8 }) {
            0 => format!("{b} is not null"),
            1 => format!("{b} is null"),
            2 => format!("{a} > {b}"),
            3 => format!("{b} in (1, 'a')"),
            4 => a,
            5 => format!("({} or {})", self.condition(deep - 1), self.condition(deep - 1)),
            6 => format!("({} and {})", self.condition(deep - 1), self.condition(deep - 1)),
            _ => format!("not ({})", self.condition(deep - 1)),
        }
    }

    fn statement(&mut self) -> String {
        let join = self.of(&["join", "left join", "right join", "full join"]);
        let on = self.condition(1);
        let keeps = if self.below(3) > 0 { format!("where {}", self.condition(2)) } else { String::new() };
        let listed = (0..3).map(|_| {
            let inner = self.expression(2);
            match self.below(6) {
                0 => format!("max({inner})"),
                1 => format!("count({inner})"),
                _ => inner,
            }
        });
        let listed = listed.collect::<Vec<_>>().join(", ");
        let group = if self.below(4) == 0 { "group by n.title" } else { "" };
        format!("select {listed} from users u {join} notes n on {on} {keeps} {group}")
    }
}

// contract: SQL-38
#[test]
fn no_statement_built_at_random_gives_a_null_where_none_is_said_to_come() {
    let all = databases();
    let mut random = Random(0x5eed_1e55_u64);
    let (mut ran, mut never) = (0, 0);
    for _ in 0..6000 {
        let text = random.statement();
        // a max of a max, and what else no select takes
        if all[0].prepare(&text).is_err() {
            continue;
        }
        let said = said(&all[0], &text);
        ran += 1;
        for (answered, found) in said.iter().zip(nulls_found(&all, &text)) {
            never += usize::from(answered.nulls == Nulls::Never);
            assert!(answered.nulls != Nulls::Never || !found, "{text}: {said:?}");
        }
    }
    assert!(ran > 3000 && never > 1000, "{ran} statements, {never} columns said never null");
}

#[test]
fn a_text_too_deep_or_too_wide_is_told_nothing_of() {
    let all = databases();
    let nested = |open: &str, inner: &str, close: &str, times: usize| {
        format!("select {}{inner}{} from users", open.repeat(times), close.repeat(times))
    };
    for text in [
        nested("(", "id", ")", 90),
        nested("coalesce(1, ", "id", ")", 90),
        nested("(select ", "id", ")", 40),
        format!("select {} from users", vec!["id"; 900].join(" + 1 || ")),
    ] {
        let said = said(&all[0], &text);
        assert_eq!(said.len(), 1);
    }
    let long = format!("select {} from users", vec!["id"; 900].join(" + "));
    assert_eq!(said(&all[0], &long)[0].nulls, Nulls::Never, "a long sum is one list");
    assert!(said(&all[0], "pragma table_info(users)").iter().all(|answered| answered.nulls == Nulls::Unknown));
}
