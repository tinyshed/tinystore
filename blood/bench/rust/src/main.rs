//! The scenes of ../scenes.md in Rust: `bench <scene> <directory> [callers]`.

mod data;
mod kv;
mod measure;
mod metrics;
mod records;
mod search;
mod swap_kv;

use std::path::Path;

use tinystore::{Durability, Options, Result, Store};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, scene, dir, rest @ ..] = &args[..] else {
        eprintln!("bench <scene> <directory> [callers]");
        std::process::exit(2);
    };
    let callers = rest.first().map_or(1, |callers| callers.parse().expect("callers is a number"));
    let dir = Path::new(dir);
    match scene.as_str() {
        "start" => kv::start(&open(dir, Durability::Full)?),
        "kv-fill" => kv::fill(&open(dir, Durability::Os)?),
        "kv-get" => kv::get(&open(dir, Durability::Full)?, callers),
        "kv-get-big" => kv::get_big(&open(dir, Durability::Os)?),
        "kv-set" => kv::set(&open(dir, Durability::Full)?, scene, callers),
        "kv-set-os" => kv::set(&open(dir, Durability::Os)?, scene, callers),
        "records-append" => records::append(&open(dir, Durability::Os)?, dir),
        "records-one" => records::one(&open(dir, Durability::Os)?),
        "records-list" => records::list(&open(dir, Durability::Os)?),
        "records-count" => records::count(&open(dir, Durability::Os)?),
        "metrics-ingest" => metrics::ingest(&open(dir, Durability::Os)?, dir),
        "metrics-read" => metrics::read(&open(dir, Durability::Os)?),
        "metrics-sum" => metrics::sum(&open(dir, Durability::Os)?),
        "search-fill" => search::fill(&open(dir, Durability::Os)?, dir),
        "search-one" => search::one(&open(dir, Durability::Os)?),
        "search-three" => search::three(&open(dir, Durability::Os)?),
        "search-typo" => search::typo(&open(dir, Durability::Os)?),
        "swap-kv-write" => swap_kv::write(&open(dir, Durability::Os)?, "rust"),
        "swap-kv-dump" => swap_kv::dump(&open(dir, Durability::Os)?),
        other => {
            eprintln!("bench: no scene {other}");
            std::process::exit(2);
        }
    }
}

/// No background work: a scene that needs packing asks for it.
fn open(dir: &Path, durability: Durability) -> Result<Store> {
    Store::open(dir, Options { background: false, durability: Some(durability), ..Options::default() })
}
