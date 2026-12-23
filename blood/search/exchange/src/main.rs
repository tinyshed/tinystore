//! The Rust side of the exchange: the same documents and searches as
//! exchange.blood makes, on the same store or on one of its own.
//!
//!     search-exchange build DIR      fills a store
//!     search-exchange more DIR       changes a store somebody else filled
//!     search-exchange answers DIR    prints what searches answer

use serde::{Deserialize, Serialize};
use tinystore::search::{Index, eq, range};
use tinystore::{Durability, Options, Store};

#[derive(Serialize, Deserialize)]
struct Article {
    title: String,
    body: String,
    category: Option<String>,
    price: Option<i64>,
    tags: Vec<String>,
}

const WORDS: [&str; 16] = [
    "bread", "flour", "water", "salt", "rye", "crust", "starter", "oven", "кошка", "кошки", "кошек", "собаки",
    "собака", "тесто", "東京", "世界和平",
];
const IDS: u64 = 600;
const CATEGORIES: [&str; 4] = ["shoes", "boots", "bread", "books"];

fn main() -> tinystore::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = Options { background: false, durability: Some(Durability::Os), ..Options::default() };
    let store = Store::open(&args[1], options)?;
    let index: Index<Article> = store
        .index("mix")
        .field("title", 2.0)
        .field("body", 1.0)
        .filters(["category", "price", "tags"])
        .vectors(8)
        .open()?;
    match args[0].as_str() {
        "build" => {
            change(&store, &index, 1, 3)?;
            tinystore::search::maintain(&store)?;
            change(&store, &index, 2, 1)?;
        }
        "more" => {
            change(&store, &index, 3, 2)?;
            tinystore::search::maintain(&store)?;
        }
        "answers" => answers(&index)?,
        other => panic!("{other}?"),
    }
    store.close()
}

fn change(_store: &Store, index: &Index<Article>, seed: u64, rounds: u64) -> tinystore::Result<()> {
    let mut random = Random(seed);
    for _ in 0..rounds {
        for _ in 0..500 {
            let id = format!("d{}", random.below(IDS));
            let value = article(&mut random);
            let vector = vector(&mut random);
            index.id(&id).vector(&vector).set(&value)?;
        }
        for _ in 0..40 {
            index.delete(format!("d{}", random.below(IDS)))?;
        }
    }
    Ok(())
}

fn answers(index: &Index<Article>) -> tinystore::Result<()> {
    let mut random = Random(9);
    for n in 0..300 {
        let text = words(&mut random, 4);
        let call = index.search(&text).limit(20);
        let found = match n % 4 {
            1 => call.filter(eq("category", CATEGORIES[random.below(4) as usize])).run()?,
            2 => call.filter(range("price", 0..random.below(900) as i64)).run()?,
            3 => index.search_vector(&vector(&mut random)).limit(20).run()?,
            _ => call.run()?,
        };
        // the last digits of a score depend on the logarithm of the language
        let hits: Vec<String> = found.hits.iter().map(|hit| format!("{}:{:.6}", hit.id, hit.score)).collect();
        println!("{text} | {} | {}", found.corrected.unwrap_or_default(), hits.join(" "));
    }
    Ok(())
}

fn words(random: &mut Random, most: u64) -> String {
    let count = random.below(most + 1);
    let mut picked = Vec::new();
    for _ in 0..count {
        picked.push(if random.below(4) == 0 {
            format!("rare{}", random.skewed(400))
        } else {
            WORDS[random.skewed(16) as usize].to_owned()
        });
    }
    picked.join(" ")
}

fn article(random: &mut Random) -> Article {
    let title = words(random, 5);
    let body = words(random, 60);
    let category = if random.below(4) == 0 { None } else { Some(CATEGORIES[random.below(4) as usize].to_owned()) };
    let price = if random.below(5) == 0 { None } else { Some(random.below(1000) as i64 - 100) };
    let tags = (0..random.below(3)).map(|_| format!("t{}", random.below(6))).collect();
    Article { title, body, category, price, tags }
}

fn vector(random: &mut Random) -> Vec<f32> {
    (0..8).map(|_| (random.below(2001) as f32 - 1000.5) / 7.0).collect()
}

/// The generator of fixture_tests.blood.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, most: u64) -> u64 {
        self.next() % most.max(1)
    }

    fn skewed(&mut self, most: u64) -> u64 {
        let roof = self.below(most) + 1;
        self.below(roof)
    }
}
