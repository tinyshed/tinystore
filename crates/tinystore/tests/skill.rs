//! The crate's skill for AI agents, `skills/tinystore/SKILL.md`: its program
//! is `skill/program.rs` and runs, its calls are in `skill/calls.rs`, and it
//! stays short, since a model reads all of it before it writes a line.

#![cfg(all(
    feature = "sql",
    feature = "kv",
    feature = "jobs",
    feature = "blobs",
    feature = "search",
    feature = "testing"
))]

#[path = "skill/calls.rs"]
mod calls;

/// The skill's program as it is written there.
mod program {
    include!("skill/program.rs");

    pub(crate) fn run() -> tinystore::Result<()> {
        main()
    }
}

const SKILL: &str = include_str!("../skills/tinystore/SKILL.md");

/// What the skill writes as code and no program does: paths, commands, flags
/// of cargo and words of the language or of a search.
const PROSE: [&str; 33] = [
    "1.0",
    "~/.cargo/registry/src/*/tinystore-<version>/src",
    "https://docs.rs/tinystore/<version>",
    "Cargo.lock",
    "sql",
    "jobs",
    "kv",
    "blobs",
    "async",
    "testing",
    "tinystore::aio::Store",
    "open",
    "open()",
    "move",
    ".await",
    "?",
    "sql!",
    "in (…)",
    "pear",
    "pears",
    "false",
    "Ok",
    "result",
    "update",
    "visible",
    "\"0002_what_it_does.sql\"",
    "tinystore::Error",
    ".cargo/config.toml",
    "README.md",
    "cargo install tinystore-cli",
    "tinystore status ./data",
    "tinystore sql ./data app \"select …\"",
    "tx.one",
];

#[test]
fn the_skill_is_at_most_1200_words() {
    let words = SKILL.split_whitespace().count();
    assert!(words <= 1200, "{words} words");
}

#[test]
fn every_call_the_skill_names_compiles() {
    calls::compile();
    let calls = squeezed(include_str!("skill/calls.rs"));
    let unchecked: Vec<String> = spans()
        .into_iter()
        .filter(|span| !PROSE.contains(&span.as_str()) && !calls.contains(&squeezed(span)))
        .collect();
    assert!(unchecked.is_empty(), "calls.rs does not make {unchecked:#?}");
}

#[test]
fn the_skills_program_runs_as_it_is_written() {
    let program = include_str!("skill/program.rs").replace("\r\n", "\n");
    assert!(SKILL.replace("\r\n", "\n").contains(&program), "skill/program.rs is not the skill's program");
    let dir = tempfile::tempdir().unwrap();
    // the program's store is "data" where it runs, and no other test here reads the current directory
    let before = std::env::current_dir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    let ran = program::run();
    std::env::set_current_dir(before).unwrap();
    ran.unwrap();
    assert!(dir.path().join("data/sql/app.db").is_file());
}

/// The code between backticks outside the program, without what the table of
/// mistakes calls wrong.
fn spans() -> Vec<String> {
    let (_, body) = SKILL.split_once("\n# ").unwrap();
    let mut text = String::new();
    let mut fenced = false;
    for line in body.lines() {
        if line.starts_with("```") {
            fenced = !fenced;
        } else if !fenced {
            text.push_str(line.strip_prefix('|').and_then(|row| row.split_once('|')).map_or(line, |(_, rest)| rest));
            text.push('\n');
        }
    }
    let code = text.split('`').skip(1).step_by(2);
    code.map(|span| span.split_whitespace().collect::<Vec<_>>().join(" ")).collect()
}

/// Code as rustfmt cannot change it: no space.
fn squeezed(code: &str) -> String {
    code.split_whitespace().collect()
}
