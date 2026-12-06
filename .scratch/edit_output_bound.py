def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        if s.count(old) != 1:
            raise SystemExit(f"{p}: expected one of {old[:70]!r}: {s.count(old)}")
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='\n').write(s)
edit('crates/tinystore/src/wire/mod.rs', [
("""    /// The DATA bytes the client takes before it grants more.
    pub(crate) credit: u64,
    pub(crate) max_body: usize,
}""", """    /// The DATA bytes the client takes before it grants more.
    pub(crate) credit: u64,
    pub(crate) max_body: usize,
    /// The bytes the connection owes its client, queued and not yet taken.
    #[cfg(feature = "channels")]
    pub(crate) owed: std::sync::Arc<dyn Fn() -> usize + Send + Sync>,
    /// Runs a task once what the connection owes fell below its low mark.
    #[cfg(feature = "channels")]
    pub(crate) when_drained: std::sync::Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>,
}"""),
])
edit('crates/tinystore/src/wire/session.rs', [
("""/// Requests read from a connection at once that send its point reads to the""", """/// What a connection owes its client below which the subscriptions that
/// stopped for its output go on.
#[cfg(feature = "channels")]
const OUTPUT_LOW: usize = 1 << 20;

/// Requests read from a connection at once that send its point reads to the"""),
("""    /// The connection's HELLO admitted it to read only.
    read_only: AtomicBool,""", """    /// The connection's HELLO admitted it to read only.
    read_only: AtomicBool,
    /// What waits for the output to drain: subscriptions that stopped while
    /// the connection owed its client too much.
    #[cfg(feature = "channels")]
    waiting_output: Mutex<Vec<Box<dyn FnOnce() + Send>>>,"""),
("""            read_only: AtomicBool::new(false),
            ready: Condvar::new(),""", """            read_only: AtomicBool::new(false),
            #[cfg(feature = "channels")]
            waiting_output: Mutex::new(Vec::new()),
            ready: Condvar::new(),"""),
("""    pub(crate) fn take_ready(&self) -> Vec<u8> {
        self.shared.lock_output().take_all()
    }""", """    pub(crate) fn take_ready(&self) -> Vec<u8> {
        let taken = self.shared.lock_output().take_all();
        self.shared.drained();
        taken
    }"""),
("""    pub(crate) fn take_ready_into(&self, into: &mut [u8]) -> usize {
        self.shared.lock_output().take_into(into)
    }""", """    pub(crate) fn take_ready_into(&self, into: &mut [u8]) -> usize {
        let taken = self.shared.lock_output().take_into(into);
        self.shared.drained();
        taken
    }"""),
("""    pub(crate) fn take(&self, wait: Duration) -> Vec<u8> {
        self.awaited(wait).take_all()
    }""", """    pub(crate) fn take(&self, wait: Duration) -> Vec<u8> {
        let taken = self.awaited(wait).take_all();
        self.shared.drained();
        taken
    }"""),
("""    pub(crate) fn take_into(&self, wait: Duration, into: &mut [u8]) -> usize {
        self.awaited(wait).take_into(into)
    }""", """    pub(crate) fn take_into(&self, wait: Duration, into: &mut [u8]) -> usize {
        let taken = self.awaited(wait).take_into(into);
        self.shared.drained();
        taken
    }"""),
("""    fn send(&self, frames: &[Frame]) {
        self.queue(frames, 0);
    }""", """    fn send(&self, frames: &[Frame]) {
        self.queue(frames, 0);
    }

    /// Runs what waited for the output once it owes less than its low mark.
    fn drained(&self) {
        #[cfg(feature = "channels")]
        {
            let mut waiting = self.waiting_output.lock().unwrap_or_else(PoisonError::into_inner);
            if waiting.is_empty() || self.owed() > OUTPUT_LOW {
                return;
            }
            for task in std::mem::take(&mut *waiting) {
                self.workers.run(task);
            }
        }
    }

    /// The bytes queued for the client and not yet taken by the host.
    #[cfg(feature = "channels")]
    fn owed(&self) -> usize {
        let output = self.lock_output();
        output.bytes.len() - output.read
    }

    /// Runs `task` once the output drains; at once when it has already.
    #[cfg(feature = "channels")]
    fn when_drained(&self, task: Box<dyn FnOnce() + Send>) {
        self.waiting_output.lock().unwrap_or_else(PoisonError::into_inner).push(task);
        self.drained();
    }"""),
("""            credit: input.stream_credit,
            max_body: input.max_body.unwrap_or(HELLO_MOST),
        }
    }

    /// What an sql stream that sends DATA needs of the session.""", """            credit: input.stream_credit,
            max_body: input.max_body.unwrap_or(HELLO_MOST),
            #[cfg(feature = "channels")]
            owed: {
                let owing = Arc::downgrade(self);
                Arc::new(move || owing.upgrade().map_or(0, |shared| shared.owed()))
            },
            #[cfg(feature = "channels")]
            when_drained: {
                let draining = Arc::downgrade(self);
                Arc::new(move |task| {
                    if let Some(shared) = draining.upgrade() {
                        shared.when_drained(task);
                    }
                })
            },
        }
    }

    /// What an sql stream that sends DATA needs of the session."""),
])
edit('crates/tinystore/src/wire/channels.rs', [
("""/// What a batch costs beyond its messages: its own heads and the count of
/// what was missed.
const BATCH_HEAD: usize = 32;""", """/// What a batch costs beyond its messages: its own heads and the count of
/// what was missed.
const BATCH_HEAD: usize = 32;

/// What a connection may owe its client before its subscriptions stop for
/// it: past it they fall behind, rather than grow the server's memory.
const OUTPUT_BOUND: usize = 8 << 20;

/// The batches a subscription sends before it gives the worker to another.
const TURN: usize = 4;"""),
("""    fn drain(self: &Arc<Self>) {
        let Some((log, reader)) = self.place.get() else { return };
        loop {""", """    fn drain(self: &Arc<Self>) {
        let Some((log, reader)) = self.place.get() else { return };
        for sent in 0.. {
            if sent == TURN {
                let drain = Arc::clone(self);
                return (self.link.spawn)(Box::new(move || drain.drain()));
            }
            if (self.link.owed)() > OUTPUT_BOUND {
                return self.wait_for_output();
            }"""),
("""    /// Stops draining; says whether to stay stopped. A message that came""", """    /// Stops until the connection's output drains.
    fn wait_for_output(self: &Arc<Self>) {
        lock(&self.draining).scheduled = false;
        let woken = Arc::downgrade(self);
        (self.link.when_drained)(Box::new(move || {
            if let Some(subscribed) = woken.upgrade() {
                subscribed.wake();
            }
        }));
    }

    /// Stops draining; says whether to stay stopped. A message that came"""),
])
print('ok')
