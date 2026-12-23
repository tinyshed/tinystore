use std::path::Path;

use serde::{Deserialize, Serialize};
use tinystore::search::Index;
use tinystore::{Result, Store};

use crate::data::Random;
use crate::measure::{More, Times, file_bytes};

const DOCUMENTS: usize = 20_000;

#[derive(Serialize, Deserialize)]
struct Article {
    title: String,
    body: String,
}

fn index(store: &Store) -> Result<Index<Article>> {
    store.index::<Article>("articles").field("title", 2.0).field("body", 1.0).open()
}

pub fn fill(store: &Store, dir: &Path) -> Result<()> {
    let index = index(store)?;
    let mut random = Random::new(42);
    let times = Times::start("search-fill");
    times.repeat(DOCUMENTS / 500, |call| {
        let articles: Vec<(String, Article)> = (0..500)
            .map(|i| (format!("a-{}", call * 500 + i), Article { title: random.words(6), body: random.words(60) }))
            .collect();
        index.set_many(articles.iter().map(|(id, article)| (id, article))).unwrap();
    });
    tinystore::search::maintain(store)?;
    times.print(Some(DOCUMENTS), More { check: 0, file_bytes: file_bytes(dir, "search.db") });
    Ok(())
}

fn ask(store: &Store, scene: &str, count: usize, mut text: impl FnMut(&mut Random) -> String) -> Result<()> {
    let index = index(store)?;
    let mut random = Random::new(7);
    let mut check = 0u64;
    let times = Times::start(scene);
    times.repeat(count, |_| {
        let found = index.search(&text(&mut random)).limit(10).run().unwrap();
        // the hits and their order: `a-17` is 17
        for (place, hit) in found.hits.iter().enumerate() {
            let number: u64 = hit.id.trim_start_matches("a-").parse().unwrap();
            check = check.wrapping_mul(31).wrapping_add(number * (place as u64 + 1)) % 1_000_000_007;
        }
    });
    times.print(None, More { check, ..More::default() });
    Ok(())
}

pub fn one(store: &Store) -> Result<()> {
    ask(store, "search-one", 2_000, |random| random.words(1))
}

pub fn three(store: &Store) -> Result<()> {
    ask(store, "search-three", 1_000, |random| random.words(3))
}

/// `w1234x`: no document has it, and `w1234` is one letter away.
pub fn typo(store: &Store) -> Result<()> {
    ask(store, "search-typo", 300, |random| format!("w{}x", 1000 + random.pick(9000)))
}
