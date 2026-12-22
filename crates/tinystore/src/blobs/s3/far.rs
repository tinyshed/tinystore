//! An object's bytes as a file's read takes them: one answer read on while
//! the reads follow one another, and another begun where one jumps.

use std::io;
use std::sync::{Arc, Mutex};

use super::{Bucket, Reader};
use crate::Error;
use crate::sync::lock;

/// Answers begun again for one read whose connection was lost.
const AGAIN: usize = 3;

pub(crate) struct Far {
    bucket: Arc<Bucket>,
    key: String,
    /// The answer under way, and the byte it reads next.
    reading: Mutex<Option<(u64, Reader)>>,
}

impl Far {
    pub(crate) fn new(bucket: Arc<Bucket>, key: String) -> Far {
        Far { bucket, key, reading: Mutex::new(None) }
    }

    /// Reads from `offset`, short of the object's end, at least a byte: the
    /// object holds what its row says, or the read is an error.
    pub(crate) fn read_at(&self, bytes: &mut [u8], offset: u64) -> io::Result<usize> {
        let mut last = None;
        for _ in 0..AGAIN {
            let under_way = lock(&self.reading).take().filter(|(at, _)| *at == offset);
            let mut reader = match under_way {
                Some((_, reader)) => reader,
                None => self.begin(offset)?,
            };
            match crate::pool::away(|| reader.read(bytes)) {
                Ok(read) if read > 0 || bytes.is_empty() => {
                    *lock(&self.reading) = Some((offset + read as u64, reader));
                    return Ok(read);
                }
                Ok(_) => last = Some(io::Error::from(io::ErrorKind::UnexpectedEof)),
                Err(error) => last = Some(error),
            }
        }
        let why = last.map_or_else(String::new, |error| format!(": {error}"));
        let lost = format!("read an object: the connection was lost{why}");
        Err(io::Error::other(self.bucket.fail(Error::new(crate::ErrorKind::Unavailable, lost))))
    }

    fn begin(&self, offset: u64) -> io::Result<Reader> {
        let found = self.bucket.get(&self.key, offset).map_err(io::Error::other)?;
        found.ok_or_else(|| {
            io::Error::other(self.bucket.fail(Error::corrupt("the bucket holds the file's object no more")))
        })
    }
}
