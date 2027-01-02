//! Writes the catalogue for people: every reason on docs/reference/errors.md,
//! between the page's markers, and the table a release's page lists its gone
//! and changed names with. A guide the catalogue names is read as its link is
//! written, so that one which leads nowhere fails `just protocol`.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use super::catalogue::{Gone, Language, Reason};
use super::docs::{splice, table};

pub(crate) const PAGE: &str = "docs/reference/errors.md";
const BEGIN: &str = "<!-- written from protocol/errors.catalogue by `just protocol`: ";

/// The page with its two blocks, `reasons` and `limits`, written again;
/// `docs` is the directory the guides lie under.
pub(crate) fn write(reasons: &[Reason], page: &str, docs: &Path) -> Result<String, String> {
    let (out, written) = splice(page, BEGIN, |what| {
        let limits = match what {
            "reasons" => false,
            "limits" => true,
            other => return Err(format!("{PAGE}: a block of {other}, which is neither reasons nor limits")),
        };
        let listed = reasons.iter().filter(|reason| reason.bound.is_some() == limits);
        let sections = listed.map(|reason| section(reason, docs)).collect::<Result<Vec<_>, _>>()?;
        Ok(format!("\n{}\n", sections.join("\n")))
    })?;
    match written.as_slice() {
        [first, second] if first == "reasons" && second == "limits" => Ok(out),
        _ => Err(format!("{PAGE}: it holds a block of reasons, then one of limits")),
    }
}

fn section(reason: &Reason, docs: &Path) -> Result<String, String> {
    let Reason { name, code, only, why, fixes, guide, .. } = reason;
    let mut out = format!("### `{name}`\n\n`{}`: {why}.", code.replace('_', " "));
    if !only.is_empty() {
        let titles: Vec<&str> = only.iter().map(|language| language.title()).collect();
        let _ = write!(out, " Only in {}.", titles.join(", "));
    }
    out.push_str("\n\n");
    let told: BTreeSet<&String> = fixes.values().collect();
    if let (1, true) = (told.len(), fixes.len() == Language::ALL.len()) {
        let _ = writeln!(out, "{}", fixes[&Language::TypeScript]);
    } else {
        for (language, fix) in fixes {
            let _ = writeln!(out, "- **{}**: {fix}", language.title());
        }
    }
    if let Some(command) = reason.command.as_ref().filter(|command| !told.contains(command)) {
        let _ = match told.len() {
            1 => writeln!(out, "\nFrom the command line: {command}"),
            _ => writeln!(out, "- **Command line**: {command}"),
        };
    }
    let title = title_of(docs, guide).map_err(|why| format!("{name}: {why}"))?;
    let _ = writeln!(out, "\nSee [{title}]({}).", from_the_page(guide));
    Ok(out)
}

/// A path under docs/ as docs/reference/errors.md links it.
fn from_the_page(guide: &str) -> String {
    match guide.strip_prefix("reference/") {
        Some(beside) => beside.to_owned(),
        None => format!("../{guide}"),
    }
}

/// The title of a guide's page, once the page and the heading the link names
/// are found.
fn title_of(docs: &Path, guide: &str) -> Result<String, String> {
    let (path, anchor) = guide.split_once('#').map_or((guide, None), |(path, anchor)| (path, Some(anchor)));
    let page = fs::read_to_string(docs.join(path)).map_err(|error| format!("docs/{path}: {error}"))?;
    let headings = || page.lines().filter(|line| line.starts_with('#'));
    if let Some(anchor) = anchor
        && !headings().any(|heading| slug(heading) == anchor)
    {
        return Err(format!("docs/{path} has no heading #{anchor}"));
    }
    let title = headings().find_map(|heading| heading.strip_prefix("# "));
    title.map(|title| title.trim().to_owned()).ok_or_else(|| format!("docs/{path} has no title"))
}

/// A heading's anchor, as GitHub and the site write it.
fn slug(heading: &str) -> String {
    let text = heading.trim_start_matches('#').trim().to_lowercase();
    let kept = text.chars().filter(|char| char.is_alphanumeric() || matches!(char, ' ' | '-' | '_'));
    kept.map(|char| if char == ' ' { '-' } else { char }).collect()
}

/// The table a release's page lists its gone and changed names with.
pub(crate) fn changed_names(gone: &[Gone], since: &str) -> Result<String, String> {
    let of_it: Vec<&Gone> = gone.iter().filter(|each| each.since == since).collect();
    if of_it.is_empty() {
        return Err(format!("no name of protocol/gone.catalogue left in {since}"));
    }
    let spelled = |each: &Gone, language| {
        each.names.get(&language).map_or_else(|| "the same".to_owned(), |name| format!("`{name}`"))
    };
    let rows = of_it
        .iter()
        .map(|each| {
            let names = Language::ALL.map(|language| spelled(each, language));
            names.into_iter().chain([each.fix.clone()]).collect()
        })
        .collect::<Vec<Vec<String>>>();
    Ok(table(&["Bun and Node", "Python", "Go", "Rust", "Now"], &rows))
}
