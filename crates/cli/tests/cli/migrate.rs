//! `tinystore migrate` as a shell runs it on a database whose newest
//! migration is a draft: applied with a copy kept, refused once edited,
//! applied again from the copy with `--redo-drafts`, and shipped.

use std::path::Path;
use std::process::{Command, Output};

const BINARY: &str = env!("CARGO_BIN_EXE_tinystore");

fn tinystore(args: &[&dyn AsRef<std::ffi::OsStr>]) -> Output {
    Command::new(BINARY).args(args).output().unwrap()
}

fn said(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

fn write(migrations: &Path, name: &str, sql: &str) {
    std::fs::write(migrations.join(name), sql).unwrap();
}

// contract: SQL-12
#[test]
fn an_edited_draft_is_refused_until_redo_drafts_applies_it_again_and_shipped_it_loses_its_copy() {
    let dirs = tempfile::tempdir().unwrap();
    let (data, migrations) = (dirs.path().join("data"), dirs.path().join("migrations"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir(&migrations).unwrap();
    let copy = data.join("sql").join("shop.before-drafts");
    write(&migrations, "0001_orders.sql", "create table orders (id integer primary key, total integer not null);");
    write(&migrations, "0002_note.draft.sql", "alter table orders add column note text;");
    let migrate = |more: &[&str]| {
        let mut args: Vec<&dyn AsRef<std::ffi::OsStr>> = vec![&"migrate", &data, &"shop", &migrations];
        args.extend(more.iter().map(|arg| arg as &dyn AsRef<std::ffi::OsStr>));
        tinystore(&args)
    };

    let applied = migrate(&[]);
    assert!(said(&applied).contains("applied 0001_orders.sql, 0002_note.draft.sql"), "{}", said(&applied));
    assert!(copy.is_file(), "the database before its draft is kept");
    let inserted =
        tinystore(&[&"sql", &data, &"shop", &"insert into orders (total, note) values (5, 'x')", &"--write"]);
    assert!(inserted.status.success(), "{}", said(&inserted));

    write(&migrations, "0002_note.draft.sql", "alter table orders add column note text not null default '';");
    let refused = migrate(&[]);
    assert!(!refused.status.success(), "{}", said(&refused));
    assert!(said(&refused).contains("--redo-drafts` takes the database back"), "{}", said(&refused));
    let redone = migrate(&["--redo-drafts"]);
    let took_back = "took back 0002_note.draft.sql, applied 0002_note.draft.sql";
    assert!(said(&redone).contains(took_back), "{}", said(&redone));
    let counted = tinystore(&[&"sql", &data, &"shop", &"select count(*) from orders"]);
    let count = String::from_utf8_lossy(&counted.stdout).lines().last().map(str::to_owned);
    assert_eq!(count.as_deref(), Some("0"), "the order written after the draft is gone: {}", said(&counted));

    std::fs::rename(migrations.join("0002_note.draft.sql"), migrations.join("0002_note.sql")).unwrap();
    let shipped = migrate(&[]);
    assert!(said(&shipped).contains("shipped 0002_note.sql"), "{}", said(&shipped));
    assert!(!copy.exists(), "a draft that shipped needs no copy");
    let again = migrate(&[]);
    assert!(said(&again).contains("up to date: 2 migrations applied"), "{}", said(&again));
}

struct Dirs {
    dirs: tempfile::TempDir,
}

impl Dirs {
    fn new() -> Dirs {
        let dirs = Dirs { dirs: tempfile::tempdir().unwrap() };
        std::fs::create_dir_all(dirs.data()).unwrap();
        std::fs::create_dir(dirs.migrations()).unwrap();
        write(
            &dirs.migrations(),
            "0001_events.sql",
            "create table events (id integer primary key, day text, body text)",
        );
        dirs
    }

    fn data(&self) -> std::path::PathBuf {
        self.dirs.path().join("data")
    }

    fn migrations(&self) -> std::path::PathBuf {
        self.dirs.path().join("migrations")
    }

    fn sql(&self, statement: &str) -> String {
        let ran = tinystore(&[&"sql", &self.data(), &"app", &statement, &"--write"]);
        assert!(ran.status.success(), "{}", said(&ran));
        String::from_utf8_lossy(&ran.stdout).into_owned()
    }

    /// Runs `command` on the directory and the database, with `more` after.
    fn run(&self, command: &str, more: &[&dyn AsRef<std::ffi::OsStr>]) -> Output {
        let data = self.data();
        let mut args: Vec<&dyn AsRef<std::ffi::OsStr>> = vec![&command, &data, &"app"];
        args.extend(more);
        tinystore(&args)
    }
}

fn json(output: &Output) -> serde_json::Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| panic!("{error}: {}", said(output)))
}

// contract: CLI-19
#[test]
fn a_migrate_says_how_long_each_file_took_and_takes_the_database_back_once_told_to() {
    let dirs = Dirs::new();
    let migrations = dirs.migrations();
    let first = dirs.run("migrate", &[&migrations, &"--json"]);
    let first = json(&first);
    assert_eq!((&first["migrations"], &first["applied"][0]["name"]), (&1.into(), &"0001_events.sql".into()), "{first}");
    assert!(first["applied"][0]["ms"].is_number());
    dirs.sql("insert into events (day) values ('mon')");

    write(&migrations, "0002_drop.sql", "alter table events drop column body");
    let applied = dirs.run("migrate", &[&migrations, &"--copies", &"2"]);
    let text = said(&applied);
    assert!(text.contains("● app  applied 0002_drop.sql\n  0002_drop.sql  "), "{text}");
    assert!(text.trim_end().ends_with(" ms") || text.trim_end().ends_with(" s"), "its time: {text}");
    dirs.sql("insert into events (day) values ('tue')");

    let asked = dirs.run("migrate", &[&"--take-back"]);
    assert_eq!(asked.status.code(), Some(1), "no terminal to ask on: {}", said(&asked));
    let text = said(&asked);
    for part in ["undone  0002_drop.sql", "events  2 rows now, 1 row then", "add --yes"] {
        assert!(text.contains(part), "{part}: {text}");
    }
    let lost = json(&dirs.run("migrate", &[&"--take-back", &"--json"]));
    assert_eq!((&lost["taken_back"], &lost["undone"][0]), (&false.into(), &"0002_drop.sql".into()), "{lost}");
    assert!(dirs.sql("select count(*) from events").contains('2'), "asking took nothing back");

    let back = dirs.run("migrate", &[&"--take-back", &"--yes"]);
    assert!(back.status.success() && said(&back).contains("● app  took back 0002_drop.sql"), "{}", said(&back));
    assert!(dirs.sql("select count(body) + count(*) from events").contains('1'));
    let none = dirs.run("migrate", &[&"--take-back", &"--yes"]);
    assert!(!none.status.success() && said(&none).contains("no copy from before a migration"), "{}", said(&none));
}

// contract: CLI-20
#[test]
fn a_rehearsal_exits_by_what_it_found_and_leaves_store_and_backup_as_they_were() {
    let dirs = Dirs::new();
    let migrations = dirs.migrations();
    assert!(dirs.run("migrate", &[&migrations]).status.success());
    dirs.sql("insert into events (day, body) values ('mon', 'a'), ('tue', null)");
    let nothing = dirs.run("rehearse", &[&migrations]);
    assert!(nothing.status.success() && said(&nothing).contains("up to date: 1 migrations applied"));

    write(&migrations, "0002_drop.sql", "alter table events drop column body; create index by_day on events (day)");
    let zip = dirs.dirs.path().join("b.zip");
    assert!(tinystore(&[&"backup", &dirs.data(), &zip]).status.success());
    let kept = std::fs::read(&zip).unwrap();
    let dropped = tinystore(&[&"rehearse", &zip, &"app", &migrations]);
    let text = said(&dropped);
    assert!(dropped.status.success(), "{text}");
    for part in [
        "1 applied, 1 to apply",
        "alter table events drop column body",
        "1 row loses a value",
        "foreign keys      ok",
        "the version before cannot open it after: 0002_drop.sql: it drops the column events.body",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert_eq!(std::fs::read(&zip).unwrap(), kept);

    let refused = dirs.run("rehearse", &[&migrations, &"--no-loss", &"--json"]);
    assert_eq!(refused.status.code(), Some(1), "{}", said(&refused));
    let found = json(&refused);
    assert_eq!((&found["rows_lost"], &found["version_before_opens"]), (&1.into(), &false.into()), "{found}");
    assert!(found["broken"][0].as_str().unwrap().contains("--no-loss"), "{found}");
    assert_eq!(found["migrations"][0]["statements"][0]["rows_lost"], 1);
    assert_eq!(dirs.run("rehearse", &[&migrations, &"--max", &"0ms"]).status.code(), Some(1));
    assert_eq!(dirs.run("rehearse", &[&migrations, &"--max", &"10m"]).status.code(), Some(0));
    assert_eq!(dirs.run("rehearse", &[&migrations, &"--max", &"soon"]).status.code(), Some(2));
    assert!(dirs.sql("select count(body) from events").contains('1'), "the store is as it was");

    write(&migrations, "0002_drop.sql", "alter table nowhere add column a");
    let failed = dirs.run("rehearse", &[&migrations]);
    assert_eq!(failed.status.code(), Some(1));
    assert!(said(&failed).contains("the migrations fail: 0002_drop.sql: "), "{}", said(&failed));

    std::fs::remove_file(migrations.join("0002_drop.sql")).unwrap();
    write(&migrations, "0002_week.sql", "-- additive\nalter table events add column week integer");
    let adds = dirs.run("rehearse", &[&migrations, &"--no-loss"]);
    assert!(said(&adds).contains("the version before can open it after"), "{}", said(&adds));
}
