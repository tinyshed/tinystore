//! The reason an error carries: a stable name of a mistake a program's author
//! can act on, and what to write instead. Every one is an entry of
//! protocol/errors.catalogue, from which `reasons.rs` and each SDK's table are
//! written.

use std::fmt;

use crate::{Error, ErrorKind};

/// A reason of the catalogue: what its error is, and the fix each reader is
/// given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reason {
    pub name: &'static str,
    pub kind: ErrorKind,
    /// The error's code on the wire, which two reasons have and no kind.
    pub code: &'static str,
    /// The bound a `limit` error met, as `limits` names it.
    pub bound: Option<&'static str>,
    /// What to write in Rust; none where a Rust program cannot meet it.
    pub fix: Option<&'static str>,
    /// What to run on the command line, or to ask of an MCP tool.
    pub command: Option<&'static str>,
}

impl Reason {
    /// The error of this reason, said as `what` says it.
    pub fn error(self, what: impl Into<String>) -> Error {
        Error::new(self.kind, what).because(self)
    }

    /// The reason by its name, as an error's fact gives it.
    pub fn named(name: &str) -> Option<Reason> {
        crate::reasons::ALL.iter().copied().find(|reason| reason.name == name)
    }
}

/// What an error printed whole says after its message: the fix for its
/// reader, when it has one, and the reason, each on a line of its own.
pub fn write_remedy(f: &mut dyn fmt::Write, fix: Option<&str>, reason: &str) -> fmt::Result {
    if let Some(fix) = fix {
        write!(f, "\n{fix}")?;
    }
    write!(f, "\n(reason {reason})")
}

/// An error whole, as who runs a command or an agent that asked a tool reads
/// it: its fix is the command line's, and none where that has none.
pub fn told(error: &Error) -> String {
    let mut text = error.to_string();
    if let Some(reason) = error.reason() {
        let fix = Reason::named(reason).and_then(|reason| reason.command);
        let _ = write_remedy(&mut text, fix, reason);
    }
    text
}

#[cfg(all(test, feature = "kv", feature = "sql"))]
#[path = "reason_tests.rs"]
mod tests;
