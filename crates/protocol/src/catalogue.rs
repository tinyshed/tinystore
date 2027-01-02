//! Reads the two catalogues of what a program's author reads in an error:
//! protocol/errors.catalogue, the reasons and their fixes, and
//! protocol/gone.catalogue, the names that left the public surface. Both are
//! entries of one shape, a head and its indented lines:
//!
//! ```text
//! reason tx/deadlock unavailable
//!   why: two transactions each wait for the database the other one writes
//!   all: Run this transaction again from its start, …
//!   guide: sql/README.md#write-with-exec-batch-and-tx
//! ```

use std::collections::BTreeMap;

/// A language whose programs read a fix, by the word a line starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Language {
    TypeScript,
    Python,
    Go,
    Rust,
}

impl Language {
    pub(crate) const ALL: [Language; 4] = [Language::TypeScript, Language::Python, Language::Go, Language::Rust];

    pub(crate) fn word(self) -> &'static str {
        match self {
            Language::TypeScript => "typescript",
            Language::Python => "python",
            Language::Go => "go",
            Language::Rust => "rust",
        }
    }

    /// As a page names it.
    pub(crate) fn title(self) -> &'static str {
        match self {
            Language::TypeScript => "TypeScript",
            Language::Python => "Python",
            Language::Go => "Go",
            Language::Rust => "Rust",
        }
    }

    fn named(word: &str) -> Result<Language, String> {
        Self::ALL.into_iter().find(|language| language.word() == word).ok_or_else(|| format!("no language {word}"))
    }
}

/// A mistake with a name of its own.
#[derive(Debug)]
pub(crate) struct Reason {
    /// `tx/bypassed`, or `limit/value-bytes` for the bound `value bytes`.
    pub(crate) name: String,
    /// The error's code, as the wire says it.
    pub(crate) code: String,
    /// The bound a `limit` entry is of, as limits.rs names it.
    pub(crate) bound: Option<String>,
    /// The languages whose SDK alone can meet it; none when every one may.
    pub(crate) only: Vec<Language>,
    pub(crate) why: String,
    pub(crate) fixes: BTreeMap<Language, String>,
    /// The fix for who runs a command or asks an MCP tool.
    pub(crate) command: Option<String>,
    /// A page under docs/, and a heading of it.
    pub(crate) guide: String,
}

/// A public name that left a release, or means something else since.
#[derive(Debug)]
pub(crate) struct Gone {
    pub(crate) since: String,
    /// Whether the name is there still, with another meaning.
    pub(crate) changed: bool,
    pub(crate) names: BTreeMap<Language, String>,
    pub(crate) fix: String,
}

/// An entry as the file has it: its head's words, its lines by their first
/// word, and the number of the head's line.
struct Entry {
    at: usize,
    head: Vec<String>,
    lines: BTreeMap<String, String>,
}

pub(crate) fn reasons(text: &str) -> Result<Vec<Reason>, String> {
    let mut reasons: Vec<Reason> = Vec::new();
    for entry in entries(text)? {
        let at = entry.at;
        let reason = reason_of(entry).map_err(|why| format!("line {at}: {why}"))?;
        if reasons.iter().any(|other| other.name == reason.name) {
            return Err(format!("line {at}: {} twice", reason.name));
        }
        reasons.push(reason);
    }
    Ok(reasons)
}

pub(crate) fn gone(text: &str) -> Result<Vec<Gone>, String> {
    entries(text)?
        .into_iter()
        .map(|entry| {
            let at = entry.at;
            gone_of(entry).map_err(|why| format!("line {at}: {why}"))
        })
        .collect()
}

fn entries(text: &str) -> Result<Vec<Entry>, String> {
    let mut entries: Vec<Entry> = Vec::new();
    for (at, line) in text.lines().enumerate().map(|(index, line)| (index + 1, line)) {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(inside) = line.strip_prefix("  ") else {
            let head = line.split_whitespace().map(str::to_owned).collect();
            entries.push(Entry { at, head, lines: BTreeMap::new() });
            continue;
        };
        let (word, said) = inside.split_once(": ").ok_or_else(|| format!("line {at}: no `word: text`"))?;
        let entry = entries.last_mut().ok_or_else(|| format!("line {at}: a line of no entry"))?;
        if entry.lines.insert(word.to_owned(), said.trim().to_owned()).is_some() {
            return Err(format!("line {at}: {word} twice in one entry"));
        }
    }
    Ok(entries)
}

fn reason_of(mut entry: Entry) -> Result<Reason, String> {
    let (name, code, bound, only) = head_of(&entry.head)?;
    let why = entry.take("why")?;
    let guide = entry.take("guide")?;
    let command = entry.lines.remove("command");
    let fixes = fixes_of(&mut entry, &only)?;
    entry.is_empty()?;
    for fix in fixes.values().chain(&command) {
        if !fix.ends_with('.') {
            return Err(format!("{name}: a fix is a sentence, and ends as one: {fix}"));
        }
    }
    Ok(Reason { name, code, bound, only, why, fixes, command, guide })
}

/// The name, the code, the bound and the languages a head says: `reason
/// tx/ended invalid in typescript, python`, or `limit value bytes`.
fn head_of(head: &[String]) -> Result<(String, String, Option<String>, Vec<Language>), String> {
    let words: Vec<&str> = head.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["limit", bound @ ..] if !bound.is_empty() => {
            let bound = bound.join(" ");
            Ok((format!("limit/{}", dashed(&bound)), "limit".to_owned(), Some(bound), Vec::new()))
        }
        ["reason", name, code] => Ok(((*name).to_owned(), (*code).to_owned(), None, Vec::new())),
        ["reason", name, code, "in", languages @ ..] => {
            let only =
                languages.iter().map(|word| Language::named(word.trim_end_matches(','))).collect::<Result<_, _>>()?;
            Ok(((*name).to_owned(), (*code).to_owned(), None, only))
        }
        _ => Err(format!("`{}` is no `reason <name> <kind>` nor `limit <bound>`", words.join(" "))),
    }
}

/// A bound's name as a reason spells it: `set_many documents` is
/// `set-many-documents`.
fn dashed(bound: &str) -> String {
    let parts = bound.split(|char: char| !char.is_ascii_alphanumeric()).filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join("-")
}

/// The fix each language's reader is given: its own line, or `all`'s. One
/// that can meet the reason and has neither is refused.
fn fixes_of(entry: &mut Entry, only: &[Language]) -> Result<BTreeMap<Language, String>, String> {
    let all = entry.lines.remove("all");
    let mut fixes = BTreeMap::new();
    for language in Language::ALL {
        let own = entry.lines.remove(language.word());
        let meets = only.is_empty() || only.contains(&language);
        match own.or_else(|| all.clone()) {
            Some(fix) if meets => drop(fixes.insert(language, fix)),
            Some(_) if all.is_some() => {}
            Some(_) => return Err(format!("a fix in {}, which the head leaves out", language.word())),
            None if meets => return Err(format!("no fix in {}", language.word())),
            None => {}
        }
    }
    Ok(fixes)
}

fn gone_of(mut entry: Entry) -> Result<Gone, String> {
    let words: Vec<&str> = entry.head.iter().map(String::as_str).collect();
    let (changed, since) = match words.as_slice() {
        ["gone", since] => (false, (*since).to_owned()),
        ["changed", since] => (true, (*since).to_owned()),
        _ => return Err(format!("`{}` is no `gone <release>` nor `changed <release>`", words.join(" "))),
    };
    let fix = entry.take("fix")?;
    let names: BTreeMap<Language, String> = Language::ALL
        .into_iter()
        .filter_map(|language| Some((language, entry.lines.remove(language.word())?)))
        .collect();
    entry.is_empty()?;
    match names.is_empty() {
        true => Err("a name in no language".to_owned()),
        false => Ok(Gone { since, changed, names, fix }),
    }
}

impl Entry {
    fn take(&mut self, word: &str) -> Result<String, String> {
        self.lines.remove(word).ok_or_else(|| format!("{}: no `{word}:`", self.head.join(" ")))
    }

    /// Refuses a line no one asked for.
    fn is_empty(&self) -> Result<(), String> {
        match self.lines.keys().next() {
            Some(word) => Err(format!("{}: no line `{word}:` is known", self.head.join(" "))),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_reads_as_its_lines_say() {
        let text = "# a comment\nreason tx/ended invalid in typescript, go\n  why: late\n  all: Do it.\n  go: Go.\n  guide: a.md\n";
        let read = reasons(text).unwrap();
        assert_eq!((read[0].name.as_str(), read[0].code.as_str()), ("tx/ended", "invalid"));
        let fixes: Vec<(Language, &str)> = read[0].fixes.iter().map(|(on, fix)| (*on, fix.as_str())).collect();
        assert_eq!(fixes, [(Language::TypeScript, "Do it."), (Language::Go, "Go.")]);
    }

    #[test]
    fn a_bound_is_a_reason_by_its_own_name() {
        let read = reasons("limit store memory, now\n  why: w\n  all: Wait.\n  guide: a.md\n").unwrap();
        assert_eq!(
            (read[0].name.as_str(), read[0].bound.as_deref()),
            ("limit/store-memory-now", Some("store memory, now"))
        );
    }

    #[test]
    fn an_entry_that_leaves_something_out_says_what() {
        let left_out = reasons("reason a/b invalid\n  why: w\n  go: Go.\n  guide: a.md\n").unwrap_err();
        assert_eq!(left_out, "line 1: no fix in typescript");
        let unknown = reasons("reason a/b invalid\n  why: w\n  all: Go.\n  guide: a.md\n  gide: b\n").unwrap_err();
        assert_eq!(unknown, "line 1: reason a/b invalid: no line `gide:` is known");
    }
}
