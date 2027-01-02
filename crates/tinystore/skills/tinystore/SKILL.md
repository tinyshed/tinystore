---
name: tinystore
description: Use when writing, changing or fixing Rust code that uses the tinystore crate, blocking or async - SQL databases, key-value, jobs, files, search, logs and metrics in one directory - or when a TinyStore error or a slow or lost write needs an explanation. Says which call does what, and the mistakes to avoid.
---

# TinyStore in Rust

One directory holds everything a program keeps. The API changes between minor
releases until `1.0`, so trust the crate you have over memory: its source,
every call with its comment, is in
`~/.cargo/registry/src/*/tinystore-<version>/src`, an engine a directory
(`sql`, `jobs`, `kv`, `blobs`), and the same as pages at
`https://docs.rs/tinystore/<version>`. `Cargo.lock` has the version.

## A whole program

```rust
use serde::{Deserialize, Serialize};
use tinystore::jobs::Run;
use tinystore::{Options, Store, sql};

#[derive(Serialize, Deserialize)]
struct Order {
    id: i64,
    item: String,
}

#[derive(Serialize, Deserialize)]
struct Email {
    order: i64,
}

const ORDERS: &str = "create table orders (id integer primary key, item text not null)";

fn main() -> tinystore::Result<()> {
    let store = Store::open("data", Options::default())?; // one process holds a directory: open once, clone the store
    let db = store.database("app").migrations([("0001_orders.sql", ORDERS)]).open()?;
    let emails = db.queue::<Email>("emails").open()?; // from db, so that it commits with db's rows

    db.tx(|tx| -> tinystore::Result<()> {
        let id: i64 = tx.scalar(sql!("insert into orders (item) values (?) returning id", "book"))?;
        tx.with(&emails).add(&Email { order: id })?; // both are saved, or neither
        Ok(())
    })?;

    let send = |email: Email, _run: &Run| -> tinystore::Result<()> {
        let order: Option<Order> = db.one(sql!("select * from orders where id = ?", email.order))?;
        println!("sent {}", order.map(|order| order.item).unwrap_or_default());
        Ok(())
    };
    emails.run_due(send)?; // a script or a test: runs what is due, then goes on
    // a server: let worker = emails.work(send)?, and worker.stop() at its end
    store.close()
}
```

**With async**, turn on the feature `async` and open `tinystore::aio::Store`:
the same handles, whose calls are awaited, while `open` and a builder's
`open()` stay plain calls. The closure of a transaction stays blocking: it is
`move`, owns what it uses, clones of the handles among them, and has no
`.await` inside.

## Three rules

1. **Inside `db.tx`, every call goes through `tx`, and every error is
   returned** with `?`, since returning it is what rolls back: `tx.exec`,
   `tx.one`, `tx.table::<T>(name)`, and `tx.with(&handle)` for a bucket, a
   queue, files or a log. Nothing slow belongs there: fetch first, then open
   the transaction.
2. **What must commit together is opened from the same place.** `db.queue`,
   `db.bucket`, `db.files` and `db.once` live in the database's file and join
   `db.tx`. Those of `store` have files of their own and join `store.tx`.
3. **Open handles once**, where the program starts, and share their clones.
   Names are fixed words; what varies, such as a user's id, is a key or a
   branch: `drafts.under(user_id)`.

## Which call

| To                                               | Write                                                                                                                                                                                                                         |
|--------------------------------------------------|-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| read rows, one row, one value                    | `db.all::<T>(sql!("…", value))`, `db.one::<T>(sql!("…", value))`, `db.scalar::<i64>("…")`                                                                                                                                     |
| write, or several writes in one commit           | `db.exec(sql!("…", value))`, `db.batch([sql!("…", value).into(), queue.adding(&job)])`                                                                                                                                        |
| a page of a list                                 | `let page = bucket.list(50, after)?;`, then `page.items` and `page.next`                                                                                                                                                      |
| follow a query's answer                          | `db.live::<T>("…").changes().key(["id"]).open()?`, a loop that waits for the next change                                                                                                                                      |
| write only if what was read still holds          | `tx.expect_same(&live, &tag)?`, the tag from `live.read()?`                                                                                                                                                                   |
| take an action back later                        | `let undo = tx.undoable(Duration::from_hours(1))?;` first in the transaction, then `db.undo(&undo)?`                                                                                                                          |
| an append-only list a key, numbered              | `let log = db.log::<T>("edits").open()?;`: `log.append(key, &v)`, `log.append_if_seq(key, &v, seq)`, `log.list(key, 50, after)`, `log.tail(key, after)`                                                                       |
| a copy of another system's list                  | `let mirror = db.mirror::<T>(table).key(["id"]).gone("gone_at").open()?;`: `mirror.diff(scope, &rows)`, `mirror.replace(scope, &rows)`                                                                                        |
| rows that only some may see                      | `db.table::<T>(name).visible(rule)`, then `.for_viewer(&viewer)`                                                                                                                                                              |
| do a thing once for a key                        | `once.key(key).input(&given).run(make)`, of `store.once::<T>(name).open()?`; another input is an `ErrorKind::Conflict`                                                                                                        |
| make a file once, and again when its source does | `files.key(path).input(&given).get_or_create(fill)`                                                                                                                                                                           |
| claim a key that must be first                   | `bucket.create(key, &value)?`, `false` when it is taken                                                                                                                                                                       |
| count, limit, spend a budget                     | `store.counters(name).open()?`, `store.rate_limit(name).rate(10, minute).open()?`, `store.quota(name).window("daily", 100, day).open()?`                                                                                      |
| a job's answer                                   | `run.done_with(&result)`, then `queue.get(id)?` and its `result`, kept `.keep_done(week)`, an hour by default                                                                                                                 |
| hear of a job that failed for good               | `store.queue::<T>(name).attempts(5).failed_to(&failed).open()?`                                                                                                                                                               |
| wait for a person's answer inside a job          | `let said: Option<T> = run.wait_for("approval", week)?;`, answered by `queue.answer(id, "approval", &value)?`                                                                                                                 |
| find by words, or by a vector                    | `store.index::<T>(name).field("title", 2.0).field("body", 1.0).open()?`, `index.set(id, &doc)?`, `index.search("red pears").run()?`; a word found nowhere as written is read in its other English forms: `pear` finds `pears` |
| a test's store, with a clock that moves          | `tinystore::testing::open_temp(Options { clock: Some(clock), background: false, ..Options::default() })`, of a `TestClock`, with the feature `testing`                                                                        |

## Mistakes

| Wrong                                         | Right                                                                                               |
|-----------------------------------------------|-----------------------------------------------------------------------------------------------------|
| editing a migration that ran                  | the next one, `"0002_what_it_does.sql"`; an applied one is never edited                             |
| `db.exec(…)` inside `db.tx`                   | `tx.exec(sql!("…", value))?`                                                                        |
| an error dropped inside `db.tx`               | return it; the transaction commits when the closure returns `Ok`                                    |
| reading, then `bucket.set`                    | `bucket.update(key, change)?`, or `bucket.key(key).if_version(version).set(&value)?`                |
| counting or sending inside `update`'s closure | it runs again when another write came first: compute and return there, act on what `update` answers |
| a sleeping thread or cron for later work      | `queue.delay(minute).add(&job)?`, `store.schedule(name).cron("0 3 * * *", "UTC").work(nightly)?`    |
| a loop of `bucket.set`, 10,000 keys           | the loop inside `store.tx`, one commit                                                              |
| a store dropped while its workers run         | keep it for as long as they must run: its close stops them                                          |
| `format!` of a value into SQL                 | `?` in `sql!` and the value after the text; `sql::is_in("id", &ids)` for `in (…)`                   |

## When it fails

An error is a `tinystore::Error`: its `kind()` is an `ErrorKind` (`Conflict`,
`Limit`, `NotFound`, `Invalid`), its text names what failed, and for a mistake
in the code it has a `reason()` and a `fix()`, which `{err:#}` prints. Do what
the fix says; do not drop the error and go on. A conflict means that somebody
was first: read again and decide again. Turn off neither durability nor a
table's `visible` rule to make an error go away.

SQLite's build flags go into the program's `.cargo/config.toml`, as the
crate's `README.md` says; the store logs once when they are missing.

To see what a store holds: `cargo install tinystore-cli`, then `tinystore
status ./data` and `tinystore sql ./data app "select …"`.

The guides, for what this page leaves out: <https://tinyshed.org/tinystore/docs>.
What each release renamed: <https://tinyshed.org/tinystore/docs/releases>.
