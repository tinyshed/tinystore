//! `tinystore events`: a store's streams of events from a shell. `append`
//! writes one event given in words, or another program's output on stdin, a
//! line an event, through the server that holds the directory or a sidecar
//! it starts; `list` reads a page of a stream beside whoever holds it,
//! `export` every event of its range, `count` how many there are, by a field
//! and by the hour, and `sessions` the visits they make.
//!
//! ```text
//! tinystore events ./data append audit role.changed user:=42 role=admin
//! my-worker 2>&1 | tinystore events ./data append worker
//! tinystore events ./data list audit --since 1h --where user:=42
//! tinystore events ./data export audit --since 7d > audit.jsonl
//! tinystore events ./data count activity --by event --every 1h --since 1d
//! tinystore events ./data sessions activity --by userId --gap 30m --since 7d
//! ```

use std::io::{IsTerminal as _, Read};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

use serde_json::{Map, Value, json};
use tinystore::client::Event;
use tinystore::mcp::logs::json;
use tinystore::records::{Aggregate, AllEvents, List, Number, Row, Session, Sessions};
use tinystore::{ErrorKind, Page, Store};

use crate::asked::{self, Asked, Done, Refused, Verb, wrong};
use crate::logs::{Printer, level_named};
use crate::window::{self, Window};
use crate::{exported, help, reach};

const VERBS: [Verb; 5] = [
    Verb { word: "append", command: &help::EVENTS_APPEND, run: append },
    Verb { word: "list", command: &help::EVENTS_LIST, run: list },
    Verb { word: "export", command: &help::EVENTS_EXPORT, run: export },
    Verb { word: "count", command: &help::EVENTS_COUNT, run: count },
    Verb { word: "sessions", command: &help::EVENTS_SESSIONS, run: sessions },
];

/// The events a page of `list` holds unless `--limit` says.
const PAGE: usize = 100;
/// The events a page of the engine holds at most, which `export` reads by.
const MOST_PAGE: usize = 10_000;
/// The range `list` reads when none is given.
const LAST_HOUR: Duration = Duration::from_secs(3600);

pub(crate) fn run(args: &[String]) -> ExitCode {
    asked::run_verb("events", &VERBS, args)
}

fn append(asked: Asked) -> Done {
    let (dir, rest) = asked.placed("events", "append", false)?;
    let Some((stream, given)) = rest.split_first() else {
        return Err(wrong("append takes a stream: append audit role.changed user:=42"));
    };
    match given.split_first() {
        Some((name, fields)) => append_one(&asked, &dir, stream, name, fields),
        None => append_output(&asked, &dir, stream),
    }
}

/// Writes one event given in words; one whose id the stream holds writes
/// nothing, so that a command sent again is harmless.
fn append_one(asked: &Asked, dir: &Path, stream: &str, name: &str, fields: &[String]) -> Done {
    let level = asked.value("--level").map(level_of).transpose()?;
    let event = Event {
        name: name.to_owned(),
        fields: fields_of(fields)?.map(|fields| Value::Object(fields).to_string()),
        level,
        at: asked.value("--at").map(window::time).transpose().map_err(wrong)?,
        id: asked.value("--id").map(str::to_owned),
    };
    let id = event.id.clone();
    let into = stream.to_owned();
    let held = reach::write_by_id(dir, "events append", id.as_deref(), move |client| {
        client.append(&into, std::slice::from_ref(&event))
    })?;
    let id = id.unwrap_or_default();
    if held == 0 {
        outln!("appended {name} to {stream}")
    } else {
        outln!("{stream} holds the id {id}: nothing written")
    }
}

/// Writes stdin to the stream as `Events::lines` takes another program's
/// output, until stdin ends.
fn append_output(asked: &Asked, dir: &Path, stream: &str) -> Done {
    if let Some(flag) = ["--id", "--at", "--level"].into_iter().find(|flag| asked.has(flag)) {
        return Err(wrong(format!("{flag} names one event given in words; a line of stdin says its own")));
    }
    if std::io::stdin().is_terminal() {
        return Err(wrong(
            "append takes an event's name, or another program's output on stdin\n  my-worker 2>&1 | tinystore \
             events ./data append worker",
        ));
    }
    let into = stream.to_owned();
    let (dropped, lines) = reach::stream(dir, "events append", move |client| {
        let mut input = Lines { stdin: std::io::stdin().lock(), newlines: 0, open: false };
        let dropped = client.append_lines(&into, &mut input, |error| tinystore::Error::io("stdin", error))?;
        Ok((dropped, input.newlines + u64::from(input.open)))
    })?;
    let dropped = if dropped == 0 { String::new() } else { format!(", {dropped} of them dropped") };
    outln!("appended {} to {stream}{dropped}", counted(lines, "line"))
}

/// Stdin, its lines counted as they pass: those that ended, and whether the
/// last did not.
struct Lines<R> {
    stdin: R,
    newlines: u64,
    open: bool,
}

impl<R: Read> Read for Lines<R> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        let read = self.stdin.read(into)?;
        if let Some(last) = into[..read].last() {
            self.newlines += into[..read].iter().filter(|byte| **byte == b'\n').count() as u64;
            self.open = *last != b'\n';
        }
        Ok(read)
    }
}

fn list(asked: Asked) -> Done {
    let (dir, rest) = asked.placed("events", "list", true)?;
    let [stream] = &rest[..] else {
        return Err(wrong("list takes a stream: list audit"));
    };
    let Listed { page, all, window, most, store: _store } = match listed(&dir, stream, &asked)? {
        Ok(listed) => listed,
        Err(none) => return outln!("{none}"),
    };
    let json = asked.has("--json");
    let printer = Printer::new(json);
    for event in &page.items {
        printer.print(event)?;
    }
    match page.next {
        Some(next) if json => outln!("{}", next_line(&next))?,
        Some(next) => asked::say("events list", format!("a page of {most} events at most; --after {next} reads on")),
        None if page.items.is_empty() && (asked.has("--where") || asked.has("--level")) => {
            outln!("no events of {stream} match in {}", window.shown())?;
        }
        None if page.items.is_empty() => {
            outln!("no events of {stream} in {}", window.shown())?;
            say_newest(&asked, &all, stream, "list")?;
        }
        None => {}
    }
    Ok(())
}

/// A page of a stream's events, and what it was read by.
struct Listed {
    page: Page<tinystore::records::Event>,
    all: AllEvents,
    window: Window,
    most: usize,
    /// Held while `all` reads: a handle never keeps its store open.
    store: Store,
}

/// The page of `stream` that `list`'s flags ask for, or what says the store
/// holds no such stream.
fn listed(dir: &Path, stream: &str, asked: &Asked) -> Result<Result<Listed, String>, Refused> {
    let window = Window::asked(asked, LAST_HOUR)?;
    let most = asked.count("--limit", PAGE)?;
    if most > MOST_PAGE {
        return Err(wrong(format!(
            "--limit {most}: a page holds {MOST_PAGE} events at most; events export writes every event of a range"
        )));
    }
    let (store, all) = match beside(dir, stream)? {
        Ok(held) => held,
        Err(none) => return Ok(Err(none)),
    };
    let mut read = all.list().streams([stream]).from(window.from).limit(most);
    if let Some(to) = window.to {
        read = read.to(to);
    }
    read = narrowed(asked, read)?;
    if let Some(after) = asked.value("--after") {
        read = read.after(after);
    }
    Ok(Ok(Listed { page: read.page()?, all, window, most, store }))
}

/// What `list --json` prints for the same flags, the page's `next` last: what
/// the console's `GET /events` answers. None for a stream the store has not.
pub(crate) fn lines(dir: &Path, stream: &str, asked: &Asked) -> Result<Result<String, String>, Refused> {
    let page = match listed(dir, stream, asked)? {
        Ok(listed) => listed.page,
        Err(none) => return Ok(Err(none)),
    };
    let events = page.items.iter().map(json);
    Ok(Ok(events.chain(page.next.map(|next| next_line(&next))).map(|line| line + "\n").collect()))
}

/// The line after a page's events that says where the next page starts.
fn next_line(next: &str) -> String {
    json!({ "next": next }).to_string()
}

/// Every event of a stream's range, oldest first, as `list --json` prints
/// each, read a page at a time until the range ends; how many it wrote is
/// said on stderr, since stdout is the events.
fn export(asked: Asked) -> Done {
    let (dir, rest) = asked.placed("events", "export", true)?;
    let [stream] = &rest[..] else {
        return Err(wrong("export takes a stream: export audit"));
    };
    let ranged = ["--since", "--from", "--to"].iter().any(|flag| asked.has(flag));
    let window = ranged.then(|| Window::asked(&asked, LAST_HOUR)).transpose()?;
    let (_store, all) = match beside(&dir, stream)? {
        Ok(held) => held,
        Err(none) => {
            asked::say("events export", none);
            return Ok(());
        }
    };
    let mut read = all.list().streams([stream.as_str()]).limit(MOST_PAGE);
    if let Some(window) = window {
        // --to alone ends the range and leaves it every event before
        if asked.has("--since") || asked.has("--from") {
            read = read.from(window.from);
        }
        if let Some(to) = window.to {
            read = read.to(to);
        }
    }
    let read = narrowed(&asked, read)?;
    let mut count = 0_u64;
    exported::to(asked.value("-o"), |out| {
        for event in read.all() {
            writeln!(out, "{}", json(&event?)).map_err(exported::unwritable)?;
            count += 1;
        }
        Ok(())
    })?;
    asked::say("events export", format!("wrote {} of {stream}", counted(count, "event")));
    Ok(())
}

/// How many events a stream's range holds: a row a value of each `--by`
/// field and a span of `--every`, with a field's numbers summed by `--stats`.
fn count(asked: Asked) -> Done {
    let (dir, rest) = asked.placed("events", "count", true)?;
    let [stream] = &rest[..] else {
        return Err(wrong("count takes a stream: count activity --by event"));
    };
    let window = Window::asked(&asked, LAST_HOUR)?;
    let (by, stats) = (asked.values("--by"), asked.values("--stats"));
    let every = asked.value("--every").map(asked::span).transpose().map_err(wrong)?;
    let mut counted = Aggregate::new().by(by.iter().map(String::as_str)).stats(stats.iter().map(String::as_str));
    if let Some(every) = every {
        counted = counted.every(every);
    }
    let (_store, all) = match beside(&dir, stream)? {
        Ok(held) => held,
        Err(none) => return outln!("{none}"),
    };
    let rows = ranged(&asked, &all, stream, window)?.aggregate(&counted)?;
    if asked.has("--json") {
        return rows.iter().try_for_each(|row| outln!("{}", row_json(row, every.is_some())));
    }
    let grouped = if by.is_empty() { String::new() } else { format!(" by {}", by.join(", ")) };
    let spans = every.map_or_else(String::new, |every| format!(" every {}", window::span_text(every)));
    outln!("{stream} count{grouped}{spans}   {}", window.shown())?;
    if rows.is_empty() {
        outln!("  no events")?;
        say_newest(&asked, &all, stream, "count")?;
        return Ok(());
    }
    for field in by.iter().filter(|field| rows.iter().all(|row| row.by.get(*field).is_none_or(Value::is_null))) {
        let once = if field.contains(',') { ": give --by once a field" } else { "" };
        asked::say("events count", format!("--by {field}: no event here has the field{once}"));
    }
    let dated = !window.one_day();
    let lines: Vec<Vec<String>> =
        rows.iter().map(|row| row_cells(row, every.is_some(), dated, (&by, &stats))).collect();
    table(&lines)
}

/// The visits a stream's events make: for each value of the `--by` fields,
/// the events no further apart than `--gap`.
fn sessions(asked: Asked) -> Done {
    let (dir, rest) = asked.placed("events", "sessions", true)?;
    let [stream] = &rest[..] else {
        return Err(wrong("sessions takes a stream: sessions activity --by userId --gap 30m"));
    };
    let by = asked.values("--by");
    if by.is_empty() {
        return Err(wrong("--by: the field whose values each have their sessions, as --by userId"));
    }
    let gap = asked.value("--gap").ok_or_else(|| wrong("--gap: how long a pause ends a session, as --gap 30m"))?;
    let mut cut = Sessions::by(by.iter().map(String::as_str)).gap(asked::span(gap).map_err(wrong)?);
    if let Some(max) = asked.value("--max") {
        cut = cut.max(asked::span(max).map_err(wrong)?);
    }
    if asked.has("--first") {
        cut = cut.first_sessions(asked.count("--first", 1)?);
    }
    let events = asked.count("--events", 0)?;
    cut = cut.max_events(events);
    let window = Window::asked(&asked, LAST_HOUR)?;
    let (_store, all) = match beside(&dir, stream)? {
        Ok(held) => held,
        Err(none) => return outln!("{none}"),
    };
    let found = ranged(&asked, &all, stream, window)?.sessions(&cut)?;
    if asked.has("--json") {
        return found.iter().try_for_each(|session| outln!("{}", session_json(session)));
    }
    outln!("{stream} sessions by {}, a pause of {gap} ends one   {}", by.join(", "), window.shown())?;
    if found.is_empty() {
        return outln!("  no events");
    }
    let dated = !window.one_day();
    let lines: Vec<Vec<String>> = found.iter().map(|session| session_cells(session, &by, dated)).collect();
    if events == 0 {
        return table(&lines);
    }
    // a session's line, then its first events under it, as logs prints them
    let printer = Printer::new(false);
    for (session, line) in found.iter().zip(lines) {
        outln!("{}", line.join("  "))?;
        session.events.iter().try_for_each(|event| printer.print(event))?;
    }
    Ok(())
}

/// Says on stderr where a stream's newest event is, when the last hour, a
/// range nobody asked for, holds none: "no events" reads as an empty stream.
fn say_newest(asked: &Asked, all: &AllEvents, stream: &str, verb: &str) -> Done {
    let chosen = ["--since", "--from", "--to", "--where", "--level"].iter().any(|flag| asked.has(flag));
    let held = all.streams()?.into_iter().find(|held| held.name == stream);
    let (false, Some(held)) = (chosen, held) else { return Ok(()) };
    let newest = window::clock(held.newest, true);
    let ago = SystemTime::now().duration_since(held.newest).unwrap_or_default();
    let since = window::whole_days(ago);
    asked::say(&format!("events {verb}"), format!("the newest event of {stream} is of {newest}; try --since {since}"));
    Ok(())
}

/// A stream's events of the window, narrowed as `--where` and `--level` ask.
fn ranged(asked: &Asked, all: &AllEvents, stream: &str, window: Window) -> Result<List, Refused> {
    let mut read = all.list().streams([stream]).from(window.from);
    if let Some(to) = window.to {
        read = read.to(to);
    }
    narrowed(asked, read)
}

/// A row of a count as a table's cells: its span, its values of `by`, its
/// count and each field's sum, least, most and mean.
fn row_cells(row: &Row, timed: bool, dated: bool, (by, stats): (&[String], &[String])) -> Vec<String> {
    let mut cells = Vec::new();
    if timed {
        cells.push(window::clock(row.at, dated));
    }
    cells.extend(by.iter().map(|key| row.by.get(key).map_or_else(String::new, shown_value)));
    cells.push(row.count.to_string());
    for key in stats {
        let field = row.stats.get(key).map(|field| {
            let (sum, min, max) = (number(field.sum), number(field.min), number(field.max));
            format!("{key} sum {sum} min {min} max {max} avg {}", rounded(field.avg))
        });
        cells.push(field.unwrap_or_else(|| format!("{key} no numbers")));
    }
    cells
}

fn row_json(row: &Row, timed: bool) -> Value {
    let mut line = json!({ "count": row.count });
    if timed {
        line["time"] = json!(window::utc(row.at));
    }
    if !row.by.is_empty() {
        line["by"] = json!(row.by);
    }
    for (key, field) in &row.stats {
        line["stats"][key] = json!({
            "samples": field.samples, "sum": number_json(field.sum), "min": number_json(field.min),
            "max": number_json(field.max), "avg": field.avg,
        });
    }
    line
}

/// A session as a table's cells: its values of `by`, when it began and
/// ended, and its events; one that may go on outside the range says so.
fn session_cells(session: &Session, by: &[String], dated: bool) -> Vec<String> {
    let mut cells: Vec<String> =
        by.iter().map(|key| session.by.get(key).map_or_else(String::new, shown_value)).collect();
    cells.push(format!("{} to {}", window::clock(session.from, dated), window::clock(session.to, dated)));
    cells.push(counted(session.count, "event"));
    if session.partial {
        cells.push("may go on outside the range".to_owned());
    }
    cells
}

fn session_json(session: &Session) -> Value {
    // each event as list --json prints it, an object inside the session's
    let events = session.events.iter().map(|event| serde_json::from_str(&json(event)).unwrap_or(Value::Null));
    json!({
        "by": session.by, "from": window::utc(session.from), "to": window::utc(session.to),
        "count": session.count, "partial": session.partial, "events": events.collect::<Vec<Value>>(),
    })
}

/// A field's value as a table shows it: text bare, anything else as JSON.
fn shown_value(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

fn number(number: Number) -> String {
    match number {
        Number::Integer(whole) => whole.to_string(),
        Number::Float(float) => float.to_string(),
    }
}

/// A mean as a table shows it, three decimals at most: `--json` keeps it whole.
fn rounded(mean: f64) -> String {
    let shown = format!("{mean:.3}");
    shown.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A number as JSON keeps it: an integer past what JSON's numbers hold as
/// its digits, in text.
fn number_json(number: Number) -> Value {
    match number {
        Number::Integer(whole) => i64::try_from(whole).map_or_else(|_| json!(whole.to_string()), |whole| json!(whole)),
        Number::Float(float) => json!(float),
    }
}

/// Rows of cells in columns, each as wide as its widest cell, a row's last
/// cell left as it is.
fn table(rows: &[Vec<String>]) -> Done {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let width = |column: usize| rows.iter().filter_map(|row| row.get(column)).map(|cell| cell.chars().count()).max();
    let widths: Vec<usize> = (0..columns).map(|column| width(column).unwrap_or(0)).collect();
    for row in rows {
        let cells = row.iter().enumerate().map(|(column, cell)| {
            if column + 1 == row.len() { cell.clone() } else { format!("{cell:<width$}", width = widths[column]) }
        });
        outln!("  {}", cells.collect::<Vec<_>>().join("  "))?;
    }
    Ok(())
}

/// The store beside whoever holds it and its events, when it holds
/// `stream`; otherwise what says it holds none.
fn beside(dir: &Path, stream: &str) -> Result<Result<(Store, AllEvents), String>, Refused> {
    asked::existing(dir)?;
    let store = Store::open_beside(dir).map_err(Refused::from)?;
    // opening the stream itself would make it, which a read beside cannot
    let all = match store.all_events() {
        Ok(all) => all,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(Err(format!("{} holds no events yet", dir.display())));
        }
        Err(error) => return Err(error.into()),
    };
    if !all.streams()?.iter().any(|held| held.name == stream) {
        return Ok(Err(format!("{} holds no stream {stream}", dir.display())));
    }
    Ok(Ok((store, all)))
}

/// A read narrowed to the events `--level` and `--where` ask for.
fn narrowed(asked: &Asked, mut read: List) -> Result<List, Refused> {
    if let Some(level) = asked.value("--level") {
        read = read.min_level(level_named(level).ok_or_else(|| wrong(level_words(level)))?);
    }
    for given in asked.values("--where") {
        let (key, value) = field_of(&given)?;
        read = read.filter(&key, &value);
    }
    Ok(read)
}

/// An event's fields as words give them: `role=admin` a text, `user:=42` any
/// JSON value.
fn fields_of(given: &[String]) -> Result<Option<Map<String, Value>>, Refused> {
    if given.is_empty() {
        return Ok(None);
    }
    let fields = given.iter().map(|word| field_of(word)).collect::<Result<_, _>>()?;
    Ok(Some(fields))
}

fn field_of(word: &str) -> Result<(String, Value), Refused> {
    if let Some((key, json)) = word.split_once(":=").filter(|(key, _)| !key.is_empty()) {
        let value = serde_json::from_str(json).map_err(|error| wrong(format!("{word}: {json} is no JSON: {error}")))?;
        return Ok((key.to_owned(), value));
    }
    match word.split_once('=').filter(|(key, _)| !key.is_empty()) {
        Some((key, text)) => Ok((key.to_owned(), Value::String(text.to_owned()))),
        None => Err(wrong(format!("{word}: a field and its value, as role=admin for text or user:=42 for JSON"))),
    }
}

fn level_of(name: &str) -> Result<i64, Refused> {
    level_named(name).map(|level| i64::from(level.number())).ok_or_else(|| wrong(level_words(name)))
}

fn level_words(name: &str) -> String {
    format!("--level {name}: trace, debug, info, warn or error")
}

fn counted(count: u64, what: &str) -> String {
    if count == 1 { format!("1 {what}") } else { format!("{count} {what}s") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_is_text_unless_it_says_json() {
        assert_eq!(field_of("role=admin").unwrap(), ("role".to_owned(), json!("admin")));
        assert_eq!(field_of("zip=02134").unwrap(), ("zip".to_owned(), json!("02134")), "nothing guessed");
        assert_eq!(field_of("user:=42").unwrap(), ("user".to_owned(), json!(42)));
        assert_eq!(field_of("tags:=[\"a\",\"b\"]").unwrap().1, json!(["a", "b"]));
        assert_eq!(field_of("note=a=b").unwrap().1, json!("a=b"));
        assert!(field_of("user:=forty").is_err() && field_of("admin").is_err() && field_of("=x").is_err());
    }

    #[test]
    fn stdins_lines_are_counted_as_they_pass_the_last_one_open_too() {
        let mut input = Lines { stdin: &b"one\ntwo\nthree"[..], newlines: 0, open: false };
        std::io::copy(&mut input, &mut std::io::sink()).unwrap();
        assert_eq!(input.newlines + u64::from(input.open), 3);
    }
}
