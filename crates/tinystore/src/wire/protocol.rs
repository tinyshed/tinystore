// Written by crates/protocol from protocol/*.wire; `just protocol` writes it again.

use std::collections::BTreeMap;

use super::codec::{self, Map, Message, Row};
#[cfg(any(feature = "records", feature = "search", feature = "sql"))]
use super::codec::Cell;
use super::msgpack::Reader;

/// What a backup takes beside every engine's files: the files of the
/// program's it includes, by their paths inside the store's directory, and
/// whether it includes the store's encryption key.
#[cfg(feature = "backup")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BackupWrite {
    pub(crate) include: Vec<String>,
    pub(crate) include_encryption_key: bool,
}

#[cfg(feature = "backup")]
impl Message for BackupWrite {
    const NAME: &'static str = "backup.Write";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.include = codec::list(r, "include", codec::str)?,
                2 => message.include_encryption_key = codec::bool(r, "includeEncryptionKey")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.include.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.include, codec::write_str);
        }
        if self.include_encryption_key {
            map.field(out, 2);
            codec::write_bool(out, &self.include_encryption_key);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.include, |item| 5 + item.len())
            + 2
    }

    fn is_zero(&self) -> bool {
        self.include.is_empty()
            && !self.include_encryption_key
    }
}

/// A piece of the zip, in order.
#[cfg(feature = "backup")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BackupPiece {
    pub(crate) bytes: Vec<u8>,
}

#[cfg(feature = "backup")]
impl Message for BackupPiece {
    const NAME: &'static str = "backup.Piece";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.bytes = codec::bin(r, "bytes")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.bytes.is_empty() {
            map.field(out, 1);
            codec::write_bin(out, &self.bytes);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.bytes.len()
    }

    fn is_zero(&self) -> bool {
        self.bytes.is_empty()
    }
}

/// What the backup holds, once its zip has gone whole.
#[cfg(feature = "backup")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BackupWritten {
    pub(crate) files: u64,
    pub(crate) bytes: u64,
    /// The store seals values with a key the backup does not hold.
    pub(crate) key_left_out: bool,
    /// The databases opened with backup false, which it holds nothing of.
    pub(crate) excluded: Vec<String>,
}

#[cfg(feature = "backup")]
impl Message for BackupWritten {
    const NAME: &'static str = "backup.Written";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.files = codec::uint(r, "files")?,
                2 => message.bytes = codec::uint(r, "bytes")?,
                3 => message.key_left_out = codec::bool(r, "keyLeftOut")?,
                4 => message.excluded = codec::list(r, "excluded", codec::str)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.files != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.files);
        }
        if self.bytes != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.bytes);
        }
        if self.key_left_out {
            map.field(out, 3);
            codec::write_bool(out, &self.key_left_out);
        }
        if !self.excluded.is_empty() {
            map.field(out, 4);
            codec::write_list(out, &self.excluded, codec::write_str);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
            + 2
            + 1 + codec::list_size(&self.excluded, |item| 5 + item.len())
    }

    fn is_zero(&self) -> bool {
        self.files == 0
            && self.bytes == 0
            && !self.key_left_out
            && self.excluded.is_empty()
    }
}

/// Opens a set of files by name, made the first time.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsOpen {
    /// [a-z0-9][a-z0-9_-]{0,63}.
    pub(crate) name: String,
    /// The term of every file written without its own. Milliseconds.
    pub(crate) ttl: Option<u64>,
    /// The largest file a write may leave.
    pub(crate) max_file_size: Option<u64>,
    /// A database's handle: the files live in its file, and put, head, delete, copy, rename, list and clear join its transactions; blobs.db when absent.
    pub(crate) database: Option<u64>,
    /// The term of every file written without its own, from its last get or head; never beside ttl. Milliseconds.
    pub(crate) idle: Option<u64>,
    /// The set's ceiling, kept in the set: an open with another is a conflict.
    pub(crate) max_size: Option<u64>,
    /// Evict or refuse, what a write past the ceiling does; kept with it.
    pub(crate) when_full: Option<String>,
    /// The most a write through this handle may grow a folder directly in the set to, its files and its reservations together.
    pub(crate) max_folder_size: Option<u64>,
    /// Keeps the files' bytes in a bucket; a connection that came with a token names none, and reaches the one its server was given for the set.
    pub(crate) s3: Option<BlobsS3>,
    /// How many getOrCreates of the set run their function at once for this handle, every client's counted.
    pub(crate) builds: Option<BlobsBuilds>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsOpen {
    const NAME: &'static str = "blobs.Open";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.ttl = Some(codec::uint(r, "ttl")?),
                3 => message.max_file_size = Some(codec::uint(r, "maxFileSize")?),
                4 => message.database = Some(codec::uint(r, "database")?),
                5 => message.idle = Some(codec::uint(r, "idle")?),
                6 => message.max_size = Some(codec::uint(r, "maxSize")?),
                7 => message.when_full = Some(codec::str(r, "whenFull")?),
                8 => message.max_folder_size = Some(codec::uint(r, "maxFolderSize")?),
                9 => message.s3 = Some(BlobsS3::read(r)?),
                10 => message.builds = Some(BlobsBuilds::read(r)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if let Some(ttl) = &self.ttl {
            map.field(out, 2);
            codec::write_uint(out, ttl);
        }
        if let Some(max_file_size) = &self.max_file_size {
            map.field(out, 3);
            codec::write_uint(out, max_file_size);
        }
        if let Some(database) = &self.database {
            map.field(out, 4);
            codec::write_uint(out, database);
        }
        if let Some(idle) = &self.idle {
            map.field(out, 5);
            codec::write_uint(out, idle);
        }
        if let Some(max_size) = &self.max_size {
            map.field(out, 6);
            codec::write_uint(out, max_size);
        }
        if let Some(when_full) = &self.when_full {
            map.field(out, 7);
            codec::write_str(out, when_full);
        }
        if let Some(max_folder_size) = &self.max_folder_size {
            map.field(out, 8);
            codec::write_uint(out, max_folder_size);
        }
        if let Some(s3) = &self.s3 {
            map.field(out, 9);
            codec::write_message(out, s3);
        }
        if let Some(builds) = &self.builds {
            map.field(out, 10);
            codec::write_message(out, builds);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + self.ttl.map_or(0, |_| 10)
            + self.max_file_size.map_or(0, |_| 10)
            + self.database.map_or(0, |_| 10)
            + self.idle.map_or(0, |_| 10)
            + self.max_size.map_or(0, |_| 10)
            + self.when_full.as_ref().map_or(0, |when_full| 1 + 5 + when_full.len())
            + self.max_folder_size.map_or(0, |_| 10)
            + self.s3.as_ref().map_or(0, |s3| 1 + s3.size())
            + self.builds.as_ref().map_or(0, |builds| 1 + builds.size())
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.ttl.is_none()
            && self.max_file_size.is_none()
            && self.database.is_none()
            && self.idle.is_none()
            && self.max_size.is_none()
            && self.when_full.is_none()
            && self.max_folder_size.is_none()
            && self.s3.is_none()
            && self.builds.is_none()
    }
}

/// The bound of a set's builds: a getOrCreate past it waits for its turn, and
/// one past maxWaiting fails limit at once. One that waits for another's run of
/// its path is no build.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsBuilds {
    /// One at least.
    pub(crate) concurrency: u64,
    /// Any number when absent.
    pub(crate) max_waiting: Option<u64>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsBuilds {
    const NAME: &'static str = "blobs.Builds";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.concurrency = codec::uint(r, "concurrency")?,
                2 => message.max_waiting = Some(codec::uint(r, "maxWaiting")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.concurrency != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.concurrency);
        }
        if let Some(max_waiting) = &self.max_waiting {
            map.field(out, 2);
            codec::write_uint(out, max_waiting);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + self.max_waiting.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.concurrency == 0
            && self.max_waiting.is_none()
    }
}

/// A bucket of S3, or of a service that speaks as it does. The set keeps the
/// endpoint, the bucket and the prefix; its keys stay in the server's memory.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsS3 {
    /// Https:// and a host.
    pub(crate) endpoint: String,
    pub(crate) bucket: String,
    /// Us-east-1 when empty.
    pub(crate) region: String,
    /// What every object's key starts with.
    pub(crate) prefix: String,
    pub(crate) access_key: String,
    pub(crate) secret_key: String,
    /// How long an object stays once no file names it; 7 days when absent. Milliseconds.
    pub(crate) keep: Option<u64>,
    /// Takes the prefix over from the store that wrote it first.
    pub(crate) adopt: bool,
    /// Path, https://host/bucket/key, or virtual, https://bucket.host/key; path when absent.
    pub(crate) addressing: Option<String>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsS3 {
    const NAME: &'static str = "blobs.S3";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.endpoint = codec::str(r, "endpoint")?,
                2 => message.bucket = codec::str(r, "bucket")?,
                3 => message.region = codec::str(r, "region")?,
                4 => message.prefix = codec::str(r, "prefix")?,
                5 => message.access_key = codec::str(r, "accessKey")?,
                6 => message.secret_key = codec::str(r, "secretKey")?,
                7 => message.keep = Some(codec::uint(r, "keep")?),
                8 => message.adopt = codec::bool(r, "adopt")?,
                9 => message.addressing = Some(codec::str(r, "addressing")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.endpoint.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.endpoint);
        }
        if !self.bucket.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.bucket);
        }
        if !self.region.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.region);
        }
        if !self.prefix.is_empty() {
            map.field(out, 4);
            codec::write_str(out, &self.prefix);
        }
        if !self.access_key.is_empty() {
            map.field(out, 5);
            codec::write_str(out, &self.access_key);
        }
        if !self.secret_key.is_empty() {
            map.field(out, 6);
            codec::write_str(out, &self.secret_key);
        }
        if let Some(keep) = &self.keep {
            map.field(out, 7);
            codec::write_uint(out, keep);
        }
        if self.adopt {
            map.field(out, 8);
            codec::write_bool(out, &self.adopt);
        }
        if let Some(addressing) = &self.addressing {
            map.field(out, 9);
            codec::write_str(out, addressing);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.endpoint.len()
            + 1 + 5 + self.bucket.len()
            + 1 + 5 + self.region.len()
            + 1 + 5 + self.prefix.len()
            + 1 + 5 + self.access_key.len()
            + 1 + 5 + self.secret_key.len()
            + self.keep.map_or(0, |_| 10)
            + 2
            + self.addressing.as_ref().map_or(0, |addressing| 1 + 5 + addressing.len())
    }

    fn is_zero(&self) -> bool {
        self.endpoint.is_empty()
            && self.bucket.is_empty()
            && self.region.is_empty()
            && self.prefix.is_empty()
            && self.access_key.is_empty()
            && self.secret_key.is_empty()
            && self.keep.is_none()
            && !self.adopt
            && self.addressing.is_none()
    }
}

/// Where a call stands: the files, a folder's segments, a path within it.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsAt {
    pub(crate) handle: u64,
    pub(crate) folder: Vec<String>,
    pub(crate) path: String,
}

#[cfg(feature = "blobs")]
impl Message for BlobsAt {
    const NAME: &'static str = "blobs.At";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.folder = codec::list(r, "folder", codec::str)?,
                3 => message.path = codec::str(r, "path")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.folder.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.folder, codec::write_str);
        }
        if !self.path.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.path);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.folder, |item| 5 + item.len())
            + 1 + 5 + self.path.len()
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.folder.is_empty()
            && self.path.is_empty()
    }
}

/// What a file carries: what serving it needs.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsInfo {
    /// Within the folder the call stood in.
    pub(crate) path: String,
    pub(crate) size: u64,
    /// The SHA-256 of its bytes in hex, quoted.
    pub(crate) etag: String,
    pub(crate) content_type: String,
    /// Unix milliseconds.
    pub(crate) last_modified: i64,
    /// Unix milliseconds.
    pub(crate) expires: Option<i64>,
    pub(crate) meta: Option<BTreeMap<String, String>>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsInfo {
    const NAME: &'static str = "blobs.Info";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.path = codec::str(r, "path")?,
                2 => message.size = codec::uint(r, "size")?,
                3 => message.etag = codec::str(r, "etag")?,
                4 => message.content_type = codec::str(r, "contentType")?,
                5 => message.last_modified = codec::int(r, "lastModified")?,
                6 => message.expires = Some(codec::int(r, "expires")?),
                7 => message.meta = Some(codec::names(r, "meta", codec::str)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.path.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.path);
        }
        if self.size != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.size);
        }
        if !self.etag.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.etag);
        }
        if !self.content_type.is_empty() {
            map.field(out, 4);
            codec::write_str(out, &self.content_type);
        }
        if self.last_modified != 0 {
            map.field(out, 5);
            codec::write_int(out, &self.last_modified);
        }
        if let Some(expires) = &self.expires {
            map.field(out, 6);
            codec::write_int(out, expires);
        }
        if let Some(meta) = &self.meta {
            map.field(out, 7);
            codec::write_names(out, meta, codec::write_str);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.path.len()
            + 10
            + 1 + 5 + self.etag.len()
            + 1 + 5 + self.content_type.len()
            + 10
            + self.expires.map_or(0, |_| 10)
            + self.meta.as_ref().map_or(0, |meta| 1 + codec::names_size(meta, |item| 5 + item.len()))
    }

    fn is_zero(&self) -> bool {
        self.path.is_empty()
            && self.size == 0
            && self.etag.is_empty()
            && self.content_type.is_empty()
            && self.last_modified == 0
            && self.expires.is_none()
            && self.meta.is_none()
    }
}

/// A write of a whole file: a put, or with create a write only where no file
/// is. Its bytes are in the message, or, for an upload, the DATA that follow.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsWrite {
    pub(crate) handle: u64,
    pub(crate) folder: Vec<String>,
    pub(crate) path: String,
    pub(crate) content_type: Option<String>,
    pub(crate) meta: Option<BTreeMap<String, String>>,
    /// The file's own term, from its write. Milliseconds.
    pub(crate) ttl: Option<u64>,
    /// The ETag of the one file it may replace.
    pub(crate) if_match: Option<String>,
    /// The body's length: one longer or shorter is refused.
    pub(crate) size: Option<u64>,
    /// Writes only where no file is.
    pub(crate) create: bool,
    /// A put's whole body; nothing for an upload.
    pub(crate) bytes: Vec<u8>,
    /// A getOrCreate's stream on this connection: the write lands its run, only while that run's claim holds the path and only where no file is, and info is none when it did not.
    pub(crate) fill: Option<u64>,
    /// The id of the path's reservation, which the bytes land in rather than the path: beside size alone, never contentType, meta, ttl, ifMatch, create or fill.
    pub(crate) slot: Option<u64>,
    /// Beside fill, a put's alone: the bytes go to the getOrCreates that waited for the run, as it ends, and are written nowhere; info is what they carry.
    pub(crate) uncached: bool,
}

#[cfg(feature = "blobs")]
impl Message for BlobsWrite {
    const NAME: &'static str = "blobs.Write";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.folder = codec::list(r, "folder", codec::str)?,
                3 => message.path = codec::str(r, "path")?,
                4 => message.content_type = Some(codec::str(r, "contentType")?),
                5 => message.meta = Some(codec::names(r, "meta", codec::str)?),
                6 => message.ttl = Some(codec::uint(r, "ttl")?),
                7 => message.if_match = Some(codec::str(r, "ifMatch")?),
                8 => message.size = Some(codec::uint(r, "size")?),
                9 => message.create = codec::bool(r, "create")?,
                10 => message.bytes = codec::bin(r, "bytes")?,
                11 => message.fill = Some(codec::uint(r, "fill")?),
                12 => message.slot = Some(codec::uint(r, "slot")?),
                13 => message.uncached = codec::bool(r, "uncached")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.folder.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.folder, codec::write_str);
        }
        if !self.path.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.path);
        }
        if let Some(content_type) = &self.content_type {
            map.field(out, 4);
            codec::write_str(out, content_type);
        }
        if let Some(meta) = &self.meta {
            map.field(out, 5);
            codec::write_names(out, meta, codec::write_str);
        }
        if let Some(ttl) = &self.ttl {
            map.field(out, 6);
            codec::write_uint(out, ttl);
        }
        if let Some(if_match) = &self.if_match {
            map.field(out, 7);
            codec::write_str(out, if_match);
        }
        if let Some(size) = &self.size {
            map.field(out, 8);
            codec::write_uint(out, size);
        }
        if self.create {
            map.field(out, 9);
            codec::write_bool(out, &self.create);
        }
        if !self.bytes.is_empty() {
            map.field(out, 10);
            codec::write_bin(out, &self.bytes);
        }
        if let Some(fill) = &self.fill {
            map.field(out, 11);
            codec::write_uint(out, fill);
        }
        if let Some(slot) = &self.slot {
            map.field(out, 12);
            codec::write_uint(out, slot);
        }
        if self.uncached {
            map.field(out, 13);
            codec::write_bool(out, &self.uncached);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.folder, |item| 5 + item.len())
            + 1 + 5 + self.path.len()
            + self.content_type.as_ref().map_or(0, |content_type| 1 + 5 + content_type.len())
            + self.meta.as_ref().map_or(0, |meta| 1 + codec::names_size(meta, |item| 5 + item.len()))
            + self.ttl.map_or(0, |_| 10)
            + self.if_match.as_ref().map_or(0, |if_match| 1 + 5 + if_match.len())
            + self.size.map_or(0, |_| 10)
            + 2
            + 1 + 5 + self.bytes.len()
            + self.fill.map_or(0, |_| 10)
            + self.slot.map_or(0, |_| 10)
            + 2
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.folder.is_empty()
            && self.path.is_empty()
            && self.content_type.is_none()
            && self.meta.is_none()
            && self.ttl.is_none()
            && self.if_match.is_none()
            && self.size.is_none()
            && !self.create
            && self.bytes.is_empty()
            && self.fill.is_none()
            && self.slot.is_none()
            && !self.uncached
    }
}

/// What a write wrote: none when a create found a file there.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsWritten {
    pub(crate) info: Option<BlobsInfo>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsWritten {
    const NAME: &'static str = "blobs.Written";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.info = Some(BlobsInfo::read(r)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(info) = &self.info {
            map.field(out, 1);
            codec::write_message(out, info);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.info.as_ref().map_or(0, |info| 1 + info.size())
    }

    fn is_zero(&self) -> bool {
        self.info.is_none()
    }
}

/// A piece of a file's bytes: an upload's DATA from the client, a read's from
/// the server. A piece of a growing directory's file brings the file's size
/// and time as it was read, so that the reader sees it moved.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsPiece {
    pub(crate) bytes: Vec<u8>,
    pub(crate) size: Option<u64>,
    /// Unix milliseconds.
    pub(crate) last_modified: Option<i64>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsPiece {
    const NAME: &'static str = "blobs.Piece";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.bytes = codec::bin(r, "bytes")?,
                2 => message.size = Some(codec::uint(r, "size")?),
                3 => message.last_modified = Some(codec::int(r, "lastModified")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.bytes.is_empty() {
            map.field(out, 1);
            codec::write_bin(out, &self.bytes);
        }
        if let Some(size) = &self.size {
            map.field(out, 2);
            codec::write_uint(out, size);
        }
        if let Some(last_modified) = &self.last_modified {
            map.field(out, 3);
            codec::write_int(out, last_modified);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.bytes.len()
            + self.size.map_or(0, |_| 10)
            + self.last_modified.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.bytes.is_empty()
            && self.size.is_none()
            && self.last_modified.is_none()
    }
}

/// A get's answer: what the file carries, none when there is no file, and all
/// its bytes when they fit one message; a larger file's are left to blobs.read,
/// so that a read of a range sends no byte before it.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsGot {
    pub(crate) info: Option<BlobsInfo>,
    /// The whole file, or nothing when it is larger.
    pub(crate) bytes: Vec<u8>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsGot {
    const NAME: &'static str = "blobs.Got";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.info = Some(BlobsInfo::read(r)?),
                2 => message.bytes = codec::bin(r, "bytes")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(info) = &self.info {
            map.field(out, 1);
            codec::write_message(out, info);
        }
        if !self.bytes.is_empty() {
            map.field(out, 2);
            codec::write_bin(out, &self.bytes);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.info.as_ref().map_or(0, |info| 1 + info.size())
            + 1 + 5 + self.bytes.len()
    }

    fn is_zero(&self) -> bool {
        self.info.is_none()
            && self.bytes.is_empty()
    }
}

/// A read of a file's bytes, as S3's GET with a range and If-Match: the whole
/// file, checked, its last piece sent once its bytes matched their SHA-256 and a
/// changed byte ending the stream corrupt instead; or a range, not checked.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsRead {
    pub(crate) handle: u64,
    pub(crate) folder: Vec<String>,
    pub(crate) path: String,
    /// The ETag a get gave: another file there, or none, is a conflict.
    pub(crate) if_match: Option<String>,
    /// From the first byte when absent.
    pub(crate) offset: Option<u64>,
    /// To the last byte when absent.
    pub(crate) length: Option<u64>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsRead {
    const NAME: &'static str = "blobs.Read";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.folder = codec::list(r, "folder", codec::str)?,
                3 => message.path = codec::str(r, "path")?,
                4 => message.if_match = Some(codec::str(r, "ifMatch")?),
                5 => message.offset = Some(codec::uint(r, "offset")?),
                6 => message.length = Some(codec::uint(r, "length")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.folder.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.folder, codec::write_str);
        }
        if !self.path.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.path);
        }
        if let Some(if_match) = &self.if_match {
            map.field(out, 4);
            codec::write_str(out, if_match);
        }
        if let Some(offset) = &self.offset {
            map.field(out, 5);
            codec::write_uint(out, offset);
        }
        if let Some(length) = &self.length {
            map.field(out, 6);
            codec::write_uint(out, length);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.folder, |item| 5 + item.len())
            + 1 + 5 + self.path.len()
            + self.if_match.as_ref().map_or(0, |if_match| 1 + 5 + if_match.len())
            + self.offset.map_or(0, |_| 10)
            + self.length.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.folder.is_empty()
            && self.path.is_empty()
            && self.if_match.is_none()
            && self.offset.is_none()
            && self.length.is_none()
    }
}

#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsHead {
    pub(crate) info: Option<BlobsInfo>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsHead {
    const NAME: &'static str = "blobs.Head";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.info = Some(BlobsInfo::read(r)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(info) = &self.info {
            map.field(out, 1);
            codec::write_message(out, info);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.info.as_ref().map_or(0, |info| 1 + info.size())
    }

    fn is_zero(&self) -> bool {
        self.info.is_none()
    }
}

#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsDelete {
    pub(crate) handle: u64,
    pub(crate) folder: Vec<String>,
    pub(crate) path: String,
    pub(crate) if_match: Option<String>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsDelete {
    const NAME: &'static str = "blobs.Delete";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.folder = codec::list(r, "folder", codec::str)?,
                3 => message.path = codec::str(r, "path")?,
                4 => message.if_match = Some(codec::str(r, "ifMatch")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.folder.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.folder, codec::write_str);
        }
        if !self.path.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.path);
        }
        if let Some(if_match) = &self.if_match {
            map.field(out, 4);
            codec::write_str(out, if_match);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.folder, |item| 5 + item.len())
            + 1 + 5 + self.path.len()
            + self.if_match.as_ref().map_or(0, |if_match| 1 + 5 + if_match.len())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.folder.is_empty()
            && self.path.is_empty()
            && self.if_match.is_none()
    }
}

/// A copy or a rename: from a path to another of the same folder. A file at
/// to is a conflict, unless ifMatch names the version to replace.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsMove {
    pub(crate) handle: u64,
    pub(crate) folder: Vec<String>,
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) if_match: Option<String>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsMove {
    const NAME: &'static str = "blobs.Move";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.folder = codec::list(r, "folder", codec::str)?,
                3 => message.from = codec::str(r, "from")?,
                4 => message.to = codec::str(r, "to")?,
                5 => message.if_match = Some(codec::str(r, "ifMatch")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.folder.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.folder, codec::write_str);
        }
        if !self.from.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.from);
        }
        if !self.to.is_empty() {
            map.field(out, 4);
            codec::write_str(out, &self.to);
        }
        if let Some(if_match) = &self.if_match {
            map.field(out, 5);
            codec::write_str(out, if_match);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.folder, |item| 5 + item.len())
            + 1 + 5 + self.from.len()
            + 1 + 5 + self.to.len()
            + self.if_match.as_ref().map_or(0, |if_match| 1 + 5 + if_match.len())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.folder.is_empty()
            && self.from.is_empty()
            && self.to.is_empty()
            && self.if_match.is_none()
    }
}

#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsExpire {
    pub(crate) handle: u64,
    pub(crate) folder: Vec<String>,
    pub(crate) path: String,
    /// Milliseconds.
    pub(crate) after: u64,
}

#[cfg(feature = "blobs")]
impl Message for BlobsExpire {
    const NAME: &'static str = "blobs.Expire";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.folder = codec::list(r, "folder", codec::str)?,
                3 => message.path = codec::str(r, "path")?,
                4 => message.after = codec::uint(r, "after")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.folder.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.folder, codec::write_str);
        }
        if !self.path.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.path);
        }
        if self.after != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.after);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.folder, |item| 5 + item.len())
            + 1 + 5 + self.path.len()
            + 10
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.folder.is_empty()
            && self.path.is_empty()
            && self.after == 0
    }
}

#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsFound {
    pub(crate) found: bool,
}

#[cfg(feature = "blobs")]
impl Message for BlobsFound {
    const NAME: &'static str = "blobs.Found";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.found = codec::bool(r, "found")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.found {
            map.field(out, 1);
            codec::write_bool(out, &self.found);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
    }

    fn is_zero(&self) -> bool {
        !self.found
    }
}

/// A page of a folder's files, in the byte order of their paths.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsList {
    pub(crate) handle: u64,
    pub(crate) folder: Vec<String>,
    /// Text within the folder.
    pub(crate) prefix: String,
    /// A page's next.
    pub(crate) after: Option<String>,
    /// 1000 at most, and when absent.
    pub(crate) limit: Option<u64>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsList {
    const NAME: &'static str = "blobs.List";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.folder = codec::list(r, "folder", codec::str)?,
                3 => message.prefix = codec::str(r, "prefix")?,
                4 => message.after = Some(codec::str(r, "after")?),
                5 => message.limit = Some(codec::uint(r, "limit")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.folder.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.folder, codec::write_str);
        }
        if !self.prefix.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.prefix);
        }
        if let Some(after) = &self.after {
            map.field(out, 4);
            codec::write_str(out, after);
        }
        if let Some(limit) = &self.limit {
            map.field(out, 5);
            codec::write_uint(out, limit);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.folder, |item| 5 + item.len())
            + 1 + 5 + self.prefix.len()
            + self.after.as_ref().map_or(0, |after| 1 + 5 + after.len())
            + self.limit.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.folder.is_empty()
            && self.prefix.is_empty()
            && self.after.is_none()
            && self.limit.is_none()
    }
}

#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsPage {
    pub(crate) files: Vec<BlobsInfo>,
    pub(crate) next: Option<String>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsPage {
    const NAME: &'static str = "blobs.Page";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.files = codec::list(r, "files", codec::message::<BlobsInfo>)?,
                2 => message.next = Some(codec::str(r, "next")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.files.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.files, codec::write_message);
        }
        if let Some(next) = &self.next {
            map.field(out, 2);
            codec::write_str(out, next);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.files, codec::message_size)
            + self.next.as_ref().map_or(0, |next| 1 + 5 + next.len())
    }

    fn is_zero(&self) -> bool {
        self.files.is_empty()
            && self.next.is_none()
    }
}

#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsFolder {
    pub(crate) handle: u64,
    pub(crate) folder: Vec<String>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsFolder {
    const NAME: &'static str = "blobs.Folder";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.folder = codec::list(r, "folder", codec::str)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.folder.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.folder, codec::write_str);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.folder, |item| 5 + item.len())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.folder.is_empty()
    }
}

#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsUsage {
    pub(crate) count: u64,
    pub(crate) size: u64,
    /// The set's ceiling, none when it keeps none.
    pub(crate) max_size: Option<u64>,
    /// The files the ceiling removed since the store opened.
    pub(crate) evictions: u64,
    /// The bytes held for files to come, which count toward the ceilings beside size.
    pub(crate) reserved: u64,
}

#[cfg(feature = "blobs")]
impl Message for BlobsUsage {
    const NAME: &'static str = "blobs.Usage";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.count = codec::uint(r, "count")?,
                2 => message.size = codec::uint(r, "size")?,
                3 => message.max_size = Some(codec::uint(r, "maxSize")?),
                4 => message.evictions = codec::uint(r, "evictions")?,
                5 => message.reserved = codec::uint(r, "reserved")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.count != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.count);
        }
        if self.size != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.size);
        }
        if let Some(max_size) = &self.max_size {
            map.field(out, 3);
            codec::write_uint(out, max_size);
        }
        if self.evictions != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.evictions);
        }
        if self.reserved != 0 {
            map.field(out, 5);
            codec::write_uint(out, &self.reserved);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
            + self.max_size.map_or(0, |_| 10)
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.count == 0
            && self.size == 0
            && self.max_size.is_none()
            && self.evictions == 0
            && self.reserved == 0
    }
}

/// Holds the place of a file before its bytes come: its size counts toward the
/// set's ceiling and the folder's bound from the answer on, until a commit, a
/// cancel or a clear ends it or its hold runs out.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsReserve {
    pub(crate) handle: u64,
    pub(crate) folder: Vec<String>,
    /// One that holds a live reservation is a conflict.
    pub(crate) path: String,
    /// What its body is exactly.
    pub(crate) size: u64,
    /// How long the place is held. Milliseconds.
    pub(crate) hold: u64,
    pub(crate) content_type: Option<String>,
    pub(crate) meta: Option<BTreeMap<String, String>>,
    /// The file's own term, from its commit. Milliseconds.
    pub(crate) ttl: Option<u64>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsReserve {
    const NAME: &'static str = "blobs.Reserve";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.folder = codec::list(r, "folder", codec::str)?,
                3 => message.path = codec::str(r, "path")?,
                4 => message.size = codec::uint(r, "size")?,
                5 => message.hold = codec::uint(r, "hold")?,
                6 => message.content_type = Some(codec::str(r, "contentType")?),
                7 => message.meta = Some(codec::names(r, "meta", codec::str)?),
                8 => message.ttl = Some(codec::uint(r, "ttl")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.folder.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.folder, codec::write_str);
        }
        if !self.path.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.path);
        }
        if self.size != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.size);
        }
        if self.hold != 0 {
            map.field(out, 5);
            codec::write_uint(out, &self.hold);
        }
        if let Some(content_type) = &self.content_type {
            map.field(out, 6);
            codec::write_str(out, content_type);
        }
        if let Some(meta) = &self.meta {
            map.field(out, 7);
            codec::write_names(out, meta, codec::write_str);
        }
        if let Some(ttl) = &self.ttl {
            map.field(out, 8);
            codec::write_uint(out, ttl);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.folder, |item| 5 + item.len())
            + 1 + 5 + self.path.len()
            + 10
            + 10
            + self.content_type.as_ref().map_or(0, |content_type| 1 + 5 + content_type.len())
            + self.meta.as_ref().map_or(0, |meta| 1 + codec::names_size(meta, |item| 5 + item.len()))
            + self.ttl.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.folder.is_empty()
            && self.path.is_empty()
            && self.size == 0
            && self.hold == 0
            && self.content_type.is_none()
            && self.meta.is_none()
            && self.ttl.is_none()
    }
}

/// A place held: what its commit publishes once its bytes landed, by a
/// blobs.put or a blobs.upload whose slot names its id.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsSlot {
    /// Within the folder the call stood in.
    pub(crate) path: String,
    pub(crate) id: u64,
    pub(crate) size: u64,
    pub(crate) content_type: String,
    pub(crate) meta: Option<BTreeMap<String, String>>,
    /// When its hold runs out. Unix milliseconds.
    pub(crate) expires: i64,
}

#[cfg(feature = "blobs")]
impl Message for BlobsSlot {
    const NAME: &'static str = "blobs.Slot";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.path = codec::str(r, "path")?,
                2 => message.id = codec::uint(r, "id")?,
                3 => message.size = codec::uint(r, "size")?,
                4 => message.content_type = codec::str(r, "contentType")?,
                5 => message.meta = Some(codec::names(r, "meta", codec::str)?),
                6 => message.expires = codec::int(r, "expires")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.path.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.path);
        }
        if self.id != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.id);
        }
        if self.size != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.size);
        }
        if !self.content_type.is_empty() {
            map.field(out, 4);
            codec::write_str(out, &self.content_type);
        }
        if let Some(meta) = &self.meta {
            map.field(out, 5);
            codec::write_names(out, meta, codec::write_str);
        }
        if self.expires != 0 {
            map.field(out, 6);
            codec::write_int(out, &self.expires);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.path.len()
            + 10
            + 10
            + 1 + 5 + self.content_type.len()
            + self.meta.as_ref().map_or(0, |meta| 1 + codec::names_size(meta, |item| 5 + item.len()))
            + 10
    }

    fn is_zero(&self) -> bool {
        self.path.is_empty()
            && self.id == 0
            && self.size == 0
            && self.content_type.is_empty()
            && self.meta.is_none()
            && self.expires == 0
    }
}

#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsSlotFound {
    pub(crate) slot: Option<BlobsSlot>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsSlotFound {
    const NAME: &'static str = "blobs.SlotFound";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.slot = Some(BlobsSlot::read(r)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(slot) = &self.slot {
            map.field(out, 1);
            codec::write_message(out, slot);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.slot.as_ref().map_or(0, |slot| 1 + slot.size())
    }

    fn is_zero(&self) -> bool {
        self.slot.is_none()
    }
}

#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsSlotAt {
    pub(crate) handle: u64,
    pub(crate) folder: Vec<String>,
    pub(crate) path: String,
    pub(crate) id: u64,
}

#[cfg(feature = "blobs")]
impl Message for BlobsSlotAt {
    const NAME: &'static str = "blobs.SlotAt";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.folder = codec::list(r, "folder", codec::str)?,
                3 => message.path = codec::str(r, "path")?,
                4 => message.id = codec::uint(r, "id")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.folder.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.folder, codec::write_str);
        }
        if !self.path.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.path);
        }
        if self.id != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.id);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.folder, |item| 5 + item.len())
            + 1 + 5 + self.path.len()
            + 10
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.folder.is_empty()
            && self.path.is_empty()
            && self.id == 0
    }
}

/// An address that reads a file from its set's bucket, whoever has it.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsLink {
    pub(crate) handle: u64,
    pub(crate) folder: Vec<String>,
    pub(crate) path: String,
    /// 7 days at most. Milliseconds.
    pub(crate) ttl: u64,
    /// What a browser saves the file as, rather than show it.
    pub(crate) download: Option<String>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsLink {
    const NAME: &'static str = "blobs.Link";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.folder = codec::list(r, "folder", codec::str)?,
                3 => message.path = codec::str(r, "path")?,
                4 => message.ttl = codec::uint(r, "ttl")?,
                5 => message.download = Some(codec::str(r, "download")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.folder.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.folder, codec::write_str);
        }
        if !self.path.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.path);
        }
        if self.ttl != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.ttl);
        }
        if let Some(download) = &self.download {
            map.field(out, 5);
            codec::write_str(out, download);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.folder, |item| 5 + item.len())
            + 1 + 5 + self.path.len()
            + 10
            + self.download.as_ref().map_or(0, |download| 1 + 5 + download.len())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.folder.is_empty()
            && self.path.is_empty()
            && self.ttl == 0
            && self.download.is_none()
    }
}

#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsLinked {
    /// None when no file is there; a slot's always is.
    pub(crate) url: Option<String>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsLinked {
    const NAME: &'static str = "blobs.Linked";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.url = Some(codec::str(r, "url")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(url) = &self.url {
            map.field(out, 1);
            codec::write_str(out, url);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.url.as_ref().map_or(0, |url| 1 + 5 + url.len())
    }

    fn is_zero(&self) -> bool {
        self.url.is_none()
    }
}

/// A change of a set's ceiling, which every handle follows from its commit:
/// a lower one evicts at once, and one the set keeps already writes nothing.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsSetMaxSize {
    pub(crate) handle: u64,
    /// None removes the ceiling.
    pub(crate) max_size: Option<u64>,
    /// Evict or refuse; what the set does now when absent.
    pub(crate) when_full: Option<String>,
    /// Changes it only while the set keeps this ceiling: another is a conflict.
    pub(crate) if_current: Option<u64>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsSetMaxSize {
    const NAME: &'static str = "blobs.SetMaxSize";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.max_size = Some(codec::uint(r, "maxSize")?),
                3 => message.when_full = Some(codec::str(r, "whenFull")?),
                4 => message.if_current = Some(codec::uint(r, "ifCurrent")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if let Some(max_size) = &self.max_size {
            map.field(out, 2);
            codec::write_uint(out, max_size);
        }
        if let Some(when_full) = &self.when_full {
            map.field(out, 3);
            codec::write_str(out, when_full);
        }
        if let Some(if_current) = &self.if_current {
            map.field(out, 4);
            codec::write_uint(out, if_current);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + self.max_size.map_or(0, |_| 10)
            + self.when_full.as_ref().map_or(0, |when_full| 1 + 5 + when_full.len())
            + self.if_current.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.max_size.is_none()
            && self.when_full.is_none()
            && self.if_current.is_none()
    }
}

/// Removes files in the eviction's order until the set holds at most to
/// bytes, a batch of 10,000 a commit; a refusing set is invalid.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsTrim {
    pub(crate) handle: u64,
    pub(crate) to: u64,
}

#[cfg(feature = "blobs")]
impl Message for BlobsTrim {
    const NAME: &'static str = "blobs.Trim";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.to = codec::uint(r, "to")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if self.to != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.to);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.to == 0
    }
}

#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsTrimmed {
    pub(crate) evictions: u64,
    /// The files' sizes, as usage counts them.
    pub(crate) freed: u64,
}

#[cfg(feature = "blobs")]
impl Message for BlobsTrimmed {
    const NAME: &'static str = "blobs.Trimmed";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.evictions = codec::uint(r, "evictions")?,
                2 => message.freed = codec::uint(r, "freed")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.evictions != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.evictions);
        }
        if self.freed != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.freed);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.evictions == 0
            && self.freed == 0
    }
}

/// Opens a directory by name: a folder of the server's machine, which the
/// store lists and reads and never writes. Its handle takes get, head, list,
/// usage and read as a set of files' does, each answered from the list the
/// last scan wrote but a get's and a read's bytes, which come from the disk;
/// every call that writes a file is invalid. A connection that came with a
/// token names no path: it opens the directory the server was given under the
/// name, and one the server was not given is invalid.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsDirectory {
    /// [a-z0-9][a-z0-9_-]{0,63}, never a set of files' name too.
    pub(crate) name: String,
    /// The folder on the server's machine; the server's own when absent.
    pub(crate) path: Option<String>,
    /// A scan on the store's background work, a period apart. Milliseconds.
    pub(crate) every: Option<u64>,
    /// Names a scan passes over, * for any run of a name's characters.
    pub(crate) ignore: Vec<String>,
    /// A read holds to no version and goes up to the size now.
    pub(crate) growing: bool,
}

#[cfg(feature = "blobs")]
impl Message for BlobsDirectory {
    const NAME: &'static str = "blobs.Directory";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.path = Some(codec::str(r, "path")?),
                3 => message.every = Some(codec::uint(r, "every")?),
                4 => message.ignore = codec::list(r, "ignore", codec::str)?,
                5 => message.growing = codec::bool(r, "growing")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if let Some(path) = &self.path {
            map.field(out, 2);
            codec::write_str(out, path);
        }
        if let Some(every) = &self.every {
            map.field(out, 3);
            codec::write_uint(out, every);
        }
        if !self.ignore.is_empty() {
            map.field(out, 4);
            codec::write_list(out, &self.ignore, codec::write_str);
        }
        if self.growing {
            map.field(out, 5);
            codec::write_bool(out, &self.growing);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + self.path.as_ref().map_or(0, |path| 1 + 5 + path.len())
            + self.every.map_or(0, |_| 10)
            + 1 + codec::list_size(&self.ignore, |item| 5 + item.len())
            + 2
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.path.is_none()
            && self.every.is_none()
            && self.ignore.is_empty()
            && !self.growing
    }
}

/// What a scan found, and what the list holds once it ended.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsScanned {
    pub(crate) added: u64,
    pub(crate) changed: u64,
    pub(crate) removed: u64,
    /// What it met and could not list: a link, a folder it cannot read, another disk.
    pub(crate) skipped: u64,
    pub(crate) count: u64,
    pub(crate) size: u64,
}

#[cfg(feature = "blobs")]
impl Message for BlobsScanned {
    const NAME: &'static str = "blobs.Scanned";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.added = codec::uint(r, "added")?,
                2 => message.changed = codec::uint(r, "changed")?,
                3 => message.removed = codec::uint(r, "removed")?,
                4 => message.skipped = codec::uint(r, "skipped")?,
                5 => message.count = codec::uint(r, "count")?,
                6 => message.size = codec::uint(r, "size")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.added != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.added);
        }
        if self.changed != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.changed);
        }
        if self.removed != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.removed);
        }
        if self.skipped != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.skipped);
        }
        if self.count != 0 {
            map.field(out, 5);
            codec::write_uint(out, &self.count);
        }
        if self.size != 0 {
            map.field(out, 6);
            codec::write_uint(out, &self.size);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
            + 10
            + 10
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.added == 0
            && self.changed == 0
            && self.removed == 0
            && self.skipped == 0
            && self.count == 0
            && self.size == 0
    }
}

/// The changes of a directory past a cursor, from the first file it listed
/// when absent.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsSince {
    pub(crate) handle: u64,
    /// A page's next.
    pub(crate) after: Option<String>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsSince {
    const NAME: &'static str = "blobs.Since";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.after = Some(codec::str(r, "after")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if let Some(after) = &self.after {
            map.field(out, 2);
            codec::write_str(out, after);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + self.after.as_ref().map_or(0, |after| 1 + 5 + after.len())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.after.is_none()
    }
}

#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsChange {
    /// The whole path in the directory.
    pub(crate) path: String,
    /// Added, changed or removed.
    pub(crate) change: String,
    /// None once removed.
    pub(crate) info: Option<BlobsInfo>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsChange {
    const NAME: &'static str = "blobs.Change";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.path = codec::str(r, "path")?,
                2 => message.change = codec::str(r, "change")?,
                3 => message.info = Some(BlobsInfo::read(r)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.path.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.path);
        }
        if !self.change.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.change);
        }
        if let Some(info) = &self.info {
            map.field(out, 3);
            codec::write_message(out, info);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.path.len()
            + 1 + 5 + self.change.len()
            + self.info.as_ref().map_or(0, |info| 1 + info.size())
    }

    fn is_zero(&self) -> bool {
        self.path.is_empty()
            && self.change.is_empty()
            && self.info.is_none()
    }
}

/// A page of changes in the order the scans wrote them, 1000 at most; next is
/// always there, with no items the cursor to ask from after the next scan.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsChanges {
    pub(crate) items: Vec<BlobsChange>,
    pub(crate) next: String,
}

#[cfg(feature = "blobs")]
impl Message for BlobsChanges {
    const NAME: &'static str = "blobs.Changes";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.items = codec::list(r, "items", codec::message::<BlobsChange>)?,
                2 => message.next = codec::str(r, "next")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.items.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.items, codec::write_message);
        }
        if !self.next.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.next);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.items, codec::message_size)
            + 1 + 5 + self.next.len()
    }

    fn is_zero(&self) -> bool {
        self.items.is_empty()
            && self.next.is_empty()
    }
}

/// A getOrCreate of a path: the file there, or the run of the function that
/// makes it, handed to the client while no other run holds the path's claim.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsClaim {
    pub(crate) handle: u64,
    pub(crate) folder: Vec<String>,
    pub(crate) path: String,
    /// How long the run holds the path; 10 minutes when absent. Milliseconds.
    pub(crate) timeout: Option<u64>,
    /// The JSON the file is made from: a file made from another, or from nothing the server knows, is made again.
    pub(crate) input: Option<Vec<u8>>,
    /// Answers a file made from another input at once, stale; never without input.
    pub(crate) serve_stale: bool,
    /// How long the run's failure answers the getOrCreates of its input, which build nothing until then. Milliseconds.
    pub(crate) backoff: Option<u64>,
}

#[cfg(feature = "blobs")]
impl Message for BlobsClaim {
    const NAME: &'static str = "blobs.Claim";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.folder = codec::list(r, "folder", codec::str)?,
                3 => message.path = codec::str(r, "path")?,
                4 => message.timeout = Some(codec::uint(r, "timeout")?),
                5 => message.input = Some(codec::bin(r, "input")?),
                6 => message.serve_stale = codec::bool(r, "serveStale")?,
                7 => message.backoff = Some(codec::uint(r, "backoff")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.folder.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.folder, codec::write_str);
        }
        if !self.path.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.path);
        }
        if let Some(timeout) = &self.timeout {
            map.field(out, 4);
            codec::write_uint(out, timeout);
        }
        if let Some(input) = &self.input {
            map.field(out, 5);
            codec::write_bin(out, input);
        }
        if self.serve_stale {
            map.field(out, 6);
            codec::write_bool(out, &self.serve_stale);
        }
        if let Some(backoff) = &self.backoff {
            map.field(out, 7);
            codec::write_uint(out, backoff);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.folder, |item| 5 + item.len())
            + 1 + 5 + self.path.len()
            + self.timeout.map_or(0, |_| 10)
            + self.input.as_ref().map_or(0, |input| 1 + 5 + input.len())
            + 2
            + self.backoff.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.folder.is_empty()
            && self.path.is_empty()
            && self.timeout.is_none()
            && self.input.is_none()
            && !self.serve_stale
            && self.backoff.is_none()
    }
}

/// A getOrCreate's answer. As the server's RESPONSE·END: the file at the path,
/// its bytes when they fit one message, as a get's. As the RESPONSE alone:
/// the run is the client's, which writes its function's result with a put or
/// an upload whose fill names this stream, then sends a blobs.Filled as its
/// last DATA, with the failure when the function or the write failed, which
/// every call that waited for the run then gets. The server's DATA·END,
/// empty, follows.
#[cfg(feature = "blobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlobsFilled {
    pub(crate) info: Option<BlobsInfo>,
    pub(crate) bytes: Vec<u8>,
    pub(crate) failure: Option<Failure>,
    /// The file was made from another input, and a new one is to be made.
    pub(crate) stale: bool,
    /// The client makes the new one in the background.
    pub(crate) refresh: bool,
}

#[cfg(feature = "blobs")]
impl Message for BlobsFilled {
    const NAME: &'static str = "blobs.Filled";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.info = Some(BlobsInfo::read(r)?),
                2 => message.bytes = codec::bin(r, "bytes")?,
                3 => message.failure = Some(Failure::read(r)?),
                4 => message.stale = codec::bool(r, "stale")?,
                5 => message.refresh = codec::bool(r, "refresh")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(info) = &self.info {
            map.field(out, 1);
            codec::write_message(out, info);
        }
        if !self.bytes.is_empty() {
            map.field(out, 2);
            codec::write_bin(out, &self.bytes);
        }
        if let Some(failure) = &self.failure {
            map.field(out, 3);
            codec::write_message(out, failure);
        }
        if self.stale {
            map.field(out, 4);
            codec::write_bool(out, &self.stale);
        }
        if self.refresh {
            map.field(out, 5);
            codec::write_bool(out, &self.refresh);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.info.as_ref().map_or(0, |info| 1 + info.size())
            + 1 + 5 + self.bytes.len()
            + self.failure.as_ref().map_or(0, |failure| 1 + failure.size())
            + 2
            + 2
    }

    fn is_zero(&self) -> bool {
        self.info.is_none()
            && self.bytes.is_empty()
            && self.failure.is_none()
            && !self.stale
            && !self.refresh
    }
}

/// A message published on a channel's branch, as docs/channels/README.md has
/// it: every subscription listening there now receives it.
#[cfg(feature = "channels")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ChannelsPublish {
    /// [a-z0-9][a-z0-9_-]{0,63}.
    pub(crate) name: String,
    /// The branch's owners, 1 KiB together at most.
    pub(crate) under: Vec<String>,
    /// The message, 1 MiB at most.
    pub(crate) value: String,
}

#[cfg(feature = "channels")]
impl Message for ChannelsPublish {
    const NAME: &'static str = "channels.Publish";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.under = codec::list(r, "under", codec::str)?,
                3 => message.value = codec::str(r, "value")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.under.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.under, codec::write_str);
        }
        if !self.value.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.value);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + codec::list_size(&self.under, |item| 5 + item.len())
            + 1 + 5 + self.value.len()
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.under.is_empty()
            && self.value.is_empty()
    }
}

/// A subscription of a branch, or of it and every branch below it.
#[cfg(feature = "channels")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ChannelsSubscribe {
    pub(crate) name: String,
    pub(crate) under: Vec<String>,
    pub(crate) recursive: bool,
}

#[cfg(feature = "channels")]
impl Message for ChannelsSubscribe {
    const NAME: &'static str = "channels.Subscribe";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.under = codec::list(r, "under", codec::str)?,
                3 => message.recursive = codec::bool(r, "recursive")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.under.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.under, codec::write_str);
        }
        if self.recursive {
            map.field(out, 3);
            codec::write_bool(out, &self.recursive);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + codec::list_size(&self.under, |item| 5 + item.len())
            + 2
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.under.is_empty()
            && !self.recursive
    }
}

/// What a subscription receives at once: how many it missed since its last
/// batch, then messages in the order they were released.
#[cfg(feature = "channels")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ChannelsBatch {
    /// Lost because it fell behind its branch's log.
    pub(crate) missed: u64,
    pub(crate) messages: Vec<ChannelsMessage>,
}

#[cfg(feature = "channels")]
impl Message for ChannelsBatch {
    const NAME: &'static str = "channels.Batch";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.missed = codec::uint(r, "missed")?,
                2 => message.messages = codec::list(r, "messages", codec::message::<ChannelsMessage>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.missed != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.missed);
        }
        if !self.messages.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.messages, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.messages, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.missed == 0
            && self.messages.is_empty()
    }
}

/// A channel's branch, for a count of who listens there.
#[cfg(feature = "channels")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ChannelsBranch {
    pub(crate) name: String,
    pub(crate) under: Vec<String>,
}

#[cfg(feature = "channels")]
impl Message for ChannelsBranch {
    const NAME: &'static str = "channels.Branch";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.under = codec::list(r, "under", codec::str)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.under.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.under, codec::write_str);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + codec::list_size(&self.under, |item| 5 + item.len())
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.under.is_empty()
    }
}

/// How many subscriptions a message published on a branch now would reach.
#[cfg(feature = "channels")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ChannelsCount {
    pub(crate) subscribers: u64,
}

#[cfg(feature = "channels")]
impl Message for ChannelsCount {
    const NAME: &'static str = "channels.Count";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.subscribers = codec::uint(r, "subscribers")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.subscribers != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.subscribers);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
    }

    fn is_zero(&self) -> bool {
        self.subscribers == 0
    }
}

#[cfg(feature = "channels")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ChannelsMessage {
    /// The branch it was published under.
    pub(crate) under: Vec<String>,
    pub(crate) value: String,
}

#[cfg(feature = "channels")]
impl Message for ChannelsMessage {
    const NAME: &'static str = "channels.Message";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.under = codec::list(r, "under", codec::str)?,
                2 => message.value = codec::str(r, "value")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.under.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.under, codec::write_str);
        }
        if !self.value.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.value);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.under, |item| 5 + item.len())
            + 1 + 5 + self.value.len()
    }

    fn is_zero(&self) -> bool {
        self.under.is_empty()
            && self.value.is_empty()
    }
}

/// A config a program opens: its declaration and its layers as data, as
/// docs/config/README.md has them, with what the program read itself, a file's
/// text and its variables, since those belong to it and not to the server.
#[cfg(feature = "config")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ConfigOpen {
    /// [a-z0-9][a-z0-9_-]{0,63}.
    pub(crate) name: String,
    /// Each setting's kind, rules, default and marks.
    pub(crate) declaration: String,
    /// Objects, files and the environment, in the order written.
    pub(crate) layers: String,
    /// A kept change that no longer fits refuses the open.
    pub(crate) strict: bool,
    /// As kv.db keeps it, for a command: the last declaration a program opened it with,.
    pub(crate) kept: bool,
}

#[cfg(feature = "config")]
impl Message for ConfigOpen {
    const NAME: &'static str = "config.Open";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.declaration = codec::str(r, "declaration")?,
                3 => message.layers = codec::str(r, "layers")?,
                4 => message.strict = codec::bool(r, "strict")?,
                5 => message.kept = codec::bool(r, "kept")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.declaration.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.declaration);
        }
        if !self.layers.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.layers);
        }
        if self.strict {
            map.field(out, 4);
            codec::write_bool(out, &self.strict);
        }
        if self.kept {
            map.field(out, 5);
            codec::write_bool(out, &self.kept);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + 5 + self.declaration.len()
            + 1 + 5 + self.layers.len()
            + 2
            + 2
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.declaration.is_empty()
            && self.layers.is_empty()
            && !self.strict
            && !self.kept
    }
}

/// A config's value at a version of its changes, and where each setting's
/// value came from.
#[cfg(feature = "config")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ConfigValue {
    pub(crate) handle: u64,
    pub(crate) version: i64,
    /// The settings, each span its milliseconds, each secret its text.
    pub(crate) value: String,
    pub(crate) lines: Vec<ConfigLine>,
    /// What was read and not used, each with why.
    pub(crate) notes: Vec<String>,
    /// The notes among them of variables that name no setting, which the SDK that.
    pub(crate) unknown: Vec<String>,
}

#[cfg(feature = "config")]
impl Message for ConfigValue {
    const NAME: &'static str = "config.Value";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.version = codec::int(r, "version")?,
                3 => message.value = codec::str(r, "value")?,
                4 => message.lines = codec::list(r, "lines", codec::message::<ConfigLine>)?,
                5 => message.notes = codec::list(r, "notes", codec::str)?,
                6 => message.unknown = codec::list(r, "unknown", codec::str)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if self.version != 0 {
            map.field(out, 2);
            codec::write_int(out, &self.version);
        }
        if !self.value.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.value);
        }
        if !self.lines.is_empty() {
            map.field(out, 4);
            codec::write_list(out, &self.lines, codec::write_message);
        }
        if !self.notes.is_empty() {
            map.field(out, 5);
            codec::write_list(out, &self.notes, codec::write_str);
        }
        if !self.unknown.is_empty() {
            map.field(out, 6);
            codec::write_list(out, &self.unknown, codec::write_str);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
            + 1 + 5 + self.value.len()
            + 1 + codec::list_size(&self.lines, codec::message_size)
            + 1 + codec::list_size(&self.notes, |item| 5 + item.len())
            + 1 + codec::list_size(&self.unknown, |item| 5 + item.len())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.version == 0
            && self.value.is_empty()
            && self.lines.is_empty()
            && self.notes.is_empty()
            && self.unknown.is_empty()
    }
}

/// A setting's line of explain.
#[cfg(feature = "config")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ConfigLine {
    pub(crate) path: String,
    /// As JSON, a span spelled, a secret as ***.
    pub(crate) value: String,
    pub(crate) from: String,
    /// The values it went over, newest first.
    pub(crate) over: Vec<String>,
    /// Every value it was given, newest first: its own, then the ones it went over.
    pub(crate) given: Vec<ConfigGiven>,
}

#[cfg(feature = "config")]
impl Message for ConfigLine {
    const NAME: &'static str = "config.Line";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.path = codec::str(r, "path")?,
                2 => message.value = codec::str(r, "value")?,
                3 => message.from = codec::str(r, "from")?,
                4 => message.over = codec::list(r, "over", codec::str)?,
                5 => message.given = codec::list(r, "given", codec::message::<ConfigGiven>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.path.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.path);
        }
        if !self.value.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.value);
        }
        if !self.from.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.from);
        }
        if !self.over.is_empty() {
            map.field(out, 4);
            codec::write_list(out, &self.over, codec::write_str);
        }
        if !self.given.is_empty() {
            map.field(out, 5);
            codec::write_list(out, &self.given, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.path.len()
            + 1 + 5 + self.value.len()
            + 1 + 5 + self.from.len()
            + 1 + codec::list_size(&self.over, |item| 5 + item.len())
            + 1 + codec::list_size(&self.given, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.path.is_empty()
            && self.value.is_empty()
            && self.from.is_empty()
            && self.over.is_empty()
            && self.given.is_empty()
    }
}

/// A value a setting was given, and where it came from.
#[cfg(feature = "config")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ConfigGiven {
    /// As JSON, a span spelled, a secret as ***.
    pub(crate) value: String,
    pub(crate) from: ConfigOrigin,
}

#[cfg(feature = "config")]
impl Message for ConfigGiven {
    const NAME: &'static str = "config.Given";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.value = codec::str(r, "value")?,
                2 => message.from = ConfigOrigin::read(r)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.value.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.value);
        }
        if !self.from.is_zero() {
            map.field(out, 2);
            codec::write_message(out, &self.from);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.value.len()
            + 1 + self.from.size()
    }

    fn is_zero(&self) -> bool {
        self.value.is_empty()
            && self.from.is_zero()
    }
}

/// Where a value came from: its kind, and only the fields that kind names.
#[cfg(feature = "config")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ConfigOrigin {
    /// Declaration, layer, file, env or change.
    pub(crate) kind: String,
    /// A layer's place in the list, the declaration 1.
    pub(crate) place: Option<u64>,
    /// A file's path.
    pub(crate) path: Option<String>,
    /// An env's variable.
    pub(crate) variable: Option<String>,
    /// The .env file that set the variable.
    pub(crate) dotenv: Option<String>,
    /// The file a NAME_FILE variable named.
    pub(crate) file: Option<String>,
    /// A change's version.
    pub(crate) version: Option<i64>,
    /// When a change was made. Unix milliseconds.
    pub(crate) at: Option<i64>,
}

#[cfg(feature = "config")]
impl Message for ConfigOrigin {
    const NAME: &'static str = "config.Origin";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.kind = codec::str(r, "kind")?,
                2 => message.place = Some(codec::uint(r, "place")?),
                3 => message.path = Some(codec::str(r, "path")?),
                4 => message.variable = Some(codec::str(r, "variable")?),
                5 => message.dotenv = Some(codec::str(r, "dotenv")?),
                6 => message.file = Some(codec::str(r, "file")?),
                7 => message.version = Some(codec::int(r, "version")?),
                8 => message.at = Some(codec::int(r, "at")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.kind.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.kind);
        }
        if let Some(place) = &self.place {
            map.field(out, 2);
            codec::write_uint(out, place);
        }
        if let Some(path) = &self.path {
            map.field(out, 3);
            codec::write_str(out, path);
        }
        if let Some(variable) = &self.variable {
            map.field(out, 4);
            codec::write_str(out, variable);
        }
        if let Some(dotenv) = &self.dotenv {
            map.field(out, 5);
            codec::write_str(out, dotenv);
        }
        if let Some(file) = &self.file {
            map.field(out, 6);
            codec::write_str(out, file);
        }
        if let Some(version) = &self.version {
            map.field(out, 7);
            codec::write_int(out, version);
        }
        if let Some(at) = &self.at {
            map.field(out, 8);
            codec::write_int(out, at);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.kind.len()
            + self.place.map_or(0, |_| 10)
            + self.path.as_ref().map_or(0, |path| 1 + 5 + path.len())
            + self.variable.as_ref().map_or(0, |variable| 1 + 5 + variable.len())
            + self.dotenv.as_ref().map_or(0, |dotenv| 1 + 5 + dotenv.len())
            + self.file.as_ref().map_or(0, |file| 1 + 5 + file.len())
            + self.version.map_or(0, |_| 10)
            + self.at.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.kind.is_empty()
            && self.place.is_none()
            && self.path.is_none()
            && self.variable.is_none()
            && self.dotenv.is_none()
            && self.file.is_none()
            && self.version.is_none()
            && self.at.is_none()
    }
}

/// A change of live settings, made on the version the program's value had.
#[cfg(feature = "config")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ConfigUpdate {
    pub(crate) handle: u64,
    /// A change made since is a conflict.
    pub(crate) version: i64,
    /// The settings it changes, in the declaration's shape.
    pub(crate) changes: String,
}

#[cfg(feature = "config")]
impl Message for ConfigUpdate {
    const NAME: &'static str = "config.Update";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.version = codec::int(r, "version")?,
                3 => message.changes = codec::str(r, "changes")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if self.version != 0 {
            map.field(out, 2);
            codec::write_int(out, &self.version);
        }
        if !self.changes.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.changes);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
            + 1 + 5 + self.changes.len()
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.version == 0
            && self.changes.is_empty()
    }
}

/// Drops the changes kept of a setting or of a group, or of every setting.
#[cfg(feature = "config")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ConfigReset {
    pub(crate) handle: u64,
    /// Empty for every change.
    pub(crate) path: String,
}

#[cfg(feature = "config")]
impl Message for ConfigReset {
    const NAME: &'static str = "config.Reset";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.path = codec::str(r, "path")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.path.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.path);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.path.len()
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.path.is_empty()
    }
}

/// What a client says first.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Hello {
    /// The newest the client speaks.
    pub(crate) protocol: u64,
    /// A name and version, for logs.
    pub(crate) client: String,
    /// Required on TCP.
    pub(crate) token: Option<String>,
    /// The largest body the client takes; the server's when absent.
    pub(crate) max_body: Option<u64>,
    /// The DATA the server may send a stream before the client grants more; 2 MiB when absent.
    pub(crate) stream_credit: Option<u64>,
    /// 16 random bytes, when the client found the server through SERVE.
    pub(crate) challenge: Option<Vec<u8>>,
    /// The largest message the client sends and takes in several frames; it joins none when absent.
    pub(crate) max_message: Option<u64>,
}

impl Message for Hello {
    const NAME: &'static str = "Hello";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.protocol = codec::uint(r, "protocol")?,
                2 => message.client = codec::str(r, "client")?,
                3 => message.token = Some(codec::str(r, "token")?),
                4 => message.max_body = Some(codec::uint(r, "maxBody")?),
                5 => message.stream_credit = Some(codec::uint(r, "streamCredit")?),
                6 => message.challenge = Some(codec::bin(r, "challenge")?),
                7 => message.max_message = Some(codec::uint(r, "maxMessage")?),
                _ => codec::skip(r, Self::NAME)?,
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.protocol != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.protocol);
        }
        if !self.client.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.client);
        }
        if let Some(token) = &self.token {
            map.field(out, 3);
            codec::write_str(out, token);
        }
        if let Some(max_body) = &self.max_body {
            map.field(out, 4);
            codec::write_uint(out, max_body);
        }
        if let Some(stream_credit) = &self.stream_credit {
            map.field(out, 5);
            codec::write_uint(out, stream_credit);
        }
        if let Some(challenge) = &self.challenge {
            map.field(out, 6);
            codec::write_bin(out, challenge);
        }
        if let Some(max_message) = &self.max_message {
            map.field(out, 7);
            codec::write_uint(out, max_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.client.len()
            + self.token.as_ref().map_or(0, |token| 1 + 5 + token.len())
            + self.max_body.map_or(0, |_| 10)
            + self.stream_credit.map_or(0, |_| 10)
            + self.challenge.as_ref().map_or(0, |challenge| 1 + 5 + challenge.len())
            + self.max_message.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.protocol == 0
            && self.client.is_empty()
            && self.token.is_none()
            && self.max_body.is_none()
            && self.stream_credit.is_none()
            && self.challenge.is_none()
            && self.max_message.is_none()
    }
}

/// What a server answers HELLO with: what the connection agrees.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Welcome {
    /// The one this connection speaks.
    pub(crate) protocol: u64,
    /// Its version.
    pub(crate) server: String,
    /// 16 random bytes a start.
    pub(crate) instance: Vec<u8>,
    /// Admin, data or read.
    pub(crate) capability: String,
    /// The largest body either side sends.
    pub(crate) max_body: u64,
    /// The streams a client may have open at once.
    pub(crate) in_flight: u64,
    /// The REQUEST and DATA bytes a client may send before credit comes back.
    pub(crate) connection_credit: u64,
    /// The DATA bytes a client may send a stream before credit comes back.
    pub(crate) stream_credit: u64,
    /// What this server serves.
    pub(crate) engines: Vec<String>,
    /// The store's clock. Unix milliseconds.
    pub(crate) now: i64,
    /// The HMAC-SHA256 of HELLO's challenge, keyed with SERVE's secret.
    pub(crate) proof: Option<Vec<u8>>,
    /// Full or os, when the store was opened with one: how far its files' commits go.
    pub(crate) durability: Option<String>,
    /// The largest message either side sends in several frames, when HELLO gave one; absent, a message is one frame.
    pub(crate) max_message: Option<u64>,
}

impl Message for Welcome {
    const NAME: &'static str = "Welcome";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.protocol = codec::uint(r, "protocol")?,
                2 => message.server = codec::str(r, "server")?,
                3 => message.instance = codec::bin(r, "instance")?,
                4 => message.capability = codec::str(r, "capability")?,
                5 => message.max_body = codec::uint(r, "maxBody")?,
                6 => message.in_flight = codec::uint(r, "inFlight")?,
                7 => message.connection_credit = codec::uint(r, "connectionCredit")?,
                8 => message.stream_credit = codec::uint(r, "streamCredit")?,
                9 => message.engines = codec::list(r, "engines", codec::str)?,
                10 => message.now = codec::int(r, "now")?,
                11 => message.proof = Some(codec::bin(r, "proof")?),
                12 => message.durability = Some(codec::str(r, "durability")?),
                13 => message.max_message = Some(codec::uint(r, "maxMessage")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.protocol != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.protocol);
        }
        if !self.server.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.server);
        }
        if !self.instance.is_empty() {
            map.field(out, 3);
            codec::write_bin(out, &self.instance);
        }
        if !self.capability.is_empty() {
            map.field(out, 4);
            codec::write_str(out, &self.capability);
        }
        if self.max_body != 0 {
            map.field(out, 5);
            codec::write_uint(out, &self.max_body);
        }
        if self.in_flight != 0 {
            map.field(out, 6);
            codec::write_uint(out, &self.in_flight);
        }
        if self.connection_credit != 0 {
            map.field(out, 7);
            codec::write_uint(out, &self.connection_credit);
        }
        if self.stream_credit != 0 {
            map.field(out, 8);
            codec::write_uint(out, &self.stream_credit);
        }
        if !self.engines.is_empty() {
            map.field(out, 9);
            codec::write_list(out, &self.engines, codec::write_str);
        }
        if self.now != 0 {
            map.field(out, 10);
            codec::write_int(out, &self.now);
        }
        if let Some(proof) = &self.proof {
            map.field(out, 11);
            codec::write_bin(out, proof);
        }
        if let Some(durability) = &self.durability {
            map.field(out, 12);
            codec::write_str(out, durability);
        }
        if let Some(max_message) = &self.max_message {
            map.field(out, 13);
            codec::write_uint(out, max_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.server.len()
            + 1 + 5 + self.instance.len()
            + 1 + 5 + self.capability.len()
            + 10
            + 10
            + 10
            + 10
            + 1 + codec::list_size(&self.engines, |item| 5 + item.len())
            + 10
            + self.proof.as_ref().map_or(0, |proof| 1 + 5 + proof.len())
            + self.durability.as_ref().map_or(0, |durability| 1 + 5 + durability.len())
            + self.max_message.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.protocol == 0
            && self.server.is_empty()
            && self.instance.is_empty()
            && self.capability.is_empty()
            && self.max_body == 0
            && self.in_flight == 0
            && self.connection_credit == 0
            && self.stream_credit == 0
            && self.engines.is_empty()
            && self.now == 0
            && self.proof.is_none()
            && self.durability.is_none()
            && self.max_message.is_none()
    }
}

/// How a host opens the store in its own process: the pipe's open takes it,
/// and a server reads the same from its command line.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct StoreOptions {
    /// Full or os: how far a commit of the store's files goes before it returns; each engine's own when absent.
    pub(crate) durability: Option<String>,
    /// The file of the store's encryption key, which the store only reads; encryption.key of its directory, made when needed, when absent.
    pub(crate) encryption_key_file: Option<String>,
    /// Makes the store a node, which keeps a log of each file it writes; from or serve make it one too.
    pub(crate) node: bool,
    /// Where the node takes the files it copies, host:port, tried in order.
    pub(crate) from: Vec<String>,
    /// Where other nodes take files from this one, host:port.
    pub(crate) serve: Option<String>,
    /// The files it copies, as kv.db or sql/app.db; every file but its own records and metrics when empty.
    pub(crate) files: Vec<String>,
    /// What it says to the node it takes from, and asks of the nodes that take from it.
    pub(crate) token: Option<String>,
    /// A write of a file it writes answers once a node copying it holds the commit.
    pub(crate) synchronous: bool,
    /// It is the home of the catalog, which names each file's home.
    pub(crate) catalog: bool,
    /// Where other nodes reach it, host:port; the address serve listens on when absent.
    pub(crate) advertise: Option<String>,
    /// The nodes, by address or id, a synchronous commit waits for one of; any when empty.
    pub(crate) synchronous_with: Vec<String>,
    /// Plain TCP on links beyond this machine, which anyone on the way reads.
    pub(crate) insecure: bool,
    /// Measures the store into its own metrics.db, under names that start with tinystore_.
    pub(crate) self_metrics: bool,
    /// With selfMetrics, leaves out the machine it runs on: its process's memory and processor, the system's.
    pub(crate) without_system: bool,
    /// The metrics series the store holds at most; 100,000 when absent.
    pub(crate) max_series: Option<u64>,
    /// The files of the store's older keys, which open the values they sealed and seal none.
    pub(crate) older_encryption_keys: Vec<String>,
    /// A test's clock, starting at this time, which server.clock moves; the system's clock when absent. Unix milliseconds.
    pub(crate) clock: Option<i64>,
    /// Lets the command line write to the store while the program runs, through an endpoint of the user's alone that server/SERVE names.
    pub(crate) cli: bool,
    /// The bytes the engines' work holds at once; 256 MiB when absent.
    pub(crate) memory: Option<u64>,
}

impl Message for StoreOptions {
    const NAME: &'static str = "store.Options";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.durability = Some(codec::str(r, "durability")?),
                2 => message.encryption_key_file = Some(codec::str(r, "encryptionKeyFile")?),
                3 => message.node = codec::bool(r, "node")?,
                4 => message.from = codec::list(r, "from", codec::str)?,
                5 => message.serve = Some(codec::str(r, "serve")?),
                6 => message.files = codec::list(r, "files", codec::str)?,
                7 => message.token = Some(codec::str(r, "token")?),
                8 => message.synchronous = codec::bool(r, "synchronous")?,
                9 => message.catalog = codec::bool(r, "catalog")?,
                10 => message.advertise = Some(codec::str(r, "advertise")?),
                11 => message.synchronous_with = codec::list(r, "synchronousWith", codec::str)?,
                12 => message.insecure = codec::bool(r, "insecure")?,
                13 => message.self_metrics = codec::bool(r, "selfMetrics")?,
                14 => message.without_system = codec::bool(r, "withoutSystem")?,
                15 => message.max_series = Some(codec::uint(r, "maxSeries")?),
                16 => message.older_encryption_keys = codec::list(r, "olderEncryptionKeys", codec::str)?,
                17 => message.clock = Some(codec::int(r, "clock")?),
                18 => message.cli = codec::bool(r, "cli")?,
                19 => message.memory = Some(codec::uint(r, "memory")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(durability) = &self.durability {
            map.field(out, 1);
            codec::write_str(out, durability);
        }
        if let Some(encryption_key_file) = &self.encryption_key_file {
            map.field(out, 2);
            codec::write_str(out, encryption_key_file);
        }
        if self.node {
            map.field(out, 3);
            codec::write_bool(out, &self.node);
        }
        if !self.from.is_empty() {
            map.field(out, 4);
            codec::write_list(out, &self.from, codec::write_str);
        }
        if let Some(serve) = &self.serve {
            map.field(out, 5);
            codec::write_str(out, serve);
        }
        if !self.files.is_empty() {
            map.field(out, 6);
            codec::write_list(out, &self.files, codec::write_str);
        }
        if let Some(token) = &self.token {
            map.field(out, 7);
            codec::write_str(out, token);
        }
        if self.synchronous {
            map.field(out, 8);
            codec::write_bool(out, &self.synchronous);
        }
        if self.catalog {
            map.field(out, 9);
            codec::write_bool(out, &self.catalog);
        }
        if let Some(advertise) = &self.advertise {
            map.field(out, 10);
            codec::write_str(out, advertise);
        }
        if !self.synchronous_with.is_empty() {
            map.field(out, 11);
            codec::write_list(out, &self.synchronous_with, codec::write_str);
        }
        if self.insecure {
            map.field(out, 12);
            codec::write_bool(out, &self.insecure);
        }
        if self.self_metrics {
            map.field(out, 13);
            codec::write_bool(out, &self.self_metrics);
        }
        if self.without_system {
            map.field(out, 14);
            codec::write_bool(out, &self.without_system);
        }
        if let Some(max_series) = &self.max_series {
            map.field(out, 15);
            codec::write_uint(out, max_series);
        }
        if !self.older_encryption_keys.is_empty() {
            map.field(out, 16);
            codec::write_list(out, &self.older_encryption_keys, codec::write_str);
        }
        if let Some(clock) = &self.clock {
            map.field(out, 17);
            codec::write_int(out, clock);
        }
        if self.cli {
            map.field(out, 18);
            codec::write_bool(out, &self.cli);
        }
        if let Some(memory) = &self.memory {
            map.field(out, 19);
            codec::write_uint(out, memory);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.durability.as_ref().map_or(0, |durability| 1 + 5 + durability.len())
            + self.encryption_key_file.as_ref().map_or(0, |encryption_key_file| 1 + 5 + encryption_key_file.len())
            + 2
            + 1 + codec::list_size(&self.from, |item| 5 + item.len())
            + self.serve.as_ref().map_or(0, |serve| 1 + 5 + serve.len())
            + 1 + codec::list_size(&self.files, |item| 5 + item.len())
            + self.token.as_ref().map_or(0, |token| 1 + 5 + token.len())
            + 2
            + 2
            + self.advertise.as_ref().map_or(0, |advertise| 1 + 5 + advertise.len())
            + 1 + codec::list_size(&self.synchronous_with, |item| 5 + item.len())
            + 2
            + 2
            + 2
            + self.max_series.map_or(0, |_| 10)
            + 1 + codec::list_size(&self.older_encryption_keys, |item| 5 + item.len())
            + self.clock.map_or(0, |_| 10)
            + 2
            + self.memory.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.durability.is_none()
            && self.encryption_key_file.is_none()
            && !self.node
            && self.from.is_empty()
            && self.serve.is_none()
            && self.files.is_empty()
            && self.token.is_none()
            && !self.synchronous
            && !self.catalog
            && self.advertise.is_none()
            && self.synchronous_with.is_empty()
            && !self.insecure
            && !self.self_metrics
            && !self.without_system
            && self.max_series.is_none()
            && self.older_encryption_keys.is_empty()
            && self.clock.is_none()
            && !self.cli
            && self.memory.is_none()
    }
}

/// The last frame of a connection.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct GoAway {
    pub(crate) code: String,
    pub(crate) message: String,
}

impl Message for GoAway {
    const NAME: &'static str = "GoAway";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.code = codec::str(r, "code")?,
                2 => message.message = codec::str(r, "message")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.code.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.code);
        }
        if !self.message.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.code.len()
            + 1 + 5 + self.message.len()
    }

    fn is_zero(&self) -> bool {
        self.code.is_empty()
            && self.message.is_empty()
    }
}

/// A stream's last frame when it failed, with ERROR set: its kind's code, what
/// failed, and the item it names. A message refused is one too.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Failure {
    pub(crate) code: String,
    pub(crate) message: String,
    pub(crate) what: Option<BTreeMap<String, String>>,
}

impl Message for Failure {
    const NAME: &'static str = "Failure";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.code = codec::str(r, "code")?,
                2 => message.message = codec::str(r, "message")?,
                3 => message.what = Some(codec::names(r, "what", codec::str)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.code.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.code);
        }
        if !self.message.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.message);
        }
        if let Some(what) = &self.what {
            map.field(out, 3);
            codec::write_names(out, what, codec::write_str);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.code.len()
            + 1 + 5 + self.message.len()
            + self.what.as_ref().map_or(0, |what| 1 + codec::names_size(what, |item| 5 + item.len()))
    }

    fn is_zero(&self) -> bool {
        self.code.is_empty()
            && self.message.is_empty()
            && self.what.is_none()
    }
}

/// What a call that opens something answers: its handle, which later calls name.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Handle {
    pub(crate) handle: u64,
}

impl Message for Handle {
    const NAME: &'static str = "Handle";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
    }
}

/// A message with nothing to say.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Empty {
}

impl Message for Empty {
    const NAME: &'static str = "Empty";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        match codec::fields(r, Self::NAME)? {
            0 => Ok(Self {}),
            _ => Err(codec::unknown(codec::field(r, Self::NAME, &mut 0)?, Self::NAME)),
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        Map::open(out).close(out);
    }

    fn size(&self) -> usize {
        3
    }

    fn is_zero(&self) -> bool {
        true
    }
}

/// How many jobs of a queue run at once: in all, across every worker of the
/// store, and in each group.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsConcurrency {
    pub(crate) total: Option<u64>,
    pub(crate) group: Option<u64>,
}

#[cfg(feature = "jobs")]
impl Message for JobsConcurrency {
    const NAME: &'static str = "jobs.Concurrency";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.total = Some(codec::uint(r, "total")?),
                2 => message.group = Some(codec::uint(r, "group")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(total) = &self.total {
            map.field(out, 1);
            codec::write_uint(out, total);
        }
        if let Some(group) = &self.group {
            map.field(out, 2);
            codec::write_uint(out, group);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.total.map_or(0, |_| 10)
            + self.group.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.total.is_none()
            && self.group.is_none()
    }
}

/// A span of a local calendar in a time zone: a done job holds its id until
/// the day, week or month it was done in ends.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsCalendar {
    /// Day, week or month.
    pub(crate) calendar: String,
    /// An IANA name, UTC among them.
    pub(crate) time_zone: String,
}

#[cfg(feature = "jobs")]
impl Message for JobsCalendar {
    const NAME: &'static str = "jobs.Calendar";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.calendar = codec::str(r, "calendar")?,
                2 => message.time_zone = codec::str(r, "timeZone")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.calendar.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.calendar);
        }
        if !self.time_zone.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.time_zone);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.calendar.len()
            + 1 + 5 + self.time_zone.len()
    }

    fn is_zero(&self) -> bool {
        self.calendar.is_empty()
            && self.time_zone.is_empty()
    }
}

/// The wait before a retry: initial, doubling each time up to max.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsBackoff {
    /// Milliseconds.
    pub(crate) initial: u64,
    /// Milliseconds.
    pub(crate) max: u64,
}

#[cfg(feature = "jobs")]
impl Message for JobsBackoff {
    const NAME: &'static str = "jobs.Backoff";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.initial = codec::uint(r, "initial")?,
                2 => message.max = codec::uint(r, "max")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.initial != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.initial);
        }
        if self.max != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.max);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.initial == 0
            && self.max == 0
    }
}

/// Jobs started in any span of per.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsRate {
    pub(crate) count: u64,
    /// Milliseconds.
    pub(crate) per: u64,
}

#[cfg(feature = "jobs")]
impl Message for JobsRate {
    const NAME: &'static str = "jobs.Rate";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.count = codec::uint(r, "count")?,
                2 => message.per = codec::uint(r, "per")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.count != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.count);
        }
        if self.per != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.per);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.count == 0
            && self.per == 0
    }
}

/// Hours in which a job does not run: from and to, HH:MM on the wall clock of
/// timeZone; a from after to wraps midnight. A time the store gives a job
/// inside them is their end.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsQuiet {
    pub(crate) from: String,
    pub(crate) to: String,
    /// An IANA name, UTC among them.
    pub(crate) time_zone: String,
}

#[cfg(feature = "jobs")]
impl Message for JobsQuiet {
    const NAME: &'static str = "jobs.Quiet";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.from = codec::str(r, "from")?,
                2 => message.to = codec::str(r, "to")?,
                3 => message.time_zone = codec::str(r, "timeZone")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.from.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.from);
        }
        if !self.to.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.to);
        }
        if !self.time_zone.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.time_zone);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.from.len()
            + 1 + 5 + self.to.len()
            + 1 + 5 + self.time_zone.len()
    }

    fn is_zero(&self) -> bool {
        self.from.is_empty()
            && self.to.is_empty()
            && self.time_zone.is_empty()
    }
}

/// Opens a queue; an option left out takes its default.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsQueueOpen {
    /// [a-z0-9][a-z0-9_-]{0,63}.
    pub(crate) name: String,
    /// 10 when absent, the first run counted.
    pub(crate) attempts: Option<u64>,
    /// 1 s doubling to 1 h when absent.
    pub(crate) backoff: Option<JobsBackoff>,
    /// How long one run may take: a minute when absent. Milliseconds.
    pub(crate) timeout: Option<u64>,
    /// One at a time in each worker when absent.
    pub(crate) concurrency: Option<JobsConcurrency>,
    pub(crate) rate: Option<JobsRate>,
    /// How long a done job's id stays taken. Milliseconds.
    pub(crate) dedupe: Option<u64>,
    /// How long a failed job stays: a week when absent; 0 not at all. Milliseconds.
    pub(crate) keep: Option<u64>,
    /// Ten million when absent.
    pub(crate) max_waiting: Option<u64>,
    /// A database's handle: the queue lives in its file; jobs.db when absent.
    pub(crate) database: Option<u64>,
    /// Each group's starts, beside the queue's rate.
    pub(crate) group_rate: Option<JobsRate>,
    /// In the place of dedupe: until the local unit a job was done in ends.
    pub(crate) dedupe_calendar: Option<JobsCalendar>,
    /// Hours in which the queue's jobs do not run.
    pub(crate) quiet: Option<JobsQuiet>,
    /// A queue's handle, one kept in the same file: a job that failed for good is added to it, in that commit.
    pub(crate) failed_to: Option<u64>,
    /// How long a done job with an id is kept to be read, its id free: when absent an hour with a result, not at all without; 0 not at all. Milliseconds.
    pub(crate) keep_done: Option<u64>,
    /// How long a run is kept, for jobs.runs: not at all when absent. Milliseconds.
    pub(crate) keep_runs: Option<u64>,
}

#[cfg(feature = "jobs")]
impl Message for JobsQueueOpen {
    const NAME: &'static str = "jobs.QueueOpen";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.attempts = Some(codec::uint(r, "attempts")?),
                3 => message.backoff = Some(JobsBackoff::read(r)?),
                4 => message.timeout = Some(codec::uint(r, "timeout")?),
                5 => message.concurrency = Some(JobsConcurrency::read(r)?),
                6 => message.rate = Some(JobsRate::read(r)?),
                7 => message.dedupe = Some(codec::uint(r, "dedupe")?),
                8 => message.keep = Some(codec::uint(r, "keep")?),
                9 => message.max_waiting = Some(codec::uint(r, "maxWaiting")?),
                10 => message.database = Some(codec::uint(r, "database")?),
                11 => message.group_rate = Some(JobsRate::read(r)?),
                12 => message.dedupe_calendar = Some(JobsCalendar::read(r)?),
                13 => message.quiet = Some(JobsQuiet::read(r)?),
                14 => message.failed_to = Some(codec::uint(r, "failedTo")?),
                15 => message.keep_done = Some(codec::uint(r, "keepDone")?),
                16 => message.keep_runs = Some(codec::uint(r, "keepRuns")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if let Some(attempts) = &self.attempts {
            map.field(out, 2);
            codec::write_uint(out, attempts);
        }
        if let Some(backoff) = &self.backoff {
            map.field(out, 3);
            codec::write_message(out, backoff);
        }
        if let Some(timeout) = &self.timeout {
            map.field(out, 4);
            codec::write_uint(out, timeout);
        }
        if let Some(concurrency) = &self.concurrency {
            map.field(out, 5);
            codec::write_message(out, concurrency);
        }
        if let Some(rate) = &self.rate {
            map.field(out, 6);
            codec::write_message(out, rate);
        }
        if let Some(dedupe) = &self.dedupe {
            map.field(out, 7);
            codec::write_uint(out, dedupe);
        }
        if let Some(keep) = &self.keep {
            map.field(out, 8);
            codec::write_uint(out, keep);
        }
        if let Some(max_waiting) = &self.max_waiting {
            map.field(out, 9);
            codec::write_uint(out, max_waiting);
        }
        if let Some(database) = &self.database {
            map.field(out, 10);
            codec::write_uint(out, database);
        }
        if let Some(group_rate) = &self.group_rate {
            map.field(out, 11);
            codec::write_message(out, group_rate);
        }
        if let Some(dedupe_calendar) = &self.dedupe_calendar {
            map.field(out, 12);
            codec::write_message(out, dedupe_calendar);
        }
        if let Some(quiet) = &self.quiet {
            map.field(out, 13);
            codec::write_message(out, quiet);
        }
        if let Some(failed_to) = &self.failed_to {
            map.field(out, 14);
            codec::write_uint(out, failed_to);
        }
        if let Some(keep_done) = &self.keep_done {
            map.field(out, 15);
            codec::write_uint(out, keep_done);
        }
        if let Some(keep_runs) = &self.keep_runs {
            map.field(out, 16);
            codec::write_uint(out, keep_runs);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + self.attempts.map_or(0, |_| 10)
            + self.backoff.as_ref().map_or(0, |backoff| 1 + backoff.size())
            + self.timeout.map_or(0, |_| 10)
            + self.concurrency.as_ref().map_or(0, |concurrency| 1 + concurrency.size())
            + self.rate.as_ref().map_or(0, |rate| 1 + rate.size())
            + self.dedupe.map_or(0, |_| 10)
            + self.keep.map_or(0, |_| 10)
            + self.max_waiting.map_or(0, |_| 10)
            + self.database.map_or(0, |_| 10)
            + self.group_rate.as_ref().map_or(0, |group_rate| 1 + group_rate.size())
            + self.dedupe_calendar.as_ref().map_or(0, |dedupe_calendar| 1 + dedupe_calendar.size())
            + self.quiet.as_ref().map_or(0, |quiet| 1 + quiet.size())
            + self.failed_to.map_or(0, |_| 10)
            + self.keep_done.map_or(0, |_| 10)
            + self.keep_runs.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.attempts.is_none()
            && self.backoff.is_none()
            && self.timeout.is_none()
            && self.concurrency.is_none()
            && self.rate.is_none()
            && self.dedupe.is_none()
            && self.keep.is_none()
            && self.max_waiting.is_none()
            && self.database.is_none()
            && self.group_rate.is_none()
            && self.dedupe_calendar.is_none()
            && self.quiet.is_none()
            && self.failed_to.is_none()
            && self.keep_done.is_none()
            && self.keep_runs.is_none()
    }
}

/// Opens a schedule: one repeating job the code owns, under its name, whose
/// repeat replaces the one kept.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsScheduleOpen {
    pub(crate) name: String,
    /// Milliseconds.
    pub(crate) every: Option<u64>,
    /// Five fields, with timeZone.
    pub(crate) cron: Option<String>,
    /// An IANA name, UTC among them.
    pub(crate) time_zone: Option<String>,
    pub(crate) attempts: Option<u64>,
    pub(crate) backoff: Option<JobsBackoff>,
    /// Milliseconds.
    pub(crate) timeout: Option<u64>,
    /// How long a run is kept, for jobs.runs: not at all when absent. Milliseconds.
    pub(crate) keep_runs: Option<u64>,
}

#[cfg(feature = "jobs")]
impl Message for JobsScheduleOpen {
    const NAME: &'static str = "jobs.ScheduleOpen";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.every = Some(codec::uint(r, "every")?),
                3 => message.cron = Some(codec::str(r, "cron")?),
                4 => message.time_zone = Some(codec::str(r, "timeZone")?),
                5 => message.attempts = Some(codec::uint(r, "attempts")?),
                6 => message.backoff = Some(JobsBackoff::read(r)?),
                7 => message.timeout = Some(codec::uint(r, "timeout")?),
                8 => message.keep_runs = Some(codec::uint(r, "keepRuns")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if let Some(every) = &self.every {
            map.field(out, 2);
            codec::write_uint(out, every);
        }
        if let Some(cron) = &self.cron {
            map.field(out, 3);
            codec::write_str(out, cron);
        }
        if let Some(time_zone) = &self.time_zone {
            map.field(out, 4);
            codec::write_str(out, time_zone);
        }
        if let Some(attempts) = &self.attempts {
            map.field(out, 5);
            codec::write_uint(out, attempts);
        }
        if let Some(backoff) = &self.backoff {
            map.field(out, 6);
            codec::write_message(out, backoff);
        }
        if let Some(timeout) = &self.timeout {
            map.field(out, 7);
            codec::write_uint(out, timeout);
        }
        if let Some(keep_runs) = &self.keep_runs {
            map.field(out, 8);
            codec::write_uint(out, keep_runs);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + self.every.map_or(0, |_| 10)
            + self.cron.as_ref().map_or(0, |cron| 1 + 5 + cron.len())
            + self.time_zone.as_ref().map_or(0, |time_zone| 1 + 5 + time_zone.len())
            + self.attempts.map_or(0, |_| 10)
            + self.backoff.as_ref().map_or(0, |backoff| 1 + backoff.size())
            + self.timeout.map_or(0, |_| 10)
            + self.keep_runs.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.every.is_none()
            && self.cron.is_none()
            && self.time_zone.is_none()
            && self.attempts.is_none()
            && self.backoff.is_none()
            && self.timeout.is_none()
            && self.keep_runs.is_none()
    }
}

/// Opens an alert: a schedule whose runs say whether a condition holds, each
/// by its answer's holds. Once it has held for `for`, one job goes to the queue
/// notify names, and one more once it no longer holds, each kept with the
/// answer that decided it. What the checks found stays through another open.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsAlertOpen {
    pub(crate) name: String,
    /// A queue's handle, one kept in jobs.db.
    pub(crate) notify: u64,
    /// The first check that finds the condition fires when absent. Milliseconds.
    pub(crate) r#for: Option<u64>,
    /// Milliseconds.
    pub(crate) every: Option<u64>,
    /// Five fields, with timeZone.
    pub(crate) cron: Option<String>,
    /// An IANA name, UTC among them.
    pub(crate) time_zone: Option<String>,
    pub(crate) attempts: Option<u64>,
    pub(crate) backoff: Option<JobsBackoff>,
    /// Milliseconds.
    pub(crate) timeout: Option<u64>,
}

#[cfg(feature = "jobs")]
impl Message for JobsAlertOpen {
    const NAME: &'static str = "jobs.AlertOpen";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.notify = codec::uint(r, "notify")?,
                3 => message.r#for = Some(codec::uint(r, "for")?),
                4 => message.every = Some(codec::uint(r, "every")?),
                5 => message.cron = Some(codec::str(r, "cron")?),
                6 => message.time_zone = Some(codec::str(r, "timeZone")?),
                7 => message.attempts = Some(codec::uint(r, "attempts")?),
                8 => message.backoff = Some(JobsBackoff::read(r)?),
                9 => message.timeout = Some(codec::uint(r, "timeout")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if self.notify != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.notify);
        }
        if let Some(r#for) = &self.r#for {
            map.field(out, 3);
            codec::write_uint(out, r#for);
        }
        if let Some(every) = &self.every {
            map.field(out, 4);
            codec::write_uint(out, every);
        }
        if let Some(cron) = &self.cron {
            map.field(out, 5);
            codec::write_str(out, cron);
        }
        if let Some(time_zone) = &self.time_zone {
            map.field(out, 6);
            codec::write_str(out, time_zone);
        }
        if let Some(attempts) = &self.attempts {
            map.field(out, 7);
            codec::write_uint(out, attempts);
        }
        if let Some(backoff) = &self.backoff {
            map.field(out, 8);
            codec::write_message(out, backoff);
        }
        if let Some(timeout) = &self.timeout {
            map.field(out, 9);
            codec::write_uint(out, timeout);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 10
            + self.r#for.map_or(0, |_| 10)
            + self.every.map_or(0, |_| 10)
            + self.cron.as_ref().map_or(0, |cron| 1 + 5 + cron.len())
            + self.time_zone.as_ref().map_or(0, |time_zone| 1 + 5 + time_zone.len())
            + self.attempts.map_or(0, |_| 10)
            + self.backoff.as_ref().map_or(0, |backoff| 1 + backoff.size())
            + self.timeout.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.notify == 0
            && self.r#for.is_none()
            && self.every.is_none()
            && self.cron.is_none()
            && self.time_zone.is_none()
            && self.attempts.is_none()
            && self.backoff.is_none()
            && self.timeout.is_none()
    }
}

/// Where an alert stands, as its last check left it.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsAlert {
    /// False once a cancel took it.
    pub(crate) found: bool,
    /// Clear, pending or firing.
    pub(crate) state: String,
    /// When a check first found the condition that holds now. Unix milliseconds.
    pub(crate) since: Option<i64>,
    /// When the last check began. Unix milliseconds.
    pub(crate) checked_at: Option<i64>,
    /// Unix milliseconds.
    pub(crate) next: Option<i64>,
    /// Why the last check failed; the state is of the check before it.
    pub(crate) error: Option<String>,
}

#[cfg(feature = "jobs")]
impl Message for JobsAlert {
    const NAME: &'static str = "jobs.Alert";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.found = codec::bool(r, "found")?,
                2 => message.state = codec::str(r, "state")?,
                3 => message.since = Some(codec::int(r, "since")?),
                4 => message.checked_at = Some(codec::int(r, "checkedAt")?),
                5 => message.next = Some(codec::int(r, "next")?),
                6 => message.error = Some(codec::str(r, "error")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.found {
            map.field(out, 1);
            codec::write_bool(out, &self.found);
        }
        if !self.state.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.state);
        }
        if let Some(since) = &self.since {
            map.field(out, 3);
            codec::write_int(out, since);
        }
        if let Some(checked_at) = &self.checked_at {
            map.field(out, 4);
            codec::write_int(out, checked_at);
        }
        if let Some(next) = &self.next {
            map.field(out, 5);
            codec::write_int(out, next);
        }
        if let Some(error) = &self.error {
            map.field(out, 6);
            codec::write_str(out, error);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
            + 1 + 5 + self.state.len()
            + self.since.map_or(0, |_| 10)
            + self.checked_at.map_or(0, |_| 10)
            + self.next.map_or(0, |_| 10)
            + self.error.as_ref().map_or(0, |error| 1 + 5 + error.len())
    }

    fn is_zero(&self) -> bool {
        !self.found
            && self.state.is_empty()
            && self.since.is_none()
            && self.checked_at.is_none()
            && self.next.is_none()
            && self.error.is_none()
    }
}

/// A call on one job: an add, a set or an update.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsCall {
    pub(crate) handle: u64,
    /// 1 to 1024 bytes; a set and an update need one.
    pub(crate) id: Option<String>,
    pub(crate) value: String,
    /// Unix milliseconds.
    pub(crate) at: Option<i64>,
    /// From now; not beside at. Milliseconds.
    pub(crate) delay: Option<u64>,
    pub(crate) group: Option<String>,
    /// A repeat, which needs an id. Milliseconds.
    pub(crate) every: Option<u64>,
    pub(crate) cron: Option<String>,
    pub(crate) time_zone: Option<String>,
    /// This job's own, in the place of its queue's; not 0. Milliseconds.
    pub(crate) dedupe: Option<u64>,
    /// This job's own, in the place of dedupe.
    pub(crate) dedupe_calendar: Option<JobsCalendar>,
    /// It leaves its queue this long after its last write unless written again; not 0. Milliseconds.
    pub(crate) ttl: Option<u64>,
    /// It leaves its queue then; not beside ttl. Unix milliseconds.
    pub(crate) expires_at: Option<i64>,
    /// This job's own once it failed for good; 0 not at all. Milliseconds.
    pub(crate) keep: Option<u64>,
    /// This job's own hours in which it does not run, in the place of its queue's.
    pub(crate) quiet: Option<JobsQuiet>,
    /// No quiet hours hold this job, its queue's neither; not beside quiet.
    pub(crate) no_quiet: bool,
}

#[cfg(feature = "jobs")]
impl Message for JobsCall {
    const NAME: &'static str = "jobs.Call";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.id = Some(codec::str(r, "id")?),
                3 => message.value = codec::str(r, "value")?,
                4 => message.at = Some(codec::int(r, "at")?),
                5 => message.delay = Some(codec::uint(r, "delay")?),
                6 => message.group = Some(codec::str(r, "group")?),
                7 => message.every = Some(codec::uint(r, "every")?),
                8 => message.cron = Some(codec::str(r, "cron")?),
                9 => message.time_zone = Some(codec::str(r, "timeZone")?),
                10 => message.dedupe = Some(codec::uint(r, "dedupe")?),
                11 => message.dedupe_calendar = Some(JobsCalendar::read(r)?),
                12 => message.ttl = Some(codec::uint(r, "ttl")?),
                13 => message.expires_at = Some(codec::int(r, "expiresAt")?),
                14 => message.keep = Some(codec::uint(r, "keep")?),
                15 => message.quiet = Some(JobsQuiet::read(r)?),
                16 => message.no_quiet = codec::bool(r, "noQuiet")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if let Some(id) = &self.id {
            map.field(out, 2);
            codec::write_str(out, id);
        }
        if !self.value.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.value);
        }
        if let Some(at) = &self.at {
            map.field(out, 4);
            codec::write_int(out, at);
        }
        if let Some(delay) = &self.delay {
            map.field(out, 5);
            codec::write_uint(out, delay);
        }
        if let Some(group) = &self.group {
            map.field(out, 6);
            codec::write_str(out, group);
        }
        if let Some(every) = &self.every {
            map.field(out, 7);
            codec::write_uint(out, every);
        }
        if let Some(cron) = &self.cron {
            map.field(out, 8);
            codec::write_str(out, cron);
        }
        if let Some(time_zone) = &self.time_zone {
            map.field(out, 9);
            codec::write_str(out, time_zone);
        }
        if let Some(dedupe) = &self.dedupe {
            map.field(out, 10);
            codec::write_uint(out, dedupe);
        }
        if let Some(dedupe_calendar) = &self.dedupe_calendar {
            map.field(out, 11);
            codec::write_message(out, dedupe_calendar);
        }
        if let Some(ttl) = &self.ttl {
            map.field(out, 12);
            codec::write_uint(out, ttl);
        }
        if let Some(expires_at) = &self.expires_at {
            map.field(out, 13);
            codec::write_int(out, expires_at);
        }
        if let Some(keep) = &self.keep {
            map.field(out, 14);
            codec::write_uint(out, keep);
        }
        if let Some(quiet) = &self.quiet {
            map.field(out, 15);
            codec::write_message(out, quiet);
        }
        if self.no_quiet {
            map.field(out, 16);
            codec::write_bool(out, &self.no_quiet);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + self.id.as_ref().map_or(0, |id| 1 + 5 + id.len())
            + 1 + 5 + self.value.len()
            + self.at.map_or(0, |_| 10)
            + self.delay.map_or(0, |_| 10)
            + self.group.as_ref().map_or(0, |group| 1 + 5 + group.len())
            + self.every.map_or(0, |_| 10)
            + self.cron.as_ref().map_or(0, |cron| 1 + 5 + cron.len())
            + self.time_zone.as_ref().map_or(0, |time_zone| 1 + 5 + time_zone.len())
            + self.dedupe.map_or(0, |_| 10)
            + self.dedupe_calendar.as_ref().map_or(0, |dedupe_calendar| 1 + dedupe_calendar.size())
            + self.ttl.map_or(0, |_| 10)
            + self.expires_at.map_or(0, |_| 10)
            + self.keep.map_or(0, |_| 10)
            + self.quiet.as_ref().map_or(0, |quiet| 1 + quiet.size())
            + 2
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.id.is_none()
            && self.value.is_empty()
            && self.at.is_none()
            && self.delay.is_none()
            && self.group.is_none()
            && self.every.is_none()
            && self.cron.is_none()
            && self.time_zone.is_none()
            && self.dedupe.is_none()
            && self.dedupe_calendar.is_none()
            && self.ttl.is_none()
            && self.expires_at.is_none()
            && self.keep.is_none()
            && self.quiet.is_none()
            && !self.no_quiet
    }
}

/// The job under an id; or, for a cancel, a job without one by the row a page
/// gave, its id left out.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsId {
    pub(crate) handle: u64,
    pub(crate) id: String,
    pub(crate) row: Option<String>,
}

#[cfg(feature = "jobs")]
impl Message for JobsId {
    const NAME: &'static str = "jobs.Id";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.id = codec::str(r, "id")?,
                3 => message.row = Some(codec::str(r, "row")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.id.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.id);
        }
        if let Some(row) = &self.row {
            map.field(out, 3);
            codec::write_str(out, row);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.id.len()
            + self.row.as_ref().map_or(0, |row| 1 + 5 + row.len())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.id.is_empty()
            && self.row.is_none()
    }
}

/// Whether a call did what it asked: an add added, an update changed, a cancel
/// found a job.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsChanged {
    pub(crate) changed: bool,
}

#[cfg(feature = "jobs")]
impl Message for JobsChanged {
    const NAME: &'static str = "jobs.Changed";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.changed = codec::bool(r, "changed")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.changed {
            map.field(out, 1);
            codec::write_bool(out, &self.changed);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
    }

    fn is_zero(&self) -> bool {
        !self.changed
    }
}

/// A gather: the call's value, a JSON list, appended to the list of the job
/// under its id, which runs settle after the last gather and never later
/// than max after the gather that started it.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsGather {
    /// Its id, its list, its group and options; no at, delay or repeat.
    pub(crate) call: Option<JobsCall>,
    /// Milliseconds.
    pub(crate) settle: u64,
    /// Milliseconds.
    pub(crate) max: Option<u64>,
}

#[cfg(feature = "jobs")]
impl Message for JobsGather {
    const NAME: &'static str = "jobs.Gather";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.call = Some(JobsCall::read(r)?),
                2 => message.settle = codec::uint(r, "settle")?,
                3 => message.max = Some(codec::uint(r, "max")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(call) = &self.call {
            map.field(out, 1);
            codec::write_message(out, call);
        }
        if self.settle != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.settle);
        }
        if let Some(max) = &self.max {
            map.field(out, 3);
            codec::write_uint(out, max);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.call.as_ref().map_or(0, |call| 1 + call.size())
            + 10
            + self.max.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.call.is_none()
            && self.settle == 0
            && self.max.is_none()
    }
}

/// What a gather did: whether it started the job, the items the job holds
/// now, and when it is due; a done job its dedupe holds gathers nothing,
/// count 0.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsGathered {
    pub(crate) added: bool,
    pub(crate) count: u64,
    /// Unix milliseconds.
    pub(crate) at: i64,
}

#[cfg(feature = "jobs")]
impl Message for JobsGathered {
    const NAME: &'static str = "jobs.Gathered";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.added = codec::bool(r, "added")?,
                2 => message.count = codec::uint(r, "count")?,
                3 => message.at = codec::int(r, "at")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.added {
            map.field(out, 1);
            codec::write_bool(out, &self.added);
        }
        if self.count != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.count);
        }
        if self.at != 0 {
            map.field(out, 3);
            codec::write_int(out, &self.at);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        !self.added
            && self.count == 0
            && self.at == 0
    }
}

/// A job as its queue holds it.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsJob {
    pub(crate) found: bool,
    pub(crate) id: Option<String>,
    pub(crate) value: Option<String>,
    /// Scheduled, waiting, running, blocked, unknown, done, failed or cancelled.
    pub(crate) state: String,
    /// When it runs next; for one done or failed, when its last run was for; for one blocked, when its wait is over. Unix milliseconds.
    pub(crate) at: Option<i64>,
    pub(crate) attempt: u64,
    /// The jobs that run before a waiting one: exactly up to 10,000.
    pub(crate) ahead: u64,
    pub(crate) progress: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) group: Option<String>,
    /// As the job keeps it: @every 30s +6178ms, 10 3 * * * Europe/Berlin.
    pub(crate) repeat: Option<String>,
    /// The last run a handler finished. Unix milliseconds.
    pub(crate) started_at: Option<i64>,
    /// Unix milliseconds.
    pub(crate) ended_at: Option<i64>,
    /// Where a job without an id lies, which a cancel names it by.
    pub(crate) row: Option<String>,
    /// A walk's: why the job's value no longer reads, the job left out.
    pub(crate) failure: Option<Failure>,
    /// When it leaves its queue unless written again: its ttl's end, or its expiresAt. Unix milliseconds.
    pub(crate) expires_at: Option<i64>,
    /// Ahead stopped counting at 10,000, more being there.
    pub(crate) ahead_at_least: bool,
    /// What a done job's last run answered.
    pub(crate) result: Option<String>,
    /// The name of the answer a blocked job waits for.
    pub(crate) waits_for: Option<String>,
    /// The last run of a job that repeats that went well. Unix milliseconds.
    pub(crate) success_started_at: Option<i64>,
    /// Unix milliseconds.
    pub(crate) success_ended_at: Option<i64>,
}

#[cfg(feature = "jobs")]
impl Message for JobsJob {
    const NAME: &'static str = "jobs.Job";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.found = codec::bool(r, "found")?,
                2 => message.id = Some(codec::str(r, "id")?),
                3 => message.value = Some(codec::str(r, "value")?),
                4 => message.state = codec::str(r, "state")?,
                5 => message.at = Some(codec::int(r, "at")?),
                6 => message.attempt = codec::uint(r, "attempt")?,
                7 => message.ahead = codec::uint(r, "ahead")?,
                8 => message.progress = Some(codec::str(r, "progress")?),
                9 => message.error = Some(codec::str(r, "error")?),
                10 => message.group = Some(codec::str(r, "group")?),
                11 => message.repeat = Some(codec::str(r, "repeat")?),
                12 => message.started_at = Some(codec::int(r, "startedAt")?),
                13 => message.ended_at = Some(codec::int(r, "endedAt")?),
                14 => message.row = Some(codec::str(r, "row")?),
                15 => message.failure = Some(Failure::read(r)?),
                16 => message.expires_at = Some(codec::int(r, "expiresAt")?),
                17 => message.ahead_at_least = codec::bool(r, "aheadAtLeast")?,
                18 => message.result = Some(codec::str(r, "result")?),
                19 => message.waits_for = Some(codec::str(r, "waitsFor")?),
                20 => message.success_started_at = Some(codec::int(r, "successStartedAt")?),
                21 => message.success_ended_at = Some(codec::int(r, "successEndedAt")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.found {
            map.field(out, 1);
            codec::write_bool(out, &self.found);
        }
        if let Some(id) = &self.id {
            map.field(out, 2);
            codec::write_str(out, id);
        }
        if let Some(value) = &self.value {
            map.field(out, 3);
            codec::write_str(out, value);
        }
        if !self.state.is_empty() {
            map.field(out, 4);
            codec::write_str(out, &self.state);
        }
        if let Some(at) = &self.at {
            map.field(out, 5);
            codec::write_int(out, at);
        }
        if self.attempt != 0 {
            map.field(out, 6);
            codec::write_uint(out, &self.attempt);
        }
        if self.ahead != 0 {
            map.field(out, 7);
            codec::write_uint(out, &self.ahead);
        }
        if let Some(progress) = &self.progress {
            map.field(out, 8);
            codec::write_str(out, progress);
        }
        if let Some(error) = &self.error {
            map.field(out, 9);
            codec::write_str(out, error);
        }
        if let Some(group) = &self.group {
            map.field(out, 10);
            codec::write_str(out, group);
        }
        if let Some(repeat) = &self.repeat {
            map.field(out, 11);
            codec::write_str(out, repeat);
        }
        if let Some(started_at) = &self.started_at {
            map.field(out, 12);
            codec::write_int(out, started_at);
        }
        if let Some(ended_at) = &self.ended_at {
            map.field(out, 13);
            codec::write_int(out, ended_at);
        }
        if let Some(row) = &self.row {
            map.field(out, 14);
            codec::write_str(out, row);
        }
        if let Some(failure) = &self.failure {
            map.field(out, 15);
            codec::write_message(out, failure);
        }
        if let Some(expires_at) = &self.expires_at {
            map.field(out, 16);
            codec::write_int(out, expires_at);
        }
        if self.ahead_at_least {
            map.field(out, 17);
            codec::write_bool(out, &self.ahead_at_least);
        }
        if let Some(result) = &self.result {
            map.field(out, 18);
            codec::write_str(out, result);
        }
        if let Some(waits_for) = &self.waits_for {
            map.field(out, 19);
            codec::write_str(out, waits_for);
        }
        if let Some(success_started_at) = &self.success_started_at {
            map.field(out, 20);
            codec::write_int(out, success_started_at);
        }
        if let Some(success_ended_at) = &self.success_ended_at {
            map.field(out, 21);
            codec::write_int(out, success_ended_at);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
            + self.id.as_ref().map_or(0, |id| 1 + 5 + id.len())
            + self.value.as_ref().map_or(0, |value| 1 + 5 + value.len())
            + 1 + 5 + self.state.len()
            + self.at.map_or(0, |_| 10)
            + 10
            + 10
            + self.progress.as_ref().map_or(0, |progress| 1 + 5 + progress.len())
            + self.error.as_ref().map_or(0, |error| 1 + 5 + error.len())
            + self.group.as_ref().map_or(0, |group| 1 + 5 + group.len())
            + self.repeat.as_ref().map_or(0, |repeat| 1 + 5 + repeat.len())
            + self.started_at.map_or(0, |_| 10)
            + self.ended_at.map_or(0, |_| 10)
            + self.row.as_ref().map_or(0, |row| 1 + 5 + row.len())
            + self.failure.as_ref().map_or(0, |failure| 1 + failure.size())
            + self.expires_at.map_or(0, |_| 10)
            + 2
            + self.result.as_ref().map_or(0, |result| 1 + 5 + result.len())
            + self.waits_for.as_ref().map_or(0, |waits_for| 1 + 5 + waits_for.len())
            + self.success_started_at.map_or(0, |_| 10)
            + self.success_ended_at.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        !self.found
            && self.id.is_none()
            && self.value.is_none()
            && self.state.is_empty()
            && self.at.is_none()
            && self.attempt == 0
            && self.ahead == 0
            && self.progress.is_none()
            && self.error.is_none()
            && self.group.is_none()
            && self.repeat.is_none()
            && self.started_at.is_none()
            && self.ended_at.is_none()
            && self.row.is_none()
            && self.failure.is_none()
            && self.expires_at.is_none()
            && !self.ahead_at_least
            && self.result.is_none()
            && self.waits_for.is_none()
            && self.success_started_at.is_none()
            && self.success_ended_at.is_none()
    }
}

/// A page of a queue's jobs: those whose ids start with a prefix, in the byte
/// order of their ids; with no prefix every job, those with ids first, then
/// those without as they run, then those without that failed, the last failed
/// first; with no prefix and the failed state the failed alone, the last first.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsList {
    pub(crate) handle: u64,
    pub(crate) prefix: Option<String>,
    /// Scheduled, waiting, running, blocked, unknown, done or failed.
    pub(crate) state: Option<String>,
    /// The page before's next.
    pub(crate) after: Option<String>,
    /// 100 when absent, 1000 at most.
    pub(crate) limit: Option<u64>,
    /// A job whose value no longer reads comes as its failure in its place, not the page's.
    pub(crate) walk: bool,
}

#[cfg(feature = "jobs")]
impl Message for JobsList {
    const NAME: &'static str = "jobs.List";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.prefix = Some(codec::str(r, "prefix")?),
                3 => message.state = Some(codec::str(r, "state")?),
                4 => message.after = Some(codec::str(r, "after")?),
                5 => message.limit = Some(codec::uint(r, "limit")?),
                6 => message.walk = codec::bool(r, "walk")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if let Some(prefix) = &self.prefix {
            map.field(out, 2);
            codec::write_str(out, prefix);
        }
        if let Some(state) = &self.state {
            map.field(out, 3);
            codec::write_str(out, state);
        }
        if let Some(after) = &self.after {
            map.field(out, 4);
            codec::write_str(out, after);
        }
        if let Some(limit) = &self.limit {
            map.field(out, 5);
            codec::write_uint(out, limit);
        }
        if self.walk {
            map.field(out, 6);
            codec::write_bool(out, &self.walk);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + self.prefix.as_ref().map_or(0, |prefix| 1 + 5 + prefix.len())
            + self.state.as_ref().map_or(0, |state| 1 + 5 + state.len())
            + self.after.as_ref().map_or(0, |after| 1 + 5 + after.len())
            + self.limit.map_or(0, |_| 10)
            + 2
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.prefix.is_none()
            && self.state.is_none()
            && self.after.is_none()
            && self.limit.is_none()
            && !self.walk
    }
}

#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsPage {
    pub(crate) jobs: Vec<JobsJob>,
    pub(crate) next: Option<String>,
}

#[cfg(feature = "jobs")]
impl Message for JobsPage {
    const NAME: &'static str = "jobs.Page";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.jobs = codec::list(r, "jobs", codec::message::<JobsJob>)?,
                2 => message.next = Some(codec::str(r, "next")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.jobs.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.jobs, codec::write_message);
        }
        if let Some(next) = &self.next {
            map.field(out, 2);
            codec::write_str(out, next);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.jobs, codec::message_size)
            + self.next.as_ref().map_or(0, |next| 1 + 5 + next.len())
    }

    fn is_zero(&self) -> bool {
        self.jobs.is_empty()
            && self.next.is_none()
    }
}

/// How many jobs a queue holds in each state, from one snapshot; a done job
/// has left it.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsCounts {
    /// Due later.
    pub(crate) scheduled: u64,
    /// Due, and no handler runs it yet.
    pub(crate) waiting: u64,
    pub(crate) running: u64,
    /// Kept for the queue's keep.
    pub(crate) failed: u64,
    /// Waiting for an answer.
    pub(crate) blocked: u64,
    /// Ended without an answer, and not settled yet.
    pub(crate) unknown: u64,
}

#[cfg(feature = "jobs")]
impl Message for JobsCounts {
    const NAME: &'static str = "jobs.Counts";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.scheduled = codec::uint(r, "scheduled")?,
                2 => message.waiting = codec::uint(r, "waiting")?,
                3 => message.running = codec::uint(r, "running")?,
                4 => message.failed = codec::uint(r, "failed")?,
                5 => message.blocked = codec::uint(r, "blocked")?,
                6 => message.unknown = codec::uint(r, "unknown")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.scheduled != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.scheduled);
        }
        if self.waiting != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.waiting);
        }
        if self.running != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.running);
        }
        if self.failed != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.failed);
        }
        if self.blocked != 0 {
            map.field(out, 5);
            codec::write_uint(out, &self.blocked);
        }
        if self.unknown != 0 {
            map.field(out, 6);
            codec::write_uint(out, &self.unknown);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
            + 10
            + 10
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.scheduled == 0
            && self.waiting == 0
            && self.running == 0
            && self.failed == 0
            && self.blocked == 0
            && self.unknown == 0
    }
}

/// Starts the queue's worker for the client: the server claims its jobs as they
/// fall due and hands each over as a held job, no more at once than the
/// client's handlers, and the client answers each. A stop, or the server's
/// GOAWAY, hands no job more, and the server ends the stream with DATA·END once
/// the jobs the client holds are answered and written. The client's DATA·END
/// ends the worker at once, the attempt of a job it still holds failing.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsWork {
    pub(crate) handle: u64,
    /// The handlers the client runs at once, 1024 at most: the queue's total, or one.
    pub(crate) concurrency: Option<u64>,
    /// RunDue: the server ends the stream once no job is due and none is held.
    pub(crate) until_idle: bool,
    /// A job whose last run ended without an answer: ask, its held job asks the client's check first; unknown, it is left unknown; run again when absent.
    pub(crate) check: Option<String>,
}

#[cfg(feature = "jobs")]
impl Message for JobsWork {
    const NAME: &'static str = "jobs.Work";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.concurrency = Some(codec::uint(r, "concurrency")?),
                3 => message.until_idle = codec::bool(r, "untilIdle")?,
                4 => message.check = Some(codec::str(r, "check")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if let Some(concurrency) = &self.concurrency {
            map.field(out, 2);
            codec::write_uint(out, concurrency);
        }
        if self.until_idle {
            map.field(out, 3);
            codec::write_bool(out, &self.until_idle);
        }
        if let Some(check) = &self.check {
            map.field(out, 4);
            codec::write_str(out, check);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + self.concurrency.map_or(0, |_| 10)
            + 2
            + self.check.as_ref().map_or(0, |check| 1 + 5 + check.len())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.concurrency.is_none()
            && !self.until_idle
            && self.check.is_none()
    }
}

/// A job the server hands the client's worker. Its run's number names it to the
/// answer, a step and a keep; a cancel sends it again, cancelled, so that its
/// handler stops.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsHeld {
    pub(crate) run: u64,
    pub(crate) id: Option<String>,
    pub(crate) value: Option<String>,
    /// When the run was due. Unix milliseconds.
    pub(crate) at: i64,
    /// The first being 1.
    pub(crate) attempt: u64,
    pub(crate) group: Option<String>,
    pub(crate) cancelled: bool,
    /// A run that fails now fails its job for good.
    pub(crate) last_attempt: bool,
    /// Its last run ended without an answer: ask the check before the handler.
    pub(crate) ask: bool,
    /// With ask: no attempt is left, and the handler does not run.
    pub(crate) spent: bool,
}

#[cfg(feature = "jobs")]
impl Message for JobsHeld {
    const NAME: &'static str = "jobs.Held";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.run = codec::uint(r, "run")?,
                2 => message.id = Some(codec::str(r, "id")?),
                3 => message.value = Some(codec::str(r, "value")?),
                4 => message.at = codec::int(r, "at")?,
                5 => message.attempt = codec::uint(r, "attempt")?,
                6 => message.group = Some(codec::str(r, "group")?),
                7 => message.cancelled = codec::bool(r, "cancelled")?,
                8 => message.last_attempt = codec::bool(r, "lastAttempt")?,
                9 => message.ask = codec::bool(r, "ask")?,
                10 => message.spent = codec::bool(r, "spent")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.run != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.run);
        }
        if let Some(id) = &self.id {
            map.field(out, 2);
            codec::write_str(out, id);
        }
        if let Some(value) = &self.value {
            map.field(out, 3);
            codec::write_str(out, value);
        }
        if self.at != 0 {
            map.field(out, 4);
            codec::write_int(out, &self.at);
        }
        if self.attempt != 0 {
            map.field(out, 5);
            codec::write_uint(out, &self.attempt);
        }
        if let Some(group) = &self.group {
            map.field(out, 6);
            codec::write_str(out, group);
        }
        if self.cancelled {
            map.field(out, 7);
            codec::write_bool(out, &self.cancelled);
        }
        if self.last_attempt {
            map.field(out, 8);
            codec::write_bool(out, &self.last_attempt);
        }
        if self.ask {
            map.field(out, 9);
            codec::write_bool(out, &self.ask);
        }
        if self.spent {
            map.field(out, 10);
            codec::write_bool(out, &self.spent);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + self.id.as_ref().map_or(0, |id| 1 + 5 + id.len())
            + self.value.as_ref().map_or(0, |value| 1 + 5 + value.len())
            + 10
            + 10
            + self.group.as_ref().map_or(0, |group| 1 + 5 + group.len())
            + 2
            + 2
            + 2
            + 2
    }

    fn is_zero(&self) -> bool {
        self.run == 0
            && self.id.is_none()
            && self.value.is_none()
            && self.at == 0
            && self.attempt == 0
            && self.group.is_none()
            && !self.cancelled
            && !self.last_attempt
            && !self.ask
            && !self.spent
    }
}

/// The client's answer for a held job: how its run ended, or how far it got,
/// which settles nothing; or a stop, which names no run. An answer for a job a
/// cancel took settles nothing.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsAnswer {
    pub(crate) run: u64,
    /// Done, retry, snooze, fail, wait, not-done, unknown, back, progress or stop.
    pub(crate) how: String,
    /// When a retry or a snooze runs again; a retry without one waits its backoff. Unix milliseconds.
    pub(crate) at: Option<i64>,
    /// Why a retry or a failure.
    pub(crate) error: Option<String>,
    /// 4 KiB at most.
    pub(crate) progress: Option<String>,
    /// From now on the server's clock; not beside at. Milliseconds.
    pub(crate) delay: Option<u64>,
    /// With done, an alert's: whether its condition holds, which an alert's done says and no other's.
    pub(crate) holds: Option<bool>,
    /// With done: what came of the job, 1 MiB at most.
    pub(crate) result: Option<String>,
    /// With retry: the run ended without an answer, as a throw does, and nobody knows what it did.
    pub(crate) unanswered: bool,
    /// With wait: the answer the job waits for.
    pub(crate) name: Option<String>,
    /// With wait: for how long from its first wait; without an end when absent. Milliseconds.
    pub(crate) timeout: Option<u64>,
}

#[cfg(feature = "jobs")]
impl Message for JobsAnswer {
    const NAME: &'static str = "jobs.Answer";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.run = codec::uint(r, "run")?,
                2 => message.how = codec::str(r, "how")?,
                3 => message.at = Some(codec::int(r, "at")?),
                4 => message.error = Some(codec::str(r, "error")?),
                5 => message.progress = Some(codec::str(r, "progress")?),
                6 => message.delay = Some(codec::uint(r, "delay")?),
                7 => message.holds = Some(codec::bool(r, "holds")?),
                8 => message.result = Some(codec::str(r, "result")?),
                9 => message.unanswered = codec::bool(r, "unanswered")?,
                10 => message.name = Some(codec::str(r, "name")?),
                11 => message.timeout = Some(codec::uint(r, "timeout")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.run != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.run);
        }
        if !self.how.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.how);
        }
        if let Some(at) = &self.at {
            map.field(out, 3);
            codec::write_int(out, at);
        }
        if let Some(error) = &self.error {
            map.field(out, 4);
            codec::write_str(out, error);
        }
        if let Some(progress) = &self.progress {
            map.field(out, 5);
            codec::write_str(out, progress);
        }
        if let Some(delay) = &self.delay {
            map.field(out, 6);
            codec::write_uint(out, delay);
        }
        if let Some(holds) = &self.holds {
            map.field(out, 7);
            codec::write_bool(out, holds);
        }
        if let Some(result) = &self.result {
            map.field(out, 8);
            codec::write_str(out, result);
        }
        if self.unanswered {
            map.field(out, 9);
            codec::write_bool(out, &self.unanswered);
        }
        if let Some(name) = &self.name {
            map.field(out, 10);
            codec::write_str(out, name);
        }
        if let Some(timeout) = &self.timeout {
            map.field(out, 11);
            codec::write_uint(out, timeout);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.how.len()
            + self.at.map_or(0, |_| 10)
            + self.error.as_ref().map_or(0, |error| 1 + 5 + error.len())
            + self.progress.as_ref().map_or(0, |progress| 1 + 5 + progress.len())
            + self.delay.map_or(0, |_| 10)
            + self.holds.map_or(0, |_| 2)
            + self.result.as_ref().map_or(0, |result| 1 + 5 + result.len())
            + 2
            + self.name.as_ref().map_or(0, |name| 1 + 5 + name.len())
            + self.timeout.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.run == 0
            && self.how.is_empty()
            && self.at.is_none()
            && self.error.is_none()
            && self.progress.is_none()
            && self.delay.is_none()
            && self.holds.is_none()
            && self.result.is_none()
            && !self.unanswered
            && self.name.is_none()
            && self.timeout.is_none()
    }
}

/// A step of a held job's run: jobs.step asks for its kept answer, jobs.keep
/// keeps one.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsStep {
    pub(crate) run: u64,
    /// 1 to 256 bytes.
    pub(crate) name: String,
    /// Jobs.keep's: 1 MiB at most.
    pub(crate) answer: Option<String>,
}

#[cfg(feature = "jobs")]
impl Message for JobsStep {
    const NAME: &'static str = "jobs.Step";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.run = codec::uint(r, "run")?,
                2 => message.name = codec::str(r, "name")?,
                3 => message.answer = Some(codec::str(r, "answer")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.run != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.run);
        }
        if !self.name.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.name);
        }
        if let Some(answer) = &self.answer {
            map.field(out, 3);
            codec::write_str(out, answer);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.name.len()
            + self.answer.as_ref().map_or(0, |answer| 1 + 5 + answer.len())
    }

    fn is_zero(&self) -> bool {
        self.run == 0
            && self.name.is_empty()
            && self.answer.is_none()
    }
}

#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsKept {
    pub(crate) found: bool,
    pub(crate) answer: Option<String>,
}

#[cfg(feature = "jobs")]
impl Message for JobsKept {
    const NAME: &'static str = "jobs.Kept";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.found = codec::bool(r, "found")?,
                2 => message.answer = Some(codec::str(r, "answer")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.found {
            map.field(out, 1);
            codec::write_bool(out, &self.found);
        }
        if let Some(answer) = &self.answer {
            map.field(out, 2);
            codec::write_str(out, answer);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
            + self.answer.as_ref().map_or(0, |answer| 1 + 5 + answer.len())
    }

    fn is_zero(&self) -> bool {
        !self.found
            && self.answer.is_none()
    }
}

/// Looks for the answer a held job's run waits for.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsAwait {
    pub(crate) run: u64,
    /// 1 to 256 bytes.
    pub(crate) name: String,
}

#[cfg(feature = "jobs")]
impl Message for JobsAwait {
    const NAME: &'static str = "jobs.Await";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.run = codec::uint(r, "run")?,
                2 => message.name = codec::str(r, "name")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.run != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.run);
        }
        if !self.name.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.name);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.name.len()
    }

    fn is_zero(&self) -> bool {
        self.run == 0
            && self.name.is_empty()
    }
}

/// What a run that comes to a wait finds: the answer; or the wait over, without
/// one; or neither, and the client ends the run with how wait.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsAwaited {
    pub(crate) found: bool,
    pub(crate) answer: Option<String>,
    pub(crate) over: bool,
}

#[cfg(feature = "jobs")]
impl Message for JobsAwaited {
    const NAME: &'static str = "jobs.Awaited";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.found = codec::bool(r, "found")?,
                2 => message.answer = Some(codec::str(r, "answer")?),
                3 => message.over = codec::bool(r, "over")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.found {
            map.field(out, 1);
            codec::write_bool(out, &self.found);
        }
        if let Some(answer) = &self.answer {
            map.field(out, 2);
            codec::write_str(out, answer);
        }
        if self.over {
            map.field(out, 3);
            codec::write_bool(out, &self.over);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
            + self.answer.as_ref().map_or(0, |answer| 1 + 5 + answer.len())
            + 2
    }

    fn is_zero(&self) -> bool {
        !self.found
            && self.answer.is_none()
            && !self.over
    }
}

/// An answer given to the job under an id, which its run waits for by name.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsAnswerTo {
    pub(crate) handle: u64,
    pub(crate) id: String,
    /// 1 to 256 bytes.
    pub(crate) name: String,
    /// 1 MiB at most.
    pub(crate) answer: String,
}

#[cfg(feature = "jobs")]
impl Message for JobsAnswerTo {
    const NAME: &'static str = "jobs.AnswerTo";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.id = codec::str(r, "id")?,
                3 => message.name = codec::str(r, "name")?,
                4 => message.answer = codec::str(r, "answer")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.id.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.id);
        }
        if !self.name.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.name);
        }
        if !self.answer.is_empty() {
            map.field(out, 4);
            codec::write_str(out, &self.answer);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.id.len()
            + 1 + 5 + self.name.len()
            + 1 + 5 + self.answer.len()
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.id.is_empty()
            && self.name.is_empty()
            && self.answer.is_empty()
    }
}

/// What a person says of a job in the state unknown: done, with a result, or
/// not done, after which it runs again or, with no attempt left, fails.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsSettle {
    pub(crate) handle: u64,
    pub(crate) id: String,
    pub(crate) done: bool,
    /// With done alone.
    pub(crate) result: Option<String>,
}

#[cfg(feature = "jobs")]
impl Message for JobsSettle {
    const NAME: &'static str = "jobs.Settle";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.id = codec::str(r, "id")?,
                3 => message.done = codec::bool(r, "done")?,
                4 => message.result = Some(codec::str(r, "result")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.id.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.id);
        }
        if self.done {
            map.field(out, 3);
            codec::write_bool(out, &self.done);
        }
        if let Some(result) = &self.result {
            map.field(out, 4);
            codec::write_str(out, result);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.id.len()
            + 2
            + self.result.as_ref().map_or(0, |result| 1 + 5 + result.len())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.id.is_empty()
            && !self.done
            && self.result.is_none()
    }
}

/// The runs of a queue or a schedule that keeps them, the last started first.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsRuns {
    pub(crate) handle: u64,
    /// One job's.
    pub(crate) id: Option<String>,
    /// The page before's next.
    pub(crate) after: Option<String>,
    /// 100 when absent, 1000 at most.
    pub(crate) limit: Option<u64>,
}

#[cfg(feature = "jobs")]
impl Message for JobsRuns {
    const NAME: &'static str = "jobs.Runs";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.id = Some(codec::str(r, "id")?),
                3 => message.after = Some(codec::str(r, "after")?),
                4 => message.limit = Some(codec::uint(r, "limit")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if let Some(id) = &self.id {
            map.field(out, 2);
            codec::write_str(out, id);
        }
        if let Some(after) = &self.after {
            map.field(out, 3);
            codec::write_str(out, after);
        }
        if let Some(limit) = &self.limit {
            map.field(out, 4);
            codec::write_uint(out, limit);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + self.id.as_ref().map_or(0, |id| 1 + 5 + id.len())
            + self.after.as_ref().map_or(0, |after| 1 + 5 + after.len())
            + self.limit.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.id.is_none()
            && self.after.is_none()
            && self.limit.is_none()
    }
}

#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsPastRun {
    pub(crate) id: Option<String>,
    /// When it was due. Unix milliseconds.
    pub(crate) at: i64,
    pub(crate) attempt: u64,
    /// Unix milliseconds.
    pub(crate) started_at: i64,
    /// Absent while it runs. Unix milliseconds.
    pub(crate) ended_at: Option<i64>,
    /// Running, done, failed, retried, snoozed, blocked, unknown, died or cancelled.
    pub(crate) outcome: String,
    pub(crate) error: Option<String>,
    pub(crate) result: Option<String>,
}

#[cfg(feature = "jobs")]
impl Message for JobsPastRun {
    const NAME: &'static str = "jobs.PastRun";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.id = Some(codec::str(r, "id")?),
                2 => message.at = codec::int(r, "at")?,
                3 => message.attempt = codec::uint(r, "attempt")?,
                4 => message.started_at = codec::int(r, "startedAt")?,
                5 => message.ended_at = Some(codec::int(r, "endedAt")?),
                6 => message.outcome = codec::str(r, "outcome")?,
                7 => message.error = Some(codec::str(r, "error")?),
                8 => message.result = Some(codec::str(r, "result")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(id) = &self.id {
            map.field(out, 1);
            codec::write_str(out, id);
        }
        if self.at != 0 {
            map.field(out, 2);
            codec::write_int(out, &self.at);
        }
        if self.attempt != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.attempt);
        }
        if self.started_at != 0 {
            map.field(out, 4);
            codec::write_int(out, &self.started_at);
        }
        if let Some(ended_at) = &self.ended_at {
            map.field(out, 5);
            codec::write_int(out, ended_at);
        }
        if !self.outcome.is_empty() {
            map.field(out, 6);
            codec::write_str(out, &self.outcome);
        }
        if let Some(error) = &self.error {
            map.field(out, 7);
            codec::write_str(out, error);
        }
        if let Some(result) = &self.result {
            map.field(out, 8);
            codec::write_str(out, result);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.id.as_ref().map_or(0, |id| 1 + 5 + id.len())
            + 10
            + 10
            + 10
            + self.ended_at.map_or(0, |_| 10)
            + 1 + 5 + self.outcome.len()
            + self.error.as_ref().map_or(0, |error| 1 + 5 + error.len())
            + self.result.as_ref().map_or(0, |result| 1 + 5 + result.len())
    }

    fn is_zero(&self) -> bool {
        self.id.is_none()
            && self.at == 0
            && self.attempt == 0
            && self.started_at == 0
            && self.ended_at.is_none()
            && self.outcome.is_empty()
            && self.error.is_none()
            && self.result.is_none()
    }
}

#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsRunsPage {
    pub(crate) runs: Vec<JobsPastRun>,
    pub(crate) next: Option<String>,
}

#[cfg(feature = "jobs")]
impl Message for JobsRunsPage {
    const NAME: &'static str = "jobs.RunsPage";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.runs = codec::list(r, "runs", codec::message::<JobsPastRun>)?,
                2 => message.next = Some(codec::str(r, "next")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.runs.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.runs, codec::write_message);
        }
        if let Some(next) = &self.next {
            map.field(out, 2);
            codec::write_str(out, next);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.runs, codec::message_size)
            + self.next.as_ref().map_or(0, |next| 1 + 5 + next.len())
    }

    fn is_zero(&self) -> bool {
        self.runs.is_empty()
            && self.next.is_none()
    }
}

/// One write of a transaction: an add, a set or an update with its call, or a
/// cancel with its id or its row.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsOp {
    /// Jobs.add, jobs.set, jobs.update, jobs.upsert or jobs.cancel.
    pub(crate) method: u64,
    pub(crate) call: Option<JobsCall>,
    pub(crate) id: Option<JobsId>,
}

#[cfg(feature = "jobs")]
impl Message for JobsOp {
    const NAME: &'static str = "jobs.Op";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.method = codec::uint(r, "method")?,
                2 => message.call = Some(JobsCall::read(r)?),
                3 => message.id = Some(JobsId::read(r)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.method != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.method);
        }
        if let Some(call) = &self.call {
            map.field(out, 2);
            codec::write_message(out, call);
        }
        if let Some(id) = &self.id {
            map.field(out, 3);
            codec::write_message(out, id);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + self.call.as_ref().map_or(0, |call| 1 + call.size())
            + self.id.as_ref().map_or(0, |id| 1 + id.size())
    }

    fn is_zero(&self) -> bool {
        self.method == 0
            && self.call.is_none()
            && self.id.is_none()
    }
}

/// A transaction of jobs.db across the wire: its writes, all applied or none.
/// One that fails names its place in what, as write.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsTx {
    pub(crate) writes: Vec<JobsOp>,
}

#[cfg(feature = "jobs")]
impl Message for JobsTx {
    const NAME: &'static str = "jobs.Tx";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.writes = codec::list(r, "writes", codec::message::<JobsOp>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.writes.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.writes, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.writes, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.writes.is_empty()
    }
}

/// What each write of a transaction did, in their order: whether an add added,
/// an update changed or a cancel found a job; a set changes always.
#[cfg(feature = "jobs")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JobsTxResults {
    pub(crate) outcomes: Vec<JobsChanged>,
}

#[cfg(feature = "jobs")]
impl Message for JobsTxResults {
    const NAME: &'static str = "jobs.TxResults";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.outcomes = codec::list(r, "outcomes", codec::message::<JobsChanged>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.outcomes.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.outcomes, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.outcomes, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.outcomes.is_empty()
    }
}

/// Opens a bucket of values by key. Its keys expire ttl after they are written,
/// or idle after they were last read or written; not both.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvBucketOpen {
    /// [a-z0-9][a-z0-9_-]{0,63}.
    pub(crate) name: String,
    /// Milliseconds.
    pub(crate) ttl: Option<u64>,
    /// Milliseconds.
    pub(crate) idle: Option<u64>,
    /// A database's handle: the bucket lives in its file; kv.db when absent.
    pub(crate) database: Option<u64>,
    /// Its values are sealed with the server's encryption key; a read connection opens none.
    pub(crate) encrypted: bool,
}

#[cfg(feature = "kv")]
impl Message for KvBucketOpen {
    const NAME: &'static str = "kv.BucketOpen";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.ttl = Some(codec::uint(r, "ttl")?),
                3 => message.idle = Some(codec::uint(r, "idle")?),
                4 => message.database = Some(codec::uint(r, "database")?),
                5 => message.encrypted = codec::bool(r, "encrypted")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if let Some(ttl) = &self.ttl {
            map.field(out, 2);
            codec::write_uint(out, ttl);
        }
        if let Some(idle) = &self.idle {
            map.field(out, 3);
            codec::write_uint(out, idle);
        }
        if let Some(database) = &self.database {
            map.field(out, 4);
            codec::write_uint(out, database);
        }
        if self.encrypted {
            map.field(out, 5);
            codec::write_bool(out, &self.encrypted);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + self.ttl.map_or(0, |_| 10)
            + self.idle.map_or(0, |_| 10)
            + self.database.map_or(0, |_| 10)
            + 2
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.ttl.is_none()
            && self.idle.is_none()
            && self.database.is_none()
            && !self.encrypted
    }
}

/// A call on one key of a handle's branch.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvCall {
    pub(crate) handle: u64,
    /// The branch's owners, outermost first; the bucket's root when empty.
    pub(crate) under: Vec<String>,
    pub(crate) key: String,
    /// What a set or a create writes.
    pub(crate) value: Option<Row>,
    /// The expiry a write gives, or how long a pause lasts, from now. Milliseconds.
    pub(crate) ttl: Option<u64>,
    /// The expiry a write gives, or when a pause ends, as a time; a pause takes one of the two. Unix milliseconds.
    pub(crate) expires_at: Option<i64>,
    /// The version the key must still be at.
    pub(crate) if_version: Option<Vec<u8>>,
    /// What a counter adds; the requests or uses a limit is asked for, the uses a charge counts, 1 when absent.
    pub(crate) n: Option<i64>,
    /// The JSON a once's answer is made from: one made from another is a conflict, kept or still being made.
    pub(crate) input: Option<Vec<u8>>,
    /// The windows a refund's uses were counted in, as an allow or a charge answered them, their names and resets alone; every window there is now when empty.
    pub(crate) windows: Vec<KvWindowUse>,
    /// How long an allow of a rate limit waits for its turn in the key's line; not at all when absent. Milliseconds.
    pub(crate) wait: Option<u64>,
}

#[cfg(feature = "kv")]
impl Message for KvCall {
    const NAME: &'static str = "kv.Call";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.under = codec::list(r, "under", codec::key)?,
                3 => message.key = codec::key(r, "key")?,
                4 => message.value = Some(codec::row(r, "value")?),
                5 => message.ttl = Some(codec::uint(r, "ttl")?),
                6 => message.expires_at = Some(codec::int(r, "expiresAt")?),
                7 => message.if_version = Some(codec::bin(r, "ifVersion")?),
                8 => message.n = Some(codec::int(r, "n")?),
                9 => message.input = Some(codec::bin(r, "input")?),
                10 => message.windows = codec::list(r, "windows", codec::message::<KvWindowUse>)?,
                11 => message.wait = Some(codec::uint(r, "wait")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.under.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.under, codec::write_str);
        }
        if !self.key.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.key);
        }
        if let Some(value) = &self.value {
            map.field(out, 4);
            codec::write_row(out, value);
        }
        if let Some(ttl) = &self.ttl {
            map.field(out, 5);
            codec::write_uint(out, ttl);
        }
        if let Some(expires_at) = &self.expires_at {
            map.field(out, 6);
            codec::write_int(out, expires_at);
        }
        if let Some(if_version) = &self.if_version {
            map.field(out, 7);
            codec::write_bin(out, if_version);
        }
        if let Some(n) = &self.n {
            map.field(out, 8);
            codec::write_int(out, n);
        }
        if let Some(input) = &self.input {
            map.field(out, 9);
            codec::write_bin(out, input);
        }
        if !self.windows.is_empty() {
            map.field(out, 10);
            codec::write_list(out, &self.windows, codec::write_message);
        }
        if let Some(wait) = &self.wait {
            map.field(out, 11);
            codec::write_uint(out, wait);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.under, |item| 5 + item.len())
            + 1 + 5 + self.key.len()
            + self.value.as_ref().map_or(0, |value| 1 + codec::row_size(value))
            + self.ttl.map_or(0, |_| 10)
            + self.expires_at.map_or(0, |_| 10)
            + self.if_version.as_ref().map_or(0, |if_version| 1 + 5 + if_version.len())
            + self.n.map_or(0, |_| 10)
            + self.input.as_ref().map_or(0, |input| 1 + 5 + input.len())
            + 1 + codec::list_size(&self.windows, codec::message_size)
            + self.wait.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.under.is_empty()
            && self.key.is_empty()
            && self.value.is_none()
            && self.ttl.is_none()
            && self.expires_at.is_none()
            && self.if_version.is_none()
            && self.n.is_none()
            && self.input.is_none()
            && self.windows.is_empty()
            && self.wait.is_none()
    }
}

/// A key's value with what a conditional write needs.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvEntry {
    pub(crate) found: bool,
    pub(crate) value: Option<Row>,
    /// Compared only for equality.
    pub(crate) version: Option<Vec<u8>>,
    /// Absent for a key that never expires. Unix milliseconds.
    pub(crate) expires_at: Option<i64>,
    /// A page's entry alone.
    pub(crate) key: Option<String>,
}

#[cfg(feature = "kv")]
impl Message for KvEntry {
    const NAME: &'static str = "kv.Entry";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.found = codec::bool(r, "found")?,
                2 => message.value = Some(codec::row(r, "value")?),
                3 => message.version = Some(codec::bin(r, "version")?),
                4 => message.expires_at = Some(codec::int(r, "expiresAt")?),
                5 => message.key = Some(codec::key(r, "key")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.found {
            map.field(out, 1);
            codec::write_bool(out, &self.found);
        }
        if let Some(value) = &self.value {
            map.field(out, 2);
            codec::write_row(out, value);
        }
        if let Some(version) = &self.version {
            map.field(out, 3);
            codec::write_bin(out, version);
        }
        if let Some(expires_at) = &self.expires_at {
            map.field(out, 4);
            codec::write_int(out, expires_at);
        }
        if let Some(key) = &self.key {
            map.field(out, 5);
            codec::write_str(out, key);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
            + self.value.as_ref().map_or(0, |value| 1 + codec::row_size(value))
            + self.version.as_ref().map_or(0, |version| 1 + 5 + version.len())
            + self.expires_at.map_or(0, |_| 10)
            + self.key.as_ref().map_or(0, |key| 1 + 5 + key.len())
    }

    fn is_zero(&self) -> bool {
        !self.found
            && self.value.is_none()
            && self.version.is_none()
            && self.expires_at.is_none()
            && self.key.is_none()
    }
}

/// What a write left: whether it wrote, and the version and expiry the key has
/// now, the live key's own when a create found one.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvWritten {
    pub(crate) written: bool,
    pub(crate) version: Vec<u8>,
    /// Unix milliseconds.
    pub(crate) expires_at: Option<i64>,
}

#[cfg(feature = "kv")]
impl Message for KvWritten {
    const NAME: &'static str = "kv.Written";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.written = codec::bool(r, "written")?,
                2 => message.version = codec::bin(r, "version")?,
                3 => message.expires_at = Some(codec::int(r, "expiresAt")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.written {
            map.field(out, 1);
            codec::write_bool(out, &self.written);
        }
        if !self.version.is_empty() {
            map.field(out, 2);
            codec::write_bin(out, &self.version);
        }
        if let Some(expires_at) = &self.expires_at {
            map.field(out, 3);
            codec::write_int(out, expires_at);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
            + 1 + 5 + self.version.len()
            + self.expires_at.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        !self.written
            && self.version.is_empty()
            && self.expires_at.is_none()
    }
}

#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvFound {
    pub(crate) found: bool,
}

#[cfg(feature = "kv")]
impl Message for KvFound {
    const NAME: &'static str = "kv.Found";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.found = codec::bool(r, "found")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.found {
            map.field(out, 1);
            codec::write_bool(out, &self.found);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
    }

    fn is_zero(&self) -> bool {
        !self.found
    }
}

/// How many values a reseal sealed again with the sealing key.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvResealed {
    pub(crate) count: u64,
}

#[cfg(feature = "kv")]
impl Message for KvResealed {
    const NAME: &'static str = "kv.Resealed";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.count = codec::uint(r, "count")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.count != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.count);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
    }

    fn is_zero(&self) -> bool {
        self.count == 0
    }
}

/// A branch of a handle, for a clear, a reseal or a count; a clear and a reseal
/// take once's answers too.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvBranch {
    pub(crate) handle: u64,
    pub(crate) under: Vec<String>,
}

#[cfg(feature = "kv")]
impl Message for KvBranch {
    const NAME: &'static str = "kv.Branch";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.under = codec::list(r, "under", codec::key)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.under.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.under, codec::write_str);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.under, |item| 5 + item.len())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.under.is_empty()
    }
}

/// A page of a branch's own keys, in the byte order of their text.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvList {
    pub(crate) handle: u64,
    pub(crate) under: Vec<String>,
    /// The key the page starts after.
    pub(crate) after: Option<String>,
    /// 100 when absent, 1000 at most.
    pub(crate) limit: Option<u64>,
}

#[cfg(feature = "kv")]
impl Message for KvList {
    const NAME: &'static str = "kv.List";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.under = codec::list(r, "under", codec::key)?,
                3 => message.after = Some(codec::key(r, "after")?),
                4 => message.limit = Some(codec::uint(r, "limit")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.under.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.under, codec::write_str);
        }
        if let Some(after) = &self.after {
            map.field(out, 3);
            codec::write_str(out, after);
        }
        if let Some(limit) = &self.limit {
            map.field(out, 4);
            codec::write_uint(out, limit);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.under, |item| 5 + item.len())
            + self.after.as_ref().map_or(0, |after| 1 + 5 + after.len())
            + self.limit.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.under.is_empty()
            && self.after.is_none()
            && self.limit.is_none()
    }
}

/// A page of entries, as many as the limit asks and the body holds, and where
/// the next page starts, when there is one.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvPage {
    pub(crate) entries: Vec<KvEntry>,
    pub(crate) next: Option<String>,
}

#[cfg(feature = "kv")]
impl Message for KvPage {
    const NAME: &'static str = "kv.Page";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.entries = codec::list(r, "entries", codec::message::<KvEntry>)?,
                2 => message.next = Some(codec::key(r, "next")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.entries.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.entries, codec::write_message);
        }
        if let Some(next) = &self.next {
            map.field(out, 2);
            codec::write_str(out, next);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.entries, codec::message_size)
            + self.next.as_ref().map_or(0, |next| 1 + 5 + next.len())
    }

    fn is_zero(&self) -> bool {
        self.entries.is_empty()
            && self.next.is_none()
    }
}

/// Opens counters: numbers by key that only add up.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvCountersOpen {
    pub(crate) name: String,
    /// A counter lasts this long from its first add. Milliseconds.
    pub(crate) ttl: Option<u64>,
    /// Kept in memory and written every span; each add written when absent. Milliseconds.
    pub(crate) flush_every: Option<u64>,
}

#[cfg(feature = "kv")]
impl Message for KvCountersOpen {
    const NAME: &'static str = "kv.CountersOpen";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.ttl = Some(codec::uint(r, "ttl")?),
                3 => message.flush_every = Some(codec::uint(r, "flushEvery")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if let Some(ttl) = &self.ttl {
            map.field(out, 2);
            codec::write_uint(out, ttl);
        }
        if let Some(flush_every) = &self.flush_every {
            map.field(out, 3);
            codec::write_uint(out, flush_every);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + self.ttl.map_or(0, |_| 10)
            + self.flush_every.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.ttl.is_none()
            && self.flush_every.is_none()
    }
}

/// A counter's value, or how many keys a branch holds.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvCount {
    pub(crate) value: i64,
}

#[cfg(feature = "kv")]
impl Message for KvCount {
    const NAME: &'static str = "kv.Count";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.value = codec::int(r, "value")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.value != 0 {
            map.field(out, 1);
            codec::write_int(out, &self.value);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
    }

    fn is_zero(&self) -> bool {
        self.value == 0
    }
}

/// Opens a rate limit: rate requests a key every per, burst at once.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvRateLimitOpen {
    pub(crate) name: String,
    pub(crate) rate: u64,
    /// Milliseconds.
    pub(crate) per: u64,
    /// The rate when absent.
    pub(crate) burst: Option<u64>,
}

#[cfg(feature = "kv")]
impl Message for KvRateLimitOpen {
    const NAME: &'static str = "kv.RateLimitOpen";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.rate = codec::uint(r, "rate")?,
                3 => message.per = codec::uint(r, "per")?,
                4 => message.burst = Some(codec::uint(r, "burst")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if self.rate != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.rate);
        }
        if self.per != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.per);
        }
        if let Some(burst) = &self.burst {
            map.field(out, 4);
            codec::write_uint(out, burst);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 10
            + 10
            + self.burst.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.rate == 0
            && self.per == 0
            && self.burst.is_none()
    }
}

/// One window of a quota: a key may use up to limit every per from its first
/// use, or every local day, week or month of a time zone.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvWindow {
    /// [a-z][a-z0-9_]{0,31}.
    pub(crate) name: String,
    pub(crate) limit: u64,
    /// 0 beside a calendar. Milliseconds.
    pub(crate) per: u64,
    /// Day, week or month, in the place of per; with timeZone.
    pub(crate) calendar: Option<String>,
    /// An IANA name, Europe/Moscow.
    pub(crate) time_zone: Option<String>,
}

#[cfg(feature = "kv")]
impl Message for KvWindow {
    const NAME: &'static str = "kv.Window";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.limit = codec::uint(r, "limit")?,
                3 => message.per = codec::uint(r, "per")?,
                4 => message.calendar = Some(codec::str(r, "calendar")?),
                5 => message.time_zone = Some(codec::str(r, "timeZone")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if self.limit != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.limit);
        }
        if self.per != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.per);
        }
        if let Some(calendar) = &self.calendar {
            map.field(out, 4);
            codec::write_str(out, calendar);
        }
        if let Some(time_zone) = &self.time_zone {
            map.field(out, 5);
            codec::write_str(out, time_zone);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 10
            + 10
            + self.calendar.as_ref().map_or(0, |calendar| 1 + 5 + calendar.len())
            + self.time_zone.as_ref().map_or(0, |time_zone| 1 + 5 + time_zone.len())
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.limit == 0
            && self.per == 0
            && self.calendar.is_none()
            && self.time_zone.is_none()
    }
}

#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvQuotaOpen {
    pub(crate) name: String,
    /// One to eight.
    pub(crate) windows: Vec<KvWindow>,
}

#[cfg(feature = "kv")]
impl Message for KvQuotaOpen {
    const NAME: &'static str = "kv.QuotaOpen";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.windows = codec::list(r, "windows", codec::message::<KvWindow>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.windows.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.windows, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + codec::list_size(&self.windows, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.windows.is_empty()
    }
}

/// One window of a quota as a key stands in it.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvWindowUse {
    pub(crate) name: String,
    pub(crate) used: u64,
    pub(crate) limit: u64,
    pub(crate) left: u64,
    /// Absent for a span not started. Unix milliseconds.
    pub(crate) resets_at: Option<i64>,
}

#[cfg(feature = "kv")]
impl Message for KvWindowUse {
    const NAME: &'static str = "kv.WindowUse";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.used = codec::uint(r, "used")?,
                3 => message.limit = codec::uint(r, "limit")?,
                4 => message.left = codec::uint(r, "left")?,
                5 => message.resets_at = Some(codec::int(r, "resetsAt")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if self.used != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.used);
        }
        if self.limit != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.limit);
        }
        if self.left != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.left);
        }
        if let Some(resets_at) = &self.resets_at {
            map.field(out, 5);
            codec::write_int(out, resets_at);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 10
            + 10
            + 10
            + self.resets_at.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.used == 0
            && self.limit == 0
            && self.left == 0
            && self.resets_at.is_none()
    }
}

/// What a rate limit or a quota answers a request.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvAllowance {
    pub(crate) ok: bool,
    /// How many more would pass now.
    pub(crate) left: u64,
    /// When the request would pass; absent when it did. Unix milliseconds.
    pub(crate) retry_at: Option<i64>,
    /// A quota's, in the order it names them.
    pub(crate) windows: Vec<KvWindowUse>,
}

#[cfg(feature = "kv")]
impl Message for KvAllowance {
    const NAME: &'static str = "kv.Allowance";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.ok = codec::bool(r, "ok")?,
                2 => message.left = codec::uint(r, "left")?,
                3 => message.retry_at = Some(codec::int(r, "retryAt")?),
                4 => message.windows = codec::list(r, "windows", codec::message::<KvWindowUse>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.ok {
            map.field(out, 1);
            codec::write_bool(out, &self.ok);
        }
        if self.left != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.left);
        }
        if let Some(retry_at) = &self.retry_at {
            map.field(out, 3);
            codec::write_int(out, retry_at);
        }
        if !self.windows.is_empty() {
            map.field(out, 4);
            codec::write_list(out, &self.windows, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
            + 10
            + self.retry_at.map_or(0, |_| 10)
            + 1 + codec::list_size(&self.windows, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        !self.ok
            && self.left == 0
            && self.retry_at.is_none()
            && self.windows.is_empty()
    }
}

/// Opens once's answers: a function run once a key, its answer kept. Only a
/// client that reads refresh sends fresh, so an older one is never handed a
/// build in the background.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvOnceOpen {
    pub(crate) name: String,
    /// A day when absent. Milliseconds.
    pub(crate) keep: Option<u64>,
    /// How long an answer is answered without making a new one, shorter than keep. Milliseconds.
    pub(crate) fresh: Option<u64>,
    /// The client reads age and stale; an older one sends none and is sent neither.
    pub(crate) aged: bool,
    /// Its answers are sealed with the server's encryption key; a read connection opens none.
    pub(crate) encrypted: bool,
    /// A database's handle: the answers live in its file, and join its transactions; kv.db when absent.
    pub(crate) database: Option<u64>,
}

#[cfg(feature = "kv")]
impl Message for KvOnceOpen {
    const NAME: &'static str = "kv.OnceOpen";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.keep = Some(codec::uint(r, "keep")?),
                3 => message.fresh = Some(codec::uint(r, "fresh")?),
                4 => message.aged = codec::bool(r, "aged")?,
                5 => message.encrypted = codec::bool(r, "encrypted")?,
                6 => message.database = Some(codec::uint(r, "database")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if let Some(keep) = &self.keep {
            map.field(out, 2);
            codec::write_uint(out, keep);
        }
        if let Some(fresh) = &self.fresh {
            map.field(out, 3);
            codec::write_uint(out, fresh);
        }
        if self.aged {
            map.field(out, 4);
            codec::write_bool(out, &self.aged);
        }
        if self.encrypted {
            map.field(out, 5);
            codec::write_bool(out, &self.encrypted);
        }
        if let Some(database) = &self.database {
            map.field(out, 6);
            codec::write_uint(out, database);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + self.keep.map_or(0, |_| 10)
            + self.fresh.map_or(0, |_| 10)
            + 2
            + 2
            + self.database.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.keep.is_none()
            && self.fresh.is_none()
            && !self.aged
            && !self.encrypted
            && self.database.is_none()
    }
}

/// An answer of once: in the server's RESPONSE, found when one was kept, and
/// otherwise the run is the client's; in the client's last DATA, found with the
/// answer to keep, or not found when the function failed. A RESPONSE found
/// with refresh leaves the stream open: the client answers its caller with the
/// kept answer at once, makes the new one in the background, and sends it as
/// its last DATA, or not found when it failed, which keeps the kept one.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvAnswer {
    pub(crate) found: bool,
    pub(crate) value: Option<Row>,
    /// How old the kept answer is, to a handle opened aged. Milliseconds.
    pub(crate) age: Option<u64>,
    /// Older than the handle's fresh.
    pub(crate) stale: bool,
    /// The client makes the new answer in the background.
    pub(crate) refresh: bool,
}

#[cfg(feature = "kv")]
impl Message for KvAnswer {
    const NAME: &'static str = "kv.Answer";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.found = codec::bool(r, "found")?,
                2 => message.value = Some(codec::row(r, "value")?),
                3 => message.age = Some(codec::uint(r, "age")?),
                4 => message.stale = codec::bool(r, "stale")?,
                5 => message.refresh = codec::bool(r, "refresh")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.found {
            map.field(out, 1);
            codec::write_bool(out, &self.found);
        }
        if let Some(value) = &self.value {
            map.field(out, 2);
            codec::write_row(out, value);
        }
        if let Some(age) = &self.age {
            map.field(out, 3);
            codec::write_uint(out, age);
        }
        if self.stale {
            map.field(out, 4);
            codec::write_bool(out, &self.stale);
        }
        if self.refresh {
            map.field(out, 5);
            codec::write_bool(out, &self.refresh);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
            + self.value.as_ref().map_or(0, |value| 1 + codec::row_size(value))
            + self.age.map_or(0, |_| 10)
            + 2
            + 2
    }

    fn is_zero(&self) -> bool {
        !self.found
            && self.value.is_none()
            && self.age.is_none()
            && !self.stale
            && !self.refresh
    }
}

/// The end of a run a database's transaction claimed: what it answered, kept in
/// the transaction's commit, or not found when its function failed, which lets
/// the transaction run the key again.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvKept {
    pub(crate) handle: u64,
    pub(crate) under: Vec<String>,
    pub(crate) key: String,
    pub(crate) found: bool,
    pub(crate) value: Option<Row>,
}

#[cfg(feature = "kv")]
impl Message for KvKept {
    const NAME: &'static str = "kv.Kept";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.under = codec::list(r, "under", codec::key)?,
                3 => message.key = codec::key(r, "key")?,
                4 => message.found = codec::bool(r, "found")?,
                5 => message.value = Some(codec::row(r, "value")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.under.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.under, codec::write_str);
        }
        if !self.key.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.key);
        }
        if self.found {
            map.field(out, 4);
            codec::write_bool(out, &self.found);
        }
        if let Some(value) = &self.value {
            map.field(out, 5);
            codec::write_row(out, value);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.under, |item| 5 + item.len())
            + 1 + 5 + self.key.len()
            + 2
            + self.value.as_ref().map_or(0, |value| 1 + codec::row_size(value))
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.under.is_empty()
            && self.key.is_empty()
            && !self.found
            && self.value.is_none()
    }
}

/// A read a transaction made, which its commit checks: the key still at the
/// version it was found at, or still absent.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvCheck {
    pub(crate) handle: u64,
    pub(crate) under: Vec<String>,
    pub(crate) key: String,
    /// Absent: the read found nothing.
    pub(crate) version: Option<Vec<u8>>,
}

#[cfg(feature = "kv")]
impl Message for KvCheck {
    const NAME: &'static str = "kv.Check";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.under = codec::list(r, "under", codec::key)?,
                3 => message.key = codec::key(r, "key")?,
                4 => message.version = Some(codec::bin(r, "version")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.under.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.under, codec::write_str);
        }
        if !self.key.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.key);
        }
        if let Some(version) = &self.version {
            map.field(out, 4);
            codec::write_bin(out, version);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.under, |item| 5 + item.len())
            + 1 + 5 + self.key.len()
            + self.version.as_ref().map_or(0, |version| 1 + 5 + version.len())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.under.is_empty()
            && self.key.is_empty()
            && self.version.is_none()
    }
}

/// One write of a transaction: the method it is, and its call.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvOp {
    /// Kv.set, kv.create, kv.take, kv.delete, kv.expire, kv.clear or kv.counters.add.
    pub(crate) method: u64,
    pub(crate) call: KvCall,
}

#[cfg(feature = "kv")]
impl Message for KvOp {
    const NAME: &'static str = "kv.Op";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.method = codec::uint(r, "method")?,
                2 => message.call = KvCall::read(r)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.method != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.method);
        }
        if !self.call.is_zero() {
            map.field(out, 2);
            codec::write_message(out, &self.call);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + self.call.size()
    }

    fn is_zero(&self) -> bool {
        self.method == 0
            && self.call.is_zero()
    }
}

/// A transaction across the wire: its reads' checks, then its writes, all
/// applied or none. A failed check or write names its place in what.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvTx {
    pub(crate) checks: Vec<KvCheck>,
    pub(crate) writes: Vec<KvOp>,
}

#[cfg(feature = "kv")]
impl Message for KvTx {
    const NAME: &'static str = "kv.Tx";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.checks = codec::list(r, "checks", codec::message::<KvCheck>)?,
                2 => message.writes = codec::list(r, "writes", codec::message::<KvOp>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.checks.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.checks, codec::write_message);
        }
        if !self.writes.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.writes, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.checks, codec::message_size)
            + 1 + codec::list_size(&self.writes, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.checks.is_empty()
            && self.writes.is_empty()
    }
}

/// What one write of a transaction did.
#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvOutcome {
    /// A take, a delete or an expire found a live key.
    pub(crate) found: bool,
    /// A set or a create wrote.
    pub(crate) written: bool,
    /// What a take took.
    pub(crate) value: Option<Row>,
    pub(crate) version: Option<Vec<u8>>,
    /// Unix milliseconds.
    pub(crate) expires_at: Option<i64>,
    /// A counter's value after its add.
    pub(crate) count: Option<i64>,
}

#[cfg(feature = "kv")]
impl Message for KvOutcome {
    const NAME: &'static str = "kv.Outcome";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.found = codec::bool(r, "found")?,
                2 => message.written = codec::bool(r, "written")?,
                3 => message.value = Some(codec::row(r, "value")?),
                4 => message.version = Some(codec::bin(r, "version")?),
                5 => message.expires_at = Some(codec::int(r, "expiresAt")?),
                6 => message.count = Some(codec::int(r, "count")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.found {
            map.field(out, 1);
            codec::write_bool(out, &self.found);
        }
        if self.written {
            map.field(out, 2);
            codec::write_bool(out, &self.written);
        }
        if let Some(value) = &self.value {
            map.field(out, 3);
            codec::write_row(out, value);
        }
        if let Some(version) = &self.version {
            map.field(out, 4);
            codec::write_bin(out, version);
        }
        if let Some(expires_at) = &self.expires_at {
            map.field(out, 5);
            codec::write_int(out, expires_at);
        }
        if let Some(count) = &self.count {
            map.field(out, 6);
            codec::write_int(out, count);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
            + 2
            + self.value.as_ref().map_or(0, |value| 1 + codec::row_size(value))
            + self.version.as_ref().map_or(0, |version| 1 + 5 + version.len())
            + self.expires_at.map_or(0, |_| 10)
            + self.count.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        !self.found
            && !self.written
            && self.value.is_none()
            && self.version.is_none()
            && self.expires_at.is_none()
            && self.count.is_none()
    }
}

#[cfg(feature = "kv")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KvTxResults {
    pub(crate) outcomes: Vec<KvOutcome>,
}

#[cfg(feature = "kv")]
impl Message for KvTxResults {
    const NAME: &'static str = "kv.TxResults";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.outcomes = codec::list(r, "outcomes", codec::message::<KvOutcome>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.outcomes.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.outcomes, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.outcomes, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.outcomes.is_empty()
    }
}

/// A key of a lock or a semaphore that a holder through a connection asks
/// for, as docs/locks/README.md has it: the lease lasts `ttl` from its grant and
/// from each renewal, so that a holder whose program froze loses it.
#[cfg(feature = "locks")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LocksHold {
    /// Lock or semaphore.
    pub(crate) kind: String,
    /// [a-z0-9][a-z0-9_-]{0,63}.
    pub(crate) name: String,
    /// 1 to 1024 bytes.
    pub(crate) key: String,
    /// How many may hold the key at once: 1 for a lock, 1 to 1000.
    pub(crate) limit: u64,
    /// 1 s to 1 hour. Milliseconds.
    pub(crate) ttl: u64,
    /// From the grant, however the lease is renewed. Milliseconds.
    pub(crate) max_hold: Option<u64>,
    /// 0 takes the key only if it is free. Milliseconds.
    pub(crate) wait: u64,
    /// 16 random bytes: asked again, the lease given answers.
    pub(crate) request: Vec<u8>,
    /// Urgent or background; empty is urgent.
    pub(crate) priority: String,
    /// How many places background holds may take, 1 to limit; 0 for every place.
    pub(crate) background: u64,
    /// A breaker's failed holds in a row that put the key down; 0 for none.
    pub(crate) failures: u64,
    /// How long the key is down once they failed, given with failures. Milliseconds.
    pub(crate) pause: Option<u64>,
}

#[cfg(feature = "locks")]
impl Message for LocksHold {
    const NAME: &'static str = "locks.Hold";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.kind = codec::str(r, "kind")?,
                2 => message.name = codec::str(r, "name")?,
                3 => message.key = codec::str(r, "key")?,
                4 => message.limit = codec::uint(r, "limit")?,
                5 => message.ttl = codec::uint(r, "ttl")?,
                6 => message.max_hold = Some(codec::uint(r, "maxHold")?),
                7 => message.wait = codec::uint(r, "wait")?,
                8 => message.request = codec::bin(r, "request")?,
                9 => message.priority = codec::str(r, "priority")?,
                10 => message.background = codec::uint(r, "background")?,
                11 => message.failures = codec::uint(r, "failures")?,
                12 => message.pause = Some(codec::uint(r, "pause")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.kind.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.kind);
        }
        if !self.name.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.name);
        }
        if !self.key.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.key);
        }
        if self.limit != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.limit);
        }
        if self.ttl != 0 {
            map.field(out, 5);
            codec::write_uint(out, &self.ttl);
        }
        if let Some(max_hold) = &self.max_hold {
            map.field(out, 6);
            codec::write_uint(out, max_hold);
        }
        if self.wait != 0 {
            map.field(out, 7);
            codec::write_uint(out, &self.wait);
        }
        if !self.request.is_empty() {
            map.field(out, 8);
            codec::write_bin(out, &self.request);
        }
        if !self.priority.is_empty() {
            map.field(out, 9);
            codec::write_str(out, &self.priority);
        }
        if self.background != 0 {
            map.field(out, 10);
            codec::write_uint(out, &self.background);
        }
        if self.failures != 0 {
            map.field(out, 11);
            codec::write_uint(out, &self.failures);
        }
        if let Some(pause) = &self.pause {
            map.field(out, 12);
            codec::write_uint(out, pause);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.kind.len()
            + 1 + 5 + self.name.len()
            + 1 + 5 + self.key.len()
            + 10
            + 10
            + self.max_hold.map_or(0, |_| 10)
            + 10
            + 1 + 5 + self.request.len()
            + 1 + 5 + self.priority.len()
            + 10
            + 10
            + self.pause.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.kind.is_empty()
            && self.name.is_empty()
            && self.key.is_empty()
            && self.limit == 0
            && self.ttl == 0
            && self.max_hold.is_none()
            && self.wait == 0
            && self.request.is_empty()
            && self.priority.is_empty()
            && self.background == 0
            && self.failures == 0
            && self.pause.is_none()
    }
}

/// A lease, or the key held by others when the hold would not wait.
#[cfg(feature = "locks")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LocksHeld {
    pub(crate) acquired: bool,
    /// 16 random bytes only its holder learns.
    pub(crate) lease: Vec<u8>,
    /// A decimal integer of up to 128 bits; empty for a semaphore.
    pub(crate) fence: String,
    /// How long until maxHold revokes the lease, from now. Milliseconds.
    pub(crate) revoke_in: Option<u64>,
}

#[cfg(feature = "locks")]
impl Message for LocksHeld {
    const NAME: &'static str = "locks.Held";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.acquired = codec::bool(r, "acquired")?,
                2 => message.lease = codec::bin(r, "lease")?,
                3 => message.fence = codec::str(r, "fence")?,
                4 => message.revoke_in = Some(codec::uint(r, "revokeIn")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.acquired {
            map.field(out, 1);
            codec::write_bool(out, &self.acquired);
        }
        if !self.lease.is_empty() {
            map.field(out, 2);
            codec::write_bin(out, &self.lease);
        }
        if !self.fence.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.fence);
        }
        if let Some(revoke_in) = &self.revoke_in {
            map.field(out, 4);
            codec::write_uint(out, revoke_in);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
            + 1 + 5 + self.lease.len()
            + 1 + 5 + self.fence.len()
            + self.revoke_in.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        !self.acquired
            && self.lease.is_empty()
            && self.fence.is_empty()
            && self.revoke_in.is_none()
    }
}

#[cfg(feature = "locks")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LocksRenew {
    pub(crate) lease: Vec<u8>,
    /// How long the lease lasts from now. Milliseconds.
    pub(crate) ttl: u64,
}

#[cfg(feature = "locks")]
impl Message for LocksRenew {
    const NAME: &'static str = "locks.Renew";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.lease = codec::bin(r, "lease")?,
                2 => message.ttl = codec::uint(r, "ttl")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.lease.is_empty() {
            map.field(out, 1);
            codec::write_bin(out, &self.lease);
        }
        if self.ttl != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.ttl);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.lease.len()
            + 10
    }

    fn is_zero(&self) -> bool {
        self.lease.is_empty()
            && self.ttl == 0
    }
}

#[cfg(feature = "locks")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LocksLease {
    pub(crate) lease: Vec<u8>,
    /// A release: the hold's work failed, which the key's breaker counts.
    pub(crate) failed: bool,
}

#[cfg(feature = "locks")]
impl Message for LocksLease {
    const NAME: &'static str = "locks.Lease";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.lease = codec::bin(r, "lease")?,
                2 => message.failed = codec::bool(r, "failed")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.lease.is_empty() {
            map.field(out, 1);
            codec::write_bin(out, &self.lease);
        }
        if self.failed {
            map.field(out, 2);
            codec::write_bool(out, &self.failed);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.lease.len()
            + 2
    }

    fn is_zero(&self) -> bool {
        self.lease.is_empty()
            && !self.failed
    }
}

/// A key of a lock or a semaphore whose standing is read.
#[cfg(feature = "locks")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LocksStateAsked {
    /// Lock or semaphore.
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) key: String,
}

#[cfg(feature = "locks")]
impl Message for LocksStateAsked {
    const NAME: &'static str = "locks.StateAsked";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.kind = codec::str(r, "kind")?,
                2 => message.name = codec::str(r, "name")?,
                3 => message.key = codec::str(r, "key")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.kind.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.kind);
        }
        if !self.name.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.name);
        }
        if !self.key.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.key);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.kind.len()
            + 1 + 5 + self.name.len()
            + 1 + 5 + self.key.len()
    }

    fn is_zero(&self) -> bool {
        self.kind.is_empty()
            && self.name.is_empty()
            && self.key.is_empty()
    }
}

/// How a key stands: whether what it guards is up, as its breaker says, and its line.
#[cfg(feature = "locks")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LocksState {
    pub(crate) up: bool,
    /// The failure that put the key down. Unix milliseconds.
    pub(crate) down_since: Option<i64>,
    /// Kept until a success after it. Unix milliseconds.
    pub(crate) last_failure: Option<i64>,
    pub(crate) waiting: u64,
    pub(crate) holding: u64,
    /// The failed holds in a row the breaker counts now, reset by a success.
    pub(crate) failures: u64,
}

#[cfg(feature = "locks")]
impl Message for LocksState {
    const NAME: &'static str = "locks.State";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.up = codec::bool(r, "up")?,
                2 => message.down_since = Some(codec::int(r, "downSince")?),
                3 => message.last_failure = Some(codec::int(r, "lastFailure")?),
                4 => message.waiting = codec::uint(r, "waiting")?,
                5 => message.holding = codec::uint(r, "holding")?,
                6 => message.failures = codec::uint(r, "failures")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.up {
            map.field(out, 1);
            codec::write_bool(out, &self.up);
        }
        if let Some(down_since) = &self.down_since {
            map.field(out, 2);
            codec::write_int(out, down_since);
        }
        if let Some(last_failure) = &self.last_failure {
            map.field(out, 3);
            codec::write_int(out, last_failure);
        }
        if self.waiting != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.waiting);
        }
        if self.holding != 0 {
            map.field(out, 5);
            codec::write_uint(out, &self.holding);
        }
        if self.failures != 0 {
            map.field(out, 6);
            codec::write_uint(out, &self.failures);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
            + self.down_since.map_or(0, |_| 10)
            + self.last_failure.map_or(0, |_| 10)
            + 10
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        !self.up
            && self.down_since.is_none()
            && self.last_failure.is_none()
            && self.waiting == 0
            && self.holding == 0
            && self.failures == 0
    }
}

/// What a label's value must be: one of values, none of them with not, the
/// label absent too, or a value that starts with prefix.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsCondition {
    pub(crate) values: Vec<String>,
    pub(crate) not: bool,
    pub(crate) prefix: Option<String>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsCondition {
    const NAME: &'static str = "metrics.Condition";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.values = codec::list(r, "values", codec::str)?,
                2 => message.not = codec::bool(r, "not")?,
                3 => message.prefix = Some(codec::str(r, "prefix")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.values.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.values, codec::write_str);
        }
        if self.not {
            map.field(out, 2);
            codec::write_bool(out, &self.not);
        }
        if let Some(prefix) = &self.prefix {
            map.field(out, 3);
            codec::write_str(out, prefix);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.values, |item| 5 + item.len())
            + 2
            + self.prefix.as_ref().map_or(0, |prefix| 1 + 5 + prefix.len())
    }

    fn is_zero(&self) -> bool {
        self.values.is_empty()
            && !self.not
            && self.prefix.is_none()
    }
}

/// The series a call finds, and its range: since before now, or from and to.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsQuery {
    pub(crate) name: Option<String>,
    pub(crate) r#where: BTreeMap<String, MetricsCondition>,
    /// Milliseconds.
    pub(crate) since: Option<u64>,
    /// Unix milliseconds.
    pub(crate) from: Option<i64>,
    /// Excluded; now, a sample taken now in the range, unless given. Unix milliseconds.
    pub(crate) to: Option<i64>,
    /// A page's samples, buckets or groups at most, 100,000 at most: a page, which read, aggregate and compareGroups take.
    pub(crate) limit: Option<u64>,
    /// A page's next, with limit.
    pub(crate) after: Option<String>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsQuery {
    const NAME: &'static str = "metrics.Query";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = Some(codec::str(r, "name")?),
                2 => message.r#where = codec::names(r, "where", codec::message::<MetricsCondition>)?,
                3 => message.since = Some(codec::uint(r, "since")?),
                4 => message.from = Some(codec::int(r, "from")?),
                5 => message.to = Some(codec::int(r, "to")?),
                6 => message.limit = Some(codec::uint(r, "limit")?),
                7 => message.after = Some(codec::str(r, "after")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(name) = &self.name {
            map.field(out, 1);
            codec::write_str(out, name);
        }
        if !self.r#where.is_empty() {
            map.field(out, 2);
            codec::write_names(out, &self.r#where, codec::write_message);
        }
        if let Some(since) = &self.since {
            map.field(out, 3);
            codec::write_uint(out, since);
        }
        if let Some(from) = &self.from {
            map.field(out, 4);
            codec::write_int(out, from);
        }
        if let Some(to) = &self.to {
            map.field(out, 5);
            codec::write_int(out, to);
        }
        if let Some(limit) = &self.limit {
            map.field(out, 6);
            codec::write_uint(out, limit);
        }
        if let Some(after) = &self.after {
            map.field(out, 7);
            codec::write_str(out, after);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.name.as_ref().map_or(0, |name| 1 + 5 + name.len())
            + 1 + codec::names_size(&self.r#where, codec::message_size)
            + self.since.map_or(0, |_| 10)
            + self.from.map_or(0, |_| 10)
            + self.to.map_or(0, |_| 10)
            + self.limit.map_or(0, |_| 10)
            + self.after.as_ref().map_or(0, |after| 1 + 5 + after.len())
    }

    fn is_zero(&self) -> bool {
        self.name.is_none()
            && self.r#where.is_empty()
            && self.since.is_none()
            && self.from.is_none()
            && self.to.is_none()
            && self.limit.is_none()
            && self.after.is_none()
    }
}

/// A series and its samples, or a part of them: a series longer than a body
/// goes on in the next part.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsSeries {
    pub(crate) name: String,
    /// Gauge, counter or histogram.
    pub(crate) kind: String,
    pub(crate) labels: BTreeMap<String, String>,
    /// An int64 a sample.
    pub(crate) times: Vec<u8>,
    /// A float64 a sample.
    pub(crate) values: Vec<u8>,
    /// The next part goes on with this series; on a page's last, the next page's first.
    pub(crate) more: bool,
}

#[cfg(feature = "metrics")]
impl Message for MetricsSeries {
    const NAME: &'static str = "metrics.Series";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.kind = codec::str(r, "kind")?,
                3 => message.labels = codec::names(r, "labels", codec::str)?,
                4 => message.times = codec::bin(r, "times")?,
                5 => message.values = codec::bin(r, "values")?,
                6 => message.more = codec::bool(r, "more")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.kind.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.kind);
        }
        if !self.labels.is_empty() {
            map.field(out, 3);
            codec::write_names(out, &self.labels, codec::write_str);
        }
        if !self.times.is_empty() {
            map.field(out, 4);
            codec::write_bin(out, &self.times);
        }
        if !self.values.is_empty() {
            map.field(out, 5);
            codec::write_bin(out, &self.values);
        }
        if self.more {
            map.field(out, 6);
            codec::write_bool(out, &self.more);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + 5 + self.kind.len()
            + 1 + codec::names_size(&self.labels, |item| 5 + item.len())
            + 1 + 5 + self.times.len()
            + 1 + 5 + self.values.len()
            + 2
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.kind.is_empty()
            && self.labels.is_empty()
            && self.times.is_empty()
            && self.values.is_empty()
            && !self.more
    }
}

#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsRead {
    pub(crate) series: Vec<MetricsSeries>,
    /// On the last part of a page that has more, to a request that gave limit.
    pub(crate) next: Option<String>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsRead {
    const NAME: &'static str = "metrics.Read";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.series = codec::list(r, "series", codec::message::<MetricsSeries>)?,
                2 => message.next = Some(codec::str(r, "next")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.series.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.series, codec::write_message);
        }
        if let Some(next) = &self.next {
            map.field(out, 2);
            codec::write_str(out, next);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.series, codec::message_size)
            + self.next.as_ref().map_or(0, |next| 1 + 5 + next.len())
    }

    fn is_zero(&self) -> bool {
        self.series.is_empty()
            && self.next.is_none()
    }
}

/// A series' newest sample in the range.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsNewest {
    pub(crate) name: String,
    pub(crate) labels: BTreeMap<String, String>,
    /// Unix milliseconds.
    pub(crate) at: i64,
    pub(crate) value: f64,
}

#[cfg(feature = "metrics")]
impl Message for MetricsNewest {
    const NAME: &'static str = "metrics.Newest";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.labels = codec::names(r, "labels", codec::str)?,
                3 => message.at = codec::int(r, "at")?,
                4 => message.value = codec::float(r, "value")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.labels.is_empty() {
            map.field(out, 2);
            codec::write_names(out, &self.labels, codec::write_str);
        }
        if self.at != 0 {
            map.field(out, 3);
            codec::write_int(out, &self.at);
        }
        if self.value.to_bits() != 0 {
            map.field(out, 4);
            codec::write_float(out, &self.value);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + codec::names_size(&self.labels, |item| 5 + item.len())
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.labels.is_empty()
            && self.at == 0
            && self.value.to_bits() == 0
    }
}

#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsLatest {
    pub(crate) series: Vec<MetricsNewest>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsLatest {
    const NAME: &'static str = "metrics.Latest";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.series = codec::list(r, "series", codec::message::<MetricsNewest>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.series.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.series, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.series, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.series.is_empty()
    }
}

/// An aggregate: read's query, its buckets, its op and its groups. Without
/// by and without, every series of a name is one group; without: [] keeps
/// every series apart.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsAggregateAsked {
    pub(crate) query: MetricsQuery,
    /// Milliseconds.
    pub(crate) every: Option<u64>,
    /// Count, sum, avg, min, max, increase, rate, delta, first, last, or p and a rank; none for a read's plan.
    pub(crate) op: Option<String>,
    pub(crate) by: Option<Vec<String>>,
    pub(crate) without: Option<Vec<String>>,
    /// A timer's percentile also gives a point between its bounds.
    pub(crate) estimate: bool,
    /// Day, week or month: buckets of a calendar in timeZone, in place of every.
    pub(crate) calendar: Option<String>,
    /// An IANA name, UTC among them, which calendar takes.
    pub(crate) time_zone: Option<String>,
    /// A NaN sample counts in no bucket, which says how many it passed over: skipped.
    pub(crate) skip_nan: bool,
    /// Every bucket of the range retention keeps, one without samples with no value; with since or from, and a page's limit counts the empty ones too.
    pub(crate) fill: bool,
}

#[cfg(feature = "metrics")]
impl Message for MetricsAggregateAsked {
    const NAME: &'static str = "metrics.AggregateAsked";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.query = MetricsQuery::read(r)?,
                2 => message.every = Some(codec::uint(r, "every")?),
                3 => message.op = Some(codec::str(r, "op")?),
                4 => message.by = Some(codec::list(r, "by", codec::str)?),
                5 => message.without = Some(codec::list(r, "without", codec::str)?),
                6 => message.estimate = codec::bool(r, "estimate")?,
                7 => message.calendar = Some(codec::str(r, "calendar")?),
                8 => message.time_zone = Some(codec::str(r, "timeZone")?),
                9 => message.skip_nan = codec::bool(r, "skipNan")?,
                10 => message.fill = codec::bool(r, "fill")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.query.is_zero() {
            map.field(out, 1);
            codec::write_message(out, &self.query);
        }
        if let Some(every) = &self.every {
            map.field(out, 2);
            codec::write_uint(out, every);
        }
        if let Some(op) = &self.op {
            map.field(out, 3);
            codec::write_str(out, op);
        }
        if let Some(by) = &self.by {
            map.field(out, 4);
            codec::write_list(out, by, codec::write_str);
        }
        if let Some(without) = &self.without {
            map.field(out, 5);
            codec::write_list(out, without, codec::write_str);
        }
        if self.estimate {
            map.field(out, 6);
            codec::write_bool(out, &self.estimate);
        }
        if let Some(calendar) = &self.calendar {
            map.field(out, 7);
            codec::write_str(out, calendar);
        }
        if let Some(time_zone) = &self.time_zone {
            map.field(out, 8);
            codec::write_str(out, time_zone);
        }
        if self.skip_nan {
            map.field(out, 9);
            codec::write_bool(out, &self.skip_nan);
        }
        if self.fill {
            map.field(out, 10);
            codec::write_bool(out, &self.fill);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + self.query.size()
            + self.every.map_or(0, |_| 10)
            + self.op.as_ref().map_or(0, |op| 1 + 5 + op.len())
            + self.by.as_ref().map_or(0, |by| 1 + codec::list_size(by, |item| 5 + item.len()))
            + self.without.as_ref().map_or(0, |without| 1 + codec::list_size(without, |item| 5 + item.len()))
            + 2
            + self.calendar.as_ref().map_or(0, |calendar| 1 + 5 + calendar.len())
            + self.time_zone.as_ref().map_or(0, |time_zone| 1 + 5 + time_zone.len())
            + 2
            + 2
    }

    fn is_zero(&self) -> bool {
        self.query.is_zero()
            && self.every.is_none()
            && self.op.is_none()
            && self.by.is_none()
            && self.without.is_none()
            && !self.estimate
            && self.calendar.is_none()
            && self.time_zone.is_none()
            && !self.skip_nan
            && !self.fill
    }
}

/// A bucket of an aggregate: its value, or a timer's percentile's bounds.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsBucket {
    /// Where it begins. Unix milliseconds.
    pub(crate) at: i64,
    /// None for a timer's percentile.
    pub(crate) value: Option<f64>,
    pub(crate) lower: Option<f64>,
    /// Infinity past the last bound.
    pub(crate) upper: Option<f64>,
    pub(crate) estimate: Option<f64>,
    pub(crate) samples: u64,
    pub(crate) resets: u64,
    /// Its value comes from less than its span.
    pub(crate) partial: bool,
    /// Its first step began before the bucket before it.
    pub(crate) gap: bool,
    /// The NaN samples it passed over, with skipNan.
    pub(crate) skipped: u64,
    /// A calendar's: the local date its span begins on, 2026-11-19.
    pub(crate) date: Option<String>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsBucket {
    const NAME: &'static str = "metrics.Bucket";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.at = codec::int(r, "at")?,
                2 => message.value = Some(codec::float(r, "value")?),
                3 => message.lower = Some(codec::float(r, "lower")?),
                4 => message.upper = Some(codec::float(r, "upper")?),
                5 => message.estimate = Some(codec::float(r, "estimate")?),
                6 => message.samples = codec::uint(r, "samples")?,
                7 => message.resets = codec::uint(r, "resets")?,
                8 => message.partial = codec::bool(r, "partial")?,
                9 => message.gap = codec::bool(r, "gap")?,
                10 => message.skipped = codec::uint(r, "skipped")?,
                11 => message.date = Some(codec::str(r, "date")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.at != 0 {
            map.field(out, 1);
            codec::write_int(out, &self.at);
        }
        if let Some(value) = &self.value {
            map.field(out, 2);
            codec::write_float(out, value);
        }
        if let Some(lower) = &self.lower {
            map.field(out, 3);
            codec::write_float(out, lower);
        }
        if let Some(upper) = &self.upper {
            map.field(out, 4);
            codec::write_float(out, upper);
        }
        if let Some(estimate) = &self.estimate {
            map.field(out, 5);
            codec::write_float(out, estimate);
        }
        if self.samples != 0 {
            map.field(out, 6);
            codec::write_uint(out, &self.samples);
        }
        if self.resets != 0 {
            map.field(out, 7);
            codec::write_uint(out, &self.resets);
        }
        if self.partial {
            map.field(out, 8);
            codec::write_bool(out, &self.partial);
        }
        if self.gap {
            map.field(out, 9);
            codec::write_bool(out, &self.gap);
        }
        if self.skipped != 0 {
            map.field(out, 10);
            codec::write_uint(out, &self.skipped);
        }
        if let Some(date) = &self.date {
            map.field(out, 11);
            codec::write_str(out, date);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + self.value.map_or(0, |_| 10)
            + self.lower.map_or(0, |_| 10)
            + self.upper.map_or(0, |_| 10)
            + self.estimate.map_or(0, |_| 10)
            + 10
            + 10
            + 2
            + 2
            + 10
            + self.date.as_ref().map_or(0, |date| 1 + 5 + date.len())
    }

    fn is_zero(&self) -> bool {
        self.at == 0
            && self.value.is_none()
            && self.lower.is_none()
            && self.upper.is_none()
            && self.estimate.is_none()
            && self.samples == 0
            && self.resets == 0
            && !self.partial
            && !self.gap
            && self.skipped == 0
            && self.date.is_none()
    }
}

/// A group's buckets, or a part of them: a group longer than a body goes on
/// in the next part.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsGroup {
    pub(crate) name: String,
    pub(crate) labels: BTreeMap<String, String>,
    pub(crate) buckets: Vec<MetricsBucket>,
    /// The next part goes on with this group; on a page's last, the next page's first.
    pub(crate) more: bool,
}

#[cfg(feature = "metrics")]
impl Message for MetricsGroup {
    const NAME: &'static str = "metrics.Group";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.labels = codec::names(r, "labels", codec::str)?,
                3 => message.buckets = codec::list(r, "buckets", codec::message::<MetricsBucket>)?,
                4 => message.more = codec::bool(r, "more")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.labels.is_empty() {
            map.field(out, 2);
            codec::write_names(out, &self.labels, codec::write_str);
        }
        if !self.buckets.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.buckets, codec::write_message);
        }
        if self.more {
            map.field(out, 4);
            codec::write_bool(out, &self.more);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + codec::names_size(&self.labels, |item| 5 + item.len())
            + 1 + codec::list_size(&self.buckets, codec::message_size)
            + 2
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.labels.is_empty()
            && self.buckets.is_empty()
            && !self.more
    }
}

#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsAggregates {
    pub(crate) groups: Vec<MetricsGroup>,
    /// On the last part of a page that has more, to a request that gave limit.
    pub(crate) next: Option<String>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsAggregates {
    const NAME: &'static str = "metrics.Aggregates";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.groups = codec::list(r, "groups", codec::message::<MetricsGroup>)?,
                2 => message.next = Some(codec::str(r, "next")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.groups.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.groups, codec::write_message);
        }
        if let Some(next) = &self.next {
            map.field(out, 2);
            codec::write_str(out, next);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.groups, codec::message_size)
            + self.next.as_ref().map_or(0, |next| 1 + 5 + next.len())
    }

    fn is_zero(&self) -> bool {
        self.groups.is_empty()
            && self.next.is_none()
    }
}

/// The newest window's aggregate against the median of the windows before it:
/// the same hours of each earlier day with sameHour, every window before
/// otherwise. The query gives its name and where, and no range; compare
/// takes no page, and compareGroups a page of groups with limit and after.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsCompareAsked {
    pub(crate) query: MetricsQuery,
    /// As an aggregate's.
    pub(crate) op: String,
    /// Milliseconds.
    pub(crate) window: u64,
    /// How far back the windows compared with reach. Milliseconds.
    pub(crate) against: u64,
    pub(crate) same_hour: bool,
    /// A timer's percentile compares its estimate.
    pub(crate) estimate: bool,
    pub(crate) skip_nan: bool,
    /// CompareGroups': the labels a group keeps, as an aggregate's.
    pub(crate) by: Option<Vec<String>>,
    /// CompareGroups': the labels a group leaves out.
    pub(crate) without: Option<Vec<String>>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsCompareAsked {
    const NAME: &'static str = "metrics.CompareAsked";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.query = MetricsQuery::read(r)?,
                2 => message.op = codec::str(r, "op")?,
                3 => message.window = codec::uint(r, "window")?,
                4 => message.against = codec::uint(r, "against")?,
                5 => message.same_hour = codec::bool(r, "sameHour")?,
                6 => message.estimate = codec::bool(r, "estimate")?,
                7 => message.skip_nan = codec::bool(r, "skipNan")?,
                8 => message.by = Some(codec::list(r, "by", codec::str)?),
                9 => message.without = Some(codec::list(r, "without", codec::str)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.query.is_zero() {
            map.field(out, 1);
            codec::write_message(out, &self.query);
        }
        if !self.op.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.op);
        }
        if self.window != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.window);
        }
        if self.against != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.against);
        }
        if self.same_hour {
            map.field(out, 5);
            codec::write_bool(out, &self.same_hour);
        }
        if self.estimate {
            map.field(out, 6);
            codec::write_bool(out, &self.estimate);
        }
        if self.skip_nan {
            map.field(out, 7);
            codec::write_bool(out, &self.skip_nan);
        }
        if let Some(by) = &self.by {
            map.field(out, 8);
            codec::write_list(out, by, codec::write_str);
        }
        if let Some(without) = &self.without {
            map.field(out, 9);
            codec::write_list(out, without, codec::write_str);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + self.query.size()
            + 1 + 5 + self.op.len()
            + 10
            + 10
            + 2
            + 2
            + 2
            + self.by.as_ref().map_or(0, |by| 1 + codec::list_size(by, |item| 5 + item.len()))
            + self.without.as_ref().map_or(0, |without| 1 + codec::list_size(without, |item| 5 + item.len()))
    }

    fn is_zero(&self) -> bool {
        self.query.is_zero()
            && self.op.is_empty()
            && self.window == 0
            && self.against == 0
            && !self.same_hour
            && !self.estimate
            && !self.skip_nan
            && self.by.is_none()
            && self.without.is_none()
    }
}

/// What compare found; a value it could not give is none, never zero.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsCompared {
    /// None when the newest window holds no sample.
    pub(crate) value: Option<f64>,
    /// The median of the windows before that hold samples.
    pub(crate) usual: Option<f64>,
    /// Value / usual; none when either is none or usual is 0.
    pub(crate) ratio: Option<f64>,
    /// The newest window's.
    pub(crate) samples: u64,
    /// The windows the usual stands on.
    pub(crate) windows: u64,
}

#[cfg(feature = "metrics")]
impl Message for MetricsCompared {
    const NAME: &'static str = "metrics.Compared";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.value = Some(codec::float(r, "value")?),
                2 => message.usual = Some(codec::float(r, "usual")?),
                3 => message.ratio = Some(codec::float(r, "ratio")?),
                4 => message.samples = codec::uint(r, "samples")?,
                5 => message.windows = codec::uint(r, "windows")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(value) = &self.value {
            map.field(out, 1);
            codec::write_float(out, value);
        }
        if let Some(usual) = &self.usual {
            map.field(out, 2);
            codec::write_float(out, usual);
        }
        if let Some(ratio) = &self.ratio {
            map.field(out, 3);
            codec::write_float(out, ratio);
        }
        if self.samples != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.samples);
        }
        if self.windows != 0 {
            map.field(out, 5);
            codec::write_uint(out, &self.windows);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.value.map_or(0, |_| 10)
            + self.usual.map_or(0, |_| 10)
            + self.ratio.map_or(0, |_| 10)
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.value.is_none()
            && self.usual.is_none()
            && self.ratio.is_none()
            && self.samples == 0
            && self.windows == 0
    }
}

/// What compareGroups found of one group: its name and the labels by kept,
/// and what compare finds of a group.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsComparedGroup {
    pub(crate) name: String,
    pub(crate) labels: BTreeMap<String, String>,
    pub(crate) value: Option<f64>,
    pub(crate) usual: Option<f64>,
    pub(crate) ratio: Option<f64>,
    pub(crate) samples: u64,
    pub(crate) windows: u64,
}

#[cfg(feature = "metrics")]
impl Message for MetricsComparedGroup {
    const NAME: &'static str = "metrics.ComparedGroup";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.labels = codec::names(r, "labels", codec::str)?,
                3 => message.value = Some(codec::float(r, "value")?),
                4 => message.usual = Some(codec::float(r, "usual")?),
                5 => message.ratio = Some(codec::float(r, "ratio")?),
                6 => message.samples = codec::uint(r, "samples")?,
                7 => message.windows = codec::uint(r, "windows")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.labels.is_empty() {
            map.field(out, 2);
            codec::write_names(out, &self.labels, codec::write_str);
        }
        if let Some(value) = &self.value {
            map.field(out, 3);
            codec::write_float(out, value);
        }
        if let Some(usual) = &self.usual {
            map.field(out, 4);
            codec::write_float(out, usual);
        }
        if let Some(ratio) = &self.ratio {
            map.field(out, 5);
            codec::write_float(out, ratio);
        }
        if self.samples != 0 {
            map.field(out, 6);
            codec::write_uint(out, &self.samples);
        }
        if self.windows != 0 {
            map.field(out, 7);
            codec::write_uint(out, &self.windows);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + codec::names_size(&self.labels, |item| 5 + item.len())
            + self.value.map_or(0, |_| 10)
            + self.usual.map_or(0, |_| 10)
            + self.ratio.map_or(0, |_| 10)
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.labels.is_empty()
            && self.value.is_none()
            && self.usual.is_none()
            && self.ratio.is_none()
            && self.samples == 0
            && self.windows == 0
    }
}

/// A page of compareGroups, or a part of it.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsComparedGroups {
    pub(crate) groups: Vec<MetricsComparedGroup>,
    /// On the last part of a page that has more, to a request that gave limit.
    pub(crate) next: Option<String>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsComparedGroups {
    const NAME: &'static str = "metrics.ComparedGroups";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.groups = codec::list(r, "groups", codec::message::<MetricsComparedGroup>)?,
                2 => message.next = Some(codec::str(r, "next")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.groups.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.groups, codec::write_message);
        }
        if let Some(next) = &self.next {
            map.field(out, 2);
            codec::write_str(out, next);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.groups, codec::message_size)
            + self.next.as_ref().map_or(0, |next| 1 + 5 + next.len())
    }

    fn is_zero(&self) -> bool {
        self.groups.is_empty()
            && self.next.is_none()
    }
}

/// What a call would read, and the store's memory where its answer is more than that holds.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsPlan {
    pub(crate) series: u64,
    pub(crate) bytes: u64,
    pub(crate) decoded: u64,
    pub(crate) exceeds: Option<MetricsExceeds>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsPlan {
    const NAME: &'static str = "metrics.Plan";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.series = codec::uint(r, "series")?,
                2 => message.bytes = codec::uint(r, "bytes")?,
                3 => message.decoded = codec::uint(r, "decoded")?,
                4 => message.exceeds = Some(MetricsExceeds::read(r)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.series != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.series);
        }
        if self.bytes != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.bytes);
        }
        if self.decoded != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.decoded);
        }
        if let Some(exceeds) = &self.exceeds {
            map.field(out, 4);
            codec::write_message(out, exceeds);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
            + 10
            + self.exceeds.as_ref().map_or(0, |exceeds| 1 + exceeds.size())
    }

    fn is_zero(&self) -> bool {
        self.series == 0
            && self.bytes == 0
            && self.decoded == 0
            && self.exceeds.is_none()
    }
}

#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsExceeds {
    /// Store memory.
    pub(crate) limit: String,
    pub(crate) wanted: u64,
    pub(crate) bound: u64,
}

#[cfg(feature = "metrics")]
impl Message for MetricsExceeds {
    const NAME: &'static str = "metrics.Exceeds";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.limit = codec::str(r, "limit")?,
                2 => message.wanted = codec::uint(r, "wanted")?,
                3 => message.bound = codec::uint(r, "bound")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.limit.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.limit);
        }
        if self.wanted != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.wanted);
        }
        if self.bound != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.bound);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.limit.len()
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.limit.is_empty()
            && self.wanted == 0
            && self.bound == 0
    }
}

/// A series to write, its samples as two columns.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsNewSeries {
    pub(crate) name: String,
    /// Gauge, counter or histogram.
    pub(crate) kind: String,
    pub(crate) labels: BTreeMap<String, String>,
    /// An int64 a sample.
    pub(crate) times: Vec<u8>,
    /// A float64 a sample.
    pub(crate) values: Vec<u8>,
    /// How long the name's samples stay: its own, kept in the file. Milliseconds.
    pub(crate) keep: Option<u64>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsNewSeries {
    const NAME: &'static str = "metrics.NewSeries";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.kind = codec::str(r, "kind")?,
                3 => message.labels = codec::names(r, "labels", codec::str)?,
                4 => message.times = codec::bin(r, "times")?,
                5 => message.values = codec::bin(r, "values")?,
                6 => message.keep = Some(codec::uint(r, "keep")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.kind.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.kind);
        }
        if !self.labels.is_empty() {
            map.field(out, 3);
            codec::write_names(out, &self.labels, codec::write_str);
        }
        if !self.times.is_empty() {
            map.field(out, 4);
            codec::write_bin(out, &self.times);
        }
        if !self.values.is_empty() {
            map.field(out, 5);
            codec::write_bin(out, &self.values);
        }
        if let Some(keep) = &self.keep {
            map.field(out, 6);
            codec::write_uint(out, keep);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + 5 + self.kind.len()
            + 1 + codec::names_size(&self.labels, |item| 5 + item.len())
            + 1 + 5 + self.times.len()
            + 1 + 5 + self.values.len()
            + self.keep.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.kind.is_empty()
            && self.labels.is_empty()
            && self.times.is_empty()
            && self.values.is_empty()
            && self.keep.is_none()
    }
}

/// Series to write, every one or none.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsIngest {
    pub(crate) series: Vec<MetricsNewSeries>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsIngest {
    const NAME: &'static str = "metrics.Ingest";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.series = codec::list(r, "series", codec::message::<MetricsNewSeries>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.series.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.series, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.series, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.series.is_empty()
    }
}

/// A gauge's samples of from to to, packed or not, replaced by the series'
/// own: a time given takes its value, a time not there before is added, and a
/// time the series does not give goes.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsReplace {
    pub(crate) series: MetricsNewSeries,
    /// Unix milliseconds.
    pub(crate) from: i64,
    /// Excluded. Unix milliseconds.
    pub(crate) to: i64,
}

#[cfg(feature = "metrics")]
impl Message for MetricsReplace {
    const NAME: &'static str = "metrics.Replace";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.series = MetricsNewSeries::read(r)?,
                2 => message.from = codec::int(r, "from")?,
                3 => message.to = codec::int(r, "to")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.series.is_zero() {
            map.field(out, 1);
            codec::write_message(out, &self.series);
        }
        if self.from != 0 {
            map.field(out, 2);
            codec::write_int(out, &self.from);
        }
        if self.to != 0 {
            map.field(out, 3);
            codec::write_int(out, &self.to);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + self.series.size()
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.series.is_zero()
            && self.from == 0
            && self.to == 0
    }
}

/// A text an exporter serves, in Prometheus' format or OpenMetrics', whose
/// series the store writes every one or none, each with labels beside its own.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsExposition {
    /// UTF-8, read a line at a time, so that an error names its line.
    pub(crate) text: Vec<u8>,
    pub(crate) labels: BTreeMap<String, String>,
    /// Of a sample the text gives no time; now unless given. Unix milliseconds.
    pub(crate) at: Option<i64>,
    /// How long each name of the text keeps its samples. Milliseconds.
    pub(crate) keep: Option<u64>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsExposition {
    const NAME: &'static str = "metrics.Exposition";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.text = codec::bin(r, "text")?,
                2 => message.labels = codec::names(r, "labels", codec::str)?,
                3 => message.at = Some(codec::int(r, "at")?),
                4 => message.keep = Some(codec::uint(r, "keep")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.text.is_empty() {
            map.field(out, 1);
            codec::write_bin(out, &self.text);
        }
        if !self.labels.is_empty() {
            map.field(out, 2);
            codec::write_names(out, &self.labels, codec::write_str);
        }
        if let Some(at) = &self.at {
            map.field(out, 3);
            codec::write_int(out, at);
        }
        if let Some(keep) = &self.keep {
            map.field(out, 4);
            codec::write_uint(out, keep);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.text.len()
            + 1 + codec::names_size(&self.labels, |item| 5 + item.len())
            + self.at.map_or(0, |_| 10)
            + self.keep.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.text.is_empty()
            && self.labels.is_empty()
            && self.at.is_none()
            && self.keep.is_none()
    }
}

/// A text past what one message holds: what metrics.Exposition carries but
/// the text, whose bytes follow as the client's DATA, a metrics.Piece each.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsUpload {
    /// The text's bytes, 32 MiB at most: pieces that come to more or fewer are refused.
    pub(crate) size: u64,
    pub(crate) labels: BTreeMap<String, String>,
    /// Unix milliseconds.
    pub(crate) at: Option<i64>,
    /// Milliseconds.
    pub(crate) keep: Option<u64>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsUpload {
    const NAME: &'static str = "metrics.Upload";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.size = codec::uint(r, "size")?,
                2 => message.labels = codec::names(r, "labels", codec::str)?,
                3 => message.at = Some(codec::int(r, "at")?),
                4 => message.keep = Some(codec::uint(r, "keep")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.size != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.size);
        }
        if !self.labels.is_empty() {
            map.field(out, 2);
            codec::write_names(out, &self.labels, codec::write_str);
        }
        if let Some(at) = &self.at {
            map.field(out, 3);
            codec::write_int(out, at);
        }
        if let Some(keep) = &self.keep {
            map.field(out, 4);
            codec::write_uint(out, keep);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::names_size(&self.labels, |item| 5 + item.len())
            + self.at.map_or(0, |_| 10)
            + self.keep.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.size == 0
            && self.labels.is_empty()
            && self.at.is_none()
            && self.keep.is_none()
    }
}

/// An ingest past what one message holds: the bytes of its metrics.Ingest,
/// whose pieces follow as the client's DATA, a metrics.Piece each.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsIngestUpload {
    /// The bytes of its metrics.Ingest, 32 MiB at most: pieces that come to more or fewer are refused.
    pub(crate) size: u64,
}

#[cfg(feature = "metrics")]
impl Message for MetricsIngestUpload {
    const NAME: &'static str = "metrics.IngestUpload";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.size = codec::uint(r, "size")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.size != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.size);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
    }

    fn is_zero(&self) -> bool {
        self.size == 0
    }
}

/// A piece of an uploaded text, cut anywhere.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsPiece {
    pub(crate) bytes: Vec<u8>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsPiece {
    const NAME: &'static str = "metrics.Piece";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.bytes = codec::bin(r, "bytes")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.bytes.is_empty() {
            map.field(out, 1);
            codec::write_bin(out, &self.bytes);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.bytes.len()
    }

    fn is_zero(&self) -> bool {
        self.bytes.is_empty()
    }
}

/// A page of names, of a name's labels or of a label's values.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsPageAsked {
    /// The name whose labels, or whose label's values, it lists.
    pub(crate) name: Option<String>,
    /// The label whose values it lists.
    pub(crate) label: Option<String>,
    pub(crate) prefix: Option<String>,
    /// A page's next.
    pub(crate) after: Option<String>,
    /// 1000 unless given, 10,000 at most.
    pub(crate) limit: Option<u64>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsPageAsked {
    const NAME: &'static str = "metrics.PageAsked";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = Some(codec::str(r, "name")?),
                2 => message.label = Some(codec::str(r, "label")?),
                3 => message.prefix = Some(codec::str(r, "prefix")?),
                4 => message.after = Some(codec::str(r, "after")?),
                5 => message.limit = Some(codec::uint(r, "limit")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(name) = &self.name {
            map.field(out, 1);
            codec::write_str(out, name);
        }
        if let Some(label) = &self.label {
            map.field(out, 2);
            codec::write_str(out, label);
        }
        if let Some(prefix) = &self.prefix {
            map.field(out, 3);
            codec::write_str(out, prefix);
        }
        if let Some(after) = &self.after {
            map.field(out, 4);
            codec::write_str(out, after);
        }
        if let Some(limit) = &self.limit {
            map.field(out, 5);
            codec::write_uint(out, limit);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.name.as_ref().map_or(0, |name| 1 + 5 + name.len())
            + self.label.as_ref().map_or(0, |label| 1 + 5 + label.len())
            + self.prefix.as_ref().map_or(0, |prefix| 1 + 5 + prefix.len())
            + self.after.as_ref().map_or(0, |after| 1 + 5 + after.len())
            + self.limit.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.name.is_none()
            && self.label.is_none()
            && self.prefix.is_none()
            && self.after.is_none()
            && self.limit.is_none()
    }
}

/// A name the store holds samples of.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsName {
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) series_count: u64,
    pub(crate) unit: String,
    pub(crate) help: String,
    /// Milliseconds.
    pub(crate) keep: u64,
    /// Its oldest sample, or where its keep begins while it holds older. Unix milliseconds.
    pub(crate) retained_from: i64,
    /// Unix milliseconds.
    pub(crate) newest: i64,
}

#[cfg(feature = "metrics")]
impl Message for MetricsName {
    const NAME: &'static str = "metrics.Name";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.kind = codec::str(r, "kind")?,
                3 => message.series_count = codec::uint(r, "seriesCount")?,
                4 => message.unit = codec::str(r, "unit")?,
                5 => message.help = codec::str(r, "help")?,
                6 => message.keep = codec::uint(r, "keep")?,
                7 => message.retained_from = codec::int(r, "retainedFrom")?,
                8 => message.newest = codec::int(r, "newest")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.kind.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.kind);
        }
        if self.series_count != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.series_count);
        }
        if !self.unit.is_empty() {
            map.field(out, 4);
            codec::write_str(out, &self.unit);
        }
        if !self.help.is_empty() {
            map.field(out, 5);
            codec::write_str(out, &self.help);
        }
        if self.keep != 0 {
            map.field(out, 6);
            codec::write_uint(out, &self.keep);
        }
        if self.retained_from != 0 {
            map.field(out, 7);
            codec::write_int(out, &self.retained_from);
        }
        if self.newest != 0 {
            map.field(out, 8);
            codec::write_int(out, &self.newest);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + 5 + self.kind.len()
            + 10
            + 1 + 5 + self.unit.len()
            + 1 + 5 + self.help.len()
            + 10
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.kind.is_empty()
            && self.series_count == 0
            && self.unit.is_empty()
            && self.help.is_empty()
            && self.keep == 0
            && self.retained_from == 0
            && self.newest == 0
    }
}

#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsNamePage {
    pub(crate) names: Vec<MetricsName>,
    /// The page after it; the last page has none.
    pub(crate) next: Option<String>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsNamePage {
    const NAME: &'static str = "metrics.NamePage";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.names = codec::list(r, "names", codec::message::<MetricsName>)?,
                2 => message.next = Some(codec::str(r, "next")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.names.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.names, codec::write_message);
        }
        if let Some(next) = &self.next {
            map.field(out, 2);
            codec::write_str(out, next);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.names, codec::message_size)
            + self.next.as_ref().map_or(0, |next| 1 + 5 + next.len())
    }

    fn is_zero(&self) -> bool {
        self.names.is_empty()
            && self.next.is_none()
    }
}

/// A page of a name's labels, or of a label's values.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsTextPage {
    pub(crate) texts: Vec<String>,
    pub(crate) next: Option<String>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsTextPage {
    const NAME: &'static str = "metrics.TextPage";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.texts = codec::list(r, "texts", codec::str)?,
                2 => message.next = Some(codec::str(r, "next")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.texts.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.texts, codec::write_str);
        }
        if let Some(next) = &self.next {
            map.field(out, 2);
            codec::write_str(out, next);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.texts, |item| 5 + item.len())
            + self.next.as_ref().map_or(0, |next| 1 + 5 + next.len())
    }

    fn is_zero(&self) -> bool {
        self.texts.is_empty()
            && self.next.is_none()
    }
}

/// A name's unit and help; empty ones remove them.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsDescription {
    pub(crate) name: String,
    pub(crate) unit: String,
    pub(crate) help: String,
}

#[cfg(feature = "metrics")]
impl Message for MetricsDescription {
    const NAME: &'static str = "metrics.Description";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.unit = codec::str(r, "unit")?,
                3 => message.help = codec::str(r, "help")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.unit.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.unit);
        }
        if !self.help.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.help);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + 5 + self.unit.len()
            + 1 + 5 + self.help.len()
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.unit.is_empty()
            && self.help.is_empty()
    }
}

#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsNameAsked {
    pub(crate) name: String,
}

#[cfg(feature = "metrics")]
impl Message for MetricsNameAsked {
    const NAME: &'static str = "metrics.NameAsked";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
    }
}

/// One series, by exactly its name and labels.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsSeriesNamed {
    pub(crate) name: String,
    pub(crate) labels: BTreeMap<String, String>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsSeriesNamed {
    const NAME: &'static str = "metrics.SeriesNamed";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.labels = codec::names(r, "labels", codec::str)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.labels.is_empty() {
            map.field(out, 2);
            codec::write_names(out, &self.labels, codec::write_str);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + codec::names_size(&self.labels, |item| 5 + item.len())
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.labels.is_empty()
    }
}

#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsDeleted {
    pub(crate) found: bool,
}

#[cfg(feature = "metrics")]
impl Message for MetricsDeleted {
    const NAME: &'static str = "metrics.Deleted";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.found = codec::bool(r, "found")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.found {
            map.field(out, 1);
            codec::write_bool(out, &self.found);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
    }

    fn is_zero(&self) -> bool {
        !self.found
    }
}

/// A series whose bytes no longer read, and what broke.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsDamage {
    pub(crate) name: String,
    pub(crate) labels: BTreeMap<String, String>,
    pub(crate) error: String,
}

#[cfg(feature = "metrics")]
impl Message for MetricsDamage {
    const NAME: &'static str = "metrics.Damage";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.labels = codec::names(r, "labels", codec::str)?,
                3 => message.error = codec::str(r, "error")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.labels.is_empty() {
            map.field(out, 2);
            codec::write_names(out, &self.labels, codec::write_str);
        }
        if !self.error.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.error);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + codec::names_size(&self.labels, |item| 5 + item.len())
            + 1 + 5 + self.error.len()
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.labels.is_empty()
            && self.error.is_empty()
    }
}

#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsDamages {
    pub(crate) damages: Vec<MetricsDamage>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsDamages {
    const NAME: &'static str = "metrics.Damages";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.damages = codec::list(r, "damages", codec::message::<MetricsDamage>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.damages.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.damages, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.damages, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.damages.is_empty()
    }
}

/// An SDK's instruments' stream: its session, sixteen random bytes drawn when
/// it opened the store, and the last batch the store answered it, 0 for none.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsSession {
    pub(crate) id: Vec<u8>,
    pub(crate) after: u64,
}

#[cfg(feature = "metrics")]
impl Message for MetricsSession {
    const NAME: &'static str = "metrics.Session";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.id = codec::bin(r, "id")?,
                2 => message.after = codec::uint(r, "after")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.id.is_empty() {
            map.field(out, 1);
            codec::write_bin(out, &self.id);
        }
        if self.after != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.after);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.id.len()
            + 10
    }

    fn is_zero(&self) -> bool {
        self.id.is_empty()
            && self.after == 0
    }
}

/// An instrument a batch counts into, by a number the stream gives it.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsInstrument {
    pub(crate) number: u64,
    pub(crate) name: String,
    /// Counter, gauge, timer or histogram.
    pub(crate) form: String,
    pub(crate) unit: Option<String>,
    pub(crate) help: Option<String>,
    /// Milliseconds.
    pub(crate) keep: Option<u64>,
    /// A timer's or a histogram's upper bounds, ascending.
    pub(crate) bounds: Option<Vec<f64>>,
    /// A timer's spread on the store's grid.
    pub(crate) exponential: bool,
    /// The sets of labels it holds at once, 1 to 2000, 2000 unless given.
    pub(crate) max_series: Option<u64>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsInstrument {
    const NAME: &'static str = "metrics.Instrument";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.number = codec::uint(r, "number")?,
                2 => message.name = codec::str(r, "name")?,
                3 => message.form = codec::str(r, "form")?,
                4 => message.unit = Some(codec::str(r, "unit")?),
                5 => message.help = Some(codec::str(r, "help")?),
                6 => message.keep = Some(codec::uint(r, "keep")?),
                7 => message.bounds = Some(codec::list(r, "bounds", codec::float)?),
                8 => message.exponential = codec::bool(r, "exponential")?,
                9 => message.max_series = Some(codec::uint(r, "maxSeries")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.number != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.number);
        }
        if !self.name.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.name);
        }
        if !self.form.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.form);
        }
        if let Some(unit) = &self.unit {
            map.field(out, 4);
            codec::write_str(out, unit);
        }
        if let Some(help) = &self.help {
            map.field(out, 5);
            codec::write_str(out, help);
        }
        if let Some(keep) = &self.keep {
            map.field(out, 6);
            codec::write_uint(out, keep);
        }
        if let Some(bounds) = &self.bounds {
            map.field(out, 7);
            codec::write_list(out, bounds, codec::write_float);
        }
        if self.exponential {
            map.field(out, 8);
            codec::write_bool(out, &self.exponential);
        }
        if let Some(max_series) = &self.max_series {
            map.field(out, 9);
            codec::write_uint(out, max_series);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.name.len()
            + 1 + 5 + self.form.len()
            + self.unit.as_ref().map_or(0, |unit| 1 + 5 + unit.len())
            + self.help.as_ref().map_or(0, |help| 1 + 5 + help.len())
            + self.keep.map_or(0, |_| 10)
            + self.bounds.as_ref().map_or(0, |bounds| 1 + codec::list_size(bounds, |_| 9))
            + 2
            + self.max_series.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.number == 0
            && self.name.is_empty()
            && self.form.is_empty()
            && self.unit.is_none()
            && self.help.is_none()
            && self.keep.is_none()
            && self.bounds.is_none()
            && !self.exponential
            && self.max_series.is_none()
    }
}

/// A set of labels of an instrument, by a number the stream gives it, or its
/// series of __overflow, where a client counts past the sets it holds.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsSet {
    pub(crate) number: u64,
    pub(crate) instrument: u64,
    pub(crate) labels: BTreeMap<String, String>,
    pub(crate) overflow: bool,
}

#[cfg(feature = "metrics")]
impl Message for MetricsSet {
    const NAME: &'static str = "metrics.Set";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.number = codec::uint(r, "number")?,
                2 => message.instrument = codec::uint(r, "instrument")?,
                3 => message.labels = codec::names(r, "labels", codec::str)?,
                4 => message.overflow = codec::bool(r, "overflow")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.number != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.number);
        }
        if self.instrument != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.instrument);
        }
        if !self.labels.is_empty() {
            map.field(out, 3);
            codec::write_names(out, &self.labels, codec::write_str);
        }
        if self.overflow {
            map.field(out, 4);
            codec::write_bool(out, &self.overflow);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
            + 1 + codec::names_size(&self.labels, |item| 5 + item.len())
            + 2
    }

    fn is_zero(&self) -> bool {
        self.number == 0
            && self.instrument == 0
            && self.labels.is_empty()
            && !self.overflow
    }
}

/// What a set of labels changed since the batch before: a counter's sum to
/// add, a gauge's value, or what a timer or a histogram measured.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsChange {
    pub(crate) set: u64,
    pub(crate) add: Option<f64>,
    pub(crate) value: Option<f64>,
    pub(crate) count: u64,
    pub(crate) sum: f64,
    pub(crate) longest: f64,
    /// Each bound's own count, +Inf last.
    pub(crate) buckets: Vec<u64>,
    /// Each interval of the grid's count, by its label: 3:13, zero.
    pub(crate) bins: BTreeMap<String, u64>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsChange {
    const NAME: &'static str = "metrics.Change";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.set = codec::uint(r, "set")?,
                2 => message.add = Some(codec::float(r, "add")?),
                3 => message.value = Some(codec::float(r, "value")?),
                4 => message.count = codec::uint(r, "count")?,
                5 => message.sum = codec::float(r, "sum")?,
                6 => message.longest = codec::float(r, "longest")?,
                7 => message.buckets = codec::list(r, "buckets", codec::uint)?,
                8 => message.bins = codec::names(r, "bins", codec::uint)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.set != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.set);
        }
        if let Some(add) = &self.add {
            map.field(out, 2);
            codec::write_float(out, add);
        }
        if let Some(value) = &self.value {
            map.field(out, 3);
            codec::write_float(out, value);
        }
        if self.count != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.count);
        }
        if self.sum.to_bits() != 0 {
            map.field(out, 5);
            codec::write_float(out, &self.sum);
        }
        if self.longest.to_bits() != 0 {
            map.field(out, 6);
            codec::write_float(out, &self.longest);
        }
        if !self.buckets.is_empty() {
            map.field(out, 7);
            codec::write_list(out, &self.buckets, codec::write_uint);
        }
        if !self.bins.is_empty() {
            map.field(out, 8);
            codec::write_names(out, &self.bins, codec::write_uint);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + self.add.map_or(0, |_| 10)
            + self.value.map_or(0, |_| 10)
            + 10
            + 10
            + 10
            + 1 + codec::list_size(&self.buckets, |_| 9)
            + 1 + codec::names_size(&self.bins, |_| 9)
    }

    fn is_zero(&self) -> bool {
        self.set == 0
            && self.add.is_none()
            && self.value.is_none()
            && self.count == 0
            && self.sum.to_bits() == 0
            && self.longest.to_bits() == 0
            && self.buckets.is_empty()
            && self.bins.is_empty()
    }
}

/// A batch of an SDK's changes, numbered from 1 in its session, with the
/// instruments and the sets of labels it names that the stream has not
/// declared yet.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsBatch {
    pub(crate) number: u64,
    pub(crate) instruments: Vec<MetricsInstrument>,
    pub(crate) sets: Vec<MetricsSet>,
    pub(crate) changes: Vec<MetricsChange>,
    /// The store writes its totals before it answers.
    pub(crate) flush: bool,
}

#[cfg(feature = "metrics")]
impl Message for MetricsBatch {
    const NAME: &'static str = "metrics.Batch";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.number = codec::uint(r, "number")?,
                2 => message.instruments = codec::list(r, "instruments", codec::message::<MetricsInstrument>)?,
                3 => message.sets = codec::list(r, "sets", codec::message::<MetricsSet>)?,
                4 => message.changes = codec::list(r, "changes", codec::message::<MetricsChange>)?,
                5 => message.flush = codec::bool(r, "flush")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.number != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.number);
        }
        if !self.instruments.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.instruments, codec::write_message);
        }
        if !self.sets.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.sets, codec::write_message);
        }
        if !self.changes.is_empty() {
            map.field(out, 4);
            codec::write_list(out, &self.changes, codec::write_message);
        }
        if self.flush {
            map.field(out, 5);
            codec::write_bool(out, &self.flush);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.instruments, codec::message_size)
            + 1 + codec::list_size(&self.sets, codec::message_size)
            + 1 + codec::list_size(&self.changes, codec::message_size)
            + 2
    }

    fn is_zero(&self) -> bool {
        self.number == 0
            && self.instruments.is_empty()
            && self.sets.is_empty()
            && self.changes.is_empty()
            && !self.flush
    }
}

/// An instrument the store refused, by the stream's number for it.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsRefused {
    pub(crate) instrument: u64,
    pub(crate) error: String,
}

#[cfg(feature = "metrics")]
impl Message for MetricsRefused {
    const NAME: &'static str = "metrics.Refused";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.instrument = codec::uint(r, "instrument")?,
                2 => message.error = codec::str(r, "error")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.instrument != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.instrument);
        }
        if !self.error.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.error);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.error.len()
    }

    fn is_zero(&self) -> bool {
        self.instrument == 0
            && self.error.is_empty()
    }
}

/// The store's answer: the last batch of the session it applied, and whether
/// it knew the session; the stream's RESPONSE says it first.
#[cfg(feature = "metrics")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricsAck {
    pub(crate) applied: u64,
    pub(crate) known: bool,
    pub(crate) refused: Vec<MetricsRefused>,
}

#[cfg(feature = "metrics")]
impl Message for MetricsAck {
    const NAME: &'static str = "metrics.Ack";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.applied = codec::uint(r, "applied")?,
                2 => message.known = codec::bool(r, "known")?,
                3 => message.refused = codec::list(r, "refused", codec::message::<MetricsRefused>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.applied != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.applied);
        }
        if self.known {
            map.field(out, 2);
            codec::write_bool(out, &self.known);
        }
        if !self.refused.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.refused, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 2
            + 1 + codec::list_size(&self.refused, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.applied == 0
            && !self.known
            && self.refused.is_empty()
    }
}

/// Opens a stream of events by name, made with its first event. Opened
/// through a database, the stream is records.db's all the same, and its
/// appends inside the database's transactions and batches are kept in the
/// database's file until they commit, then written to the stream before the
/// transaction or the batch answers.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsOpen {
    /// [a-z0-9][a-z0-9_-]{0,63}.
    pub(crate) stream: String,
    /// How long it keeps its events: its own, kept in the file. Milliseconds.
    pub(crate) keep: Option<u64>,
    /// A database's handle: its appends join its transactions and batches; none when absent.
    pub(crate) database: Option<u64>,
}

#[cfg(feature = "records")]
impl Message for RecordsOpen {
    const NAME: &'static str = "records.Open";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.stream = codec::str(r, "stream")?,
                2 => message.keep = Some(codec::uint(r, "keep")?),
                3 => message.database = Some(codec::uint(r, "database")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.stream.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.stream);
        }
        if let Some(keep) = &self.keep {
            map.field(out, 2);
            codec::write_uint(out, keep);
        }
        if let Some(database) = &self.database {
            map.field(out, 3);
            codec::write_uint(out, database);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.stream.len()
            + self.keep.map_or(0, |_| 10)
            + self.database.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.stream.is_empty()
            && self.keep.is_none()
            && self.database.is_none()
    }
}

/// An event to write.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsNewEvent {
    pub(crate) name: String,
    /// The store's clock's now unless given. Unix nanoseconds.
    pub(crate) at: Option<i64>,
    /// -4 debug, 0 info, 4 warn, 8 error, between them as slog counts.
    pub(crate) level: Option<i64>,
    pub(crate) message: Option<String>,
    /// An object.
    pub(crate) fields: Option<String>,
    /// An object.
    pub(crate) context: Option<String>,
    /// 16 bytes.
    pub(crate) trace_id: Option<Vec<u8>>,
    /// 8 bytes.
    pub(crate) span_id: Option<Vec<u8>>,
    /// 1 to 128 bytes: an event of an id its stream holds is written as nothing.
    pub(crate) id: Option<String>,
}

#[cfg(feature = "records")]
impl Message for RecordsNewEvent {
    const NAME: &'static str = "records.NewEvent";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.at = Some(codec::int(r, "at")?),
                3 => message.level = Some(codec::int(r, "level")?),
                4 => message.message = Some(codec::str(r, "message")?),
                5 => message.fields = Some(codec::str(r, "fields")?),
                6 => message.context = Some(codec::str(r, "context")?),
                7 => message.trace_id = Some(codec::bin(r, "traceId")?),
                8 => message.span_id = Some(codec::bin(r, "spanId")?),
                9 => message.id = Some(codec::str(r, "id")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if let Some(at) = &self.at {
            map.field(out, 2);
            codec::write_int(out, at);
        }
        if let Some(level) = &self.level {
            map.field(out, 3);
            codec::write_int(out, level);
        }
        if let Some(message) = &self.message {
            map.field(out, 4);
            codec::write_str(out, message);
        }
        if let Some(fields) = &self.fields {
            map.field(out, 5);
            codec::write_str(out, fields);
        }
        if let Some(context) = &self.context {
            map.field(out, 6);
            codec::write_str(out, context);
        }
        if let Some(trace_id) = &self.trace_id {
            map.field(out, 7);
            codec::write_bin(out, trace_id);
        }
        if let Some(span_id) = &self.span_id {
            map.field(out, 8);
            codec::write_bin(out, span_id);
        }
        if let Some(id) = &self.id {
            map.field(out, 9);
            codec::write_str(out, id);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + self.at.map_or(0, |_| 10)
            + self.level.map_or(0, |_| 10)
            + self.message.as_ref().map_or(0, |message| 1 + 5 + message.len())
            + self.fields.as_ref().map_or(0, |fields| 1 + 5 + fields.len())
            + self.context.as_ref().map_or(0, |context| 1 + 5 + context.len())
            + self.trace_id.as_ref().map_or(0, |trace_id| 1 + 5 + trace_id.len())
            + self.span_id.as_ref().map_or(0, |span_id| 1 + 5 + span_id.len())
            + self.id.as_ref().map_or(0, |id| 1 + 5 + id.len())
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.at.is_none()
            && self.level.is_none()
            && self.message.is_none()
            && self.fields.is_none()
            && self.context.is_none()
            && self.trace_id.is_none()
            && self.span_id.is_none()
            && self.id.is_none()
    }
}

/// Events to write to a stream, all of them or none.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsAppend {
    pub(crate) handle: u64,
    pub(crate) events: Vec<RecordsNewEvent>,
}

#[cfg(feature = "records")]
impl Message for RecordsAppend {
    const NAME: &'static str = "records.Append";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.events = codec::list(r, "events", codec::message::<RecordsNewEvent>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.events.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.events, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.events, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.events.is_empty()
    }
}

/// What an append wrote: none of an event whose id its stream held, or an
/// earlier event of the append held.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsAppended {
    /// The events written as nothing.
    pub(crate) held: u64,
}

#[cfg(feature = "records")]
impl Message for RecordsAppended {
    const NAME: &'static str = "records.Appended";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.held = codec::uint(r, "held")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.held != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.held);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
    }

    fn is_zero(&self) -> bool {
        self.held == 0
    }
}

/// An event as a read gives it.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsEvent {
    /// Unix nanoseconds.
    pub(crate) at: i64,
    pub(crate) stream: String,
    pub(crate) name: String,
    pub(crate) level: Option<i64>,
    pub(crate) message: Option<String>,
    /// An object; none when it has no field.
    pub(crate) fields: Option<String>,
    pub(crate) context: Option<String>,
    pub(crate) trace_id: Option<Vec<u8>>,
    pub(crate) span_id: Option<Vec<u8>>,
    pub(crate) id: Option<String>,
}

#[cfg(feature = "records")]
impl Message for RecordsEvent {
    const NAME: &'static str = "records.Event";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.at = codec::int(r, "at")?,
                2 => message.stream = codec::str(r, "stream")?,
                3 => message.name = codec::str(r, "name")?,
                4 => message.level = Some(codec::int(r, "level")?),
                5 => message.message = Some(codec::str(r, "message")?),
                6 => message.fields = Some(codec::str(r, "fields")?),
                7 => message.context = Some(codec::str(r, "context")?),
                8 => message.trace_id = Some(codec::bin(r, "traceId")?),
                9 => message.span_id = Some(codec::bin(r, "spanId")?),
                10 => message.id = Some(codec::str(r, "id")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.at != 0 {
            map.field(out, 1);
            codec::write_int(out, &self.at);
        }
        if !self.stream.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.stream);
        }
        if !self.name.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.name);
        }
        if let Some(level) = &self.level {
            map.field(out, 4);
            codec::write_int(out, level);
        }
        if let Some(message) = &self.message {
            map.field(out, 5);
            codec::write_str(out, message);
        }
        if let Some(fields) = &self.fields {
            map.field(out, 6);
            codec::write_str(out, fields);
        }
        if let Some(context) = &self.context {
            map.field(out, 7);
            codec::write_str(out, context);
        }
        if let Some(trace_id) = &self.trace_id {
            map.field(out, 8);
            codec::write_bin(out, trace_id);
        }
        if let Some(span_id) = &self.span_id {
            map.field(out, 9);
            codec::write_bin(out, span_id);
        }
        if let Some(id) = &self.id {
            map.field(out, 10);
            codec::write_str(out, id);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.stream.len()
            + 1 + 5 + self.name.len()
            + self.level.map_or(0, |_| 10)
            + self.message.as_ref().map_or(0, |message| 1 + 5 + message.len())
            + self.fields.as_ref().map_or(0, |fields| 1 + 5 + fields.len())
            + self.context.as_ref().map_or(0, |context| 1 + 5 + context.len())
            + self.trace_id.as_ref().map_or(0, |trace_id| 1 + 5 + trace_id.len())
            + self.span_id.as_ref().map_or(0, |span_id| 1 + 5 + span_id.len())
            + self.id.as_ref().map_or(0, |id| 1 + 5 + id.len())
    }

    fn is_zero(&self) -> bool {
        self.at == 0
            && self.stream.is_empty()
            && self.name.is_empty()
            && self.level.is_none()
            && self.message.is_none()
            && self.fields.is_none()
            && self.context.is_none()
            && self.trace_id.is_none()
            && self.span_id.is_none()
            && self.id.is_none()
    }
}

/// What a key's value must be: one of values, each the JSON it is written
/// as; none of them with not, the key absent too; or a text that starts with
/// prefix. A statement of the query's, by its place, stands for the values
/// its one column gives, read once as the read starts.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsCondition {
    pub(crate) values: Vec<String>,
    pub(crate) not: bool,
    pub(crate) prefix: Option<String>,
    /// In place of values: its place among the query's statements.
    pub(crate) statement: Option<u64>,
}

#[cfg(feature = "records")]
impl Message for RecordsCondition {
    const NAME: &'static str = "records.Condition";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.values = codec::list(r, "values", codec::str)?,
                2 => message.not = codec::bool(r, "not")?,
                3 => message.prefix = Some(codec::str(r, "prefix")?),
                4 => message.statement = Some(codec::uint(r, "statement")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.values.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.values, codec::write_str);
        }
        if self.not {
            map.field(out, 2);
            codec::write_bool(out, &self.not);
        }
        if let Some(prefix) = &self.prefix {
            map.field(out, 3);
            codec::write_str(out, prefix);
        }
        if let Some(statement) = &self.statement {
            map.field(out, 4);
            codec::write_uint(out, statement);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.values, |item| 5 + item.len())
            + 2
            + self.prefix.as_ref().map_or(0, |prefix| 1 + 5 + prefix.len())
            + self.statement.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.values.is_empty()
            && !self.not
            && self.prefix.is_none()
            && self.statement.is_none()
    }
}

/// A statement of a database this connection opened, whose one column gives
/// the values a condition keeps to, as sql.Statement's text and values.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsStatement {
    /// A database's handle.
    pub(crate) database: u64,
    pub(crate) text: String,
    pub(crate) values: Vec<Cell>,
}

#[cfg(feature = "records")]
impl Message for RecordsStatement {
    const NAME: &'static str = "records.Statement";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.database = codec::uint(r, "database")?,
                2 => message.text = codec::str(r, "text")?,
                3 => message.values = codec::list(r, "values", codec::cell)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.database != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.database);
        }
        if !self.text.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.text);
        }
        if !self.values.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.values, codec::write_cell);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.text.len()
            + 1 + codec::list_size(&self.values, codec::cell_size)
    }

    fn is_zero(&self) -> bool {
        self.database == 0
            && self.text.is_empty()
            && self.values.is_empty()
    }
}

/// What a read finds: each condition given holds. A key of where is found
/// by its value itself, as a client older than conditions meant it; a key of
/// conditions by its condition, and a key is in one of them at most.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsQuery {
    /// The stream opened as it; every stream without one.
    pub(crate) handle: Option<u64>,
    /// The span before now; or from and to. Milliseconds.
    pub(crate) since: Option<u64>,
    /// Unix nanoseconds.
    pub(crate) from: Option<i64>,
    /// Unix nanoseconds.
    pub(crate) to: Option<i64>,
    pub(crate) streams: Vec<String>,
    pub(crate) names: Vec<String>,
    pub(crate) min_level: Option<i64>,
    pub(crate) trace_id: Option<Vec<u8>>,
    /// Each key with this value itself, in fields or in context.
    pub(crate) r#where: BTreeMap<String, String>,
    pub(crate) search: Option<String>,
    pub(crate) newest: bool,
    /// A page's events, top's values, fieldNames' keys.
    pub(crate) limit: Option<u64>,
    /// A page's next.
    pub(crate) after: Option<String>,
    pub(crate) conditions: BTreeMap<String, RecordsCondition>,
    /// What a condition's statement names, by its place.
    pub(crate) statements: Vec<RecordsStatement>,
}

#[cfg(feature = "records")]
impl Message for RecordsQuery {
    const NAME: &'static str = "records.Query";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = Some(codec::uint(r, "handle")?),
                2 => message.since = Some(codec::uint(r, "since")?),
                3 => message.from = Some(codec::int(r, "from")?),
                4 => message.to = Some(codec::int(r, "to")?),
                5 => message.streams = codec::list(r, "streams", codec::str)?,
                6 => message.names = codec::list(r, "names", codec::str)?,
                7 => message.min_level = Some(codec::int(r, "minLevel")?),
                8 => message.trace_id = Some(codec::bin(r, "traceId")?),
                9 => message.r#where = codec::names(r, "where", codec::str)?,
                10 => message.search = Some(codec::str(r, "search")?),
                11 => message.newest = codec::bool(r, "newest")?,
                12 => message.limit = Some(codec::uint(r, "limit")?),
                13 => message.after = Some(codec::str(r, "after")?),
                14 => message.conditions = codec::names(r, "conditions", codec::message::<RecordsCondition>)?,
                15 => message.statements = codec::list(r, "statements", codec::message::<RecordsStatement>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(handle) = &self.handle {
            map.field(out, 1);
            codec::write_uint(out, handle);
        }
        if let Some(since) = &self.since {
            map.field(out, 2);
            codec::write_uint(out, since);
        }
        if let Some(from) = &self.from {
            map.field(out, 3);
            codec::write_int(out, from);
        }
        if let Some(to) = &self.to {
            map.field(out, 4);
            codec::write_int(out, to);
        }
        if !self.streams.is_empty() {
            map.field(out, 5);
            codec::write_list(out, &self.streams, codec::write_str);
        }
        if !self.names.is_empty() {
            map.field(out, 6);
            codec::write_list(out, &self.names, codec::write_str);
        }
        if let Some(min_level) = &self.min_level {
            map.field(out, 7);
            codec::write_int(out, min_level);
        }
        if let Some(trace_id) = &self.trace_id {
            map.field(out, 8);
            codec::write_bin(out, trace_id);
        }
        if !self.r#where.is_empty() {
            map.field(out, 9);
            codec::write_names(out, &self.r#where, codec::write_str);
        }
        if let Some(search) = &self.search {
            map.field(out, 10);
            codec::write_str(out, search);
        }
        if self.newest {
            map.field(out, 11);
            codec::write_bool(out, &self.newest);
        }
        if let Some(limit) = &self.limit {
            map.field(out, 12);
            codec::write_uint(out, limit);
        }
        if let Some(after) = &self.after {
            map.field(out, 13);
            codec::write_str(out, after);
        }
        if !self.conditions.is_empty() {
            map.field(out, 14);
            codec::write_names(out, &self.conditions, codec::write_message);
        }
        if !self.statements.is_empty() {
            map.field(out, 15);
            codec::write_list(out, &self.statements, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.handle.map_or(0, |_| 10)
            + self.since.map_or(0, |_| 10)
            + self.from.map_or(0, |_| 10)
            + self.to.map_or(0, |_| 10)
            + 1 + codec::list_size(&self.streams, |item| 5 + item.len())
            + 1 + codec::list_size(&self.names, |item| 5 + item.len())
            + self.min_level.map_or(0, |_| 10)
            + self.trace_id.as_ref().map_or(0, |trace_id| 1 + 5 + trace_id.len())
            + 1 + codec::names_size(&self.r#where, |item| 5 + item.len())
            + self.search.as_ref().map_or(0, |search| 1 + 5 + search.len())
            + 2
            + self.limit.map_or(0, |_| 10)
            + self.after.as_ref().map_or(0, |after| 1 + 5 + after.len())
            + 1 + codec::names_size(&self.conditions, codec::message_size)
            + 1 + codec::list_size(&self.statements, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.handle.is_none()
            && self.since.is_none()
            && self.from.is_none()
            && self.to.is_none()
            && self.streams.is_empty()
            && self.names.is_empty()
            && self.min_level.is_none()
            && self.trace_id.is_none()
            && self.r#where.is_empty()
            && self.search.is_none()
            && !self.newest
            && self.limit.is_none()
            && self.after.is_none()
            && self.conditions.is_empty()
            && self.statements.is_empty()
    }
}

#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsPage {
    pub(crate) events: Vec<RecordsEvent>,
    /// The page after it; the last page has none.
    pub(crate) next: Option<String>,
}

#[cfg(feature = "records")]
impl Message for RecordsPage {
    const NAME: &'static str = "records.Page";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.events = codec::list(r, "events", codec::message::<RecordsEvent>)?,
                2 => message.next = Some(codec::str(r, "next")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.events.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.events, codec::write_message);
        }
        if let Some(next) = &self.next {
            map.field(out, 2);
            codec::write_str(out, next);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.events, codec::message_size)
            + self.next.as_ref().map_or(0, |next| 1 + 5 + next.len())
    }

    fn is_zero(&self) -> bool {
        self.events.is_empty()
            && self.next.is_none()
    }
}

/// The events a count found, or a delete deleted: a delete takes a query
/// with a where and no search, newest, limit or after.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsCount {
    pub(crate) count: u64,
}

#[cfg(feature = "records")]
impl Message for RecordsCount {
    const NAME: &'static str = "records.Count";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.count = codec::uint(r, "count")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.count != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.count);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
    }

    fn is_zero(&self) -> bool {
        self.count == 0
    }
}

/// A key's most frequent values among what a query finds.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsTopAsked {
    pub(crate) query: RecordsQuery,
    /// A field's or a context's, or stream, name, level or message.
    pub(crate) key: String,
}

#[cfg(feature = "records")]
impl Message for RecordsTopAsked {
    const NAME: &'static str = "records.TopAsked";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.query = RecordsQuery::read(r)?,
                2 => message.key = codec::str(r, "key")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.query.is_zero() {
            map.field(out, 1);
            codec::write_message(out, &self.query);
        }
        if !self.key.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.key);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + self.query.size()
            + 1 + 5 + self.key.len()
    }

    fn is_zero(&self) -> bool {
        self.query.is_zero()
            && self.key.is_empty()
    }
}

#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsTop {
    pub(crate) value: String,
    pub(crate) count: u64,
}

#[cfg(feature = "records")]
impl Message for RecordsTop {
    const NAME: &'static str = "records.Top";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.value = codec::str(r, "value")?,
                2 => message.count = codec::uint(r, "count")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.value.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.value);
        }
        if self.count != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.count);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.value.len()
            + 10
    }

    fn is_zero(&self) -> bool {
        self.value.is_empty()
            && self.count == 0
    }
}

#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsTops {
    pub(crate) values: Vec<RecordsTop>,
}

#[cfg(feature = "records")]
impl Message for RecordsTops {
    const NAME: &'static str = "records.Tops";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.values = codec::list(r, "values", codec::message::<RecordsTop>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.values.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.values, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.values, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.values.is_empty()
    }
}

/// The events whose value at key is a number, the largest first, as many as
/// the query's limit: ten unless it says, 1000 at most.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsLargestAsked {
    pub(crate) query: RecordsQuery,
    /// A field's, else a context's.
    pub(crate) key: String,
}

#[cfg(feature = "records")]
impl Message for RecordsLargestAsked {
    const NAME: &'static str = "records.LargestAsked";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.query = RecordsQuery::read(r)?,
                2 => message.key = codec::str(r, "key")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.query.is_zero() {
            map.field(out, 1);
            codec::write_message(out, &self.query);
        }
        if !self.key.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.key);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + self.query.size()
            + 1 + 5 + self.key.len()
    }

    fn is_zero(&self) -> bool {
        self.query.is_zero()
            && self.key.is_empty()
    }
}

#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsEvents {
    pub(crate) events: Vec<RecordsEvent>,
}

#[cfg(feature = "records")]
impl Message for RecordsEvents {
    const NAME: &'static str = "records.Events";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.events = codec::list(r, "events", codec::message::<RecordsEvent>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.events.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.events, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.events, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.events.is_empty()
    }
}

/// A row for each span of every and each value of the keys of by.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsAggregateAsked {
    pub(crate) query: RecordsQuery,
    /// Milliseconds.
    pub(crate) every: Option<u64>,
    pub(crate) by: Vec<String>,
    pub(crate) stats: Vec<String>,
    pub(crate) distinct: Vec<String>,
    /// Day, week or month: rows of a calendar in timeZone, in place of every.
    pub(crate) calendar: Option<String>,
    /// An IANA name, UTC among them, which calendar takes.
    pub(crate) time_zone: Option<String>,
    /// A row for every span of the range the stream keeps, an empty one counting 0.
    pub(crate) fill: bool,
    /// The percentiles of each field's numbers.
    pub(crate) percentiles: BTreeMap<String, RecordsPercents>,
}

#[cfg(feature = "records")]
impl Message for RecordsAggregateAsked {
    const NAME: &'static str = "records.AggregateAsked";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.query = RecordsQuery::read(r)?,
                2 => message.every = Some(codec::uint(r, "every")?),
                3 => message.by = codec::list(r, "by", codec::str)?,
                4 => message.stats = codec::list(r, "stats", codec::str)?,
                5 => message.distinct = codec::list(r, "distinct", codec::str)?,
                6 => message.calendar = Some(codec::str(r, "calendar")?),
                7 => message.time_zone = Some(codec::str(r, "timeZone")?),
                8 => message.fill = codec::bool(r, "fill")?,
                9 => message.percentiles = codec::names(r, "percentiles", codec::message::<RecordsPercents>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.query.is_zero() {
            map.field(out, 1);
            codec::write_message(out, &self.query);
        }
        if let Some(every) = &self.every {
            map.field(out, 2);
            codec::write_uint(out, every);
        }
        if !self.by.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.by, codec::write_str);
        }
        if !self.stats.is_empty() {
            map.field(out, 4);
            codec::write_list(out, &self.stats, codec::write_str);
        }
        if !self.distinct.is_empty() {
            map.field(out, 5);
            codec::write_list(out, &self.distinct, codec::write_str);
        }
        if let Some(calendar) = &self.calendar {
            map.field(out, 6);
            codec::write_str(out, calendar);
        }
        if let Some(time_zone) = &self.time_zone {
            map.field(out, 7);
            codec::write_str(out, time_zone);
        }
        if self.fill {
            map.field(out, 8);
            codec::write_bool(out, &self.fill);
        }
        if !self.percentiles.is_empty() {
            map.field(out, 9);
            codec::write_names(out, &self.percentiles, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + self.query.size()
            + self.every.map_or(0, |_| 10)
            + 1 + codec::list_size(&self.by, |item| 5 + item.len())
            + 1 + codec::list_size(&self.stats, |item| 5 + item.len())
            + 1 + codec::list_size(&self.distinct, |item| 5 + item.len())
            + self.calendar.as_ref().map_or(0, |calendar| 1 + 5 + calendar.len())
            + self.time_zone.as_ref().map_or(0, |time_zone| 1 + 5 + time_zone.len())
            + 2
            + 1 + codec::names_size(&self.percentiles, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.query.is_zero()
            && self.every.is_none()
            && self.by.is_empty()
            && self.stats.is_empty()
            && self.distinct.is_empty()
            && self.calendar.is_none()
            && self.time_zone.is_none()
            && !self.fill
            && self.percentiles.is_empty()
    }
}

/// The percentiles asked of a field, each above 0 and at most 100.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsPercents {
    pub(crate) percents: Vec<f64>,
}

#[cfg(feature = "records")]
impl Message for RecordsPercents {
    const NAME: &'static str = "records.Percents";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.percents = codec::list(r, "percents", codec::float)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.percents.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.percents, codec::write_float);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.percents, |_| 9)
    }

    fn is_zero(&self) -> bool {
        self.percents.is_empty()
    }
}

/// A percentile of a field's numbers in a row: the number at its nearest rank
/// among them, a JSON number, an integer's exact.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsPercentile {
    pub(crate) percent: f64,
    pub(crate) value: String,
}

#[cfg(feature = "records")]
impl Message for RecordsPercentile {
    const NAME: &'static str = "records.Percentile";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.percent = codec::float(r, "percent")?,
                2 => message.value = codec::str(r, "value")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.percent.to_bits() != 0 {
            map.field(out, 1);
            codec::write_float(out, &self.percent);
        }
        if !self.value.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.value);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.value.len()
    }

    fn is_zero(&self) -> bool {
        self.percent.to_bits() == 0
            && self.value.is_empty()
    }
}

/// A field's percentiles in a row, in the order they were asked.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsPercentiles {
    pub(crate) percentiles: Vec<RecordsPercentile>,
}

#[cfg(feature = "records")]
impl Message for RecordsPercentiles {
    const NAME: &'static str = "records.Percentiles";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.percentiles = codec::list(r, "percentiles", codec::message::<RecordsPercentile>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.percentiles.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.percentiles, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.percentiles, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.percentiles.is_empty()
    }
}

/// A field's numbers in a row: a sum, a min and a max are JSON numbers, an
/// integer's exact.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsStats {
    pub(crate) samples: u64,
    pub(crate) sum: String,
    pub(crate) min: String,
    pub(crate) max: String,
    pub(crate) avg: f64,
}

#[cfg(feature = "records")]
impl Message for RecordsStats {
    const NAME: &'static str = "records.Stats";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.samples = codec::uint(r, "samples")?,
                2 => message.sum = codec::str(r, "sum")?,
                3 => message.min = codec::str(r, "min")?,
                4 => message.max = codec::str(r, "max")?,
                5 => message.avg = codec::float(r, "avg")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.samples != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.samples);
        }
        if !self.sum.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.sum);
        }
        if !self.min.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.min);
        }
        if !self.max.is_empty() {
            map.field(out, 4);
            codec::write_str(out, &self.max);
        }
        if self.avg.to_bits() != 0 {
            map.field(out, 5);
            codec::write_float(out, &self.avg);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.sum.len()
            + 1 + 5 + self.min.len()
            + 1 + 5 + self.max.len()
            + 10
    }

    fn is_zero(&self) -> bool {
        self.samples == 0
            && self.sum.is_empty()
            && self.min.is_empty()
            && self.max.is_empty()
            && self.avg.to_bits() == 0
    }
}

#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsRow {
    /// Where the row's span begins, counted from 1970. Unix nanoseconds.
    pub(crate) at: i64,
    pub(crate) count: u64,
    pub(crate) by: BTreeMap<String, String>,
    pub(crate) stats: BTreeMap<String, RecordsStats>,
    pub(crate) distinct: BTreeMap<String, u64>,
    /// A calendar's row: the local date its span begins on, 2026-11-19.
    pub(crate) date: Option<String>,
    pub(crate) percentiles: BTreeMap<String, RecordsPercentiles>,
}

#[cfg(feature = "records")]
impl Message for RecordsRow {
    const NAME: &'static str = "records.Row";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.at = codec::int(r, "at")?,
                2 => message.count = codec::uint(r, "count")?,
                3 => message.by = codec::names(r, "by", codec::str)?,
                4 => message.stats = codec::names(r, "stats", codec::message::<RecordsStats>)?,
                5 => message.distinct = codec::names(r, "distinct", codec::uint)?,
                6 => message.date = Some(codec::str(r, "date")?),
                7 => message.percentiles = codec::names(r, "percentiles", codec::message::<RecordsPercentiles>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.at != 0 {
            map.field(out, 1);
            codec::write_int(out, &self.at);
        }
        if self.count != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.count);
        }
        if !self.by.is_empty() {
            map.field(out, 3);
            codec::write_names(out, &self.by, codec::write_str);
        }
        if !self.stats.is_empty() {
            map.field(out, 4);
            codec::write_names(out, &self.stats, codec::write_message);
        }
        if !self.distinct.is_empty() {
            map.field(out, 5);
            codec::write_names(out, &self.distinct, codec::write_uint);
        }
        if let Some(date) = &self.date {
            map.field(out, 6);
            codec::write_str(out, date);
        }
        if !self.percentiles.is_empty() {
            map.field(out, 7);
            codec::write_names(out, &self.percentiles, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
            + 1 + codec::names_size(&self.by, |item| 5 + item.len())
            + 1 + codec::names_size(&self.stats, codec::message_size)
            + 1 + codec::names_size(&self.distinct, |_| 9)
            + self.date.as_ref().map_or(0, |date| 1 + 5 + date.len())
            + 1 + codec::names_size(&self.percentiles, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.at == 0
            && self.count == 0
            && self.by.is_empty()
            && self.stats.is_empty()
            && self.distinct.is_empty()
            && self.date.is_none()
            && self.percentiles.is_empty()
    }
}

#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsRows {
    pub(crate) rows: Vec<RecordsRow>,
}

#[cfg(feature = "records")]
impl Message for RecordsRows {
    const NAME: &'static str = "records.Rows";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.rows = codec::list(r, "rows", codec::message::<RecordsRow>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.rows.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.rows, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.rows, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.rows.is_empty()
    }
}

/// The events a query finds cut into sessions: those of one value of each key
/// of by, each within gap of the one before. The query takes no newest, limit
/// or after; the answer is whole, held of the store's memory.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsSessionsAsked {
    pub(crate) query: RecordsQuery,
    /// Fields', contexts', or stream, name or level.
    pub(crate) by: Vec<String>,
    /// A pause past it begins the next session. Milliseconds.
    pub(crate) gap: u64,
    /// A session ends this long after its first event, pause or none. Milliseconds.
    pub(crate) max: Option<u64>,
    /// Each value's first sessions alone, its later events passed over.
    pub(crate) first_sessions: Option<u64>,
    /// The first events each session keeps, 1000 at most.
    pub(crate) max_events: u64,
}

#[cfg(feature = "records")]
impl Message for RecordsSessionsAsked {
    const NAME: &'static str = "records.SessionsAsked";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.query = RecordsQuery::read(r)?,
                2 => message.by = codec::list(r, "by", codec::str)?,
                3 => message.gap = codec::uint(r, "gap")?,
                4 => message.max = Some(codec::uint(r, "max")?),
                5 => message.first_sessions = Some(codec::uint(r, "firstSessions")?),
                6 => message.max_events = codec::uint(r, "maxEvents")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.query.is_zero() {
            map.field(out, 1);
            codec::write_message(out, &self.query);
        }
        if !self.by.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.by, codec::write_str);
        }
        if self.gap != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.gap);
        }
        if let Some(max) = &self.max {
            map.field(out, 4);
            codec::write_uint(out, max);
        }
        if let Some(first_sessions) = &self.first_sessions {
            map.field(out, 5);
            codec::write_uint(out, first_sessions);
        }
        if self.max_events != 0 {
            map.field(out, 6);
            codec::write_uint(out, &self.max_events);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + self.query.size()
            + 1 + codec::list_size(&self.by, |item| 5 + item.len())
            + 10
            + self.max.map_or(0, |_| 10)
            + self.first_sessions.map_or(0, |_| 10)
            + 10
    }

    fn is_zero(&self) -> bool {
        self.query.is_zero()
            && self.by.is_empty()
            && self.gap == 0
            && self.max.is_none()
            && self.first_sessions.is_none()
            && self.max_events == 0
    }
}

#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsSession {
    pub(crate) by: BTreeMap<String, String>,
    /// Its first event's time. Unix nanoseconds.
    pub(crate) from: i64,
    /// Its last event's. Unix nanoseconds.
    pub(crate) to: i64,
    /// Every event of it, however few it keeps.
    pub(crate) count: u64,
    pub(crate) events: Vec<RecordsEvent>,
    /// Its first event within gap of the range's start, or its last of its end.
    pub(crate) partial: bool,
}

#[cfg(feature = "records")]
impl Message for RecordsSession {
    const NAME: &'static str = "records.Session";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.by = codec::names(r, "by", codec::str)?,
                2 => message.from = codec::int(r, "from")?,
                3 => message.to = codec::int(r, "to")?,
                4 => message.count = codec::uint(r, "count")?,
                5 => message.events = codec::list(r, "events", codec::message::<RecordsEvent>)?,
                6 => message.partial = codec::bool(r, "partial")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.by.is_empty() {
            map.field(out, 1);
            codec::write_names(out, &self.by, codec::write_str);
        }
        if self.from != 0 {
            map.field(out, 2);
            codec::write_int(out, &self.from);
        }
        if self.to != 0 {
            map.field(out, 3);
            codec::write_int(out, &self.to);
        }
        if self.count != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.count);
        }
        if !self.events.is_empty() {
            map.field(out, 5);
            codec::write_list(out, &self.events, codec::write_message);
        }
        if self.partial {
            map.field(out, 6);
            codec::write_bool(out, &self.partial);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::names_size(&self.by, |item| 5 + item.len())
            + 10
            + 10
            + 10
            + 1 + codec::list_size(&self.events, codec::message_size)
            + 2
    }

    fn is_zero(&self) -> bool {
        self.by.is_empty()
            && self.from == 0
            && self.to == 0
            && self.count == 0
            && self.events.is_empty()
            && !self.partial
    }
}

#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsSessions {
    pub(crate) sessions: Vec<RecordsSession>,
}

#[cfg(feature = "records")]
impl Message for RecordsSessions {
    const NAME: &'static str = "records.Sessions";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.sessions = codec::list(r, "sessions", codec::message::<RecordsSession>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.sessions.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.sessions, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.sessions, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.sessions.is_empty()
    }
}

#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsStream {
    pub(crate) name: String,
    /// Milliseconds.
    pub(crate) keep: u64,
    /// Its oldest event, or where its keep begins while it holds older. Unix nanoseconds.
    pub(crate) retained_from: i64,
    /// Unix nanoseconds.
    pub(crate) newest: i64,
}

#[cfg(feature = "records")]
impl Message for RecordsStream {
    const NAME: &'static str = "records.Stream";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.keep = codec::uint(r, "keep")?,
                3 => message.retained_from = codec::int(r, "retainedFrom")?,
                4 => message.newest = codec::int(r, "newest")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if self.keep != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.keep);
        }
        if self.retained_from != 0 {
            map.field(out, 3);
            codec::write_int(out, &self.retained_from);
        }
        if self.newest != 0 {
            map.field(out, 4);
            codec::write_int(out, &self.newest);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 10
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.keep == 0
            && self.retained_from == 0
            && self.newest == 0
    }
}

#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsStreams {
    pub(crate) streams: Vec<RecordsStream>,
}

#[cfg(feature = "records")]
impl Message for RecordsStreams {
    const NAME: &'static str = "records.Streams";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.streams = codec::list(r, "streams", codec::message::<RecordsStream>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.streams.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.streams, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.streams, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.streams.is_empty()
    }
}

/// What the events of a stream carry, counted as they are packed and from
/// what waits, none of it read from a packed event.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsFieldsAsked {
    pub(crate) stream: String,
}

#[cfg(feature = "records")]
impl Message for RecordsFieldsAsked {
    const NAME: &'static str = "records.FieldsAsked";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.stream = codec::str(r, "stream")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.stream.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.stream);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.stream.len()
    }

    fn is_zero(&self) -> bool {
        self.stream.is_empty()
    }
}

#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsNameCount {
    pub(crate) name: String,
    pub(crate) count: u64,
}

#[cfg(feature = "records")]
impl Message for RecordsNameCount {
    const NAME: &'static str = "records.NameCount";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.count = codec::uint(r, "count")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if self.count != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.count);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 10
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.count == 0
    }
}

/// A key of a stream's events' fields or contexts.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsFieldInfo {
    pub(crate) name: String,
    /// Float, integer, text, bool, object, list or null, in that order.
    pub(crate) kinds: Vec<String>,
    /// The events that carry it.
    pub(crate) count: u64,
}

#[cfg(feature = "records")]
impl Message for RecordsFieldInfo {
    const NAME: &'static str = "records.FieldInfo";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.kinds = codec::list(r, "kinds", codec::str)?,
                3 => message.count = codec::uint(r, "count")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.kinds.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.kinds, codec::write_str);
        }
        if self.count != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.count);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + codec::list_size(&self.kinds, |item| 5 + item.len())
            + 10
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.kinds.is_empty()
            && self.count == 0
    }
}

#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsStreamFields {
    pub(crate) event_names: Vec<RecordsNameCount>,
    pub(crate) fields: Vec<RecordsFieldInfo>,
    pub(crate) context: Vec<RecordsFieldInfo>,
}

#[cfg(feature = "records")]
impl Message for RecordsStreamFields {
    const NAME: &'static str = "records.StreamFields";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.event_names = codec::list(r, "eventNames", codec::message::<RecordsNameCount>)?,
                2 => message.fields = codec::list(r, "fields", codec::message::<RecordsFieldInfo>)?,
                3 => message.context = codec::list(r, "context", codec::message::<RecordsFieldInfo>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.event_names.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.event_names, codec::write_message);
        }
        if !self.fields.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.fields, codec::write_message);
        }
        if !self.context.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.context, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.event_names, codec::message_size)
            + 1 + codec::list_size(&self.fields, codec::message_size)
            + 1 + codec::list_size(&self.context, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.event_names.is_empty()
            && self.fields.is_empty()
            && self.context.is_empty()
    }
}

/// The keys the events a query finds hold, sorted.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsFieldNamesAsked {
    pub(crate) query: RecordsQuery,
    pub(crate) prefix: Option<String>,
}

#[cfg(feature = "records")]
impl Message for RecordsFieldNamesAsked {
    const NAME: &'static str = "records.FieldNamesAsked";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.query = RecordsQuery::read(r)?,
                2 => message.prefix = Some(codec::str(r, "prefix")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.query.is_zero() {
            map.field(out, 1);
            codec::write_message(out, &self.query);
        }
        if let Some(prefix) = &self.prefix {
            map.field(out, 2);
            codec::write_str(out, prefix);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + self.query.size()
            + self.prefix.as_ref().map_or(0, |prefix| 1 + 5 + prefix.len())
    }

    fn is_zero(&self) -> bool {
        self.query.is_zero()
            && self.prefix.is_none()
    }
}

#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsNames {
    pub(crate) names: Vec<String>,
}

#[cfg(feature = "records")]
impl Message for RecordsNames {
    const NAME: &'static str = "records.Names";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.names = codec::list(r, "names", codec::str)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.names.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.names, codec::write_str);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.names, |item| 5 + item.len())
    }

    fn is_zero(&self) -> bool {
        self.names.is_empty()
    }
}

/// Every packed event once, a batch a call, from a cursor the program keeps.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsPollAsked {
    /// The oldest event kept without one.
    pub(crate) cursor: Option<String>,
    /// 1000 unless given.
    pub(crate) limit: Option<u64>,
}

#[cfg(feature = "records")]
impl Message for RecordsPollAsked {
    const NAME: &'static str = "records.PollAsked";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.cursor = Some(codec::str(r, "cursor")?),
                2 => message.limit = Some(codec::uint(r, "limit")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(cursor) = &self.cursor {
            map.field(out, 1);
            codec::write_str(out, cursor);
        }
        if let Some(limit) = &self.limit {
            map.field(out, 2);
            codec::write_uint(out, limit);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.cursor.as_ref().map_or(0, |cursor| 1 + 5 + cursor.len())
            + self.limit.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.cursor.is_none()
            && self.limit.is_none()
    }
}

#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsBatch {
    pub(crate) events: Vec<RecordsEvent>,
    pub(crate) cursor: String,
    /// The events keep removed before the cursor reached them.
    pub(crate) expired: u64,
}

#[cfg(feature = "records")]
impl Message for RecordsBatch {
    const NAME: &'static str = "records.Batch";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.events = codec::list(r, "events", codec::message::<RecordsEvent>)?,
                2 => message.cursor = codec::str(r, "cursor")?,
                3 => message.expired = codec::uint(r, "expired")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.events.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.events, codec::write_message);
        }
        if !self.cursor.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.cursor);
        }
        if self.expired != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.expired);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.events, codec::message_size)
            + 1 + 5 + self.cursor.len()
            + 10
    }

    fn is_zero(&self) -> bool {
        self.events.is_empty()
            && self.cursor.is_empty()
            && self.expired == 0
    }
}

/// A tail's batch: the events appended since the last that its query finds,
/// and how many left the store's hold before the tail read them.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsTailBatch {
    pub(crate) events: Vec<RecordsEvent>,
    pub(crate) missed: u64,
}

#[cfg(feature = "records")]
impl Message for RecordsTailBatch {
    const NAME: &'static str = "records.TailBatch";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.events = codec::list(r, "events", codec::message::<RecordsEvent>)?,
                2 => message.missed = codec::uint(r, "missed")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.events.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.events, codec::write_message);
        }
        if self.missed != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.missed);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.events, codec::message_size)
            + 10
    }

    fn is_zero(&self) -> bool {
        self.events.is_empty()
            && self.missed == 0
    }
}

/// A piece of another program's output, cut anywhere.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsPiece {
    pub(crate) bytes: Vec<u8>,
}

#[cfg(feature = "records")]
impl Message for RecordsPiece {
    const NAME: &'static str = "records.Piece";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.bytes = codec::bin(r, "bytes")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.bytes.is_empty() {
            map.field(out, 1);
            codec::write_bin(out, &self.bytes);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.bytes.len()
    }

    fn is_zero(&self) -> bool {
        self.bytes.is_empty()
    }
}

/// What a writer of lines dropped: lines past its buffer, longer than an
/// event holds, or refused by the file.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsDropped {
    pub(crate) dropped: u64,
}

#[cfg(feature = "records")]
impl Message for RecordsDropped {
    const NAME: &'static str = "records.Dropped";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.dropped = codec::uint(r, "dropped")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.dropped != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.dropped);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
    }

    fn is_zero(&self) -> bool {
        self.dropped == 0
    }
}

/// A head row or a segment that no longer reads, as damaged lists it and drop
/// takes it: a head row holds events not packed yet, a segment packed ones.
#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsDamage {
    /// Head row or segment.
    pub(crate) part: String,
    pub(crate) id: u64,
    pub(crate) stream: String,
    /// Its events' oldest time. Unix nanoseconds.
    pub(crate) first: i64,
    /// Unix nanoseconds.
    pub(crate) last: i64,
    /// What broke.
    pub(crate) error: String,
}

#[cfg(feature = "records")]
impl Message for RecordsDamage {
    const NAME: &'static str = "records.Damage";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.part = codec::str(r, "part")?,
                2 => message.id = codec::uint(r, "id")?,
                3 => message.stream = codec::str(r, "stream")?,
                4 => message.first = codec::int(r, "first")?,
                5 => message.last = codec::int(r, "last")?,
                6 => message.error = codec::str(r, "error")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.part.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.part);
        }
        if self.id != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.id);
        }
        if !self.stream.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.stream);
        }
        if self.first != 0 {
            map.field(out, 4);
            codec::write_int(out, &self.first);
        }
        if self.last != 0 {
            map.field(out, 5);
            codec::write_int(out, &self.last);
        }
        if !self.error.is_empty() {
            map.field(out, 6);
            codec::write_str(out, &self.error);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.part.len()
            + 10
            + 1 + 5 + self.stream.len()
            + 10
            + 10
            + 1 + 5 + self.error.len()
    }

    fn is_zero(&self) -> bool {
        self.part.is_empty()
            && self.id == 0
            && self.stream.is_empty()
            && self.first == 0
            && self.last == 0
            && self.error.is_empty()
    }
}

#[cfg(feature = "records")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RecordsDamages {
    pub(crate) damages: Vec<RecordsDamage>,
}

#[cfg(feature = "records")]
impl Message for RecordsDamages {
    const NAME: &'static str = "records.Damages";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.damages = codec::list(r, "damages", codec::message::<RecordsDamage>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.damages.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.damages, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.damages, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.damages.is_empty()
    }
}

/// Opens an index, made the first time; one that holds other settings is
/// changed to these, as docs/search/tables-many-and-rebuilds.md has it. A read
/// connection opens an index only as it is. With a database, the index
/// follows a table of it: its fields and filters are columns.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchOpen {
    /// [a-z0-9][a-z0-9_-]{0,63}.
    pub(crate) name: String,
    /// In order; none for a document that is its own text.
    pub(crate) fields: Vec<SearchField>,
    /// The fields a search may filter by.
    pub(crate) filters: Vec<String>,
    /// On when absent.
    pub(crate) typo_tolerance: Option<bool>,
    /// The vectors' dimensions; none for an index without vectors.
    pub(crate) dimensions: Option<u64>,
    /// Above 0 and below 1; exact when absent.
    pub(crate) recall: Option<f64>,
    /// 0.5 when absent.
    pub(crate) vector_weight: Option<f64>,
    pub(crate) rerank: bool,
    /// A change that needs reading again waits for reindex.
    pub(crate) manual: bool,
    /// Reads the index again beside itself.
    pub(crate) reindex: bool,
    /// A database's handle: the index follows a table in its file.
    pub(crate) database: Option<u64>,
    /// The table a database's index follows.
    pub(crate) table: Option<String>,
    /// The table's column of unique values; its primary key when absent.
    pub(crate) key: Option<String>,
    /// The column of each row's vector, a blob of little-endian floats.
    pub(crate) vector_column: Option<String>,
    /// The keyboard layouts its readers type with: ru and en, or none.
    pub(crate) layouts: Vec<String>,
    /// A key of several columns, in place of key: their values unique together.
    pub(crate) keys: Vec<String>,
    /// Each short form, one word, with the phrase of 1 to 8 words it stands for.
    pub(crate) synonyms: BTreeMap<String, String>,
}

#[cfg(feature = "search")]
impl Message for SearchOpen {
    const NAME: &'static str = "search.Open";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.fields = codec::list(r, "fields", codec::message::<SearchField>)?,
                3 => message.filters = codec::list(r, "filters", codec::str)?,
                4 => message.typo_tolerance = Some(codec::bool(r, "typoTolerance")?),
                5 => message.dimensions = Some(codec::uint(r, "dimensions")?),
                6 => message.recall = Some(codec::float(r, "recall")?),
                7 => message.vector_weight = Some(codec::float(r, "vectorWeight")?),
                8 => message.rerank = codec::bool(r, "rerank")?,
                9 => message.manual = codec::bool(r, "manual")?,
                10 => message.reindex = codec::bool(r, "reindex")?,
                11 => message.database = Some(codec::uint(r, "database")?),
                12 => message.table = Some(codec::str(r, "table")?),
                13 => message.key = Some(codec::str(r, "key")?),
                14 => message.vector_column = Some(codec::str(r, "vectorColumn")?),
                15 => message.layouts = codec::list(r, "layouts", codec::str)?,
                16 => message.keys = codec::list(r, "keys", codec::str)?,
                17 => message.synonyms = codec::names(r, "synonyms", codec::str)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.fields.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.fields, codec::write_message);
        }
        if !self.filters.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.filters, codec::write_str);
        }
        if let Some(typo_tolerance) = &self.typo_tolerance {
            map.field(out, 4);
            codec::write_bool(out, typo_tolerance);
        }
        if let Some(dimensions) = &self.dimensions {
            map.field(out, 5);
            codec::write_uint(out, dimensions);
        }
        if let Some(recall) = &self.recall {
            map.field(out, 6);
            codec::write_float(out, recall);
        }
        if let Some(vector_weight) = &self.vector_weight {
            map.field(out, 7);
            codec::write_float(out, vector_weight);
        }
        if self.rerank {
            map.field(out, 8);
            codec::write_bool(out, &self.rerank);
        }
        if self.manual {
            map.field(out, 9);
            codec::write_bool(out, &self.manual);
        }
        if self.reindex {
            map.field(out, 10);
            codec::write_bool(out, &self.reindex);
        }
        if let Some(database) = &self.database {
            map.field(out, 11);
            codec::write_uint(out, database);
        }
        if let Some(table) = &self.table {
            map.field(out, 12);
            codec::write_str(out, table);
        }
        if let Some(key) = &self.key {
            map.field(out, 13);
            codec::write_str(out, key);
        }
        if let Some(vector_column) = &self.vector_column {
            map.field(out, 14);
            codec::write_str(out, vector_column);
        }
        if !self.layouts.is_empty() {
            map.field(out, 15);
            codec::write_list(out, &self.layouts, codec::write_str);
        }
        if !self.keys.is_empty() {
            map.field(out, 16);
            codec::write_list(out, &self.keys, codec::write_str);
        }
        if !self.synonyms.is_empty() {
            map.field(out, 17);
            codec::write_names(out, &self.synonyms, codec::write_str);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + codec::list_size(&self.fields, codec::message_size)
            + 1 + codec::list_size(&self.filters, |item| 5 + item.len())
            + self.typo_tolerance.map_or(0, |_| 2)
            + self.dimensions.map_or(0, |_| 10)
            + self.recall.map_or(0, |_| 10)
            + self.vector_weight.map_or(0, |_| 10)
            + 2
            + 2
            + 2
            + self.database.map_or(0, |_| 10)
            + self.table.as_ref().map_or(0, |table| 1 + 5 + table.len())
            + self.key.as_ref().map_or(0, |key| 1 + 5 + key.len())
            + self.vector_column.as_ref().map_or(0, |vector_column| 1 + 5 + vector_column.len())
            + 1 + codec::list_size(&self.layouts, |item| 5 + item.len())
            + 1 + codec::list_size(&self.keys, |item| 5 + item.len())
            + 1 + codec::names_size(&self.synonyms, |item| 5 + item.len())
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.fields.is_empty()
            && self.filters.is_empty()
            && self.typo_tolerance.is_none()
            && self.dimensions.is_none()
            && self.recall.is_none()
            && self.vector_weight.is_none()
            && !self.rerank
            && !self.manual
            && !self.reindex
            && self.database.is_none()
            && self.table.is_none()
            && self.key.is_none()
            && self.vector_column.is_none()
            && self.layouts.is_empty()
            && self.keys.is_empty()
            && self.synonyms.is_empty()
    }
}

/// A field a search reads, by its path into the document, and what a word
/// found there weighs.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchField {
    pub(crate) path: String,
    /// Above 0, at most 1000.
    pub(crate) weight: f64,
}

#[cfg(feature = "search")]
impl Message for SearchField {
    const NAME: &'static str = "search.Field";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.path = codec::str(r, "path")?,
                2 => message.weight = codec::float(r, "weight")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.path.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.path);
        }
        if self.weight.to_bits() != 0 {
            map.field(out, 2);
            codec::write_float(out, &self.weight);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.path.len()
            + 10
    }

    fn is_zero(&self) -> bool {
        self.path.is_empty()
            && self.weight.to_bits() == 0
    }
}

/// A document set by its id, replacing it whole.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchSet {
    pub(crate) handle: u64,
    /// 1 to 1024 bytes.
    pub(crate) id: String,
    /// 1 MiB at most.
    pub(crate) value: String,
    /// Four bytes a dimension, little-endian floats.
    pub(crate) vector: Option<Vec<u8>>,
    /// The document has no vector, on an index with vectors.
    pub(crate) no_vector: bool,
    /// Each alias, one word, with the path of the field whose text it stands for.
    pub(crate) aliases: BTreeMap<String, String>,
}

#[cfg(feature = "search")]
impl Message for SearchSet {
    const NAME: &'static str = "search.Set";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.id = codec::str(r, "id")?,
                3 => message.value = codec::str(r, "value")?,
                4 => message.vector = Some(codec::bin(r, "vector")?),
                5 => message.no_vector = codec::bool(r, "noVector")?,
                6 => message.aliases = codec::names(r, "aliases", codec::str)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.id.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.id);
        }
        if !self.value.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.value);
        }
        if let Some(vector) = &self.vector {
            map.field(out, 4);
            codec::write_bin(out, vector);
        }
        if self.no_vector {
            map.field(out, 5);
            codec::write_bool(out, &self.no_vector);
        }
        if !self.aliases.is_empty() {
            map.field(out, 6);
            codec::write_names(out, &self.aliases, codec::write_str);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.id.len()
            + 1 + 5 + self.value.len()
            + self.vector.as_ref().map_or(0, |vector| 1 + 5 + vector.len())
            + 2
            + 1 + codec::names_size(&self.aliases, |item| 5 + item.len())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.id.is_empty()
            && self.value.is_empty()
            && self.vector.is_none()
            && !self.no_vector
            && self.aliases.is_empty()
    }
}

/// Documents set in one commit, all of them or none: 1,000 at most, and no more
/// than one request body holds, 2 MiB from every SDK.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchSetMany {
    pub(crate) handle: u64,
    pub(crate) documents: Vec<SearchDocument>,
}

#[cfg(feature = "search")]
impl Message for SearchSetMany {
    const NAME: &'static str = "search.SetMany";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.documents = codec::list(r, "documents", codec::message::<SearchDocument>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.documents.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.documents, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.documents, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.documents.is_empty()
    }
}

#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchDocument {
    pub(crate) id: String,
    pub(crate) value: String,
    pub(crate) vector: Option<Vec<u8>>,
    pub(crate) no_vector: bool,
    pub(crate) aliases: BTreeMap<String, String>,
}

#[cfg(feature = "search")]
impl Message for SearchDocument {
    const NAME: &'static str = "search.Document";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.id = codec::str(r, "id")?,
                2 => message.value = codec::str(r, "value")?,
                3 => message.vector = Some(codec::bin(r, "vector")?),
                4 => message.no_vector = codec::bool(r, "noVector")?,
                5 => message.aliases = codec::names(r, "aliases", codec::str)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.id.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.id);
        }
        if !self.value.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.value);
        }
        if let Some(vector) = &self.vector {
            map.field(out, 3);
            codec::write_bin(out, vector);
        }
        if self.no_vector {
            map.field(out, 4);
            codec::write_bool(out, &self.no_vector);
        }
        if !self.aliases.is_empty() {
            map.field(out, 5);
            codec::write_names(out, &self.aliases, codec::write_str);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.id.len()
            + 1 + 5 + self.value.len()
            + self.vector.as_ref().map_or(0, |vector| 1 + 5 + vector.len())
            + 2
            + 1 + codec::names_size(&self.aliases, |item| 5 + item.len())
    }

    fn is_zero(&self) -> bool {
        self.id.is_empty()
            && self.value.is_empty()
            && self.vector.is_none()
            && !self.no_vector
            && self.aliases.is_empty()
    }
}

#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchKey {
    pub(crate) handle: u64,
    pub(crate) id: String,
}

#[cfg(feature = "search")]
impl Message for SearchKey {
    const NAME: &'static str = "search.Key";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.id = codec::str(r, "id")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.id.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.id);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.id.len()
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.id.is_empty()
    }
}

#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchDeleted {
    pub(crate) deleted: bool,
}

#[cfg(feature = "search")]
impl Message for SearchDeleted {
    const NAME: &'static str = "search.Deleted";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.deleted = codec::bool(r, "deleted")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.deleted {
            map.field(out, 1);
            codec::write_bool(out, &self.deleted);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
    }

    fn is_zero(&self) -> bool {
        !self.deleted
    }
}

#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchGot {
    pub(crate) found: bool,
    pub(crate) value: Option<String>,
}

#[cfg(feature = "search")]
impl Message for SearchGot {
    const NAME: &'static str = "search.Got";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.found = codec::bool(r, "found")?,
                2 => message.value = Some(codec::str(r, "value")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.found {
            map.field(out, 1);
            codec::write_bool(out, &self.found);
        }
        if let Some(value) = &self.value {
            map.field(out, 2);
            codec::write_str(out, value);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
            + self.value.as_ref().map_or(0, |value| 1 + 5 + value.len())
    }

    fn is_zero(&self) -> bool {
        !self.found
            && self.value.is_none()
    }
}

/// A search: by `text`'s words, `vector`, or both, kept to what `where` passes.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchQuery {
    pub(crate) handle: u64,
    pub(crate) text: String,
    pub(crate) vector: Option<Vec<u8>>,
    /// This search's, in place of the index's.
    pub(crate) vector_weight: Option<f64>,
    pub(crate) rerank: bool,
    /// The conditions, as docs/wire.md's "search's where" writes them.
    pub(crate) r#where: Option<String>,
    pub(crate) offset: u64,
    /// 10 when absent; offset and limit together 1000 at most.
    pub(crate) limit: Option<u64>,
    /// The last word read as the start of a word too, as a search box types.
    pub(crate) prefix: bool,
    /// Every word read so, a document holding a word for each first; in place of prefix.
    pub(crate) prefix_every: bool,
    /// Utf8, utf16 or chars: each hit says where it matched, counted in that unit.
    pub(crate) matches: Option<String>,
    /// The least cosine a document's vector has for the vector to find it.
    pub(crate) min_similarity: Option<f64>,
    /// What where's {"statement": n} names, by its place.
    pub(crate) statements: Vec<SearchStatement>,
    /// Counts what it finds as well, exactly up to 10,000; invalid beside a vector.
    pub(crate) total: bool,
    /// Each hit's snippet of a field, around its first match there.
    pub(crate) snippet: Option<SearchCut>,
}

#[cfg(feature = "search")]
impl Message for SearchQuery {
    const NAME: &'static str = "search.Query";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.text = codec::str(r, "text")?,
                3 => message.vector = Some(codec::bin(r, "vector")?),
                4 => message.vector_weight = Some(codec::float(r, "vectorWeight")?),
                5 => message.rerank = codec::bool(r, "rerank")?,
                6 => message.r#where = Some(codec::str(r, "where")?),
                7 => message.offset = codec::uint(r, "offset")?,
                8 => message.limit = Some(codec::uint(r, "limit")?),
                9 => message.prefix = codec::bool(r, "prefix")?,
                10 => message.prefix_every = codec::bool(r, "prefixEvery")?,
                11 => message.matches = Some(codec::str(r, "matches")?),
                12 => message.min_similarity = Some(codec::float(r, "minSimilarity")?),
                13 => message.statements = codec::list(r, "statements", codec::message::<SearchStatement>)?,
                14 => message.total = codec::bool(r, "total")?,
                15 => message.snippet = Some(SearchCut::read(r)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.text.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.text);
        }
        if let Some(vector) = &self.vector {
            map.field(out, 3);
            codec::write_bin(out, vector);
        }
        if let Some(vector_weight) = &self.vector_weight {
            map.field(out, 4);
            codec::write_float(out, vector_weight);
        }
        if self.rerank {
            map.field(out, 5);
            codec::write_bool(out, &self.rerank);
        }
        if let Some(r#where) = &self.r#where {
            map.field(out, 6);
            codec::write_str(out, r#where);
        }
        if self.offset != 0 {
            map.field(out, 7);
            codec::write_uint(out, &self.offset);
        }
        if let Some(limit) = &self.limit {
            map.field(out, 8);
            codec::write_uint(out, limit);
        }
        if self.prefix {
            map.field(out, 9);
            codec::write_bool(out, &self.prefix);
        }
        if self.prefix_every {
            map.field(out, 10);
            codec::write_bool(out, &self.prefix_every);
        }
        if let Some(matches) = &self.matches {
            map.field(out, 11);
            codec::write_str(out, matches);
        }
        if let Some(min_similarity) = &self.min_similarity {
            map.field(out, 12);
            codec::write_float(out, min_similarity);
        }
        if !self.statements.is_empty() {
            map.field(out, 13);
            codec::write_list(out, &self.statements, codec::write_message);
        }
        if self.total {
            map.field(out, 14);
            codec::write_bool(out, &self.total);
        }
        if let Some(snippet) = &self.snippet {
            map.field(out, 15);
            codec::write_message(out, snippet);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.text.len()
            + self.vector.as_ref().map_or(0, |vector| 1 + 5 + vector.len())
            + self.vector_weight.map_or(0, |_| 10)
            + 2
            + self.r#where.as_ref().map_or(0, |r#where| 1 + 5 + r#where.len())
            + 10
            + self.limit.map_or(0, |_| 10)
            + 2
            + 2
            + self.matches.as_ref().map_or(0, |matches| 1 + 5 + matches.len())
            + self.min_similarity.map_or(0, |_| 10)
            + 1 + codec::list_size(&self.statements, codec::message_size)
            + 2
            + self.snippet.as_ref().map_or(0, |snippet| 1 + snippet.size())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.text.is_empty()
            && self.vector.is_none()
            && self.vector_weight.is_none()
            && !self.rerank
            && self.r#where.is_none()
            && self.offset == 0
            && self.limit.is_none()
            && !self.prefix
            && !self.prefix_every
            && self.matches.is_none()
            && self.min_similarity.is_none()
            && self.statements.is_empty()
            && !self.total
            && self.snippet.is_none()
    }
}

/// The snippet a search cuts of each hit: of which field, a path as the
/// index's fields name it, how many characters on each side of the field's
/// first match, and what its marks count, as a query's matches do.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchCut {
    pub(crate) field: String,
    /// 1 to 1000; 80 when absent.
    pub(crate) around: Option<u64>,
    /// Utf8, utf16 or chars.
    pub(crate) unit: String,
}

#[cfg(feature = "search")]
impl Message for SearchCut {
    const NAME: &'static str = "search.Cut";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.field = codec::str(r, "field")?,
                2 => message.around = Some(codec::uint(r, "around")?),
                3 => message.unit = codec::str(r, "unit")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.field.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.field);
        }
        if let Some(around) = &self.around {
            map.field(out, 2);
            codec::write_uint(out, around);
        }
        if !self.unit.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.unit);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.field.len()
            + self.around.map_or(0, |_| 10)
            + 1 + 5 + self.unit.len()
    }

    fn is_zero(&self) -> bool {
        self.field.is_empty()
            && self.around.is_none()
            && self.unit.is_empty()
    }
}

/// A statement of a table's index's database whose rows give one column, as
/// sql.Statement's text and values: a where keeps to the values it gives.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchStatement {
    pub(crate) text: String,
    pub(crate) values: Vec<Cell>,
}

#[cfg(feature = "search")]
impl Message for SearchStatement {
    const NAME: &'static str = "search.Statement";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.text = codec::str(r, "text")?,
                2 => message.values = codec::list(r, "values", codec::cell)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.text.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.text);
        }
        if !self.values.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.values, codec::write_cell);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.text.len()
            + 1 + codec::list_size(&self.values, codec::cell_size)
    }

    fn is_zero(&self) -> bool {
        self.text.is_empty()
            && self.values.is_empty()
    }
}

/// A hit: a document and its value, or a table's row, a value a column of
/// the answer's columns, as sql.Rows holds one, where the search's words
/// matched it when the query asked, and what each half of the search gave it.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchHit {
    pub(crate) id: String,
    /// Null for a table's row.
    pub(crate) value: String,
    pub(crate) score: f64,
    pub(crate) row: Option<Vec<Cell>>,
    pub(crate) matches: Option<Vec<SearchMatch>>,
    /// Its words' score, where they found it among their best.
    pub(crate) text_score: Option<f64>,
    /// Its vector's cosine with the search's, where both have one.
    pub(crate) similarity: Option<f64>,
    /// When the query asked for one and the hit holds the field.
    pub(crate) snippet: Option<SearchSnippet>,
}

#[cfg(feature = "search")]
impl Message for SearchHit {
    const NAME: &'static str = "search.Hit";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.id = codec::str(r, "id")?,
                2 => message.value = codec::str(r, "value")?,
                3 => message.score = codec::float(r, "score")?,
                4 => message.row = Some(codec::list(r, "row", codec::cell)?),
                5 => message.matches = Some(codec::list(r, "matches", codec::message::<SearchMatch>)?),
                6 => message.text_score = Some(codec::float(r, "textScore")?),
                7 => message.similarity = Some(codec::float(r, "similarity")?),
                8 => message.snippet = Some(SearchSnippet::read(r)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.id.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.id);
        }
        if !self.value.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.value);
        }
        if self.score.to_bits() != 0 {
            map.field(out, 3);
            codec::write_float(out, &self.score);
        }
        if let Some(row) = &self.row {
            map.field(out, 4);
            codec::write_list(out, row, codec::write_cell);
        }
        if let Some(matches) = &self.matches {
            map.field(out, 5);
            codec::write_list(out, matches, codec::write_message);
        }
        if let Some(text_score) = &self.text_score {
            map.field(out, 6);
            codec::write_float(out, text_score);
        }
        if let Some(similarity) = &self.similarity {
            map.field(out, 7);
            codec::write_float(out, similarity);
        }
        if let Some(snippet) = &self.snippet {
            map.field(out, 8);
            codec::write_message(out, snippet);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.id.len()
            + 1 + 5 + self.value.len()
            + 10
            + self.row.as_ref().map_or(0, |row| 1 + codec::list_size(row, codec::cell_size))
            + self.matches.as_ref().map_or(0, |matches| 1 + codec::list_size(matches, codec::message_size))
            + self.text_score.map_or(0, |_| 10)
            + self.similarity.map_or(0, |_| 10)
            + self.snippet.as_ref().map_or(0, |snippet| 1 + snippet.size())
    }

    fn is_zero(&self) -> bool {
        self.id.is_empty()
            && self.value.is_empty()
            && self.score.to_bits() == 0
            && self.row.is_none()
            && self.matches.is_none()
            && self.text_score.is_none()
            && self.similarity.is_none()
            && self.snippet.is_none()
    }
}

/// The piece of a field around a hit's first match there, the field's own
/// text with … where it was cut; its start, without marks, where the hit
/// matched elsewhere or by its vector alone.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchSnippet {
    pub(crate) text: String,
    /// Every match inside text, in its order, counted in the cut's unit.
    pub(crate) marks: Vec<SearchMark>,
    /// The string's place in a field that holds a list.
    pub(crate) item: Option<u64>,
}

#[cfg(feature = "search")]
impl Message for SearchSnippet {
    const NAME: &'static str = "search.Snippet";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.text = codec::str(r, "text")?,
                2 => message.marks = codec::list(r, "marks", codec::message::<SearchMark>)?,
                3 => message.item = Some(codec::uint(r, "item")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.text.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.text);
        }
        if !self.marks.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.marks, codec::write_message);
        }
        if let Some(item) = &self.item {
            map.field(out, 3);
            codec::write_uint(out, item);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.text.len()
            + 1 + codec::list_size(&self.marks, codec::message_size)
            + self.item.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.text.is_empty()
            && self.marks.is_empty()
            && self.item.is_none()
    }
}

#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchMark {
    pub(crate) start: u64,
    pub(crate) end: u64,
}

#[cfg(feature = "search")]
impl Message for SearchMark {
    const NAME: &'static str = "search.Mark";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.start = codec::uint(r, "start")?,
                2 => message.end = codec::uint(r, "end")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.start != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.start);
        }
        if self.end != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.end);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.start == 0
            && self.end == 0
    }
}

/// Where a search's word matched a hit: a range of a field's text, or of a
/// string of a field that holds a list, counted in the unit the query asked:
/// bytes of UTF-8, units of UTF-16 or code points. The whole word for a word
/// found as written, by its stem, in another form or once corrected; the
/// letters typed for a word a prefix began.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchMatch {
    /// The field's path or the table's column; empty for a document that is its own text.
    pub(crate) field: String,
    /// The string's place in a field that holds a list.
    pub(crate) item: Option<u64>,
    pub(crate) start: u64,
    pub(crate) end: u64,
    /// The query's word, as its text wrote it.
    pub(crate) word: String,
}

#[cfg(feature = "search")]
impl Message for SearchMatch {
    const NAME: &'static str = "search.Match";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.field = codec::str(r, "field")?,
                2 => message.item = Some(codec::uint(r, "item")?),
                3 => message.start = codec::uint(r, "start")?,
                4 => message.end = codec::uint(r, "end")?,
                5 => message.word = codec::str(r, "word")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.field.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.field);
        }
        if let Some(item) = &self.item {
            map.field(out, 2);
            codec::write_uint(out, item);
        }
        if self.start != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.start);
        }
        if self.end != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.end);
        }
        if !self.word.is_empty() {
            map.field(out, 5);
            codec::write_str(out, &self.word);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.field.len()
            + self.item.map_or(0, |_| 10)
            + 10
            + 10
            + 1 + 5 + self.word.len()
    }

    fn is_zero(&self) -> bool {
        self.field.is_empty()
            && self.item.is_none()
            && self.start == 0
            && self.end == 0
            && self.word.is_empty()
    }
}

#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchFound {
    pub(crate) hits: Vec<SearchHit>,
    /// The text the search read in fact, when a word was misspelt.
    pub(crate) corrected: Option<String>,
    /// The columns of a table's index's rows.
    pub(crate) columns: Option<Vec<String>>,
    /// How many it finds, when the query asked.
    pub(crate) total: Option<SearchTotal>,
}

#[cfg(feature = "search")]
impl Message for SearchFound {
    const NAME: &'static str = "search.Found";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.hits = codec::list(r, "hits", codec::message::<SearchHit>)?,
                2 => message.corrected = Some(codec::str(r, "corrected")?),
                3 => message.columns = Some(codec::list(r, "columns", codec::str)?),
                4 => message.total = Some(SearchTotal::read(r)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.hits.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.hits, codec::write_message);
        }
        if let Some(corrected) = &self.corrected {
            map.field(out, 2);
            codec::write_str(out, corrected);
        }
        if let Some(columns) = &self.columns {
            map.field(out, 3);
            codec::write_list(out, columns, codec::write_str);
        }
        if let Some(total) = &self.total {
            map.field(out, 4);
            codec::write_message(out, total);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.hits, codec::message_size)
            + self.corrected.as_ref().map_or(0, |corrected| 1 + 5 + corrected.len())
            + self.columns.as_ref().map_or(0, |columns| 1 + codec::list_size(columns, |item| 5 + item.len()))
            + self.total.as_ref().map_or(0, |total| 1 + total.size())
    }

    fn is_zero(&self) -> bool {
        self.hits.is_empty()
            && self.corrected.is_none()
            && self.columns.is_none()
            && self.total.is_none()
    }
}

/// How many documents a search finds, under its where and whatever its offset
/// and limit: exactly up to 10,000, and past it 10,000 and atLeast.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchTotal {
    pub(crate) count: u64,
    pub(crate) at_least: bool,
}

#[cfg(feature = "search")]
impl Message for SearchTotal {
    const NAME: &'static str = "search.Total";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.count = codec::uint(r, "count")?,
                2 => message.at_least = codec::bool(r, "atLeast")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.count != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.count);
        }
        if self.at_least {
            map.field(out, 2);
            codec::write_bool(out, &self.at_least);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 2
    }

    fn is_zero(&self) -> bool {
        self.count == 0
            && !self.at_least
    }
}

/// Where an index stands: ready, rebuilding and how far, or failed and why.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchStatus {
    /// Ready, rebuilding or failed.
    pub(crate) state: String,
    /// The share a rebuild has read.
    pub(crate) done: f64,
    /// Why a rebuild failed.
    pub(crate) error: String,
}

#[cfg(feature = "search")]
impl Message for SearchStatus {
    const NAME: &'static str = "search.Status";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.state = codec::str(r, "state")?,
                2 => message.done = codec::float(r, "done")?,
                3 => message.error = codec::str(r, "error")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.state.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.state);
        }
        if self.done.to_bits() != 0 {
            map.field(out, 2);
            codec::write_float(out, &self.done);
        }
        if !self.error.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.error);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.state.len()
            + 10
            + 1 + 5 + self.error.len()
    }

    fn is_zero(&self) -> bool {
        self.state.is_empty()
            && self.done.to_bits() == 0
            && self.error.is_empty()
    }
}

#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchName {
    pub(crate) name: String,
    /// A database's handle, for a table's index.
    pub(crate) database: Option<u64>,
}

#[cfg(feature = "search")]
impl Message for SearchName {
    const NAME: &'static str = "search.Name";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.database = Some(codec::uint(r, "database")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if let Some(database) = &self.database {
            map.field(out, 2);
            codec::write_uint(out, database);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + self.database.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.database.is_none()
    }
}

#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchDropped {
    pub(crate) dropped: bool,
}

#[cfg(feature = "search")]
impl Message for SearchDropped {
    const NAME: &'static str = "search.Dropped";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.dropped = codec::bool(r, "dropped")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.dropped {
            map.field(out, 1);
            codec::write_bool(out, &self.dropped);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
    }

    fn is_zero(&self) -> bool {
        !self.dropped
    }
}

/// An index as the store's search.db holds it.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchIndex {
    pub(crate) name: String,
    pub(crate) documents: u64,
    pub(crate) vectors: u64,
    /// When a program last opened it. Unix milliseconds.
    pub(crate) opened: Option<i64>,
    pub(crate) state: String,
    pub(crate) done: f64,
    pub(crate) error: String,
}

#[cfg(feature = "search")]
impl Message for SearchIndex {
    const NAME: &'static str = "search.Index";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.documents = codec::uint(r, "documents")?,
                3 => message.vectors = codec::uint(r, "vectors")?,
                4 => message.opened = Some(codec::int(r, "opened")?),
                5 => message.state = codec::str(r, "state")?,
                6 => message.done = codec::float(r, "done")?,
                7 => message.error = codec::str(r, "error")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if self.documents != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.documents);
        }
        if self.vectors != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.vectors);
        }
        if let Some(opened) = &self.opened {
            map.field(out, 4);
            codec::write_int(out, opened);
        }
        if !self.state.is_empty() {
            map.field(out, 5);
            codec::write_str(out, &self.state);
        }
        if self.done.to_bits() != 0 {
            map.field(out, 6);
            codec::write_float(out, &self.done);
        }
        if !self.error.is_empty() {
            map.field(out, 7);
            codec::write_str(out, &self.error);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 10
            + 10
            + self.opened.map_or(0, |_| 10)
            + 1 + 5 + self.state.len()
            + 10
            + 1 + 5 + self.error.len()
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.documents == 0
            && self.vectors == 0
            && self.opened.is_none()
            && self.state.is_empty()
            && self.done.to_bits() == 0
            && self.error.is_empty()
    }
}

#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchListed {
    pub(crate) indexes: Vec<SearchIndex>,
}

#[cfg(feature = "search")]
impl Message for SearchListed {
    const NAME: &'static str = "search.Listed";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.indexes = codec::list(r, "indexes", codec::message::<SearchIndex>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.indexes.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.indexes, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.indexes, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.indexes.is_empty()
    }
}

/// One question asked of several indexes in one call, as a "find anything"
/// box asks it: the store's indexes of documents searched in one snapshot of
/// search.db, a table's index in a snapshot of its database's file.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchManyQuery {
    /// Every index's, as a query's text.
    pub(crate) text: String,
    /// 1 to 32, in order; the same index twice with another where.
    pub(crate) among: Vec<SearchAmong>,
}

#[cfg(feature = "search")]
impl Message for SearchManyQuery {
    const NAME: &'static str = "search.ManyQuery";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.text = codec::str(r, "text")?,
                2 => message.among = codec::list(r, "among", codec::message::<SearchAmong>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.text.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.text);
        }
        if !self.among.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.among, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.text.len()
            + 1 + codec::list_size(&self.among, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.text.is_empty()
            && self.among.is_empty()
    }
}

/// One index a ManyQuery asks, and its search as a query of it alone says it:
/// its where, offset, limit, prefix, matches and snippet; its own text,
/// vector or total are invalid.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchAmong {
    /// Offset and limit together 1000 at most, limit 10 when absent.
    pub(crate) query: SearchQuery,
    /// What its hits weigh in merged, above 0; 1 when absent.
    pub(crate) boost: Option<f64>,
}

#[cfg(feature = "search")]
impl Message for SearchAmong {
    const NAME: &'static str = "search.Among";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.query = SearchQuery::read(r)?,
                2 => message.boost = Some(codec::float(r, "boost")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.query.is_zero() {
            map.field(out, 1);
            codec::write_message(out, &self.query);
        }
        if let Some(boost) = &self.boost {
            map.field(out, 2);
            codec::write_float(out, boost);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + self.query.size()
            + self.boost.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.query.is_zero()
            && self.boost.is_none()
    }
}

/// Each index's group in the order asked, and every group's hits in one
/// order, by reciprocal rank fusion: the hit at rank r of its index, from 1
/// and counting its group's offset, weighs boost / (60 + r); equal weights by
/// the group asked first, then rank.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchManyFound {
    pub(crate) groups: Vec<SearchGroup>,
    pub(crate) merged: Vec<SearchMerged>,
}

#[cfg(feature = "search")]
impl Message for SearchManyFound {
    const NAME: &'static str = "search.ManyFound";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.groups = codec::list(r, "groups", codec::message::<SearchGroup>)?,
                2 => message.merged = codec::list(r, "merged", codec::message::<SearchMerged>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.groups.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.groups, codec::write_message);
        }
        if !self.merged.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.merged, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.groups, codec::message_size)
            + 1 + codec::list_size(&self.merged, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.groups.is_empty()
            && self.merged.is_empty()
    }
}

/// An index's hits, the best by its own scores first, or why its search failed.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchGroup {
    /// The index's name.
    pub(crate) index: String,
    /// None where it failed.
    pub(crate) hits: Vec<SearchHit>,
    /// As search.Found's.
    pub(crate) corrected: Option<String>,
    /// The columns of a table's index's rows.
    pub(crate) columns: Option<Vec<String>>,
    /// The index has hits past the group's offset and limit.
    pub(crate) more: bool,
    /// Why its search failed.
    pub(crate) failure: Option<Failure>,
}

#[cfg(feature = "search")]
impl Message for SearchGroup {
    const NAME: &'static str = "search.Group";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.index = codec::str(r, "index")?,
                2 => message.hits = codec::list(r, "hits", codec::message::<SearchHit>)?,
                3 => message.corrected = Some(codec::str(r, "corrected")?),
                4 => message.columns = Some(codec::list(r, "columns", codec::str)?),
                5 => message.more = codec::bool(r, "more")?,
                6 => message.failure = Some(Failure::read(r)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.index.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.index);
        }
        if !self.hits.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.hits, codec::write_message);
        }
        if let Some(corrected) = &self.corrected {
            map.field(out, 3);
            codec::write_str(out, corrected);
        }
        if let Some(columns) = &self.columns {
            map.field(out, 4);
            codec::write_list(out, columns, codec::write_str);
        }
        if self.more {
            map.field(out, 5);
            codec::write_bool(out, &self.more);
        }
        if let Some(failure) = &self.failure {
            map.field(out, 6);
            codec::write_message(out, failure);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.index.len()
            + 1 + codec::list_size(&self.hits, codec::message_size)
            + self.corrected.as_ref().map_or(0, |corrected| 1 + 5 + corrected.len())
            + self.columns.as_ref().map_or(0, |columns| 1 + codec::list_size(columns, |item| 5 + item.len()))
            + 2
            + self.failure.as_ref().map_or(0, |failure| 1 + failure.size())
    }

    fn is_zero(&self) -> bool {
        self.index.is_empty()
            && self.hits.is_empty()
            && self.corrected.is_none()
            && self.columns.is_none()
            && !self.more
            && self.failure.is_none()
    }
}

/// A hit of merged, by its group's place and its own place in that group's hits.
#[cfg(feature = "search")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchMerged {
    pub(crate) group: u64,
    pub(crate) hit: u64,
}

#[cfg(feature = "search")]
impl Message for SearchMerged {
    const NAME: &'static str = "search.Merged";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.group = codec::uint(r, "group")?,
                2 => message.hit = codec::uint(r, "hit")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.group != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.group);
        }
        if self.hit != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.hit);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.group == 0
            && self.hit == 0
    }
}

/// A private server's clock: a time to set it to, a span to move it forward by,
/// or neither to read it. The answer is the time it reads once moved.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ServerClock {
    /// Unix milliseconds.
    pub(crate) at: Option<i64>,
    /// Milliseconds.
    pub(crate) advance: Option<u64>,
}

impl Message for ServerClock {
    const NAME: &'static str = "server.Clock";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.at = Some(codec::int(r, "at")?),
                2 => message.advance = Some(codec::uint(r, "advance")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(at) = &self.at {
            map.field(out, 1);
            codec::write_int(out, at);
        }
        if let Some(advance) = &self.advance {
            map.field(out, 2);
            codec::write_uint(out, advance);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.at.map_or(0, |_| 10)
            + self.advance.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.at.is_none()
            && self.advance.is_none()
    }
}

/// A migration as its file has it: the name that numbers it, and its SQL.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlMigration {
    /// 0001_notes.sql.
    pub(crate) name: String,
    pub(crate) sql: String,
}

#[cfg(feature = "sql")]
impl Message for SqlMigration {
    const NAME: &'static str = "sql.Migration";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.sql = codec::str(r, "sql")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if !self.sql.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.sql);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + 1 + 5 + self.sql.len()
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.sql.is_empty()
    }
}

/// Opens a database. Migrations, when given, are applied and checked; without
/// them the file opens as it is. One that backups leave out lies in local/
/// rather than sql/, and a name whose file lies in the other folder is invalid.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlOpen {
    /// [a-z0-9][a-z0-9_-]{0,63}.
    pub(crate) name: String,
    pub(crate) migrations: Option<Vec<SqlMigration>>,
    /// Full or os: how far its commits go before they return; the store's own when absent.
    pub(crate) durability: Option<String>,
    /// False: no backup takes it, nor any node; true when absent.
    pub(crate) backup: Option<bool>,
    /// A fork a client made, opened again after its connection was lost: one that is gone is not_found rather than made.
    pub(crate) fork: bool,
    /// A copy of the file is kept from before migrations that shipped are applied, and of those the newest so many; none when absent.
    pub(crate) migration_copies: Option<u64>,
}

#[cfg(feature = "sql")]
impl Message for SqlOpen {
    const NAME: &'static str = "sql.Open";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.migrations = Some(codec::list(r, "migrations", codec::message::<SqlMigration>)?),
                3 => message.durability = Some(codec::str(r, "durability")?),
                4 => message.backup = Some(codec::bool(r, "backup")?),
                5 => message.fork = codec::bool(r, "fork")?,
                6 => message.migration_copies = Some(codec::uint(r, "migrationCopies")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if let Some(migrations) = &self.migrations {
            map.field(out, 2);
            codec::write_list(out, migrations, codec::write_message);
        }
        if let Some(durability) = &self.durability {
            map.field(out, 3);
            codec::write_str(out, durability);
        }
        if let Some(backup) = &self.backup {
            map.field(out, 4);
            codec::write_bool(out, backup);
        }
        if self.fork {
            map.field(out, 5);
            codec::write_bool(out, &self.fork);
        }
        if let Some(migration_copies) = &self.migration_copies {
            map.field(out, 6);
            codec::write_uint(out, migration_copies);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + self.migrations.as_ref().map_or(0, |migrations| 1 + codec::list_size(migrations, codec::message_size))
            + self.durability.as_ref().map_or(0, |durability| 1 + 5 + durability.len())
            + self.backup.map_or(0, |_| 2)
            + 2
            + self.migration_copies.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.migrations.is_none()
            && self.durability.is_none()
            && self.backup.is_none()
            && !self.fork
            && self.migration_copies.is_none()
    }
}

/// A statement's text and the values of its ?s, in order. In a batch it may
/// be a call of another engine instead, with its request in body and no
/// text, which commits with the batch's rows: jobs.add on a queue kept in the
/// database's file, or records.append on a stream opened through the
/// database, whose events reach the stream before the batch answers.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlText {
    pub(crate) text: String,
    pub(crate) values: Vec<Cell>,
    /// In a batch, jobs.add or records.append: the call in body.
    pub(crate) method: Option<u64>,
    pub(crate) body: Option<Vec<u8>>,
}

#[cfg(feature = "sql")]
impl Message for SqlText {
    const NAME: &'static str = "sql.Text";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.text = codec::str(r, "text")?,
                2 => message.values = codec::list(r, "values", codec::cell)?,
                3 => message.method = Some(codec::uint(r, "method")?),
                4 => message.body = Some(codec::bin(r, "body")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.text.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.text);
        }
        if !self.values.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.values, codec::write_cell);
        }
        if let Some(method) = &self.method {
            map.field(out, 3);
            codec::write_uint(out, method);
        }
        if let Some(body) = &self.body {
            map.field(out, 4);
            codec::write_bin(out, body);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.text.len()
            + 1 + codec::list_size(&self.values, codec::cell_size)
            + self.method.map_or(0, |_| 10)
            + self.body.as_ref().map_or(0, |body| 1 + 5 + body.len())
    }

    fn is_zero(&self) -> bool {
        self.text.is_empty()
            && self.values.is_empty()
            && self.method.is_none()
            && self.body.is_none()
    }
}

/// What a write of a table's handle keeps of the rows it changes: each as it
/// was, in a table of the program's own beside it, with the store's time in
/// changed_at, in the write's own savepoint. The history has every column of
/// the table, changed_at, and the table's primary key with version last, or
/// the write is invalid. A statement that begins with delete takes the rows'
/// history with them.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlHistory {
    /// The table the statement writes.
    pub(crate) table: String,
    pub(crate) history: String,
    /// The table's version column.
    pub(crate) version: String,
    /// The newest past versions of a row kept; every one when absent.
    pub(crate) keep: Option<u64>,
    /// An update this close to the row's newest past version keeps none of its own; each keeps one when absent. Milliseconds.
    pub(crate) merge: Option<u64>,
    /// Merges only while this column stays as it was.
    pub(crate) by: Option<String>,
    /// S or ms: what changed_at counts in; ms when absent.
    pub(crate) unit: Option<String>,
}

#[cfg(feature = "sql")]
impl Message for SqlHistory {
    const NAME: &'static str = "sql.History";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.table = codec::str(r, "table")?,
                2 => message.history = codec::str(r, "history")?,
                3 => message.version = codec::str(r, "version")?,
                4 => message.keep = Some(codec::uint(r, "keep")?),
                5 => message.merge = Some(codec::uint(r, "merge")?),
                6 => message.by = Some(codec::str(r, "by")?),
                7 => message.unit = Some(codec::str(r, "unit")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.table.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.table);
        }
        if !self.history.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.history);
        }
        if !self.version.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.version);
        }
        if let Some(keep) = &self.keep {
            map.field(out, 4);
            codec::write_uint(out, keep);
        }
        if let Some(merge) = &self.merge {
            map.field(out, 5);
            codec::write_uint(out, merge);
        }
        if let Some(by) = &self.by {
            map.field(out, 6);
            codec::write_str(out, by);
        }
        if let Some(unit) = &self.unit {
            map.field(out, 7);
            codec::write_str(out, unit);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.table.len()
            + 1 + 5 + self.history.len()
            + 1 + 5 + self.version.len()
            + self.keep.map_or(0, |_| 10)
            + self.merge.map_or(0, |_| 10)
            + self.by.as_ref().map_or(0, |by| 1 + 5 + by.len())
            + self.unit.as_ref().map_or(0, |unit| 1 + 5 + unit.len())
    }

    fn is_zero(&self) -> bool {
        self.table.is_empty()
            && self.history.is_empty()
            && self.version.is_empty()
            && self.keep.is_none()
            && self.merge.is_none()
            && self.by.is_none()
            && self.unit.is_none()
    }
}

/// A statement on a database: a write, or a read answered by its columns.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlStatement {
    pub(crate) handle: u64,
    pub(crate) text: String,
    pub(crate) values: Vec<Cell>,
    /// S or ms: the store's time in this unit is the first ?'s value, before values: a table's delete marks with it.
    pub(crate) now: Option<String>,
    /// A write of a table's handle that keeps the rows it changes.
    pub(crate) history: Option<SqlHistory>,
}

#[cfg(feature = "sql")]
impl Message for SqlStatement {
    const NAME: &'static str = "sql.Statement";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.text = codec::str(r, "text")?,
                3 => message.values = codec::list(r, "values", codec::cell)?,
                4 => message.now = Some(codec::str(r, "now")?),
                5 => message.history = Some(SqlHistory::read(r)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.text.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.text);
        }
        if !self.values.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.values, codec::write_cell);
        }
        if let Some(now) = &self.now {
            map.field(out, 4);
            codec::write_str(out, now);
        }
        if let Some(history) = &self.history {
            map.field(out, 5);
            codec::write_message(out, history);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.text.len()
            + 1 + codec::list_size(&self.values, codec::cell_size)
            + self.now.as_ref().map_or(0, |now| 1 + 5 + now.len())
            + self.history.as_ref().map_or(0, |history| 1 + history.size())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.text.is_empty()
            && self.values.is_empty()
            && self.now.is_none()
            && self.history.is_none()
    }
}

/// Opens a reader of several databases, each named in a statement by its name
/// as SQL's schema: a handle that sql.query, sql.columns and sql.describe take
/// as they take a database's, and every other call refuses. Ten at most.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlReader {
    /// Their handles, in the order a table named without one is looked for.
    pub(crate) databases: Vec<u64>,
}

#[cfg(feature = "sql")]
impl Message for SqlReader {
    const NAME: &'static str = "sql.Reader";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.databases = codec::list(r, "databases", codec::uint)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.databases.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.databases, codec::write_uint);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.databases, |_| 9)
    }

    fn is_zero(&self) -> bool {
        self.databases.is_empty()
    }
}

/// A column a statement's rows are ordered by, named as its rows name it.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlOrder {
    pub(crate) column: String,
    pub(crate) descending: bool,
}

#[cfg(feature = "sql")]
impl Message for SqlOrder {
    const NAME: &'static str = "sql.Order";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.column = codec::str(r, "column")?,
                2 => message.descending = codec::bool(r, "descending")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.column.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.column);
        }
        if self.descending {
            map.field(out, 2);
            codec::write_bool(out, &self.descending);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.column.len()
            + 2
    }

    fn is_zero(&self) -> bool {
        self.column.is_empty()
            && !self.descending
    }
}

/// What a statement gives back: its rows, one row or none, one value, or each
/// row as the reader reads it. A write with returning runs on the writer, its
/// rows given once it is durable. Each reads one snapshot of five seconds at
/// most; with order, the columns its text orders its rows by, a unique one
/// last, it reads on past that after the last row it sent, and without it
/// fails limit there.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlQuery {
    pub(crate) handle: u64,
    pub(crate) text: String,
    pub(crate) values: Vec<Cell>,
    /// All, one, scalar or each.
    pub(crate) want: String,
    pub(crate) order: Option<Vec<SqlOrder>>,
    /// An upsert's, with want all or one.
    pub(crate) history: Option<SqlHistory>,
}

#[cfg(feature = "sql")]
impl Message for SqlQuery {
    const NAME: &'static str = "sql.Query";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.text = codec::str(r, "text")?,
                3 => message.values = codec::list(r, "values", codec::cell)?,
                4 => message.want = codec::str(r, "want")?,
                5 => message.order = Some(codec::list(r, "order", codec::message::<SqlOrder>)?),
                6 => message.history = Some(SqlHistory::read(r)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.text.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.text);
        }
        if !self.values.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.values, codec::write_cell);
        }
        if !self.want.is_empty() {
            map.field(out, 4);
            codec::write_str(out, &self.want);
        }
        if let Some(order) = &self.order {
            map.field(out, 5);
            codec::write_list(out, order, codec::write_message);
        }
        if let Some(history) = &self.history {
            map.field(out, 6);
            codec::write_message(out, history);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.text.len()
            + 1 + codec::list_size(&self.values, codec::cell_size)
            + 1 + 5 + self.want.len()
            + self.order.as_ref().map_or(0, |order| 1 + codec::list_size(order, codec::message_size))
            + self.history.as_ref().map_or(0, |history| 1 + history.size())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.text.is_empty()
            && self.values.is_empty()
            && self.want.is_empty()
            && self.order.is_none()
            && self.history.is_none()
    }
}

/// Rows a statement gave, a part of them a message: the first part names the
/// columns, and every row holds a value a column, in their order.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlRows {
    pub(crate) columns: Vec<String>,
    pub(crate) rows: Vec<Vec<Cell>>,
}

#[cfg(feature = "sql")]
impl Message for SqlRows {
    const NAME: &'static str = "sql.Rows";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.columns = codec::list(r, "columns", codec::str)?,
                2 => message.rows = codec::list(r, "rows", |r, name| codec::list(r, name, codec::cell))?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.columns.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.columns, codec::write_str);
        }
        if !self.rows.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.rows, |out, items| codec::write_list(out, items, codec::write_cell));
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.columns, |item| 5 + item.len())
            + 1 + codec::list_size(&self.rows, |item| codec::list_size(item, codec::cell_size))
    }

    fn is_zero(&self) -> bool {
        self.columns.is_empty()
            && self.rows.is_empty()
    }
}

/// A column of a statement's rows, a part of it a message, as one of three. A
/// column of INTEGERs alone goes as integers and one of REALs alone as reals,
/// 8 bytes a row, little end first; where a row holds NULL its bit of nulls is
/// set, and its value is 0 among integers and a NaN among reals, which SQLite
/// keeps none of. Any other column goes as values: text, blobs, and INTEGERs
/// beside REALs, neither read as the other.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlColumn {
    pub(crate) name: String,
    /// An int64 a row.
    pub(crate) integers: Option<Vec<u8>>,
    /// A float64 a row.
    pub(crate) reals: Option<Vec<u8>>,
    /// A bit a row, a byte's lowest first, set where the row holds NULL; absent when none does.
    pub(crate) nulls: Option<Vec<u8>>,
    pub(crate) values: Option<Vec<Cell>>,
}

#[cfg(feature = "sql")]
impl Message for SqlColumn {
    const NAME: &'static str = "sql.Column";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.integers = Some(codec::bin(r, "integers")?),
                3 => message.reals = Some(codec::bin(r, "reals")?),
                4 => message.nulls = Some(codec::bin(r, "nulls")?),
                5 => message.values = Some(codec::list(r, "values", codec::cell)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if let Some(integers) = &self.integers {
            map.field(out, 2);
            codec::write_bin(out, integers);
        }
        if let Some(reals) = &self.reals {
            map.field(out, 3);
            codec::write_bin(out, reals);
        }
        if let Some(nulls) = &self.nulls {
            map.field(out, 4);
            codec::write_bin(out, nulls);
        }
        if let Some(values) = &self.values {
            map.field(out, 5);
            codec::write_list(out, values, codec::write_cell);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + self.integers.as_ref().map_or(0, |integers| 1 + 5 + integers.len())
            + self.reals.as_ref().map_or(0, |reals| 1 + 5 + reals.len())
            + self.nulls.as_ref().map_or(0, |nulls| 1 + 5 + nulls.len())
            + self.values.as_ref().map_or(0, |values| 1 + codec::list_size(values, codec::cell_size))
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.integers.is_none()
            && self.reals.is_none()
            && self.nulls.is_none()
            && self.values.is_none()
    }
}

/// Rows a statement gave, by their columns, a part of them a message: every
/// part holds every column, in the statement's order and as the same one of
/// three, for the same rows.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlColumns {
    /// The rows of this part.
    pub(crate) rows: u64,
    /// The rows of every part.
    pub(crate) total: u64,
    pub(crate) columns: Vec<SqlColumn>,
}

#[cfg(feature = "sql")]
impl Message for SqlColumns {
    const NAME: &'static str = "sql.Columns";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.rows = codec::uint(r, "rows")?,
                2 => message.total = codec::uint(r, "total")?,
                3 => message.columns = codec::list(r, "columns", codec::message::<SqlColumn>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.rows != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.rows);
        }
        if self.total != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.total);
        }
        if !self.columns.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.columns, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
            + 1 + codec::list_size(&self.columns, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.rows == 0
            && self.total == 0
            && self.columns.is_empty()
    }
}

/// What a write changed: the rows, and SQLite's rowid of the row it inserted,
/// 0 when it inserted none.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlDone {
    pub(crate) changes: u64,
    pub(crate) last_insert_rowid: i64,
}

#[cfg(feature = "sql")]
impl Message for SqlDone {
    const NAME: &'static str = "sql.Done";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.changes = codec::uint(r, "changes")?,
                2 => message.last_insert_rowid = codec::int(r, "lastInsertRowid")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.changes != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.changes);
        }
        if self.last_insert_rowid != 0 {
            map.field(out, 2);
            codec::write_int(out, &self.last_insert_rowid);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.changes == 0
            && self.last_insert_rowid == 0
    }
}

/// Writes known before they run, written as one in a shared commit: its
/// statements, the adds of a queue kept in the database's file, and the
/// appends of a stream opened through the database.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlBatch {
    pub(crate) handle: u64,
    pub(crate) statements: Vec<SqlText>,
}

#[cfg(feature = "sql")]
impl Message for SqlBatch {
    const NAME: &'static str = "sql.Batch";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.statements = codec::list(r, "statements", codec::message::<SqlText>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.statements.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.statements, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.statements, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.statements.is_empty()
    }
}

/// What each write of a batch did, in their order: a job's add changed one
/// job, or none when its id was taken, and a stream's append the events its
/// stream holds no id of.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlBatched {
    pub(crate) done: Vec<SqlDone>,
}

#[cfg(feature = "sql")]
impl Message for SqlBatched {
    const NAME: &'static str = "sql.Batched";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.done = codec::list(r, "done", codec::message::<SqlDone>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.done.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.done, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.done, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.done.is_empty()
    }
}

/// Opens a transaction: it holds the database's writer until the client's last
/// DATA, five seconds at most.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlTxOpen {
    pub(crate) handle: u64,
    /// Never commits, whatever its last DATA says: sql.preview tells what its calls changed.
    pub(crate) preview: bool,
}

#[cfg(feature = "sql")]
impl Message for SqlTxOpen {
    const NAME: &'static str = "sql.TxOpen";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.preview = codec::bool(r, "preview")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if self.preview {
            map.field(out, 2);
            codec::write_bool(out, &self.preview);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 2
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && !self.preview
    }
}

/// A transaction's call, or its end: the last DATA commits, or not. A call is
/// a statement, or a call of kv or jobs on a bucket or a queue kept in the
/// database's file: a method of theirs with its request, kv.set or jobs.add,
/// which runs in the transaction; or records.append on a stream opened
/// through the database, whose events reach the stream once the transaction
/// commits, before its last DATA answers.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlTxCall {
    pub(crate) text: String,
    pub(crate) values: Vec<Cell>,
    /// All, one, scalar or exec; call for a method; nothing in the last.
    pub(crate) want: String,
    /// In the last: true commits, false rolls back.
    pub(crate) commit: bool,
    /// With want call: the method, its request in body.
    pub(crate) method: Option<u64>,
    pub(crate) body: Option<Vec<u8>>,
    /// With want all: the rows may come in several answers, each within the client's credit.
    pub(crate) parts: bool,
    /// S or ms: the store's time in this unit is the first ?'s value, before values, as a statement's.
    pub(crate) now: Option<String>,
    /// As a statement's.
    pub(crate) history: Option<SqlHistory>,
}

#[cfg(feature = "sql")]
impl Message for SqlTxCall {
    const NAME: &'static str = "sql.TxCall";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.text = codec::str(r, "text")?,
                2 => message.values = codec::list(r, "values", codec::cell)?,
                3 => message.want = codec::str(r, "want")?,
                4 => message.commit = codec::bool(r, "commit")?,
                5 => message.method = Some(codec::uint(r, "method")?),
                6 => message.body = Some(codec::bin(r, "body")?),
                7 => message.parts = codec::bool(r, "parts")?,
                8 => message.now = Some(codec::str(r, "now")?),
                9 => message.history = Some(SqlHistory::read(r)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.text.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.text);
        }
        if !self.values.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.values, codec::write_cell);
        }
        if !self.want.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.want);
        }
        if self.commit {
            map.field(out, 4);
            codec::write_bool(out, &self.commit);
        }
        if let Some(method) = &self.method {
            map.field(out, 5);
            codec::write_uint(out, method);
        }
        if let Some(body) = &self.body {
            map.field(out, 6);
            codec::write_bin(out, body);
        }
        if self.parts {
            map.field(out, 7);
            codec::write_bool(out, &self.parts);
        }
        if let Some(now) = &self.now {
            map.field(out, 8);
            codec::write_str(out, now);
        }
        if let Some(history) = &self.history {
            map.field(out, 9);
            codec::write_message(out, history);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.text.len()
            + 1 + codec::list_size(&self.values, codec::cell_size)
            + 1 + 5 + self.want.len()
            + 2
            + self.method.map_or(0, |_| 10)
            + self.body.as_ref().map_or(0, |body| 1 + 5 + body.len())
            + 2
            + self.now.as_ref().map_or(0, |now| 1 + 5 + now.len())
            + self.history.as_ref().map_or(0, |history| 1 + history.size())
    }

    fn is_zero(&self) -> bool {
        self.text.is_empty()
            && self.values.is_empty()
            && self.want.is_empty()
            && !self.commit
            && self.method.is_none()
            && self.body.is_none()
            && !self.parts
            && self.now.is_none()
            && self.history.is_none()
    }
}

/// A call's answer: its rows, what it changed, a method's answer, or why it
/// failed, which leaves the transaction as it was before the call. A call
/// that asked for parts may have its rows in several answers, every one but
/// the last saying more; one that did not is refused rows past one answer.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlTxAnswer {
    pub(crate) rows: Option<SqlRows>,
    pub(crate) done: Option<SqlDone>,
    pub(crate) failure: Option<Failure>,
    /// What a method answered, as its own answer.
    pub(crate) body: Option<Vec<u8>>,
    /// More of the same call's rows, or of a mirror's difference, follow in the next answer.
    pub(crate) more: bool,
}

#[cfg(feature = "sql")]
impl Message for SqlTxAnswer {
    const NAME: &'static str = "sql.TxAnswer";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.rows = Some(SqlRows::read(r)?),
                2 => message.done = Some(SqlDone::read(r)?),
                3 => message.failure = Some(Failure::read(r)?),
                4 => message.body = Some(codec::bin(r, "body")?),
                5 => message.more = codec::bool(r, "more")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if let Some(rows) = &self.rows {
            map.field(out, 1);
            codec::write_message(out, rows);
        }
        if let Some(done) = &self.done {
            map.field(out, 2);
            codec::write_message(out, done);
        }
        if let Some(failure) = &self.failure {
            map.field(out, 3);
            codec::write_message(out, failure);
        }
        if let Some(body) = &self.body {
            map.field(out, 4);
            codec::write_bin(out, body);
        }
        if self.more {
            map.field(out, 5);
            codec::write_bool(out, &self.more);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + self.rows.as_ref().map_or(0, |rows| 1 + rows.size())
            + self.done.as_ref().map_or(0, |done| 1 + done.size())
            + self.failure.as_ref().map_or(0, |failure| 1 + failure.size())
            + self.body.as_ref().map_or(0, |body| 1 + 5 + body.len())
            + 2
    }

    fn is_zero(&self) -> bool {
        self.rows.is_none()
            && self.done.is_none()
            && self.failure.is_none()
            && self.body.is_none()
            && !self.more
    }
}

/// A column a statement answers, without its rows: its name, the type its table
/// declares for it where it is a table's own column, as SQLite keeps it, which
/// table and column that is, and whether a row may hold null there.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlDescribedColumn {
    pub(crate) name: String,
    /// Absent for an expression.
    pub(crate) declared: Option<String>,
    /// False: no row holds null there; absent where the statement does not tell, and from a server older than the field.
    pub(crate) nullable: Option<bool>,
    /// The table whose own column it is, through any view or subquery; absent for an expression.
    pub(crate) table: Option<String>,
    /// The column of that table, whatever the statement calls it.
    pub(crate) column: Option<String>,
}

#[cfg(feature = "sql")]
impl Message for SqlDescribedColumn {
    const NAME: &'static str = "sql.DescribedColumn";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.name = codec::str(r, "name")?,
                2 => message.declared = Some(codec::str(r, "declared")?),
                3 => message.nullable = Some(codec::bool(r, "nullable")?),
                4 => message.table = Some(codec::str(r, "table")?),
                5 => message.column = Some(codec::str(r, "column")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.name.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.name);
        }
        if let Some(declared) = &self.declared {
            map.field(out, 2);
            codec::write_str(out, declared);
        }
        if let Some(nullable) = &self.nullable {
            map.field(out, 3);
            codec::write_bool(out, nullable);
        }
        if let Some(table) = &self.table {
            map.field(out, 4);
            codec::write_str(out, table);
        }
        if let Some(column) = &self.column {
            map.field(out, 5);
            codec::write_str(out, column);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.name.len()
            + self.declared.as_ref().map_or(0, |declared| 1 + 5 + declared.len())
            + self.nullable.map_or(0, |_| 2)
            + self.table.as_ref().map_or(0, |table| 1 + 5 + table.len())
            + self.column.as_ref().map_or(0, |column| 1 + 5 + column.len())
    }

    fn is_zero(&self) -> bool {
        self.name.is_empty()
            && self.declared.is_none()
            && self.nullable.is_none()
            && self.table.is_none()
            && self.column.is_none()
    }
}

/// A statement's columns in its order, whether or not it answers a row: it is
/// compiled on a reader and nothing of it runs. One that writes is invalid.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlDescribed {
    pub(crate) columns: Vec<SqlDescribedColumn>,
}

#[cfg(feature = "sql")]
impl Message for SqlDescribed {
    const NAME: &'static str = "sql.Described";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.columns = codec::list(r, "columns", codec::message::<SqlDescribedColumn>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.columns.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.columns, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.columns, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.columns.is_empty()
    }
}

/// A table that mirrors another system, given the source's list: replace
/// makes the scope, the rows whose columns hold its values, what the list
/// lists, and upsert writes what the list adds and changes. The table's key,
/// the columns that name a row at the source, is covered by a unique index or
/// its primary key. A row the same as held is not written. Inside a
/// transaction, as a call of sql.TxCall, it is the transaction's own, and its
/// handle is not read.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlMirror {
    pub(crate) handle: u64,
    pub(crate) table: String,
    pub(crate) key: Vec<String>,
    /// The column that marks what the source dropped with the store's time, rather than a delete.
    pub(crate) gone: Option<String>,
    /// The columns whose change makes a row changed: every column of the rows but the key's when absent.
    pub(crate) change_on: Option<Vec<String>>,
    /// Replace or upsert.
    pub(crate) mode: String,
    /// Replace: the columns of its scope.
    pub(crate) scope: Option<Vec<String>>,
    /// And their values, in their order.
    pub(crate) scope_values: Option<Vec<Cell>>,
    /// The list, one message at most.
    pub(crate) rows: SqlRows,
    /// Replace: writes nothing, and answers suspect, when fewer than this fraction of the live rows would stay live.
    pub(crate) min_kept: Option<f64>,
    /// S or ms: the unit gone marks the store's time in; ms when absent.
    pub(crate) gone_unit: Option<String>,
    /// Replace: the tag of the one difference it may write; another is a conflict, and nothing written.
    pub(crate) if_same: Option<String>,
    /// Upsert: the keys of rows to mark gone in the same write, each its values in the key's order.
    pub(crate) gone_keys: Option<Vec<Vec<Cell>>>,
    /// Inside a transaction: the number of the parts sent before it, whose rows and keys come before its own.
    pub(crate) parts: Option<u64>,
}

#[cfg(feature = "sql")]
impl Message for SqlMirror {
    const NAME: &'static str = "sql.Mirror";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.table = codec::str(r, "table")?,
                3 => message.key = codec::list(r, "key", codec::str)?,
                4 => message.gone = Some(codec::str(r, "gone")?),
                5 => message.change_on = Some(codec::list(r, "changeOn", codec::str)?),
                6 => message.mode = codec::str(r, "mode")?,
                7 => message.scope = Some(codec::list(r, "scope", codec::str)?),
                8 => message.scope_values = Some(codec::list(r, "scopeValues", codec::cell)?),
                9 => message.rows = SqlRows::read(r)?,
                10 => message.min_kept = Some(codec::float(r, "minKept")?),
                11 => message.gone_unit = Some(codec::str(r, "goneUnit")?),
                12 => message.if_same = Some(codec::str(r, "ifSame")?),
                13 => message.gone_keys = Some(codec::list(r, "goneKeys", |r, name| codec::list(r, name, codec::cell))?),
                14 => message.parts = Some(codec::uint(r, "parts")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.table.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.table);
        }
        if !self.key.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.key, codec::write_str);
        }
        if let Some(gone) = &self.gone {
            map.field(out, 4);
            codec::write_str(out, gone);
        }
        if let Some(change_on) = &self.change_on {
            map.field(out, 5);
            codec::write_list(out, change_on, codec::write_str);
        }
        if !self.mode.is_empty() {
            map.field(out, 6);
            codec::write_str(out, &self.mode);
        }
        if let Some(scope) = &self.scope {
            map.field(out, 7);
            codec::write_list(out, scope, codec::write_str);
        }
        if let Some(scope_values) = &self.scope_values {
            map.field(out, 8);
            codec::write_list(out, scope_values, codec::write_cell);
        }
        if !self.rows.is_zero() {
            map.field(out, 9);
            codec::write_message(out, &self.rows);
        }
        if let Some(min_kept) = &self.min_kept {
            map.field(out, 10);
            codec::write_float(out, min_kept);
        }
        if let Some(gone_unit) = &self.gone_unit {
            map.field(out, 11);
            codec::write_str(out, gone_unit);
        }
        if let Some(if_same) = &self.if_same {
            map.field(out, 12);
            codec::write_str(out, if_same);
        }
        if let Some(gone_keys) = &self.gone_keys {
            map.field(out, 13);
            codec::write_list(out, gone_keys, |out, items| codec::write_list(out, items, codec::write_cell));
        }
        if let Some(parts) = &self.parts {
            map.field(out, 14);
            codec::write_uint(out, parts);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.table.len()
            + 1 + codec::list_size(&self.key, |item| 5 + item.len())
            + self.gone.as_ref().map_or(0, |gone| 1 + 5 + gone.len())
            + self.change_on.as_ref().map_or(0, |change_on| 1 + codec::list_size(change_on, |item| 5 + item.len()))
            + 1 + 5 + self.mode.len()
            + self.scope.as_ref().map_or(0, |scope| 1 + codec::list_size(scope, |item| 5 + item.len()))
            + self.scope_values.as_ref().map_or(0, |scope_values| 1 + codec::list_size(scope_values, codec::cell_size))
            + 1 + self.rows.size()
            + self.min_kept.map_or(0, |_| 10)
            + self.gone_unit.as_ref().map_or(0, |gone_unit| 1 + 5 + gone_unit.len())
            + self.if_same.as_ref().map_or(0, |if_same| 1 + 5 + if_same.len())
            + self.gone_keys.as_ref().map_or(0, |gone_keys| 1 + codec::list_size(gone_keys, |item| codec::list_size(item, codec::cell_size)))
            + self.parts.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.table.is_empty()
            && self.key.is_empty()
            && self.gone.is_none()
            && self.change_on.is_none()
            && self.mode.is_empty()
            && self.scope.is_none()
            && self.scope_values.is_none()
            && self.rows.is_zero()
            && self.min_kept.is_none()
            && self.gone_unit.is_none()
            && self.if_same.is_none()
            && self.gone_keys.is_none()
            && self.parts.is_none()
    }
}

/// What a mirror's call changed, each row by columns: the list's, or the
/// table's when the list names none. A changed row is before as it was held
/// and after as the list gave it, in the same order; suspect wrote nothing.
/// The last of added, as many as returned has, were held marked gone, as
/// returned has them, in the same order. The tag digests the difference, the
/// same for the same one in every language; in parts, the last has it.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlDiff {
    pub(crate) columns: Vec<String>,
    pub(crate) added: Vec<Vec<Cell>>,
    pub(crate) before: Vec<Vec<Cell>>,
    pub(crate) after: Vec<Vec<Cell>>,
    pub(crate) gone: Vec<Vec<Cell>>,
    pub(crate) same: u64,
    pub(crate) suspect: bool,
    pub(crate) returned: Vec<Vec<Cell>>,
    pub(crate) tag: String,
}

#[cfg(feature = "sql")]
impl Message for SqlDiff {
    const NAME: &'static str = "sql.Diff";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.columns = codec::list(r, "columns", codec::str)?,
                2 => message.added = codec::list(r, "added", |r, name| codec::list(r, name, codec::cell))?,
                3 => message.before = codec::list(r, "before", |r, name| codec::list(r, name, codec::cell))?,
                4 => message.after = codec::list(r, "after", |r, name| codec::list(r, name, codec::cell))?,
                5 => message.gone = codec::list(r, "gone", |r, name| codec::list(r, name, codec::cell))?,
                6 => message.same = codec::uint(r, "same")?,
                7 => message.suspect = codec::bool(r, "suspect")?,
                8 => message.returned = codec::list(r, "returned", |r, name| codec::list(r, name, codec::cell))?,
                9 => message.tag = codec::str(r, "tag")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.columns.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.columns, codec::write_str);
        }
        if !self.added.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.added, |out, items| codec::write_list(out, items, codec::write_cell));
        }
        if !self.before.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.before, |out, items| codec::write_list(out, items, codec::write_cell));
        }
        if !self.after.is_empty() {
            map.field(out, 4);
            codec::write_list(out, &self.after, |out, items| codec::write_list(out, items, codec::write_cell));
        }
        if !self.gone.is_empty() {
            map.field(out, 5);
            codec::write_list(out, &self.gone, |out, items| codec::write_list(out, items, codec::write_cell));
        }
        if self.same != 0 {
            map.field(out, 6);
            codec::write_uint(out, &self.same);
        }
        if self.suspect {
            map.field(out, 7);
            codec::write_bool(out, &self.suspect);
        }
        if !self.returned.is_empty() {
            map.field(out, 8);
            codec::write_list(out, &self.returned, |out, items| codec::write_list(out, items, codec::write_cell));
        }
        if !self.tag.is_empty() {
            map.field(out, 9);
            codec::write_str(out, &self.tag);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.columns, |item| 5 + item.len())
            + 1 + codec::list_size(&self.added, |item| codec::list_size(item, codec::cell_size))
            + 1 + codec::list_size(&self.before, |item| codec::list_size(item, codec::cell_size))
            + 1 + codec::list_size(&self.after, |item| codec::list_size(item, codec::cell_size))
            + 1 + codec::list_size(&self.gone, |item| codec::list_size(item, codec::cell_size))
            + 10
            + 2
            + 1 + codec::list_size(&self.returned, |item| codec::list_size(item, codec::cell_size))
            + 1 + 5 + self.tag.len()
    }

    fn is_zero(&self) -> bool {
        self.columns.is_empty()
            && self.added.is_empty()
            && self.before.is_empty()
            && self.after.is_empty()
            && self.gone.is_empty()
            && self.same == 0
            && !self.suspect
            && self.returned.is_empty()
            && self.tag.is_empty()
    }
}

/// Begins a mirror's replace whose list comes in parts: the mirror and its
/// scope as sql.Mirror names them. Each add gives a part, which waits on the
/// database's writer outside the file; the commit makes the scope what every
/// part listed in one write, so that only what no part named is gone, and
/// answers its difference in parts, each within the client's credit. A run
/// is its connection's: one dropped, never committed, whose connection ended,
/// or that no call reached for five minutes writes nothing. A connection
/// holds 64 runs at once.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlBegin {
    pub(crate) handle: u64,
    pub(crate) table: String,
    pub(crate) key: Vec<String>,
    /// As sql.Mirror's.
    pub(crate) gone: Option<String>,
    /// S or ms; ms when absent.
    pub(crate) gone_unit: Option<String>,
    pub(crate) change_on: Option<Vec<String>>,
    /// The columns of its scope.
    pub(crate) scope: Option<Vec<String>>,
    /// And their values, in their order.
    pub(crate) scope_values: Option<Vec<Cell>>,
    /// The commit writes nothing, and answers suspect, when fewer than this fraction would stay live.
    pub(crate) min_kept: Option<f64>,
    /// As sql.Mirror's: the commit is a conflict when its difference is another.
    pub(crate) if_same: Option<String>,
}

#[cfg(feature = "sql")]
impl Message for SqlBegin {
    const NAME: &'static str = "sql.Begin";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.table = codec::str(r, "table")?,
                3 => message.key = codec::list(r, "key", codec::str)?,
                4 => message.gone = Some(codec::str(r, "gone")?),
                5 => message.gone_unit = Some(codec::str(r, "goneUnit")?),
                6 => message.change_on = Some(codec::list(r, "changeOn", codec::str)?),
                7 => message.scope = Some(codec::list(r, "scope", codec::str)?),
                8 => message.scope_values = Some(codec::list(r, "scopeValues", codec::cell)?),
                9 => message.min_kept = Some(codec::float(r, "minKept")?),
                10 => message.if_same = Some(codec::str(r, "ifSame")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.table.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.table);
        }
        if !self.key.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.key, codec::write_str);
        }
        if let Some(gone) = &self.gone {
            map.field(out, 4);
            codec::write_str(out, gone);
        }
        if let Some(gone_unit) = &self.gone_unit {
            map.field(out, 5);
            codec::write_str(out, gone_unit);
        }
        if let Some(change_on) = &self.change_on {
            map.field(out, 6);
            codec::write_list(out, change_on, codec::write_str);
        }
        if let Some(scope) = &self.scope {
            map.field(out, 7);
            codec::write_list(out, scope, codec::write_str);
        }
        if let Some(scope_values) = &self.scope_values {
            map.field(out, 8);
            codec::write_list(out, scope_values, codec::write_cell);
        }
        if let Some(min_kept) = &self.min_kept {
            map.field(out, 9);
            codec::write_float(out, min_kept);
        }
        if let Some(if_same) = &self.if_same {
            map.field(out, 10);
            codec::write_str(out, if_same);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.table.len()
            + 1 + codec::list_size(&self.key, |item| 5 + item.len())
            + self.gone.as_ref().map_or(0, |gone| 1 + 5 + gone.len())
            + self.gone_unit.as_ref().map_or(0, |gone_unit| 1 + 5 + gone_unit.len())
            + self.change_on.as_ref().map_or(0, |change_on| 1 + codec::list_size(change_on, |item| 5 + item.len()))
            + self.scope.as_ref().map_or(0, |scope| 1 + codec::list_size(scope, |item| 5 + item.len()))
            + self.scope_values.as_ref().map_or(0, |scope_values| 1 + codec::list_size(scope_values, codec::cell_size))
            + self.min_kept.map_or(0, |_| 10)
            + self.if_same.as_ref().map_or(0, |if_same| 1 + 5 + if_same.len())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.table.is_empty()
            && self.key.is_empty()
            && self.gone.is_none()
            && self.gone_unit.is_none()
            && self.change_on.is_none()
            && self.scope.is_none()
            && self.scope_values.is_none()
            && self.min_kept.is_none()
            && self.if_same.is_none()
    }
}

/// A part of a run's list, one message at most: rows of the first part's
/// columns, inside the scope, each key once in the whole run.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlAdd {
    /// The handle its begin answered.
    pub(crate) run: u64,
    pub(crate) rows: SqlRows,
}

#[cfg(feature = "sql")]
impl Message for SqlAdd {
    const NAME: &'static str = "sql.Add";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.run = codec::uint(r, "run")?,
                2 => message.rows = SqlRows::read(r)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.run != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.run);
        }
        if !self.rows.is_zero() {
            map.field(out, 2);
            codec::write_message(out, &self.rows);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + self.rows.size()
    }

    fn is_zero(&self) -> bool {
        self.run == 0
            && self.rows.is_zero()
    }
}

/// A run, by the handle its begin answered.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlRun {
    pub(crate) run: u64,
}

#[cfg(feature = "sql")]
impl Message for SqlRun {
    const NAME: &'static str = "sql.Run";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.run = codec::uint(r, "run")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.run != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.run);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
    }

    fn is_zero(&self) -> bool {
        self.run == 0
    }
}

/// A live query: a query whose answer is asked about later. A tag is a digest
/// of an answer's columns, rows and order, as text, the same for the same
/// answer on every platform and in every process.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlLive {
    pub(crate) handle: u64,
    pub(crate) text: String,
    pub(crate) values: Vec<Cell>,
    /// With sql.live.current: the tag asked about.
    pub(crate) tag: String,
}

#[cfg(feature = "sql")]
impl Message for SqlLive {
    const NAME: &'static str = "sql.Live";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.text = codec::str(r, "text")?,
                3 => message.values = codec::list(r, "values", codec::cell)?,
                4 => message.tag = codec::str(r, "tag")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.text.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.text);
        }
        if !self.values.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.values, codec::write_cell);
        }
        if !self.tag.is_empty() {
            map.field(out, 4);
            codec::write_str(out, &self.tag);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.text.len()
            + 1 + codec::list_size(&self.values, codec::cell_size)
            + 1 + 5 + self.tag.len()
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.text.is_empty()
            && self.values.is_empty()
            && self.tag.is_empty()
    }
}

/// A part of a live query's answer, and, in the last, its tag.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlSeen {
    pub(crate) rows: SqlRows,
    pub(crate) tag: String,
}

#[cfg(feature = "sql")]
impl Message for SqlSeen {
    const NAME: &'static str = "sql.Seen";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.rows = SqlRows::read(r)?,
                2 => message.tag = codec::str(r, "tag")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.rows.is_zero() {
            map.field(out, 1);
            codec::write_message(out, &self.rows);
        }
        if !self.tag.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.tag);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + self.rows.size()
            + 1 + 5 + self.tag.len()
    }

    fn is_zero(&self) -> bool {
        self.rows.is_zero()
            && self.tag.is_empty()
    }
}

/// Whether a live query's answer is the one of the tag asked about.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlCurrent {
    pub(crate) same: bool,
}

#[cfg(feature = "sql")]
impl Message for SqlCurrent {
    const NAME: &'static str = "sql.Current";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.same = codec::bool(r, "same")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.same {
            map.field(out, 1);
            codec::write_bool(out, &self.same);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
    }

    fn is_zero(&self) -> bool {
        !self.same
    }
}

/// A live query's changes, its rows told apart by the columns key names, or by
/// the primary key of table. With since, the tag of the answer the client
/// holds, nothing comes first while that is the answer still.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlChanges {
    pub(crate) handle: u64,
    pub(crate) text: String,
    pub(crate) values: Vec<Cell>,
    pub(crate) key: Vec<String>,
    /// Without key: the table whose primary key it is.
    pub(crate) table: String,
    pub(crate) since: Option<String>,
}

#[cfg(feature = "sql")]
impl Message for SqlChanges {
    const NAME: &'static str = "sql.Changes";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.text = codec::str(r, "text")?,
                3 => message.values = codec::list(r, "values", codec::cell)?,
                4 => message.key = codec::list(r, "key", codec::str)?,
                5 => message.table = codec::str(r, "table")?,
                6 => message.since = Some(codec::str(r, "since")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.text.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.text);
        }
        if !self.values.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.values, codec::write_cell);
        }
        if !self.key.is_empty() {
            map.field(out, 4);
            codec::write_list(out, &self.key, codec::write_str);
        }
        if !self.table.is_empty() {
            map.field(out, 5);
            codec::write_str(out, &self.table);
        }
        if let Some(since) = &self.since {
            map.field(out, 6);
            codec::write_str(out, since);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.text.len()
            + 1 + codec::list_size(&self.values, codec::cell_size)
            + 1 + codec::list_size(&self.key, |item| 5 + item.len())
            + 1 + 5 + self.table.len()
            + self.since.as_ref().map_or(0, |since| 1 + 5 + since.len())
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.text.is_empty()
            && self.values.is_empty()
            && self.key.is_empty()
            && self.table.is_empty()
            && self.since.is_none()
    }
}

/// What moved of an answer since the change before: the rows added and
/// changed as they are now, and the keys of those gone, each key's values in
/// the key's order. With reset, added is the whole answer, and what the client
/// held is to be forgotten. A change past one message goes in parts, each but
/// the last with more; only the first names the columns, and only the last
/// has the tag.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlChange {
    pub(crate) columns: Vec<String>,
    pub(crate) added: Vec<Vec<Cell>>,
    pub(crate) changed: Vec<Vec<Cell>>,
    pub(crate) gone: Vec<Vec<Cell>>,
    pub(crate) reset: bool,
    pub(crate) tag: String,
    pub(crate) more: bool,
    /// In the first part: the columns whose values gone holds.
    pub(crate) key: Vec<String>,
}

#[cfg(feature = "sql")]
impl Message for SqlChange {
    const NAME: &'static str = "sql.Change";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.columns = codec::list(r, "columns", codec::str)?,
                2 => message.added = codec::list(r, "added", |r, name| codec::list(r, name, codec::cell))?,
                3 => message.changed = codec::list(r, "changed", |r, name| codec::list(r, name, codec::cell))?,
                4 => message.gone = codec::list(r, "gone", |r, name| codec::list(r, name, codec::cell))?,
                5 => message.reset = codec::bool(r, "reset")?,
                6 => message.tag = codec::str(r, "tag")?,
                7 => message.more = codec::bool(r, "more")?,
                8 => message.key = codec::list(r, "key", codec::str)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.columns.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.columns, codec::write_str);
        }
        if !self.added.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.added, |out, items| codec::write_list(out, items, codec::write_cell));
        }
        if !self.changed.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.changed, |out, items| codec::write_list(out, items, codec::write_cell));
        }
        if !self.gone.is_empty() {
            map.field(out, 4);
            codec::write_list(out, &self.gone, |out, items| codec::write_list(out, items, codec::write_cell));
        }
        if self.reset {
            map.field(out, 5);
            codec::write_bool(out, &self.reset);
        }
        if !self.tag.is_empty() {
            map.field(out, 6);
            codec::write_str(out, &self.tag);
        }
        if self.more {
            map.field(out, 7);
            codec::write_bool(out, &self.more);
        }
        if !self.key.is_empty() {
            map.field(out, 8);
            codec::write_list(out, &self.key, codec::write_str);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.columns, |item| 5 + item.len())
            + 1 + codec::list_size(&self.added, |item| codec::list_size(item, codec::cell_size))
            + 1 + codec::list_size(&self.changed, |item| codec::list_size(item, codec::cell_size))
            + 1 + codec::list_size(&self.gone, |item| codec::list_size(item, codec::cell_size))
            + 2
            + 1 + 5 + self.tag.len()
            + 2
            + 1 + codec::list_size(&self.key, |item| 5 + item.len())
    }

    fn is_zero(&self) -> bool {
        self.columns.is_empty()
            && self.added.is_empty()
            && self.changed.is_empty()
            && self.gone.is_empty()
            && !self.reset
            && self.tag.is_empty()
            && !self.more
            && self.key.is_empty()
    }
}

/// What a transaction expects of a live query: that its answer, read inside
/// the transaction, is the one of this tag still.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlExpect {
    pub(crate) text: String,
    pub(crate) values: Vec<Cell>,
    pub(crate) tag: String,
}

#[cfg(feature = "sql")]
impl Message for SqlExpect {
    const NAME: &'static str = "sql.Expect";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.text = codec::str(r, "text")?,
                2 => message.values = codec::list(r, "values", codec::cell)?,
                3 => message.tag = codec::str(r, "tag")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.text.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.text);
        }
        if !self.values.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.values, codec::write_cell);
        }
        if !self.tag.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.tag);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.text.len()
            + 1 + codec::list_size(&self.values, codec::cell_size)
            + 1 + 5 + self.tag.len()
    }

    fn is_zero(&self) -> bool {
        self.text.is_empty()
            && self.values.is_empty()
            && self.tag.is_empty()
    }
}

/// Opens a log of the database's, made the first time: entries appended under a
/// key, each key numbering its own from 1. A connection that only reads makes
/// none, and is refused one the file does not hold.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlLogOpen {
    pub(crate) handle: u64,
    /// [a-z0-9][a-z0-9_-]{0,63}.
    pub(crate) log: String,
    /// How long the log keeps an entry, its own, kept in the file; absent changes nothing. Milliseconds.
    pub(crate) keep: Option<u64>,
}

#[cfg(feature = "sql")]
impl Message for SqlLogOpen {
    const NAME: &'static str = "sql.LogOpen";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.log = codec::str(r, "log")?,
                3 => message.keep = Some(codec::uint(r, "keep")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.log.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.log);
        }
        if let Some(keep) = &self.keep {
            map.field(out, 3);
            codec::write_uint(out, keep);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.log.len()
            + self.keep.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.log.is_empty()
            && self.keep.is_none()
    }
}

/// Appends a value under a key. Inside a transaction, as a call of sql.TxCall,
/// it commits with the rows.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlLogAppend {
    /// The handle its open answered.
    pub(crate) log: u64,
    pub(crate) key: String,
    /// Its JSON as str, or bytes as bin; always there, no bytes being a value too.
    pub(crate) value: Option<Cell>,
    /// Only while the key's newest entry has this number, 0 for none: a conflict otherwise.
    pub(crate) if_seq: Option<u64>,
}

#[cfg(feature = "sql")]
impl Message for SqlLogAppend {
    const NAME: &'static str = "sql.LogAppend";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.log = codec::uint(r, "log")?,
                2 => message.key = codec::str(r, "key")?,
                3 => message.value = Some(codec::cell(r, "value")?),
                4 => message.if_seq = Some(codec::uint(r, "ifSeq")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.log != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.log);
        }
        if !self.key.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.key);
        }
        if let Some(value) = &self.value {
            map.field(out, 3);
            codec::write_cell(out, value);
        }
        if let Some(if_seq) = &self.if_seq {
            map.field(out, 4);
            codec::write_uint(out, if_seq);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.key.len()
            + self.value.as_ref().map_or(0, |value| 1 + codec::cell_size(value))
            + self.if_seq.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.log == 0
            && self.key.is_empty()
            && self.value.is_none()
            && self.if_seq.is_none()
    }
}

#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlLogAppended {
    /// The entry's number, the next of its key.
    pub(crate) seq: u64,
}

#[cfg(feature = "sql")]
impl Message for SqlLogAppended {
    const NAME: &'static str = "sql.LogAppended";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.seq = codec::uint(r, "seq")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.seq != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.seq);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
    }

    fn is_zero(&self) -> bool {
        self.seq == 0
    }
}

/// The entries of a key after a number, 0 for the first.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlLogRead {
    pub(crate) log: u64,
    pub(crate) key: String,
    pub(crate) after: u64,
    /// Sql.log.list: the entries at most, 1000 or past the first a megabyte whatever it says.
    pub(crate) limit: u64,
}

#[cfg(feature = "sql")]
impl Message for SqlLogRead {
    const NAME: &'static str = "sql.LogRead";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.log = codec::uint(r, "log")?,
                2 => message.key = codec::str(r, "key")?,
                3 => message.after = codec::uint(r, "after")?,
                4 => message.limit = codec::uint(r, "limit")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.log != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.log);
        }
        if !self.key.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.key);
        }
        if self.after != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.after);
        }
        if self.limit != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.limit);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.key.len()
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.log == 0
            && self.key.is_empty()
            && self.after == 0
            && self.limit == 0
    }
}

#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlLogEntry {
    pub(crate) seq: u64,
    /// Unix milliseconds.
    pub(crate) at: i64,
    pub(crate) value: Option<Cell>,
}

#[cfg(feature = "sql")]
impl Message for SqlLogEntry {
    const NAME: &'static str = "sql.LogEntry";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.seq = codec::uint(r, "seq")?,
                2 => message.at = codec::int(r, "at")?,
                3 => message.value = Some(codec::cell(r, "value")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.seq != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.seq);
        }
        if self.at != 0 {
            map.field(out, 2);
            codec::write_int(out, &self.at);
        }
        if let Some(value) = &self.value {
            map.field(out, 3);
            codec::write_cell(out, value);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
            + self.value.as_ref().map_or(0, |value| 1 + codec::cell_size(value))
    }

    fn is_zero(&self) -> bool {
        self.seq == 0
            && self.at == 0
            && self.value.is_none()
    }
}

/// What stands for the entries a log has no more: those after seq follow.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlLogReset {
    pub(crate) seq: u64,
    /// What they were compacted to; absent where they were dropped, or none were there.
    pub(crate) state: Option<Vec<u8>>,
    /// The state is bytes; its JSON as UTF-8 when not.
    pub(crate) bytes: bool,
}

#[cfg(feature = "sql")]
impl Message for SqlLogReset {
    const NAME: &'static str = "sql.LogReset";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.seq = codec::uint(r, "seq")?,
                2 => message.state = Some(codec::bin(r, "state")?),
                3 => message.bytes = codec::bool(r, "bytes")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.seq != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.seq);
        }
        if let Some(state) = &self.state {
            map.field(out, 2);
            codec::write_bin(out, state);
        }
        if self.bytes {
            map.field(out, 3);
            codec::write_bool(out, &self.bytes);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + self.state.as_ref().map_or(0, |state| 1 + 5 + state.len())
            + 2
    }

    fn is_zero(&self) -> bool {
        self.seq == 0
            && self.state.is_none()
            && !self.bytes
    }
}

/// Entries of a key in their order. A reset comes before them, where what was
/// asked for is not all there. A tail gives a state past one message in parts,
/// each but the last with more, the last with the entries.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlLogPage {
    pub(crate) entries: Vec<SqlLogEntry>,
    /// Sql.log.list: the next page's after; absent once this holds the newest.
    pub(crate) next: Option<u64>,
    /// The number of the key's newest entry; 0 before the first.
    pub(crate) newest: u64,
    pub(crate) reset: Option<SqlLogReset>,
    pub(crate) more: bool,
}

#[cfg(feature = "sql")]
impl Message for SqlLogPage {
    const NAME: &'static str = "sql.LogPage";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.entries = codec::list(r, "entries", codec::message::<SqlLogEntry>)?,
                2 => message.next = Some(codec::uint(r, "next")?),
                3 => message.newest = codec::uint(r, "newest")?,
                4 => message.reset = Some(SqlLogReset::read(r)?),
                5 => message.more = codec::bool(r, "more")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.entries.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.entries, codec::write_message);
        }
        if let Some(next) = &self.next {
            map.field(out, 2);
            codec::write_uint(out, next);
        }
        if self.newest != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.newest);
        }
        if let Some(reset) = &self.reset {
            map.field(out, 4);
            codec::write_message(out, reset);
        }
        if self.more {
            map.field(out, 5);
            codec::write_bool(out, &self.more);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.entries, codec::message_size)
            + self.next.map_or(0, |_| 10)
            + 10
            + self.reset.as_ref().map_or(0, |reset| 1 + reset.size())
            + 2
    }

    fn is_zero(&self) -> bool {
        self.entries.is_empty()
            && self.next.is_none()
            && self.newest == 0
            && self.reset.is_none()
            && !self.more
    }
}

/// Puts a state in the place of the entries it was made of: a conflict when
/// the key was compacted since they were read.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlLogCompact {
    pub(crate) log: u64,
    pub(crate) key: String,
    /// The seq of the reset the entries were read with, 0 without one.
    pub(crate) began: u64,
    /// The last entry the state holds.
    pub(crate) through: u64,
    /// As an entry's value.
    pub(crate) state: Option<Cell>,
}

#[cfg(feature = "sql")]
impl Message for SqlLogCompact {
    const NAME: &'static str = "sql.LogCompact";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.log = codec::uint(r, "log")?,
                2 => message.key = codec::str(r, "key")?,
                3 => message.began = codec::uint(r, "began")?,
                4 => message.through = codec::uint(r, "through")?,
                5 => message.state = Some(codec::cell(r, "state")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.log != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.log);
        }
        if !self.key.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.key);
        }
        if self.began != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.began);
        }
        if self.through != 0 {
            map.field(out, 4);
            codec::write_uint(out, &self.through);
        }
        if let Some(state) = &self.state {
            map.field(out, 5);
            codec::write_cell(out, state);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.key.len()
            + 10
            + 10
            + self.state.as_ref().map_or(0, |state| 1 + codec::cell_size(state))
    }

    fn is_zero(&self) -> bool {
        self.log == 0
            && self.key.is_empty()
            && self.began == 0
            && self.through == 0
            && self.state.is_none()
    }
}

/// Deletes every entry of a key and its state in one commit. Inside a
/// transaction, as a call of sql.TxCall, it commits with the rows.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlLogDelete {
    pub(crate) log: u64,
    pub(crate) key: String,
}

#[cfg(feature = "sql")]
impl Message for SqlLogDelete {
    const NAME: &'static str = "sql.LogDelete";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.log = codec::uint(r, "log")?,
                2 => message.key = codec::str(r, "key")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.log != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.log);
        }
        if !self.key.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.key);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.key.len()
    }

    fn is_zero(&self) -> bool {
        self.log == 0
            && self.key.is_empty()
    }
}

#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlLogDrop {
    pub(crate) handle: u64,
    pub(crate) log: String,
}

#[cfg(feature = "sql")]
impl Message for SqlLogDrop {
    const NAME: &'static str = "sql.LogDrop";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.log = codec::str(r, "log")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.log.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.log);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.log.len()
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.log.is_empty()
    }
}

#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlDropped {
    /// Whether there was one.
    pub(crate) dropped: bool,
}

#[cfg(feature = "sql")]
impl Message for SqlDropped {
    const NAME: &'static str = "sql.Dropped";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.dropped = codec::bool(r, "dropped")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.dropped {
            map.field(out, 1);
            codec::write_bool(out, &self.dropped);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 2
    }

    fn is_zero(&self) -> bool {
        !self.dropped
    }
}

/// Follows a table, and reads its changes: a log its own triggers write.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlTableFollow {
    pub(crate) handle: u64,
    pub(crate) table: String,
    /// As a log's. Milliseconds.
    pub(crate) keep: Option<u64>,
}

#[cfg(feature = "sql")]
impl Message for SqlTableFollow {
    const NAME: &'static str = "sql.TableFollow";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.table = codec::str(r, "table")?,
                3 => message.keep = Some(codec::uint(r, "keep")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.table.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.table);
        }
        if let Some(keep) = &self.keep {
            map.field(out, 3);
            codec::write_uint(out, keep);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.table.len()
            + self.keep.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.table.is_empty()
            && self.keep.is_none()
    }
}

#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlTableRead {
    /// The handle its follow answered.
    pub(crate) changes: u64,
    pub(crate) after: u64,
    /// As sql.LogRead's.
    pub(crate) limit: u64,
}

#[cfg(feature = "sql")]
impl Message for SqlTableRead {
    const NAME: &'static str = "sql.TableRead";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.changes = codec::uint(r, "changes")?,
                2 => message.after = codec::uint(r, "after")?,
                3 => message.limit = codec::uint(r, "limit")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.changes != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.changes);
        }
        if self.after != 0 {
            map.field(out, 2);
            codec::write_uint(out, &self.after);
        }
        if self.limit != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.limit);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 10
            + 10
    }

    fn is_zero(&self) -> bool {
        self.changes == 0
            && self.after == 0
            && self.limit == 0
    }
}

#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlTableChange {
    pub(crate) seq: u64,
    /// Insert, update or delete.
    pub(crate) op: String,
    /// The row's primary key's values, in the key's order.
    pub(crate) key: Vec<Cell>,
}

#[cfg(feature = "sql")]
impl Message for SqlTableChange {
    const NAME: &'static str = "sql.TableChange";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.seq = codec::uint(r, "seq")?,
                2 => message.op = codec::str(r, "op")?,
                3 => message.key = codec::list(r, "key", codec::cell)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.seq != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.seq);
        }
        if !self.op.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.op);
        }
        if !self.key.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.key, codec::write_cell);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.op.len()
            + 1 + codec::list_size(&self.key, codec::cell_size)
    }

    fn is_zero(&self) -> bool {
        self.seq == 0
            && self.op.is_empty()
            && self.key.is_empty()
    }
}

/// A table's changes in their order. With reset, those asked for are not all
/// there, and these come after the number it gives.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlTableChanges {
    pub(crate) changes: Vec<SqlTableChange>,
    pub(crate) next: Option<u64>,
    pub(crate) newest: u64,
    pub(crate) reset: Option<u64>,
}

#[cfg(feature = "sql")]
impl Message for SqlTableChanges {
    const NAME: &'static str = "sql.TableChanges";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.changes = codec::list(r, "changes", codec::message::<SqlTableChange>)?,
                2 => message.next = Some(codec::uint(r, "next")?),
                3 => message.newest = codec::uint(r, "newest")?,
                4 => message.reset = Some(codec::uint(r, "reset")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.changes.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.changes, codec::write_message);
        }
        if let Some(next) = &self.next {
            map.field(out, 2);
            codec::write_uint(out, next);
        }
        if self.newest != 0 {
            map.field(out, 3);
            codec::write_uint(out, &self.newest);
        }
        if let Some(reset) = &self.reset {
            map.field(out, 4);
            codec::write_uint(out, reset);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.changes, codec::message_size)
            + self.next.map_or(0, |_| 10)
            + 10
            + self.reset.map_or(0, |_| 10)
    }

    fn is_zero(&self) -> bool {
        self.changes.is_empty()
            && self.next.is_none()
            && self.newest == 0
            && self.reset.is_none()
    }
}

#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlTableUnfollow {
    pub(crate) handle: u64,
    pub(crate) table: String,
}

#[cfg(feature = "sql")]
impl Message for SqlTableUnfollow {
    const NAME: &'static str = "sql.TableUnfollow";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.table = codec::str(r, "table")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.table.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.table);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.table.len()
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.table.is_empty()
    }
}

/// Has everything the transaction changes from here on be taken back for as
/// long as keep says. A call of sql.TxCall alone; asked twice in a
/// transaction, it answers the same id, kept for the longer of the two.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlUndoable {
    /// Milliseconds.
    pub(crate) keep: u64,
}

#[cfg(feature = "sql")]
impl Message for SqlUndoable {
    const NAME: &'static str = "sql.Undoable";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.keep = codec::uint(r, "keep")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.keep != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.keep);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
    }

    fn is_zero(&self) -> bool {
        self.keep == 0
    }
}

#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlUndoId {
    /// What sql.undo takes.
    pub(crate) undo: String,
}

#[cfg(feature = "sql")]
impl Message for SqlUndoId {
    const NAME: &'static str = "sql.UndoId";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.undo = codec::str(r, "undo")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.undo.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.undo);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.undo.len()
    }

    fn is_zero(&self) -> bool {
        self.undo.is_empty()
    }
}

/// Takes back what a transaction changed, in a transaction of its own: a
/// column goes back if it still holds what the transaction left there, a row it
/// inserted goes if nobody touched it, and one it deleted comes back. An id
/// whose time ran out is not_found.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlUndo {
    pub(crate) handle: u64,
    pub(crate) undo: String,
    /// All of it or none: a conflict when anything was changed since.
    pub(crate) if_unchanged: bool,
}

#[cfg(feature = "sql")]
impl Message for SqlUndo {
    const NAME: &'static str = "sql.Undo";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.undo = codec::str(r, "undo")?,
                3 => message.if_unchanged = codec::bool(r, "ifUnchanged")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.undo.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.undo);
        }
        if self.if_unchanged {
            map.field(out, 3);
            codec::write_bool(out, &self.if_unchanged);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.undo.len()
            + 2
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.undo.is_empty()
            && !self.if_unchanged
    }
}

/// A row that stayed, in whole or in the columns somebody changed since.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlSkipped {
    pub(crate) table: String,
    /// Its primary key's values in the key's order, or its rowid.
    pub(crate) key: Vec<Cell>,
    /// None when the row as a whole cannot go back.
    pub(crate) columns: Vec<String>,
}

#[cfg(feature = "sql")]
impl Message for SqlSkipped {
    const NAME: &'static str = "sql.Skipped";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.table = codec::str(r, "table")?,
                2 => message.key = codec::list(r, "key", codec::cell)?,
                3 => message.columns = codec::list(r, "columns", codec::str)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.table.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.table);
        }
        if !self.key.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.key, codec::write_cell);
        }
        if !self.columns.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.columns, codec::write_str);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.table.len()
            + 1 + codec::list_size(&self.key, codec::cell_size)
            + 1 + codec::list_size(&self.columns, |item| 5 + item.len())
    }

    fn is_zero(&self) -> bool {
        self.table.is_empty()
            && self.key.is_empty()
            && self.columns.is_empty()
    }
}

/// What an undo took back: nothing, and no redo, at the second of one id.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlUndone {
    /// The rows that went back.
    pub(crate) undone: u64,
    pub(crate) skipped: Vec<SqlSkipped>,
    /// Takes this undo back; absent when it changed nothing.
    pub(crate) redo: Option<String>,
}

#[cfg(feature = "sql")]
impl Message for SqlUndone {
    const NAME: &'static str = "sql.Undone";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.undone = codec::uint(r, "undone")?,
                2 => message.skipped = codec::list(r, "skipped", codec::message::<SqlSkipped>)?,
                3 => message.redo = Some(codec::str(r, "redo")?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.undone != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.undone);
        }
        if !self.skipped.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.skipped, codec::write_message);
        }
        if let Some(redo) = &self.redo {
            map.field(out, 3);
            codec::write_str(out, redo);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.skipped, codec::message_size)
            + self.redo.as_ref().map_or(0, |redo| 1 + 5 + redo.len())
    }

    fn is_zero(&self) -> bool {
        self.undone == 0
            && self.skipped.is_empty()
            && self.redo.is_none()
    }
}

/// What a transaction did to a row: insert, update or delete in op, with the
/// columns an update changed, or the whole row. A row that ended as it began
/// is not among them.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlRowChange {
    pub(crate) table: String,
    pub(crate) key: Vec<Cell>,
    /// Insert, update or delete.
    pub(crate) op: String,
    pub(crate) columns: Vec<String>,
    /// Absent for an insert.
    pub(crate) before: Option<Vec<Cell>>,
    /// Absent for a delete.
    pub(crate) after: Option<Vec<Cell>>,
}

#[cfg(feature = "sql")]
impl Message for SqlRowChange {
    const NAME: &'static str = "sql.RowChange";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.table = codec::str(r, "table")?,
                2 => message.key = codec::list(r, "key", codec::cell)?,
                3 => message.op = codec::str(r, "op")?,
                4 => message.columns = codec::list(r, "columns", codec::str)?,
                5 => message.before = Some(codec::list(r, "before", codec::cell)?),
                6 => message.after = Some(codec::list(r, "after", codec::cell)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.table.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.table);
        }
        if !self.key.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.key, codec::write_cell);
        }
        if !self.op.is_empty() {
            map.field(out, 3);
            codec::write_str(out, &self.op);
        }
        if !self.columns.is_empty() {
            map.field(out, 4);
            codec::write_list(out, &self.columns, codec::write_str);
        }
        if let Some(before) = &self.before {
            map.field(out, 5);
            codec::write_list(out, before, codec::write_cell);
        }
        if let Some(after) = &self.after {
            map.field(out, 6);
            codec::write_list(out, after, codec::write_cell);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.table.len()
            + 1 + codec::list_size(&self.key, codec::cell_size)
            + 1 + 5 + self.op.len()
            + 1 + codec::list_size(&self.columns, |item| 5 + item.len())
            + self.before.as_ref().map_or(0, |before| 1 + codec::list_size(before, codec::cell_size))
            + self.after.as_ref().map_or(0, |after| 1 + codec::list_size(after, codec::cell_size))
    }

    fn is_zero(&self) -> bool {
        self.table.is_empty()
            && self.key.is_empty()
            && self.op.is_empty()
            && self.columns.is_empty()
            && self.before.is_none()
            && self.after.is_none()
    }
}

#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlRowChanges {
    pub(crate) changes: Vec<SqlRowChange>,
}

#[cfg(feature = "sql")]
impl Message for SqlRowChanges {
    const NAME: &'static str = "sql.RowChanges";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.changes = codec::list(r, "changes", codec::message::<SqlRowChange>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.changes.is_empty() {
            map.field(out, 1);
            codec::write_list(out, &self.changes, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + codec::list_size(&self.changes, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.changes.is_empty()
    }
}

/// What the client's handles declare of their tables, so that a write of
/// anybody's keeps their histories and an undo raises their versions: until
/// the store closes, the last said of a table standing.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlTrack {
    pub(crate) handle: u64,
    pub(crate) tables: Vec<SqlTracked>,
}

#[cfg(feature = "sql")]
impl Message for SqlTrack {
    const NAME: &'static str = "sql.Track";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.tables = codec::list(r, "tables", codec::message::<SqlTracked>)?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.tables.is_empty() {
            map.field(out, 2);
            codec::write_list(out, &self.tables, codec::write_message);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + codec::list_size(&self.tables, codec::message_size)
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.tables.is_empty()
    }
}

#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlTracked {
    pub(crate) table: String,
    /// Its version column.
    pub(crate) version: String,
    pub(crate) history: Option<SqlHistory>,
}

#[cfg(feature = "sql")]
impl Message for SqlTracked {
    const NAME: &'static str = "sql.Tracked";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.table = codec::str(r, "table")?,
                2 => message.version = codec::str(r, "version")?,
                3 => message.history = Some(SqlHistory::read(r)?),
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if !self.table.is_empty() {
            map.field(out, 1);
            codec::write_str(out, &self.table);
        }
        if !self.version.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.version);
        }
        if let Some(history) = &self.history {
            map.field(out, 3);
            codec::write_message(out, history);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 1 + 5 + self.table.len()
            + 1 + 5 + self.version.len()
            + self.history.as_ref().map_or(0, |history| 1 + history.size())
    }

    fn is_zero(&self) -> bool {
        self.table.is_empty()
            && self.version.is_empty()
            && self.history.is_none()
    }
}

/// A part of the list of a mirror's call inside a transaction, which one
/// message does not carry: its rows, of the first part's columns, and its keys
/// to mark gone. The sql.mirror or sql.mirror.diff that names parts by the
/// same number takes them, and ends them; a part that fails ends them too.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlMirrorPart {
    /// A number of the client's own, one a call.
    pub(crate) parts: u64,
    pub(crate) rows: SqlRows,
    pub(crate) gone_keys: Vec<Vec<Cell>>,
}

#[cfg(feature = "sql")]
impl Message for SqlMirrorPart {
    const NAME: &'static str = "sql.MirrorPart";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.parts = codec::uint(r, "parts")?,
                2 => message.rows = SqlRows::read(r)?,
                3 => message.gone_keys = codec::list(r, "goneKeys", |r, name| codec::list(r, name, codec::cell))?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.parts != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.parts);
        }
        if !self.rows.is_zero() {
            map.field(out, 2);
            codec::write_message(out, &self.rows);
        }
        if !self.gone_keys.is_empty() {
            map.field(out, 3);
            codec::write_list(out, &self.gone_keys, |out, items| codec::write_list(out, items, codec::write_cell));
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + self.rows.size()
            + 1 + codec::list_size(&self.gone_keys, |item| codec::list_size(item, codec::cell_size))
    }

    fn is_zero(&self) -> bool {
        self.parts == 0
            && self.rows.is_zero()
            && self.gone_keys.is_empty()
    }
}

/// Copies a database whole, as it stands at one moment, under a name the store
/// does not hold, conflict otherwise, and opens the copy. It lies in local/,
/// in no backup and no node's to copy, unless backup says; its queues' workers
/// take no job unless runJobs does.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlFork {
    pub(crate) handle: u64,
    pub(crate) name: String,
    /// The store removes it once it is this old; kept until dropped when absent. Milliseconds.
    pub(crate) ttl: Option<u64>,
    pub(crate) backup: bool,
    pub(crate) run_jobs: bool,
}

#[cfg(feature = "sql")]
impl Message for SqlFork {
    const NAME: &'static str = "sql.Fork";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                2 => message.name = codec::str(r, "name")?,
                3 => message.ttl = Some(codec::uint(r, "ttl")?),
                4 => message.backup = codec::bool(r, "backup")?,
                5 => message.run_jobs = codec::bool(r, "runJobs")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        if !self.name.is_empty() {
            map.field(out, 2);
            codec::write_str(out, &self.name);
        }
        if let Some(ttl) = &self.ttl {
            map.field(out, 3);
            codec::write_uint(out, ttl);
        }
        if self.backup {
            map.field(out, 4);
            codec::write_bool(out, &self.backup);
        }
        if self.run_jobs {
            map.field(out, 5);
            codec::write_bool(out, &self.run_jobs);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
            + 1 + 5 + self.name.len()
            + self.ttl.map_or(0, |_| 10)
            + 2
            + 2
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
            && self.name.is_empty()
            && self.ttl.is_none()
            && !self.backup
            && !self.run_jobs
    }
}

/// A fork, by its handle: any other database is invalid, and stays.
#[cfg(feature = "sql")]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SqlDropFork {
    pub(crate) handle: u64,
}

#[cfg(feature = "sql")]
impl Message for SqlDropFork {
    const NAME: &'static str = "sql.DropFork";

    fn read(r: &mut Reader<'_>) -> Result<Self, Failure> {
        let mut message = Self::default();
        let mut seen = 0;
        for _ in 0..codec::fields(r, Self::NAME)? {
            match codec::field(r, Self::NAME, &mut seen)? {
                1 => message.handle = codec::uint(r, "handle")?,
                number => return Err(codec::unknown(number, Self::NAME)),
            }
        }
        Ok(message)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut map = Map::open(out);
        if self.handle != 0 {
            map.field(out, 1);
            codec::write_uint(out, &self.handle);
        }
        map.close(out);
    }

    fn size(&self) -> usize {
        3
            + 10
    }

    fn is_zero(&self) -> bool {
        self.handle == 0
    }
}

/// Every method's number, by its name in the schema.
pub(crate) mod method {
    #[cfg(feature = "backup")]
    pub(crate) const BACKUP_WRITE: u16 = 0x0801;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_OPEN: u16 = 0x0401;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_PUT: u16 = 0x0402;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_UPLOAD: u16 = 0x0403;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_GET: u16 = 0x0404;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_HEAD: u16 = 0x0405;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_DELETE: u16 = 0x0406;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_COPY: u16 = 0x0407;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_RENAME: u16 = 0x0408;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_EXPIRE: u16 = 0x0409;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_LIST: u16 = 0x040a;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_USAGE: u16 = 0x040b;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_CLEAR: u16 = 0x040c;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_READ: u16 = 0x040d;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_DIRECTORY: u16 = 0x040e;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_SCAN: u16 = 0x040f;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_CHANGES: u16 = 0x0410;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_FORGET: u16 = 0x0411;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_GET_OR_CREATE: u16 = 0x0412;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_SET_MAX_SIZE: u16 = 0x0413;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_TRIM: u16 = 0x0414;
    /// reserve, commit and cancel join a transaction of the database that keeps the files
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_RESERVE: u16 = 0x0415;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_SLOT: u16 = 0x0416;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_COMMIT: u16 = 0x0417;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_CANCEL: u16 = 0x0418;
    /// of a set in a bucket: a file's address; one a browser puts a slot's bytes to; whether they are there, landing them
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_LINK: u16 = 0x0419;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_SLOT_LINK: u16 = 0x041a;
    #[cfg(feature = "blobs")]
    pub(crate) const BLOBS_CHECK: u16 = 0x041b;
    /// Answers once the store has the message, not once anyone handled it; in a
    /// database's transaction, it is handed over once the transaction commits.
    #[cfg(feature = "channels")]
    pub(crate) const CHANNELS_PUBLISH: u16 = 0x0a01;
    /// Answers once the subscription is registered, then sends batches within the
    /// client's credit until it cancels: a client that grants none falls behind.
    #[cfg(feature = "channels")]
    pub(crate) const CHANNELS_SUBSCRIBE: u16 = 0x0a02;
    /// Counts the subscriptions of every connection and of the program that holds
    /// the store: the branch's own and the recursive ones of it and above it.
    #[cfg(feature = "channels")]
    pub(crate) const CHANNELS_SUBSCRIBERS: u16 = 0x0a03;
    #[cfg(feature = "config")]
    pub(crate) const CONFIG_OPEN: u16 = 0x0701;
    /// The config's value now, then each time it changes, until the client
    /// cancels: one stream a config a process, whose value every handle and
    /// watcher of it there takes.
    #[cfg(feature = "config")]
    pub(crate) const CONFIG_FOLLOW: u16 = 0x0702;
    #[cfg(feature = "config")]
    pub(crate) const CONFIG_UPDATE: u16 = 0x0703;
    #[cfg(feature = "config")]
    pub(crate) const CONFIG_RESET: u16 = 0x0704;
    /// A config read once from its layers and kept nowhere: its handle is 0 and its
    /// version 0, and a live setting is refused. The one call of a connection to no
    /// store, which a pipe opened on no directory is.
    #[cfg(feature = "config")]
    pub(crate) const CONFIG_LOAD: u16 = 0x0705;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_QUEUE_OPEN: u16 = 0x0201;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_SCHEDULE_OPEN: u16 = 0x0202;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_ADD: u16 = 0x0203;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_SET: u16 = 0x0204;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_UPDATE: u16 = 0x0205;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_CANCEL: u16 = 0x0206;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_GET: u16 = 0x0207;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_LIST: u16 = 0x0208;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_WORK: u16 = 0x0209;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_STEP: u16 = 0x020a;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_KEEP: u16 = 0x020b;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_WATCH: u16 = 0x020c;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_TX: u16 = 0x020d;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_COUNTS: u16 = 0x020e;
    /// Adds the job under the call's id, or brings the one there to the call:
    /// what differs written, its time, attempts and steps kept.
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_UPSERT: u16 = 0x020f;
    /// A schedule's one run as soon as a worker is free, its later times as they
    /// were: a schedule's handle alone.
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_RUN_NOW: u16 = 0x0210;
    /// Gathers what arrives under one id into one job: see jobs.Gather.
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_GATHER: u16 = 0x0211;
    /// An alert's handle takes jobs.work, jobs.cancel and jobs.runNow as a
    /// schedule's does.
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_ALERT_OPEN: u16 = 0x0212;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_ALERT_GET: u16 = 0x0213;
    /// A run that waits for an answer, and the answer given to its job: changed is
    /// whether this answer is the one the job gets. A job that is gone is not_found.
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_AWAIT: u16 = 0x0220;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_ANSWER: u16 = 0x0221;
    /// Settles a job in the state unknown: changed is whether it was.
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_SETTLE: u16 = 0x0222;
    #[cfg(feature = "jobs")]
    pub(crate) const JOBS_RUNS: u16 = 0x0223;
    #[cfg(feature = "kv")]
    pub(crate) const KV_BUCKET_OPEN: u16 = 0x0101;
    #[cfg(feature = "kv")]
    pub(crate) const KV_GET: u16 = 0x0102;
    #[cfg(feature = "kv")]
    pub(crate) const KV_HAS: u16 = 0x0103;
    #[cfg(feature = "kv")]
    pub(crate) const KV_SET: u16 = 0x0104;
    #[cfg(feature = "kv")]
    pub(crate) const KV_CREATE: u16 = 0x0105;
    #[cfg(feature = "kv")]
    pub(crate) const KV_TAKE: u16 = 0x0106;
    #[cfg(feature = "kv")]
    pub(crate) const KV_DELETE: u16 = 0x0107;
    #[cfg(feature = "kv")]
    pub(crate) const KV_EXPIRE: u16 = 0x0108;
    #[cfg(feature = "kv")]
    pub(crate) const KV_CLEAR: u16 = 0x0109;
    #[cfg(feature = "kv")]
    pub(crate) const KV_LIST: u16 = 0x010a;
    #[cfg(feature = "kv")]
    pub(crate) const KV_RESEAL: u16 = 0x010b;
    #[cfg(feature = "kv")]
    pub(crate) const KV_COUNT: u16 = 0x010c;
    #[cfg(feature = "kv")]
    pub(crate) const KV_COUNTERS_OPEN: u16 = 0x0110;
    #[cfg(feature = "kv")]
    pub(crate) const KV_COUNTERS_ADD: u16 = 0x0111;
    #[cfg(feature = "kv")]
    pub(crate) const KV_COUNTERS_GET: u16 = 0x0112;
    #[cfg(feature = "kv")]
    pub(crate) const KV_COUNTERS_DELETE: u16 = 0x0113;
    #[cfg(feature = "kv")]
    pub(crate) const KV_COUNTERS_CLEAR: u16 = 0x0114;
    #[cfg(feature = "kv")]
    pub(crate) const KV_RATE_LIMIT_OPEN: u16 = 0x0120;
    #[cfg(feature = "kv")]
    pub(crate) const KV_QUOTA_OPEN: u16 = 0x0121;
    /// An allow with a wait is answered once its turn came, or at once when it
    /// cannot come in time or 512 of the connection's wait already, so that they
    /// never take every stream it may have; a CANCEL leaves the line.
    #[cfg(feature = "kv")]
    pub(crate) const KV_ALLOW: u16 = 0x0122;
    #[cfg(feature = "kv")]
    pub(crate) const KV_PEEK: u16 = 0x0123;
    #[cfg(feature = "kv")]
    pub(crate) const KV_RESET: u16 = 0x0124;
    #[cfg(feature = "kv")]
    pub(crate) const KV_REFUND: u16 = 0x0125;
    /// Lets no request of a rate limit's key through until expiresAt, or for ttl
    /// from now; on disk as it answers. A shorter pause changes nothing.
    #[cfg(feature = "kv")]
    pub(crate) const KV_PAUSE: u16 = 0x0126;
    /// Counts n uses in every window of a quota's key, past their limits too, and
    /// answers how the key stands after it.
    #[cfg(feature = "kv")]
    pub(crate) const KV_CHARGE: u16 = 0x0127;
    #[cfg(feature = "kv")]
    pub(crate) const KV_ONCE_OPEN: u16 = 0x0130;
    #[cfg(feature = "kv")]
    pub(crate) const KV_ONCE_RUN: u16 = 0x0131;
    #[cfg(feature = "kv")]
    pub(crate) const KV_ONCE_GET: u16 = 0x0132;
    #[cfg(feature = "kv")]
    pub(crate) const KV_ONCE_DELETE: u16 = 0x0133;
    /// Inside a transaction of the database that keeps the answers, as get and
    /// delete are too: the answer kept, or not found, and the run is the client's
    /// until the transaction ends.
    #[cfg(feature = "kv")]
    pub(crate) const KV_ONCE_CLAIM: u16 = 0x0135;
    #[cfg(feature = "kv")]
    pub(crate) const KV_ONCE_KEEP: u16 = 0x0136;
    #[cfg(feature = "kv")]
    pub(crate) const KV_TX: u16 = 0x0140;
    /// Answers once the key is held, or held past the wait, `in_use`; a CANCEL
    /// takes the ask out of its line.
    #[cfg(feature = "locks")]
    pub(crate) const LOCKS_HOLD: u16 = 0x0901;
    /// A lease that ran out or was revoked is `lost`.
    #[cfg(feature = "locks")]
    pub(crate) const LOCKS_RENEW: u16 = 0x0902;
    #[cfg(feature = "locks")]
    pub(crate) const LOCKS_RELEASE: u16 = 0x0903;
    /// Up, with nobody waiting or holding, for a key nothing was ever asked of.
    #[cfg(feature = "locks")]
    pub(crate) const LOCKS_STATE: u16 = 0x0904;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_READ: u16 = 0x0601;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_LATEST: u16 = 0x0602;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_AGGREGATE: u16 = 0x0603;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_EXPLAIN: u16 = 0x0604;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_NAMES: u16 = 0x0605;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_LABEL_NAMES: u16 = 0x0606;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_LABEL_VALUES: u16 = 0x0607;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_DESCRIPTION: u16 = 0x0608;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_DAMAGED: u16 = 0x0609;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_INGEST: u16 = 0x060a;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_DESCRIBE: u16 = 0x060b;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_DELETE: u16 = 0x060c;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_FLUSH: u16 = 0x060d;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_INSTRUMENTS: u16 = 0x060e;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_INGEST_PROMETHEUS: u16 = 0x060f;
    /// Answers its RESPONSE at once; the store's memory for the whole text is
    /// taken before a piece is kept, and the last piece is answered once the text
    /// is written, every series or none. A cancel or a lost connection leaves
    /// nothing written and lets go of what came.
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_UPLOAD_PROMETHEUS: u16 = 0x0610;
    /// A gauge's range replaced in one write: a read sees it as it was or as it
    /// is, never half; the same samples sent again write nothing.
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_REPLACE: u16 = 0x0611;
    /// An ingest's message in pieces, as uploadPrometheus takes a text: written
    /// once the last piece came, every series or none.
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_UPLOAD: u16 = 0x0612;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_COMPARE: u16 = 0x0613;
    #[cfg(feature = "metrics")]
    pub(crate) const METRICS_COMPARE_GROUPS: u16 = 0x0614;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_OPEN: u16 = 0x0501;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_APPEND: u16 = 0x0502;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_LIST: u16 = 0x0503;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_COUNT: u16 = 0x0504;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_TOP: u16 = 0x0505;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_AGGREGATE: u16 = 0x0506;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_STREAMS: u16 = 0x0507;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_FIELD_NAMES: u16 = 0x0508;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_POLL: u16 = 0x0509;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_TAIL: u16 = 0x050a;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_LINES: u16 = 0x050b;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_DAMAGED: u16 = 0x050c;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_DROP: u16 = 0x050d;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_FIELDS: u16 = 0x050e;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_LARGEST: u16 = 0x050f;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_DELETE: u16 = 0x0510;
    #[cfg(feature = "records")]
    pub(crate) const RECORDS_SESSIONS: u16 = 0x0511;
    #[cfg(feature = "search")]
    pub(crate) const SEARCH_OPEN: u16 = 0x0b01;
    #[cfg(feature = "search")]
    pub(crate) const SEARCH_SET: u16 = 0x0b02;
    #[cfg(feature = "search")]
    pub(crate) const SEARCH_SET_MANY: u16 = 0x0b03;
    /// Answers whether the index held the document.
    #[cfg(feature = "search")]
    pub(crate) const SEARCH_DELETE: u16 = 0x0b04;
    #[cfg(feature = "search")]
    pub(crate) const SEARCH_GET: u16 = 0x0b05;
    #[cfg(feature = "search")]
    pub(crate) const SEARCH_SEARCH: u16 = 0x0b06;
    #[cfg(feature = "search")]
    pub(crate) const SEARCH_STATUS: u16 = 0x0b07;
    /// Drops an index and every document it holds, in the background.
    #[cfg(feature = "search")]
    pub(crate) const SEARCH_DROP_INDEX: u16 = 0x0b08;
    #[cfg(feature = "search")]
    pub(crate) const SEARCH_LIST: u16 = 0x0b09;
    /// Fails only where every index failed, with the first failure.
    #[cfg(feature = "search")]
    pub(crate) const SEARCH_SEARCH_MANY: u16 = 0x0b0a;
    /// Stops the server as its closing does: the streams running finish, every
    /// connection is told GOAWAY, and a sidecar gives back SERVE and its directory.
    pub(crate) const SERVER_STOP: u16 = 0x0001;
    pub(crate) const SERVER_CLOCK: u16 = 0x0002;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_OPEN: u16 = 0x0301;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_QUERY: u16 = 0x0302;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_EXEC: u16 = 0x0303;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_BATCH: u16 = 0x0304;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_TX: u16 = 0x0305;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_COLUMNS: u16 = 0x0306;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_DESCRIBE: u16 = 0x0307;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_MIRROR: u16 = 0x0308;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_BEGIN: u16 = 0x0309;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_ADD: u16 = 0x030a;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_COMMIT: u16 = 0x030b;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_DROP: u16 = 0x030c;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_READER: u16 = 0x030d;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_LIVE_READ: u16 = 0x0320;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_LIVE_CURRENT: u16 = 0x0321;
    /// One change after another, as commits make them, until the client cancels or
    /// the store closes. The next is computed only once the client gave back the
    /// credit the last one took: a client gives a change's last part back when its
    /// program asks for the next, so that a slow one is sent fewer and larger.
    #[cfg(feature = "sql")]
    pub(crate) const SQL_LIVE_CHANGES: u16 = 0x0322;
    /// Inside a transaction alone, as a call of sql.TxCall: a conflict when the
    /// answer is another, and the transaction stays as it was.
    #[cfg(feature = "sql")]
    pub(crate) const SQL_LIVE_EXPECT: u16 = 0x0323;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_LOG_OPEN: u16 = 0x0330;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_LOG_APPEND: u16 = 0x0331;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_LOG_LIST: u16 = 0x0332;
    /// The entries after a number and then each as its commit makes it, until the
    /// client cancels or the store closes. The next page is read only once the
    /// client gave back the credit the last one took.
    #[cfg(feature = "sql")]
    pub(crate) const SQL_LOG_TAIL: u16 = 0x0333;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_LOG_COMPACT: u16 = 0x0334;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_LOG_DROP: u16 = 0x0335;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_TABLE_FOLLOW: u16 = 0x0336;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_TABLE_CHANGES: u16 = 0x0337;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_TABLE_TAIL: u16 = 0x0338;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_TABLE_UNFOLLOW: u16 = 0x0339;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_LOG_DELETE: u16 = 0x033a;
    /// Inside a transaction alone, as a call of sql.TxCall.
    #[cfg(feature = "sql")]
    pub(crate) const SQL_UNDOABLE: u16 = 0x0340;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_UNDO: u16 = 0x0341;
    /// Inside a transaction opened with preview alone, as a call of sql.TxCall:
    /// every row changed so far, in as many answers as they take.
    #[cfg(feature = "sql")]
    pub(crate) const SQL_PREVIEW: u16 = 0x0342;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_TRACK: u16 = 0x0343;
    /// What a replace would change, nothing written: its difference in parts, each
    /// within the client's credit. Inside a transaction, a call of sql.TxCall too.
    #[cfg(feature = "sql")]
    pub(crate) const SQL_MIRROR_DIFF: u16 = 0x0350;
    /// Inside a transaction alone, as a call of sql.TxCall.
    #[cfg(feature = "sql")]
    pub(crate) const SQL_MIRROR_PART: u16 = 0x0351;
    #[cfg(feature = "sql")]
    pub(crate) const SQL_FORK: u16 = 0x0360;
    /// Removes a fork at once: every handle of it is closed from then on.
    #[cfg(feature = "sql")]
    pub(crate) const SQL_FORK_DROP: u16 = 0x0361;

    /// Who may call a method: the word its schema line starts with.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Access {
        Read,
        Write,
        Admin,
    }

    /// Who may call a method; none for a number the schema does not have.
    pub(crate) fn access(method: u16) -> Option<Access> {
        match method {
            #[cfg(feature = "backup")]
            BACKUP_WRITE => Some(Access::Admin),
            #[cfg(feature = "blobs")]
            BLOBS_OPEN => Some(Access::Read),
            #[cfg(feature = "blobs")]
            BLOBS_PUT => Some(Access::Write),
            #[cfg(feature = "blobs")]
            BLOBS_UPLOAD => Some(Access::Write),
            #[cfg(feature = "blobs")]
            BLOBS_GET => Some(Access::Read),
            #[cfg(feature = "blobs")]
            BLOBS_HEAD => Some(Access::Read),
            #[cfg(feature = "blobs")]
            BLOBS_DELETE => Some(Access::Write),
            #[cfg(feature = "blobs")]
            BLOBS_COPY => Some(Access::Write),
            #[cfg(feature = "blobs")]
            BLOBS_RENAME => Some(Access::Write),
            #[cfg(feature = "blobs")]
            BLOBS_EXPIRE => Some(Access::Write),
            #[cfg(feature = "blobs")]
            BLOBS_LIST => Some(Access::Read),
            #[cfg(feature = "blobs")]
            BLOBS_USAGE => Some(Access::Read),
            #[cfg(feature = "blobs")]
            BLOBS_CLEAR => Some(Access::Write),
            #[cfg(feature = "blobs")]
            BLOBS_READ => Some(Access::Read),
            #[cfg(feature = "blobs")]
            BLOBS_DIRECTORY => Some(Access::Read),
            #[cfg(feature = "blobs")]
            BLOBS_SCAN => Some(Access::Write),
            #[cfg(feature = "blobs")]
            BLOBS_CHANGES => Some(Access::Read),
            #[cfg(feature = "blobs")]
            BLOBS_FORGET => Some(Access::Write),
            #[cfg(feature = "blobs")]
            BLOBS_GET_OR_CREATE => Some(Access::Write),
            #[cfg(feature = "blobs")]
            BLOBS_SET_MAX_SIZE => Some(Access::Write),
            #[cfg(feature = "blobs")]
            BLOBS_TRIM => Some(Access::Write),
            #[cfg(feature = "blobs")]
            BLOBS_RESERVE => Some(Access::Write),
            #[cfg(feature = "blobs")]
            BLOBS_SLOT => Some(Access::Read),
            #[cfg(feature = "blobs")]
            BLOBS_COMMIT => Some(Access::Write),
            #[cfg(feature = "blobs")]
            BLOBS_CANCEL => Some(Access::Write),
            #[cfg(feature = "blobs")]
            BLOBS_LINK => Some(Access::Read),
            #[cfg(feature = "blobs")]
            BLOBS_SLOT_LINK => Some(Access::Write),
            #[cfg(feature = "blobs")]
            BLOBS_CHECK => Some(Access::Write),
            #[cfg(feature = "channels")]
            CHANNELS_PUBLISH => Some(Access::Write),
            #[cfg(feature = "channels")]
            CHANNELS_SUBSCRIBE => Some(Access::Read),
            #[cfg(feature = "channels")]
            CHANNELS_SUBSCRIBERS => Some(Access::Read),
            #[cfg(feature = "config")]
            CONFIG_OPEN => Some(Access::Read),
            #[cfg(feature = "config")]
            CONFIG_FOLLOW => Some(Access::Read),
            #[cfg(feature = "config")]
            CONFIG_UPDATE => Some(Access::Write),
            #[cfg(feature = "config")]
            CONFIG_RESET => Some(Access::Write),
            #[cfg(feature = "config")]
            CONFIG_LOAD => Some(Access::Read),
            #[cfg(feature = "jobs")]
            JOBS_QUEUE_OPEN => Some(Access::Read),
            #[cfg(feature = "jobs")]
            JOBS_SCHEDULE_OPEN => Some(Access::Write),
            #[cfg(feature = "jobs")]
            JOBS_ADD => Some(Access::Write),
            #[cfg(feature = "jobs")]
            JOBS_SET => Some(Access::Write),
            #[cfg(feature = "jobs")]
            JOBS_UPDATE => Some(Access::Write),
            #[cfg(feature = "jobs")]
            JOBS_CANCEL => Some(Access::Write),
            #[cfg(feature = "jobs")]
            JOBS_GET => Some(Access::Read),
            #[cfg(feature = "jobs")]
            JOBS_LIST => Some(Access::Read),
            #[cfg(feature = "jobs")]
            JOBS_WORK => Some(Access::Write),
            #[cfg(feature = "jobs")]
            JOBS_STEP => Some(Access::Write),
            #[cfg(feature = "jobs")]
            JOBS_KEEP => Some(Access::Write),
            #[cfg(feature = "jobs")]
            JOBS_WATCH => Some(Access::Read),
            #[cfg(feature = "jobs")]
            JOBS_TX => Some(Access::Write),
            #[cfg(feature = "jobs")]
            JOBS_COUNTS => Some(Access::Read),
            #[cfg(feature = "jobs")]
            JOBS_UPSERT => Some(Access::Write),
            #[cfg(feature = "jobs")]
            JOBS_RUN_NOW => Some(Access::Write),
            #[cfg(feature = "jobs")]
            JOBS_GATHER => Some(Access::Write),
            #[cfg(feature = "jobs")]
            JOBS_ALERT_OPEN => Some(Access::Write),
            #[cfg(feature = "jobs")]
            JOBS_ALERT_GET => Some(Access::Read),
            #[cfg(feature = "jobs")]
            JOBS_AWAIT => Some(Access::Read),
            #[cfg(feature = "jobs")]
            JOBS_ANSWER => Some(Access::Write),
            #[cfg(feature = "jobs")]
            JOBS_SETTLE => Some(Access::Write),
            #[cfg(feature = "jobs")]
            JOBS_RUNS => Some(Access::Read),
            #[cfg(feature = "kv")]
            KV_BUCKET_OPEN => Some(Access::Read),
            #[cfg(feature = "kv")]
            KV_GET => Some(Access::Read),
            #[cfg(feature = "kv")]
            KV_HAS => Some(Access::Read),
            #[cfg(feature = "kv")]
            KV_SET => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_CREATE => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_TAKE => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_DELETE => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_EXPIRE => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_CLEAR => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_LIST => Some(Access::Read),
            #[cfg(feature = "kv")]
            KV_RESEAL => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_COUNT => Some(Access::Read),
            #[cfg(feature = "kv")]
            KV_COUNTERS_OPEN => Some(Access::Read),
            #[cfg(feature = "kv")]
            KV_COUNTERS_ADD => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_COUNTERS_GET => Some(Access::Read),
            #[cfg(feature = "kv")]
            KV_COUNTERS_DELETE => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_COUNTERS_CLEAR => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_RATE_LIMIT_OPEN => Some(Access::Read),
            #[cfg(feature = "kv")]
            KV_QUOTA_OPEN => Some(Access::Read),
            #[cfg(feature = "kv")]
            KV_ALLOW => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_PEEK => Some(Access::Read),
            #[cfg(feature = "kv")]
            KV_RESET => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_REFUND => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_PAUSE => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_CHARGE => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_ONCE_OPEN => Some(Access::Read),
            #[cfg(feature = "kv")]
            KV_ONCE_RUN => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_ONCE_GET => Some(Access::Read),
            #[cfg(feature = "kv")]
            KV_ONCE_DELETE => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_ONCE_CLAIM => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_ONCE_KEEP => Some(Access::Write),
            #[cfg(feature = "kv")]
            KV_TX => Some(Access::Write),
            #[cfg(feature = "locks")]
            LOCKS_HOLD => Some(Access::Write),
            #[cfg(feature = "locks")]
            LOCKS_RENEW => Some(Access::Write),
            #[cfg(feature = "locks")]
            LOCKS_RELEASE => Some(Access::Write),
            #[cfg(feature = "locks")]
            LOCKS_STATE => Some(Access::Read),
            #[cfg(feature = "metrics")]
            METRICS_READ => Some(Access::Read),
            #[cfg(feature = "metrics")]
            METRICS_LATEST => Some(Access::Read),
            #[cfg(feature = "metrics")]
            METRICS_AGGREGATE => Some(Access::Read),
            #[cfg(feature = "metrics")]
            METRICS_EXPLAIN => Some(Access::Read),
            #[cfg(feature = "metrics")]
            METRICS_NAMES => Some(Access::Read),
            #[cfg(feature = "metrics")]
            METRICS_LABEL_NAMES => Some(Access::Read),
            #[cfg(feature = "metrics")]
            METRICS_LABEL_VALUES => Some(Access::Read),
            #[cfg(feature = "metrics")]
            METRICS_DESCRIPTION => Some(Access::Read),
            #[cfg(feature = "metrics")]
            METRICS_DAMAGED => Some(Access::Read),
            #[cfg(feature = "metrics")]
            METRICS_INGEST => Some(Access::Write),
            #[cfg(feature = "metrics")]
            METRICS_DESCRIBE => Some(Access::Write),
            #[cfg(feature = "metrics")]
            METRICS_DELETE => Some(Access::Write),
            #[cfg(feature = "metrics")]
            METRICS_FLUSH => Some(Access::Write),
            #[cfg(feature = "metrics")]
            METRICS_INSTRUMENTS => Some(Access::Write),
            #[cfg(feature = "metrics")]
            METRICS_INGEST_PROMETHEUS => Some(Access::Write),
            #[cfg(feature = "metrics")]
            METRICS_UPLOAD_PROMETHEUS => Some(Access::Write),
            #[cfg(feature = "metrics")]
            METRICS_REPLACE => Some(Access::Write),
            #[cfg(feature = "metrics")]
            METRICS_UPLOAD => Some(Access::Write),
            #[cfg(feature = "metrics")]
            METRICS_COMPARE => Some(Access::Read),
            #[cfg(feature = "metrics")]
            METRICS_COMPARE_GROUPS => Some(Access::Read),
            #[cfg(feature = "records")]
            RECORDS_OPEN => Some(Access::Read),
            #[cfg(feature = "records")]
            RECORDS_APPEND => Some(Access::Write),
            #[cfg(feature = "records")]
            RECORDS_LIST => Some(Access::Read),
            #[cfg(feature = "records")]
            RECORDS_COUNT => Some(Access::Read),
            #[cfg(feature = "records")]
            RECORDS_TOP => Some(Access::Read),
            #[cfg(feature = "records")]
            RECORDS_AGGREGATE => Some(Access::Read),
            #[cfg(feature = "records")]
            RECORDS_STREAMS => Some(Access::Read),
            #[cfg(feature = "records")]
            RECORDS_FIELD_NAMES => Some(Access::Read),
            #[cfg(feature = "records")]
            RECORDS_POLL => Some(Access::Read),
            #[cfg(feature = "records")]
            RECORDS_TAIL => Some(Access::Read),
            #[cfg(feature = "records")]
            RECORDS_LINES => Some(Access::Write),
            #[cfg(feature = "records")]
            RECORDS_DAMAGED => Some(Access::Read),
            #[cfg(feature = "records")]
            RECORDS_DROP => Some(Access::Write),
            #[cfg(feature = "records")]
            RECORDS_FIELDS => Some(Access::Read),
            #[cfg(feature = "records")]
            RECORDS_LARGEST => Some(Access::Read),
            #[cfg(feature = "records")]
            RECORDS_DELETE => Some(Access::Write),
            #[cfg(feature = "records")]
            RECORDS_SESSIONS => Some(Access::Read),
            #[cfg(feature = "search")]
            SEARCH_OPEN => Some(Access::Read),
            #[cfg(feature = "search")]
            SEARCH_SET => Some(Access::Write),
            #[cfg(feature = "search")]
            SEARCH_SET_MANY => Some(Access::Write),
            #[cfg(feature = "search")]
            SEARCH_DELETE => Some(Access::Write),
            #[cfg(feature = "search")]
            SEARCH_GET => Some(Access::Read),
            #[cfg(feature = "search")]
            SEARCH_SEARCH => Some(Access::Read),
            #[cfg(feature = "search")]
            SEARCH_STATUS => Some(Access::Read),
            #[cfg(feature = "search")]
            SEARCH_DROP_INDEX => Some(Access::Write),
            #[cfg(feature = "search")]
            SEARCH_LIST => Some(Access::Read),
            #[cfg(feature = "search")]
            SEARCH_SEARCH_MANY => Some(Access::Read),
            SERVER_STOP => Some(Access::Admin),
            SERVER_CLOCK => Some(Access::Admin),
            #[cfg(feature = "sql")]
            SQL_OPEN => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_QUERY => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_EXEC => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_BATCH => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_TX => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_COLUMNS => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_DESCRIBE => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_MIRROR => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_BEGIN => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_ADD => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_COMMIT => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_DROP => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_READER => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_LIVE_READ => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_LIVE_CURRENT => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_LIVE_CHANGES => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_LIVE_EXPECT => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_LOG_OPEN => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_LOG_APPEND => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_LOG_LIST => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_LOG_TAIL => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_LOG_COMPACT => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_LOG_DROP => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_TABLE_FOLLOW => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_TABLE_CHANGES => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_TABLE_TAIL => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_TABLE_UNFOLLOW => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_LOG_DELETE => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_UNDOABLE => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_UNDO => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_PREVIEW => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_TRACK => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_MIRROR_DIFF => Some(Access::Read),
            #[cfg(feature = "sql")]
            SQL_MIRROR_PART => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_FORK => Some(Access::Write),
            #[cfg(feature = "sql")]
            SQL_FORK_DROP => Some(Access::Write),
            _ => None,
        }
    }
}

/// Every method: its name, its number and the shape of its answer, `call` for
/// one message, for the tests that the server answers each, and as its line
/// says, and for a store's own metrics, which count requests by their name.
pub(crate) const METHODS: &[(&str, u16, &str)] = &[
    #[cfg(feature = "backup")]
    ("backup.write", 0x0801, "download"),
    #[cfg(feature = "blobs")]
    ("blobs.open", 0x0401, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.put", 0x0402, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.upload", 0x0403, "exchange"),
    #[cfg(feature = "blobs")]
    ("blobs.get", 0x0404, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.head", 0x0405, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.delete", 0x0406, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.copy", 0x0407, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.rename", 0x0408, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.expire", 0x0409, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.list", 0x040a, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.usage", 0x040b, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.clear", 0x040c, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.read", 0x040d, "download"),
    #[cfg(feature = "blobs")]
    ("blobs.directory", 0x040e, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.scan", 0x040f, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.changes", 0x0410, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.forget", 0x0411, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.getOrCreate", 0x0412, "handover"),
    #[cfg(feature = "blobs")]
    ("blobs.setMaxSize", 0x0413, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.trim", 0x0414, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.reserve", 0x0415, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.slot", 0x0416, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.commit", 0x0417, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.cancel", 0x0418, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.link", 0x0419, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.slotLink", 0x041a, "call"),
    #[cfg(feature = "blobs")]
    ("blobs.check", 0x041b, "call"),
    #[cfg(feature = "channels")]
    ("channels.publish", 0x0a01, "call"),
    #[cfg(feature = "channels")]
    ("channels.subscribe", 0x0a02, "download"),
    #[cfg(feature = "channels")]
    ("channels.subscribers", 0x0a03, "call"),
    #[cfg(feature = "config")]
    ("config.open", 0x0701, "call"),
    #[cfg(feature = "config")]
    ("config.follow", 0x0702, "download"),
    #[cfg(feature = "config")]
    ("config.update", 0x0703, "call"),
    #[cfg(feature = "config")]
    ("config.reset", 0x0704, "call"),
    #[cfg(feature = "config")]
    ("config.load", 0x0705, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.queue.open", 0x0201, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.schedule.open", 0x0202, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.add", 0x0203, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.set", 0x0204, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.update", 0x0205, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.cancel", 0x0206, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.get", 0x0207, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.list", 0x0208, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.work", 0x0209, "exchange"),
    #[cfg(feature = "jobs")]
    ("jobs.step", 0x020a, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.keep", 0x020b, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.watch", 0x020c, "download"),
    #[cfg(feature = "jobs")]
    ("jobs.tx", 0x020d, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.counts", 0x020e, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.upsert", 0x020f, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.runNow", 0x0210, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.gather", 0x0211, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.alert.open", 0x0212, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.alert.get", 0x0213, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.await", 0x0220, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.answer", 0x0221, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.settle", 0x0222, "call"),
    #[cfg(feature = "jobs")]
    ("jobs.runs", 0x0223, "call"),
    #[cfg(feature = "kv")]
    ("kv.bucket.open", 0x0101, "call"),
    #[cfg(feature = "kv")]
    ("kv.get", 0x0102, "call"),
    #[cfg(feature = "kv")]
    ("kv.has", 0x0103, "call"),
    #[cfg(feature = "kv")]
    ("kv.set", 0x0104, "call"),
    #[cfg(feature = "kv")]
    ("kv.create", 0x0105, "call"),
    #[cfg(feature = "kv")]
    ("kv.take", 0x0106, "call"),
    #[cfg(feature = "kv")]
    ("kv.delete", 0x0107, "call"),
    #[cfg(feature = "kv")]
    ("kv.expire", 0x0108, "call"),
    #[cfg(feature = "kv")]
    ("kv.clear", 0x0109, "call"),
    #[cfg(feature = "kv")]
    ("kv.list", 0x010a, "call"),
    #[cfg(feature = "kv")]
    ("kv.reseal", 0x010b, "call"),
    #[cfg(feature = "kv")]
    ("kv.count", 0x010c, "call"),
    #[cfg(feature = "kv")]
    ("kv.counters.open", 0x0110, "call"),
    #[cfg(feature = "kv")]
    ("kv.counters.add", 0x0111, "call"),
    #[cfg(feature = "kv")]
    ("kv.counters.get", 0x0112, "call"),
    #[cfg(feature = "kv")]
    ("kv.counters.delete", 0x0113, "call"),
    #[cfg(feature = "kv")]
    ("kv.counters.clear", 0x0114, "call"),
    #[cfg(feature = "kv")]
    ("kv.rateLimit.open", 0x0120, "call"),
    #[cfg(feature = "kv")]
    ("kv.quota.open", 0x0121, "call"),
    #[cfg(feature = "kv")]
    ("kv.allow", 0x0122, "call"),
    #[cfg(feature = "kv")]
    ("kv.peek", 0x0123, "call"),
    #[cfg(feature = "kv")]
    ("kv.reset", 0x0124, "call"),
    #[cfg(feature = "kv")]
    ("kv.refund", 0x0125, "call"),
    #[cfg(feature = "kv")]
    ("kv.pause", 0x0126, "call"),
    #[cfg(feature = "kv")]
    ("kv.charge", 0x0127, "call"),
    #[cfg(feature = "kv")]
    ("kv.once.open", 0x0130, "call"),
    #[cfg(feature = "kv")]
    ("kv.once.run", 0x0131, "handover"),
    #[cfg(feature = "kv")]
    ("kv.once.get", 0x0132, "call"),
    #[cfg(feature = "kv")]
    ("kv.once.delete", 0x0133, "call"),
    #[cfg(feature = "kv")]
    ("kv.once.claim", 0x0135, "call"),
    #[cfg(feature = "kv")]
    ("kv.once.keep", 0x0136, "call"),
    #[cfg(feature = "kv")]
    ("kv.tx", 0x0140, "call"),
    #[cfg(feature = "locks")]
    ("locks.hold", 0x0901, "call"),
    #[cfg(feature = "locks")]
    ("locks.renew", 0x0902, "call"),
    #[cfg(feature = "locks")]
    ("locks.release", 0x0903, "call"),
    #[cfg(feature = "locks")]
    ("locks.state", 0x0904, "call"),
    #[cfg(feature = "metrics")]
    ("metrics.read", 0x0601, "download"),
    #[cfg(feature = "metrics")]
    ("metrics.latest", 0x0602, "download"),
    #[cfg(feature = "metrics")]
    ("metrics.aggregate", 0x0603, "download"),
    #[cfg(feature = "metrics")]
    ("metrics.explain", 0x0604, "call"),
    #[cfg(feature = "metrics")]
    ("metrics.names", 0x0605, "call"),
    #[cfg(feature = "metrics")]
    ("metrics.labelNames", 0x0606, "call"),
    #[cfg(feature = "metrics")]
    ("metrics.labelValues", 0x0607, "call"),
    #[cfg(feature = "metrics")]
    ("metrics.description", 0x0608, "call"),
    #[cfg(feature = "metrics")]
    ("metrics.damaged", 0x0609, "call"),
    #[cfg(feature = "metrics")]
    ("metrics.ingest", 0x060a, "call"),
    #[cfg(feature = "metrics")]
    ("metrics.describe", 0x060b, "call"),
    #[cfg(feature = "metrics")]
    ("metrics.delete", 0x060c, "call"),
    #[cfg(feature = "metrics")]
    ("metrics.flush", 0x060d, "call"),
    #[cfg(feature = "metrics")]
    ("metrics.instruments", 0x060e, "exchange"),
    #[cfg(feature = "metrics")]
    ("metrics.ingestPrometheus", 0x060f, "call"),
    #[cfg(feature = "metrics")]
    ("metrics.uploadPrometheus", 0x0610, "exchange"),
    #[cfg(feature = "metrics")]
    ("metrics.replace", 0x0611, "call"),
    #[cfg(feature = "metrics")]
    ("metrics.upload", 0x0612, "exchange"),
    #[cfg(feature = "metrics")]
    ("metrics.compare", 0x0613, "call"),
    #[cfg(feature = "metrics")]
    ("metrics.compareGroups", 0x0614, "download"),
    #[cfg(feature = "records")]
    ("records.open", 0x0501, "call"),
    #[cfg(feature = "records")]
    ("records.append", 0x0502, "call"),
    #[cfg(feature = "records")]
    ("records.list", 0x0503, "call"),
    #[cfg(feature = "records")]
    ("records.count", 0x0504, "call"),
    #[cfg(feature = "records")]
    ("records.top", 0x0505, "call"),
    #[cfg(feature = "records")]
    ("records.aggregate", 0x0506, "call"),
    #[cfg(feature = "records")]
    ("records.streams", 0x0507, "call"),
    #[cfg(feature = "records")]
    ("records.fieldNames", 0x0508, "call"),
    #[cfg(feature = "records")]
    ("records.poll", 0x0509, "call"),
    #[cfg(feature = "records")]
    ("records.tail", 0x050a, "download"),
    #[cfg(feature = "records")]
    ("records.lines", 0x050b, "exchange"),
    #[cfg(feature = "records")]
    ("records.damaged", 0x050c, "call"),
    #[cfg(feature = "records")]
    ("records.drop", 0x050d, "call"),
    #[cfg(feature = "records")]
    ("records.fields", 0x050e, "call"),
    #[cfg(feature = "records")]
    ("records.largest", 0x050f, "call"),
    #[cfg(feature = "records")]
    ("records.delete", 0x0510, "call"),
    #[cfg(feature = "records")]
    ("records.sessions", 0x0511, "call"),
    #[cfg(feature = "search")]
    ("search.open", 0x0b01, "call"),
    #[cfg(feature = "search")]
    ("search.set", 0x0b02, "call"),
    #[cfg(feature = "search")]
    ("search.setMany", 0x0b03, "call"),
    #[cfg(feature = "search")]
    ("search.delete", 0x0b04, "call"),
    #[cfg(feature = "search")]
    ("search.get", 0x0b05, "call"),
    #[cfg(feature = "search")]
    ("search.search", 0x0b06, "call"),
    #[cfg(feature = "search")]
    ("search.status", 0x0b07, "call"),
    #[cfg(feature = "search")]
    ("search.dropIndex", 0x0b08, "call"),
    #[cfg(feature = "search")]
    ("search.list", 0x0b09, "call"),
    #[cfg(feature = "search")]
    ("search.searchMany", 0x0b0a, "call"),
    ("server.stop", 0x0001, "call"),
    ("server.clock", 0x0002, "call"),
    #[cfg(feature = "sql")]
    ("sql.open", 0x0301, "call"),
    #[cfg(feature = "sql")]
    ("sql.query", 0x0302, "download"),
    #[cfg(feature = "sql")]
    ("sql.exec", 0x0303, "call"),
    #[cfg(feature = "sql")]
    ("sql.batch", 0x0304, "call"),
    #[cfg(feature = "sql")]
    ("sql.tx", 0x0305, "exchange"),
    #[cfg(feature = "sql")]
    ("sql.columns", 0x0306, "download"),
    #[cfg(feature = "sql")]
    ("sql.describe", 0x0307, "call"),
    #[cfg(feature = "sql")]
    ("sql.mirror", 0x0308, "call"),
    #[cfg(feature = "sql")]
    ("sql.begin", 0x0309, "call"),
    #[cfg(feature = "sql")]
    ("sql.add", 0x030a, "call"),
    #[cfg(feature = "sql")]
    ("sql.commit", 0x030b, "download"),
    #[cfg(feature = "sql")]
    ("sql.drop", 0x030c, "call"),
    #[cfg(feature = "sql")]
    ("sql.reader", 0x030d, "call"),
    #[cfg(feature = "sql")]
    ("sql.live.read", 0x0320, "download"),
    #[cfg(feature = "sql")]
    ("sql.live.current", 0x0321, "call"),
    #[cfg(feature = "sql")]
    ("sql.live.changes", 0x0322, "download"),
    #[cfg(feature = "sql")]
    ("sql.live.expect", 0x0323, "call"),
    #[cfg(feature = "sql")]
    ("sql.log.open", 0x0330, "call"),
    #[cfg(feature = "sql")]
    ("sql.log.append", 0x0331, "call"),
    #[cfg(feature = "sql")]
    ("sql.log.list", 0x0332, "call"),
    #[cfg(feature = "sql")]
    ("sql.log.tail", 0x0333, "download"),
    #[cfg(feature = "sql")]
    ("sql.log.compact", 0x0334, "call"),
    #[cfg(feature = "sql")]
    ("sql.log.drop", 0x0335, "call"),
    #[cfg(feature = "sql")]
    ("sql.table.follow", 0x0336, "call"),
    #[cfg(feature = "sql")]
    ("sql.table.changes", 0x0337, "call"),
    #[cfg(feature = "sql")]
    ("sql.table.tail", 0x0338, "download"),
    #[cfg(feature = "sql")]
    ("sql.table.unfollow", 0x0339, "call"),
    #[cfg(feature = "sql")]
    ("sql.log.delete", 0x033a, "call"),
    #[cfg(feature = "sql")]
    ("sql.undoable", 0x0340, "call"),
    #[cfg(feature = "sql")]
    ("sql.undo", 0x0341, "call"),
    #[cfg(feature = "sql")]
    ("sql.preview", 0x0342, "call"),
    #[cfg(feature = "sql")]
    ("sql.track", 0x0343, "call"),
    #[cfg(feature = "sql")]
    ("sql.mirror.diff", 0x0350, "download"),
    #[cfg(feature = "sql")]
    ("sql.mirror.part", 0x0351, "call"),
    #[cfg(feature = "sql")]
    ("sql.fork", 0x0360, "call"),
    #[cfg(feature = "sql")]
    ("sql.fork.drop", 0x0361, "call"),
];

/// A body of the message `name` read and written again, and the size the message
/// says it takes, for the test that the vectors' bytes are what this codec writes
/// within that size, and for the wire's fuzz target; `None` for a name it lacks.
#[cfg(any(test, feature = "fuzzing"))]
pub(crate) fn rewrite(name: &str, body: &[u8]) -> Option<Result<(Vec<u8>, usize), Failure>> {
    let rewritten = match name {
        #[cfg(feature = "backup")]
        "backup.Write" => BackupWrite::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "backup")]
        "backup.Piece" => BackupPiece::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "backup")]
        "backup.Written" => BackupWritten::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Open" => BlobsOpen::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Builds" => BlobsBuilds::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.S3" => BlobsS3::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.At" => BlobsAt::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Info" => BlobsInfo::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Write" => BlobsWrite::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Written" => BlobsWritten::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Piece" => BlobsPiece::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Got" => BlobsGot::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Read" => BlobsRead::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Head" => BlobsHead::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Delete" => BlobsDelete::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Move" => BlobsMove::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Expire" => BlobsExpire::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Found" => BlobsFound::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.List" => BlobsList::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Page" => BlobsPage::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Folder" => BlobsFolder::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Usage" => BlobsUsage::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Reserve" => BlobsReserve::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Slot" => BlobsSlot::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.SlotFound" => BlobsSlotFound::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.SlotAt" => BlobsSlotAt::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Link" => BlobsLink::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Linked" => BlobsLinked::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.SetMaxSize" => BlobsSetMaxSize::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Trim" => BlobsTrim::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Trimmed" => BlobsTrimmed::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Directory" => BlobsDirectory::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Scanned" => BlobsScanned::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Since" => BlobsSince::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Change" => BlobsChange::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Changes" => BlobsChanges::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Claim" => BlobsClaim::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "blobs")]
        "blobs.Filled" => BlobsFilled::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "channels")]
        "channels.Publish" => ChannelsPublish::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "channels")]
        "channels.Subscribe" => ChannelsSubscribe::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "channels")]
        "channels.Batch" => ChannelsBatch::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "channels")]
        "channels.Branch" => ChannelsBranch::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "channels")]
        "channels.Count" => ChannelsCount::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "channels")]
        "channels.Message" => ChannelsMessage::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "config")]
        "config.Open" => ConfigOpen::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "config")]
        "config.Value" => ConfigValue::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "config")]
        "config.Line" => ConfigLine::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "config")]
        "config.Given" => ConfigGiven::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "config")]
        "config.Origin" => ConfigOrigin::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "config")]
        "config.Update" => ConfigUpdate::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "config")]
        "config.Reset" => ConfigReset::decode(body).map(|message| (message.encode(), message.size())),
        "Hello" => Hello::decode(body).map(|message| (message.encode(), message.size())),
        "Welcome" => Welcome::decode(body).map(|message| (message.encode(), message.size())),
        "store.Options" => StoreOptions::decode(body).map(|message| (message.encode(), message.size())),
        "GoAway" => GoAway::decode(body).map(|message| (message.encode(), message.size())),
        "Failure" => Failure::decode(body).map(|message| (message.encode(), message.size())),
        "Handle" => Handle::decode(body).map(|message| (message.encode(), message.size())),
        "Empty" => Empty::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Concurrency" => JobsConcurrency::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Calendar" => JobsCalendar::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Backoff" => JobsBackoff::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Rate" => JobsRate::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Quiet" => JobsQuiet::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.QueueOpen" => JobsQueueOpen::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.ScheduleOpen" => JobsScheduleOpen::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.AlertOpen" => JobsAlertOpen::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Alert" => JobsAlert::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Call" => JobsCall::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Id" => JobsId::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Changed" => JobsChanged::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Gather" => JobsGather::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Gathered" => JobsGathered::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Job" => JobsJob::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.List" => JobsList::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Page" => JobsPage::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Counts" => JobsCounts::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Work" => JobsWork::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Held" => JobsHeld::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Answer" => JobsAnswer::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Step" => JobsStep::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Kept" => JobsKept::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Await" => JobsAwait::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Awaited" => JobsAwaited::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.AnswerTo" => JobsAnswerTo::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Settle" => JobsSettle::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Runs" => JobsRuns::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.PastRun" => JobsPastRun::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.RunsPage" => JobsRunsPage::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Op" => JobsOp::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.Tx" => JobsTx::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "jobs")]
        "jobs.TxResults" => JobsTxResults::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.BucketOpen" => KvBucketOpen::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.Call" => KvCall::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.Entry" => KvEntry::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.Written" => KvWritten::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.Found" => KvFound::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.Resealed" => KvResealed::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.Branch" => KvBranch::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.List" => KvList::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.Page" => KvPage::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.CountersOpen" => KvCountersOpen::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.Count" => KvCount::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.RateLimitOpen" => KvRateLimitOpen::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.Window" => KvWindow::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.QuotaOpen" => KvQuotaOpen::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.WindowUse" => KvWindowUse::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.Allowance" => KvAllowance::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.OnceOpen" => KvOnceOpen::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.Answer" => KvAnswer::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.Kept" => KvKept::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.Check" => KvCheck::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.Op" => KvOp::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.Tx" => KvTx::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.Outcome" => KvOutcome::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "kv")]
        "kv.TxResults" => KvTxResults::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "locks")]
        "locks.Hold" => LocksHold::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "locks")]
        "locks.Held" => LocksHeld::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "locks")]
        "locks.Renew" => LocksRenew::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "locks")]
        "locks.Lease" => LocksLease::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "locks")]
        "locks.StateAsked" => LocksStateAsked::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "locks")]
        "locks.State" => LocksState::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Condition" => MetricsCondition::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Query" => MetricsQuery::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Series" => MetricsSeries::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Read" => MetricsRead::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Newest" => MetricsNewest::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Latest" => MetricsLatest::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.AggregateAsked" => MetricsAggregateAsked::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Bucket" => MetricsBucket::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Group" => MetricsGroup::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Aggregates" => MetricsAggregates::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.CompareAsked" => MetricsCompareAsked::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Compared" => MetricsCompared::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.ComparedGroup" => MetricsComparedGroup::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.ComparedGroups" => MetricsComparedGroups::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Plan" => MetricsPlan::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Exceeds" => MetricsExceeds::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.NewSeries" => MetricsNewSeries::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Ingest" => MetricsIngest::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Replace" => MetricsReplace::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Exposition" => MetricsExposition::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Upload" => MetricsUpload::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.IngestUpload" => MetricsIngestUpload::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Piece" => MetricsPiece::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.PageAsked" => MetricsPageAsked::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Name" => MetricsName::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.NamePage" => MetricsNamePage::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.TextPage" => MetricsTextPage::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Description" => MetricsDescription::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.NameAsked" => MetricsNameAsked::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.SeriesNamed" => MetricsSeriesNamed::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Deleted" => MetricsDeleted::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Damage" => MetricsDamage::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Damages" => MetricsDamages::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Session" => MetricsSession::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Instrument" => MetricsInstrument::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Set" => MetricsSet::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Change" => MetricsChange::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Batch" => MetricsBatch::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Refused" => MetricsRefused::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "metrics")]
        "metrics.Ack" => MetricsAck::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Open" => RecordsOpen::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.NewEvent" => RecordsNewEvent::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Append" => RecordsAppend::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Appended" => RecordsAppended::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Event" => RecordsEvent::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Condition" => RecordsCondition::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Statement" => RecordsStatement::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Query" => RecordsQuery::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Page" => RecordsPage::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Count" => RecordsCount::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.TopAsked" => RecordsTopAsked::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Top" => RecordsTop::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Tops" => RecordsTops::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.LargestAsked" => RecordsLargestAsked::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Events" => RecordsEvents::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.AggregateAsked" => RecordsAggregateAsked::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Percents" => RecordsPercents::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Percentile" => RecordsPercentile::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Percentiles" => RecordsPercentiles::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Stats" => RecordsStats::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Row" => RecordsRow::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Rows" => RecordsRows::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.SessionsAsked" => RecordsSessionsAsked::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Session" => RecordsSession::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Sessions" => RecordsSessions::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Stream" => RecordsStream::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Streams" => RecordsStreams::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.FieldsAsked" => RecordsFieldsAsked::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.NameCount" => RecordsNameCount::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.FieldInfo" => RecordsFieldInfo::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.StreamFields" => RecordsStreamFields::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.FieldNamesAsked" => RecordsFieldNamesAsked::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Names" => RecordsNames::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.PollAsked" => RecordsPollAsked::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Batch" => RecordsBatch::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.TailBatch" => RecordsTailBatch::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Piece" => RecordsPiece::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Dropped" => RecordsDropped::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Damage" => RecordsDamage::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "records")]
        "records.Damages" => RecordsDamages::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Open" => SearchOpen::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Field" => SearchField::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Set" => SearchSet::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.SetMany" => SearchSetMany::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Document" => SearchDocument::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Key" => SearchKey::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Deleted" => SearchDeleted::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Got" => SearchGot::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Query" => SearchQuery::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Cut" => SearchCut::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Statement" => SearchStatement::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Hit" => SearchHit::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Snippet" => SearchSnippet::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Mark" => SearchMark::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Match" => SearchMatch::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Found" => SearchFound::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Total" => SearchTotal::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Status" => SearchStatus::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Name" => SearchName::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Dropped" => SearchDropped::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Index" => SearchIndex::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Listed" => SearchListed::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.ManyQuery" => SearchManyQuery::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Among" => SearchAmong::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.ManyFound" => SearchManyFound::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Group" => SearchGroup::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "search")]
        "search.Merged" => SearchMerged::decode(body).map(|message| (message.encode(), message.size())),
        "server.Clock" => ServerClock::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Migration" => SqlMigration::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Open" => SqlOpen::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Text" => SqlText::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.History" => SqlHistory::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Statement" => SqlStatement::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Reader" => SqlReader::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Order" => SqlOrder::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Query" => SqlQuery::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Rows" => SqlRows::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Column" => SqlColumn::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Columns" => SqlColumns::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Done" => SqlDone::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Batch" => SqlBatch::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Batched" => SqlBatched::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.TxOpen" => SqlTxOpen::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.TxCall" => SqlTxCall::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.TxAnswer" => SqlTxAnswer::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.DescribedColumn" => SqlDescribedColumn::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Described" => SqlDescribed::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Mirror" => SqlMirror::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Diff" => SqlDiff::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Begin" => SqlBegin::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Add" => SqlAdd::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Run" => SqlRun::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Live" => SqlLive::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Seen" => SqlSeen::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Current" => SqlCurrent::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Changes" => SqlChanges::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Change" => SqlChange::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Expect" => SqlExpect::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.LogOpen" => SqlLogOpen::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.LogAppend" => SqlLogAppend::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.LogAppended" => SqlLogAppended::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.LogRead" => SqlLogRead::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.LogEntry" => SqlLogEntry::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.LogReset" => SqlLogReset::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.LogPage" => SqlLogPage::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.LogCompact" => SqlLogCompact::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.LogDelete" => SqlLogDelete::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.LogDrop" => SqlLogDrop::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Dropped" => SqlDropped::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.TableFollow" => SqlTableFollow::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.TableRead" => SqlTableRead::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.TableChange" => SqlTableChange::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.TableChanges" => SqlTableChanges::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.TableUnfollow" => SqlTableUnfollow::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Undoable" => SqlUndoable::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.UndoId" => SqlUndoId::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Undo" => SqlUndo::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Skipped" => SqlSkipped::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Undone" => SqlUndone::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.RowChange" => SqlRowChange::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.RowChanges" => SqlRowChanges::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Track" => SqlTrack::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Tracked" => SqlTracked::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.MirrorPart" => SqlMirrorPart::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.Fork" => SqlFork::decode(body).map(|message| (message.encode(), message.size())),
        #[cfg(feature = "sql")]
        "sql.DropFork" => SqlDropFork::decode(body).map(|message| (message.encode(), message.size())),
        _ => return None,
    };
    Some(rewritten)
}
