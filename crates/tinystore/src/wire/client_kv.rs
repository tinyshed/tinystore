//! A shell's writes to a bucket, `kv set` and `kv delete`, and the database
//! a bucket or a queue may be kept in.

use std::io::{Read, Write};
use std::time::Duration;

#[cfg(feature = "sql")]
use super::frame::{self, Frame, Kind};
use super::{Client, millis_of};
#[cfg(feature = "sql")]
use super::{ended, error_of, unanswered};
use crate::Result;
#[cfg(feature = "sql")]
use crate::wire::codec::Message;
use crate::wire::codec::Row;
use crate::wire::protocol::{self as wire, method};

/// The first byte of a row of bytes that text wrote, and JSON, as every SDK
/// writes them.
const TEXT: u8 = 1;
const JSON: u8 = 3;

/// A value as `kv set` writes it.
#[derive(Clone, Debug)]
pub enum KvValue {
    Text(String),
    Int(i64),
    /// JSON's text, as given.
    Json(String),
}

impl<S: Read + Write> Client<S> {
    /// The handle of the bucket `name`, in the database `database` when given;
    /// encrypted, when that is how the store keeps it.
    pub fn bucket(&mut self, name: &str, database: Option<u64>) -> Result<u64> {
        let open = |encrypted| wire::KvBucketOpen {
            name: name.to_owned(),
            database,
            encrypted,
            ..wire::KvBucketOpen::default()
        };
        match self.handle(method::KV_BUCKET_OPEN, &open(false)) {
            Err(error) if error.to_string().contains("encrypted") => self.handle(method::KV_BUCKET_OPEN, &open(true)),
            opened => opened,
        }
    }

    /// Sets `key` of the bucket to `value`, expiring `ttl` from now when given.
    pub fn set(&mut self, bucket: u64, key: &str, value: &KvValue, ttl: Option<Duration>) -> Result<()> {
        let row = match value {
            KvValue::Text(text) => Row::Bin([&[TEXT], text.as_bytes()].concat()),
            KvValue::Int(number) => Row::Int(*number),
            KvValue::Json(json) => Row::Bin([&[JSON], json.as_bytes()].concat()),
        };
        let call = wire::KvCall {
            handle: bucket,
            key: key.to_owned(),
            value: Some(row),
            ttl: ttl.map(millis_of),
            ..Default::default()
        };
        self.call(method::KV_SET, &call).map(drop)
    }

    /// Deletes `key` of the bucket: whether it held one.
    pub fn delete(&mut self, bucket: u64, key: &str) -> Result<bool> {
        let call = wire::KvCall { handle: bucket, key: key.to_owned(), ..wire::KvCall::default() };
        Ok(self.answer::<wire::KvFound>(method::KV_DELETE, &call)?.found)
    }

    /// The handle of the application's database `name`, opened with no
    /// migrations: as its program left it, in `sql/`, or in `local/` when
    /// `backup` is false.
    #[cfg(feature = "sql")]
    pub fn database(&mut self, name: &str, backup: bool) -> Result<u64> {
        let open = wire::SqlOpen { name: name.to_owned(), backup: (!backup).then_some(false), ..Default::default() };
        self.handle(method::SQL_OPEN, &open)
    }

    /// Runs a statement that writes on the database: the rows it changed,
    /// and the last row it inserted.
    #[cfg(feature = "sql")]
    pub fn exec(&mut self, database: u64, statement: &str) -> Result<(u64, i64)> {
        let statement = wire::SqlStatement { handle: database, text: statement.to_owned(), ..Default::default() };
        let done = self.answer::<wire::SqlDone>(method::SQL_EXEC, &statement)?;
        Ok((done.changes, done.last_insert_rowid))
    }

    /// Every row a statement that writes would change on the database, which
    /// the server rolls back.
    #[cfg(feature = "sql")]
    pub fn preview(&mut self, database: u64, statement: &str) -> Result<Vec<crate::sql::RowChange>> {
        let open = wire::SqlTxOpen { handle: database, preview: true };
        let stream = self.request(method::SQL_TX, &open, false)?;
        self.in_tx(stream)?;
        let exec = wire::SqlTxCall { want: "exec".to_owned(), text: statement.to_owned(), ..Default::default() };
        self.tx_call(stream, &exec)?;
        let asked = Some(wire::Empty {}.encode());
        let method = Some(u64::from(method::SQL_PREVIEW));
        let told = wire::SqlTxCall { want: "call".to_owned(), method, body: asked, ..Default::default() };
        let mut changes = Vec::new();
        for answer in self.tx_call(stream, &told)? {
            let part: wire::SqlRowChanges = super::decoded(&answer.body.unwrap_or_default())?;
            changes.extend(part.changes.into_iter().map(crate::wire::sql::row_change_of));
        }
        let last = wire::SqlTxCall::default().encode();
        self.send(&Frame::new(Kind::Data, stream, last).ending()).map_err(unanswered)?;
        self.in_tx(stream).map(|_| changes)
    }

    /// Sends a call of a transaction and reads its answers, as many as say
    /// more, their bytes given back as the stream's credit.
    #[cfg(feature = "sql")]
    fn tx_call(&mut self, stream: u32, call: &wire::SqlTxCall) -> Result<Vec<wire::SqlTxAnswer>> {
        self.send(&Frame::new(Kind::Data, stream, call.encode())).map_err(unanswered)?;
        let mut answers = Vec::new();
        loop {
            let frame = self.in_tx(stream)?;
            let read = (frame.len() as u32).to_le_bytes().to_vec();
            self.send(&Frame::new(Kind::Credit, stream, read)).map_err(unanswered)?;
            let answer: wire::SqlTxAnswer = super::decoded(&frame)?;
            if let Some(failure) = answer.failure {
                return Err(error_of(failure, "a transaction's call"));
            }
            let more = answer.more;
            answers.push(answer);
            if !more {
                return Ok(answers);
            }
        }
    }

    /// The next message of a transaction's stream, or why it ended.
    #[cfg(feature = "sql")]
    fn in_tx(&mut self, stream: u32) -> Result<Vec<u8>> {
        loop {
            let frame = self.receive().map_err(unanswered)?;
            match frame.kind {
                _ if frame.stream == stream && frame.flags & frame::END != 0 => return ended(frame),
                Kind::Response | Kind::Data if frame.stream == stream => return Ok(frame.body),
                _ => self.take(frame).map_err(unanswered)?,
            }
        }
    }
}
