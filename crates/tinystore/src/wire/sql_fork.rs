//! Forks over the protocol: a copy of a database by a handle as any
//! database's, and its removal, which every handle of it hears as closed.

use std::time::Duration;

use super::Handles;
use crate::wire::Answered;
use crate::wire::codec::Message;
use crate::wire::protocol::{Empty, Handle, SqlDropFork, SqlFork};

/// Copies a database under another name and opens the copy.
pub(super) fn fork(handles: &Handles, body: &[u8]) -> Answered {
    let asked = SqlFork::decode(body)?;
    let mut fork = handles.database(asked.handle)?.fork(&asked.name).backup(asked.backup).run_jobs(asked.run_jobs);
    if let Some(ttl) = asked.ttl {
        fork = fork.ttl(Duration::from_millis(ttl));
    }
    Ok(Handle { handle: handles.open.keep(fork.open()?) }.encode())
}

pub(super) fn drop(handles: &Handles, body: &[u8]) -> Answered {
    handles.database(SqlDropFork::decode(body)?.handle)?.drop()?;
    Ok(Empty {}.encode())
}

#[cfg(test)]
#[path = "sql_fork_tests.rs"]
mod tests;
