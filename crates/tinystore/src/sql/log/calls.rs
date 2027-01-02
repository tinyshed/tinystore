//! What writes a database's logs: each call as a value, which runs in a
//! commit here, or goes to the home of the copy its file is.

use std::sync::Arc;
use std::time::Duration;

use super::readers::Of;
use super::rows::{self, Compacting, HISTORY, MIGRATIONS, Opened};
use super::table;
use crate::clock::unix_millis;
use crate::sql::database::Database;
use crate::sql::engine::Base;
use crate::sql::values::Value;
use crate::sqlite::{Tx, own_work};
use crate::{Error, ErrorKind, Result};

/// A call that writes a log. Its answer is a number: the entry's that was
/// appended, and otherwise whether there was anything to do.
#[derive(Clone, Debug)]
pub(crate) enum LogCall {
    Open { log: String, keep: Option<Duration> },
    Append { log: String, key: String, value: Value, if_seq: Option<u64> },
    Compact { log: String, key: String, made: Compacting },
    Delete { log: String, key: String },
    Drop { log: String },
    OpenChanges { table: String, keep: Option<Duration> },
    DropChanges { table: String },
}

impl LogCall {
    /// What it writes, as an error names it: `log edits: key "7"`.
    pub(crate) fn describe(&self) -> String {
        match self {
            LogCall::Open { log, .. } | LogCall::Drop { log } => format!("log {log}"),
            LogCall::Append { log, key, .. } | LogCall::Compact { log, key, .. } | LogCall::Delete { log, key } => {
                key_of(log, key)
            }
            LogCall::OpenChanges { table, .. } | LogCall::DropChanges { table } => format!("changes of {table}"),
        }
    }

    fn weight(&self) -> usize {
        match self {
            LogCall::Append { key, value, .. } => key.len() + value.size() + 32,
            LogCall::Compact { key, made, .. } => key.len() + made.state.size() + 32,
            _ => 0,
        }
    }

    /// Runs it in a shared commit. A refusal writes nothing, so it comes
    /// back as an answer of the commit, without the name of the file that a
    /// write's own failure carries.
    fn run_grouped(&self, tx: &Tx<'_>, base: &Arc<Base>) -> Result<Result<u64>> {
        match self.run(tx, base) {
            Err(error) if matches!(error.kind(), ErrorKind::Conflict | ErrorKind::NotFound | ErrorKind::Invalid) => {
                Ok(Err(error))
            }
            ran => ran.map(Ok),
        }
    }

    /// Runs it on the writer: what it refuses, it refuses before it wrote.
    pub(super) fn run(&self, tx: &Tx<'_>, base: &Arc<Base>) -> Result<u64> {
        match self {
            LogCall::Open { log, keep } => rows::open(tx, log, *keep).map(|()| 1),
            LogCall::Append { log, key, value, if_seq } => {
                let seq = rows::append(tx, (log, key), (value, *if_seq), unix_millis(base.now()))?;
                wake_after(tx, base, Of::Key { log: log.clone(), key: key.clone() });
                Ok(seq)
            }
            LogCall::Compact { log, key, made } => rows::compact(tx, (log, key), made).map(|()| made.through),
            LogCall::Delete { log, key } => {
                let deleted = rows::delete(tx, (log, key))?;
                wake_after(tx, base, Of::Key { log: log.clone(), key: key.clone() });
                Ok(u64::from(deleted))
            }
            LogCall::Drop { log } => {
                let dropped = rows::is_kept(tx)? && rows::drop_log(tx, log)?;
                Ok(u64::from(dropped))
            }
            LogCall::OpenChanges { table, keep } => table::follow(tx, table, *keep).map(|()| 1),
            LogCall::DropChanges { table } => Ok(u64::from(rows::is_kept(tx)? && table::unfollow(tx, table)?)),
        }
    }
}

/// `log edits: key "7"`
pub(super) fn key_of(log: &str, key: &str) -> String {
    format!("log {log}: key {key:?}")
}

/// Wakes the readers of `of` once the commit is in the file, or may be: they
/// read it to know.
fn wake_after(tx: &Tx<'_>, base: &Arc<Base>, of: Of) {
    let base = Arc::downgrade(base);
    tx.after_commit_or_unknown(Box::new(move |_| {
        if let Some(base) = base.upgrade() {
            base.readers.wake(&of);
        }
    }));
}

impl Database {
    /// Runs a call that writes a log in the next shared commit, or at the
    /// home of the copy the file is.
    pub(crate) fn write_log(&self, call: LogCall) -> Result<u64> {
        #[cfg(feature = "replication")]
        if self.file().is_copy() {
            return self.pass_a_log_call_on(&call).map_err(self.failed_log(&call));
        }
        let (base, fail) = (Arc::clone(self.base()), self.failed_log(&call));
        self.file().write(call.weight(), move |tx| call.run_grouped(tx, &base)).flatten().map_err(fail)
    }

    /// `write_log` without waiting: `done` is called on the thread that
    /// commits it, or that waits for a copy's home.
    #[cfg(any(feature = "wire", feature = "async"))]
    pub(crate) fn write_log_then(&self, call: LogCall, done: impl FnOnce(Result<u64>) + Send + 'static) {
        #[cfg(feature = "replication")]
        if self.file().is_copy() {
            let db = self.clone();
            std::thread::spawn(move || done(db.write_log(call)));
            return;
        }
        let (weight, base, fail) = (call.weight(), Arc::clone(self.base()), self.failed_log(&call));
        let write = move |tx: &Tx<'_>| call.run_grouped(tx, &base);
        self.file().submit(weight, write, move |wrote| done(wrote.flatten().map_err(fail)));
    }

    /// Runs a call that opens a log, after the tables logs are kept in are
    /// there, and not at all where `is_open` finds nothing left to write.
    pub(super) fn open_log(
        &self,
        call: LogCall,
        is_open: impl FnOnce(&rusqlite::Connection) -> Result<bool>,
    ) -> Result<()> {
        let fail = self.failed_log(&call);
        if self.file().is_copy() {
            let open = self.file().read(|connection| Ok(rows::is_kept(connection)? && is_open(connection)?));
            return if open.map_err(fail)? { Ok(()) } else { self.write_log(call).map(drop) };
        }
        self.file().migrate(HISTORY, MIGRATIONS).map_err(&fail)?;
        if self.file().read(is_open).map_err(fail)? {
            return Ok(());
        }
        own_work(|| self.write_log(call)).map(drop)
    }

    #[cfg(feature = "replication")]
    fn pass_a_log_call_on(&self, call: &LogCall) -> Result<u64> {
        crate::sql::forward::pass_a_log_call_on(&self.store()?, self.name(), call)
    }

    /// Opens what a call of another node asks for, whose own handle opened it
    /// on a copy; then runs the call.
    #[cfg(feature = "replication")]
    pub(crate) fn write_log_of_a_copy(&self, call: LogCall) -> Result<u64> {
        if matches!(call, LogCall::Open { .. } | LogCall::OpenChanges { .. }) {
            self.open_log(call, |_| Ok(false))?;
            return Ok(1);
        }
        self.write_log(call)
    }

    pub(super) fn failed_log(&self, call: &LogCall) -> impl Fn(Error) -> Error + Clone + Send + 'static + use<> {
        let (what, database) = (call.describe(), self.shown());
        move |error| error.within(&what).within(&database)
    }

    /// Takes out what the file's logs keep no longer, a bounded step a commit.
    pub(crate) fn expire_logs(&self) -> Result<()> {
        let now = unix_millis(self.now());
        let due = |connection: &rusqlite::Connection| {
            Ok::<_, Error>(rows::is_kept(connection)? && super::upkeep::is_due(connection, now)?)
        };
        if self.file().is_copy() || !self.file().read(due)? {
            return Ok(());
        }
        while own_work(|| self.file().write(0, move |tx| super::upkeep::step(tx, now)))? {}
        Ok(())
    }

    /// The log `name` as the file holds it.
    pub(super) fn held_log(&self, name: &str) -> Result<Option<Opened>> {
        self.file()
            .read(|connection| if rows::is_kept(connection)? { Opened::held(connection, name) } else { Ok(None) })
    }
}
