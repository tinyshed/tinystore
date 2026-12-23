use std::path::Path;
use std::time::{Duration, SystemTime};

use serde::Serialize;
use tinystore::records::{Events, NewEvent};
use tinystore::{Result, Store};

use crate::data::Random;
use crate::measure::{More, Times, file_bytes};

const EVENTS: usize = 200_000;
const YEAR: Duration = Duration::from_secs(365 * 24 * 3600);

#[derive(Serialize)]
struct Request {
    status: u64,
    ms: u64,
    path: String,
}

fn request(random: &mut Random) -> Request {
    let status = if random.pick(50) == 0 { 500 } else { 200 };
    Request { status, ms: random.pick(1000), path: format!("/p/{}", random.pick(100)) }
}

fn events(store: &Store) -> Result<Events> {
    store.events("requests").keep(YEAR).open()
}

pub fn append(store: &Store, dir: &Path) -> Result<()> {
    let events = events(store)?;
    let mut random = Random::new(42);
    let from = SystemTime::now() - Duration::from_secs(EVENTS as u64 / 10);
    let times = Times::start("records-append");
    times.repeat(EVENTS / 100, |call| {
        let batch: Vec<NewEvent> = (0..100)
            .map(|i| {
                let at = from + Duration::from_millis((call * 100 + i) as u64 * 100);
                NewEvent::new("request").at(at).fields(&request(&mut random))
            })
            .collect();
        events.append_all(batch).unwrap();
    });
    tinystore::records::maintain(store)?;
    let check = events.list().since(YEAR).count()?;
    times.print(Some(EVENTS), More { check, file_bytes: file_bytes(dir, "records.db") });
    Ok(())
}

pub fn one(store: &Store) -> Result<()> {
    let events = store.events("single").keep(YEAR).open()?;
    let mut random = Random::new(42);
    let times = Times::start("records-one");
    times.repeat_for(Duration::from_secs(5), || {
        events.append("request", &request(&mut random)).unwrap();
    });
    times.print(None, More::default());
    Ok(())
}

pub fn list(store: &Store) -> Result<()> {
    let events = events(store)?;
    let mut found = 0;
    let mut next: Option<String> = None;
    let times = Times::start("records-list");
    times.repeat(200, |_| {
        let mut list = events.list().since(YEAR).filter("status", &500).newest().limit(100);
        if let Some(next) = &next {
            list = list.after(next);
        }
        let page = list.page().unwrap();
        found += page.events.len() as u64;
        // after the last page it starts again from the newest
        next = page.next;
    });
    times.print(None, More { check: found, ..More::default() });
    Ok(())
}

pub fn count(store: &Store) -> Result<()> {
    let events = events(store)?;
    let mut found = 0;
    let times = Times::start("records-count");
    times.repeat(20, |_| found = events.list().since(YEAR).filter("status", &500).count().unwrap());
    times.print(None, More { check: found, ..More::default() });
    Ok(())
}
