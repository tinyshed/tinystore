//! That the catalogue and the code agree: what is raised is in it, what is in
//! it is raised, and no fix names a way around a promise.

use std::fs;
use std::path::{Path, PathBuf};

use super::catalogue::{Language, Reason};
use super::reasons::{constant, go_name};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn reasons() -> Vec<Reason> {
    super::reasons_of(&root()).expect("the catalogue reads")
}

/// The code of a directory's programs by their ending, without what
/// `just protocol` writes and without tests.
fn code_under(dir: &str, ending: &str) -> String {
    let mut code = String::new();
    let mut left = vec![root().join(dir)];
    while let Some(dir) = left.pop() {
        for entry in fs::read_dir(&dir).expect("a directory of code").flatten() {
            let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                left.push(path);
            } else if name.ends_with(ending) && !name.contains("test") && !name.starts_with("reasons.") {
                code.push_str(&fs::read_to_string(&path).expect("a file of code"));
            }
        }
    }
    code
}

/// Each language's code, and how it names a reason.
fn raised_in(language: Language, reason: &Reason, code: &str) -> bool {
    let quoted = |quote: char| code.contains(&format!("{quote}{}{quote}", reason.name));
    match language {
        Language::TypeScript => quoted('\''),
        Language::Python => quoted('"'),
        Language::Go => holds_word(code, &go_name(&reason.name)),
        Language::Rust => holds_word(code, &format!("reasons::{}", constant(&reason.name))),
    }
}

fn holds_word(code: &str, word: &str) -> bool {
    code.match_indices(word).any(|(at, _)| {
        let after = code[at + word.len()..].chars().next();
        !after.is_some_and(|char| char.is_ascii_alphanumeric() || char == '_')
    })
}

fn sources() -> [(Language, String); 4] {
    [
        (Language::TypeScript, code_under("sdk/js/src", ".ts")),
        (Language::Python, code_under("sdk/python/src/tinystore", ".py")),
        (Language::Go, code_under("sdk/go", ".go")),
        (Language::Rust, code_under("crates", ".rs")),
    ]
}

/// A reason the core raises reaches every language over the wire; one that
/// only some SDKs can meet is raised by each of them.
// contract: ERR-08
#[test]
fn every_reason_is_raised() {
    let sources = sources();
    let limits = fs::read_to_string(root().join("crates/tinystore/src/limits.rs")).expect("limits.rs");
    let mut unraised = Vec::new();
    for reason in &reasons() {
        if let Some(bound) = &reason.bound {
            if !limits.contains(&format!("Limit::of({bound:?}, ")) {
                unraised.push(format!("{}: limits.rs has no bound {bound:?}", reason.name));
            }
            continue;
        }
        let raised = |language| sources.iter().any(|(on, code)| *on == language && raised_in(language, reason, code));
        let missing: Vec<&str> =
            reason.only.iter().filter(|language| !raised(**language)).map(|language| language.word()).collect();
        if !missing.is_empty() {
            unraised.push(format!("{}: not in {}", reason.name, missing.join(", ")));
        } else if reason.only.is_empty() && !Language::ALL.into_iter().any(raised) {
            unraised.push(format!("{}: nowhere", reason.name));
        }
    }
    assert!(unraised.is_empty(), "reasons of the catalogue no code raises:\n  {}", unraised.join("\n  "));
}

/// The words of a way around a promise, which an agent told of it would take
/// before the repair.
// contract: ERR-08
#[test]
fn no_fix_names_a_way_around_a_promise() {
    const AROUND: [&str; 6] = ["unscoped", "durability", "force", "ifUnchanged", "secure_delete", "background: false"];
    for reason in reasons() {
        for fix in reason.fixes.values().chain(&reason.command) {
            let named = AROUND.iter().find(|word| fix.to_lowercase().contains(&word.to_lowercase()));
            assert_eq!(named, None, "{}: {fix}", reason.name);
        }
    }
}
