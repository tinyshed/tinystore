//! Statements found in each language's source and checked against one
//! schema: what is wrong is told at its line, and what is right, or cannot be
//! read for sure, is not.

use std::path::Path;

use tinystore::sql::migrated::Migrated;

use super::{Checked, Finding, check};

const SCHEMA: &str = "create table files (
    id integer primary key, name text not null, width integer, owner_id integer not null
);
create table users (id integer primary key, name text not null);";

/// Writes `files` into a folder and checks it, its findings as
/// `name:line what | problem`.
fn checked(files: &[(&str, &str)]) -> (Checked, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, source).unwrap();
    }
    let database = Migrated::of([("0001_files.sql", SCHEMA)]).unwrap();
    let checked = check(&[&database], &[dir.path().display().to_string()]).unwrap();
    let said = |found: &Finding| {
        let within = Path::new(&found.file).strip_prefix(dir.path()).unwrap();
        let problem = found.problem.replace(&format!("{}{}", dir.path().display(), std::path::MAIN_SEPARATOR), "");
        let name = within.display().to_string().replace('\\', "/");
        format!("{name}:{} {} | {}", found.line, found.what, problem.replace('\\', "/"))
    };
    let findings = checked.findings.iter().map(said).collect();
    (checked, findings)
}

// contract: CLI-18
#[test]
fn typescripts_templates_calls_and_batches_are_checked_with_the_types_they_read_into() {
    let source = r#"import type { Owner } from './owner.ts'

interface File { id: number; title: string; width: number }
type Named = {
	name: string
	width?: number | null
	label?: string
}

export async function files(db: Database, id: number, ids: number[]) {
	await db.one<File>`select id, name, width from files where id = ${id}`
	await db.all<Named>('select name, width from files where id = ?', id)
	await db.all<{ name: string; width: number }>`
		select name, width from files where id in ${sql.list(ids)}
	`
	await db.scalar<number>`select max(width) from files`
	await db.scalar<number | null>`select max(width) from files`
	await tx.all`select id, title from files`
	await db.batch([sql`update files set nam = 1`, sql`delete from files where id = ${id}`])
	await db.all<Owner>`select u.name, f.width from files f left join users u on u.id = f.owner_id`
	await db.exec('delete from files where ' + 'id = ?', id)
	return Promise.all([db.each<Row>`select * from files`])
}
"#;
    let owner = "export type { Owner } from './people.ts'\n";
    let people = "export interface Owner {\n\tname: string\n\twidth: unknown\n}\n";
    let (checked, findings) =
        checked(&[("files.ts", source), ("owner.ts", owner), ("people.ts", people), ("node_modules/x.ts", source)]);
    assert_eq!(
        findings,
        [
            "files.ts:3 title: string | the statement answers no such column, read at files.ts:11",
            "files.ts:3 width: number | may be null, read at files.ts:11",
            "files.ts:13 width: number | may be null",
            "files.ts:16 number | may be null: there may be no row to take it of",
            "files.ts:18 select id, title from files | no such column: title",
            "files.ts:19 update files set nam = 1 | no such column: nam",
            "people.ts:2 name: string | may be null: the join may find no row, read at files.ts:20",
        ]
    );
    assert_eq!((checked.statements, checked.built), (11, 0), "{checked:?}");
}

// contract: CLI-18
#[test]
fn what_is_put_together_as_the_program_runs_is_counted_and_never_guessed_at() {
    let source = r#"
const COLUMNS = sql`id, name`
const ALL = 'select id, nope from files'
await db.all<File>`select ${COLUMNS} from files`
await db.all<{ id: number; gone: number }>`select ${columns} from files`
await db.all`select id from files ${join} where name = ${name}`
await db.all<File>(ALL)
await db.all<File>('select id from ' + table)
await db.all(`select id from ${table}`)
await db.all(build(table))
const { stdout } = await exec('update the docs')
regex.exec('select the right one')
const quote = /['"`]/.exec(text)
const text = <p>it's `fine`</p>
await db.exec`create table seen (id integer)`
await db.all`select * from seen where anything = 1`
await db.all`select id, ${sql`name`} from files order by ${sql.ident(sort)}`
"#;
    let (checked, findings) = checked(&[("a.tsx", source)]);
    assert_eq!(findings, ["a.tsx:7 select id, nope from files | no such column: nope"]);
    assert_eq!((checked.built, checked.elsewhere), (4, 1), "{checked:?}");
}

// contract: CLI-18
#[test]
fn pythons_calls_are_checked_with_the_dataclass_they_are_given() {
    let source = r#"
from dataclasses import dataclass

from .people import Owner


@dataclass
class File:
    """A file: with a colon."""

    id: int
    title: str
    width: int
    seen: bool = False

    def area(self, by: int) -> int:
        other: int = 1
        return self.width * by


async def files(db, id):
    await db.one(File, "select id, name, width from files where id = ?", id)
    await db.all(
        Owner,
        """
        select u.name, f.width
        from files f left join users u on u.id = f.owner_id
        """,
    )
    await db.scalar(int, "select max(width) from files")
    await db.scalar(int | None, "select max(width) from files")
    await db.all("select id, title " "from files")
    await db.all(f"select id from {table}")
    await db.batch([sql("update files set nam = ? where id = ?", 1, id)])
    await db.all(sql("select id, size from files where id = ?", id))
    all(x for x in "select")
"#;
    let people = "class Owner(TypedDict):\n    name: str\n    width: int | None\n";
    let (checked, findings) = checked(&[("app/files.py", source), ("app/people.py", people)]);
    assert_eq!(
        findings,
        [
            "app/files.py:12 title: str | the statement answers no such column, read at app/files.py:22",
            "app/files.py:13 width: int | may be null, read at app/files.py:22",
            "app/files.py:30 int | may be null: there may be no row to take it of",
            "app/files.py:32 select id, title from files | no such column: title",
            "app/files.py:34 update files set nam = ? where id = ? | no such column: nam",
            "app/files.py:35 select id, size from files where id = ? | no such column: size",
            "app/people.py:2 name: str | may be null: the join may find no row, read at app/files.py:26",
        ]
    );
    assert_eq!((checked.statements, checked.built), (7, 1), "{checked:?}");
}

// contract: CLI-18
#[test]
fn gos_calls_are_checked_by_the_names_their_structs_read() {
    let source = "package app\n
type File struct {
\tID, OwnerID int64
\tTitle       string `json:\"title\"`
\tLabel       string `db:\"name\"`
\tskipped     bool
\tNone        bool `db:\"-\"`
}
func files() {
\tsqldb.One[File](ctx, db, `select id, owner_id, name from files where id = ?`, id)
\tsqldb.All[Owner](ctx, db, \"select name from \"+\n\t\t\"users\")
\tdb.Exec(ctx, \"update files set nam = ?\", 1)
\tdb.Batch(ctx, sqldb.SQL(`delete from file where id = ?`, id))
\tsqldb.Scalar[int64](ctx, db, `select count(*) from ` + table)
}
";
    let owner = "package app\n\ntype Owner struct {\n\tName string\n\tAge  *int64\n}\n";
    let (checked, findings) = checked(&[("files.go", source), ("owner.go", owner)]);
    assert_eq!(
        findings,
        [
            "files.go:5 Title string | the statement answers no such column, read at files.go:11",
            "files.go:14 update files set nam = ? | no such column: nam",
            "files.go:15 delete from file where id = ? | no such table: file",
            "owner.go:5 Age *int64 | the statement answers no such column, read at files.go:12",
        ]
    );
    assert_eq!((checked.statements, checked.built), (4, 1), "{checked:?}");
}

// contract: CLI-18
#[test]
fn rusts_calls_are_checked_with_the_struct_of_their_turbofish_or_their_let() {
    let source = r##"
#[derive(Deserialize)]
struct File {
    pub id: i64,
    #[serde(rename = "name")]
    title: String,
    width: i64,
    gone: Option<String>,
}

const ALL: &str = "select id, name, width from files";

fn files<'a>(db: &'a Database) -> Result<()> {
    let files: Vec<File> = db.all(ALL)?;
    let one = db.one::<File>(sql!(r#"select "id", name from files where id = ?"#, id))?;
    let pair: Vec<(i64, i64)> = db.all("select id, width from files")?;
    let most: i64 = db.scalar("select max(width) from files")?;
    let most: Option<i64> = db.scalar("select max(width) from files")?;
    db.exec(sql!("update files set nam = ? \
                  where id = ?", 'x', id))?;
    db.batch([sql!("delete from files where id = ?", id).into()])?;
    names.iter().all(|name| name.len() > 1);
    db.exec(&format!("drop table {name}"))?;
}
"##;
    let (checked, findings) = checked(&[("files.rs", source)]);
    assert_eq!(
        findings,
        [
            "files.rs:7 width: i64 | may be null, read at files.rs:14",
            "files.rs:7 width: i64 | the statement answers no such column, read at files.rs:15",
            "files.rs:16 i64 | may be null",
            "files.rs:17 i64 | may be null: there may be no row to take it of",
            "files.rs:19 update files set nam = ? where id = ? | no such column: nam",
        ]
    );
    assert_eq!(checked.statements, 7, "{checked:?}");
}

// contract: CLI-18
#[test]
fn a_program_of_several_databases_finds_each_statements_own() {
    let dir = tempfile::tempdir().unwrap();
    let source = "await audit.all`select id, who from seen`\n\
        await db.all`select id, nope from files`\nawait db.all`select 1 from non`\n";
    std::fs::write(dir.path().join("a.ts"), source).unwrap();
    let files = Migrated::of([("0001_files.sql", SCHEMA)]).unwrap();
    let audit = Migrated::of([("0001_seen.sql", "create table seen (id integer primary key, who text)")]).unwrap();
    let checked = check(&[&audit, &files], &[dir.path().display().to_string()]).unwrap();
    let problems: Vec<&str> = checked.findings.iter().map(|found| found.problem.as_str()).collect();
    assert_eq!(problems, ["no such column: nope", "no such table: non"]);
}

/// The store's own documentation and its SDKs' tests, every statement of
/// which is right unless a test means it not to be: a finding among them
/// beyond those is a false alarm. Run by hand, with the count it prints:
/// `cargo test -p tinystore-cli types::check -- --ignored --nocapture`.
#[test]
#[ignore = "reads the whole repository: run by hand after a change of a scanner or of what it knows of nulls"]
fn the_repositorys_own_statements_raise_no_false_alarm() {
    corpus::run();
}

#[path = "corpus_tests.rs"]
mod corpus;
