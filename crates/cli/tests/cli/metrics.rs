//! `tinystore metrics` as a shell runs it: a text on stdin, or a stream that
//! does not end, written through the server that holds the directory, or a
//! sidecar the command starts, and refused where no other process can
//! write; and the store's series read, aggregated and deleted.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::json;
use tinystore::metrics::Series;
use tinystore::{ErrorKind, Options, Store};

const BINARY: &str = env!("CARGO_BIN_EXE_tinystore");

/// A store's directory, made and let go.
fn made(dir: &Path) {
    Store::open(dir, Options::default()).unwrap().close().unwrap();
}

/// A line of Prometheus text a second before now.
fn rtt(target: &str, value: f64) -> String {
    let at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() - 1000;
    format!("ping_rtt_ms{{target=\"{target}\"}} {value} {at}\n")
}

fn ingest(dir: &Path, text: &str) -> Output {
    let mut command = Command::new(BINARY)
        .arg("metrics")
        .arg(dir)
        .args(["ingest", "--keep", "30d"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    command.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
    command.wait_with_output().unwrap()
}

fn said(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

fn stop(dir: &Path) {
    let stopped = Command::new(BINARY).arg("stop").arg(dir).output().unwrap();
    assert!(stopped.status.success(), "{}", said(&stopped));
}

/// The store, once the server that held it has let it go: on Windows a
/// process holds its files until it has exited.
fn opened(dir: &Path) -> Store {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match Store::open(dir, Options::default()) {
            Ok(store) => return store,
            Err(error) if error.kind() == ErrorKind::InUse && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => panic!("{error}"),
        }
    }
}

/// The targets of `ping_rtt_ms` in the store, once its server let it go.
fn targets(dir: &Path) -> Vec<String> {
    let store = opened(dir);
    let read =
        store.metrics().unwrap().query().name("ping_rtt_ms").since(Duration::from_secs(3600)).read().unwrap().series;
    let mut targets: Vec<String> = read.iter().map(|series| series.labels()["target"].clone()).collect();
    targets.sort();
    targets
}

// contract: CLI-05
#[test]
fn a_directory_no_one_holds_is_written_through_a_sidecar_the_command_starts() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    made(&data);
    let written = ingest(&data, &(rtt("poland", 23.1) + &rtt("sweden", 31.0)));
    assert!(written.status.success(), "{}", said(&written));
    assert!(said(&written).contains("started a server for"), "{}", said(&written));
    assert!(String::from_utf8_lossy(&written.stdout).starts_with("wrote 2 samples"), "{}", said(&written));
    let again = ingest(&data, &rtt("finland", 40.2));
    assert!(again.status.success(), "{}", said(&again));
    assert!(!said(&again).contains("started a server"), "the second writes through the first's: {}", said(&again));
    stop(&data);
    assert_eq!(targets(&data), ["finland", "poland", "sweden"]);
}

// contract: CLI-05
#[test]
fn commands_that_write_at_once_write_through_one_server() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    made(&data);
    let writers: Vec<_> = ["poland", "sweden", "finland"]
        .into_iter()
        .map(|target| {
            let data = data.clone();
            std::thread::spawn(move || ingest(&data, &rtt(target, 20.0)))
        })
        .collect();
    for writer in writers {
        let written = writer.join().unwrap();
        assert!(written.status.success(), "{}", said(&written));
    }
    stop(&data);
    assert_eq!(targets(&data), ["finland", "poland", "sweden"]);
}

// contract: CLI-05
#[test]
fn a_directory_a_program_holds_inside_its_process_is_refused_at_once() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    let held = Store::open(&data, Options::default()).unwrap();
    let began = Instant::now();
    let refused = ingest(&data, &rtt("poland", 23.1));
    assert_eq!(refused.status.code(), Some(1), "{}", said(&refused));
    assert!(said(&refused).contains("inside its own process"), "{}", said(&refused));
    assert!(began.elapsed() < Duration::from_secs(10), "{:?}", began.elapsed());
    held.close().unwrap();
}

// contract: CLI-05
#[test]
fn a_directory_that_holds_no_store_is_refused_and_left_as_it_was() {
    let dirs = tempfile::tempdir().unwrap();
    let refused = ingest(dirs.path(), &rtt("poland", 23.1));
    assert_eq!(refused.status.code(), Some(1), "{}", said(&refused));
    assert!(said(&refused).contains("no store is there"), "{}", said(&refused));
    assert_eq!(std::fs::read_dir(dirs.path()).unwrap().count(), 0, "nothing made of a typo");
}

/// A store whose `ping_rtt_ms` has three targets, a sample a second for a
/// minute ending a minute ago, and poland silent for fifteen seconds of it.
fn filled(dir: &Path) {
    let store = Store::open(dir, Options::default()).unwrap();
    let start = SystemTime::now() - Duration::from_secs(120);
    let series: Vec<Series> = ["poland", "sweden", "finland"]
        .into_iter()
        .map(|target| {
            let seconds = (0..60).filter(|second| target != "poland" || !(20..35).contains(second));
            seconds.fold(Series::gauge("ping_rtt_ms").label("target", target), |series, second| {
                series.sample(start + Duration::from_secs(second), 20.0 + (second % 5) as f64)
            })
        })
        .collect();
    store.metrics().unwrap().ingest(&series).unwrap();
    store.close().unwrap();
}

fn tinystore(args: &[&dyn AsRef<std::ffi::OsStr>]) -> Output {
    Command::new(BINARY).args(args.iter().map(|arg| arg.as_ref())).output().unwrap()
}

fn json_lines(output: &Output) -> Vec<serde_json::Value> {
    String::from_utf8_lossy(&output.stdout).lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

// contract: CLI-01
#[test]
fn a_metric_is_named_read_and_aggregated_from_a_shell() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    filled(&data);
    let names = tinystore(&[&"metrics", &data, &"names", &"--json"]);
    let named = json_lines(&names);
    assert_eq!((named.len(), &named[0]["name"], &named[0]["series"]), (1, &json!("ping_rtt_ms"), &json!(3)));
    let read = tinystore(&[&"metrics", &data, &"read", &"ping_rtt_ms", &"--where", &"target=poland", &"--json"]);
    let samples = json_lines(&read);
    assert_eq!(samples.len(), 45, "{}", said(&read));
    assert!(samples[0]["time"].as_str().unwrap().ends_with('Z'), "a time in JSON is UTC: {}", samples[0]);
    let person =
        tinystore(&[&"metrics", &data, &"read", &"ping_rtt_ms", &"--where", &"target=poland", &"--gaps", &"5s"]);
    assert!(
        said(&person).contains("· 45 samples") && said(&person).contains("16s without samples"),
        "{}",
        said(&person)
    );
    let most =
        tinystore(&[&"metrics", &data, &"aggregate", &"ping_rtt_ms", &"--op", &"max", &"--by", &"target", &"--json"]);
    let mut maxima: Vec<(String, f64)> = json_lines(&most)
        .iter()
        .map(|row| (row["labels"]["target"].as_str().unwrap().to_owned(), row["value"].as_f64().unwrap()))
        .collect();
    maxima.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(maxima, [("finland".to_owned(), 24.0), ("poland".to_owned(), 24.0), ("sweden".to_owned(), 24.0)]);
    let table = tinystore(&[&"metrics", &data, &"aggregate", &"ping_rtt_ms", &"--op", &"count", &"--by", &"target"]);
    assert!(said(&table).contains("finland") && said(&table).contains("45"), "{}", said(&table));
}

// contract: CLI-02
#[test]
fn a_label_no_series_has_is_refused_naming_those_the_metric_has() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    filled(&data);
    let by =
        |label: &str| tinystore(&[&"metrics", &data, &"aggregate", &"ping_rtt_ms", &"--op", &"max", &"--by", &label]);
    for (label, why) in [
        ("targt", "--by targt: no series of ping_rtt_ms has the label; it has target"),
        (
            "target,host",
            "--by target,host: no series of ping_rtt_ms has the label; it has target; give --by once a label",
        ),
    ] {
        let refused = by(label);
        assert_eq!(refused.status.code(), Some(2), "{}", said(&refused));
        assert!(said(&refused).contains(why) && refused.stdout.is_empty(), "{}", said(&refused));
    }
    assert!(by("target").status.success());
}

// contract: CLI-10
#[test]
fn a_counter_is_aggregated_by_what_it_grew_and_its_read_says_its_samples_are_totals() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    filled(&data);
    let store = Store::open(&data, Options::default()).unwrap();
    // a counter that restarts: 3, 5, then 1 after its program began again, 4 in all
    let start = SystemTime::now() - Duration::from_secs(60);
    let calls = [3.0, 5.0, 1.0].iter().enumerate().fold(Series::counter("calls_total"), |series, (at, total)| {
        series.sample(start + Duration::from_secs(at as u64 * 15), *total)
    });
    store.metrics().unwrap().ingest(&[calls]).unwrap();
    store.close().unwrap();
    let grew = tinystore(&[&"metrics", &data, &"aggregate", &"calls_total", &"--json"]);
    assert!(grew.status.success(), "{}", said(&grew));
    assert_eq!(json_lines(&grew)[0]["value"], json!(3.0), "its increase, a restart no drop: {}", said(&grew));
    let named = tinystore(&[&"metrics", &data, &"aggregate", &"calls_total"]);
    assert!(String::from_utf8_lossy(&named.stdout).contains("calls_total increase"), "{}", said(&named));
    let gauge = tinystore(&[&"metrics", &data, &"aggregate", &"ping_rtt_ms"]);
    assert!(
        !gauge.status.success() && said(&gauge).contains("--op: "),
        "a gauge has no op of its own: {}",
        said(&gauge)
    );
    let read = tinystore(&[&"metrics", &data, &"read", &"calls_total"]);
    let note = "a counter's samples are its totals since its program started";
    assert!(String::from_utf8_lossy(&read.stderr).contains(note), "{}", said(&read));
    assert!(!String::from_utf8_lossy(&read.stdout).contains(note), "stdout is the samples alone");
    let other = tinystore(&[&"metrics", &data, &"read", &"ping_rtt_ms"]);
    assert!(!said(&other).contains(note), "a gauge's samples are what they say");
}

/// What an HTTP request of `method` for `path` is answered at `address`: the
/// status line and the body.
fn asked(address: &str, method: &str, path: &str) -> (String, String) {
    use std::io::{Read as _, Write as _};
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    write!(stream, "{method} {path} HTTP/1.1\r\nHost: {address}\r\n\r\n").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap_or_else(|| panic!("{method} {path}: {answer:?}"));
    (head.lines().next().unwrap().to_owned(), body.to_owned())
}

// contract: CLI-11
#[test]
fn a_scrape_is_answered_with_what_export_writes_beside_a_store_its_program_holds() {
    use std::io::BufRead as _;
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    filled(&data);
    // a program holds the store in its own process, as an embedded one does
    let held = Store::open(&data, Options::default()).unwrap();
    let scraping = Command::new(BINARY)
        .args([&"metrics" as &dyn AsRef<std::ffi::OsStr>, &data, &"scrape", &"--listen", &"127.0.0.1:0"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // ended whatever the test meets: a scrape left running holds the test's pipes open
    let mut scraping = Ended(scraping);
    let mut said = String::new();
    std::io::BufReader::new(scraping.0.stderr.take().unwrap()).read_line(&mut said).unwrap();
    let address = said.split("http://").nth(1).and_then(|rest| rest.split('/').next()).expect(&said).to_owned();
    let exported = tinystore(&[&"metrics", &data, &"export"]);
    let (status, body) = asked(&address, "GET", "/metrics");
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert_eq!(body, String::from_utf8_lossy(&exported.stdout), "what export writes");
    assert!(body.contains("ping_rtt_ms{target=\"poland\"}"), "{body}");
    assert_eq!(asked(&address, "GET", "/metrics?x=1").0, "HTTP/1.1 200 OK", "a query changes nothing");
    assert_eq!(asked(&address, "GET", "/").0, "HTTP/1.1 404 Not Found");
    assert_eq!(asked(&address, "POST", "/metrics").0, "HTTP/1.1 405 Method Not Allowed");
    assert_eq!(asked(&address, "HEAD", "/metrics"), ("HTTP/1.1 200 OK".to_owned(), String::new()));
    drop(scraping);
    held.close().unwrap();
    let nowhere = tinystore(&[&"metrics", &data, &"scrape"]);
    assert!(!nowhere.status.success() && said_of(&nowhere).contains("--listen"), "{}", said_of(&nowhere));
}

/// A command that runs until it is stopped, stopped when the test lets go.
pub(crate) struct Ended(pub(crate) std::process::Child);

impl Drop for Ended {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

fn said_of(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

// contract: CLI-01
#[test]
fn a_read_and_an_aggregate_print_a_page_and_where_the_next_one_begins() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    filled(&data);
    let mut samples = 0;
    let mut after: Option<String> = None;
    loop {
        let mut args: Vec<&dyn AsRef<std::ffi::OsStr>> = vec![&"metrics", &data, &"read", &"ping_rtt_ms"];
        args.extend([&"--limit" as &dyn AsRef<std::ffi::OsStr>, &"50", &"--json"]);
        if let Some(next) = &after {
            args.extend([&"--after" as &dyn AsRef<std::ffi::OsStr>, next]);
        }
        let lines = json_lines(&tinystore(&args));
        let next = lines.last().and_then(|line| line["next"].as_str()).map(str::to_owned);
        samples += lines.len() - usize::from(next.is_some());
        let Some(next) = next else { break };
        after = Some(next);
    }
    assert_eq!(samples, 165, "every sample of the three series once, fifty a page");
    let person = tinystore(&[&"metrics", &data, &"read", &"ping_rtt_ms", &"--limit", &"50"]);
    assert!(said(&person).contains("--after "), "{}", said(&person));
    let buckets = tinystore(&[
        &"metrics",
        &data,
        &"aggregate",
        &"ping_rtt_ms",
        &"--op",
        &"max",
        &"--by",
        &"target",
        &"--limit",
        &"2",
        &"--json",
    ]);
    let lines = json_lines(&buckets);
    assert!(lines.len() <= 3 && lines.last().unwrap()["next"].is_string(), "{lines:?}");
}

#[test]
fn a_store_without_metrics_says_so_and_a_read_beside_makes_none() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    made(&data);
    let names = tinystore(&[&"metrics", &data, &"names"]);
    assert!(names.status.success() && said(&names).contains("holds no metrics yet"), "{}", said(&names));
    assert!(!data.join("metrics.db").exists(), "a read beside makes no file");
}

// contract: CLI-05
#[test]
fn a_series_is_deleted_by_its_exact_labels_through_a_server() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    filled(&data);
    let partial = tinystore(&[&"metrics", &data, &"delete", &"ping_rtt_ms"]);
    assert!(partial.status.success() && said(&partial).contains("holds no series ping_rtt_ms"), "{}", said(&partial));
    let deleted = tinystore(&[&"metrics", &data, &"delete", &"ping_rtt_ms", &"target=poland"]);
    assert!(said(&deleted).contains(r#"deleted ping_rtt_ms{target="poland"}"#), "{}", said(&deleted));
    stop(&data);
    assert_eq!(targets(&data), ["finland", "sweden"]);
}

/// `metrics replace` of sweden's `ping_rtt_ms` over a range, `text` on its
/// stdin.
fn replace(dir: &Path, range: [SystemTime; 2], text: &str) -> Output {
    let [from, to] = range.map(|at| jiff::Timestamp::try_from(at).unwrap().to_string());
    let mut command = Command::new(BINARY)
        .arg("metrics")
        .arg(dir)
        .args(["replace", "ping_rtt_ms", "target=sweden", "--from", &from, "--to", &to])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    command.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
    command.wait_with_output().unwrap()
}

/// Sweden's samples of `ping_rtt_ms`, once its server let the store go.
fn sweden(dir: &Path) -> Vec<(SystemTime, f64)> {
    let store = opened(dir);
    let query = store.metrics().unwrap().query().name("ping_rtt_ms").filter("target", "sweden");
    let read = query.since(Duration::from_secs(3600)).read().unwrap().series;
    store.close().unwrap();
    read[0].samples().iter().map(|sample| (sample.at, sample.value)).collect()
}

// contract: CLI-05, MET-19
#[test]
fn a_gauges_range_is_replaced_with_the_samples_on_stdin_through_a_server() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    filled(&data);
    let before = sweden(&data);
    let range = [before[10].0, before[20].0];
    let stamp = |at: SystemTime| jiff::Timestamp::try_from(at).unwrap().to_string();
    let added = before[15].0 + Duration::from_millis(500);
    let text = format!("{} 99\n# a comment\n\n{}  98.5\n", stamp(before[12].0), stamp(added));
    let replaced = replace(&data, range, &text);
    assert!(replaced.status.success(), "{}", said(&replaced));
    assert!(said(&replaced).contains(r#"replaced ping_rtt_ms{target="sweden"} from "#), "{}", said(&replaced));
    assert!(said(&replaced).contains("with 2 samples"), "{}", said(&replaced));
    let unread = replace(&data, range, "yesterday 1\n");
    assert!(!unread.status.success() && said(&unread).contains("line 1, `yesterday 1`"), "{}", said(&unread));
    stop(&data);
    let mut expected: Vec<(SystemTime, f64)> = before[..10].to_vec();
    expected.extend([(before[12].0, 99.0), (added, 98.5)]);
    expected.extend(&before[20..]);
    assert_eq!(sweden(&data), expected);
}

// contract: CLI-05
#[test]
fn a_text_past_one_message_is_written_whole() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    made(&data);
    let pad = "p".repeat(80);
    let text: String = (0..30_000).map(|n| format!("wide{{n=\"{n}\",pad=\"{pad}\"}} {n}\n")).collect();
    let written = ingest(&data, &text);
    assert!(written.status.success() && said(&written).contains("wrote 30000 samples"), "{}", said(&written));
    stop(&data);
    let names = opened(&data).metrics().unwrap().names().prefix("wide").page().unwrap().names;
    assert_eq!(names[0].series_count, 30_000);
}

/// The samples of `name` read beside whoever holds the store, once there are
/// `count` of them, or what there are after ten seconds.
fn samples_beside(dir: &Path, name: &str, count: usize) -> usize {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let store = Store::open_beside(dir).unwrap();
        let read = store.metrics().map(|metrics| metrics.query().name(name).since(Duration::from_secs(3600)).read());
        let seen =
            read.ok().and_then(Result::ok).map_or(0, |read| read.series.iter().map(|one| one.samples().len()).sum());
        if seen >= count || Instant::now() > deadline {
            return seen;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

// contract: CLI-06
#[test]
fn a_stream_is_written_as_it_comes_and_a_line_it_cannot_read_is_skipped() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    made(&data);
    let mut command = Command::new(BINARY)
        .arg("metrics")
        .arg(&data)
        .args(["ingest", "-f", "--kind", "ping_lost_total=counter"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stream = command.stdin.take().unwrap();
    stream.write_all(b"ping_rtt_ms{target=\"poland\"} 23.1\nping_rtt_ms{target=\"poland\"} time=22.9\n").unwrap();
    stream.flush().unwrap();
    assert_eq!(samples_beside(&data, "ping_rtt_ms", 1), 1, "written while the stream is still open");
    stream.write_all(b"ping_rtt_ms{target=\"poland\"} 24.0\nping_lost_total{target=\"poland\"} 1\n").unwrap();
    drop(stream);
    let followed = command.wait_with_output().unwrap();
    let text = said(&followed);
    assert_eq!(followed.status.code(), Some(1), "a line was skipped: {text}");
    assert!(text.contains("line 2, ") && text.contains("skipped 1 line"), "{text}");
    assert!(text.contains("ping_rtt_ms came with no # TYPE, so it is a gauge"), "{text}");
    assert!(String::from_utf8_lossy(&followed.stdout).contains("wrote 3 samples"), "{text}");
    stop(&data);
    let names = opened(&data).metrics().unwrap().names().page().unwrap().names;
    let kinds: Vec<(&str, &str)> = names.iter().map(|info| (info.name.as_str(), info.kind.as_str())).collect();
    assert_eq!(kinds, [("ping_lost_total", "counter"), ("ping_rtt_ms", "gauge")]);
}

/// A series' labels and its newest sample's time and value bits.
type Newest = (Vec<(String, String)>, SystemTime, u64);

/// Each series' labels and its newest sample's time and value bits, sorted.
fn newest(store: &Store, name: &str) -> Vec<Newest> {
    let latest = store.metrics().unwrap().query().name(name).latest().unwrap();
    let mut newest: Vec<_> = latest
        .into_iter()
        .map(|latest| (latest.labels.into_iter().collect(), latest.at, latest.value.to_bits()))
        .collect();
    newest.sort();
    newest
}

// contract: CLI-01
#[test]
fn an_export_is_the_prometheus_text_another_store_ingests_to_the_same_newest_samples() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    filled(&data);
    let held = Store::open(&data, Options::default()).unwrap();
    let text = tinystore(&[&"metrics", &data, &"export"]);
    assert!(text.status.success() && text.stderr.is_empty(), "{}", said(&text));
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.starts_with("# TYPE ping_rtt_ms gauge\n"), "{text}");
    let other = Store::open(dirs.path().join("other"), Options::default()).unwrap();
    other.metrics().unwrap().prometheus().ingest(&text).unwrap();
    assert_eq!(newest(&other, "ping_rtt_ms"), newest(&held, "ping_rtt_ms"));
    assert_eq!(newest(&other, "ping_rtt_ms").len(), 3);
    let file = dirs.path().join("shop.prom");
    let since = tinystore(&[&"metrics", &data, &"export", &"--since", &"10s", &"-o", &file]);
    assert!(said(&since).contains("wrote 0 series of 0 names"), "a minute silent: {}", said(&since));
    assert_eq!(std::fs::read(&file).unwrap(), b"");
    let prefixed = tinystore(&[&"metrics", &data, &"export", &"--only-prefix", &"ping_", &"-o", &file]);
    assert!(said(&prefixed).contains("wrote 3 series of 1 name to"), "{}", said(&prefixed));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text, "the file is the text whole");
    let bare = tinystore(&[&"metrics", &data, &"export", &"--no-timestamps"]);
    let bare = String::from_utf8(bare.stdout).unwrap();
    let lines: Vec<&str> = bare.lines().filter(|line| !line.starts_with('#')).collect();
    assert_eq!(lines.len(), 3, "{bare}");
    assert!(lines.iter().all(|line| line.split(' ').count() == 2), "a name and a value, no time: {bare}");
    let words = tinystore(&[&"metrics", &data, &"export", &"ping_"]);
    assert_eq!(words.status.code(), Some(2), "{}", said(&words));
    other.close().unwrap();
    held.close().unwrap();
}
