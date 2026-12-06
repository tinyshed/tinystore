def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        if s.count(old) != 1:
            raise SystemExit(f"{p}: expected one of {old[:60]!r}: {s.count(old)}")
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='\n').write(s)
edit('crates/tinystore/src/sqlite/mod.rs', [
("""    pub(crate) fn after_commit(&self, hook: Box<dyn FnOnce()>) {
        self.committed.0.borrow_mut().push(hook);
    }""", """    pub(crate) fn after_commit(&self, hook: Box<dyn FnOnce()>) {
        self.committed.push(hook);
    }"""),
("""    /// Where the next call's hooks begin, to take them back if it fails.""", """    pub(crate) fn push(&self, hook: Box<dyn FnOnce()>) {
        self.0.borrow_mut().push(hook);
    }

    /// The hooks asked for so far, taken out.
    pub(crate) fn take(&self) -> Committed {
        Committed(RefCell::new(std::mem::take(&mut *self.0.borrow_mut())))
    }

    /// Where the next call's hooks begin, to take them back if it fails."""),
])
edit('crates/tinystore/src/transaction.rs', [
("""        began.tx().committed().append(std::mem::take(&mut *self.early.0.borrow_mut()).into());""", """        began.tx().committed().append(self.early.take());"""),
("""            None => self.early.0.borrow_mut().push(hook),""", """            None => self.early.push(hook),"""),
("""use crate::sqlite::{Begun, Mark};""", """use crate::sqlite::{Begun, Committed, Mark};"""),
])
edit('crates/tinystore/Cargo.toml', [
("""# locks and semaphores in the memory of the store's process, their fences
# from an epoch kept in kv.db
locks = ["kv"]""", """# locks and semaphores in the memory of the store's process, their fences
# from an epoch kept in kv.db
locks = ["kv"]
# messages published to whoever listens now, in memory, those of a
# transaction released at its commit
channels = ["store"]"""),
])
print('ok')
