//! `tinystore console`: a page a browser shows of how a store stands, read
//! beside whoever holds it, with its metrics for Prometheus and its events as
//! JSON lines at the same address.
//!
//! | Route          | Answers                                                       |
//! |----------------|---------------------------------------------------------------|
//! | `GET /`        | the page                                                      |
//! | `GET /status`  | what the page shows, as JSON; it may change in any release    |
//! | `GET /metrics` | what `metrics scrape` answers                                 |
//! | `GET /events`  | what `events list --json` prints, its flags the query's names |
//!
//! It writes nothing, and anyone who reaches it reads what it shows. So past
//! this machine it needs a token, and on this machine it answers only a
//! request made to this machine's own name: a page of another site may point
//! a name of its own here, and would read the answers as its own.

use std::net::{IpAddr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use tinystore::pipe::Admit;

use crate::asked::{self, Asked, Done, Refused, failed, wrong};
use crate::console_reading::Reading;
use crate::http::{self, Answer, Request};
use crate::remote::Tokens;
use crate::{events, help, metrics};

const LISTEN: &str = "127.0.0.1:7070";
const PAGE: &str = include_str!("console.html");

pub(crate) fn run(args: &[String]) -> ExitCode {
    asked::run(&help::CONSOLE, args, console)
}

fn console(asked: Asked) -> Done {
    let (dir, rest) = asked.dir_or_here(0)?;
    if !rest.is_empty() {
        return Err(wrong(format!("one directory, not {} too", rest.join(" "))));
    }
    asked::existing(&dir)?;
    let admit = asked.value("--tokens").map(|file| Tokens::read(Path::new(file)).map(Tokens::admit));
    let admit = admit.transpose().map_err(|why| failed(format!("--tokens {why}")))?;
    let address = asked.value("--listen").unwrap_or(LISTEN);
    let refused = |error: std::io::Error| failed(format!("--listen {address}: {error}"));
    let listener = TcpListener::bind(address).map_err(refused)?;
    let bound = listener.local_addr().map_err(refused)?;
    refuse_an_open_door(bound, admit.is_some())?;
    asked::say("console", format!("reading {} on http://{bound} · Ctrl+C stops", dir.display()));
    let console = Console { reading: Reading::of(dir.clone()), dir, admit };
    http::serve(&listener, move |request| console.answer(request));
    Ok(())
}

/// Refuses to answer other machines without a token: `bound` is the address
/// the name given came to, which `localhost` and `[::]` do not say.
fn refuse_an_open_door(bound: SocketAddr, tokens: bool) -> Result<(), Refused> {
    if tokens || bound.ip().is_loopback() {
        return Ok(());
    }
    Err(wrong(format!(
        "--listen {bound}: any machine that reaches it would read the store: give --tokens <file>, as serve's"
    )))
}

struct Console {
    dir: PathBuf,
    reading: Reading,
    admit: Option<Admit>,
}

impl Console {
    fn answer(&self, request: &Request) -> Answer {
        if let Some(refused) = refused(self.admit.as_ref(), request) {
            return refused;
        }
        match request.path.as_str() {
            "/" | "/status" | "/metrics" | "/events" if !request.reads() => {
                Answer::text(405, "the console only reads: a GET").header("Allow", "GET, HEAD")
            }
            "/" => page(),
            "/status" => Answer::of("application/json", self.reading.now().as_bytes()),
            "/metrics" => metrics::exposition(&self.dir, "", None),
            "/events" => self.events(request),
            _ => Answer::text(404, "the page is at /, and /status, /metrics and /events beside it"),
        }
    }

    /// The lines `events list --json` prints for the query's flags.
    fn events(&self, request: &Request) -> Answer {
        let (streams, flags): (Vec<_>, Vec<_>) = request.query.iter().cloned().partition(|(name, _)| name == "stream");
        let [(_, stream)] = &streams[..] else {
            return Answer::text(400, "one stream: /events?stream=audit&since=1h");
        };
        let lines =
            asked::of_query(&help::EVENTS_LIST, &flags).and_then(|asked| events::lines(&self.dir, stream, &asked));
        match lines {
            Ok(Ok(lines)) => Answer::of("application/x-ndjson", lines),
            Ok(Err(none)) => Answer::text(404, &none),
            Err(Refused::Wrong(why)) => Answer::text(400, &why),
            Err(Refused::Failed(why)) => Answer::text(503, &why),
            Err(Refused::ReaderGone) => Answer::text(503, "its reader went away"),
        }
    }
}

/// The page, whose own script and style alone run: a nonce of each answer
/// names them, so that a line of a log that came through as HTML would still
/// run nothing.
fn page() -> Answer {
    let mut random = [0; 16];
    if let Err(error) = getrandom::fill(&mut random) {
        return Answer::text(503, &format!("no random numbers from the system: {error}"));
    }
    let nonce = tinystore::local::base64url(&random);
    let policy = format!(
        "default-src 'none'; script-src 'nonce-{nonce}'; style-src 'nonce-{nonce}'; connect-src 'self'; \
         img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    );
    Answer::of("text/html; charset=utf-8", PAGE.replace("NONCE", &nonce)).header("Content-Security-Policy", policy)
}

/// Why a request may not read the store, if it may not.
fn refused(admit: Option<&Admit>, request: &Request) -> Option<Answer> {
    let foreign = matches!(request.header("sec-fetch-site"), Some("cross-site" | "same-site"));
    // a link on another site may open the page, which that site cannot read
    let opened = request.path == "/" && request.header("sec-fetch-mode") == Some("navigate");
    if foreign && !opened {
        return Some(Answer::text(403, "another site's page asked, and the console answers its own alone"));
    }
    match admit {
        Some(admit) if admit(token_of(request).as_deref()).is_none() => Some(
            Answer::text(401, "a token of the --tokens file, as the password")
                .header("WWW-Authenticate", "Basic realm=\"tinystore\""),
        ),
        None if !request.header("host").is_some_and(names_this_machine) => Some(Answer::text(
            403,
            "without --tokens the console answers localhost alone: open it as http://localhost and its port",
        )),
        _ => None,
    }
}

/// Whether a request's `Host` is this machine to itself, whatever its port:
/// a tunnel ends at another.
fn names_this_machine(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next(),
        None => host.split(':').next(),
    };
    let name = name.unwrap_or_default();
    name.eq_ignore_ascii_case("localhost") || name.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The token a request gives: a program's, `Bearer`, or a browser's, the
/// password beside any user name.
fn token_of(request: &Request) -> Option<String> {
    let (scheme, given) = request.header("authorization")?.split_once(' ')?;
    if scheme.eq_ignore_ascii_case("bearer") {
        return Some(given.trim().to_owned());
    }
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let url = given.trim().trim_end_matches('=').replace('+', "-").replace('/', "_");
    let text = String::from_utf8(tinystore::local::from_base64url(&url)?).ok()?;
    text.split_once(':').map(|(_, password)| password.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::request;

    // contract: SEC-08
    #[test]
    fn without_tokens_only_a_request_to_this_machine_by_its_own_name_is_answered() {
        for host in ["localhost:7070", "LOCALHOST", "127.0.0.1:7070", "127.3.2.1", "[::1]:7070"] {
            assert!(refused(None, &request(&["GET /status HTTP/1.1", &format!("Host: {host}")])).is_none(), "{host}");
        }
        for host in ["evil.example:7070", "localhost.evil.example", "192.168.1.5:7070", "[fe80::1]", ""] {
            assert!(refused(None, &request(&["GET /status HTTP/1.1", &format!("Host: {host}")])).is_some(), "{host}");
        }
        assert!(refused(None, &request(&["GET /status HTTP/1.1"])).is_some(), "no Host at all");
    }

    // contract: SEC-08
    #[test]
    fn another_sites_page_reads_nothing_and_a_link_on_it_opens_the_page() {
        let from = |path: &str, mode: &str| {
            let mode = format!("Sec-Fetch-Mode: {mode}");
            let line = format!("GET {path} HTTP/1.1");
            refused(None, &request(&[&line, "Host: localhost", "Sec-Fetch-Site: cross-site", &mode])).is_some()
        };
        assert!(from("/status", "cors") && from("/status", "navigate") && from("/", "no-cors"));
        assert!(!from("/", "navigate"));
    }

    // contract: SEC-08
    #[test]
    fn a_token_comes_as_a_bearer_or_as_a_browsers_password_and_admits_by_any_host() {
        let token = tinystore::local::base64url(&[7; 32]);
        let admit = Tokens::parse(&format!("read {token}")).unwrap().admit();
        let asks = |given: &str| {
            refused(
                Some(&admit),
                &request(&["GET / HTTP/1.1", "Host: console.example", &format!("Authorization: {given}")]),
            )
            .is_none()
        };
        assert!(asks(&format!("Bearer {token}")));
        // base64 of `me:` and the token, as a browser sends them, padding and all
        let basic = tinystore::local::base64url(format!("me:{token}").as_bytes()).replace('-', "+").replace('_', "/");
        assert!(asks(&format!("Basic {basic}==")));
        assert!(!asks("Bearer other") && !asks("Basic bWU6") && !asks("Digest x"));
        assert!(refused(Some(&admit), &request(&["GET / HTTP/1.1", "Host: localhost"])).is_some());
    }

    // contract: SEC-08
    #[test]
    fn an_address_other_machines_reach_needs_tokens() {
        let at = |address: &str| address.parse::<SocketAddr>().unwrap();
        assert!(refuse_an_open_door(at("0.0.0.0:7070"), false).is_err());
        assert!(refuse_an_open_door(at("[::]:7070"), false).is_err());
        assert!(refuse_an_open_door(at("0.0.0.0:7070"), true).is_ok());
        assert!(refuse_an_open_door(at("[::1]:7070"), false).is_ok());
    }
}
