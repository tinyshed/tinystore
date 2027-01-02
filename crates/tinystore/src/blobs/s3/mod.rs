//! A set of files whose bytes lie in a bucket of S3 or of a service that
//! speaks as it does, their rows in blobs.db or the database's file as any
//! set's: a list, a ceiling, a copy, a reservation and a transaction read and
//! write rows alone, and a file's bytes go to the bucket before the commit
//! that names them and leave it after the one that lets them go.
//!
//! ```text
//! put     bytes ─► uploads/ ─► leaving: key, a day ─► PUT ─► commit: the file, leaving's row gone
//! delete  commit: the row gone, leaving: key, `keep` ─► the worker: DELETE
//! ```
//!
//! | Module       | What it does                                                     |
//! |--------------|------------------------------------------------------------------|
//! | `sign.rs`    | signs a request or a link                                        |
//! | `http.rs`    | makes the requests, again when a try is lost, large files in parts |
//! | `far.rs`     | reads an object as a file                                        |
//! | `leaving.rs` | the objects no row names: those a crash left, those deleted      |
//! | `staged.rs`  | a slot's bytes a browser sends to the bucket itself              |

mod far;
mod http;
mod leaving;
mod sign;
mod staged;

#[cfg(test)]
pub(crate) mod fake;

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicI64};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::params;

pub(crate) use far::Far;
pub(crate) use http::{Body, Reader};
pub(crate) use leaving::Coming;

use super::files::Files;
use crate::sqlite::{own_work, sql_error};
use crate::sync::lock;
use crate::{Error, ErrorKind, Result};

/// How long an object no file names stays in the bucket unless `keep` says:
/// a backup restored within it finds every object its rows name.
const KEEP: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// A key's secret half, which prints as `[secret]` and is written nowhere.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Secret(String);

impl Secret {
    pub(crate) fn new(secret: impl Into<String>) -> Secret {
        Secret(secret.into())
    }

    /// The secret itself, for a signature.
    fn shown(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[secret]")
    }
}

/// Where a request names its bucket. The bucket is the same either way, so a
/// set may change it from one open to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Addressing {
    /// In the path, `https://host/bucket/key`.
    #[default]
    Path,
    /// In the host, `https://bucket.host/key`: what some services ask for
    /// before a browser of another origin may use a link.
    Virtual,
}

impl Addressing {
    /// The word the wire has for it.
    #[cfg(feature = "wire")]
    pub(crate) fn of(text: &str) -> Result<Addressing> {
        match text {
            "path" => Ok(Addressing::Path),
            "virtual" => Ok(Addressing::Virtual),
            other => Err(Error::invalid(format!("s3: addressing {other:?}: path or virtual"))),
        }
    }
}

/// The bucket a set of files keeps its bytes in, as
/// [`FilesBuilder::s3`](super::FilesBuilder::s3) takes it: AWS's, or one of a
/// service that speaks S3, such as R2, Yandex Object Storage or MinIO.
///
/// ```no_run
/// # fn main() -> tinystore::Result<()> {
/// # let store = tinystore::Store::open("data", Default::default())?;
/// # let (access, secret) = ("AK", "SK");
/// use tinystore::blobs::S3;
///
/// let bucket = S3::new("https://storage.yandexcloud.net", "app").region("ru-central1").prefix("prod/");
/// let files = store.files("spaces").s3(bucket.keys(access, secret)).open()?;
/// files.put("42/report.pdf", b"...")?; // in the bucket, its row in blobs.db
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "a bucket does nothing until a set of files opens with it"]
pub struct S3 {
    endpoint: String,
    bucket: String,
    addressing: Addressing,
    region: String,
    prefix: String,
    access: String,
    secret: Secret,
    keep: Duration,
    adopt: bool,
}

impl S3 {
    /// A bucket by the service's address, without the bucket in it, and its
    /// name: `S3::new("https://s3.eu-west-1.amazonaws.com", "app")`.
    pub fn new(endpoint: impl Into<String>, bucket: impl Into<String>) -> S3 {
        S3 {
            endpoint: endpoint.into(),
            bucket: bucket.into(),
            addressing: Addressing::Path,
            region: "us-east-1".to_owned(),
            prefix: String::new(),
            access: String::new(),
            secret: Secret::new(""),
            keep: KEEP,
            adopt: false,
        }
    }

    /// Where requests and links name the bucket: in the path unless said.
    pub fn addressing(mut self, addressing: Addressing) -> Self {
        self.addressing = addressing;
        self
    }

    /// The region requests are signed for, `us-east-1` unless said.
    pub fn region(mut self, region: impl Into<String>) -> Self {
        self.region = region.into();
        self
    }

    /// The access key and its secret. The store holds them in memory alone:
    /// no file, log or error has them.
    pub fn keys(mut self, access: impl Into<String>, secret: impl Into<String>) -> Self {
        (self.access, self.secret) = (access.into(), Secret::new(secret));
        self
    }

    /// What every object's key starts with, `prod/`, so that several stores
    /// share a bucket, each under a prefix of its own.
    pub fn prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = prefix.into();
        self
    }

    /// How long an object stays once no file names it, 7 days unless said: a
    /// backup restored within it finds every object its rows name.
    pub fn keep(mut self, keep: Duration) -> Self {
        self.keep = keep;
        self
    }

    /// Takes the prefix over from the store that wrote it first. A store
    /// deletes objects only under a prefix it owns, so that a copy of it, a
    /// backup opened beside the running one, deletes none of its files; one
    /// restored in its place says this once.
    pub fn adopt(mut self) -> Self {
        self.adopt = true;
        self
    }

    /// The bucket as a set keeps it, once its parts are ones.
    fn checked(mut self) -> Result<S3> {
        let invalid = |what: &str| Err(Error::invalid(format!("s3: {what}")));
        while self.endpoint.ends_with('/') {
            self.endpoint.pop();
        }
        let host = self.endpoint.strip_prefix("https://").or_else(|| self.endpoint.strip_prefix("http://"));
        let plain =
            |host: &str| !host.is_empty() && host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.:[]".contains(&b));
        if !host.is_some_and(plain) {
            return invalid("an endpoint is https:// and a host, with no path");
        }
        let named = |b: u8| b.is_ascii_alphanumeric() || b"-._".contains(&b);
        if self.bucket.is_empty() || !self.bucket.bytes().all(named) {
            return invalid("a bucket's name is letters, digits, dots and dashes");
        }
        if self.region.is_empty() || !self.region.bytes().all(named) {
            return invalid("a region is letters, digits and dashes");
        }
        if self.access.is_empty() || self.secret.shown().is_empty() {
            return invalid("the access key and its secret are missing");
        }
        if !self.prefix.is_empty() && !self.prefix.ends_with('/') {
            self.prefix.push('/');
        }
        let segment = |segment: &str| super::paths::check_segment(segment).is_ok();
        if self.prefix.len() > 256
            || !self.prefix.trim_end_matches('/').split('/').all(|s| self.prefix.is_empty() || segment(s))
        {
            return invalid("a prefix is segments between /, as a folder's");
        }
        if self.addressing == Addressing::Virtual {
            self.check_host()?;
        }
        Ok(self)
    }

    /// Whether the bucket can stand before the endpoint's host, a name there.
    fn check_host(&self) -> Result<()> {
        let refused =
            |why: &str| Err(crate::reasons::BLOBS_BUCKET_HOST.error(format!("s3: addressing virtual: {why}")));
        let (scheme, host) = self.endpoint.split_once("://").unwrap_or_default();
        let name = host.split(':').next().unwrap_or_default();
        if host.starts_with('[') || name.parse::<std::net::Ipv4Addr>().is_ok() {
            return refused("the endpoint is an IP address, which takes no name before it");
        }
        if scheme == "https" && self.bucket.contains('.') {
            return refused("the bucket's name has a dot, and a service's certificate covers one name before its host");
        }
        // a browser writes a host in lower case, which the signature would not match
        let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
        let label = |label: &str| {
            (1..=63).contains(&label.len())
                && label.bytes().all(plain)
                && !label.starts_with('-')
                && !label.ends_with('-')
        };
        if !self.bucket.split('.').all(label) {
            return refused(
                "the bucket's name in a host is up to 63 lower-case letters, digits and dashes between them",
            );
        }
        Ok(())
    }

    /// Where requests and links go: the endpoint, or the bucket before its host.
    fn address(&self) -> String {
        match (self.addressing, self.endpoint.split_once("://")) {
            (Addressing::Virtual, Some((scheme, host))) => format!("{scheme}://{}.{host}", self.bucket),
            _ => self.endpoint.clone(),
        }
    }

    /// Where the bytes lie, as the set's row keeps it and an error names it:
    /// the same for both ways to address the bucket.
    fn place(&self) -> String {
        format!("{}/{}/{}", self.endpoint, self.bucket, self.prefix)
    }
}

/// A set's bucket, as this process reaches it.
pub(crate) struct Bucket {
    s3: S3,
    /// The set's id, which its contents and the objects leaving name.
    set: i64,
    /// What each of its keys starts with: the prefix and the set's name.
    root: String,
    /// What its links begin with and its requests are signed for.
    address: String,
    agent: ureq::Agent,
    /// How far the service's clock is ahead of the system's, in milliseconds,
    /// as its refusal of a request signed at another time said.
    skew: AtomicI64,
    /// Whether this store owns the prefix, once the bucket was asked.
    owned: Mutex<Option<bool>>,
    /// The worker's last turn failed, and said so.
    failing: AtomicBool,
}

impl fmt::Debug for Bucket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bucket({})", self.s3.place())
    }
}

impl Bucket {
    pub(crate) fn open(s3: S3, set: i64, name: &str) -> Result<Bucket> {
        let s3 = s3.checked()?;
        Ok(Bucket {
            root: format!("{}{name}/", s3.prefix),
            address: s3.address(),
            agent: http::agent(),
            s3,
            set,
            skew: AtomicI64::new(0),
            owned: Mutex::new(None),
            failing: AtomicBool::new(false),
        })
    }

    pub(crate) fn place(&self) -> String {
        self.s3.place()
    }

    pub(crate) fn set(&self) -> i64 {
        self.set
    }

    /// A key no object has: 128 bits drawn at random, never a hash of the
    /// bytes nor a content's id, which a restored backup gives again.
    fn new_key(&self) -> String {
        let drawn = || super::filling::drawn().unsigned_abs();
        format!("{}{:016x}{:016x}", self.root, drawn(), drawn())
    }

    fn fail(&self, error: Error) -> Error {
        error.within(format!("bucket {}", self.s3.bucket))
    }
}

const SELECT_PLACE: &str = "select place, keep from _tinystore_blobs_sets where id = ?1";
/// Gives a set its bucket while it holds nothing: bytes on this disk stay here.
const SET_PLACE: &str = "update _tinystore_blobs_sets set place = ?2, keep = ?3
    where id = ?1 and place is null and count = 0
        and not exists (select 1 from _tinystore_blobs_holds where set_id = ?1)";
const SET_KEEP: &str = "update _tinystore_blobs_sets set keep = ?2 where id = ?1";

impl Files {
    /// Where the set's bytes lie once an open asked for `wanted`: the bucket
    /// its row names, whose keys this process has from here on, or this disk.
    /// The first open with a bucket gives it to a set that holds nothing, and
    /// one with another than the set keeps is a `conflict`.
    pub(super) fn settle_bucket(&self, wanted: S3, writes: bool) -> Result<()> {
        let bucket = Bucket::open(wanted, self.set, self.name())?;
        let (place, keep) = (bucket.place(), crate::clock::millis(bucket.s3.keep));
        let conflict = |what: String| Err(Error::new(ErrorKind::Conflict, what));
        match self.kept_place()? {
            Some((kept, _)) if kept != place => {
                return conflict(format!("the set's bytes lie in {kept}, not in {place}"));
            }
            Some((_, kept)) if kept != Some(keep) && writes => {
                let set = self.set;
                own_work(|| self.blobs.file.write(0, move |tx| changed(tx, SET_KEEP, params![set, keep])))?;
            }
            Some(_) => {}
            None if !writes => {
                return Err(Error::invalid("the set's bytes lie on the store's disk, and this open writes nothing"));
            }
            None => {
                let (set, given) = (self.set, place.clone());
                let given =
                    own_work(|| self.blobs.file.write(0, move |tx| changed(tx, SET_PLACE, params![set, given, keep])))?;
                // another open gave the set its bucket, or it holds files of this disk
                if !given && self.kept_place()?.is_none_or(|(kept, _)| kept != place) {
                    return conflict("the set holds files on the store's disk: a new set takes a bucket".to_owned());
                }
            }
        }
        let mut buckets = lock(&self.blobs.buckets);
        // one open with the same options keeps what it learnt of the bucket
        if buckets.get(&self.set).is_none_or(|known| known.s3 != bucket.s3) {
            buckets.insert(self.set, Arc::new(bucket));
        }
        Ok(())
    }

    /// The bucket the set's row names and its `keep`; none for this disk.
    fn kept_place(&self) -> Result<Option<(String, Option<i64>)>> {
        self.blobs.file.read(|connection| {
            connection
                .prepare_cached(SELECT_PLACE)
                .and_then(|mut select| {
                    select.query_row([self.set], |row| Ok((row.get::<_, Option<String>>(0)?, row.get(1)?)))
                })
                .map(|(place, keep)| place.map(|place| (place, keep)))
                .map_err(|error| sql_error("blobs: a set's bucket", error))
        })
    }

    /// The bucket the set keeps its bytes in, none for this disk; `invalid`
    /// while no open of this process gave the bucket's keys.
    pub(super) fn bucket(&self) -> Result<Option<Arc<Bucket>>> {
        if !self.far {
            return Ok(None);
        }
        if let Some(bucket) = lock(&self.blobs.buckets).get(&self.set) {
            return Ok(Some(Arc::clone(bucket)));
        }
        self.kept_place()?.map_or(Ok(None), |(place, _)| Err(unreached(&place)))
    }
}

/// Runs an update; says whether it changed a row.
fn changed(tx: &crate::sqlite::Tx<'_>, sql: &str, parameters: impl rusqlite::Params) -> Result<bool> {
    tx.execute(sql, parameters).map(|rows| rows == 1).map_err(|error| sql_error("blobs: a set's bucket", error))
}

fn unreached(place: &str) -> Error {
    Error::invalid(format!("the set's bytes lie in {place}: open the set with s3 and the bucket's keys"))
}

#[cfg(test)]
mod tests;
