//! A slot's bytes that a browser sends to the bucket itself. The link lets
//! whoever has it write one object of the slot's size until the hold ends,
//! after the slot's commit too; so the bytes that landed are never that
//! object but a copy of the version `check` found, which no link reaches.

use std::time::Duration;

use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};

use super::Bucket;
use super::http::ONE_REQUEST;
use crate::blobs::change::{Content, Place};
use crate::blobs::files::Files;
use crate::limits::LINK_BYTES;
use crate::sqlite::sql_error;
use crate::{Error, Result};

const SELECT_STAGED: &str = "select size, until, content, staged from _tinystore_blobs_holds
    where set_id = ?1 and path = ?2 and id = ?3 and until > ?4";
const STAGE: &str = "update _tinystore_blobs_holds set staged = ?4 where set_id = ?1 and path = ?2 and id = ?3";
/// How long a link lasts at most, as S3 signs one.
pub(in crate::blobs) const LONGEST: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// How long an object a link may write stays past the link: a body sent as
/// the link ended arrives after it.
const PAST_THE_LINK: i64 = 60 * 60 * 1000;

/// A slot's hold as its link and its check read it.
struct Staged {
    size: i64,
    until: i64,
    landed: bool,
    key: Option<String>,
}

impl Files {
    fn staged(&self, whole: &str, id: i64) -> Result<Staged> {
        let now = self.blobs.now();
        let found = self.blobs.file.read(|connection| {
            connection
                .prepare_cached(SELECT_STAGED)
                .and_then(|mut statement| {
                    let read = |row: &rusqlite::Row<'_>| {
                        let content: Option<i64> = row.get(2)?;
                        Ok(Staged {
                            size: row.get(0)?,
                            until: row.get(1)?,
                            landed: content.is_some(),
                            key: row.get(3)?,
                        })
                    };
                    statement.query_row(params![self.set, whole, id, now], read).optional()
                })
                .map_err(|error| sql_error("blobs: a slot's bytes", error))
        })?;
        found.ok_or_else(super::super::slot::over)
    }

    /// The address a browser puts the slot's bytes to, its length signed.
    pub(in crate::blobs) fn slot_link(&self, whole: &str, id: i64) -> Result<String> {
        self.refuse_a_slot_on_a_copy()?;
        let bucket = self.bucket()?.ok_or_else(|| Error::invalid("a slot's link: the set's bytes are on this disk"))?;
        let held = self.staged(whole, id)?;
        let size = held.size.unsigned_abs();
        if size > ONE_REQUEST {
            return Err(LINK_BYTES.refuse(size, "a slot's link past 5 GiB, which one request cannot send: upload it"));
        }
        let key = match held.key {
            Some(key) => key,
            None => self.stage(&bucket, whole, id, held.until)?,
        };
        let left = Duration::from_millis(held.until.saturating_sub(self.blobs.now()).max(1000).unsigned_abs());
        let headers = vec![("content-length".to_owned(), size.to_string())];
        Ok(bucket.link("PUT", &key, (Vec::new(), headers), left.min(LONGEST)))
    }

    /// Keeps the key a slot's links write, the object's own row first.
    fn stage(&self, bucket: &Bucket, whole: &str, id: i64, until: i64) -> Result<String> {
        let coming = self.blobs.coming(bucket, until.saturating_add(PAST_THE_LINK))?;
        let (set, path, key) = (self.set, whole.to_owned(), coming.key.clone());
        let staged = self.blobs.file.write(0, move |tx| {
            tx.execute(STAGE, params![set, path, id, key])
                .map(|staged| staged == 1)
                .map_err(|error| sql_error("blobs: a slot's link", error))
        })?;
        if !staged {
            return Err(super::super::slot::over());
        }
        Ok(coming.stays())
    }

    /// Whether the slot's bytes are there: landed already, or sent to its
    /// link, a copy of which lands here.
    pub(in crate::blobs) fn slot_check(&self, whole: &str, id: i64) -> Result<bool> {
        self.refuse_a_slot_on_a_copy()?;
        let held = self.staged(whole, id)?;
        if held.landed {
            return Ok(true);
        }
        let (Some(bucket), Some(staged)) = (self.bucket()?, held.key) else { return Ok(false) };
        let Some((size, tag)) = bucket.head(&staged)? else { return Ok(false) };
        if size != held.size.unsigned_abs() {
            let promised = held.size;
            return Err(Error::invalid(format!("an object of {size} bytes, where the slot holds {promised}")));
        }
        let due = self.blobs.now().saturating_add(crate::clock::millis(LONGEST));
        let coming = self.blobs.coming(&bucket, due)?;
        let copied = bucket.copy(&staged, &tag, &coming.key)?;
        // the store saw none of its bytes: its ETag is of this object, whose key names no other
        let sha256 = Sha256::digest(format!("{}\n{copied}", coming.key)).to_vec();
        let content = Content {
            id: self.blobs.take_id()?,
            size: held.size,
            sha256,
            place: Place::Remote { set: self.set, key: coming.key.clone(), hashed: false },
        };
        let content_id = content.id;
        let landed = self.blobs.file.write(0, self.landing(whole, id, content));
        self.blobs.ids.let_go(content_id);
        let (_, freed) = landed?;
        coming.stays();
        self.blobs.remove_freed(&freed);
        Ok(true)
    }

    /// Lands the bytes a browser sent to a slot's link before the slot's
    /// commit outside a transaction; a slot with no link asks nothing.
    pub(in crate::blobs) fn land_what_came(&self, whole: &str, id: i64) -> Result<()> {
        if self.staged(whole, id).is_ok_and(|held| !held.landed && held.key.is_some()) {
            self.slot_check(whole, id)?;
        }
        Ok(())
    }

    /// The address that reads the file at a whole path until `lasts` from
    /// now, saved as `name` when given; none when no file is there.
    pub(in crate::blobs) fn read_link(
        &self,
        whole: &str,
        lasts: Duration,
        name: Option<&str>,
    ) -> Result<Option<String>> {
        if lasts < Duration::from_secs(1) || lasts > LONGEST {
            return Err(Error::invalid("a link lasts from a second to 7 days"));
        }
        let bucket = self.bucket()?.ok_or_else(|| Error::invalid("a link: the set's bytes are on this disk"))?;
        let Some((info, key)) = self.object_of(whole)? else { return Ok(None) };
        let how = name.map_or_else(|| "inline".to_owned(), attachment);
        let query = vec![
            ("response-content-type".to_owned(), info.content_type),
            ("response-content-disposition".to_owned(), how),
        ];
        Ok(Some(bucket.link("GET", &key, (query, Vec::new()), lasts)))
    }
}

/// What has a browser save a file as `name`: its letters past ASCII by RFC
/// 5987, and a plain name for a client that reads none of it.
fn attachment(name: &str) -> String {
    let plain: String =
        name.chars().map(|c| if c.is_ascii_graphic() && !"\"\\;%".contains(c) || c == ' ' { c } else { '_' }).collect();
    format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{}", super::sign::encoded(name, false))
}
