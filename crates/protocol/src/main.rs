//! Writes the wire protocol's codecs and vectors from protocol/*.wire, the one
//! place a message is declared. `protocol --check` writes nothing and fails
//! when a file is not what the schema writes, as CI runs it.
//!
//! | Module                          | What it does with a `.wire` file                     |
//! |---------------------------------|------------------------------------------------------|
//! | `syntax`                        | reads its text into lines: the language's one parser |
//! | `format`                        | prints the lines back in the language's one layout   |
//! | `schema`                        | joins every file's lines and checks them together    |
//! | `rust`, `typescript`, `python`  | write a codec from the schema                        |
//! | `golang`                        | writes the Go codec, laid out as gofmt lays it out   |
//! | `vectors`                       | writes a vector of every message from the schema     |
//! | `docs`                          | writes docs/wire.md's tables of engines and methods  |
//!
//! Beside the schema lie two catalogues, which `catalogue` reads: the reasons
//! an error may carry with their fixes, and the names that left the public
//! surface. `reasons` writes each language's table of them, and `reasons_docs`
//! docs/reference/errors.md. `protocol --gone 0.16.0` prints what a release's
//! page lists under Changed names.

#[cfg(test)]
mod agreement_tests;
mod catalogue;
#[cfg(test)]
mod catalogue_tests;
mod docs;
mod format;
mod golang;
mod names;
mod python;
mod reasons;
mod reasons_docs;
mod rust;
mod schema;
mod syntax;
mod typescript;
mod vectors;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use schema::Schema;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let done = match args.iter().position(|arg| arg == "--gone") {
        Some(at) => {
            args.get(at + 1).ok_or("--gone takes a release".to_owned()).and_then(|since| print_gone(&root, since))
        }
        None => run(&root, args.iter().any(|arg| arg == "--check")),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            eprintln!("protocol: {failure}");
            ExitCode::FAILURE
        }
    }
}

fn run(root: &Path, check: bool) -> Result<(), String> {
    let (schema, mut stale) = read(&root.join("protocol"), check)?;
    let page = text_of(root, "docs/wire.md")?;
    let mut outputs = vec![
        ("crates/tinystore/src/wire/protocol.rs", rust::write(&schema)),
        ("sdk/js/src/wire/protocol.ts", typescript::write(&schema)),
        ("sdk/python/src/tinystore/_wire/protocol.py", python::write(&schema)),
        ("sdk/go/internal/wire/protocol.go", golang::write(&schema)),
        ("testdata/wire/protocol.json", vectors::write(&schema)),
        ("docs/wire.md", docs::write(&schema, &page).map_err(|failure| format!("docs/wire.md: {failure}"))?),
    ];
    outputs.extend(catalogues(root)?);
    for (name, text) in outputs {
        let path = root.join(name);
        let current = fs::read_to_string(&path).unwrap_or_default();
        if current == text {
            continue;
        }
        if check {
            stale.push(name.to_owned());
        } else {
            fs::write(&path, text).map_err(|error| format!("{name}: {error}"))?;
            println!("wrote {name}");
        }
    }
    match stale.is_empty() {
        true => Ok(()),
        false => Err(format!("not what protocol/ writes; run `just protocol`:\n  {}", stale.join("\n  "))),
    }
}

/// What the two catalogues write: each language's table, and the page of
/// every reason.
fn catalogues(root: &Path) -> Result<[(&'static str, String); 7], String> {
    let (reasons, gone) = (reasons_of(root)?, gone_of(root)?);
    let page = text_of(root, reasons_docs::PAGE)?;
    Ok([
        ("crates/tinystore/src/reasons.rs", reasons::rust(&reasons)),
        ("sdk/js/src/wire/reasons.ts", reasons::typescript(&reasons)),
        ("sdk/python/src/tinystore/_wire/reasons.py", reasons::python(&reasons)),
        ("sdk/go/internal/core/reasons.go", reasons::go(&reasons)),
        ("sdk/js/src/wire/gone.ts", reasons::gone_typescript(&gone)),
        ("sdk/python/src/tinystore/_wire/gone.py", reasons::gone_python(&gone)),
        (reasons_docs::PAGE, reasons_docs::write(&reasons, &page, &root.join("docs"))?),
    ])
}

fn reasons_of(root: &Path) -> Result<Vec<catalogue::Reason>, String> {
    let name = "protocol/errors.catalogue";
    catalogue::reasons(&text_of(root, name)?).map_err(|why| format!("{name}: {why}"))
}

fn gone_of(root: &Path) -> Result<Vec<catalogue::Gone>, String> {
    let name = "protocol/gone.catalogue";
    catalogue::gone(&text_of(root, name)?).map_err(|why| format!("{name}: {why}"))
}

fn print_gone(root: &Path, since: &str) -> Result<(), String> {
    print!("{}", reasons_docs::changed_names(&gone_of(root)?, since)?);
    Ok(())
}

fn text_of(root: &Path, name: &str) -> Result<String, String> {
    fs::read_to_string(root.join(name)).map_err(|error| format!("{name}: {error}"))
}

/// Every schema file, in the order of their names, read once: its lines make
/// the schema, and are laid out as `format` prints them, the file written
/// again or, when checking, named among those that are not laid out.
fn read(dir: &Path, check: bool) -> Result<(Schema, Vec<String>), String> {
    let mut schema = Schema::default();
    let mut stale = Vec::new();
    for file in wire_files(dir)? {
        let name = format!("protocol/{}", file.file_name().unwrap_or_default().to_string_lossy());
        let text = fs::read_to_string(&file).map_err(|error| format!("{name}: {error}"))?;
        let lines = syntax::parse(&text).map_err(|(line, why)| format!("{name}:{line}: {why}"))?;
        let laid = format::print(&lines);
        if laid != text && check {
            stale.push(name);
        } else if laid != text {
            fs::write(&file, laid).map_err(|error| format!("{name}: {error}"))?;
            println!("laid out {name}");
        }
        schema.add(&lines);
    }
    schema.check()?;
    Ok((schema, stale))
}

/// The schema files, in the order of their names.
fn wire_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|error| format!("{}: {error}", dir.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "wire"))
        .collect();
    files.sort();
    Ok(files)
}
