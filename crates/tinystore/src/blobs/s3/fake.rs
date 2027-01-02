//! A bucket on this machine for the tests: it answers at `127.0.0.1/app/` and
//! `localhost/app/`, and at `app.localhost/`, checks every signature against
//! the host a request names, keeps its objects in memory, and fails as it is
//! told to.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use super::sign::{Asked, Pairs, Signer, hex};
use super::{S3, Secret};
use crate::sync::lock;

const ACCESS: &str = "AKTEST";
const SECRET: &str = "a+secret/of the tests";

/// What the next request that matches meets instead of its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    /// The connection closes with no answer, the request not done.
    Cut,
    /// The request is done, and its answer lost.
    Unanswered,
    /// The request's status, not done.
    Status(u16),
    /// Status 200, and an error in its body, as S3 ends a copy that failed.
    ErrorInside,
    /// An answer whose body stops half way.
    HalfABody,
}

#[derive(Default)]
struct State {
    objects: BTreeMap<String, Vec<u8>>,
    /// Uploads in parts under way, each with its key and parts.
    uploads: BTreeMap<String, (String, BTreeMap<u32, Vec<u8>>)>,
    faults: VecDeque<(&'static str, Fault)>,
    /// `PUT prod/spaces/…`, each request in its order.
    asked: Vec<String>,
    /// The hosts requests named, without the port.
    hosts: BTreeSet<String>,
    /// How far this bucket's clock is ahead.
    skew: Duration,
}

/// A bucket that lives as long as this does.
pub(crate) struct FakeS3 {
    address: SocketAddr,
    state: Arc<Mutex<State>>,
}

impl FakeS3 {
    pub(crate) fn start() -> FakeS3 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = Arc::downgrade(&state);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Some(state) = shared.upgrade() else { return };
                let Ok(stream) = stream else { continue };
                std::thread::spawn(move || serve(&stream, &state));
            }
        });
        FakeS3 { address, state }
    }

    /// The bucket's options, its keys right.
    pub(crate) fn options(&self) -> S3 {
        S3::new(format!("http://{}", self.address), "app").prefix("prod").keys(ACCESS, SECRET)
    }

    /// The same bucket at an endpoint that is a name, which both ways to
    /// address it reach.
    pub(crate) fn named(&self) -> S3 {
        S3::new(self.endpoint(), "app").prefix("prod").keys(ACCESS, SECRET)
    }

    pub(crate) fn endpoint(&self) -> String {
        format!("http://localhost:{}", self.address.port())
    }

    /// The hosts asked since the last look.
    pub(crate) fn hosts(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.state).hosts).into_iter().collect()
    }

    /// The next request of `method` meets `fault`.
    pub(crate) fn fail(&self, method: &'static str, fault: Fault) {
        lock(&self.state).faults.push_back((method, fault));
    }

    pub(crate) fn run_ahead(&self, by: Duration) {
        lock(&self.state).skew = by;
    }

    /// The objects' keys, but the one that names the prefix's owner.
    pub(crate) fn keys(&self) -> Vec<String> {
        lock(&self.state).objects.keys().filter(|key| !key.ends_with(".tinystore-owner")).cloned().collect()
    }

    pub(crate) fn remove(&self, key: &str) {
        lock(&self.state).objects.remove(key);
    }

    pub(crate) fn uploads(&self) -> usize {
        lock(&self.state).uploads.len()
    }

    /// The methods asked since the last look, `GET PUT PUT`.
    pub(crate) fn asked(&self) -> String {
        let asked = std::mem::take(&mut lock(&self.state).asked);
        asked.iter().map(|asked| asked.split(' ').next().unwrap()).collect::<Vec<_>>().join(" ")
    }
}

impl Drop for FakeS3 {
    fn drop(&mut self) {
        // the listener wakes once more, finds the state gone, and ends
        let address = self.address;
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            let _ = TcpStream::connect(address);
        });
    }
}

/// What a browser does with a link: one request to it, its status and body.
pub(crate) fn follow(method: &str, url: &str, body: &[u8]) -> (u16, Vec<u8>, String) {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    // as a browser finds every name under localhost
    let (_, port) = host.rsplit_once(':').unwrap();
    let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
    let length = if method == "PUT" { format!("content-length: {}\r\n", body.len()) } else { String::new() };
    write!(stream, "{method} /{path} HTTP/1.1\r\nhost: {host}\r\n{length}connection: close\r\n\r\n").unwrap();
    stream.write_all(body).unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).unwrap();
    let split = answer.windows(4).position(|four| four == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&answer[..split]).into_owned();
    (head.split(' ').nth(1).unwrap().parse().unwrap(), answer[split + 4..].to_vec(), head)
}

struct Request {
    method: String,
    path: String,
    query: BTreeMap<String, String>,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

impl Request {
    /// The host the request names, without its port.
    fn host(&self) -> &str {
        self.headers["host"].rsplit_once(':').unwrap().0
    }

    fn key(&self) -> String {
        let before = if self.host() == "app.localhost" { "/" } else { "/app/" };
        decoded(self.path.strip_prefix(before).unwrap_or_default())
    }
}

struct Answer {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

fn answer(status: u16, body: impl Into<Vec<u8>>) -> Answer {
    Answer { status, headers: Vec::new(), body: body.into() }
}

fn refused(status: u16, code: &str) -> Answer {
    answer(status, format!("<?xml version=\"1.0\"?><Error><Code>{code}</Code><Message>no</Message></Error>"))
}

fn serve(stream: &TcpStream, state: &Mutex<State>) {
    let mut reader = BufReader::new(stream);
    while let Some(request) = read(&mut reader) {
        let fault = {
            let mut state = lock(state);
            state.asked.push(format!("{} {}", request.method, request.key()));
            state.hosts.insert(request.host().to_owned());
            let at = state.faults.iter().position(|(method, _)| *method == request.method);
            at.and_then(|at| state.faults.remove(at)).map(|(_, fault)| fault)
        };
        let answer = match fault {
            Some(Fault::Cut) => return,
            Some(Fault::Status(status)) => refused(status, "SlowDown"),
            Some(Fault::ErrorInside) => refused(200, "InternalError"),
            Some(Fault::Unanswered) => {
                let _ = answered(&request, state);
                return;
            }
            Some(Fault::HalfABody) | None => answered(&request, state),
        };
        let mut head = format!("HTTP/1.1 {} X\r\ndate: {}\r\n", answer.status, http_date(lock(state).skew));
        for (name, value) in &answer.headers {
            let _ = write!(head, "{name}: {value}\r\n");
        }
        if !answer.headers.iter().any(|(name, _)| *name == "content-length") && answer.status != 204 {
            let _ = write!(head, "content-length: {}\r\n", answer.body.len());
        }
        let mut out = stream;
        let half = if fault == Some(Fault::HalfABody) { answer.body.len() / 2 } else { answer.body.len() };
        let body: &[u8] = if request.method == "HEAD" { &[] } else { &answer.body[..half] };
        if out.write_all(format!("{head}\r\n").as_bytes()).and_then(|()| out.write_all(body)).is_err()
            || fault.is_some()
            || request.headers.get("connection").is_some_and(|how| how == "close")
        {
            return;
        }
    }
}

fn read(reader: &mut BufReader<&TcpStream>) -> Option<Request> {
    let mut line = String::new();
    reader.read_line(&mut line).ok().filter(|read| *read > 0)?;
    let mut first = line.split(' ');
    let (method, target) = (first.next()?.to_owned(), first.next()?.to_owned());
    let mut headers = BTreeMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok().filter(|read| *read > 0)?;
        let Some((name, value)) = line.trim_end().split_once(':') else { break };
        headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
    }
    assert!(!headers.contains_key("transfer-encoding"), "S3 takes no body of an unsaid length");
    let length = headers.get("content-length").map_or(0, |length| length.parse().unwrap());
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let pair = |pair: &str| {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        (decoded(name), decoded(value))
    };
    let query = query.split('&').filter(|pair| !pair.is_empty()).map(pair).collect();
    Some(Request { method, path: path.to_owned(), query, headers, body })
}

/// Answers a request once its signature is this bucket's.
fn answered(request: &Request, state: &Mutex<State>) -> Answer {
    let mut state = lock(state);
    if let Err(answer) = signed(request, &state) {
        return answer;
    }
    let key = request.key();
    let upload = request.query.get("uploadId").cloned();
    match (request.method.as_str(), upload) {
        ("POST", None) if request.query.contains_key("uploads") => {
            let id = format!("upload-{}", state.asked.len());
            state.uploads.insert(id.clone(), (key, BTreeMap::new()));
            answer(200, format!("<R><UploadId>{id}</UploadId></R>"))
        }
        ("PUT", Some(upload)) => {
            let part = request.query["partNumber"].parse().unwrap();
            let Some((_, parts)) = state.uploads.get_mut(&upload) else { return refused(404, "NoSuchUpload") };
            parts.insert(part, request.body.clone());
            Answer { headers: vec![("etag", etag(&request.body))], ..answer(200, "") }
        }
        ("POST", Some(upload)) => {
            let Some((key, parts)) = state.uploads.remove(&upload) else { return refused(404, "NoSuchUpload") };
            let whole: Vec<u8> = parts.into_values().flatten().collect();
            let tag = etag(&whole).replace('"', "&quot;");
            state.objects.insert(key, whole);
            answer(200, format!("<R><ETag>{tag}</ETag></R>"))
        }
        ("DELETE", Some(upload)) => match state.uploads.remove(&upload) {
            Some(_) => answer(204, ""),
            None => refused(404, "NoSuchUpload"),
        },
        ("PUT", None) => match request.headers.get("x-amz-copy-source") {
            Some(source) => {
                let source = decoded(source.strip_prefix("/app/").unwrap());
                let Some(bytes) = state.objects.get(&source).cloned() else { return refused(404, "NoSuchKey") };
                if request.headers.get("x-amz-copy-source-if-match") != Some(&etag(&bytes)) {
                    return refused(412, "PreconditionFailed");
                }
                let tag = etag(&bytes).replace('"', "&quot;");
                state.objects.insert(key, bytes);
                answer(200, format!("<R><ETag>{tag}</ETag></R>"))
            }
            None => {
                let tag = etag(&request.body);
                state.objects.insert(key, request.body.clone());
                Answer { headers: vec![("etag", tag)], ..answer(200, "") }
            }
        },
        ("GET" | "HEAD", None) => {
            let Some(bytes) = state.objects.get(&key) else { return refused(404, "NoSuchKey") };
            let from = request
                .headers
                .get("range")
                .and_then(|range| range.strip_prefix("bytes=")?.strip_suffix('-')?.parse::<usize>().ok());
            let mut headers = vec![("etag", etag(bytes))];
            for name in ["content-type", "content-disposition"] {
                if let Some(value) = request.query.get(&format!("response-{name}")) {
                    headers.push((name, value.clone()));
                }
            }
            headers.push(("content-length", (bytes.len() - from.unwrap_or(0)).to_string()));
            let status = if from.is_some() { 206 } else { 200 };
            Answer { headers, ..answer(status, &bytes[from.unwrap_or(0)..]) }
        }
        ("DELETE", None) => {
            state.objects.remove(&key);
            answer(204, "")
        }
        _ => refused(405, "MethodNotAllowed"),
    }
}

/// Signs the request again as its signer should have, in its headers or its
/// link's query, and compares; a time past a quarter of an hour is refused.
fn signed(request: &Request, state: &State) -> Result<(), Answer> {
    let secret = Secret::new(SECRET);
    let signer = Signer { access: ACCESS, secret: &secret, region: "us-east-1", host: &request.headers["host"] };
    let ours = |name: &str| ["host", "x-amz-date", "x-amz-content-sha256"].contains(&name);
    let picked = |names: &str| -> Pairs {
        let names = names.split(';').filter(|name| !ours(name));
        names.map(|name| (name.to_owned(), request.headers.get(name).cloned().unwrap_or_default())).collect()
    };
    let asked = |query, headers| Asked { method: &request.method, path: &request.path, query, headers };
    let now = SystemTime::now() + state.skew;
    let near = |at: SystemTime| now.duration_since(at).unwrap_or_default() < Duration::from_secs(900);
    if let Some(theirs) = request.query.get("X-Amz-Signature") {
        let at = time_of(&request.query["X-Amz-Date"]);
        let lasts = Duration::from_secs(request.query["X-Amz-Expires"].parse().unwrap());
        if now > at + lasts {
            return Err(refused(403, "AccessDenied"));
        }
        let query = request.query.iter().filter(|(name, _)| !name.starts_with("X-Amz-"));
        let query = query.map(|(name, value)| (name.clone(), value.clone())).collect();
        let headers = picked(&request.query["X-Amz-SignedHeaders"]);
        let again = signer.query(&asked(query, headers), lasts, at);
        let matches = again.ends_with(&format!("X-Amz-Signature={theirs}"));
        return matches.then_some(()).ok_or_else(|| refused(403, "SignatureDoesNotMatch"));
    }
    let Some(authorization) = request.headers.get("authorization") else { return Err(refused(403, "AccessDenied")) };
    let at = time_of(&request.headers["x-amz-date"]);
    if !near(at) {
        return Err(refused(403, "RequestTimeTooSkewed"));
    }
    let sha256 = &request.headers["x-amz-content-sha256"];
    if *sha256 != hex(&Sha256::digest(&request.body)) {
        return Err(refused(400, "XAmzContentSHA256Mismatch"));
    }
    let names = authorization.split("SignedHeaders=").nth(1).unwrap().split(',').next().unwrap();
    let query = request.query.iter().map(|(name, value)| (name.clone(), value.clone())).collect();
    let again = signer.headers(&asked(query, picked(names)), sha256, at);
    let matches = again.iter().any(|(name, value)| name == "authorization" && value == authorization);
    matches.then_some(()).ok_or_else(|| refused(403, "SignatureDoesNotMatch"))
}

fn etag(bytes: &[u8]) -> String {
    format!("\"{}\"", &hex(&Sha256::digest(bytes))[..32])
}

fn decoded(text: &str) -> String {
    let (bytes, mut out, mut at) = (text.as_bytes(), Vec::new(), 0);
    while at < bytes.len() {
        if bytes[at] == b'%' {
            out.push(u8::from_str_radix(&text[at + 1..at + 3], 16).unwrap());
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

/// `20261222T140500Z`, by counting its days.
fn time_of(stamp: &str) -> SystemTime {
    let number = |from: usize, to: usize| stamp[from..to].parse::<u64>().unwrap();
    let leap = |year: u64| year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let (year, month) = (number(0, 4), number(4, 6));
    let mut days: u64 = (1970..year).map(|year| if leap(year) { 366 } else { 365 }).sum();
    let lengths = [31, if leap(year) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    days += lengths[..month as usize - 1].iter().sum::<u64>() + number(6, 8) - 1;
    let seconds = ((days * 24 + number(9, 11)) * 60 + number(11, 13)) * 60 + number(13, 15);
    UNIX_EPOCH + Duration::from_secs(seconds)
}

/// The time as an answer's `date` has it; the day of the week is no one's to read.
fn http_date(skew: Duration) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let stamp = super::sign::stamp_of(SystemTime::now() + skew);
    let month = MONTHS[stamp[4..6].parse::<usize>().unwrap() - 1];
    let (day, year) = (&stamp[6..8], &stamp[..4]);
    format!("Mon, {day} {month} {year} {}:{}:{} GMT", &stamp[9..11], &stamp[11..13], &stamp[13..15])
}
