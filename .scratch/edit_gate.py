def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        if s.count(old) != 1:
            raise SystemExit(f"{p}: expected one of {old[:60]!r}: {s.count(old)}")
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='\n').write(s)
edit('crates/tinystore/src/sqlite/mod.rs', [
("""    /// must not block: every commit after it waits.
    pub(crate) fn after_commit(&self, hook: Box<dyn FnOnce()>) {""", """    /// must not block: every commit after it waits.
    #[cfg(feature = "channels")]
    pub(crate) fn after_commit(&self, hook: Box<dyn FnOnce()>) {"""),
("""    pub(crate) fn push(&self, hook: Box<dyn FnOnce()>) {""", """    #[cfg(feature = "channels")]
    pub(crate) fn push(&self, hook: Box<dyn FnOnce()>) {"""),
("""    /// The hooks asked for so far, taken out.
    pub(crate) fn take(&self) -> Committed {""", """    /// The hooks asked for so far, taken out.
    #[cfg(feature = "channels")]
    pub(crate) fn take(&self) -> Committed {"""),
("""    /// file once calls before it had asked for some.
    pub(crate) fn append(&self, earlier: Committed) {""", """    /// file once calls before it had asked for some.
    #[cfg(feature = "channels")]
    pub(crate) fn append(&self, earlier: Committed) {"""),
])
edit('crates/tinystore/src/transaction.rs', [
("""    #[cfg_attr(not(feature = "channels"), expect(dead_code, reason = "only a channel's messages wait for a commit"))]
    pub(crate) fn after_commit(&self, hook: Box<dyn FnOnce()>) {""", """    #[cfg(feature = "channels")]
    pub(crate) fn after_commit(&self, hook: Box<dyn FnOnce()>) {"""),
("""    /// Keeps `hook` for after the commit.
    fn after_commit(&self, hook: Box<dyn FnOnce()>);""", """    /// Keeps `hook` for after the commit.
    #[cfg(feature = "channels")]
    fn after_commit(&self, hook: Box<dyn FnOnce()>);"""),
("""        work(self.raw)
    }

    fn after_commit(&self, hook: Box<dyn FnOnce()>) {
        self.raw.after_commit(hook);
    }""", """        work(self.raw)
    }

    #[cfg(feature = "channels")]
    fn after_commit(&self, hook: Box<dyn FnOnce()>) {
        self.raw.after_commit(hook);
    }"""),
("""        work(&begun.tx())
    }

    fn after_commit(&self, hook: Box<dyn FnOnce()>) {""", """        work(&begun.tx())
    }

    #[cfg(feature = "channels")]
    fn after_commit(&self, hook: Box<dyn FnOnce()>) {"""),
("""        let began = self.files[at].begin(&self.marks[at])?;
        began.tx().committed().append(self.early.take());
        *begun = Some((began, place.to_owned()));""", """        let began = self.files[at].begin(&self.marks[at])?;
        #[cfg(feature = "channels")]
        began.tx().committed().append(self.early.take());
        *begun = Some((began, place.to_owned()));"""),
])
print('ok')
