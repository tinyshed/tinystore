//! kv's methods of the protocol, protocol/kv.wire: a handle on what a client
//! opened, and the calls on it. A handle holds rows, nil, an integer or bin,
//! so that the server reads what any language wrote.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::codec::{Message, Row};
use super::protocol::{
    Empty, Failure, Handle, KvAllowance, KvAnswer, KvBranch, KvBucketOpen, KvCall, KvCheck, KvCount, KvCountersOpen,
    KvEntry, KvFound, KvKept, KvList, KvOnceOpen, KvOutcome, KvPage, KvQuotaOpen, KvRateLimitOpen, KvResealed, KvTx,
    KvTxResults, KvWindowUse, KvWritten, method,
};
use super::{Lent, Route};
#[cfg(feature = "sql")]
use crate::Transaction;
use crate::clock::from_unix_millis;
use crate::engine::Home;
use crate::kv::{
    Allowance, Asked, Batch, Bucket, BucketBuilder, Cell, CellPage, Core, Counters, Hand, Handed, Kept, Kind, MAX_KEY,
    OnceEnd, OnceWaiter, Outcome, Place, Put, Quota, RateLimit, Raw, Scope, Stamp, Turn, Version, Waiting,
    Window as WindowUse, WriteOptions, once_rows,
};
#[cfg(feature = "sql")]
use crate::kv::{call_on_branch, call_on_key, claim_in, clear_work, delete_in, keep_in, kept_in};
use crate::limits::ANSWER_BYTES;
use crate::outcomes::Input;
use crate::sync::lock;
use crate::{Calendar, Error, Store, When, unix_millis};

/// What a connection opened, by handle.
#[derive(Debug, Default)]
pub(crate) struct Handles {
    open: super::ByHandle<Opened>,
    in_line: Arc<InLine>,
}

/// The allows of a connection that wait for their turn, by stream, each with
/// its place in line once it has one.
type InLine = Mutex<HashMap<u32, Option<Waiting>>>;

/// The most allows of one connection that wait at once, half its streams, so
/// that they leave the others to its other calls. One more is answered at
/// once, as an allow without a wait is.
const MOST_IN_LINE: usize = 512;

#[derive(Clone, Debug)]
enum Opened {
    Bucket(Bucket<()>),
    Counters(Counters),
    RateLimit(RateLimit),
    Quota(Quota),
    Once(Bucket<()>, Terms),
}

/// What a client opened once's answers with: past `fresh` an answer is stale,
/// and `aged`, the client reads how old an answer is. Only a client that knows
/// a build in the background sends `fresh`, so an older one is never handed
/// one it would read as a run of its own.
#[derive(Clone, Copy, Debug)]
struct Terms {
    fresh: Option<Duration>,
    aged: bool,
}

use super::Answered;

pub(crate) fn route(called: u16) -> Route {
    match called {
        method::KV_GET | method::KV_HAS | method::KV_ONCE_GET => Route::Inline,
        method::KV_SET | method::KV_CREATE | method::KV_TAKE | method::KV_DELETE | method::KV_EXPIRE => Route::Submit,
        method::KV_CLEAR | method::KV_TX | method::KV_ONCE_DELETE => Route::Submit,
        method::KV_COUNTERS_ADD | method::KV_COUNTERS_DELETE => Route::Submit,
        method::KV_ALLOW | method::KV_CHARGE | method::KV_REFUND | method::KV_RESET => Route::Submit,
        method::KV_ONCE_RUN => Route::Handover,
        _ => Route::Worker,
    }
}

/// Answers a call that runs to its end on this thread.
pub(crate) fn call(
    store: &Store,
    handles: &Handles,
    lent: Lent<'_>,
    called: u16,
    body: &[u8],
    (max_body, read_only): (usize, bool),
) -> Answered {
    match called {
        method::KV_BUCKET_OPEN => handles.open(open_bucket(store, lent, KvBucketOpen::decode(body)?, read_only)?),
        method::KV_COUNTERS_OPEN => handles.open(open_counters(store, KvCountersOpen::decode(body)?, read_only)?),
        method::KV_RATE_LIMIT_OPEN => handles.open(open_rate_limit(store, KvRateLimitOpen::decode(body)?, read_only)?),
        method::KV_QUOTA_OPEN => handles.open(open_quota(store, KvQuotaOpen::decode(body)?, read_only)?),
        method::KV_ONCE_OPEN => handles.open(open_once(store, lent, KvOnceOpen::decode(body)?, read_only)?),
        method::KV_GET => get(handles, KvCall::decode(body)?),
        method::KV_HAS => has(handles, KvCall::decode(body)?),
        method::KV_LIST => list(handles, KvList::decode(body)?, max_body),
        method::KV_COUNTERS_GET => {
            let call = KvCall::decode(body)?;
            Ok(KvCount { value: handles.counters(call.handle, &call.under)?.get(&*call.key)? }.encode())
        }
        method::KV_COUNTERS_CLEAR => {
            let branch = KvBranch::decode(body)?;
            handles.counters(branch.handle, &branch.under)?.clear()?;
            Ok(Empty {}.encode())
        }
        method::KV_RESEAL => {
            let branch = KvBranch::decode(body)?;
            Ok(KvResealed { count: handles.cleared(branch.handle, &branch.under)?.reseal()? }.encode())
        }
        method::KV_COUNT => {
            let branch = KvBranch::decode(body)?;
            let keys = handles.bucket(branch.handle, &branch.under)?.count()?;
            Ok(KvCount { value: i64::try_from(keys).unwrap_or(i64::MAX) }.encode())
        }
        method::KV_PEEK => limit(handles, called, KvCall::decode(body)?),
        method::KV_PAUSE => pause(handles, KvCall::decode(body)?),
        method::KV_ONCE_GET => {
            let (asked, _) = handles.asked(&KvCall::decode(body)?)?;
            Ok(answer(asked.kept()?.map(|kept| kept.raw)).encode())
        }
        method::KV_ONCE_CLAIM | method::KV_ONCE_KEEP => Err(outside_a_transaction(called, body)?),
        other => Err(Failure::unimplemented(format!("method {other:#06x}"))),
    }
}

/// Why a transaction's own calls of once are refused outside one, where a run
/// is handed over on a stream of its own.
fn outside_a_transaction(called: u16, body: &[u8]) -> Result<Failure, Failure> {
    let key = match called {
        method::KV_ONCE_KEEP => KvKept::decode(body)?.key,
        _ => KvCall::decode(body)?.key,
    };
    Ok(Failure::invalid(format!(
        "kv once: key {key:?}: a transaction's claim or keep outside a database's transaction"
    )))
}

/// Answers a call made inside a database's transaction, on its stream: a
/// bucket kept in the database's file reads and writes in the transaction.
#[cfg(feature = "sql")]
pub(crate) fn call_in(handles: &Handles, tx: &Transaction<'_>, called: u16, body: &[u8], max_body: usize) -> Answered {
    match called {
        method::KV_CLEAR => {
            let branch = KvBranch::decode(body)?;
            let bucket = handles.bucket(branch.handle, &branch.under)?;
            call_on_branch(tx, &bucket.scope, clear_work(&bucket.scope)?)?;
            Ok(Empty {}.encode())
        }
        method::KV_LIST => {
            let list = KvList::decode(body)?;
            let bucket = handles.bucket(list.handle, &list.under)?;
            let (limit, after) = (page_limit(&list), list.after.as_deref());
            let read = |sql: &crate::sqlite::Tx<'_>, _: &_| bucket.page_on(sql, limit, after);
            let cells = call_on_branch(tx, &bucket.scope, read)?;
            page(&bucket, cells, &list, max_body)
        }
        method::KV_COUNT => Err(Failure::invalid("a count reads a snapshot at a time, never inside a transaction")),
        method::KV_ONCE_CLAIM | method::KV_ONCE_KEEP | method::KV_ONCE_GET | method::KV_ONCE_DELETE => {
            once_in(handles, tx, called, body)
        }
        _ => key_call_in(handles, tx, called, &KvCall::decode(body)?),
    }
}

/// A call of once inside a database's transaction: a run's claim, which the
/// client answers with its keep, and a kept answer's read and delete.
#[cfg(feature = "sql")]
fn once_in(handles: &Handles, tx: &Transaction<'_>, called: u16, body: &[u8]) -> Answered {
    if called == method::KV_ONCE_KEEP {
        let KvKept { handle, under, key, found, value } = KvKept::decode(body)?;
        let (asked, _) = handles.asked(&KvCall { handle, under, key, ..KvCall::default() })?;
        keep_in(tx, &asked, found.then(|| raw_of(value.unwrap_or_default())))?;
        return Ok(Empty {}.encode());
    }
    let (asked, terms) = handles.asked(&KvCall::decode(body)?)?;
    match called {
        method::KV_ONCE_CLAIM => {
            Ok(claim_in(tx, &asked)?.map_or_else(|| answer(None), |kept| terms.answer(kept)).encode())
        }
        method::KV_ONCE_GET => Ok(answer(kept_in(tx, &asked)?.map(|kept| kept.raw)).encode()),
        _ => Ok(KvFound { found: delete_in(tx, &asked.answers, &asked.key)? }.encode()),
    }
}

/// A call on one key of a bucket inside a database's transaction.
#[cfg(feature = "sql")]
fn key_call_in(handles: &Handles, tx: &Transaction<'_>, called: u16, call: &KvCall) -> Answered {
    let bucket = handles.bucket(call.handle, &call.under)?;
    refuse_expiry(called, &bucket, call)?;
    let (key, scope) = (call.key.as_str(), &bucket.scope);
    match called {
        method::KV_GET | method::KV_HAS => {
            let cell = call_on_key(tx, scope, key, |sql, _| bucket.read_cell_in(sql, key))?;
            match called {
                method::KV_GET => Ok(entry(cell, None).encode()),
                _ => Ok(KvFound { found: cell.is_some() }.encode()),
            }
        }
        method::KV_SET | method::KV_CREATE => {
            let put = if called == method::KV_SET { Put::Always } else { Put::OnlyNew };
            let raw = raw_of(call.value.clone().unwrap_or_default());
            let (_, work) = bucket.put_work(key, raw, options(call)?, put)?;
            Ok(written(call_on_key(tx, scope, key, work)?))
        }
        method::KV_TAKE => Ok(taken(call_on_key(tx, scope, key, bucket.take_cell_work(key, options(call)?)?)?)),
        method::KV_DELETE => {
            let found = call_on_key(tx, scope, key, bucket.remove_work(key, options(call)?)?)?;
            Ok(KvFound { found }.encode())
        }
        method::KV_EXPIRE => {
            let found = call_on_key(tx, scope, key, bucket.expire_work(key, options(call)?)?)?;
            Ok(KvFound { found }.encode())
        }
        other => Err(Failure::invalid(format!("method {other:#06x} is not a bucket's call inside a transaction"))),
    }
}

/// Queues a write and returns; `done` gets its answer on the thread that
/// commits it. A call that waits for no commit, a counter kept in memory or
/// a rate limit, is answered before this returns.
pub(crate) fn submit(handles: &Handles, called: u16, body: &[u8], done: impl FnOnce(Answered) + Send + 'static) {
    match called {
        method::KV_CLEAR => clear(handles, body, done),
        method::KV_TX => tx(handles, body, done),
        method::KV_ONCE_DELETE => forget(handles, body, done),
        method::KV_COUNTERS_ADD | method::KV_COUNTERS_DELETE => counting(handles, called, body, done),
        method::KV_ALLOW | method::KV_CHARGE | method::KV_REFUND | method::KV_RESET => {
            using(handles, called, body, done)
        }
        _ => write(handles, called, body, done),
    }
}

/// A write of one key of a bucket, queued for its commit.
fn write(handles: &Handles, called: u16, body: &[u8], done: impl FnOnce(Answered) + Send + 'static) {
    let prepared = || -> Result<_, Failure> {
        let call = KvCall::decode(body)?;
        let bucket = handles.bucket(call.handle, &call.under)?;
        refuse_expiry(called, &bucket, &call)?;
        let options = options(&call)?;
        Ok((call, bucket, options))
    };
    let (call, bucket, options) = match prepared() {
        Ok(prepared) => prepared,
        Err(failure) => return done(Err(failure)),
    };
    let key = call.key.clone();
    match called {
        method::KV_SET | method::KV_CREATE => {
            let put = if called == method::KV_SET { Put::Always } else { Put::OnlyNew };
            let raw = raw_of(call.value.unwrap_or_default());
            bucket
                .put_raw_then(&key, (raw, options, put), move |stamp| done(stamp.map(written).map_err(Failure::from)));
        }
        method::KV_TAKE => {
            bucket.take_cell_then(&key, options, move |cell| done(cell.map(taken).map_err(Failure::from)));
        }
        method::KV_DELETE => bucket.remove_then(&key, options, move |found| {
            done(found.map(|found| KvFound { found }.encode()).map_err(Failure::from));
        }),
        method::KV_EXPIRE => bucket.expire_then(&key, options, move |found| {
            done(found.map(|found| KvFound { found }.encode()).map_err(Failure::from));
        }),
        other => done(Err(Failure::unimplemented(format!("method {other:#06x}")))),
    }
}

/// Refuses a take's or a delete's ttl or time with the core's own refusal:
/// neither writes a value, so it would keep the expiry nowhere.
fn refuse_expiry(called: u16, bucket: &Bucket<()>, call: &KvCall) -> Result<(), Failure> {
    let verb = match called {
        method::KV_TAKE => "take",
        method::KV_DELETE => "delete",
        _ => return Ok(()),
    };
    let asked = match (call.ttl, call.expires_at) {
        (None, None) => return Ok(()),
        (Some(ttl), _) => bucket.key(&call.key).ttl(Duration::from_millis(ttl)),
        (None, Some(at)) => bucket.key(&call.key).expires_at(from_unix_millis(at)),
    };
    Ok(asked.refuse_expiry(verb)?)
}

/// How a client's run of a once key starts: the answer kept, which ends the
/// stream; the run handed over, kept until the client's answer; or a wait for
/// the run that holds the key, `again` called once the client is to go on.
pub(crate) enum Run {
    Answered(Vec<u8>),
    Handed(Box<Handed>, Vec<u8>),
    Waiting,
}

/// Starts a client's run of a once key, or goes on with it once its wait
/// `ended`.
pub(crate) fn run(handles: &Handles, body: &[u8], ended: Option<OnceEnd>, again: OnceWaiter) -> Result<Run, Failure> {
    let (asked, terms) = handles.asked(&KvCall::decode(body)?)?;
    Ok(match asked.hand(ended, again)? {
        Hand::Kept(kept) => Run::Answered(terms.answer(kept).encode()),
        Hand::Refresh(kept, handed) => {
            Run::Handed(Box::new(handed), KvAnswer { refresh: true, ..terms.answer(kept) }.encode())
        }
        Hand::Yours(handed) => Run::Handed(Box::new(handed), answer(None).encode()),
        Hand::Wait => Run::Waiting,
    })
}

/// Keeps what a client's handed run answered, and lets its key go.
pub(crate) fn kept(handed: Handed, body: &[u8]) -> Answered {
    let answered = KvAnswer::decode(body)?;
    let raw = answered.found.then(|| raw_of(answered.value.unwrap_or_default()));
    handed.keep(raw);
    Ok(Empty {}.encode())
}

impl Handles {
    /// Takes an allow the client cancelled out of its line; says whether
    /// there was one not yet answered.
    pub(crate) fn cancel(&self, stream: u32) -> bool {
        let asking = lock(&self.in_line).remove(&stream);
        asking.is_some()
    }

    /// Takes every allow of the connection out of its line: it is gone.
    pub(crate) fn end(&self) {
        let asking = std::mem::take(&mut *lock(&self.in_line));
        drop(asking);
    }

    fn open(&self, opened: Opened) -> Answered {
        Ok(Handle { handle: self.open.keep(opened) }.encode())
    }

    fn opened(&self, handle: u64) -> Result<Opened, Failure> {
        self.open.get(handle, || format!("handle {handle} names nothing this connection opened"))
    }

    fn bucket(&self, handle: u64, under: &[String]) -> Result<Bucket<()>, Failure> {
        match self.opened(handle)? {
            Opened::Bucket(bucket) => Ok(under.iter().fold(bucket, |bucket, owner| bucket.under(owner))),
            other => Err(wrong(handle, &other, "a bucket")),
        }
    }

    fn counters(&self, handle: u64, under: &[String]) -> Result<Counters, Failure> {
        match self.opened(handle)? {
            Opened::Counters(counters) => Ok(under.iter().fold(counters, |counters, owner| counters.under(owner))),
            other => Err(wrong(handle, &other, "counters")),
        }
    }

    fn once(&self, handle: u64, under: &[String]) -> Result<Bucket<()>, Failure> {
        Ok(self.once_terms(handle, under)?.0)
    }

    fn once_terms(&self, handle: u64, under: &[String]) -> Result<(Bucket<()>, Terms), Failure> {
        match self.opened(handle)? {
            Opened::Once(answers, terms) => {
                Ok((under.iter().fold(answers, |answers, owner| answers.under(owner)), terms))
            }
            other => Err(wrong(handle, &other, "once's answers")),
        }
    }

    /// A call of once as its handle's answers ask it, and the terms they
    /// opened with.
    fn asked(&self, call: &KvCall) -> Result<(Asked, Terms), Failure> {
        let (answers, terms) = self.once_terms(call.handle, &call.under)?;
        let input = call.input.as_deref().map(Input::of_json).transpose();
        let input = input.map_err(|error| error.within(answers.scope.shown_key(&call.key)))?;
        Ok((Asked { answers, key: call.key.clone(), fresh: terms.fresh, input }, terms))
    }

    /// The branch a clear removes or a reseal seals again: a bucket's, or
    /// once's answers'.
    fn cleared(&self, handle: u64, under: &[String]) -> Result<Bucket<()>, Failure> {
        match self.opened(handle)? {
            Opened::Once(..) => self.once(handle, under),
            _ => self.bucket(handle, under),
        }
    }
}

/// Refuses, on a connection that only reads, a name the store does not hold
/// as `kind`, which an open would make. A name it holds stays, so that the
/// open after this finds it as this did, and writes nothing.
fn held(home: &Home, name: &str, kind: Kind, read_only: bool) -> Result<(), Failure> {
    if read_only {
        Scope::open_as_it_is(home, name, kind)?;
    }
    Ok(())
}

/// Opens a bucket as the call says. A connection that only reads opens no
/// encrypted one: what it may read is what the file shows without the key.
/// Nor does it give the bucket an idle term, under which each read renews a
/// key's expiry: a write, of a term the writers never chose. And it opens
/// only a bucket the store holds.
fn open_bucket(store: &Store, lent: Lent<'_>, open: KvBucketOpen, read_only: bool) -> Result<Opened, Failure> {
    if open.encrypted && read_only {
        return Err(Failure::read_only("a read connection opens no encrypted bucket"));
    }
    if open.idle.is_some() && read_only {
        return Err(Failure::read_only("a read connection gives a bucket no idle: a read that renews a key writes it"));
    }
    let home = match open.database {
        Some(database) => Home::Shared(lent(database)?),
        None => Home::Store(store.clone()),
    };
    held(&home, &open.name, Kind::Values, read_only)?;
    let mut builder = match home {
        Home::Shared(shared) => BucketBuilder::in_file(shared, &open.name),
        Home::Store(_) => store.bucket::<()>(&open.name),
    };
    if let Some(ttl) = open.ttl {
        builder = builder.ttl(Duration::from_millis(ttl));
    }
    if let Some(idle) = open.idle {
        builder = builder.idle(Duration::from_millis(idle));
    }
    if open.encrypted {
        builder = builder.encrypted();
    }
    Ok(Opened::Bucket(builder.open()?))
}

/// Opens once's answers as the call says; what a read connection may read is
/// what the file shows without the key, as of a bucket.
fn open_once(store: &Store, lent: Lent<'_>, open: KvOnceOpen, read_only: bool) -> Result<Opened, Failure> {
    if open.encrypted && read_only {
        return Err(Failure::read_only("a read connection opens no encrypted once"));
    }
    let home = match open.database {
        Some(database) => Home::Shared(lent(database)?),
        None => Home::Store(store.clone()),
    };
    let kind = if open.encrypted { Kind::EncryptedOnce } else { Kind::Once };
    held(&home, &open.name, kind, read_only)?;
    let (keep, fresh) = (open.keep.map(Duration::from_millis), open.fresh.map(Duration::from_millis));
    let answers = once_rows(&home, &open.name, (keep, fresh), open.encrypted)?;
    Ok(Opened::Once(answers, Terms { fresh, aged: open.aged }))
}

/// Opens counters as the call says. How a name's counters count, each change
/// written or kept in memory, is the process's from its first open, so a
/// connection that only reads leaves it to the writers, and opens only
/// counters the store holds.
fn open_counters(store: &Store, open: KvCountersOpen, read_only: bool) -> Result<Opened, Failure> {
    if open.flush_every.is_some() && read_only {
        return Err(Failure::read_only(
            "a read connection gives counters no flush_every: how they count is the writers'",
        ));
    }
    if read_only {
        return Ok(Opened::Counters(Counters::open_as_it_is(store, &open.name)?));
    }
    let mut builder = store.counters(&open.name);
    if let Some(ttl) = open.ttl {
        builder = builder.ttl(Duration::from_millis(ttl));
    }
    if let Some(span) = open.flush_every {
        builder = builder.flush_every(Duration::from_millis(span));
    }
    Ok(Opened::Counters(builder.open()?))
}

fn open_rate_limit(store: &Store, open: KvRateLimitOpen, read_only: bool) -> Result<Opened, Failure> {
    held(&Home::Store(store.clone()), &open.name, Kind::RateLimit, read_only)?;
    let mut builder = store.rate_limit(&open.name).rate(open.rate, Duration::from_millis(open.per));
    if let Some(burst) = open.burst {
        builder = builder.burst(burst);
    }
    Ok(Opened::RateLimit(builder.open()?))
}

fn open_quota(store: &Store, open: KvQuotaOpen, read_only: bool) -> Result<Opened, Failure> {
    held(&Home::Store(store.clone()), &open.name, Kind::Quota, read_only)?;
    let mut builder = store.quota(&open.name);
    for window in &open.windows {
        let refused = |failure: Error| failure.within(format!("kv quota {}: window {:?}", open.name, window.name));
        builder = match Calendar::asked(window.calendar.as_deref(), window.time_zone.as_deref()).map_err(refused)? {
            Some(_) if window.per != 0 => {
                return Err(refused(Error::invalid("a span or a calendar, not both")).into());
            }
            Some((unit, zone)) => builder.calendar(&window.name, window.limit, unit, zone),
            None => builder.window(&window.name, window.limit, Duration::from_millis(window.per)),
        };
    }
    Ok(Opened::Quota(builder.open()?))
}

fn get(handles: &Handles, call: KvCall) -> Answered {
    let cell = handles.bucket(call.handle, &call.under)?.read_cell(&call.key)?;
    Ok(entry(cell, None).encode())
}

fn has(handles: &Handles, call: KvCall) -> Answered {
    let found = handles.bucket(call.handle, &call.under)?.has(&*call.key)?;
    Ok(KvFound { found }.encode())
}

fn clear(handles: &Handles, body: &[u8], done: impl FnOnce(Answered) + Send + 'static) {
    let bucket = KvBranch::decode(body).and_then(|branch| handles.cleared(branch.handle, &branch.under));
    match bucket {
        Ok(bucket) => {
            bucket.clear_then(move |cleared| done(cleared.map(|()| Empty {}.encode()).map_err(Failure::from)))
        }
        Err(failure) => done(Err(failure)),
    }
}

/// Removes a once key's kept answer.
fn forget(handles: &Handles, body: &[u8], done: impl FnOnce(Answered) + Send + 'static) {
    let answers = KvCall::decode(body).and_then(|call| Ok((handles.once(call.handle, &call.under)?, call.key)));
    match answers {
        Ok((answers, key)) => answers.remove_then(&key, WriteOptions::default(), move |removed| {
            done(removed.map(|found| KvFound { found }.encode()).map_err(Failure::from));
        }),
        Err(failure) => done(Err(failure)),
    }
}

/// A page of the branch's own keys, as many as `limit` asks and the agreed
/// body holds: a page cut by the body starts the next after its last key.
fn list(handles: &Handles, list: KvList, max_body: usize) -> Answered {
    let bucket = handles.bucket(list.handle, &list.under)?;
    let cells = bucket.page(page_limit(&list), list.after.as_deref())?;
    page(&bucket, cells, &list, max_body)
}

fn page_limit(list: &KvList) -> usize {
    list.limit.map_or(100, |limit| usize::try_from(limit).unwrap_or(usize::MAX))
}

/// The page a list's cells make, as many as the agreed body holds.
fn page(bucket: &Core, CellPage { cells, more }: CellPage, list: &KvList, max_body: usize) -> Answered {
    let mut page = KvPage::default();
    // a page's own fields and the next key's room, kept apart from what entries may take
    let mut room = max_body.saturating_sub(64 + list.after.as_ref().map_or(0, String::len) + MAX_KEY);
    for (key, cell) in bucket.keyed(cells)? {
        let entry = entry(Some(cell), Some(key));
        let bytes = entry.encode().len() + 1;
        if bytes > room {
            if page.entries.is_empty() {
                let agreed = ANSWER_BYTES.at(max_body as u64);
                let refused = "an entry past the largest body this connection agreed";
                return Err(Failure::from(agreed.refuse(bytes as u64, refused)));
            }
            page.next = page.entries.last().and_then(|entry| entry.key.clone());
            return Ok(page.encode());
        }
        room -= bytes;
        page.entries.push(entry);
    }
    if more {
        page.next = page.entries.last().and_then(|entry| entry.key.clone());
    }
    Ok(page.encode())
}

/// A counter's add or its delete, answered once its commit ends, or at once
/// by counters kept in memory.
fn counting(handles: &Handles, called: u16, body: &[u8], done: impl FnOnce(Answered) + Send + 'static) {
    let counters = KvCall::decode(body).and_then(|call| Ok((handles.counters(call.handle, &call.under)?, call)));
    let (counters, call) = match counters {
        Ok(counters) => counters,
        Err(failure) => return done(Err(failure)),
    };
    if called == method::KV_COUNTERS_ADD {
        counters.add_then(&call.key, call.n.unwrap_or(1), move |sum| {
            done(sum.map(|value| KvCount { value }.encode()).map_err(Failure::from));
        });
    } else {
        counters.delete_then(&call.key, move |found| {
            done(found.map(|found| KvFound { found }.encode()).map_err(Failure::from));
        });
    }
}

/// A use of a limit that writes: a quota's, answered once its commit ends.
/// A rate limit counts in memory, and answers at once.
fn using(handles: &Handles, called: u16, body: &[u8], done: impl FnOnce(Answered) + Send + 'static) {
    let opened = KvCall::decode(body).and_then(|call| Ok((handles.opened(call.handle)?, call)));
    let (quota, call) = match opened {
        Ok((Opened::Quota(quota), call)) => (quota, call),
        Ok((_, call)) => return done(limit(handles, called, call)),
        Err(failure) => return done(Err(failure)),
    };
    let Ok(n) = u64::try_from(call.n.unwrap_or(1)) else {
        return done(Err(Failure::invalid("a negative count of requests")));
    };
    let quota = call.under.iter().fold(quota, |quota, owner| quota.under(owner));
    let nothing = |written: Result<(), Error>| written.map(|()| Empty {}.encode()).map_err(Failure::from);
    let stands = |answer: Result<Allowance, Error>| {
        answer.map(|allowance| allowance_of(&allowance).encode()).map_err(Failure::from)
    };
    match called {
        method::KV_ALLOW => quota.allow_n_then(&call.key, n, move |allowance| done(stands(allowance))),
        method::KV_CHARGE => quota.charge_then(&call.key, n, move |allowance| done(stands(allowance))),
        method::KV_RESET => quota.reset_then(&call.key, move |reset| done(nothing(reset))),
        _ => {
            let counted = counted_by(&call);
            quota.refund_n_then(&call.key, (n, counted.as_ref()), move |refunded| done(nothing(refunded)));
        }
    }
}

/// The answer a refund gives back, as its call names the windows it was
/// counted in; none when it names none.
fn counted_by(call: &KvCall) -> Option<Allowance> {
    let window = |window: &KvWindowUse| WindowUse {
        name: window.name.clone(),
        used: window.used,
        limit: window.limit,
        left: window.left,
        resets_at: window.resets_at.map(from_unix_millis),
    };
    let windows: Vec<WindowUse> = call.windows.iter().map(window).collect();
    (!windows.is_empty()).then_some(Allowance { ok: true, left: 0, retry_at: None, windows })
}

/// Whether a call is an allow that waits for its turn, which takes its place
/// in line where its frame is read, so that a CANCEL after it finds it there.
pub(crate) fn waits(called: u16, body: &[u8]) -> bool {
    called == method::KV_ALLOW && KvCall::decode(body).is_ok_and(|call| call.wait.is_some_and(|wait| wait > 0))
}

/// Puts an allow of `stream` in line for its turn; `done` gets its answer
/// unless the client cancels it first.
pub(crate) fn allow_in_line(
    handles: &Handles,
    stream: u32,
    body: &[u8],
    done: impl FnOnce(Answered) + Send + 'static,
) -> Result<(), Failure> {
    let call = KvCall::decode(body)?;
    let n = u64::try_from(call.n.unwrap_or(1)).map_err(|_| Failure::invalid("a negative count of requests"))?;
    let limit = match handles.opened(call.handle)? {
        Opened::RateLimit(limit) => call.under.iter().fold(limit, |limit, owner| limit.under(owner)),
        Opened::Quota(_) => return Err(Failure::invalid("a quota's allow does not wait: its windows reset in hours")),
        other => return Err(wrong(call.handle, &other, "a rate limit")),
    };
    let full = {
        let mut in_line = lock(&handles.in_line);
        let full = in_line.len() >= MOST_IN_LINE;
        in_line.insert(stream, None);
        full
    };
    let wait = Duration::from_millis(call.wait.filter(|_| !full).unwrap_or(0));
    let in_line = Arc::downgrade(&handles.in_line);
    let answer = move |turn: Result<Turn, Error>| {
        let asking = in_line.upgrade().and_then(|in_line| lock(&in_line).remove(&stream));
        // a turn for a client that cancelled or left is dropped, and so given back
        if asking.is_some() {
            done(turn.and_then(Turn::take).map(|answer| allowance_of(&answer).encode()).map_err(Failure::from));
        }
    };
    let waiting = limit.wait_turn(&call.key, n, wait, Box::new(answer));
    if let Some(asking) = lock(&handles.in_line).get_mut(&stream) {
        *asking = waiting;
    }
    Ok(())
}

/// A rate limit's or a quota's call: n is the requests or uses asked, 1 when
/// absent.
fn limit(handles: &Handles, called: u16, call: KvCall) -> Answered {
    let n = u64::try_from(call.n.unwrap_or(1)).map_err(|_| Failure::invalid("a negative count of requests"))?;
    let key = &*call.key;
    let answered = match handles.opened(call.handle)? {
        Opened::RateLimit(limit) => {
            let limit = call.under.iter().fold(limit, |limit, owner| limit.under(owner));
            match called {
                method::KV_ALLOW => Some(limit.allow_n(key, n)?),
                method::KV_PEEK => Some(limit.peek(key)?),
                method::KV_RESET => limit.reset(key).map(|()| None)?,
                method::KV_CHARGE => {
                    return Err(Failure::invalid("a rate limit takes no charge: a cost past it is a quota's"));
                }
                _ => return Err(Failure::invalid("a rate limit gives no refund: its requests are spent")),
            }
        }
        Opened::Quota(quota) => {
            let quota = call.under.iter().fold(quota, |quota, owner| quota.under(owner));
            match called {
                method::KV_ALLOW => Some(quota.allow_n(key, n)?),
                method::KV_CHARGE => Some(quota.charge(key, n)?),
                method::KV_PEEK => Some(quota.peek(key)?),
                method::KV_RESET => quota.reset(key).map(|()| None)?,
                _ => quota.refund_n(key, n, counted_by(&call).as_ref()).map(|()| None)?,
            }
        }
        other => return Err(wrong(call.handle, &other, "a rate limit or a quota")),
    };
    Ok(answered.map_or_else(|| Empty {}.encode(), |allowance| allowance_of(&allowance).encode()))
}

/// Pauses a rate limit's key, a commit this worker waits for: until
/// `expiresAt`, or for `ttl` from now on the store's clock.
fn pause(handles: &Handles, call: KvCall) -> Answered {
    let limit = match handles.opened(call.handle)? {
        Opened::RateLimit(limit) => limit,
        other => return Err(wrong(call.handle, &other, "a rate limit")),
    };
    let until = match (call.expires_at, call.ttl) {
        (Some(at), None) => When::At(from_unix_millis(at)),
        (None, Some(span)) => When::After(Duration::from_millis(span)),
        _ => return Err(Failure::invalid("a pause ends at a time or after a span, one of them")),
    };
    let limit = call.under.iter().fold(limit, |limit, owner| limit.under(owner));
    limit.pause(&*call.key, until)?;
    Ok(Empty {}.encode())
}

/// A transaction's checks and writes in one batch, all or none; a failed one
/// names its place in `what`.
fn tx(handles: &Handles, body: &[u8], done: impl FnOnce(Answered) + Send + 'static) {
    let batched = || -> Result<Batch, Failure> {
        let tx = KvTx::decode(body)?;
        let mut batch = Batch::default();
        for (index, check) in tx.checks.iter().enumerate() {
            add_check(handles, &mut batch, check).map_err(|failure| failure.at(Place::Check(index)))?;
        }
        for (index, op) in tx.writes.iter().enumerate() {
            add_write(handles, &mut batch, op.method, &op.call).map_err(|failure| failure.at(Place::Write(index)))?;
        }
        Ok(batch)
    };
    match batched() {
        Ok(batch) => batch.commit_then(move |committed| {
            done(match committed {
                Ok(outcomes) => Ok(KvTxResults { outcomes: outcomes.into_iter().map(outcome_of).collect() }.encode()),
                Err((Some(place), error)) => Err(Failure::from(error).at(place)),
                Err((None, error)) => Err(Failure::from(error)),
            });
        }),
        Err(failure) => done(Err(failure)),
    }
}

fn add_check(handles: &Handles, batch: &mut Batch, check: &KvCheck) -> Result<(), Failure> {
    let bucket = handles.bucket(check.handle, &check.under)?;
    let version = check.version.as_deref().map(revision_of).transpose()?;
    Ok(batch.check(&bucket, &check.key, version)?)
}

fn add_write(handles: &Handles, batch: &mut Batch, called: u64, call: &KvCall) -> Result<(), Failure> {
    let called = u16::try_from(called).map_err(|_| Failure::invalid(format!("method {called:#06x}")))?;
    if called == method::KV_COUNTERS_ADD {
        let counters = handles.counters(call.handle, &call.under)?;
        return Ok(batch.add(&counters, &call.key, call.n.unwrap_or(1))?);
    }
    let bucket = handles.bucket(call.handle, &call.under)?;
    refuse_expiry(called, &bucket, call)?;
    let options = options(call)?;
    match called {
        method::KV_SET | method::KV_CREATE => {
            let put = if called == method::KV_SET { Put::Always } else { Put::OnlyNew };
            let raw = raw_of(call.value.clone().unwrap_or_default());
            Ok(batch.put(&bucket, &call.key, (raw, options, put))?)
        }
        method::KV_TAKE => Ok(batch.take(&bucket, &call.key, options)?),
        method::KV_DELETE => Ok(batch.remove(&bucket, &call.key, options)?),
        method::KV_EXPIRE => Ok(batch.expire(&bucket, &call.key, options)?),
        method::KV_CLEAR => Ok(batch.clear(&bucket.scope)?),
        other => Err(Failure::invalid(format!("method {other:#06x} in a transaction, which writes"))),
    }
}

/// What a call asks of a write: its expiry and the version the key must be at.
fn options(call: &KvCall) -> Result<WriteOptions, Failure> {
    let mut options = WriteOptions::default();
    if let Some(ttl) = call.ttl {
        options = options.ttl(Duration::from_millis(ttl));
    }
    if let Some(at) = call.expires_at {
        options = options.expires_at(from_unix_millis(at));
    }
    if let Some(version) = &call.if_version {
        options = options.if_version(Version::new(revision_of(version)?));
    }
    Ok(options)
}

/// A version travels as the decimal text of its revision, in a bin the client
/// compares only for equality.
fn revision_of(bytes: &[u8]) -> Result<i64, Failure> {
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| Failure::invalid("a version this server never gave"))
}

fn version_bytes(revision: i64) -> Vec<u8> {
    revision.to_string().into_bytes()
}

fn entry(cell: Option<Cell>, key: Option<String>) -> KvEntry {
    let Some(cell) = cell else {
        return KvEntry::default();
    };
    KvEntry {
        found: true,
        value: Some(row_of(cell.raw)),
        version: Some(version_bytes(cell.version)),
        expires_at: cell.expires,
        key,
    }
}

fn answer(raw: Option<Raw>) -> KvAnswer {
    KvAnswer { found: raw.is_some(), value: raw.map(row_of), ..KvAnswer::default() }
}

impl Terms {
    /// A kept answer, with its age and whether it is stale to a client that
    /// reads them.
    fn answer(self, kept: Kept) -> KvAnswer {
        KvAnswer {
            age: self.aged.then(|| u64::try_from(kept.age.as_millis()).unwrap_or(u64::MAX)),
            stale: self.aged && kept.stale,
            ..answer(Some(kept.raw))
        }
    }
}

fn written(stamp: Stamp) -> Vec<u8> {
    let written = KvWritten {
        written: stamp.written,
        version: version_bytes(stamp.version.revision()),
        expires_at: stamp.expires,
    };
    written.encode()
}

fn taken(cell: Option<Cell>) -> Vec<u8> {
    KvEntry { found: cell.is_some(), value: cell.map(|cell| row_of(cell.raw)), ..KvEntry::default() }.encode()
}

fn outcome_of(outcome: Outcome) -> KvOutcome {
    KvOutcome {
        found: outcome.found,
        written: outcome.written,
        value: outcome.value.map(row_of),
        version: outcome.version.map(version_bytes),
        expires_at: outcome.expires,
        count: outcome.count,
    }
}

fn allowance_of(allowance: &Allowance) -> KvAllowance {
    let windows = allowance
        .windows
        .iter()
        .map(|window| KvWindowUse {
            name: window.name.clone(),
            used: window.used,
            limit: window.limit,
            left: window.left,
            resets_at: window.resets_at.map(unix_millis),
        })
        .collect();
    KvAllowance { ok: allowance.ok, left: allowance.left, retry_at: allowance.retry_at.map(unix_millis), windows }
}

fn row_of(raw: Raw) -> Row {
    match raw {
        Raw::None => Row::Nil,
        Raw::Int(number) => Row::Int(number),
        Raw::Bytes(bytes) => Row::Bin(bytes),
    }
}

fn raw_of(row: Row) -> Raw {
    match row {
        Row::Nil => Raw::None,
        Row::Int(number) => Raw::Int(number),
        Row::Bin(bytes) => Raw::Bytes(bytes),
    }
}

impl Failure {
    /// The failure of a transaction's check or write, its place named in
    /// `what`, so that a client knows which read changed.
    fn at(self, place: Place) -> Failure {
        match place {
            Place::Check(index) => self.naming("check", index.to_string()),
            Place::Write(index) => self.naming("write", index.to_string()),
        }
    }
}

fn wrong(handle: u64, opened: &Opened, wanted: &str) -> Failure {
    let opened = match opened {
        Opened::Bucket(_) => "a bucket",
        Opened::Counters(_) => "counters",
        Opened::RateLimit(_) => "a rate limit",
        Opened::Quota(_) => "a quota",
        Opened::Once(..) => "once's answers",
    };
    Failure::invalid(format!("handle {handle} is {opened}, not {wanted}"))
}

#[cfg(test)]
#[path = "kv_tests.rs"]
mod tests;
