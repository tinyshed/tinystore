//! What the command line and the MCP tools print of a list, a page at a time:
//! the bytes a script reads, whatever a page's fields are called in Rust.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use tinystore::metrics::Series;
use tinystore::{Options, Store};

const BINARY: &str = env!("CARGO_BIN_EXE_tinystore");

/// What `tinystore <engine> <dir> <args> --json` prints, its times taken out.
fn printed(dir: &Path, engine: &str, args: &str) -> String {
    let output = Command::new(BINARY).arg(engine).arg(dir).args(args.split(' ')).arg("--json").output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    without_times(&String::from_utf8(output.stdout).unwrap())
}

/// What the MCP tool `name` answers, its times taken out.
fn answered(dir: &Path, name: &str, arguments: &Value) -> String {
    let mut mcp = Command::new(BINARY)
        .arg("mcp")
        .arg(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": name, "arguments": arguments } });
    writeln!(mcp.stdin.take().unwrap(), "{call}").unwrap();
    let answer: Value = serde_json::from_slice(&mcp.wait_with_output().unwrap().stdout).unwrap();
    without_times(answer["result"]["content"][0]["text"].as_str().unwrap())
}

/// `text` with each time in it empty: every run has its own.
fn without_times(text: &str) -> String {
    ["at", "modified", "time", "newest", "retained_from"].iter().fold(text.to_owned(), |text, field| {
        let begins = format!("\"{field}\":\"");
        let mut parts = text.split(&begins);
        let first = parts.next().unwrap_or_default().to_owned();
        parts.fold(first, |kept, part| kept + &begins + &part[part.find('"').unwrap()..])
    })
}

/// A store whose every list holds two: keys k1 and k2, jobs m1 and m2, files,
/// events and metrics' names.
fn two_of_each(dir: &Path) {
    let store = Store::open(dir, Options::default()).unwrap();
    let pins = store.bucket::<u32>("pins").open().unwrap();
    let mails = store.queue::<u32>("mails").open().unwrap();
    let docs = store.files("docs").open().unwrap();
    let audit = store.events("audit").open().unwrap();
    for n in 1..=2_u32 {
        pins.set(format!("k{n}"), &n).unwrap();
        mails.id(format!("m{n}")).delay(Duration::from_secs(3600)).add(&n).unwrap();
        docs.key(&format!("{n}.txt")).content_type("text/plain").put("text").unwrap();
        audit.append("opened", &json!({ "n": n })).unwrap();
        let cpu = Series::gauge(format!("cpu_{n}")).label("host", "a").sample(SystemTime::now(), f64::from(n));
        store.metrics().unwrap().ingest(&[cpu]).unwrap();
    }
    store.close().unwrap();
}

const KEYS: [&str; 2] = [r#"{"expires":null,"key":"k1","value":1}"#, r#"{"expires":null,"key":"k2","value":2}"#];
const JOBS: [&str; 2] = [
    r#"{"at":"","attempt":0,"error":null,"group":null,"id":"m1","result":null,"state":"scheduled","value":1,"waitsFor":null}"#,
    r#"{"at":"","attempt":0,"error":null,"group":null,"id":"m2","result":null,"state":"scheduled","value":2,"waitsFor":null}"#,
];

#[test]
fn a_lists_json_is_a_line_an_item_then_where_the_next_page_starts() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    two_of_each(&data);

    assert_eq!(printed(&data, "kv", "list pins"), format!("{}\n{}\n", KEYS[0], KEYS[1]));
    assert_eq!(printed(&data, "jobs", "list mails"), format!("{}\n{}\n", JOBS[0], JOBS[1]));
    assert_eq!(printed(&data, "jobs", "list mails --limit 1"), format!("{}\n{{\"next\":\"id:m1\"}}\n", JOBS[0]));
    let file = r#"{"etag":"\"982d9e3eb996f559e633f4d194def3761d909f5a3b647d1a851fead67c32c9d1\"","expires":null,"modified":"","path":"1.txt","size":4,"type":"text/plain"}"#;
    assert_eq!(printed(&data, "files", "list docs --limit 1"), format!("{file}\n{{\"next\":\"1.txt\"}}\n"));
    let events = printed(&data, "events", "list audit");
    let event = |n: u32| format!("{{\"time\":\"\",\"stream\":\"audit\",\"event\":\"opened\",\"n\":{n}}}\n");
    assert_eq!(events, event(1) + &event(2));
    let cut = printed(&data, "events", "list audit --limit 1");
    assert!(cut.starts_with(&(event(1) + "{\"next\":\"")) && cut.ends_with("\"}\n"), "{cut}");
    let second =
        r#"{"help":"","keep":"30d","kind":"gauge","name":"cpu_2","newest":"","retained_from":"","series":1,"unit":""}"#;
    assert_eq!(printed(&data, "metrics", "names --after cpu_1"), format!("{second}\n"));
    let sample = r#"{"labels":{"host":"a"},"name":"cpu_1","time":"","value":1.0}"#;
    assert_eq!(printed(&data, "metrics", "read cpu_1 --since 1h"), format!("{sample}\n"));
    let bucket = r#"{"labels":{},"name":"cpu_1","samples":1,"time":"","value":1.0}"#;
    let hours = printed(&data, "metrics", "aggregate cpu_1 --since 1h --every 1h --op max");
    assert_eq!(hours, format!("{bucket}\n"));
}

// contract: MCP-10
#[test]
fn a_tools_list_is_bare_and_a_cut_one_names_its_items_and_next() {
    let dirs = tempfile::tempdir().unwrap();
    let data = dirs.path().join("data");
    two_of_each(&data);

    let [first, second] = KEYS;
    assert_eq!(answered(&data, "kv_list", &json!({ "bucket": "pins" })), format!("[{first},{second}]"));
    let cut = answered(&data, "kv_list", &json!({ "bucket": "pins", "limit": 1 }));
    assert_eq!(cut, format!("{{\"entries\":[{first}],\"next\":\"k1\"}}"));
    let [first, second] = JOBS;
    assert_eq!(answered(&data, "jobs_list", &json!({ "queue": "mails" })), format!("[{first},{second}]"));
    let cut = answered(&data, "jobs_list", &json!({ "queue": "mails", "limit": 1 }));
    assert_eq!(cut, format!("{{\"jobs\":[{first}],\"next\":\"id:m1\"}}"));
}
