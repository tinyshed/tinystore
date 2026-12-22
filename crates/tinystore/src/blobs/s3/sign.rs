//! A request signed as S3 reads it, AWS Signature Version 4: in its headers,
//! or in a link's query for whoever holds the link.
//!
//! ```text
//! canonical   method, path, query, headers, their names, the body's SHA-256
//! to sign     AWS4-HMAC-SHA256, the time, its scope, SHA-256(canonical)
//! signature   HMAC(HMAC(HMAC(HMAC(AWS4 + secret, day), region), s3), aws4_request) of it
//! ```

use std::fmt::Write as _;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

use super::Secret;

/// The SHA-256 of no bytes, a request's without a body.
pub(super) const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
/// What a link's request says of its body, which nobody hashed.
const UNSIGNED: &str = "UNSIGNED-PAYLOAD";

/// Names with their values, a query's or a request's headers.
pub(super) type Pairs = Vec<(String, String)>;

/// Whose requests they are, and where.
pub(super) struct Signer<'a> {
    pub(super) access: &'a str,
    pub(super) secret: &'a Secret,
    pub(super) region: &'a str,
    pub(super) host: &'a str,
}

/// A request as its signature covers it: the path is the URL's own, encoded.
pub(super) struct Asked<'a> {
    pub(super) method: &'a str,
    pub(super) path: &'a str,
    /// Names and values as they are, not encoded.
    pub(super) query: Pairs,
    /// Beside `host` and S3's own, their names in lower case.
    pub(super) headers: Pairs,
}

impl Signer<'_> {
    /// The headers that sign `asked` at `at`, its body's SHA-256 among them.
    pub(super) fn headers(&self, asked: &Asked<'_>, body: &str, at: SystemTime) -> Pairs {
        let time = Time::of(at);
        let mut headers = asked.headers.clone();
        headers.push(("x-amz-content-sha256".to_owned(), body.to_owned()));
        headers.push(("x-amz-date".to_owned(), time.stamp.clone()));
        let (names, canonical) = self.canonical(asked, &asked.query, &headers, body);
        let signature = self.signature(&time, &canonical);
        let (access, scope) = (self.access, self.scope(&time));
        headers.push((
            "authorization".to_owned(),
            format!("AWS4-HMAC-SHA256 Credential={access}/{scope}, SignedHeaders={names}, Signature={signature}"),
        ));
        headers
    }

    /// The query, encoded, of a link that makes `asked` until `lasts` past `at`.
    pub(super) fn query(&self, asked: &Asked<'_>, lasts: Duration, at: SystemTime) -> String {
        let time = Time::of(at);
        let mut names: Vec<&str> = asked.headers.iter().map(|(name, _)| name.as_str()).chain(["host"]).collect();
        names.sort_unstable();
        let mut query = asked.query.clone();
        for (name, value) in [
            ("X-Amz-Algorithm", "AWS4-HMAC-SHA256".to_owned()),
            ("X-Amz-Credential", format!("{}/{}", self.access, self.scope(&time))),
            ("X-Amz-Date", time.stamp.clone()),
            ("X-Amz-Expires", lasts.as_secs().to_string()),
            ("X-Amz-SignedHeaders", names.join(";")),
        ] {
            query.push((name.to_owned(), value));
        }
        let (_, canonical) = self.canonical(asked, &query, &asked.headers, UNSIGNED);
        let signature = self.signature(&time, &canonical);
        format!("{}&X-Amz-Signature={signature}", encoded_query(&query))
    }

    /// The names of the headers signed, and the request as S3 writes it again.
    fn canonical(
        &self,
        asked: &Asked<'_>,
        query: &[(String, String)],
        headers: &[(String, String)],
        body: &str,
    ) -> (String, String) {
        let mut headers: Vec<(&str, &str)> =
            headers.iter().map(|(name, value)| (name.as_str(), value.trim())).chain([("host", self.host)]).collect();
        headers.sort_unstable();
        let names = headers.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(";");
        let mut canonical = format!("{}\n{}\n{}\n", asked.method, asked.path, encoded_query(query));
        for (name, value) in headers {
            let _ = writeln!(canonical, "{name}:{value}");
        }
        let _ = write!(canonical, "\n{names}\n{body}");
        (names, canonical)
    }

    fn scope(&self, time: &Time) -> String {
        format!("{}/{}/s3/aws4_request", time.day(), self.region)
    }

    fn signature(&self, time: &Time, canonical: &str) -> String {
        let canonical = hex(&Sha256::digest(canonical));
        let signed = format!("AWS4-HMAC-SHA256\n{}\n{}\n{canonical}", time.stamp, self.scope(time));
        let first = format!("AWS4{}", self.secret.shown());
        let key = [time.day(), self.region, "s3", "aws4_request"]
            .iter()
            .fold(first.into_bytes(), |key, part| mac(&key, part));
        hex(&mac(&key, &signed))
    }
}

fn mac(key: &[u8], text: &str) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("an HMAC takes a key of any length");
    mac.update(text.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// A path or a query's text as a URL has it: every byte but a letter, a
/// digit and `-_.~` as `%2F`, and `/` left where `slashes` says a path is.
pub(super) fn encoded(text: &str, slashes: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(char::from(byte)),
            b'/' if slashes => out.push('/'),
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

/// A query in the order S3 signs it, its names' own.
pub(super) fn encoded_query(query: &[(String, String)]) -> String {
    let mut pairs: Vec<(String, String)> =
        query.iter().map(|(name, value)| (encoded(name, false), encoded(value, false))).collect();
    pairs.sort_unstable();
    pairs.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("&")
}

/// A time as a signature has it: `20261222T140500Z`.
struct Time {
    stamp: String,
}

impl Time {
    fn of(at: SystemTime) -> Time {
        let seconds = at.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let (days, second) = (seconds / 86_400, seconds % 86_400);
        let (year, month, day) = date_of(days);
        let (hour, minute, second) = (second / 3600, second % 3600 / 60, second % 60);
        Time { stamp: format!("{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}Z") }
    }

    fn day(&self) -> &str {
        &self.stamp[..8]
    }
}

/// The date `days` after 1 January 1970, in years of 146,097 days each four
/// hundred, a year begun in March so that a leap day ends it.
fn date_of(days: u64) -> (u64, u64, u64) {
    let days = days + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (era * 400 + year + u64::from(month <= 2), month, day)
}

/// A time as a signature has it, for the tests' own bucket.
#[cfg(test)]
pub(super) fn stamp_of(at: SystemTime) -> String {
    Time::of(at).stamp
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 24 May 2013, 00:00:00 UTC, the time of AWS's own examples.
    const EXAMPLE: Duration = Duration::from_secs(1_369_353_600);

    fn example<'a>(secret: &'a Secret) -> Signer<'a> {
        Signer { access: "AKIAIOSFODNN7EXAMPLE", secret, region: "us-east-1", host: "examplebucket.s3.amazonaws.com" }
    }

    fn secret() -> Secret {
        Secret::new("wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY")
    }

    fn signature(headers: &[(String, String)]) -> &str {
        let (_, value) = headers.iter().find(|(name, _)| name == "authorization").unwrap();
        value.rsplit('=').next().unwrap()
    }

    /// The examples of AWS's "Signature Calculations for the Authorization
    /// Header", each with the signature it prints.
    #[test]
    fn a_request_is_signed_as_awss_examples_are() {
        let (secret, at) = (secret(), UNIX_EPOCH + EXAMPLE);
        let get = Asked {
            method: "GET",
            path: "/test.txt",
            query: Vec::new(),
            headers: vec![("range".to_owned(), "bytes=0-9".to_owned())],
        };
        assert_eq!(
            signature(&example(&secret).headers(&get, EMPTY, at)),
            "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
        let put = Asked {
            method: "PUT",
            path: "/test%24file.text",
            query: Vec::new(),
            headers: vec![
                ("date".to_owned(), "Fri, 24 May 2013 00:00:00 GMT".to_owned()),
                ("x-amz-storage-class".to_owned(), "REDUCED_REDUNDANCY".to_owned()),
            ],
        };
        let body = hex(&Sha256::digest("Welcome to Amazon S3."));
        assert_eq!(
            signature(&example(&secret).headers(&put, &body, at)),
            "98ad721746da40c64f1a55b78f14c238d841ea1380cd77a1b5971af0ece108bd"
        );
        let list = Asked {
            method: "GET",
            path: "/",
            query: vec![("max-keys".to_owned(), "2".to_owned()), ("prefix".to_owned(), "J".to_owned())],
            headers: Vec::new(),
        };
        assert_eq!(
            signature(&example(&secret).headers(&list, EMPTY, at)),
            "34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7"
        );
    }

    /// The example of "Authenticating Requests: Using Query Parameters".
    #[test]
    fn a_link_is_signed_as_awss_example_is() {
        let secret = secret();
        let get = Asked { method: "GET", path: "/test.txt", query: Vec::new(), headers: Vec::new() };
        let query = example(&secret).query(&get, Duration::from_secs(86_400), UNIX_EPOCH + EXAMPLE);
        assert_eq!(
            query,
            "X-Amz-Algorithm=AWS4-HMAC-SHA256\
             &X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request\
             &X-Amz-Date=20130524T000000Z&X-Amz-Expires=86400&X-Amz-SignedHeaders=host\
             &X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"
        );
    }

    #[test]
    fn a_time_is_its_date_and_a_path_is_encoded_once() {
        for (seconds, stamp) in [
            (0, "19700101T000000Z"),
            (951_782_399, "20000228T235959Z"),
            (951_782_400, "20000229T000000Z"),
            (1_709_251_199, "20240229T235959Z"),
            (4_107_542_400, "21000301T000000Z"),
        ] {
            assert_eq!(Time::of(UNIX_EPOCH + Duration::from_secs(seconds)).stamp, stamp);
        }
        assert_eq!(encoded("prod/a b/ф+.pdf", true), "prod/a%20b/%D1%84%2B.pdf");
        assert_eq!(encoded("a/b", false), "a%2Fb");
    }
}
