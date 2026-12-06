import sys
def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        if s.count(old) != 1:
            raise SystemExit(f"{p}: expected one of {old[:70]!r}: {s.count(old)}")
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='\n').write(s)
S='crates/tinystore/src/wire/session.rs'
edit(S, [
("""use super::Route;
#[cfg(feature = "backup")]
use super::backup;
#[cfg(feature = "blobs")]
use super::blobs;""", """use super::Route;
#[cfg(feature = "backup")]
use super::backup;
#[cfg(feature = "blobs")]
use super::blobs;
#[cfg(feature = "channels")]
use super::channels;"""),
("""    #[cfg(feature = "locks")]
    locks: Arc<locks::Holds>,
    #[cfg(feature = "jobs")]
    jobs: jobs::Handles,""", """    #[cfg(feature = "locks")]
    locks: Arc<locks::Holds>,
    #[cfg(feature = "channels")]
    channels: channels::Subscriptions,
    #[cfg(feature = "jobs")]
    jobs: jobs::Handles,"""),
("""            #[cfg(feature = "locks")]
            locks: Arc::default(),
            #[cfg(feature = "jobs")]""", """            #[cfg(feature = "locks")]
            locks: Arc::default(),
            #[cfg(feature = "channels")]
            channels: channels::Subscriptions::default(),
            #[cfg(feature = "jobs")]"""),
("""            #[cfg(feature = "locks")]
            Route::Hold => self.hold(stream, &body),
            Route::Worker => {""", """            #[cfg(feature = "locks")]
            Route::Hold => self.hold(stream, &body),
            #[cfg(feature = "channels")]
            Route::Subscribe => self.subscribe(input, stream, &body),
            Route::Worker => {"""),
("""    /// Asks for the key a hold names; the stream's RESPONSE goes once the key""", """    /// Registers a subscription: the stream's RESPONSE once the store has it,
    /// then its batches as DATA within the client's credit.
    #[cfg(feature = "channels")]
    fn subscribe(self: &Arc<Self>, input: &Input, stream: u32, body: &[u8]) {
        let link = self.stream_link(input, stream);
        match guarded(|| channels::subscribe(&self.store, &self.channels, stream, body, link)) {
            Ok(subscribed) => {
                self.send(&[Frame::new(Kind::Response, stream, Empty {}.encode())]);
                subscribed.begin();
            }
            Err(failure) => self.answer(stream, Err(failure)),
        }
    }

    /// Asks for the key a hold names; the stream's RESPONSE goes once the key"""),
("""        #[cfg(feature = "locks")]
        if self.locks.cancel(stream) {""", """        #[cfg(feature = "channels")]
        if self.channels.cancel(stream) {
            return;
        }
        #[cfg(feature = "locks")]
        if self.locks.cancel(stream) {"""),
("""        #[cfg(feature = "backup")]
        self.backups.grant(frame.stream, granted);
    }""", """        #[cfg(feature = "backup")]
        self.backups.grant(frame.stream, granted);
        #[cfg(feature = "channels")]
        self.channels.grant(frame.stream, granted);
    }"""),
("""        #[cfg(feature = "config")]
        self.shared.config.go_away();
    }""", """        #[cfg(feature = "config")]
        self.shared.config.go_away();
        #[cfg(feature = "channels")]
        self.shared.channels.go_away();
    }"""),
("""        #[cfg(feature = "locks")]
        self.shared.locks.end();""", """        #[cfg(feature = "locks")]
        self.shared.locks.end();
        #[cfg(feature = "channels")]
        self.shared.channels.end();"""),
("""            #[cfg(feature = "locks")]
            0x09 => locks::call(&self.store, method, body),""", """            #[cfg(feature = "locks")]
            0x09 => locks::call(&self.store, method, body),
            #[cfg(feature = "channels")]
            0x0a => channels::call(&self.store, method, body),"""),
("""            #[cfg(feature = "jobs")]
            0x02 => jobs::call_in(&self.jobs, tx, method, body, max_body),
            _ => Err(Failure::invalid(format!("method {method:#06x} does not run inside a transaction"))),""", """            #[cfg(feature = "jobs")]
            0x02 => jobs::call_in(&self.jobs, tx, method, body, max_body),
            #[cfg(feature = "channels")]
            0x0a => channels::call_in(&self.store, tx, method, body),
            _ => Err(Failure::invalid(format!("method {method:#06x} does not run inside a transaction"))),"""),
("""        #[cfg(feature = "locks")]
        0x09 => locks::route(method),""", """        #[cfg(feature = "locks")]
        0x09 => locks::route(method),
        #[cfg(feature = "channels")]
        0x0a => channels::route(method),"""),
("""    let locks = cfg!(feature = "locks").then_some("locks");
    let engines = [Some("kv"), config, locks, jobs, sql, blobs, records, metrics, backup];""", """    let locks = cfg!(feature = "locks").then_some("locks");
    let channels = cfg!(feature = "channels").then_some("channels");
    let engines = [Some("kv"), config, locks, channels, jobs, sql, blobs, records, metrics, backup];"""),
("""    #[cfg(any(feature = "blobs", feature = "records", feature = "metrics", feature = "config", feature = "backup"))]
    fn stream_link(""", """    #[cfg(any(
        feature = "blobs",
        feature = "records",
        feature = "metrics",
        feature = "config",
        feature = "backup",
        feature = "channels"
    ))]
    fn stream_link("""),
])
M='crates/tinystore/src/wire/mod.rs'
edit(M, [
("""#[cfg(feature = "blobs")]
mod blobs;""", """#[cfg(feature = "blobs")]
mod blobs;
#[cfg(feature = "channels")]
mod channels;"""),
("""    /// A hold, answered once its key is given, by whichever thread lets it go.
    #[cfg(feature = "locks")]
    Hold,""", """    /// A hold, answered once its key is given, by whichever thread lets it go.
    #[cfg(feature = "locks")]
    Hold,
    /// A subscription's batches, within the client's credit, until it cancels.
    #[cfg(feature = "channels")]
    Subscribe,"""),
("""#[cfg(any(feature = "blobs", feature = "records", feature = "metrics", feature = "config", feature = "backup"))]
pub(crate) type Spawn""", """#[cfg(any(
    feature = "blobs",
    feature = "records",
    feature = "metrics",
    feature = "config",
    feature = "backup",
    feature = "channels"
))]
pub(crate) type Spawn"""),
("""#[cfg(any(feature = "blobs", feature = "records", feature = "metrics", feature = "config", feature = "backup"))]
#[derive(Clone)]
pub(crate) struct Link {""", """#[cfg(any(
    feature = "blobs",
    feature = "records",
    feature = "metrics",
    feature = "config",
    feature = "backup",
    feature = "channels"
))]
#[derive(Clone)]
pub(crate) struct Link {"""),
])
T='crates/tinystore/src/wire/session_tests.rs'
edit(T, [
("""            #[cfg(feature = "locks")]
            Route::Hold => "call",""", """            #[cfg(feature = "locks")]
            Route::Hold => "call",
            #[cfg(feature = "channels")]
            Route::Subscribe => "download","""),
])
print('ok')
