def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        if s.count(old) != 1:
            raise SystemExit(f"{p}: expected one of {old[:60]!r}: {s.count(old)}")
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='\n').write(s)

edit('crates/tinystore/src/sqlite/group.rs', [
("use super::{GroupLimits, Tx};", "use super::{Committed, GroupLimits, Tx};"),
("""/// Runs a batch in one transaction, each write in a savepoint, and says how
/// each one ended.
fn commit(connection: &Connection, batch: &[Arc<Write>]) -> Vec<Result<()>> {
    if batch.is_empty() {
        return Vec::new();
    }
    if let Err(error) = execute(connection, BEGIN) {
        let failure = sql_error("a grouped commit: its transaction", error);
        return batch.iter().map(|_| Err(failure.duplicate())).collect();
    }
    let answers: Vec<Result<()>> = batch.iter().map(|write| run(connection, write.take_work())).collect();
    let Err(error) = execute(connection, COMMIT) else {
        return answers;
    };""", """/// Runs a batch in one transaction, each write in a savepoint, and says how
/// each one ended. What the writes that succeeded asked to run once they
/// commit runs after the commit, in their order, the writer still held.
fn commit(connection: &Connection, batch: &[Arc<Write>]) -> Vec<Result<()>> {
    if batch.is_empty() {
        return Vec::new();
    }
    if let Err(error) = execute(connection, BEGIN) {
        let failure = sql_error("a grouped commit: its transaction", error);
        return batch.iter().map(|_| Err(failure.duplicate())).collect();
    }
    let committed = Committed::default();
    let answers: Vec<Result<()>> = batch.iter().map(|write| run(connection, write.take_work(), &committed)).collect();
    let Err(error) = execute(connection, COMMIT) else {
        committed.run();
        return answers;
    };"""),
("""/// Runs one write in a savepoint, which it keeps when the write succeeds and
/// rolls back when it fails or panics.
fn run(connection: &Connection, work: Option<Work>) -> Result<()> {
    let Some(work) = work else {
        return Err(Error::internal("a grouped write ran twice"));
    };
    execute(connection, SAVEPOINT).map_err(|error| sql_error("a grouped write: its savepoint", error))?;
    let tx = Tx::new(connection);
    let outcome = catch_unwind(AssertUnwindSafe(|| work(&tx)))
        .unwrap_or_else(|_| Err(Error::internal("a grouped write panicked")));
    if outcome.is_ok() {
        if let Err(error) = execute(connection, RELEASE) {
            undo(connection);
            return Err(sql_error("a grouped write: its savepoint", error));
        }
        return Ok(());
    }
    undo(connection);
    outcome
}""", """/// Runs one write in a savepoint, which it keeps when the write succeeds and
/// rolls back when it fails or panics, its hooks with it.
fn run(connection: &Connection, work: Option<Work>, committed: &Committed) -> Result<()> {
    let Some(work) = work else {
        return Err(Error::internal("a grouped write ran twice"));
    };
    execute(connection, SAVEPOINT).map_err(|error| sql_error("a grouped write: its savepoint", error))?;
    let mark = committed.mark();
    let tx = Tx::new(connection, committed);
    let outcome = catch_unwind(AssertUnwindSafe(|| work(&tx)))
        .unwrap_or_else(|_| Err(Error::internal("a grouped write panicked")));
    if outcome.is_ok() {
        if let Err(error) = execute(connection, RELEASE) {
            undo(connection);
            committed.take_back(mark);
            return Err(sql_error("a grouped write: its savepoint", error));
        }
        return Ok(());
    }
    undo(connection);
    committed.take_back(mark);
    outcome
}"""),
])

edit('crates/tinystore/src/sqlite/file.rs', [
("""        let mut open = Open { connection, finished: false };
        let value = work(&Tx::new(connection))?;
        open.finished = true;
        self.commit(connection)?;
        Ok(value)""", """        let mut open = Open { connection, finished: false };
        let committed = Committed::default();
        let value = work(&Tx::new(connection, &committed))?;
        open.finished = true;
        self.commit(connection)?;
        committed.run();
        Ok(value)"""),
("""pub(crate) struct Begun<'f> {
    file: &'f File,
    connection: MutexGuard<'f, Connection>,
    committed: bool,
}""", """pub(crate) struct Begun<'f> {
    file: &'f File,
    connection: MutexGuard<'f, Connection>,
    hooks: Committed,
    committed: bool,
}"""),
("""    /// The writer inside the transaction.
    pub(crate) fn tx(&self) -> Tx<'_> {
        Tx::new(&self.connection)
    }

    pub(crate) fn commit(mut self) -> Result<()> {
        self.committed = true;
        self.file.commit(&self.connection)
    }""", """    /// The writer inside the transaction.
    pub(crate) fn tx(&self) -> Tx<'_> {
        Tx::new(&self.connection, &self.hooks)
    }

    /// Commits, then runs what the calls asked to run once it did, the
    /// writer still held.
    pub(crate) fn commit(mut self) -> Result<()> {
        self.committed = true;
        self.file.commit(&self.connection)?;
        self.hooks.run();
        Ok(())
    }"""),
("""        Ok(Begun { file: self, connection, committed: false })""", """        Ok(Begun { file: self, connection, hooks: Committed::default(), committed: false })"""),
])
print('ok')
