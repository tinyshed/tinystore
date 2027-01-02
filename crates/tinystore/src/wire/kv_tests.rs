use std::time::Duration;

use crate::kv::fixture::{Fixture, fixture};
use crate::pipe::Capability;
use crate::pipe::fixture::{Client, answered};
use crate::wire::codec::{Message, Row};
use crate::wire::frame::{self, Frame, Kind};
use crate::wire::protocol::{
    Empty, Handle, KvAllowance, KvAnswer, KvBranch, KvBucketOpen, KvCall, KvCount, KvOnceOpen, KvQuotaOpen,
    KvRateLimitOpen, KvResealed, KvWindow, KvWritten, method,
};

#[cfg(feature = "sql")]
use crate::wire::protocol::{Failure, KvKept, SqlOpen, SqlTxAnswer, SqlTxCall, SqlTxOpen};

// contract: KV-15
#[test]
fn a_count_over_the_wire_is_the_branchs_own_keys() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let open = KvBucketOpen { name: "sessions".to_owned(), ..KvBucketOpen::default() };
    let handle = client.call::<Handle>(method::KV_BUCKET_OPEN, &open).unwrap().handle;
    for (under, key) in [(vec![], "a"), (vec!["42".to_owned()], "phone"), (vec!["42".to_owned()], "laptop")] {
        let set = KvCall { handle, under, key: key.to_owned(), ..KvCall::default() };
        client.call::<KvWritten>(method::KV_SET, &set).unwrap();
    }
    let mut count = |under: Vec<String>| client.call::<KvCount>(method::KV_COUNT, &KvBranch { handle, under }).unwrap();
    assert_eq!(count(vec![]).value, 1, "the root's own key, not its branch's");
    assert_eq!(count(vec!["42".to_owned()]).value, 2);
    assert_eq!(count(vec!["7".to_owned()]).value, 0);
}

/// A client of a store on the kv fixture's clock, and the once `books` it
/// opened as a client that reads age and refresh does, kept twelve hours.
fn books(f: &Fixture, fresh: Option<u64>) -> (Client, u64) {
    let mut client = Client::admitted(&f.store, Capability::Data);
    let open =
        KvOnceOpen { name: "books".to_owned(), keep: Some(12 * 3_600_000), fresh, aged: true, ..KvOnceOpen::default() };
    let handle = client.call::<Handle>(method::KV_ONCE_OPEN, &open).unwrap().handle;
    (client, handle)
}

fn book(n: i64) -> KvAnswer {
    KvAnswer { found: true, value: Some(Row::Int(n)), ..KvAnswer::default() }
}

/// Runs a key handed over to its end, the client answering `answer`.
fn built(client: &mut Client, call: &KvCall, answer: &KvAnswer) {
    let stream = client.run(call);
    assert_eq!(client.next_on(stream).flags, 0, "handed over");
    client.write(Frame::new(Kind::Data, stream, answer.encode()).ending());
    assert_eq!(client.next_on(stream).flags, frame::END);
}

// contract: KV-16, KV-17, KV-18
#[test]
fn a_stale_answer_comes_with_a_build_in_the_background_whose_failure_keeps_it() {
    let f = fixture();
    let (mut client, handle) = books(&f, Some(600_000));
    let call = KvCall { handle, key: "user-7".to_owned(), ..KvCall::default() };
    built(&mut client, &call, &book(1));
    f.clock.advance(Duration::from_mins(11));

    let stale = client.run(&call);
    let offered = client.next_on(stale);
    assert_eq!((offered.kind, offered.flags), (Kind::Response, 0), "the stream stays open for the new answer");
    let refresh = KvAnswer { age: Some(660_000), stale: true, refresh: true, ..book(1) };
    assert_eq!(KvAnswer::decode(&offered.body).unwrap(), refresh);

    let beside = client.run(&call);
    let answered = client.next_on(beside);
    assert_eq!(answered.flags, frame::END, "a stale answer beside the build waits for nothing");
    assert_eq!(KvAnswer::decode(&answered.body).unwrap(), KvAnswer { refresh: false, ..refresh.clone() });

    client.write(Frame::new(Kind::Data, stale, KvAnswer::default().encode()).ending());
    assert_eq!(client.next_on(stale).flags, frame::END, "the build failed");
    assert_eq!(client.call::<KvAnswer>(method::KV_ONCE_GET, &call).unwrap(), book(1), "the stale answer stays");
    let paused = client.run(&call);
    assert_eq!(client.next_on(paused).flags, frame::END, "no build within the pause");

    f.clock.advance(Duration::from_mins(1));
    let again = client.run(&call);
    assert_eq!(client.next_on(again).flags, 0, "the pause over, the next build");
    client.write(Frame::new(Kind::Data, again, book(2).encode()).ending());
    assert_eq!(client.next_on(again).flags, frame::END);
    let renewed = client.run(&call);
    let answered = client.next_on(renewed);
    assert_eq!(KvAnswer::decode(&answered.body).unwrap(), KvAnswer { age: Some(0), ..book(2) }, "both terms again");
}

// contract: KV-11
#[test]
fn a_handle_opened_as_an_older_client_does_is_never_handed_a_build_in_the_background() {
    let f = fixture();
    let mut client = Client::admitted(&f.store, Capability::Data);
    let open = KvOnceOpen { name: "books".to_owned(), ..KvOnceOpen::default() };
    let handle = client.call::<Handle>(method::KV_ONCE_OPEN, &open).unwrap().handle;
    let call = KvCall { handle, key: "user-7".to_owned(), ..KvCall::default() };
    built(&mut client, &call, &book(1));
    f.clock.advance(Duration::from_hours(23));
    let kept = client.run(&call);
    let answered = client.next_on(kept);
    assert_eq!(answered.flags, frame::END);
    assert_eq!(KvAnswer::decode(&answered.body).unwrap(), book(1), "neither age, stale nor refresh");
}

#[test]
fn a_fresh_as_long_as_keep_is_refused_over_the_wire() {
    let f = fixture();
    let mut client = Client::admitted(&f.store, Capability::Data);
    let open = KvOnceOpen {
        name: "books".to_owned(),
        keep: Some(60_000),
        fresh: Some(60_000),
        aged: true,
        ..KvOnceOpen::default()
    };
    let refused = client.call::<Handle>(method::KV_ONCE_OPEN, &open).unwrap_err();
    assert_eq!(refused.code, "invalid", "{refused:?}");
    assert!(refused.message.contains("kv once books"), "{refused:?}");
}

// contract: KV-19
#[test]
fn a_clear_over_the_wire_takes_once_answers() {
    let f = fixture();
    let (mut client, handle) = books(&f, None);
    let under = vec!["course-1".to_owned()];
    let call = KvCall { handle, under: under.clone(), key: "user-7".to_owned(), ..KvCall::default() };
    built(&mut client, &call, &book(1));
    client.call::<Empty>(method::KV_CLEAR, &KvBranch { handle, under }).unwrap();
    assert!(!client.call::<KvAnswer>(method::KV_ONCE_GET, &call).unwrap().found, "cleared");
}

// contract: KV-21, SEC-03
#[test]
fn once_opened_encrypted_over_the_wire_keeps_its_answers_sealed_and_a_read_connection_opens_none() {
    let f = fixture();
    let mut client = Client::admitted(&f.store, Capability::Data);
    let open = KvOnceOpen { name: "books".to_owned(), encrypted: true, ..KvOnceOpen::default() };
    let handle = client.call::<Handle>(method::KV_ONCE_OPEN, &open).unwrap().handle;
    built(&mut client, &KvCall { handle, key: "user-7".to_owned(), ..KvCall::default() }, &book(7));
    let sealed = f.store.once::<i64>("books").encrypted().open().unwrap();
    assert_eq!(sealed.get("user-7").unwrap(), Some(7), "the core's own handle opens what the client kept");
    let resealed: KvResealed = client.call(method::KV_RESEAL, &KvBranch { handle, under: vec![] }).unwrap();
    assert_eq!(resealed.count, 0, "sealed with the store's own key already");

    let plain = KvOnceOpen { name: "books".to_owned(), ..KvOnceOpen::default() };
    let refused = client.call::<Handle>(method::KV_ONCE_OPEN, &plain).unwrap_err();
    assert_eq!(refused.code, "invalid", "a name keeps whether it is encrypted: {refused:?}");
    let mut reader = Client::admitted(&f.store, Capability::Read);
    let refused = reader.call::<Handle>(method::KV_ONCE_OPEN, &open).unwrap_err();
    assert_eq!(refused.code, "permission", "{refused:?}");
}

// contract: KV-22
#[test]
fn a_pause_over_the_wire_is_a_time_or_a_span_and_a_rate_limits_alone() {
    let f = fixture();
    let mut client = Client::admitted(&f.store, Capability::Data);
    let open = KvRateLimitOpen { name: "remote".to_owned(), rate: 20, per: 1000, burst: None };
    let handle = client.call::<Handle>(method::KV_RATE_LIMIT_OPEN, &open).unwrap().handle;
    let on = |key: &str| KvCall { handle, key: key.to_owned(), ..KvCall::default() };
    let now = crate::unix_millis(f.store.now());
    let at = KvCall { expires_at: Some(now + 60_000), ..on("account-1") };
    let after = KvCall { ttl: Some(30_000), ..on("account-2") };
    for (pause, until) in [(at, now + 60_000), (after, now + 30_000)] {
        client.call::<Empty>(method::KV_PAUSE, &pause).unwrap();
        let answer = client.call::<KvAllowance>(method::KV_ALLOW, &on(&pause.key)).unwrap();
        assert_eq!((answer.ok, answer.retry_at), (false, Some(until)));
    }
    let neither = client.call::<Empty>(method::KV_PAUSE, &on("account-3")).unwrap_err();
    assert!(neither.message.contains("one of them"), "{neither:?}");
    let charged = client.call::<KvAllowance>(method::KV_CHARGE, &on("account-3")).unwrap_err();
    assert!(charged.message.contains("takes no charge"), "{charged:?}");

    let bucket = KvBucketOpen { name: "sessions".to_owned(), ..KvBucketOpen::default() };
    let bucket = client.call::<Handle>(method::KV_BUCKET_OPEN, &bucket).unwrap().handle;
    let wrong = KvCall { handle: bucket, ttl: Some(1000), ..on("k") };
    let wrong = client.call::<Empty>(method::KV_PAUSE, &wrong).unwrap_err();
    assert!(wrong.message.contains("is a bucket, not a rate limit"), "{wrong:?}");
}

// contract: KV-26, KV-27
#[test]
fn an_allow_waits_for_its_turn_over_the_wire_and_a_cancel_leaves_the_line() {
    let f = fixture();
    let mut client = Client::admitted(&f.store, Capability::Data);
    let open = KvRateLimitOpen { name: "remote".to_owned(), rate: 1, per: 1000, burst: None };
    let handle = client.call::<Handle>(method::KV_RATE_LIMIT_OPEN, &open).unwrap().handle;
    let plain = KvCall { handle, key: "account-1".to_owned(), ..KvCall::default() };
    let patient = KvCall { wait: Some(60_000), ..plain.clone() };
    assert!(client.call::<KvAllowance>(method::KV_ALLOW, &patient).unwrap().ok, "its turn is now");

    let gone = client.start(method::KV_ALLOW, &patient);
    let next = client.start(method::KV_ALLOW, &patient);
    client.write(Frame::new(Kind::Cancel, gone, Vec::new()));
    assert_eq!(answered::<KvAllowance>(&client.next_on(gone)).unwrap_err().code, "cancelled");
    f.clock.advance(Duration::from_secs(1));
    f.store.clock_moved();
    assert!(answered::<KvAllowance>(&client.next_on(next)).unwrap().ok, "the turn the cancelled one left");

    let hurried = KvCall { wait: Some(200), ..plain.clone() };
    let refused = client.call::<KvAllowance>(method::KV_ALLOW, &hurried).unwrap();
    assert_eq!((refused.ok, refused.retry_at), (false, Some(crate::unix_millis(f.store.now()) + 1000)));
    let never = client.call::<KvAllowance>(method::KV_ALLOW, &KvCall { n: Some(2), ..patient }).unwrap_err();
    assert_eq!(never.code, "invalid", "past the burst: {never:?}");
}

// contract: KV-26, KV-27
#[test]
fn the_waits_of_one_connection_leave_it_streams_and_go_with_it() {
    let f = fixture();
    let mut client = Client::admitted(&f.store, Capability::Data);
    let open = KvRateLimitOpen { name: "remote".to_owned(), rate: 1, per: 1000, burst: None };
    let handle = client.call::<Handle>(method::KV_RATE_LIMIT_OPEN, &open).unwrap().handle;
    let patient = KvCall { handle, key: "account-1".to_owned(), wait: Some(86_400_000), ..KvCall::default() };
    assert!(client.call::<KvAllowance>(method::KV_ALLOW, &patient).unwrap().ok);
    for _ in 0..512 {
        client.start(method::KV_ALLOW, &patient);
    }
    let one_more = client.call::<KvAllowance>(method::KV_ALLOW, &patient).unwrap();
    let after_them = crate::unix_millis(f.store.now()) + 513_000;
    assert_eq!((one_more.ok, one_more.retry_at), (false, Some(after_them)), "answered at once, as without a wait");

    drop(client);
    let api = f.store.rate_limit("remote").rate(1, Duration::from_secs(1)).open().unwrap();
    crate::kv::fixture::eventually("the line goes with the connection", || {
        api.peek("account-1").unwrap().retry_at == Some(f.store.now() + Duration::from_secs(1))
    });
}

// contract: KV-25
#[test]
fn a_refund_over_the_wire_names_the_windows_it_was_counted_in() {
    let f = fixture();
    let mut client = Client::admitted(&f.store, Capability::Data);
    let hour = KvWindow { name: "hour".to_owned(), limit: 1000, per: 3_600_000, ..KvWindow::default() };
    let open = KvQuotaOpen { name: "tokens".to_owned(), windows: vec![hour] };
    let handle = client.call::<Handle>(method::KV_QUOTA_OPEN, &open).unwrap().handle;
    let uses = |n: i64| KvCall { handle, key: "team-1".to_owned(), n: Some(n), ..KvCall::default() };
    let held = client.call::<KvAllowance>(method::KV_ALLOW, &uses(400)).unwrap();
    f.clock.advance(Duration::from_secs(3600));
    client.call::<KvAllowance>(method::KV_ALLOW, &uses(300)).unwrap();
    client.call::<Empty>(method::KV_REFUND, &KvCall { windows: held.windows, ..uses(100) }).unwrap();
    let after = client.call::<KvAllowance>(method::KV_PEEK, &uses(1)).unwrap();
    assert_eq!(after.windows[0].used, 300, "the window it was counted in is over");
    client.call::<Empty>(method::KV_REFUND, &uses(100)).unwrap();
    assert_eq!(client.call::<KvAllowance>(method::KV_PEEK, &uses(1)).unwrap().windows[0].used, 200);
}

// contract: KV-23, KV-24
#[test]
fn a_calendars_window_and_a_charge_over_the_wire() {
    let f = fixture();
    let mut client = Client::admitted(&f.store, Capability::Data);
    let window = |calendar: Option<&str>, zone: Option<&str>, per| KvWindow {
        name: "daily".to_owned(),
        limit: 1000,
        per,
        calendar: calendar.map(str::to_owned),
        time_zone: zone.map(str::to_owned),
    };
    let open = |window| KvQuotaOpen { name: "tokens".to_owned(), windows: vec![window] };
    let daily = open(window(Some("day"), Some("Europe/Moscow"), 0));
    let handle = client.call::<Handle>(method::KV_QUOTA_OPEN, &daily).unwrap().handle;
    let charge = KvCall { handle, key: "team-1".to_owned(), n: Some(1200), ..KvCall::default() };
    let charged = client.call::<KvAllowance>(method::KV_CHARGE, &charge).unwrap();
    assert!(!charged.ok);
    assert_eq!((charged.windows[0].used, charged.windows[0].left), (1200, 0));
    // the fixture's clock stands at 11:00 in Moscow on 15 January 2027
    assert_eq!(charged.retry_at, Some(crate::unix_millis(f.store.now()) + 13 * 3_600_000));

    for (wrong, says) in [
        (window(Some("day"), None, 0), "a calendar takes its time zone"),
        (window(Some("year"), Some("UTC"), 0), "day, week or month"),
        (window(Some("day"), Some("UTC"), 1000), "a span or a calendar, not both"),
        (window(Some("day"), Some("Mars/Olympus"), 0), "no such zone"),
    ] {
        let refused = client.call::<Handle>(method::KV_QUOTA_OPEN, &open(wrong)).unwrap_err();
        assert!(refused.message.contains(says), "{refused:?}");
    }
}

// contract: KV-30
#[test]
fn a_key_run_with_another_input_is_a_conflict_whatever_the_order_of_its_json() {
    let f = fixture();
    let (mut client, handle) = books(&f, None);
    let call = |input: &str| KvCall {
        handle,
        key: "user-7".to_owned(),
        input: Some(input.as_bytes().to_vec()),
        ..KvCall::default()
    };
    let first = client.run(&call(r#"{"a":1,"b":2}"#));
    assert_eq!(client.next_on(first).flags, 0, "handed over");
    let running = client.run(&call("3"));
    let refused = crate::pipe::fixture::answered::<KvAnswer>(&client.next_on(running)).unwrap_err();
    assert_eq!(refused.code, "conflict", "while the first still runs: {refused:?}");
    client.write(Frame::new(Kind::Data, first, book(1).encode()).ending());
    assert_eq!(client.next_on(first).flags, frame::END);
    let again = client.run(&call(r#"{"b":2,"a":1}"#));
    assert_eq!(KvAnswer::decode(&client.next_on(again).body).unwrap().value, Some(Row::Int(1)));
    let other = client.run(&call("3"));
    assert_eq!(crate::pipe::fixture::answered::<KvAnswer>(&client.next_on(other)).unwrap_err().code, "conflict");
}

/// A call of once inside the transaction open on `stream`.
#[cfg(feature = "sql")]
fn in_tx(client: &mut Client, stream: u32, called: u16, request: &impl Message) -> Result<Vec<u8>, Failure> {
    let body = Some(request.encode());
    let call = SqlTxCall { want: "call".to_owned(), method: Some(u64::from(called)), body, ..SqlTxCall::default() };
    client.write(Frame::new(Kind::Data, stream, call.encode()));
    let answer = SqlTxAnswer::decode(&client.next_on(stream).body).unwrap();
    answer.failure.map_or_else(|| Ok(answer.body.unwrap_or_default()), Err)
}

// contract: KV-32
#[cfg(feature = "sql")]
#[test]
fn a_once_opened_from_a_database_keeps_its_answer_in_the_transaction_s_commit_or_nowhere() {
    let f = fixture();
    let mut client = Client::admitted(&f.store, Capability::Data);
    let database = SqlOpen { name: "app".to_owned(), ..SqlOpen::default() };
    let database = client.call::<Handle>(method::SQL_OPEN, &database).unwrap().handle;
    let open = KvOnceOpen { name: "orders".to_owned(), database: Some(database), ..KvOnceOpen::default() };
    let handle = client.call::<Handle>(method::KV_ONCE_OPEN, &open).unwrap().handle;
    let call = |input: &str| KvCall {
        handle,
        key: "key-1".to_owned(),
        input: Some(input.as_bytes().to_vec()),
        ..KvCall::default()
    };
    let keep = KvKept { handle, under: vec![], key: "key-1".to_owned(), found: true, value: Some(Row::Int(7)) };
    let claimed = |client: &mut Client, tx: u32, input: &str| {
        in_tx(client, tx, method::KV_ONCE_CLAIM, &call(input)).map(|body| KvAnswer::decode(&body).unwrap())
    };
    for commit in [false, true] {
        let tx = client.open_stream(method::SQL_TX, &SqlTxOpen { handle: database, preview: false });
        client.next_on(tx);
        assert!(!claimed(&mut client, tx, "1").unwrap().found, "the run is the client's");
        assert_eq!(claimed(&mut client, tx, "1").unwrap_err().code, "invalid", "inside its own run");
        in_tx(&mut client, tx, method::KV_ONCE_KEEP, &keep).unwrap();
        assert_eq!(claimed(&mut client, tx, "1").unwrap().value, Some(Row::Int(7)), "as the transaction sees it");
        assert_eq!(claimed(&mut client, tx, "2").unwrap_err().code, "conflict");
        let last = SqlTxCall { commit, ..SqlTxCall::default() };
        client.write(Frame::new(Kind::Data, tx, last.encode()).ending());
        client.next_on(tx);
        let kept: KvAnswer = client.call(method::KV_ONCE_GET, &call("1")).unwrap();
        assert_eq!(kept.found, commit);
    }
}
