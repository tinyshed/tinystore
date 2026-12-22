//! `tinystore console` as a browser, Prometheus and a script meet it: the
//! page, what it shows of a store another program holds, and its events.

use std::io::{BufRead as _, Read as _, Write as _};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tinystore::jobs::Notice;
use tinystore::{Options, Store};

use crate::metrics::Ended;

const BINARY: &str = env!("CARGO_BIN_EXE_tinystore");
const HTML: &str = "<img src=x onerror=alert(1)>";

/// A console running on a port of its own, and where it answers.
struct Console {
    _process: Ended,
    address: String,
}

fn console(data: &Path, more: &[&str]) -> Console {
    let mut command = Command::new(BINARY);
    command.arg("console").arg(data).args(["--listen", "127.0.0.1:0"]).args(more);
    let mut process = Ended(command.stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap());
    let mut said = String::new();
    std::io::BufReader::new(process.0.stderr.take().unwrap()).read_line(&mut said).unwrap();
    let address = said.split("http://").nth(1).and_then(|rest| rest.split(' ').next()).expect(&said).to_owned();
    Console { _process: process, address }
}

impl Console {
    /// The status, the headers and the body a request is answered.
    fn asked(&self, request: &str, headers: &[&str]) -> (u16, String, String) {
        let mut stream = TcpStream::connect(&self.address).unwrap();
        let headers: String = headers.iter().map(|header| format!("{header}\r\n")).collect();
        write!(stream, "{request} HTTP/1.1\r\n{headers}\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap_or_else(|| panic!("{request}: {answer:?}"));
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        (status, head.to_owned(), body.to_owned())
    }

    fn get(&self, path: &str) -> (u16, String) {
        let (status, _, body) = self.asked(&format!("GET {path}"), &["Host: localhost"]);
        (status, body)
    }

    fn status(&self) -> Value {
        let (status, body) = self.get("/status");
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(&body).unwrap()
    }
}

/// A store this process holds, with a failed job, a schedule, an error in its
/// logs, an alert that fires and values nobody else may see.
fn filled(data: &Path) -> Store {
    let store = Store::open(data, Options { background: false, ..Options::default() }).unwrap();
    let emails = store.queue::<Value>("emails").attempts(1).open().unwrap();
    emails.add(&json!({ "to": "job-secret@example.com" })).unwrap();
    emails.run_due(|_: Value, _| Err::<(), _>("smtp 421")).unwrap();
    emails.add(&json!({ "to": "job-secret@example.com" })).unwrap();
    store.schedule("nightly").cron("30 3 * * *", "UTC").open().unwrap();
    let sessions = store.bucket::<String>("sessions").open().unwrap();
    sessions.set("42", &"kv-secret".to_owned()).unwrap();
    let audit = store.events("audit").open().unwrap();
    let failed = tinystore::records::NewEvent::new("pay").level(tinystore::records::Level::ERROR).message(HTML);
    audit.append_all([failed.fields(&json!({ "orderId": 981 }))]).unwrap();
    audit.append("signed_in", &json!({ "user": 42 })).unwrap();
    let notices = store.queue::<Notice>("notices").open().unwrap();
    let alert = store.alert("disk-low").every(Duration::from_secs(3600)).notify(&notices).open().unwrap();
    alert.run_now().unwrap();
    alert.run_due(|_| Ok::<_, String>(true)).unwrap();
    store
}

fn files_of(dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = entry.path().display().to_string();
        // SQLite's own, which any reader of a file may make
        if entry.file_type().unwrap().is_dir() {
            names.extend(files_of(&entry.path()));
        } else if !name.ends_with("-shm") && !name.ends_with("-wal") {
            names.push(name);
        }
    }
    names.sort();
    names
}

// contract: CLI-13
#[test]
fn the_console_shows_how_a_store_another_program_holds_stands_and_writes_nothing() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    let store = filled(&data);
    let before = files_of(&data);
    let console = console(&data, &[]);

    let read = console.status();
    let queues = read["queues"]["items"].as_array().unwrap();
    let emails = queues.iter().find(|queue| queue["name"] == "emails").unwrap();
    assert_eq!((&emails["failed"]["count"], &emails["waiting"]["count"]), (&json!(1), &json!(1)));
    assert_eq!(emails["lastError"], "smtp 421");
    assert_eq!(read["schedules"]["items"][0]["name"], "nightly");
    assert_eq!(read["schedules"]["total"], 1, "an alert is no schedule: {read}");
    assert_eq!(
        (&read["alerts"]["items"][0]["name"], &read["alerts"]["items"][0]["state"]),
        (&json!("disk-low"), &json!("firing"))
    );
    assert_eq!(
        (&read["errors"]["items"][0]["text"], &read["errors"]["items"][0]["fields"]),
        (&json!(HTML), &json!("orderId=981"))
    );
    assert!(read["files"]["bytes"].as_u64().unwrap() > 0 && read["holder"].is_null(), "{read}");

    let (status, head, page) = console.asked("GET /", &["Host: localhost"]);
    assert!(status == 200 && head.contains("Content-Security-Policy: default-src 'none'"), "{head}");
    assert!(!page.contains("NONCE") && !page.contains(HTML) && !page.contains("innerHTML"));
    for path in ["/", "/status", "/metrics", "/events?stream=audit"] {
        let body = console.get(path).1;
        assert!(!body.contains("kv-secret") && !body.contains("job-secret"), "{path}: {body}");
    }
    assert_eq!(console.asked("POST /status", &["Host: localhost"]).0, 405);
    assert_eq!(console.asked("DELETE /events?stream=audit", &["Host: localhost"]).0, 405);
    assert_eq!(console.get("/nowhere").0, 404);
    assert_eq!(console.asked("HEAD /", &["Host: localhost"]).2, "");
    assert_eq!(files_of(&data), before, "the console makes no file");
    store.close().unwrap();
}

// contract: CLI-14
#[test]
fn the_consoles_events_are_the_lines_events_list_prints() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    let store = filled(&data);
    let console = console(&data, &[]);
    let listed = |more: &[&str]| {
        let command =
            Command::new(BINARY).arg("events").arg(&data).args(["list", "audit", "--json"]).args(more).output();
        String::from_utf8(command.unwrap().stdout).unwrap()
    };
    assert_eq!(console.get("/events?stream=audit"), (200, listed(&[])));
    let one = console.get("/events?stream=audit&since=1h&where=user%3A%3D42");
    assert_eq!((one.0, one.1.lines().count()), (200, 1), "{}", one.1);
    assert_eq!(console.get("/events?stream=audit&level=error").1.lines().count(), 1);
    let first = console.get("/events?stream=audit&limit=1").1;
    let next: Value = serde_json::from_str(first.lines().last().unwrap()).unwrap();
    let rest = console.get(&format!("/events?stream=audit&limit=1&after={}", next["next"].as_str().unwrap())).1;
    assert!(rest.contains("signed_in") && !first.contains("signed_in"), "{first}{rest}");
    let misspelt = console.get("/events?stream=audit&sinse=1h");
    assert!(misspelt.0 == 400 && misspelt.1.contains("since"), "it names the nearest: {}", misspelt.1);
    assert_eq!(console.get("/events").0, 400);
    assert_eq!(console.get("/events?stream=nowhere").0, 404);
    store.close().unwrap();
}

// contract: CLI-15
#[test]
fn a_client_that_drips_its_request_holds_up_no_other_and_is_let_go() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    Store::open(&data, Options::default()).unwrap().close().unwrap();
    let console = console(&data, &[]);
    let started = Instant::now();
    let mut dripping = TcpStream::connect(&console.address).unwrap();
    dripping.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let dripped = std::thread::spawn(move || {
        for byte in "GET /status HTTP/1.1".bytes().cycle() {
            if dripping.write_all(&[byte]).is_err() || started.elapsed() > Duration::from_secs(20) {
                return started.elapsed();
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        unreachable!("a cycle has no end")
    });
    std::thread::sleep(Duration::from_millis(300));
    let asked = Instant::now();
    assert_eq!(console.get("/status").0, 200);
    assert!(asked.elapsed() < Duration::from_secs(4), "another waited {:?}", asked.elapsed());
    let held = dripped.join().unwrap();
    assert!(held < Duration::from_secs(15), "a client that never ends its request was held {held:?}");
}

// contract: SEC-08
#[test]
fn a_console_other_machines_reach_needs_tokens_and_asks_every_route_for_one() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    Store::open(&data, Options::default()).unwrap().close().unwrap();
    let open = Command::new(BINARY).arg("console").arg(&data).args(["--listen", "0.0.0.0:0"]).output().unwrap();
    assert_eq!(open.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&open.stderr).contains("--tokens"), "{open:?}");

    let token = tinystore::local::base64url(&[7; 32]);
    let tokens = dirs.path().join("tokens.txt");
    std::fs::write(&tokens, format!("read {token}\n")).unwrap();
    let console = console(&data, &["--tokens", tokens.to_str().unwrap()]);
    for path in ["/", "/status", "/metrics", "/events?stream=audit"] {
        let (status, head, _) = console.asked(&format!("GET {path}"), &["Host: localhost"]);
        assert!(status == 401 && head.contains("WWW-Authenticate: Basic"), "{path}: {head}");
    }
    let bearer = format!("Authorization: Bearer {token}");
    assert_eq!(console.asked("GET /status", &["Host: console.example", &bearer]).0, 200);
}

// contract: SEC-08
#[test]
fn a_name_another_site_points_at_this_machine_reads_nothing() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    Store::open(&data, Options::default()).unwrap().close().unwrap();
    let console = console(&data, &[]);
    assert_eq!(console.asked("GET /status", &["Host: evil.example:7070"]).0, 403);
    assert_eq!(console.asked("GET /status", &["Host: localhost", "Sec-Fetch-Site: cross-site"]).0, 403);
}
