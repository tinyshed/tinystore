//! Writes what the Blood analyzer needs to read text exactly as the Rust one:
//! `tables` prints unicode_tables.blood, `words N` prints N random texts with
//! the words the Rust analyzer finds in them.

#[allow(dead_code)]
mod analyzer;
#[allow(dead_code, unused, clippy::all)]
mod segmentation_tables;
mod tables;
mod texts;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("tables") => tables::print(),
        Some("words") => texts::print(args[1].parse().expect("a count")),
        _ => panic!("tables, or words and a count"),
    }
}
