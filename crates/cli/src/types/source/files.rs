//! The source files of a program: which ones a check reads, each cut into
//! its tokens once however many others import from it.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::Language;
use super::lex::{Token, tokens};

/// The folders no program's own source is in.
const PASSED: [&str; 7] = ["node_modules", "target", "dist", "build", "vendor", "__pycache__", "venv"];

/// A source longer than this was written by no person, a bundle or a table,
/// and is passed by.
const LONGEST: u64 = 4 << 20;

#[derive(Default)]
pub(in super::super) struct Files {
    read: HashMap<PathBuf, Option<Rc<Vec<Token>>>>,
}

impl Files {
    /// The tokens of the source at `path`; none for a file that is not there
    /// or is no text.
    pub(super) fn tokens(&mut self, path: &Path) -> Option<Rc<Vec<Token>>> {
        if let Some(read) = self.read.get(path) {
            return read.clone();
        }
        let read = Language::of(path).and_then(|language| {
            let source = fs::read_to_string(path).ok()?;
            Some(Rc::new(tokens(&source, language)))
        });
        self.read.insert(path.to_owned(), read.clone());
        read
    }
}

/// Every source file under `path`, or `path` itself, in the order of their
/// names. A folder that begins with a dot is a tool's, and a link is passed
/// by, which may lead back.
pub(in super::super) fn under(path: &Path) -> io::Result<Vec<PathBuf>> {
    if !path.is_dir() {
        fs::metadata(path)?;
        return Ok(vec![path.to_owned()]);
    }
    let (mut found, mut left) = (Vec::new(), vec![path.to_owned()]);
    while let Some(folder) = left.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let (kind, name) = (entry.file_type()?, entry.file_name());
            let name = name.to_string_lossy();
            if kind.is_dir() && !name.starts_with('.') && !PASSED.contains(&&*name) {
                left.push(entry.path());
            }
            let source = kind.is_file() && Language::of(&entry.path()).is_some();
            if source && !name.ends_with(".d.ts") && entry.metadata()?.len() <= LONGEST {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    Ok(found)
}
