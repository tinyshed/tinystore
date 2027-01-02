//! Each call the skill names outside its program, so that the compiler holds
//! it to the types: `every_call_the_skill_names_compiles` fails on one that is
//! not written here. Nothing runs these functions.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tinystore::blobs::Files;
use tinystore::jobs::{Failed, Outcome, Queue, Run};
use tinystore::kv::{Bucket, Once};
use tinystore::sql::Database;
use tinystore::testing::TempStore;
use tinystore::{ErrorKind, Options, Result, Store, TestClock, sql};

#[derive(Serialize, Deserialize, Clone)]
struct T {
    id: i64,
    title: String,
}

struct Viewer {
    editor: bool,
}

fn statements(db: &Database, queue: &Queue<T>, job: T, ids: Vec<i64>) -> Result<()> {
    let value = 1;
    db.all::<T>(sql!("…", value))?;
    db.one::<T>(sql!("…", value))?;
    db.scalar::<i64>("…")?;
    db.exec(sql!("…", value))?;
    db.batch([sql!("…", value).into(), queue.adding(&job)])?;
    db.table::<T>("some").filter(sql::is_in("id", &ids)).all()?;
    Ok(())
}

fn transactions(store: &Store, db: &Database, handle: Queue<T>, job: T, name: &str) -> Result<()> {
    let value = 1;
    let live = db.live::<T>("…");
    let tag = live.read()?.tag;
    let undo = db.tx(|tx| -> Result<String> {
        let undo = tx.undoable(Duration::from_hours(1))?;
        tx.expect_same(&live, &tag)?;
        tx.exec(sql!("…", value))?;
        tx.one::<T>("…")?;
        tx.table::<T>(name).all()?;
        tx.with(&handle).add(&job)?;
        Ok(undo)
    })?;
    db.undo(&undo)?;
    for change in db.live::<T>("…").changes().key(["id"]).open()? {
        change?;
    }
    store.tx(|_tx| Ok(()))
}

fn handles(db: &Database, rows: Vec<T>, viewer: Viewer) -> Result<()> {
    let (name, key, v) = ("some", "a", rows[0].clone());
    let log = db.log::<T>("edits").open()?;
    let seq = log.append(key, &v)?;
    log.append_if_seq(key, &v, seq)?;
    let after = seq;
    log.list(key, 50, after)?;
    log.tail(key, after)?;

    let table = name;
    let scope = &[("space", 1)];
    let mirror = db.mirror::<T>(table).key(["id"]).gone("gone_at").open()?;
    mirror.diff(scope, &rows)?;
    mirror.replace(scope, &rows)?;

    let rule = |who: &Viewer| if who.editor { sql!("1") } else { sql!("0") };
    db.table::<T>(name).visible(rule).for_viewer(&viewer).all()?;
    db.queue::<T>(name).open()?;
    db.bucket::<T>(name).open()?;
    db.files(name).open()?;
    db.once::<T>(name).open()?;
    Ok(())
}

fn keys(store: &Store, bucket: &Bucket<i64>, drafts: &Bucket<T>, given: T, user_id: i64) -> Result<()> {
    let (name, key, value) = ("some", "a", 1);
    drafts.under(user_id).clear()?;
    let after = None;
    let page = bucket.list(50, after)?;
    let _ = (page.items, page.next);
    let taken = bucket.create(key, &value)?;
    assert!(taken);
    bucket.set(key, &value)?;
    let change = |held: Option<i64>| Some(held.unwrap_or(0) + 1);
    bucket.update(key, change)?;
    if let Some(version) = bucket.entry(key)?.map(|entry| entry.version) {
        bucket.key(key).if_version(version).set(&value)?;
    }

    let once: Once<T> = store.once::<T>(name).open()?;
    let make = || Ok::<_, tinystore::Error>(given.clone());
    once.key(key).input(&given).run(make)?;

    let (minute, day) = (Duration::from_mins(1), Duration::from_hours(24));
    store.counters(name).open()?;
    store.rate_limit(name).rate(10, minute).open()?;
    store.quota(name).window("daily", 100, day).open()?;
    Ok(())
}

fn files(files: &Files, given: T, path: &str) -> Result<()> {
    let fill = || Ok::<_, tinystore::Error>(b"text".to_vec());
    files.key(path).input(&given).get_or_create(fill)?;
    Ok(())
}

fn jobs(store: &Store, queue: &Queue<T>, job: T, id: &str) -> Result<()> {
    let (name, value, minute, week) = ("some", 1, Duration::from_mins(1), Duration::from_hours(24 * 7));
    let failed = store.queue::<Failed<T>>("some-failed").open()?;
    store.queue::<T>(name).attempts(5).failed_to(&failed).open()?;
    store.queue::<T>(name).keep_done(week).open()?;
    let worker = queue.work(move |_: T, run: &Run| -> Result<Outcome> {
        let said: Option<T> = run.wait_for("approval", week)?;
        let result = said;
        run.done_with(&result)
    })?;
    worker.stop();
    queue.answer(id, "approval", &value)?;
    queue.delay(minute).add(&job)?;
    let nightly = |_: &Run| Ok::<_, Infallible>(());
    store.schedule(name).cron("0 3 * * *", "UTC").work(nightly)?;
    queue.get(id)?.map(|job| job.result);
    Ok(())
}

fn search(store: &Store, id: &str, doc: T) -> Result<()> {
    let name = "some";
    let index = store.index::<T>(name).field("title", 2.0).field("body", 1.0).open()?;
    index.set(id, &doc)?;
    index.search("red pears").run()?;
    Ok(())
}

fn tests(clock: Arc<TestClock>) -> Result<TempStore> {
    tinystore::testing::open_temp(Options { clock: Some(clock), background: false, ..Options::default() })
}

fn told(err: tinystore::Error) -> String {
    match err.kind() {
        ErrorKind::Conflict | ErrorKind::Limit | ErrorKind::NotFound | ErrorKind::Invalid => format!("{err:#}"),
        _ => format!("{:?} {:?}", err.reason(), err.fix()),
    }
}

/// Every one of them named, so that none is code nobody uses.
pub(crate) fn compile() {
    let _ = (statements, transactions, handles, keys, files, jobs, search, tests, told);
}
