//! `tinystore metrics`: a store's series from a shell. `names`, `read`,
//! `aggregate`, `export` and `scrape` read beside whoever holds the directory; `ingest`,
//! `replace` and `delete` write through the server that holds it, or a sidecar
//! they start.
//!
//! ```text
//! tinystore metrics ./data names
//! tinystore metrics ./data read ping_rtt_ms --where target=poland --since 1h
//! tinystore metrics ./data aggregate ping_rtt_ms --since 1h --every 10m --op max --by target
//! tinystore metrics ./data export --only-prefix shop_ -o shop.prom
//! tinystore metrics ./data scrape --listen 127.0.0.1:9464
//! curl -s localhost:9100/metrics | tinystore metrics ./data ingest --label instance=web-1
//! ping … | awk '…' | tinystore metrics ./data ingest -f --kind ping_lost_total=counter
//! tinystore metrics ./data delete ping_rtt_ms target=poland
//! printf '2026-11-02T00:00Z 900\n' | tinystore metrics ./data replace revenue shop=msk --from 2026-11-02T00:00Z
//! ```

use std::collections::BTreeSet;
use std::io::{IsTerminal as _, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, SystemTime};

use serde_json::json;
use tinystore::metrics::{Aggregate, Condition, Kind, Labels, Metrics, Not, Op, Prefix, Query, Series, Value};
use tinystore::{ErrorKind, Store};

use crate::asked::{self, Asked, Done, Refused, Verb, failed, wrong};
use crate::reach;
use crate::window::{self, Window};
use crate::{exported, following, help};

const VERBS: [Verb; 8] = [
    Verb { word: "names", command: &help::METRICS_NAMES, run: names },
    Verb { word: "read", command: &help::METRICS_READ, run: read },
    Verb { word: "aggregate", command: &help::METRICS_AGGREGATE, run: aggregate },
    Verb { word: "export", command: &help::METRICS_EXPORT, run: export },
    Verb { word: "scrape", command: &help::METRICS_SCRAPE, run: scrape },
    Verb { word: "ingest", command: &help::METRICS_INGEST, run: ingest },
    Verb { word: "replace", command: &help::METRICS_REPLACE, run: replace },
    Verb { word: "delete", command: &help::METRICS_DELETE, run: delete },
];

/// The samples `read` prints unless `--limit` says.
const SHOWN: usize = 1000;
/// The names a page of `names` holds.
const PAGE: usize = 1000;
/// The range a read takes when none is given.
const LAST_HOUR: Duration = Duration::from_secs(3600);
/// The width past which `aggregate` gives a line a bucket rather than a table.
const TABLE_WIDTH: usize = 120;
const OPS: &str = "count, sum, avg, min, max, increase, rate, delta, first, last, or p and a rank, as p95";
/// How long `ingest` reads stdin before it says a stream needs `-f`.
const STILL_READING: Duration = Duration::from_secs(5);
/// The longest text one ingest takes.
const ONE_TEXT: usize = 32 << 20;

pub(crate) fn run(args: &[String]) -> ExitCode {
    asked::run_verb("metrics", &VERBS, args)
}

/// The store beside whoever holds it, and its metrics; none while it keeps
/// none.
fn beside(dir: &Path) -> Result<(Store, Option<Metrics>), Refused> {
    asked::existing(dir)?;
    let store = Store::open_beside(dir).map_err(failed)?;
    let metrics = match store.metrics() {
        Ok(metrics) => Some(metrics),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(failed(error)),
    };
    Ok((store, metrics))
}

fn names(asked: Asked) -> Done {
    let (dir, rest) = asked.placed("metrics", "names", true)?;
    let prefix = match &rest[..] {
        [] => String::new(),
        [prefix] => prefix.clone(),
        _ => return Err(wrong("names takes a prefix at most: names http_")),
    };
    let (_store, Some(metrics)) = beside(&dir)? else {
        return outln!("{} holds no metrics yet", dir.display());
    };
    let mut list = metrics.names().prefix(prefix).limit(PAGE);
    if let Some(after) = asked.value("--after") {
        list = list.after(after);
    }
    let page = list.page()?;
    if asked.has("--json") {
        for info in &page.names {
            let row = json!({
                "name": info.name, "kind": info.kind.as_str(), "series": info.series_count, "unit": info.unit,
                "help": info.help, "keep": window::span_text(info.keep),
                "retained_from": window::utc(info.retained_from), "newest": window::utc(info.newest),
            });
            outln!("{row}")?;
        }
        return page.next.map_or(Ok(()), |next| outln!("{}", json!({ "next": next })));
    }
    let width = page.names.iter().map(|info| info.name.len()).max().unwrap_or(0);
    for info in &page.names {
        let (series, keep) = (counted(info.series_count, "series"), window::span_text(info.keep));
        outln!(
            "{:width$}  {:9}  {series:>12}  keep {keep:5}  newest {}",
            info.name,
            info.kind,
            window::ago(info.newest)
        )?;
    }
    match page.next {
        Some(next) => read_on("metrics names", &format!("{PAGE} names"), Some(&next))?,
        None if page.names.is_empty() => outln!("{} holds no metric whose name starts with that", dir.display())?,
        None => {}
    }
    Ok(())
}

fn read(asked: Asked) -> Done {
    let (dir, rest) = asked.placed("metrics", "read", true)?;
    let [name] = &rest[..] else {
        return Err(wrong("read takes a metric's name: read ping_rtt_ms"));
    };
    let window = Window::asked(&asked, LAST_HOUR)?;
    let most = asked.count("--limit", SHOWN)?;
    let gaps = asked.value("--gaps").map(asked::span).transpose().map_err(wrong)?;
    let (_store, Some(metrics)) = beside(&dir)? else {
        return outln!("{} holds no metrics yet", dir.display());
    };
    let page = paged(query_of(&metrics, name, &asked, window)?, &asked, most).read()?;
    if asked.has("--json") {
        return json_samples(&page.series, page.next.as_deref());
    }
    shown_samples(&page.series, window, gaps)?;
    if page.series.iter().any(|series| series.kind() == Kind::Counter) {
        let grew = format!("aggregate {name} --op increase");
        asked::say("metrics read", format!("a counter's samples are its totals since its program started; {grew}"));
    }
    read_on("metrics read", &format!("{most} samples"), page.next.as_deref())
}

/// The newest sample of every series as Prometheus' text, on stdout or in
/// the file `-o` names; with `-o`, what it wrote is said on stderr, since
/// stdout is then free of the text, and what it left out always is.
fn export(asked: Asked) -> Done {
    let (dir, rest) = asked.placed("metrics", "export", true)?;
    if let Some(word) = rest.first() {
        return Err(wrong(format!(
            "{word}: export takes no words; --only-prefix {word} for the names that start with it"
        )));
    }
    let since = asked.value("--since").map(asked::span).transpose().map_err(wrong)?;
    let (_store, Some(metrics)) = beside(&dir)? else {
        asked::say("metrics export", format!("{} holds no metrics yet", dir.display()));
        return Ok(());
    };
    let mut exposition = metrics.exposition().only_prefix(asked.value("--only-prefix").unwrap_or_default());
    if let Some(since) = since {
        exposition = exposition.since(since);
    }
    exposition = exposition.timestamps(!asked.has("--no-timestamps"));
    let mut written = None;
    exported::to(asked.value("-o"), |out| {
        written = Some(exposition.write(&mut &mut *out)?);
        Ok(())
    })?;
    let Some(written) = written else { return Ok(()) };
    if let Some(path) = asked.value("-o") {
        let names = counted(written.names, "name");
        asked::say("metrics export", format!("wrote {} of {names} to {path}", counted(written.series, "series")));
    }
    if written.skipped > 0 {
        let why = "a name or labels spelt with _ as another's are";
        asked::say("metrics export", format!("left out {}: {why}", counted(written.skipped, "series")));
    }
    Ok(())
}

/// What a scrape's request may send before its blank line, and how long the
/// command waits for it and for its answer to be taken.
const REQUEST_BYTES: usize = 8 << 10;
const REQUEST_PATIENCE: Duration = Duration::from_secs(5);
const ANSWER_PATIENCE: Duration = Duration::from_secs(30);

/// Answers Prometheus' scrape until the command is stopped: `GET /metrics`
/// on the address `--listen` names is what `export` writes at that moment,
/// read beside whoever holds the directory, a request after another.
fn scrape(asked: Asked) -> Done {
    let (dir, rest) = asked.placed("metrics", "scrape", true)?;
    if let Some(word) = rest.first() {
        return Err(wrong(format!("{word}: scrape takes no words; --listen 127.0.0.1:9464 names where it answers")));
    }
    let address =
        asked.value("--listen").ok_or_else(|| wrong("--listen: where it answers, as --listen 127.0.0.1:9464"))?;
    let since = asked.value("--since").map(asked::span).transpose().map_err(wrong)?;
    let only = asked.value("--only-prefix").unwrap_or_default().to_owned();
    asked::existing(&dir)?;
    let listener = TcpListener::bind(address).map_err(|error| failed(format!("--listen {address}: {error}")))?;
    let bound = listener.local_addr().map_err(|error| failed(format!("--listen {address}: {error}")))?;
    asked::say("metrics scrape", format!("answering Prometheus on http://{bound}/metrics · Ctrl+C stops"));
    for stream in listener.incoming() {
        // a scraper that went away, or sent no request, is the next one's turn
        let Ok(mut stream) = stream else { continue };
        let text = |out: &mut Vec<u8>| exposed(&dir, &only, since, out);
        if let Err(error) = answered(&mut stream, text) {
            tracing::debug!(target: "tinystore", %error, "a scrape went unanswered");
        }
    }
    Ok(())
}

/// The store's exposition onto `out`, as `export` writes it; a store that
/// holds no metrics yet writes none.
fn exposed(dir: &Path, only: &str, since: Option<Duration>, out: &mut Vec<u8>) -> tinystore::Result<()> {
    let store = Store::open_beside(dir)?;
    let metrics = match store.metrics() {
        Ok(metrics) => metrics,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let mut exposition = metrics.exposition().only_prefix(only);
    if let Some(since) = since {
        exposition = exposition.since(since);
    }
    exposition.write(out).map(drop)
}

/// Reads one request and answers it: the text for `GET /metrics`, and a
/// refusal that says why for anything else.
fn answered(stream: &mut TcpStream, text: impl FnOnce(&mut Vec<u8>) -> tinystore::Result<()>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(REQUEST_PATIENCE))?;
    stream.set_write_timeout(Some(ANSWER_PATIENCE))?;
    let (status, body) = match asked_for(stream)? {
        Some((method, path)) if path == "/metrics" && (method == "GET" || method == "HEAD") => {
            let mut body = Vec::new();
            match text(&mut body) {
                Ok(()) if method == "GET" => ("200 OK", body),
                Ok(()) => ("200 OK", Vec::new()),
                Err(error) => ("503 Service Unavailable", format!("{error}\n").into_bytes()),
            }
        }
        Some((_, path)) if path == "/metrics" => ("405 Method Not Allowed", b"a scrape is a GET\n".to_vec()),
        Some(_) => ("404 Not Found", b"the metrics are at /metrics\n".to_vec()),
        None => ("400 Bad Request", b"no request an HTTP client sends\n".to_vec()),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; version=0.0.4; charset=utf-8\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(&body)?;
    stream.flush()
}

/// The method and the path of a request, its query left out; none for what
/// is no HTTP request, or one whose head passes [`REQUEST_BYTES`].
fn asked_for(stream: &mut TcpStream) -> std::io::Result<Option<(String, String)>> {
    let mut head = Vec::new();
    let mut piece = [0_u8; 1024];
    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
        let read = stream.read(&mut piece)?;
        head.extend_from_slice(&piece[..read]);
        if read == 0 || head.len() > REQUEST_BYTES {
            return Ok(None);
        }
    }
    let line = String::from_utf8_lossy(head.split(|byte| *byte == b'\r').next().unwrap_or_default()).into_owned();
    let mut words = line.split(' ');
    let (Some(method), Some(target), Some(version)) = (words.next(), words.next(), words.next()) else {
        return Ok(None);
    };
    if !version.starts_with("HTTP/1.") {
        return Ok(None);
    }
    let path = target.split('?').next().unwrap_or_default();
    Ok(Some((method.to_owned(), path.to_owned())))
}

/// The kind of the metric `name`, none when the store holds no such name.
fn kind_named(metrics: &Metrics, name: &str) -> Result<Option<Kind>, Refused> {
    let page = metrics.names().prefix(name).limit(1).page()?;
    Ok(page.names.into_iter().find(|info| info.name == name).map(|info| info.kind))
}

/// A query read a page of `most` at a time, from `--after` on when given.
fn paged(query: Query, asked: &Asked, most: usize) -> Query {
    let query = query.limit(most);
    match asked.value("--after") {
        Some(after) => query.after(after),
        None => query,
    }
}

/// Says how to read the page after this one, when there is one: `most` is
/// what a page holds at most, the same words on the first page and the tenth.
fn read_on(command: &str, most: &str, next: Option<&str>) -> Done {
    if let Some(next) = next {
        asked::say(command, format!("a page of {most} at most; --after {next} reads on"));
    }
    Ok(())
}

/// Each series under a line that names it and the range, a sample a line;
/// `gaps` marks a silence longer than it.
fn shown_samples(series: &[Series], window: Window, gaps: Option<Duration>) -> Done {
    if series.is_empty() {
        return outln!("no series in {}", window.shown());
    }
    let dated = !window.one_day();
    for one in series {
        outln!("{one}   {} · {}", window.shown(), counted(one.samples().len() as u64, "sample"))?;
        let mut last: Option<SystemTime> = None;
        for sample in one.samples() {
            let silence = last.and_then(|last| sample.at.duration_since(last).ok());
            if let Some(silence) = silence.filter(|silence| gaps.is_some_and(|gap| *silence > gap)) {
                outln!("             · {} without samples", window::span_text(silence))?;
            }
            outln!("  {}   {}", window::clock(sample.at, dated), number(sample.value))?;
            last = Some(sample.at);
        }
    }
    Ok(())
}

/// A sample a line, and a last line with the page after it when there is
/// one, which `--after` takes.
fn json_samples(series: &[Series], next: Option<&str>) -> Done {
    for one in series {
        for sample in one.samples() {
            let row = json!({
                "time": window::utc(sample.at), "name": one.name(), "labels": one.labels(),
                "value": json_number(sample.value),
            });
            outln!("{row}")?;
        }
    }
    json_next(next)
}

/// The JSON's last line when more is there: `{"next": …}`, which `--after` takes.
fn json_next(next: Option<&str>) -> Done {
    match next {
        Some(next) => outln!("{}", json!({ "next": next })),
        None => Ok(()),
    }
}

fn aggregate(asked: Asked) -> Done {
    let (dir, rest) = asked.placed("metrics", "aggregate", true)?;
    let [name] = &rest[..] else {
        return Err(wrong("aggregate takes a metric's name: aggregate ping_rtt_ms --op max"));
    };
    let window = Window::asked(&asked, LAST_HOUR)?;
    let (_store, Some(metrics)) = beside(&dir)? else {
        return outln!("{} holds no metrics yet", dir.display());
    };
    let word = match asked.value("--op") {
        Some(word) => word,
        // what a counter grew by is what its numbers are asked for: its samples are totals since a start
        None if kind_named(&metrics, name)? == Some(Kind::Counter) => "increase",
        None => return Err(wrong(format!("--op: {OPS}"))),
    };
    let op = op_of(word)?;
    let mut query = query_of(&metrics, name, &asked, window)?;
    let every = asked.value("--every").map(asked::span).transpose().map_err(wrong)?;
    if let Some(every) = every {
        query = query.every(every);
    }
    let by = asked.values("--by");
    if !by.is_empty() {
        query = query.by(&by.iter().map(String::as_str).collect::<Vec<_>>());
    }
    let most = asked.count("--limit", SHOWN)?;
    let page = paged(query, &asked, most).aggregate(op)?;
    let groups = page.groups;
    if !groups.is_empty() {
        refuse_unknown_labels(&metrics, name, &by)?;
    }
    if asked.has("--json") {
        json_buckets(&groups)?;
        return json_next(page.next.as_deref());
    }
    let every = every.map_or_else(String::new, |every| format!(" every {}", window::span_text(every)));
    outln!("{name} {word}{every}   {}", window.shown())?;
    shown_buckets(&groups, window)?;
    read_on("metrics aggregate", &format!("{most} buckets"), page.next.as_deref())
}

/// Refuses a `--by` label no series of the name has, which would answer one
/// total as though the name were split by it: a typo, or two labels joined
/// by a comma, as `--where` takes values.
fn refuse_unknown_labels(metrics: &Metrics, name: &str, by: &[String]) -> Done {
    if by.is_empty() {
        return Ok(());
    }
    // a timer is a name of several: every one of its series counts under this
    let mut has = metrics.label_names(name).limit(PAGE).page()?.labels;
    if has.is_empty() {
        has = metrics.label_names(format!("{name}_count")).limit(PAGE).page()?.labels;
    }
    let Some(unknown) = by.iter().find(|label| !has.contains(label)) else { return Ok(()) };
    let which = if has.is_empty() { "it has none".to_owned() } else { format!("it has {}", has.join(", ")) };
    let once = if unknown.contains(',') { "; give --by once a label" } else { "" };
    Err(wrong(format!("--by {unknown}: no series of {name} has the label; {which}{once}")))
}

/// The buckets as a table, a row a bucket and a column a group, or a line a
/// bucket when the columns do not fit.
fn shown_buckets(groups: &[Aggregate], window: Window) -> Done {
    let times: BTreeSet<SystemTime> =
        groups.iter().flat_map(|group| group.buckets.iter().map(|bucket| bucket.at)).collect();
    if times.is_empty() {
        return outln!("  no samples");
    }
    let dated = !window.one_day();
    let columns: Vec<String> = groups.iter().map(|group| group_name(&group.labels)).collect();
    let cell = |group: &Aggregate, at: SystemTime| {
        group.buckets.iter().find(|bucket| bucket.at == at).map_or_else(String::new, |bucket| value_text(bucket.value))
    };
    let rows: Vec<(String, Vec<String>)> = times
        .iter()
        .map(|at| (window::clock(*at, dated), groups.iter().map(|group| cell(group, *at)).collect()))
        .collect();
    let widths: Vec<usize> = (0..columns.len())
        .map(|at| rows.iter().map(|(_, cells)| cells[at].len()).chain([columns[at].len()]).max().unwrap_or(0))
        .collect();
    let first = rows.iter().map(|(time, _)| time.len()).max().unwrap_or(0);
    if first + widths.iter().map(|width| width + 3).sum::<usize>() > TABLE_WIDTH {
        return lines_of(&rows, &columns);
    }
    let header: String = columns.iter().zip(&widths).map(|(column, width)| format!("   {column:>width$}")).collect();
    outln!("  {:first$}{header}", "")?;
    for (time, cells) in &rows {
        let shown: String = cells.iter().zip(&widths).map(|(cell, width)| format!("   {cell:>width$}")).collect();
        outln!("  {time:first$}{shown}")?;
    }
    Ok(())
}

/// A bucket a line: its time, its group and its value.
fn lines_of(rows: &[(String, Vec<String>)], columns: &[String]) -> Done {
    for (time, cells) in rows {
        for (column, cell) in columns.iter().zip(cells).filter(|(_, cell)| !cell.is_empty()) {
            outln!("  {time}  {column}  {cell}")?;
        }
    }
    Ok(())
}

fn json_buckets(groups: &[Aggregate]) -> Done {
    for group in groups {
        for bucket in &group.buckets {
            let mut row = json!({
                "time": window::utc(bucket.at), "name": group.name, "labels": group.labels, "samples": bucket.samples,
            });
            match bucket.value {
                Value::Exact(value) => row["value"] = json_number(value),
                Value::Between { lower, upper, .. } => {
                    row["lower"] = json_number(lower);
                    row["upper"] = json_number(upper);
                }
                _ => {}
            }
            outln!("{row}")?;
        }
    }
    Ok(())
}

/// Writes the text on stdin, read to its end, every series of it or none;
/// with `-f`, a stream that does not end, a batch at a time.
fn ingest(asked: Asked) -> Done {
    let (dir, rest) = asked.placed("metrics", "ingest", false)?;
    if let Some(word) = rest.first() {
        return Err(wrong(format!("{word}: ingest reads Prometheus text on stdin and takes no words")));
    }
    let labels = labels(&asked.values("--label"))?;
    let keep = asked.value("--keep").map(asked::span).transpose().map_err(wrong)?;
    let kinds = asked.values("--kind").iter().map(|given| kind_of(given)).collect::<Result<Vec<_>, _>>()?;
    reach::store_at(&dir)?;
    if std::io::stdin().is_terminal() {
        return Err(wrong(
            "it reads Prometheus text on stdin, and stdin is a terminal\n  curl -s localhost:9100/metrics | \
             tinystore metrics ./data ingest",
        ));
    }
    if asked.has("-f") {
        return following::run(&dir, labels, keep, &kinds);
    }
    if !kinds.is_empty() {
        return Err(wrong("--kind names a type for a stream, -f; a whole text gives its own with # TYPE"));
    }
    let text = whole_stdin()?;
    let samples = samples_in(&text);
    // the time of a sample the text gives none, the same if it is sent again
    let at = SystemTime::now();
    reach::write(&dir, "metrics ingest", move |client| client.ingest_prometheus(&text, &labels, at, keep))?;
    outln!("wrote {} to {}", counted(samples as u64, "sample"), dir.display())
}

/// Stdin read to its end, saying after a while that a stream that does not
/// end needs `-f`, and refusing a text past what one ingest takes before a
/// server is reached.
fn whole_stdin() -> Result<Vec<u8>, Refused> {
    let (reading, read) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        if read.recv_timeout(STILL_READING) == Err(RecvTimeoutError::Timeout) {
            asked::say("metrics ingest", "still reading stdin: a stream that does not end needs -f");
        }
    });
    let mut text = Vec::new();
    let read = std::io::stdin().take(ONE_TEXT as u64 + 1).read_to_end(&mut text);
    drop(reading);
    read.map_err(|error| failed(format!("stdin: {error}")))?;
    if text.len() > ONE_TEXT {
        return Err(failed("a text past the 32 MiB one ingest takes; a stream goes in a batch at a time with -f"));
    }
    Ok(text)
}

/// `--kind`'s name and type: `ping_lost_total=counter`.
fn kind_of(given: &str) -> Result<(String, String), Refused> {
    match given.split_once('=') {
        Some((name, word)) if !name.is_empty() && !word.is_empty() => Ok((name.to_owned(), word.to_owned())),
        _ => Err(wrong(format!("--kind {given}: a name and its type, as ping_lost_total=counter"))),
    }
}

/// Deletes one series, named by its exact labels.
fn delete(asked: Asked) -> Done {
    let (dir, rest) = asked.placed("metrics", "delete", false)?;
    let Some((name, pairs)) = rest.split_first() else {
        return Err(wrong("delete takes a name and its series' labels: delete ping_rtt_ms target=poland"));
    };
    let labels = labels(pairs)?;
    let shown = labels.iter().fold(Series::gauge(name), |series, (label, value)| series.label(label, value));
    let (name, asked_labels) = (name.clone(), labels.clone());
    let found = reach::write(&dir, "metrics delete", move |client| client.delete_series(&name, &asked_labels))?;
    if found { outln!("deleted {shown}") } else { outln!("{} holds no series {shown}", dir.display()) }
}

/// Replaces a gauge's samples of `--from` up to `--to` with those on stdin,
/// a time and a value a line, read to its end.
fn replace(asked: Asked) -> Done {
    let (dir, rest) = asked.placed("metrics", "replace", false)?;
    let Some((name, pairs)) = rest.split_first() else {
        return Err(wrong("replace takes a gauge's name and its labels: replace revenue shop=msk --from 2026-11-01"));
    };
    let from = asked.value("--from").ok_or_else(|| wrong("replace takes where its range starts: --from 2026-11-01"))?;
    let from = window::time(from).map_err(wrong)?;
    let to = asked.value("--to").map(window::time).transpose().map_err(wrong)?.unwrap_or_else(SystemTime::now);
    let labels = labels(pairs)?;
    reach::store_at(&dir)?;
    if std::io::stdin().is_terminal() {
        return Err(wrong(
            "it reads a sample a line on stdin, its time and its value, and stdin is a terminal\n  printf \
             '2026-11-02T00:00Z 900\\n' | tinystore metrics ./data replace revenue shop=msk --from 2026-11-02T00:00Z",
        ));
    }
    let mut text = String::new();
    let read = std::io::stdin().take(ONE_TEXT as u64 + 1).read_to_string(&mut text);
    read.map_err(|error| failed(format!("stdin: {error}")))?;
    let mut series = labels.iter().fold(Series::gauge(name), |series, (label, value)| series.label(label, value));
    let shown = series.to_string();
    series.extend(samples_of(&text)?);
    let samples = series.samples().len() as u64;
    reach::write(&dir, "metrics replace", move |client| client.replace(&series, from..to))?;
    let (from, to) = (window::utc(from), window::utc(to));
    outln!("replaced {shown} from {from} to {to} with {}", counted(samples, "sample"))
}

/// The samples of a text, a line each that is neither empty nor a comment:
/// a time as `--from` takes one, then its value, `2026-11-02T00:00Z 900`.
fn samples_of(text: &str) -> Result<Vec<(SystemTime, f64)>, Refused> {
    let lines = text.lines().enumerate().filter(|(_, line)| !line.trim().is_empty() && !line.starts_with('#'));
    lines
        .map(|(index, line)| {
            let unread = |why: String| wrong(format!("line {}, `{}`: {why}", index + 1, line.trim()));
            let (at, value) = line
                .trim()
                .rsplit_once(char::is_whitespace)
                .ok_or_else(|| unread("a time and a value, as 2026-11-02T00:00Z 900".to_owned()))?;
            let value = value.parse::<f64>().map_err(|_| unread(format!("the value {value}: a number")))?;
            Ok((window::time(at.trim()).map_err(unread)?, value))
        })
        .collect()
}

fn query_of(metrics: &Metrics, name: &str, asked: &Asked, window: Window) -> Result<Query, Refused> {
    let query = metrics.query().name(name);
    let mut query = match window.since {
        Some(span) => query.since(span),
        None => query.from(window.from),
    };
    if let Some(to) = window.to {
        query = query.to(to);
    }
    for given in asked.values("--where") {
        let (label, condition) = condition_of(&given)?;
        query = query.filter(label, condition);
    }
    Ok(query)
}

/// `--where`'s condition: `target=poland`, `status=500,502`, `env!=dev`,
/// `host=api-*`.
fn condition_of(given: &str) -> Result<(String, Condition), Refused> {
    let listed = |values: &str| values.split(',').map(str::to_owned).collect::<Vec<_>>();
    if let Some((label, values)) = given.split_once("!=") {
        return Ok((label.to_owned(), Not(listed(values)).into()));
    }
    let Some((label, values)) = given.split_once('=').filter(|(label, _)| !label.is_empty()) else {
        return Err(wrong(format!("--where {given}: as target=poland, status=500,502, env!=dev or host=api-*")));
    };
    match values.strip_suffix('*') {
        Some(prefix) => Ok((label.to_owned(), Prefix(prefix.to_owned()).into())),
        None => Ok((label.to_owned(), listed(values).into())),
    }
}

fn op_of(word: &str) -> Result<Op, Refused> {
    let op = match word {
        "count" => Op::Count,
        "sum" => Op::Sum,
        "avg" => Op::Avg,
        "min" => Op::Min,
        "max" => Op::Max,
        "increase" => Op::Increase,
        "rate" => Op::Rate,
        "delta" => Op::Delta,
        "first" => Op::First,
        "last" => Op::Last,
        _ => match word.strip_prefix('p').and_then(|rank| rank.parse::<f64>().ok()) {
            Some(rank) => Op::Percentile(rank),
            None => return Err(wrong(format!("--op {word}: {OPS}"))),
        },
    };
    Ok(op)
}

/// A group as its column names it: the one label's value, or every label.
fn group_name(labels: &Labels) -> String {
    match labels.len() {
        0 => "value".to_owned(),
        1 => labels.values().next().cloned().unwrap_or_default(),
        _ => labels.iter().map(|(label, value)| format!("{label}={value}")).collect::<Vec<_>>().join(" "),
    }
}

fn value_text(value: Value) -> String {
    match value {
        Value::Exact(value) => number(value),
        Value::Between { lower, upper, .. } => format!("{}–{}", number(lower), number(upper)),
        _ => String::new(),
    }
}

/// A number as Prometheus prints one, `-0` and a NaN as they are.
fn number(value: f64) -> String {
    match value {
        value if value.is_nan() => "NaN".to_owned(),
        f64::INFINITY => "+Inf".to_owned(),
        f64::NEG_INFINITY => "-Inf".to_owned(),
        value => value.to_string(),
    }
}

/// A number as JSON carries one; JSON has none for a NaN or an infinity, so
/// they go as their text.
fn json_number(value: f64) -> serde_json::Value {
    if value.is_finite() { json!(value) } else { json!(number(value)) }
}

fn counted(count: u64, what: &str) -> String {
    match (count, what) {
        (1, _) | (_, "series") => format!("{count} {what}"),
        _ => format!("{count} {what}s"),
    }
}

/// `--label`'s pairs, and a series' labels: `instance=web-1`.
fn labels(given: &[String]) -> Result<Labels, Refused> {
    given
        .iter()
        .map(|pair| match pair.split_once('=') {
            Some((name, value)) if !name.is_empty() => Ok((name.to_owned(), value.to_owned())),
            _ => Err(wrong(format!("{pair}: a label's name and its value, as instance=web-1"))),
        })
        .collect()
}

/// A Prometheus text's samples: a line each that is neither empty nor a
/// comment.
fn samples_in(text: &[u8]) -> usize {
    text.split(|byte| *byte == b'\n')
        .map(<[u8]>::trim_ascii)
        .filter(|line| !line.is_empty() && !line.starts_with(b"#"))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_texts_samples_are_its_lines_that_are_no_comment() {
        let text = b"# HELP rtt round trip\n# TYPE rtt gauge\nrtt{target=\"poland\"} 23.1\n\n  rtt 1 1793014320000\r\n";
        assert_eq!(samples_in(text), 2);
    }

    #[test]
    fn a_label_is_a_name_and_its_value() {
        let given = labels(&["instance=web-1".to_owned(), "empty=".to_owned()]).unwrap();
        assert_eq!(given["instance"], "web-1");
        assert_eq!(given["empty"], "");
        assert!(labels(&["=web-1".to_owned()]).is_err());
        assert!(labels(&["web-1".to_owned()]).is_err());
    }

    #[test]
    fn a_condition_reads_as_a_shell_writes_it() {
        assert!(matches!(condition_of("target=poland").unwrap().1, Condition::OneOf(values) if values == ["poland"]));
        assert!(matches!(condition_of("status=500,502").unwrap().1, Condition::OneOf(values) if values.len() == 2));
        assert!(matches!(condition_of("env!=dev").unwrap().1, Condition::NoneOf(values) if values == ["dev"]));
        assert!(matches!(condition_of("host=api-*").unwrap().1, Condition::Prefix(prefix) if prefix == "api-"));
        assert!(condition_of("poland").is_err() && condition_of("=poland").is_err());
    }

    #[test]
    fn a_number_reads_as_prometheus_prints_it() {
        assert_eq!(number(23.1), "23.1");
        assert_eq!(number(-0.0), "-0");
        assert_eq!(number(f64::INFINITY), "+Inf");
        assert_eq!(number(f64::NAN), "NaN");
        assert_eq!(json_number(f64::NAN), json!("NaN"));
    }

    #[test]
    fn an_op_is_a_word_or_a_rank() {
        assert!(matches!(op_of("max"), Ok(Op::Max)));
        assert!(matches!(op_of("p95"), Ok(Op::Percentile(rank)) if rank == 95.0));
        assert!(op_of("median").is_err());
    }
}
