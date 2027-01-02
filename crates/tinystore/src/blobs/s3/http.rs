//! The requests a set makes to its bucket. A try that was lost, or that the
//! service was too busy for, is made again, three in all; a file past 64 MiB
//! goes in parts, so that a try lost costs a part.

use std::borrow::Cow;
use std::io::{self, Read, Seek as _, SeekFrom};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};
use ureq::http::{Request, Response};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, SendBody};

use super::sign::{Asked, EMPTY, Pairs, Signer, encoded, encoded_query, hex};
use super::{Addressing, Bucket};
use crate::{Error, ErrorKind, Result};

/// Tries of a request, the first among them.
const TRIES: u32 = 3;
/// What a try waits after the first was lost, four times as long after the next.
const PAUSE: Duration = Duration::from_millis(200);
/// How long a connection may take to be made.
const REACHED_WITHIN: Duration = Duration::from_secs(10);
/// How long each read and write of one may take.
const PATIENCE: Duration = Duration::from_secs(30);
/// A file larger goes in parts.
const IN_PARTS: u64 = 64 << 20;
/// A part's size, larger where a file would take more than 10,000.
const PART: u64 = 16 << 20;
const MOST_PARTS: u64 = 10_000;
/// The largest object a link's PUT or a copy inside the bucket makes.
pub(super) const ONE_REQUEST: u64 = 5 << 30;
/// An error's or an answer's text, at most.
const TEXT: u64 = 64 << 10;

pub(super) fn agent() -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(crate::tls::provider())
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .max_redirects(0)
        .user_agent("tinystore")
        .timeout_connect(Some(REACHED_WITHIN))
        .timeout_per_read(Some(PATIENCE))
        .timeout_per_write(Some(PATIENCE))
        .build()
        .into()
}

/// The bytes an object is written from, which each try reads again.
#[derive(Clone, Copy)]
pub(crate) enum Body<'a> {
    Bytes(&'a [u8]),
    File(&'a Path),
}

/// An object's bytes as they come.
pub(crate) type Reader = Box<dyn Read + Send + Sync>;

/// A request before it is signed.
#[derive(Default)]
struct Call<'a> {
    method: &'static str,
    key: &'a str,
    query: Pairs,
    headers: Pairs,
    /// Its body, from a byte and so many on, and their SHA-256.
    body: Option<(Body<'a>, u64, u64, String)>,
}

/// Why a try answered nothing.
enum Failed {
    /// The service's answer: its status and its error's code.
    Refused(u16, String),
    /// No whole answer came: why, with no address in it.
    Lost(String),
    /// None was asked: this thread holds a file's writer, which every write
    /// of the file would wait for until the bucket answered (BLOB-31).
    InATransaction,
}

impl Failed {
    /// Whether another try may be answered.
    fn passes(&self) -> bool {
        match self {
            Failed::Lost(_) => true,
            Failed::InATransaction => false,
            Failed::Refused(status, code) => {
                *status == 429 || *status >= 500 || code == "RequestTimeout" || code == "RequestTimeTooSkewed"
            }
        }
    }

    fn is_missing(&self) -> bool {
        matches!(self, Failed::Refused(404, code) if code != "NoSuchBucket")
    }

    /// The store's error: the service's code, never an address, since a
    /// signed one opens the object to whoever reads the log.
    fn error(self, what: &str) -> Error {
        match self {
            Failed::Lost(why) => Error::new(ErrorKind::Unavailable, format!("{what}: {why}")),
            Failed::InATransaction => crate::reasons::TX_SLOW_CALL
                .error(format!("{what} inside a transaction, whose writer would wait for the bucket")),
            Failed::Refused(status, code) => {
                let refused = status < 500 && status != 429 && code != "NoSuchBucket";
                let kind = if refused { ErrorKind::Invalid } else { ErrorKind::Unavailable };
                let code = if code.is_empty() { String::new() } else { format!(" {code}") };
                Error::new(kind, format!("{what}: the bucket answered {status}{code}"))
            }
        }
    }
}

/// What a lost try says, by its kind alone.
fn lost(error: &ureq::Error) -> Failed {
    Failed::Lost(match error {
        ureq::Error::Io(error) => format!("the connection was lost: {error}"),
        ureq::Error::Timeout(_) => "no answer in time".to_owned(),
        ureq::Error::HostNotFound => "its host was not found".to_owned(),
        ureq::Error::Rustls(error) => format!("tls: {error}"),
        ureq::Error::Tls(why) => format!("tls: {why}"),
        ureq::Error::Protocol(_) => "an answer that is not HTTP's".to_owned(),
        _ => "the request could not be made".to_owned(),
    })
}

impl Bucket {
    /// Writes an object whole: in one request, or in parts, each checked by
    /// the service against its SHA-256. `begun` keeps the id of an upload in
    /// parts before its first, so that whatever happens its parts go.
    pub(super) fn put(
        &self,
        key: &str,
        (body, size, sha256): (Body<'_>, u64, &[u8]),
        begun: impl FnOnce(&str) -> Result<()>,
    ) -> Result<()> {
        if size <= IN_PARTS {
            let call = Call { method: "PUT", key, body: Some((body, 0, size, hex(sha256))), ..Call::default() };
            return self.make(&call).map(drop).map_err(|failed| self.fail(failed.error("write an object")));
        }
        let upload = self.begin(key)?;
        begun(&upload)?;
        let written = self.parts(key, &upload, body, size).and_then(|parts| self.complete(key, &upload, &parts));
        if written.is_err() {
            // the row of the object leaving names the upload, which goes with it
            let _ = self.abort(key, &upload);
        }
        written
    }

    fn begin(&self, key: &str) -> Result<String> {
        let call =
            Call { method: "POST", key, query: vec![(String::from("uploads"), String::new())], ..Call::default() };
        let answer = self.make(&call).and_then(text_of).map_err(|failed| self.fail(failed.error("begin an upload")))?;
        let upload = tag(&answer, "UploadId").map(str::to_owned);
        upload.ok_or_else(|| self.fail(Error::new(ErrorKind::Unavailable, "begin an upload: an answer with no id")))
    }

    /// Sends a file's parts in order; each part's ETag.
    fn parts(&self, key: &str, upload: &str, body: Body<'_>, size: u64) -> Result<Vec<String>> {
        let part = PART.max(size.div_ceil(MOST_PARTS));
        let mut tags = Vec::new();
        let mut from = 0;
        while from < size {
            crate::cancel::check(|| "an upload to the bucket".to_owned())?;
            let length = part.min(size - from);
            let sha256 = hashed(body, from, length).map_err(|error| Error::io("blobs: read an upload", error))?;
            let number = (tags.len() + 1).to_string();
            let query = vec![("partNumber".to_owned(), number), ("uploadId".to_owned(), upload.to_owned())];
            let call = Call { method: "PUT", key, query, body: Some((body, from, length, sha256)), ..Call::default() };
            let answer = self.make(&call).map_err(|failed| self.fail(failed.error("write a part")))?;
            tags.push(header(&answer, "etag").unwrap_or_default());
            from += length;
        }
        Ok(tags)
    }

    fn complete(&self, key: &str, upload: &str, parts: &[String]) -> Result<()> {
        let mut list = String::from("<CompleteMultipartUpload>");
        for (n, tag) in parts.iter().enumerate() {
            let tag = tag.replace('"', "&quot;");
            list.push_str(&format!("<Part><PartNumber>{}</PartNumber><ETag>{tag}</ETag></Part>", n + 1));
        }
        list.push_str("</CompleteMultipartUpload>");
        let body = Some((Body::Bytes(list.as_bytes()), 0, list.len() as u64, hex(&Sha256::digest(&list))));
        let query = vec![("uploadId".to_owned(), upload.to_owned())];
        let call = Call { method: "POST", key, query, body, ..Call::default() };
        self.answered(&call).map(drop).map_err(|failed| self.fail(failed.error("end an upload")))
    }

    /// Ends an upload in parts that failed, whose parts keep their place in
    /// the bucket until it does.
    fn abort(&self, key: &str, upload: &str) -> Result<()> {
        self.gone(self.make(&aborting(key, upload)), "end an upload")
    }

    /// Deletes an object, and the upload in parts it is part way through; one
    /// already gone is not an error. Each request is made once: what does not
    /// go now keeps its row for the worker's next turn, so that a store that
    /// closes meanwhile waits for one answer at most.
    pub(super) fn let_go(&self, key: &str, upload: Option<&str>) -> Result<()> {
        let once = |call: &Call<'_>| crate::pool::away(|| self.once(call));
        if let Some(upload) = upload {
            self.gone(once(&aborting(key, upload)), "end an upload")?;
        }
        self.gone(once(&Call { method: "DELETE", key, ..Call::default() }), "delete an object")
    }

    /// What a delete answered, one of an object already gone too.
    fn gone(&self, answered: Result<Response<ureq::Body>, Failed>, what: &str) -> Result<()> {
        match answered {
            Ok(_) => Ok(()),
            Err(failed) if failed.is_missing() => Ok(()),
            Err(failed) => Err(self.fail(failed.error(what))),
        }
    }

    /// An object's bytes from `from` on; none when there is no such object.
    pub(crate) fn get(&self, key: &str, from: u64) -> Result<Option<Reader>> {
        let headers = if from == 0 { Vec::new() } else { vec![("range".to_owned(), format!("bytes={from}-"))] };
        match self.make(&Call { method: "GET", key, headers, ..Call::default() }) {
            Ok(answer) if from > 0 && answer.status().as_u16() != 206 => {
                Err(self.fail(Error::new(ErrorKind::Unavailable, "read an object: the service answers no range")))
            }
            Ok(answer) => Ok(Some(Box::new(answer.into_body().into_reader()))),
            Err(failed) if failed.is_missing() => Ok(None),
            Err(failed) => Err(self.fail(failed.error("read an object"))),
        }
    }

    /// An object's size and ETag; none when there is no such object.
    pub(super) fn head(&self, key: &str) -> Result<Option<(u64, String)>> {
        match self.make(&Call { method: "HEAD", key, ..Call::default() }) {
            Ok(answer) => {
                let size = header(&answer, "content-length").and_then(|size| size.parse().ok());
                let size = size.ok_or_else(|| {
                    self.fail(Error::new(ErrorKind::Unavailable, "look at an object: an answer with no size"))
                })?;
                Ok(Some((size, header(&answer, "etag").unwrap_or_default())))
            }
            Err(failed) if failed.is_missing() => Ok(None),
            Err(failed) => Err(self.fail(failed.error("look at an object"))),
        }
    }

    /// Copies the version `tag` of an object inside the bucket; the copy's
    /// ETag.
    pub(super) fn copy(&self, from: &str, tag_of: &str, to: &str) -> Result<String> {
        let source = format!("/{}/{}", self.s3.bucket, encoded(from, true));
        let headers = vec![
            ("x-amz-copy-source".to_owned(), source),
            ("x-amz-copy-source-if-match".to_owned(), tag_of.to_owned()),
        ];
        let call = Call { method: "PUT", key: to, headers, ..Call::default() };
        let answer = self.answered(&call).map_err(|failed| self.fail(failed.error("copy an object")))?;
        let copied = tag(&answer, "ETag").map(|tag| tag.replace("&quot;", "\"").replace("&#34;", "\""));
        copied.ok_or_else(|| self.fail(Error::new(ErrorKind::Unavailable, "copy an object: an answer with no ETag")))
    }

    /// A small object's text; none when there is no such object.
    pub(super) fn text(&self, key: &str) -> Result<Option<String>> {
        match self.make(&Call { method: "GET", key, ..Call::default() }).and_then(text_of) {
            Ok(text) => Ok(Some(text)),
            Err(failed) if failed.is_missing() => Ok(None),
            Err(failed) => Err(self.fail(failed.error("read an object"))),
        }
    }

    /// An address that lets whoever has it make one request until `lasts`
    /// from now: `query` and `headers` are signed with it.
    pub(super) fn link(&self, method: &str, key: &str, (query, headers): (Pairs, Pairs), lasts: Duration) -> String {
        let path = self.path(key);
        let query = self.signer().query(&Asked { method, path: &path, query, headers }, lasts, self.now());
        format!("{}{path}?{query}", self.address)
    }

    fn path(&self, key: &str) -> String {
        let key = encoded(key, true);
        match self.s3.addressing {
            Addressing::Path => format!("/{}/{key}", self.s3.bucket),
            Addressing::Virtual => format!("/{key}"),
        }
    }

    fn signer(&self) -> Signer<'_> {
        let host = self.address.split_once("://").map_or("", |(_, host)| host);
        Signer { access: &self.s3.access, secret: &self.s3.secret, region: &self.s3.region, host }
    }

    /// The system's time as the service's clock has it: never the store's
    /// clock, which a test moves and the service would refuse.
    fn now(&self) -> SystemTime {
        let skew = self.skew.load(Ordering::Relaxed);
        let by = Duration::from_millis(skew.unsigned_abs());
        if skew < 0 { SystemTime::now() - by } else { SystemTime::now() + by }
    }

    /// Makes a request whose answer's text says whether it was done, which
    /// a copy's and an upload's end do under a status that says it was.
    fn answered(&self, call: &Call<'_>) -> Result<String, Failed> {
        self.trying(|| {
            let answer = self.once(call).and_then(text_of)?;
            match tag(&answer, "Error").and_then(|error| tag(error, "Code")) {
                Some(code) => Err(Failed::Refused(500, code.to_owned())),
                None => Ok(answer),
            }
        })
    }

    fn make(&self, call: &Call<'_>) -> Result<Response<ureq::Body>, Failed> {
        self.trying(|| self.once(call))
    }

    /// Runs a try until it is answered, or refused for good, or was the last.
    fn trying<T>(&self, attempt: impl Fn() -> Result<T, Failed>) -> Result<T, Failed> {
        if crate::sqlite::in_a_transaction() {
            return Err(Failed::InATransaction);
        }
        crate::pool::away(|| {
            let mut pause = PAUSE;
            for _ in 1..TRIES {
                match attempt() {
                    Err(failed) if failed.passes() => {}
                    answer => return answer,
                }
                std::thread::sleep(pause);
                pause *= 4;
            }
            attempt()
        })
    }

    fn once(&self, call: &Call<'_>) -> Result<Response<ureq::Body>, Failed> {
        let path = self.path(call.key);
        let asked =
            Asked { method: call.method, path: &path, query: call.query.clone(), headers: call.headers.clone() };
        let sha256 = call.body.as_ref().map_or(EMPTY, |(_, _, _, sha256)| sha256);
        let signer = self.signer();
        let mut request = Request::builder().method(call.method).header("host", signer.host);
        for (name, value) in signer.headers(&asked, sha256, self.now()) {
            request = request.header(name, value);
        }
        let query = if call.query.is_empty() { String::new() } else { format!("?{}", encoded_query(&call.query)) };
        let request = request.uri(format!("{}{path}{query}", reached(&self.address)));
        let unmade = |_| Failed::Lost("the request could not be made".to_owned());
        let sent = match &call.body {
            None if matches!(call.method, "PUT" | "POST") => self.agent.run(request.body(&[][..]).map_err(unmade)?),
            None => self.agent.run(request.body(()).map_err(unmade)?),
            Some((body, from, size, _)) => {
                let read = part_of(*body, *from, *size);
                let mut read = read.map_err(|error| Failed::Lost(format!("read an upload: {error}")))?;
                let request = request.header("content-length", size.to_string());
                self.agent.run(request.body(SendBody::from_reader(&mut read)).map_err(unmade)?)
            }
        };
        let answer = sent.map_err(|error| lost(&error))?;
        if answer.status().is_success() {
            return Ok(answer);
        }
        let status = answer.status().as_u16();
        let date = header(&answer, "date");
        let code = text_of(answer).ok().and_then(|text| tag(&text, "Code").map(str::to_owned)).unwrap_or_default();
        if code == "RequestTimeTooSkewed"
            && let Some(theirs) = date.as_deref().and_then(date_of)
        {
            let ours = crate::unix_millis(SystemTime::now());
            self.skew.store(theirs - ours, Ordering::Relaxed);
        }
        Err(Failed::Refused(status, code))
    }
}

/// Where a request to `address` connects. A name under localhost is this
/// machine, as browsers have it and not every system's resolver does: a
/// service run here is reached with the bucket in its host too.
fn reached(address: &str) -> Cow<'_, str> {
    let Some(host) = address.strip_prefix("http://") else { return Cow::Borrowed(address) };
    let (name, port) = host.split_once(':').unwrap_or((host, "80"));
    if name.ends_with(".localhost") { format!("http://127.0.0.1:{port}").into() } else { address.into() }
}

/// The request that ends an upload in parts.
fn aborting<'a>(key: &'a str, upload: &str) -> Call<'a> {
    let query = vec![("uploadId".to_owned(), upload.to_owned())];
    Call { method: "DELETE", key, query, ..Call::default() }
}

/// The bytes `[from, from + size)` of a body.
fn part_of(body: Body<'_>, from: u64, size: u64) -> io::Result<Box<dyn Read + '_>> {
    Ok(match body {
        Body::Bytes(bytes) => {
            let from = usize::try_from(from).unwrap_or(usize::MAX).min(bytes.len());
            Box::new(bytes[from..].take(size))
        }
        Body::File(path) => {
            let mut file = std::fs::File::open(path)?;
            file.seek(SeekFrom::Start(from))?;
            Box::new(io::BufReader::with_capacity(256 << 10, file).take(size))
        }
    })
}

/// The SHA-256 of a part, in hex.
fn hashed(body: Body<'_>, from: u64, size: u64) -> io::Result<String> {
    let mut read = part_of(body, from, size)?;
    let (mut hash, mut buffer) = (Sha256::new(), vec![0; 64 << 10]);
    loop {
        match read.read(&mut buffer)? {
            0 => return Ok(hex(&hash.finalize())),
            n => hash.update(&buffer[..n]),
        }
    }
}

fn header(answer: &Response<ureq::Body>, name: &str) -> Option<String> {
    answer.headers().get(name).and_then(|value| value.to_str().ok()).map(str::to_owned)
}

/// An answer's text, whole: a small one, by what S3 says of itself.
fn text_of(answer: Response<ureq::Body>) -> Result<String, Failed> {
    let mut text = Vec::new();
    let read = answer.into_body().into_reader().take(TEXT).read_to_end(&mut text);
    read.map_err(|error| Failed::Lost(format!("the connection was lost: {error}")))?;
    Ok(String::from_utf8_lossy(&text).into_owned())
}

/// What an element of S3's XML holds, which nests none of its own name.
fn tag<'t>(text: &'t str, name: &str) -> Option<&'t str> {
    let open = text.find(&format!("<{name}>")).map(|at| at + name.len() + 2);
    let from = open.or_else(|| {
        let at = text.find(&format!("<{name} "))?;
        text[at..].find('>').map(|end| at + end + 1)
    })?;
    let to = text[from..].find(&format!("</{name}>"))?;
    Some(&text[from..from + to])
}

/// An HTTP date, `Tue, 22 Dec 2026 14:05:00 GMT`, in unix milliseconds.
fn date_of(text: &str) -> Option<i64> {
    const MONTHS: &str = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let mut parts = text.split_once(", ")?.1.split(' ');
    let day: i64 = parts.next()?.parse().ok()?;
    let month = i64::try_from(MONTHS.find(parts.next()?)? / 3 + 1).ok()?;
    let year: i64 = parts.next()?.parse().ok()?;
    let mut clock = parts.next()?.split(':').map(str::parse::<i64>);
    let (hour, minute, second) = (clock.next()?.ok()?, clock.next()?.ok()?, clock.next()?.ok()?);
    // years begun in March, so that a leap day ends one
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 1 - 719_468;
    Some((((days * 24 + hour) * 60 + minute) * 60 + second) * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_http_date_is_its_moment() {
        assert_eq!(date_of("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(date_of("Tue, 29 Feb 2000 00:00:00 GMT"), Some(951_782_400_000));
        assert_eq!(date_of("Tue, 22 Dec 2026 14:05:00 GMT"), Some(1_797_948_300_000));
        assert_eq!(date_of("yesterday"), None);
    }

    #[test]
    fn a_name_under_localhost_is_this_machine() {
        assert_eq!(reached("http://app.localhost:9000"), "http://127.0.0.1:9000");
        assert_eq!(reached("http://app.localhost"), "http://127.0.0.1:80");
        for elsewhere in ["http://localhost:9000", "https://app.localhost:9000", "http://app.minio.internal:9000"] {
            assert_eq!(reached(elsewhere), elsewhere);
        }
    }

    #[test]
    fn an_element_is_found_with_attributes_or_without() {
        let answer = r#"<?xml version="1.0"?><CopyObjectResult xmlns="http://s3"><ETag>&quot;a1&quot;</ETag></CopyObjectResult>"#;
        assert_eq!(tag(answer, "ETag"), Some("&quot;a1&quot;"));
        assert_eq!(tag(answer, "CopyObjectResult").map(|inner| inner.starts_with("<ETag>")), Some(true));
        assert_eq!(tag(answer, "Error"), None);
    }
}
