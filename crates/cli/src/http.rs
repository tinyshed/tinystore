//! The HTTP `metrics scrape` and `console` answer by hand: a request's head
//! and no body, one request a connection, each on a thread of its own, since
//! both answer a few readers a second at most and no crate is worth that.
//!
//! A client that sends or reads slowly holds its own thread alone, and is let
//! go: the patience is for its whole head, and for its whole answer, never
//! for each piece of them.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// What a request may send before its blank line.
const REQUEST_BYTES: usize = 8 << 10;
const REQUEST_PATIENCE: Duration = Duration::from_secs(5);
const ANSWER_PATIENCE: Duration = Duration::from_secs(30);
/// The connections answered at once; one past them is told to ask again.
const AT_ONCE: usize = 16;

/// A request's head, as its client sent it.
#[derive(Debug, Default)]
pub(crate) struct Request {
    method: String,
    pub(crate) path: String,
    /// The query's names and values, decoded, in their order.
    pub(crate) query: Vec<(String, String)>,
    headers: Vec<(String, String)>,
}

impl Request {
    /// Whether it only reads, a GET or a HEAD.
    pub(crate) fn reads(&self) -> bool {
        self.method == "GET" || self.method == "HEAD"
    }

    /// A header's value; none when the request lacks it, or gives it twice,
    /// where two readers of it could each believe another.
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        let mut given = self.headers.iter().filter(|(known, _)| known.eq_ignore_ascii_case(name));
        match (given.next(), given.next()) {
            (Some((_, value)), None) => Some(value),
            _ => None,
        }
    }

    /// Reads a request's head: none for what is no HTTP/1 request.
    fn parse(head: &[u8]) -> Option<Request> {
        let head = std::str::from_utf8(head).ok()?;
        let mut lines = head.split("\r\n");
        let mut words = lines.next()?.split(' ');
        let (method, target, version) = (words.next()?, words.next()?, words.next()?);
        if !version.starts_with("HTTP/1.") || words.next().is_some() {
            return None;
        }
        let headers = lines
            .map(|line| line.split_once(':').map(|(name, value)| (name.to_owned(), value.trim().to_owned())))
            .collect::<Option<_>>()?;
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let query = query.split('&').filter(|pair| !pair.is_empty()).map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            Some((decoded(name)?, decoded(value)?))
        });
        Some(Request {
            method: method.to_owned(),
            path: path.to_owned(),
            query: query.collect::<Option<_>>()?,
            headers,
        })
    }
}

/// A name or a value of a query as its client meant it: `user%3A%3D42` is
/// `user:=42`, and a `+` is a space.
fn decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'+' => b' ',
            b'%' => {
                let digit = |byte: Option<u8>| char::from(byte?).to_digit(16);
                (digit(rest.next())? * 16 + digit(rest.next())?) as u8
            }
            byte => byte,
        });
    }
    String::from_utf8(bytes).ok()
}

/// What a request is answered.
#[derive(Debug)]
pub(crate) struct Answer {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

impl Answer {
    /// 200, with a body of the type.
    pub(crate) fn of(content_type: &str, body: impl Into<Vec<u8>>) -> Answer {
        Answer { status: 200, headers: vec![("Content-Type", content_type.to_owned())], body: body.into() }
    }

    /// A line of text, which a refusal says why in.
    pub(crate) fn text(status: u16, line: &str) -> Answer {
        Answer { status, ..Answer::of("text/plain; charset=utf-8", format!("{line}\n")) }
    }

    pub(crate) fn header(mut self, name: &'static str, value: impl Into<String>) -> Answer {
        self.headers.push((name, value.into()));
        self
    }

    /// Its bytes; a HEAD's say how long the body is and leave it out.
    fn bytes(&self, head_alone: bool) -> Vec<u8> {
        let reason = match self.status {
            200 => "OK",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            _ => "Service Unavailable",
        };
        let mut head = format!("HTTP/1.1 {} {reason}\r\n", self.status);
        for (name, value) in &self.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        // never kept, never read as another type, and never lent to another site's page
        head.push_str(&format!(
            "Content-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
             Referrer-Policy: no-referrer\r\nCross-Origin-Resource-Policy: same-origin\r\n\r\n",
            self.body.len()
        ));
        let mut bytes = head.into_bytes();
        if !head_alone {
            bytes.extend_from_slice(&self.body);
        }
        bytes
    }
}

/// Answers each connection of `listener`, until the process ends.
pub(crate) fn serve(listener: &TcpListener, answer: impl Fn(&Request) -> Answer + Send + Sync + 'static) {
    let (answer, open) = (Arc::new(answer), Arc::new(()));
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else {
            // out of file descriptors, an accept fails again at once
            thread::sleep(Duration::from_millis(50));
            continue;
        };
        if Arc::strong_count(&open) > AT_ONCE {
            let _ = write(&mut stream, &Answer::text(503, "busy: ask again").bytes(false), Duration::from_secs(1));
            continue;
        }
        let (answer, held) = (Arc::clone(&answer), Arc::clone(&open));
        let answering = move || {
            let _held = held;
            if let Err(error) = exchange(&mut stream, &*answer) {
                tracing::debug!(target: "tinystore", %error, "a request went unanswered");
            }
        };
        if let Err(error) = thread::Builder::new().name("tinystore-http".to_owned()).spawn(answering) {
            tracing::warn!(target: "tinystore", %error, "a request went unanswered: no thread for it");
        }
    }
}

/// Reads one request and answers it.
fn exchange(stream: &mut TcpStream, answer: &impl Fn(&Request) -> Answer) -> io::Result<()> {
    let request = head_of(stream)?.as_deref().and_then(Request::parse);
    let bytes = match request {
        Some(request) => answer(&request).bytes(request.method == "HEAD"),
        None => Answer::text(400, "no request an HTTP client sends").bytes(false),
    };
    write(stream, &bytes, ANSWER_PATIENCE)?;
    // What the client sent past its head is read before the socket closes:
    // Windows resets a connection closed on unread bytes, and its client
    // loses the answer that refused them.
    stream.shutdown(Shutdown::Write)?;
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    let _ = stream.take(REQUEST_BYTES as u64).read_to_end(&mut Vec::new());
    Ok(())
}

/// A request's bytes before its blank line; none when it ends before one, or
/// passes [`REQUEST_BYTES`].
fn head_of(stream: &mut TcpStream) -> io::Result<Option<Vec<u8>>> {
    let until = Instant::now() + REQUEST_PATIENCE;
    let (mut head, mut piece) = (Vec::new(), [0; 1024]);
    loop {
        stream.set_read_timeout(Some(left(until)?))?;
        let read = stream.read(&mut piece)?;
        head.extend_from_slice(&piece[..read]);
        if let Some(end) = head.windows(4).position(|four| four == b"\r\n\r\n") {
            head.truncate(end);
            return Ok(Some(head));
        }
        if read == 0 || head.len() > REQUEST_BYTES {
            return Ok(None);
        }
    }
}

fn write(stream: &mut TcpStream, mut bytes: &[u8], patience: Duration) -> io::Result<()> {
    let until = Instant::now() + patience;
    while !bytes.is_empty() {
        stream.set_write_timeout(Some(left(until)?))?;
        match stream.write(bytes)? {
            0 => return Err(io::ErrorKind::WriteZero.into()),
            written => bytes = &bytes[written..],
        }
    }
    stream.flush()
}

/// The time left until `until`, which a socket's timeout takes; past it, the
/// error the timeout would be.
fn left(until: Instant) -> io::Result<Duration> {
    let left = until.saturating_duration_since(Instant::now());
    if left.is_zero() { Err(io::ErrorKind::TimedOut.into()) } else { Ok(left) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The request whose head these lines are.
    pub(crate) fn request(lines: &[&str]) -> Request {
        Request::parse(lines.join("\r\n").as_bytes()).expect("a request")
    }

    #[test]
    fn a_request_is_its_path_its_query_decoded_and_its_headers_whatever_their_case() {
        let asked = request(&["GET /events?where=user%3A%3D42&q=a+b&flag HTTP/1.1", "HOST: localhost:7070 "]);
        assert!(asked.reads());
        assert_eq!(asked.path, "/events");
        let query: Vec<(&str, &str)> =
            asked.query.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        assert_eq!(query, [("where", "user:=42"), ("q", "a b"), ("flag", "")]);
        assert_eq!(asked.header("host"), Some("localhost:7070"));
        let twice = request(&["GET / HTTP/1.1", "Host: a", "host: b"]);
        assert_eq!(twice.header("host"), None, "neither of two is believed");
    }

    #[test]
    fn what_is_no_request_is_none() {
        for head in
            ["", "GET /", "GET / HTTP/2", "GET / x HTTP/1.1", "GET /%zz?%zz HTTP/1.1", "GET / HTTP/1.1\r\nno colon"]
        {
            assert!(Request::parse(head.as_bytes()).is_none(), "{head}");
        }
    }

    #[test]
    fn a_head_says_the_length_of_the_body_it_leaves_out() {
        let answer = Answer::text(404, "nothing here");
        let (whole, head) = (answer.bytes(false), answer.bytes(true));
        assert!(whole.starts_with(&head) && whole.ends_with(b"\r\n\r\nnothing here\n"));
        assert!(String::from_utf8(head).unwrap().contains("Content-Length: 13\r\n"));
    }
}
