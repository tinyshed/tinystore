def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        if s.count(old) != 1:
            raise SystemExit(f"{p}: expected one of {old[:60]!r}: {s.count(old)}")
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='\n').write(s)

edit('crates/tinystore/src/transaction.rs', [
("""    /// Refuses a handle kept in another file than the transaction's, `place`:
    /// what it wrote would not commit with the rest.""", """    /// Runs `hook` once the transaction commits, while its writer is still
    /// held, so that what commits of one file hand over comes in their order;
    /// a rollback runs nothing. A transaction of the store that took no
    /// handle in yet runs it at its commit, or when its function returns, if
    /// it never began on a file.
    #[cfg_attr(not(feature = "channels"), expect(dead_code, reason = "only a channel's messages wait for a commit"))]
    pub(crate) fn after_commit(&self, hook: Box<dyn FnOnce()>) {
        self.writer.after_commit(hook);
    }

    /// Refuses a handle kept in another file than the transaction's, `place`:
    /// what it wrote would not commit with the rest."""),
("""    /// Runs `work` on the writer the transaction holds.
    fn on(&self, work: &mut dyn FnMut(&SqlTx<'_>) -> Result<()>) -> Result<()>;
}""", """    /// Runs `work` on the writer the transaction holds.
    fn on(&self, work: &mut dyn FnMut(&SqlTx<'_>) -> Result<()>) -> Result<()>;

    /// Keeps `hook` for after the commit.
    fn after_commit(&self, hook: Box<dyn FnOnce()>);
}"""),
("""    fn on(&self, work: &mut dyn FnMut(&SqlTx<'_>) -> Result<()>) -> Result<()> {
        work(self.raw)
    }
}""", """    fn on(&self, work: &mut dyn FnMut(&SqlTx<'_>) -> Result<()>) -> Result<()> {
        work(self.raw)
    }

    fn after_commit(&self, hook: Box<dyn FnOnce()>) {
        self.raw.after_commit(hook);
    }
}"""),
("""struct OfStore<'f> {
    files: &'f [Arc<File>],
    /// The transaction once it began, and what an error calls its file.
    begun: RefCell<Option<(Begun<'f>, String)>>,
    /// This thread marked inside a transaction of each file, in their order.
    marks: Vec<Mark>,
}

#[cfg(any(feature = "kv", feature = "jobs"))]
impl OfStore<'_> {
    fn commit(&self) -> Result<()> {
        match self.begun.borrow_mut().take() {
            Some((begun, _)) => begun.commit(),
            None => Ok(()),
        }
    }
}""", """struct OfStore<'f> {
    files: &'f [Arc<File>],
    /// The transaction once it began, and what an error calls its file.
    begun: RefCell<Option<(Begun<'f>, String)>>,
    /// This thread marked inside a transaction of each file, in their order.
    marks: Vec<Mark>,
    /// What asked to run after the commit before the transaction began.
    early: Committed,
}

#[cfg(any(feature = "kv", feature = "jobs"))]
impl OfStore<'_> {
    fn commit(&self) -> Result<()> {
        match self.begun.borrow_mut().take() {
            Some((begun, _)) => begun.commit(),
            None => {
                self.early.run();
                Ok(())
            }
        }
    }
}"""),
("""        *begun = Some((self.files[at].begin(&self.marks[at])?, place.to_owned()));
        Ok(())
    }""", """        let began = self.files[at].begin(&self.marks[at])?;
        began.tx().committed().append(std::mem::take(&mut *self.early.0.borrow_mut()).into());
        *begun = Some((began, place.to_owned()));
        Ok(())
    }"""),
("""        let Some((begun, _)) = begun.as_ref() else {
            return Err(Error::internal("a call in a transaction that took no handle in"));
        };
        work(&begun.tx())
    }
}""", """        let Some((begun, _)) = begun.as_ref() else {
            return Err(Error::internal("a call in a transaction that took no handle in"));
        };
        work(&begun.tx())
    }

    fn after_commit(&self, hook: Box<dyn FnOnce()>) {
        match self.begun.borrow().as_ref() {
            Some((begun, _)) => begun.tx().after_commit(hook),
            None => self.early.0.borrow_mut().push(hook),
        }
    }
}"""),
("""            let writer = OfStore { files, begun: RefCell::new(None), marks };""", """            let writer = OfStore { files, begun: RefCell::new(None), marks, early: Committed::default() };"""),
("""fn in_savepoint<T>(raw: &SqlTx<'_>, work: impl FnOnce() -> Result<T>) -> Result<T> {
    let failed = |error| sql_error("a call's savepoint", error);
    raw.execute_batch(SAVEPOINT).map_err(failed)?;
    match work() {
        Ok(value) => raw.execute_batch(RELEASE).map_err(failed).map(|()| value),
        Err(error) => {
            raw.execute_batch(ROLLBACK_TO).and_then(|()| raw.execute_batch(RELEASE)).map_err(failed)?;
            Err(error)
        }
    }
}""", """fn in_savepoint<T>(raw: &SqlTx<'_>, work: impl FnOnce() -> Result<T>) -> Result<T> {
    let failed = |error| sql_error("a call's savepoint", error);
    raw.execute_batch(SAVEPOINT).map_err(failed)?;
    let mark = raw.committed().mark();
    match work() {
        Ok(value) => raw.execute_batch(RELEASE).map_err(failed).map(|()| value),
        Err(error) => {
            raw.committed().take_back(mark);
            raw.execute_batch(ROLLBACK_TO).and_then(|()| raw.execute_batch(RELEASE)).map_err(failed)?;
            Err(error)
        }
    }
}"""),
])
print('ok')
