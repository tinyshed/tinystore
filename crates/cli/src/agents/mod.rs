//! `tinystore agents`: the lines of a project's `AGENTS.md` that send an AI
//! agent to the skill of the TinyStore package the project has installed.
//!
//! ```text
//! tinystore agents
//! ● AGENTS.md  wrote where the skill is
//!   TypeScript  node_modules/@tinyshed/tinystore/skills/tinystore/SKILL.md
//! ```
//!
//! The lines are between two markers, and the rest of the file is its
//! authors': a file whose markers do not pair is left as it is.

mod installed;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::asked::{self, Asked, Done, Refused, failed, wrong};
use crate::help;
use installed::Skill;

/// How the first marker begins: what follows it in the line may change from
/// one release to the next.
const BEGINS: &str = "<!-- tinystore agents:";
const ENDS: &str = "<!-- /tinystore agents -->";

pub(crate) fn run(args: &[String]) -> ExitCode {
    asked::run(&help::AGENTS, args, agents)
}

fn agents(asked: Asked) -> Done {
    let (project, rest) = asked.dir_or_here(0)?;
    if !rest.is_empty() {
        return Err(wrong(format!("one project, not {} too", rest.join(" "))));
    }
    if !project.is_dir() {
        return Err(failed(format!("{}: no such directory", project.display())));
    }
    let skills = installed::skills(&project)?;
    let here = project == Path::new(".");
    let path = if here { PathBuf::from("AGENTS.md") } else { project.join("AGENTS.md") };
    let kept = read(&path)?;
    let wanted = with_lines(&kept, &skills).map_err(|why| failed(format!("{}: {why}", path.display())))?;
    if kept == wanted {
        return outln!("● {}  up to date", path.display());
    }
    if asked.has("--check") {
        return Err(failed(format!("{} is out of date: run `tinystore agents` and commit it", path.display())));
    }
    fs::write(&path, wanted).map_err(|error| failed(format!("{}: {error}", path.display())))?;
    outln!("● {}  wrote where the skill is", path.display())?;
    for skill in &skills {
        outln!("  {:<10}  {}", skill.language, skill.path)?;
    }
    Ok(())
}

/// The file's text, empty when there is none.
fn read(path: &Path) -> Result<String, Refused> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(failed(format!("{}: {error}", path.display()))),
    }
}

/// `kept` with the lines of `skills` in place of those between its markers,
/// or after its end when it has none, in the line endings it has.
fn with_lines(kept: &str, skills: &[Skill]) -> Result<String, String> {
    let ending = if kept.contains("\r\n") { "\r\n" } else { "\n" };
    let lines = lines_of(skills).join(ending);
    if let Some((from, to)) = marked(kept)? {
        return Ok(format!("{}{lines}{}", &kept[..from], &kept[to..]));
    }
    let gap = match kept {
        "" => String::new(),
        text if text.ends_with('\n') => ending.to_owned(),
        _ => ending.repeat(2),
    };
    Ok(format!("{kept}{gap}{lines}{ending}"))
}

/// Where the markers and what is between them lie in `text`, none when it
/// has no marker. Markers that do not pair are refused, since what they
/// would hold could be anyone's.
fn marked(text: &str) -> Result<Option<(usize, usize)>, String> {
    let (mut begins, mut ends) = (Vec::new(), Vec::new());
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let said = line.trim_end();
        if said.starts_with(BEGINS) {
            begins.push(at);
        } else if said == ENDS {
            ends.push(at + said.len());
        }
        at += line.len();
    }
    match (begins[..].as_ref(), ends[..].as_ref()) {
        ([], []) => Ok(None),
        ([from], [to]) if from < to => Ok(Some((*from, *to))),
        _ => Err(format!("its `{BEGINS} …` and `{ENDS}` lines do not pair: leave one of each, or neither")),
    }
}

fn lines_of(skills: &[Skill]) -> Vec<String> {
    let mut lines = vec![
        format!("{BEGINS} it writes these lines, and changes nothing outside the two markers -->"),
        "## TinyStore".to_owned(),
        String::new(),
        "Before you write or change code that uses TinyStore, read the skill of the installed".to_owned(),
        "version. It says which call does what and which mistakes to avoid, and it is newer".to_owned(),
        "than what you remember of the API.".to_owned(),
        String::new(),
    ];
    lines.extend(skills.iter().map(|skill| format!("- {}: `{}`", skill.language, skill.path)));
    lines.push(ENDS.to_owned());
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skills(path: &str) -> Vec<Skill> {
        vec![Skill { language: "Go", path: path.to_owned() }]
    }

    #[test]
    fn what_is_outside_the_markers_stays_byte_for_byte() {
        for kept in ["", "# Mine\n", "# Mine", "# Mine\r\n\r\nrules\r\n"] {
            let once = with_lines(kept, &skills("a")).unwrap();
            assert!(once.starts_with(kept), "{once:?}");
            assert_eq!(with_lines(&once, &skills("a")).unwrap(), once, "the same again changes nothing");
            let followed = format!("{once}\nafter, with no end of line");
            let moved = with_lines(&followed, &skills("b")).unwrap();
            assert_eq!(moved, followed.replace("`a`", "`b`"), "only the path between the markers");
            assert_eq!(kept.contains("\r\n"), once.contains("\r\n"), "the file's own line endings");
        }
    }

    #[test]
    fn markers_that_do_not_pair_are_refused() {
        let lines = with_lines("", &skills("a")).unwrap();
        let opened = lines.replace(ENDS, "");
        let closed = format!("{ENDS}\n{BEGINS} -->\n");
        for text in [opened, closed, format!("{lines}{lines}")] {
            assert!(with_lines(&text, &skills("a")).unwrap_err().contains("do not pair"), "{text}");
        }
    }
}
