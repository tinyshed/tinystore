import sys
p = sys.argv[1]
s = open(p, encoding='utf-8').read()
def rep(old, new, count=1):
    global s
    if s.count(old) != count:
        raise SystemExit(f"expected {count} of: {old[:60]!r}, found {s.count(old)}")
    s = s.replace(old, new)
rep("""    #[cfg(feature = "config")]
    config: config::Configs,
    #[cfg(feature = "jobs")]
    jobs: jobs::Handles,""", """    #[cfg(feature = "config")]
    config: config::Configs,
    #[cfg(feature = "locks")]
    locks: Arc<locks::Holds>,
    #[cfg(feature = "jobs")]
    jobs: jobs::Handles,""")
rep("""            #[cfg(feature = "config")]
            config: config::Configs::default(),
            #[cfg(feature = "jobs")]
            jobs: jobs::Handles::default(),""", """            #[cfg(feature = "config")]
            config: config::Configs::default(),
            #[cfg(feature = "locks")]
            locks: Arc::default(),
            #[cfg(feature = "jobs")]
            jobs: jobs::Handles::default(),""")
rep("""            #[cfg(feature = "backup")]
            Route::Backup => self.backup(input, stream, &body),
            Route::Worker => {""", """            #[cfg(feature = "backup")]
            Route::Backup => self.backup(input, stream, &body),
            #[cfg(feature = "locks")]
            Route::Hold => self.hold(stream, &body),
            Route::Worker => {""")
rep("""    /// Starts a client's worker: the stream's `RESPONSE`, then the jobs it""", """    /// Asks for the key a hold names; the stream's RESPONSE goes once the key
    /// is given, from whichever thread lets it go.
    #[cfg(feature = "locks")]
    fn hold(self: &Arc<Self>, stream: u32, body: &[u8]) {
        let answering = Arc::downgrade(self);
        let answer: locks::Answering = Box::new(move |answered| {
            if let Some(shared) = answering.upgrade() {
                shared.answer(stream, answered);
            }
        });
        if let Err(failure) = guarded(|| locks::hold(&self.store, &self.locks, stream, body, answer)) {
            self.locks.cancel(stream);
            self.answer(stream, Err(failure));
        }
    }

    /// Starts a client's worker: the stream's `RESPONSE`, then the jobs it""")
rep("""        #[cfg(feature = "backup")]
        if self.backups.cancel(stream) {
            return;
        }""", """        #[cfg(feature = "backup")]
        if self.backups.cancel(stream) {
            return;
        }
        #[cfg(feature = "locks")]
        if self.locks.cancel(stream) {
            return self.answer(stream, Err(Failure::cancelled("the client cancelled its hold")));
        }""")
rep("""            #[cfg(feature = "config")]
            0x07 => config::call(&self.store, &self.config, method, body, self.read_only.load(Ordering::Relaxed)),
            _ => Err(Failure::unimplemented(format!("method {method:#06x}"))),""", """            #[cfg(feature = "config")]
            0x07 => config::call(&self.store, &self.config, method, body, self.read_only.load(Ordering::Relaxed)),
            #[cfg(feature = "locks")]
            0x09 => locks::call(&self.store, method, body),
            _ => Err(Failure::unimplemented(format!("method {method:#06x}"))),""")
rep("""        #[cfg(feature = "backup")]
        0x08 => Route::Backup,
        _ => Route::Worker,""", """        #[cfg(feature = "backup")]
        0x08 => Route::Backup,
        #[cfg(feature = "locks")]
        0x09 => locks::route(method),
        _ => Route::Worker,""")
rep("""    let backup = cfg!(feature = "backup").then_some("backup");
    let engines = [Some("kv"), config, jobs, sql, blobs, records, metrics, backup];""", """    let backup = cfg!(feature = "backup").then_some("backup");
    let locks = cfg!(feature = "locks").then_some("locks");
    let engines = [Some("kv"), config, locks, jobs, sql, blobs, records, metrics, backup];""")
rep("""        #[cfg(feature = "config")]
        self.shared.config.end();
        #[cfg(feature = "backup")]
        self.shared.backups.end_all("the connection is gone");""", """        #[cfg(feature = "config")]
        self.shared.config.end();
        #[cfg(feature = "locks")]
        self.shared.locks.end();
        #[cfg(feature = "backup")]
        self.shared.backups.end_all("the connection is gone");""")
open(p, 'w', encoding='utf-8', newline='\n').write(s)
print("ok")
