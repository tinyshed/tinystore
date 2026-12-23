use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tinystore::kv::{Bucket, Bytes};
use tinystore::{Result, Store};

use crate::data::{Random, key};
use crate::measure::{More, Times};

const KEYS: u64 = 100_000;
const BIG_KEYS: u64 = 1_000;

fn bucket(store: &Store, name: &str) -> Result<Bucket<Bytes>> {
    store.bucket::<Bytes>(name).open()
}

pub fn start(store: &Store) -> Result<()> {
    let times = Times::start("start");
    let found = bucket(store, "small")?.get(key(7))?;
    times.print(Some(1), More { check: found.map_or(0, |value| value.0.len() as u64), ..More::default() });
    Ok(())
}

/// Runs `work` on `callers` threads, each told its number.
fn on_threads(callers: u64, work: impl Fn(u64) + Sync) {
    std::thread::scope(|scope| {
        for caller in 0..callers {
            let work = &work;
            scope.spawn(move || work(caller));
        }
    });
}

pub fn fill(store: &Store) -> Result<()> {
    let small = bucket(store, "small")?;
    let times = Times::start("kv-fill");
    on_threads(64, |caller| {
        let mut random = Random::new(42 + caller);
        let mine: Vec<u64> = (caller..KEYS).step_by(64).collect();
        times.repeat(mine.len(), |i| small.set(key(mine[i]), &Bytes(random.bytes(100))).unwrap());
    });
    times.print(None, More { check: small.count()?, ..More::default() });
    let big = bucket(store, "big")?;
    let mut random = Random::new(7);
    for number in 0..BIG_KEYS {
        big.set(key(number), &Bytes(random.bytes(8192)))?;
    }
    Ok(())
}

pub fn get(store: &Store, callers: u64) -> Result<()> {
    let small = bucket(store, "small")?;
    let read = AtomicU64::new(0);
    let times = Times::start("kv-get");
    on_threads(callers, |caller| {
        let mut random = Random::new(42 + caller);
        let mut bytes = 0;
        times.repeat((200_000 / callers) as usize, |_| {
            bytes += small.get(key(random.pick(KEYS))).unwrap().unwrap().0.len() as u64;
        });
        read.fetch_add(bytes, Ordering::Relaxed);
    });
    times.print(None, More { check: read.into_inner(), ..More::default() });
    Ok(())
}

pub fn get_big(store: &Store) -> Result<()> {
    let big = bucket(store, "big")?;
    let mut random = Random::new(42);
    let mut bytes = 0;
    let times = Times::start("kv-get-big");
    times.repeat(20_000, |_| bytes += big.get(key(random.pick(BIG_KEYS))).unwrap().unwrap().0.len() as u64);
    times.print(None, More { check: bytes, ..More::default() });
    Ok(())
}

pub fn set(store: &Store, scene: &str, callers: u64) -> Result<()> {
    let small = bucket(store, "small")?;
    let times = Times::start(scene);
    on_threads(callers, |caller| {
        let mut random = Random::new(42 + caller);
        times.repeat_for(Duration::from_secs(5), || {
            small.set(key(random.pick(KEYS)), &Bytes(random.bytes(100))).unwrap();
        });
    });
    times.print(None, More { check: small.count()?, ..More::default() });
    Ok(())
}
