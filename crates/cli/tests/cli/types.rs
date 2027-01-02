//! `tinystore types` as a shell and a CI job run it: the types written to a
//! file once, and a program's source checked with an exit that says so.

use std::path::Path;
use std::process::{Command, Output};

const BINARY: &str = env!("CARGO_BIN_EXE_tinystore");

fn types(at: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let Output { status, stdout, stderr } =
        Command::new(BINARY).arg("types").args(args).current_dir(at).output().unwrap();
    (status.code(), String::from_utf8(stdout).unwrap(), String::from_utf8(stderr).unwrap())
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("migrations/app")).unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    let create = "create table files (id integer primary key, name text not null, width integer, -- pixels\n\
        tags text -- json: one of these\n);";
    std::fs::write(dir.path().join("migrations/app/0001_files.sql"), create).unwrap();
    std::fs::write(dir.path().join("migrations/app/0002_more.draft.sql"), "create table more (id integer)").unwrap();
    dir
}

// contract: CLI-16, CLI-17
#[test]
fn types_writes_its_file_once_in_the_language_of_its_name_and_makes_no_store() {
    let dir = project();
    let at = dir.path();
    let (code, said, told) = types(at, &["migrations/app", "--out", "src/app.gen.ts"]);
    assert_eq!((code, said.as_str()), (Some(0), "● src/app.gen.ts  wrote 2 tables\n"), "{told}");
    assert!(told.contains("files.tags: `-- json: one of these` names no one type"), "{told}");
    let written = std::fs::read_to_string(at.join("src/app.gen.ts")).unwrap();
    assert!(written.contains("export interface App {\n\tfiles: { row: Files }\n\tmore: { row: More }\n}"), "{written}");
    let before = std::fs::metadata(at.join("src/app.gen.ts")).unwrap().modified().unwrap();
    let (_, said, _) = types(at, &["migrations/app", "--out", "src/app.gen.ts"]);
    assert_eq!(said, "● src/app.gen.ts  up to date: 2 tables\n");
    assert_eq!(std::fs::metadata(at.join("src/app.gen.ts")).unwrap().modified().unwrap(), before);

    let (code, printed, _) = types(at, &["migrations/app", "--for", "rs"]);
    assert!(code == Some(0) && printed.contains("pub struct Files {"), "{printed}");
    let held: Vec<String> =
        std::fs::read_dir(at).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(held.len(), 2, "no store is made: {held:?}");
}

// contract: CLI-18
#[test]
fn a_check_exits_1_with_a_line_a_finding_and_0_once_the_source_is_right() {
    let dir = project();
    let at = dir.path();
    let source = "await db.one<{ id: number; width: number }>`select id, width from files`\n\
        await db.all`select title from files`\n";
    std::fs::write(at.join("src/files.ts"), source).unwrap();
    let (code, said, told) = types(at, &["migrations/app", "--check", "src"]);
    let file = Path::new("src").join("files.ts").display().to_string();
    let expected = format!(
        "{file}:1  width: number            may be null\n{file}:2  select title from files  no such column: title\n\
         ○ 2 statements checked, 1 row type compared\n"
    );
    assert_eq!((code, said), (Some(1), expected));
    assert!(told.contains("2 findings"), "{told}");

    let (code, said, _) = types(at, &["migrations/app", "--check", "src", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert_eq!((code, json["findings"][1]["line"].as_u64()), (Some(1), Some(2)), "{json}");

    std::fs::write(at.join("src/files.ts"), "await db.one<{ id: number }>`select id from files`\n").unwrap();
    let (code, said, _) = types(at, &["migrations/app", "--check", "src"]);
    assert_eq!((code, said.as_str()), (Some(0), "● 1 statement checked, 1 row type compared\n"));
}

#[test]
fn a_mistake_is_told_and_exits_2_and_a_migration_that_fails_1() {
    let dir = project();
    let at = dir.path();
    for (args, why) in [
        (&["migrations/app"][..], "a file, --out src/db/app.gen.ts, or a language, --for ts, py, go or rs"),
        (&["migrations/app", "--out", "app.txt"], "a file of ts, py, go or rs, or --for"),
        (&["migrations/app", "--for", "java"], "--for java: ts, py, go or rs"),
        (&["migrations/app", "--check", "src", "--out", "a.ts"], "--check or --out, not both"),
        (&[], "a database's migrations"),
    ] {
        let (code, _, told) = types(at, args);
        assert_eq!(code, Some(2), "{args:?}: {told}");
        assert!(told.contains(why), "{args:?}: {told}");
    }
    std::fs::write(at.join("migrations/app/0003_bad.draft.sql"), "create table bad (").unwrap();
    let (code, _, told) = types(at, &["migrations/app", "--for", "ts"]);
    assert!(code == Some(1) && told.contains("0003_bad.draft.sql"), "{told}");
    let (code, _, told) = types(at, &["nowhere", "--for", "ts"]);
    assert!(code == Some(1) && told.contains("nowhere: no such directory of migrations"), "{told}");
}
