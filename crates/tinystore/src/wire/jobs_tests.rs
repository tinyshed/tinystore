use std::time::Duration;

use crate::pipe::fixture::{Client, answered};
use crate::pipe::{Connect, Pipe};
use crate::wire::codec::Message;
use crate::wire::frame::{self, Frame, Kind};
use crate::wire::protocol::{
    Empty, Handle, Hello, JobsAlert, JobsAlertOpen, JobsAnswer, JobsAnswerTo, JobsAwait, JobsAwaited, JobsBackoff,
    JobsCalendar, JobsCall, JobsChanged, JobsCounts, JobsGather, JobsGathered, JobsHeld, JobsId, JobsJob, JobsKept,
    JobsList, JobsOp, JobsPage, JobsQueueOpen, JobsQuiet, JobsRuns, JobsRunsPage, JobsScheduleOpen, JobsSettle,
    JobsStep, JobsTx, JobsTxResults, JobsWork, method,
};
use crate::{Options, Store};

fn queue(client: &mut Client, name: &str) -> u64 {
    let open = JobsQueueOpen { name: name.to_owned(), ..JobsQueueOpen::default() };
    client.call::<Handle>(method::JOBS_QUEUE_OPEN, &open).unwrap().handle
}

fn job(handle: u64, id: &str, value: &str) -> JobsCall {
    JobsCall { handle, id: Some(id.to_owned()), value: value.to_owned(), ..JobsCall::default() }
}

fn add(client: &mut Client, call: &JobsCall) -> bool {
    client.call::<JobsChanged>(method::JOBS_ADD, call).unwrap().changed
}

fn get(client: &mut Client, handle: u64, id: &str) -> JobsJob {
    client.call(method::JOBS_GET, &JobsId { handle, id: id.to_owned(), row: None }).unwrap()
}

/// Starts a worker on a queue, its stream open both ways once the `RESPONSE`
/// came.
fn work(client: &mut Client, handle: u64, concurrency: Option<u64>) -> u32 {
    start(client, &JobsWork { handle, concurrency, ..JobsWork::default() })
}

fn start(client: &mut Client, work: &JobsWork) -> u32 {
    let stream = client.open_stream(method::JOBS_WORK, work);
    let started = client.next_on(stream);
    assert_eq!((started.kind, started.flags), (Kind::Response, 0), "the stream stays open");
    stream
}

fn held(client: &mut Client, stream: u32) -> JobsHeld {
    let frame = client.next_on(stream);
    assert_eq!((frame.kind, frame.flags), (Kind::Data, 0), "a held job, the stream open");
    JobsHeld::decode(&frame.body).unwrap()
}

fn answer(client: &mut Client, stream: u32, answer: &JobsAnswer) {
    client.write(Frame::new(Kind::Data, stream, answer.encode()));
}

fn how(run: u64, how: &str) -> JobsAnswer {
    JobsAnswer { run, how: how.to_owned(), ..JobsAnswer::default() }
}

/// Ends the client's side of a worker, and returns the server's last frame.
fn end(client: &mut Client, stream: u32) -> Frame {
    client.write(Frame::new(Kind::Data, stream, Vec::new()).ending());
    client.next_on(stream)
}

/// Watches a job, the stream open once the `RESPONSE` came.
fn watch(client: &mut Client, handle: u64, id: &str) -> u32 {
    let stream = client.start(method::JOBS_WATCH, &JobsId { handle, id: id.to_owned(), row: None });
    let started = client.next_on(stream);
    assert_eq!((started.kind, started.flags), (Kind::Response, 0), "the watch stays open");
    stream
}

fn seen(client: &mut Client, stream: u32) -> JobsJob {
    let frame = client.next_on(stream);
    assert_eq!((frame.kind, frame.flags), (Kind::Data, 0), "the job as it is now, the watch open");
    JobsJob::decode(&frame.body).unwrap()
}

#[test]
fn a_client_adds_finds_and_cancels_jobs_by_their_ids() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "emails");
    let welcome = JobsCall { delay: Some(60_000), ..job(handle, "welcome:42", r#"{"to":"ada@example.com"}"#) };

    assert!(add(&mut client, &welcome));
    assert!(!add(&mut client, &welcome), "the id is taken");
    let found = get(&mut client, handle, "welcome:42");
    assert_eq!((found.found, found.state.as_str()), (true, "scheduled"));
    assert_eq!(found.value.as_deref(), Some(r#"{"to":"ada@example.com"}"#), "the JSON as it came");

    let grace = job(handle, "welcome:42", r#"{"to":"grace@example.com"}"#);
    assert!(client.call::<JobsChanged>(method::JOBS_UPDATE, &grace).unwrap().changed);
    let updated = get(&mut client, handle, "welcome:42");
    assert_eq!((updated.state.as_str(), updated.value), ("scheduled", grace.value.clone().into()), "its time kept");

    let page: JobsPage = client
        .call(method::JOBS_LIST, &JobsList { handle, prefix: Some("welcome:".into()), ..JobsList::default() })
        .unwrap();
    assert_eq!(page.jobs.iter().map(|job| job.id.as_deref()).collect::<Vec<_>>(), [Some("welcome:42")]);

    let id = JobsId { handle, id: "welcome:42".to_owned(), row: None };
    assert!(client.call::<JobsChanged>(method::JOBS_CANCEL, &id).unwrap().changed);
    assert!(!get(&mut client, handle, "welcome:42").found);
    assert!(!client.call::<JobsChanged>(method::JOBS_UPDATE, &grace).unwrap().changed, "no job to change");
}

// contract: JOB-25
#[test]
fn a_job_past_ten_thousand_ahead_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "videos");
    let op = |at: usize| JobsOp {
        method: u64::from(method::JOBS_ADD),
        call: Some(job(handle, &format!("{at:05}"), "{}")),
        ..JobsOp::default()
    };
    let writes = (0..=10_000).map(op).collect();
    client.call::<JobsTxResults>(method::JOBS_TX, &JobsTx { writes }).unwrap();
    let ahead = |client: &mut Client, id: &str| {
        let found = get(client, handle, id);
        (found.ahead, found.ahead_at_least)
    };
    assert_eq!(ahead(&mut client, "09999"), (9_999, false));
    assert_eq!(ahead(&mut client, "10000"), (10_000, false), "ten thousand is exact");
    add(&mut client, &job(handle, "last", "{}"));
    assert_eq!(ahead(&mut client, "last"), (10_000, true), "past it, ten thousand and at least");
}

fn page(client: &mut Client, list: &JobsList) -> JobsPage {
    client.call(method::JOBS_LIST, list).unwrap()
}

fn cancel(client: &mut Client, id: &JobsId) -> bool {
    client.call::<JobsChanged>(method::JOBS_CANCEL, id).unwrap().changed
}

// contract: JOB-15
#[test]
fn a_client_cancels_a_job_without_an_id_by_the_row_its_page_gave() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "emails");
    for value in ["1", "2"] {
        let call = JobsCall { handle, value: value.to_owned(), delay: Some(60_000), ..JobsCall::default() };
        assert!(add(&mut client, &call));
    }
    add(&mut client, &job(handle, "welcome", "3"));
    let listed = page(&mut client, &JobsList { handle, ..JobsList::default() });
    let rows: Vec<_> = listed.jobs.iter().map(|job| (job.id.as_deref(), job.row.is_some())).collect();
    assert_eq!(rows, [(Some("welcome"), false), (None, true), (None, true)], "a row names a job without an id");

    let first = JobsId { handle, row: listed.jobs[1].row.clone(), ..JobsId::default() };
    assert!(cancel(&mut client, &first));
    assert!(!cancel(&mut client, &first), "cancelled already");
    let left = page(&mut client, &JobsList { handle, ..JobsList::default() });
    assert_eq!(left.jobs.iter().map(|job| job.value.as_deref()).collect::<Vec<_>>(), [Some("3"), Some("2")]);

    let both = JobsId { id: "welcome".to_owned(), ..first.clone() };
    let refused = client.call::<JobsChanged>(method::JOBS_CANCEL, &both).unwrap_err();
    assert_eq!(refused.code, "invalid", "an id or a row, not both: {}", refused.message);
    let unknown = JobsId { row: Some("chat:42".to_owned()), ..first.clone() };
    assert_eq!(client.call::<JobsChanged>(method::JOBS_CANCEL, &unknown).unwrap_err().code, "invalid");
    let get = client.call::<JobsJob>(method::JOBS_GET, &first).unwrap_err();
    assert_eq!(get.code, "invalid", "a row names a job to a cancel alone: {}", get.message);

    let second = JobsId { handle, row: left.jobs[1].row.clone(), ..JobsId::default() };
    let op = JobsOp { method: u64::from(method::JOBS_CANCEL), id: Some(second), ..JobsOp::default() };
    let done: JobsTxResults = client.call(method::JOBS_TX, &JobsTx { writes: vec![op] }).unwrap();
    assert!(done.outcomes[0].changed, "a transaction cancels by a row too");
}

// contract: JOB-16
#[test]
fn a_client_counts_the_jobs_of_a_queue_in_each_state() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "emails");
    add(&mut client, &JobsCall { delay: Some(60_000), ..job(handle, "later", "1") });
    add(&mut client, &job(handle, "now", "2"));
    let counts: JobsCounts = client.call(method::JOBS_COUNTS, &Handle { handle }).unwrap();
    assert_eq!(counts, JobsCounts { scheduled: 1, waiting: 1, ..JobsCounts::default() });
    let stream = work(&mut client, handle, Some(1));
    held(&mut client, stream);
    let counts: JobsCounts = client.call(method::JOBS_COUNTS, &Handle { handle }).unwrap();
    assert_eq!((counts.waiting, counts.running), (0, 1), "the job the client holds runs");
}

// contract: JOB-12
#[test]
fn a_walks_page_has_a_job_whose_value_no_longer_reads_as_its_failure_in_its_place() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "emails");
    for id in ["a", "b", "c"] {
        add(&mut client, &JobsCall { delay: Some(60_000), ..job(handle, id, "{}") });
    }
    let file = rusqlite::Connection::open(dir.path().join("jobs.db")).unwrap();
    file.execute("update _tinystore_jobs set value = x'ff' where key = 'b'", []).unwrap();

    let failed = client.call::<JobsPage>(method::JOBS_LIST, &JobsList { handle, ..JobsList::default() }).unwrap_err();
    assert_eq!(failed.code, "corrupt", "a page fails on it: {}", failed.message);
    let walked = page(&mut client, &JobsList { handle, walk: true, ..JobsList::default() });
    let ids: Vec<_> = walked.jobs.iter().map(|job| job.id.as_deref()).collect();
    assert_eq!(ids, [Some("a"), None, Some("c")]);
    let failure = walked.jobs[1].failure.as_ref().expect("its failure in its place");
    assert_eq!(failure.code, "corrupt");
    assert!(failure.message.contains(r#"id "b""#), "it names the job: {}", failure.message);
}

#[test]
fn a_value_that_is_not_json_is_refused_before_it_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "emails");
    let failed = client.call::<JobsChanged>(method::JOBS_ADD, &job(handle, "a", "{")).unwrap_err();
    assert_eq!(failed.code, "invalid");
    assert!(failed.message.contains("not JSON"), "{}", failed.message);
    assert!(!get(&mut client, handle, "a").found);
}

#[test]
fn a_client_works_a_queue_one_job_at_a_time_for_each_handler() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "emails");
    for n in 1..=3 {
        add(&mut client, &job(handle, &format!("e{n}"), &n.to_string()));
    }
    let stream = work(&mut client, handle, Some(1));

    let first = held(&mut client, stream);
    assert_eq!((first.id.as_deref(), first.value.as_deref(), first.attempt), (Some("e1"), Some("1"), 1));
    assert!(client.silent_on(stream, Duration::from_millis(100)), "one handler holds one job at a time");
    assert_eq!(get(&mut client, handle, "e1").state, "running");
    answer(&mut client, stream, &how(first.run, "done"));
    for n in 2..=3 {
        let next = held(&mut client, stream);
        assert_eq!(next.id, Some(format!("e{n}")), "in the order of their time");
        answer(&mut client, stream, &how(next.run, "done"));
    }

    answer(&mut client, stream, &how(0, "stop"));
    let last = client.next_on(stream);
    assert_eq!((last.kind, last.flags), (Kind::Data, frame::END), "the worker wrote what it was told, and ended");
    for n in 1..=3 {
        assert!(!get(&mut client, handle, &format!("e{n}")).found, "e{n} is done, and no dedupe keeps it");
    }
    assert_eq!(client.pipe.streams(), 0, "every stream ended once");
}

#[test]
fn a_worker_until_idle_runs_what_is_due_and_then_its_stream_ends() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "emails");
    add(&mut client, &job(handle, "now", "null"));
    add(&mut client, &JobsCall { delay: Some(3_600_000), ..job(handle, "later", "null") });
    let due = JobsWork { handle, until_idle: true, ..JobsWork::default() };

    let stream = start(&mut client, &due);
    let first = held(&mut client, stream);
    assert_eq!(first.id.as_deref(), Some("now"));
    answer(&mut client, stream, &how(first.run, "done"));
    let last = client.next_on(stream);
    assert_eq!((last.kind, last.flags), (Kind::Data, frame::END), "nothing more is due");
    assert_eq!(get(&mut client, handle, "later").state, "scheduled", "a later job waits for its time");

    let idle = start(&mut client, &due);
    assert_eq!(client.next_on(idle).flags, frame::END, "a queue with nothing due ends its worker at once");
    assert_eq!(client.pipe.streams(), 0, "every stream ended once");
}

#[test]
fn a_stopped_worker_takes_no_job_more_and_gives_back_those_it_never_sent() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "emails");
    for n in 1..=3 {
        add(&mut client, &job(handle, &format!("e{n}"), "null"));
    }
    let stream = work(&mut client, handle, Some(1));
    let first = held(&mut client, stream);

    answer(&mut client, stream, &how(0, "stop"));
    assert!(client.silent_on(stream, Duration::from_millis(200)), "no job after the stop, the one in hand unanswered");
    answer(&mut client, stream, &how(first.run, "done"));
    let last = client.next_on(stream);
    assert_eq!((last.kind, last.flags), (Kind::Data, frame::END), "the stream ends once the job in hand is answered");

    assert!(!get(&mut client, handle, "e1").found, "the job in hand was answered");
    let second = get(&mut client, handle, "e2");
    assert_eq!((second.state.as_str(), second.attempt), ("waiting", 0), "claimed ahead, never sent, given back");
}

#[test]
fn a_job_the_client_holds_when_its_worker_ends_fails_that_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "emails");
    add(&mut client, &job(handle, "e1", "null"));
    let stream = work(&mut client, handle, None);
    held(&mut client, stream);

    assert_eq!(end(&mut client, stream).flags, frame::END);
    let failed = get(&mut client, handle, "e1");
    assert_eq!((failed.state.as_str(), failed.attempt), ("scheduled", 1), "it retries after its backoff");
    assert!(failed.error.unwrap_or_default().contains("ended with the job in hand"));
}

// contract: ERR-03, ERR-06
#[test]
fn an_answer_with_a_time_no_job_may_have_is_refused_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "emails");
    add(&mut client, &job(handle, "e1", "null"));
    let stream = work(&mut client, handle, None);
    let first = held(&mut client, stream);

    answer(&mut client, stream, &JobsAnswer { delay: Some(u64::MAX), ..how(first.run, "snooze") });
    let refused = client.next_on(stream);
    assert_eq!(refused.flags, frame::END | frame::ERROR, "a refused answer fails its stream, as every one does");
    let failure = answered::<Empty>(&refused).unwrap_err();
    assert_eq!(failure.code, "invalid", "{}", failure.message);
    assert!(failure.message.contains("outside the years 1 to 9999"), "{}", failure.message);
    let failed = get(&mut client, handle, "e1");
    assert_eq!((failed.state.as_str(), failed.attempt), ("scheduled", 1), "the snooze wrote nothing");
    assert!(failed.error.unwrap_or_default().contains("ended with the job in hand"), "its worker's end did");
}

#[test]
fn a_client_that_leaves_with_a_job_in_hand_fails_that_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "emails");
    add(&mut client, &job(handle, "e1", "null"));
    let stream = work(&mut client, handle, None);
    held(&mut client, stream);
    drop(client);

    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "emails");
    let failed = get(&mut client, handle, "e1");
    assert_eq!((failed.state.as_str(), failed.attempt), ("scheduled", 1));
}

#[test]
fn a_cancel_of_a_job_the_client_holds_tells_its_handler_and_settles_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "emails");
    add(&mut client, &job(handle, "e1", "null"));
    add(&mut client, &job(handle, "e2", "null"));
    let stream = work(&mut client, handle, Some(1));
    let first = held(&mut client, stream);

    let id = JobsId { handle, id: "e1".to_owned(), row: None };
    assert!(client.call::<JobsChanged>(method::JOBS_CANCEL, &id).unwrap().changed);
    let notice = held(&mut client, stream);
    assert_eq!((notice.run, notice.cancelled), (first.run, true));
    let second = held(&mut client, stream);
    assert_eq!(second.id.as_deref(), Some("e2"), "the cancelled job's handler is free for the next");

    answer(&mut client, stream, &how(first.run, "fail"));
    answer(&mut client, stream, &how(second.run, "done"));
    assert_eq!(end(&mut client, stream).flags, frame::END);
    assert!(!get(&mut client, handle, "e1").found, "the answer after the cancel settled nothing");
    assert!(!get(&mut client, handle, "e2").found);
}

#[test]
fn a_step_one_attempt_kept_is_found_by_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "orders");
    add(&mut client, &job(handle, "o1", "null"));
    let stream = work(&mut client, handle, None);
    let first = held(&mut client, stream);

    let step = JobsStep { run: first.run, name: "charge".to_owned(), answer: None };
    assert!(!client.call::<JobsKept>(method::JOBS_STEP, &step).unwrap().found);
    let charged = JobsStep { answer: Some(r#"{"charge":"ch_1"}"#.to_owned()), ..step.clone() };
    client.call::<Empty>(method::JOBS_KEEP, &charged).unwrap();
    let retry =
        JobsAnswer { delay: Some(0), error: Some("the mail server is down".to_owned()), ..how(first.run, "retry") };
    answer(&mut client, stream, &retry);

    let second = held(&mut client, stream);
    assert_eq!((second.id.as_deref(), second.attempt), (Some("o1"), 2));
    let kept: JobsKept = client.call(method::JOBS_STEP, &JobsStep { run: second.run, ..step.clone() }).unwrap();
    assert_eq!(kept.answer.as_deref(), Some(r#"{"charge":"ch_1"}"#));
    let stale = client.call::<JobsKept>(method::JOBS_STEP, &step).unwrap_err();
    assert_eq!(stale.code, "conflict", "the first run was answered: {}", stale.message);

    answer(&mut client, stream, &how(second.run, "done"));
    assert_eq!(end(&mut client, stream).flags, frame::END);
}

#[test]
fn what_a_handler_reports_shows_while_its_job_runs() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "videos");
    add(&mut client, &job(handle, "v1", "null"));
    let stream = work(&mut client, handle, None);
    let run = held(&mut client, stream).run;

    answer(&mut client, stream, &JobsAnswer { progress: Some(r#"{"frames":120}"#.to_owned()), ..how(run, "progress") });
    let running = get(&mut client, handle, "v1");
    assert_eq!((running.state.as_str(), running.progress.as_deref()), ("running", Some(r#"{"frames":120}"#)));

    let past = format!("\"{}\"", "x".repeat(5000));
    answer(&mut client, stream, &JobsAnswer { progress: Some(past), ..how(run, "progress") });
    let failed = client.next_on(stream);
    assert_eq!(
        (failed.kind, failed.flags),
        (Kind::Data, frame::END | frame::ERROR),
        "a progress past 4 KiB fails the stream"
    );
    assert_eq!(get(&mut client, handle, "v1").attempt, 1, "the job in hand failed its attempt");
}

#[test]
fn the_server_sends_a_worker_no_more_than_the_credit_its_client_granted() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::connect(dir.path());
    let hello = Hello { protocol: 1, stream_credit: Some(1024), ..Hello::default() };
    assert_eq!(client.greet(hello).unwrap().max_body, 1024, "a body fits the credit it is sent under");
    let handle = queue(&mut client, "emails");
    for n in 0..4 {
        add(&mut client, &job(handle, &format!("e{n}"), &format!("\"{}\"", "x".repeat(300))));
    }
    let stream = work(&mut client, handle, Some(4));

    let mut sent = Vec::new();
    while !client.silent_on(stream, Duration::from_millis(200)) {
        sent.push(client.next_on(stream).body.len());
    }
    assert!(sent.len() < 4 && sent.iter().sum::<usize>() <= 1024, "within the credit: {sent:?}");
    client.write(Frame::new(Kind::Credit, stream, 1024u32.to_le_bytes().to_vec()));
    let more = held(&mut client, stream);
    assert!(more.id.is_some(), "a grant lets the next job go");
}

/// Nine workers on one connection, each sent less than the half of its
/// stream's window that its own grant waits for: the connection's credit
/// still comes back, or the client could send none of their answers more.
#[test]
fn what_a_client_answers_its_workers_gives_the_connections_credit_back_whatever_their_streams_grant() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "idle");
    let streams: Vec<u32> = (0..9).map(|_| work(&mut client, handle, Some(1))).collect();
    let progress = JobsAnswer { progress: Some(format!("\"{}\"", "x".repeat(4000))), ..how(0, "progress") };
    let item = progress.encode().len() as u64;
    let each = (870 << 10) / item;
    let mut sent = 0;
    for _ in 0..each {
        for &stream in &streams {
            answer(&mut client, stream, &progress);
            sent += item;
        }
    }

    let mut granted = 0;
    while let Some(frame) = client.reader.next(1 << 22).unwrap() {
        if (frame.kind, frame.stream) == (Kind::Credit, 0) {
            granted += u64::from(u32::from_le_bytes(frame.body[..4].try_into().unwrap()));
        }
    }
    let window = super::super::session::CONNECTION_CREDIT;
    assert!(sent > window - (1 << 20), "the client sent near its window: {sent}");
    assert!(window - sent + granted >= window / 2, "sent {sent}, and the connection granted {granted} back");
}

#[test]
fn a_closing_server_hands_its_workers_no_job_more() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Options::default()).unwrap();
    let mut client = Client::over(Pipe::connect(&store, Connect::default()).unwrap());
    client.hello(1).unwrap();
    let handle = queue(&mut client, "emails");
    add(&mut client, &job(handle, "e1", "null"));
    add(&mut client, &job(handle, "e2", "null"));
    let stream = work(&mut client, handle, Some(1));
    let first = held(&mut client, stream);

    client.pipe.go_away();
    answer(&mut client, stream, &how(first.run, "done"));
    let last = client.next_on(stream);
    assert_eq!((last.kind, last.flags), (Kind::Data, frame::END), "no job after the GOAWAY, and the stream ends");
    drop(client);

    let jobs = store.queue::<serde_json::Value>("emails").open().unwrap();
    assert!(jobs.get("e1").unwrap().is_none(), "the job in hand was answered");
    let second = jobs.get("e2").unwrap().unwrap();
    assert_eq!((second.state, second.attempt), (crate::jobs::State::Waiting, 0));
    store.close().unwrap();
}

#[test]
fn a_watch_follows_its_job_through_a_client_worker_to_its_end() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "videos");
    add(&mut client, &job(handle, "v1", "null"));
    let watched = watch(&mut client, handle, "v1");
    assert_eq!(seen(&mut client, watched).state, "waiting", "the job as it is first");

    let stream = work(&mut client, handle, None);
    let run = held(&mut client, stream).run;
    assert_eq!(seen(&mut client, watched).state, "running");
    answer(&mut client, stream, &JobsAnswer { progress: Some("0.5".to_owned()), ..how(run, "progress") });
    assert_eq!(seen(&mut client, watched).progress.as_deref(), Some("0.5"));
    answer(&mut client, stream, &how(run, "done"));
    assert_eq!(seen(&mut client, watched).state, "done");
    let last = client.next_on(watched);
    assert_eq!((last.kind, last.flags), (Kind::Data, frame::END), "the watch ends with its job");

    assert_eq!(end(&mut client, stream).flags, frame::END);
    assert_eq!(client.pipe.streams(), 0, "every stream ended once");
}

#[test]
fn a_watch_ends_cancelled_with_its_job_and_at_once_with_no_job() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "videos");
    add(&mut client, &JobsCall { delay: Some(3_600_000), ..job(handle, "v1", "null") });
    let watched = watch(&mut client, handle, "v1");
    assert_eq!(seen(&mut client, watched).state, "scheduled");

    let id = JobsId { handle, id: "v1".to_owned(), row: None };
    assert!(client.call::<JobsChanged>(method::JOBS_CANCEL, &id).unwrap().changed);
    assert_eq!(seen(&mut client, watched).state, "cancelled");
    assert_eq!(client.next_on(watched).flags, frame::END);

    let nothing = watch(&mut client, handle, "never");
    let last = client.next_on(nothing);
    assert_eq!((last.kind, last.flags), (Kind::Data, frame::END), "an id with no job ends its watch at once");
    assert_eq!(client.pipe.streams(), 0, "every stream ended once");
}

#[test]
fn a_watch_the_client_cancels_or_its_server_leaves_ends_with_why() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Options::default()).unwrap();
    let mut client = Client::over(Pipe::connect(&store, Connect::default()).unwrap());
    client.hello(1).unwrap();
    let handle = queue(&mut client, "videos");
    add(&mut client, &JobsCall { delay: Some(3_600_000), ..job(handle, "v1", "null") });

    let cancelled = watch(&mut client, handle, "v1");
    seen(&mut client, cancelled);
    client.write(Frame::new(Kind::Cancel, cancelled, Vec::new()));
    let last = client.next_on(cancelled);
    assert_eq!(answered::<Empty>(&last).unwrap_err().code, "cancelled");

    let left = watch(&mut client, handle, "v1");
    seen(&mut client, left);
    client.pipe.go_away();
    let last = client.next_on(left);
    assert_eq!(answered::<Empty>(&last).unwrap_err().code, "unavailable", "watch again on another connection");
    assert_eq!(client.pipe.streams(), 0, "every stream ended once");
    drop(client);
    store.close().unwrap();
}

// contract: JOB-17
#[test]
fn a_client_upserts_a_job_alone_and_in_a_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "polls");
    let poll = JobsCall { every: Some(180_000), ..job(handle, "group:1", "1") };
    let upsert = |client: &mut Client, call: &JobsCall| client.call::<JobsChanged>(method::JOBS_UPSERT, call).unwrap();
    assert!(upsert(&mut client, &poll).changed, "added");
    assert!(!upsert(&mut client, &poll).changed, "it already was so");
    let slower = JobsCall { every: Some(3_600_000), ..poll.clone() };
    let op = JobsOp { method: u64::from(method::JOBS_UPSERT), call: Some(slower), id: None };
    let results: JobsTxResults = client.call(method::JOBS_TX, &JobsTx { writes: vec![op] }).unwrap();
    assert_eq!(results.outcomes, [JobsChanged { changed: true }]);
    assert!(get(&mut client, handle, "group:1").repeat.is_some_and(|repeat| repeat.starts_with("@every 1h")));
    let nameless = JobsCall { id: None, ..poll };
    let refused = client.call::<JobsChanged>(method::JOBS_UPSERT, &nameless).unwrap_err();
    assert_eq!(refused.code, "invalid", "{}", refused.message);
}

// contract: JOB-24
#[test]
fn a_queues_quiet_hours_hold_its_jobs_and_a_calls_none_or_own_wins() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let now = jiff::Timestamp::now();
    let hour = now.to_zoned(jiff::tz::TimeZone::UTC).hour();
    let at = |offset: i8| format!("{:02}:00", (hour + offset).rem_euclid(24));
    let quiet = JobsQuiet { from: at(-1), to: at(2), time_zone: "UTC".to_owned() };
    let open = JobsQueueOpen { name: "pushes".to_owned(), quiet: Some(quiet.clone()), ..JobsQueueOpen::default() };
    let handle = client.call::<Handle>(method::JOBS_QUEUE_OPEN, &open).unwrap().handle;
    assert!(add(&mut client, &job(handle, "held", "1")));
    assert!(add(&mut client, &JobsCall { no_quiet: true, ..job(handle, "urgent", "2") }));
    let end = now.as_millisecond() / 3_600_000 * 3_600_000 + 2 * 3_600_000;
    assert_eq!(get(&mut client, handle, "held").at, Some(end), "due at the hours' end");
    assert!(get(&mut client, handle, "urgent").at.is_some_and(|at| at - now.as_millisecond() < 60_000));
    let both = JobsCall { quiet: Some(quiet), no_quiet: true, ..job(handle, "both", "3") };
    let refused = client.call::<JobsChanged>(method::JOBS_ADD, &both).unwrap_err();
    assert_eq!(refused.code, "invalid", "{}", refused.message);
    let same = JobsQuiet { from: "23:00".to_owned(), to: "23:00".to_owned(), time_zone: "UTC".to_owned() };
    let refused =
        client.call::<JobsChanged>(method::JOBS_ADD, &JobsCall { quiet: Some(same), ..job(handle, "same", "4") });
    assert_eq!(refused.unwrap_err().code, "invalid");
}

// contract: JOB-22
#[test]
fn a_client_gathers_items_into_one_job_each_kept_as_it_came_and_a_value_no_list_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "notify-batch");
    let gather =
        |value: &str| JobsGather { call: Some(job(handle, "grades:7", value)), settle: 300_000, max: Some(3_600_000) };
    let first: JobsGathered = client.call(method::JOBS_GATHER, &gather(r#"[{"course":1}]"#)).unwrap();
    let second: JobsGathered = client.call(method::JOBS_GATHER, &gather("[2.50]")).unwrap();
    assert_eq!((first.added, first.count, second.added, second.count), (true, 1, false, 2));
    let kept = get(&mut client, handle, "grades:7");
    assert_eq!((kept.value.as_deref(), kept.at), (Some(r#"[{"course":1},2.50]"#), Some(second.at)));
    let refused = client.call::<JobsGathered>(method::JOBS_GATHER, &gather(r#"{"course":3}"#)).unwrap_err();
    assert_eq!(refused.code, "invalid", "{}", refused.message);
    assert!(refused.message.contains("grades:7"), "{}", refused.message);
    let callless = JobsGather { call: None, ..gather("[]") };
    assert_eq!(client.call::<JobsGathered>(method::JOBS_GATHER, &callless).unwrap_err().code, "invalid");
}

// contract: JOB-19
#[test]
fn a_call_gives_its_job_a_term_which_its_job_shows() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "reports");
    let at = crate::unix_millis(std::time::SystemTime::now()) + 3_600_000;
    assert!(add(&mut client, &JobsCall { expires_at: Some(at), ..job(handle, "report", "1") }));
    assert_eq!(get(&mut client, handle, "report").expires_at, Some(at));
    assert!(add(&mut client, &JobsCall { ttl: Some(60_000), ..job(handle, "push", "2") }));
    assert!(get(&mut client, handle, "push").expires_at.is_some());
    let both = JobsCall { ttl: Some(60_000), expires_at: Some(at), ..job(handle, "both", "3") };
    let refused = client.call::<JobsChanged>(method::JOBS_ADD, &both).unwrap_err();
    assert_eq!(refused.code, "invalid", "{}", refused.message);
}

// contract: JOB-18, JOB-20
#[test]
fn a_call_gives_its_job_a_dedupe_of_a_calendar_and_a_keep_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "crawl");
    let day = JobsCalendar { calendar: "day".to_owned(), time_zone: "Europe/Moscow".to_owned() };
    let crawl = JobsCall { dedupe_calendar: Some(day.clone()), ..job(handle, "crawl:1", "1") };
    assert!(add(&mut client, &crawl));
    let push = JobsCall { keep: Some(0), ..job(handle, "push:1", "2") };
    assert!(add(&mut client, &push));
    let both = JobsCall { dedupe: Some(60_000), dedupe_calendar: Some(day), ..job(handle, "both", "3") };
    let refused = client.call::<JobsChanged>(method::JOBS_ADD, &both).unwrap_err();
    assert_eq!(refused.code, "invalid", "{}", refused.message);
    let nowhere = JobsCalendar { calendar: "day".to_owned(), time_zone: "Mars/Olympus".to_owned() };
    let open = JobsQueueOpen { name: "other".to_owned(), dedupe_calendar: Some(nowhere), ..JobsQueueOpen::default() };
    let refused = client.call::<Handle>(method::JOBS_QUEUE_OPEN, &open).unwrap_err();
    assert!(refused.message.contains("no such zone"), "{}", refused.message);
}

#[test]
fn a_schedule_opened_over_the_wire_keeps_its_one_job() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let open = JobsScheduleOpen {
        name: "nightly".to_owned(),
        cron: Some("10 3 * * *".to_owned()),
        time_zone: Some("Europe/Berlin".to_owned()),
        ..JobsScheduleOpen::default()
    };
    let handle = client.call::<Handle>(method::JOBS_SCHEDULE_OPEN, &open).unwrap().handle;
    let nightly = get(&mut client, handle, "nightly");
    assert_eq!((nightly.state.as_str(), nightly.repeat.as_deref()), ("scheduled", Some("10 3 * * * Europe/Berlin")));

    let refused = client.call::<JobsChanged>(method::JOBS_ADD, &job(handle, "extra", "null")).unwrap_err();
    assert_eq!(refused.code, "invalid", "{}", refused.message);

    // contract: JOB-21
    client.call::<Empty>(method::JOBS_RUN_NOW, &Handle { handle }).unwrap();
    assert_eq!(get(&mut client, handle, "nightly").state, "waiting", "due now, for a worker");
    let notes = queue(&mut client, "notes");
    let refused = client.call::<Empty>(method::JOBS_RUN_NOW, &Handle { handle: notes }).unwrap_err();
    assert_eq!(refused.code, "invalid", "a queue's job runs now with an update: {}", refused.message);

    let zoneless = JobsScheduleOpen { time_zone: None, ..open };
    let failed = client.call::<Handle>(method::JOBS_SCHEDULE_OPEN, &zoneless).unwrap_err();
    assert!(failed.message.contains("needs a time zone"), "{}", failed.message);
}

// contract: JOB-26, JOB-27
#[test]
fn a_client_checks_an_alert_and_says_with_each_done_whether_its_condition_holds() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let notify = queue(&mut client, "notices");
    let open = JobsAlertOpen { name: "disk".to_owned(), notify, every: Some(3_600_000), ..JobsAlertOpen::default() };
    let alert = client.call::<Handle>(method::JOBS_ALERT_OPEN, &open).unwrap().handle;
    let stands =
        |client: &mut Client| client.call::<JobsAlert>(method::JOBS_ALERT_GET, &Handle { handle: alert }).unwrap();
    let clear = stands(&mut client);
    assert_eq!((clear.found, clear.state.as_str(), clear.since, clear.checked_at), (true, "clear", None, None));

    let checks = work(&mut client, alert, None);
    let check = |client: &mut Client, holds: bool| {
        client.call::<Empty>(method::JOBS_RUN_NOW, &Handle { handle: alert }).unwrap();
        let run = held(client, checks).run;
        answer(client, checks, &JobsAnswer { holds: Some(holds), ..how(run, "done") });
    };
    let notices = work(&mut client, notify, None);
    let told = |client: &mut Client| -> serde_json::Value {
        let notice = held(client, notices);
        answer(client, notices, &how(notice.run, "done"));
        serde_json::from_str(&notice.value.unwrap()).unwrap()
    };
    check(&mut client, true);
    let fired = told(&mut client);
    assert_eq!((fired["alert"].as_str(), fired["firing"].as_bool()), (Some("disk"), Some(true)));
    let firing = stands(&mut client);
    assert_eq!((firing.state.as_str(), firing.since.is_some(), firing.checked_at.is_some()), ("firing", true, true));
    check(&mut client, false);
    let cleared = told(&mut client);
    assert_eq!((cleared["firing"].as_bool(), &cleared["since"]), (Some(false), &fired["since"]));

    client.call::<Empty>(method::JOBS_RUN_NOW, &Handle { handle: alert }).unwrap();
    let silent = held(&mut client, checks).run;
    answer(&mut client, checks, &how(silent, "done"));
    let refused = answered::<Empty>(&client.next_on(checks)).unwrap_err();
    assert!(refused.message.contains("whether its condition holds"), "{}", refused.message);
    assert_eq!(stands(&mut client).state, "clear");

    add(&mut client, &job(notify, "other", "null"));
    let other = held(&mut client, notices).run;
    answer(&mut client, notices, &JobsAnswer { holds: Some(true), ..how(other, "done") });
    let refused = answered::<Empty>(&client.next_on(notices)).unwrap_err();
    assert!(refused.message.contains("an alert's check alone"), "{}", refused.message);

    let wrong = client.call::<JobsAlert>(method::JOBS_ALERT_GET, &Handle { handle: notify }).unwrap_err();
    assert_eq!(wrong.code, "invalid", "{}", wrong.message);
    let untold = client.call::<Handle>(method::JOBS_ALERT_OPEN, &JobsAlertOpen { notify: 99, ..open }).unwrap_err();
    assert_eq!(untold.code, "invalid", "{}", untold.message);
}

#[test]
fn a_transaction_of_jobs_writes_all_of_its_jobs_or_none() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let pushes = queue(&mut client, "pushes");
    let adds = |ids: &[&str]| -> Vec<JobsOp> {
        let op =
            |id: &&str| JobsOp { method: u64::from(method::JOBS_ADD), call: Some(job(pushes, id, "{}")), id: None };
        ids.iter().map(op).collect()
    };

    let mut writes = adds(&["ann", "bob"]);
    writes.push(JobsOp {
        method: u64::from(method::JOBS_SET),
        call: Some(JobsCall { handle: pushes, ..job(pushes, "", "{}") }),
        id: None,
    });
    let refused = client.call::<JobsTxResults>(method::JOBS_TX, &JobsTx { writes }).unwrap_err();
    assert_eq!(refused.code, "invalid", "{}", refused.message);
    assert_eq!(refused.what.unwrap().get("write").map(String::as_str), Some("2"), "the write that failed is named");
    assert!(!get(&mut client, pushes, "ann").found, "and none of them was written");

    let mut writes = adds(&["ann", "bob", "ann"]);
    writes.push(JobsOp {
        method: u64::from(method::JOBS_CANCEL),
        call: None,
        id: Some(JobsId { handle: pushes, id: "bob".to_owned(), row: None }),
    });
    let done: JobsTxResults = client.call(method::JOBS_TX, &JobsTx { writes }).unwrap();
    let changed: Vec<bool> = done.outcomes.iter().map(|outcome| outcome.changed).collect();
    assert_eq!(changed, [true, true, false, true], "an id taken inside the transaction adds nothing");
    assert!(get(&mut client, pushes, "ann").found && !get(&mut client, pushes, "bob").found);
    assert_eq!(client.pipe.streams(), 0);
}

#[test]
fn writes_of_jobs_in_flight_hold_no_thread_of_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Options { background: false, ..Options::default() }).unwrap();
    let mut client = Client::over(Pipe::connect(&store, Connect::default()).unwrap());
    client.hello(1).unwrap();
    let mail = queue(&mut client, "mail");
    let held = store.queue::<serde_json::Value>("mail").open().unwrap();
    let (began, begun) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();

    std::thread::scope(|scope| {
        // a transaction of jobs.db holds its writer, so that no add can commit
        let (store, held) = (&store, &held);
        let holding = scope.spawn(move || {
            store.tx(|tx| -> crate::Result<()> {
                tx.with(held).id("held").add(&serde_json::json!({}))?;
                began.send(()).unwrap();
                released.recv().unwrap();
                Ok(())
            })
        });
        begun.recv().unwrap();
        let adds: Vec<u32> =
            (0..40).map(|n| client.start(method::JOBS_ADD, &job(mail, &format!("job-{n}"), "{}"))).collect();
        // more adds wait than the session has threads, and a read is still answered
        let page: JobsPage = client.call(method::JOBS_LIST, &JobsList { handle: mail, ..JobsList::default() }).unwrap();
        assert!(page.jobs.is_empty(), "nothing is committed yet");
        release.send(()).unwrap();
        holding.join().unwrap().unwrap();
        for stream in adds {
            assert!(answered::<JobsChanged>(&client.next_on(stream)).unwrap().changed);
        }
    });
    assert_eq!(client.pipe.streams(), 0);
    drop(client);
    store.close().unwrap();
}

#[test]
fn a_client_that_read_its_answer_finds_its_stream_ended() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "emails");
    // a call of jobs is answered off the thread that reads the client's frames
    for _ in 0..20_000 {
        assert!(!get(&mut client, handle, "none").found);
        assert_eq!(client.pipe.streams(), 0, "the answer was read, and its stream is counted still");
    }
}

fn changed<M: Message>(client: &mut Client, called: u16, asked: &M) -> bool {
    client.call::<JobsChanged>(called, asked).unwrap().changed
}

// contract: JOB-30, JOB-31, JOB-32
#[test]
fn a_client_asks_its_check_first_and_a_person_settles_what_it_cannot_say() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let failed = queue(&mut client, "failed");
    let open = JobsQueueOpen {
        name: "courses".to_owned(),
        attempts: Some(1),
        backoff: Some(JobsBackoff { initial: 1, max: 1 }),
        failed_to: Some(failed),
        keep_done: Some(60_000),
        ..JobsQueueOpen::default()
    };
    let handle = client.call::<Handle>(method::JOBS_QUEUE_OPEN, &open).unwrap().handle;
    for id in ["a", "b"] {
        add(&mut client, &job(handle, id, "1"));
    }
    let asks = JobsWork { handle, check: Some("ask".to_owned()), ..JobsWork::default() };
    let stream = start(&mut client, &asks);
    for _ in 0..2 {
        let first = held(&mut client, stream);
        assert_eq!((first.ask, first.last_attempt, first.spent), (false, true, false), "a first run asks nothing");
        let lost = JobsAnswer { unanswered: true, error: Some("socket closed".into()), ..how(first.run, "retry") };
        answer(&mut client, stream, &lost);
    }
    let asked = held(&mut client, stream);
    assert!(asked.ask && asked.spent, "no attempt is left, and only its check");
    answer(&mut client, stream, &JobsAnswer { result: Some("41".into()), ..how(asked.run, "done") });
    let other = held(&mut client, stream);
    answer(&mut client, stream, &JobsAnswer { error: Some("remote down".into()), ..how(other.run, "unknown") });
    end(&mut client, stream);

    let (done, unknown) = (asked.id.unwrap(), other.id.unwrap());
    let found = get(&mut client, handle, &done);
    assert_eq!((found.state.as_str(), found.result.as_deref()), ("done", Some("41")));
    assert_eq!(get(&mut client, handle, &unknown).state, "unknown");
    assert_eq!(client.call::<JobsCounts>(method::JOBS_COUNTS, &Handle { handle }).unwrap().unknown, 1);
    let not_done = JobsSettle { handle, id: unknown.clone(), ..JobsSettle::default() };
    assert!(changed(&mut client, method::JOBS_SETTLE, &not_done));
    assert!(!changed(&mut client, method::JOBS_SETTLE, &not_done), "once");
    assert_eq!(get(&mut client, handle, &unknown).state, "failed");
    let told = page(&mut client, &JobsList { handle: failed, ..JobsList::default() });
    let said: serde_json::Value = serde_json::from_str(told.jobs[0].value.as_deref().unwrap()).unwrap();
    assert_eq!((said["id"].as_str(), said["queue"].as_str()), (Some(unknown.as_str()), Some("courses")));
}

// contract: JOB-33
#[test]
fn a_clients_run_waits_and_its_job_comes_back_with_the_answer() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = queue(&mut client, "refunds");
    add(&mut client, &job(handle, "41", "1"));
    let stream = work(&mut client, handle, None);
    let first = held(&mut client, stream);
    let asked = |run: u64| JobsAwait { run, name: "approval".to_owned() };
    assert_eq!(client.call::<JobsAwaited>(method::JOBS_AWAIT, &asked(first.run)).unwrap(), JobsAwaited::default());
    let waits = JobsAnswer { name: Some("approval".into()), timeout: Some(60_000), ..how(first.run, "wait") };
    answer(&mut client, stream, &waits);
    let yes = |id: &str| JobsAnswerTo { handle, id: id.into(), name: "approval".into(), answer: r#"{"ok":1}"#.into() };
    assert!(changed(&mut client, method::JOBS_ANSWER, &yes("41")));
    assert!(!changed(&mut client, method::JOBS_ANSWER, &yes("41")), "the first answer counts");
    let again = held(&mut client, stream);
    assert_eq!(again.attempt, 1, "a wait counts no attempt");
    let came: JobsAwaited = client.call(method::JOBS_AWAIT, &asked(again.run)).unwrap();
    assert_eq!(came, JobsAwaited { found: true, answer: Some(r#"{"ok":1}"#.into()), over: false });
    answer(&mut client, stream, &how(again.run, "done"));
    end(&mut client, stream);
    let gone = client.call::<JobsChanged>(method::JOBS_ANSWER, &yes("41")).unwrap_err();
    assert_eq!(gone.code, "not_found");
}

// contract: JOB-34
#[test]
fn a_client_reads_the_runs_a_schedule_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let open = JobsScheduleOpen {
        name: "sync".to_owned(),
        every: Some(3_600_000),
        keep_runs: Some(86_400_000),
        ..JobsScheduleOpen::default()
    };
    let handle = client.call::<Handle>(method::JOBS_SCHEDULE_OPEN, &open).unwrap().handle;
    client.call::<Empty>(method::JOBS_RUN_NOW, &Handle { handle }).unwrap();
    let stream = work(&mut client, handle, None);
    let run = held(&mut client, stream);
    answer(&mut client, stream, &JobsAnswer { result: Some(r#"{"rows":812}"#.into()), ..how(run.run, "done") });
    end(&mut client, stream);
    let page: JobsRunsPage = client.call(method::JOBS_RUNS, &JobsRuns { handle, ..JobsRuns::default() }).unwrap();
    assert_eq!((page.runs.len(), page.next), (1, None));
    let kept = &page.runs[0];
    assert_eq!((kept.outcome.as_str(), kept.result.as_deref()), ("done", Some(r#"{"rows":812}"#)));
    assert!(get(&mut client, handle, "sync").success_ended_at.is_some());
}
