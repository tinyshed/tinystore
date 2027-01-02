//! The queue a job that failed for good goes to, in the very commit that
//! fails it, whichever way it failed: a throw past its attempts, `run.fail`,
//! a lease lost with its process, a check that found it not done. What a
//! handler's own catch would do, the last run of a killed process never does.

use std::sync::Arc;

use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use serde_json::value::RawValue;
use serde_json::{Map, Value};

use super::claim;
use super::rows::{self, NewJob, Own};
use super::state::QueueState;
use super::values::Kept;
use crate::{Error, Result};

/// What a `failed_to` queue's job says of the job that failed for good, in
/// every language the same JSON:
///
/// ```json
/// {"id":"import-1","queue":"imports","value":{"id":1},"error":"no such file","attempts":5}
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed<V> {
    /// The job's id; none for one added without.
    pub id: Option<String>,
    /// The queue it failed in: one queue may take the failures of many.
    pub queue: String,
    pub value: V,
    /// Why its last run failed.
    pub error: String,
    /// The attempts it had.
    pub attempts: u32,
}

impl<V: Serialize> Serialize for Failed<V> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let mut fields = to.serialize_struct("Failed", 5)?;
        fields.serialize_field("id", &self.id)?;
        fields.serialize_field("queue", &self.queue)?;
        fields.serialize_field("value", &self.value)?;
        fields.serialize_field("error", &self.error)?;
        fields.serialize_field("attempts", &self.attempts)?;
        fields.end()
    }
}

impl<'de, V: DeserializeOwned> Deserialize<'de> for Failed<V> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Failed<V>, D::Error> {
        let mut fields = Map::deserialize(from)?;
        Ok(Failed {
            id: field(&mut fields, "id")?,
            queue: field(&mut fields, "queue")?,
            value: field(&mut fields, "value")?,
            error: field(&mut fields, "error")?,
            attempts: field(&mut fields, "attempts")?,
        })
    }
}

/// A field of an object read whole; one it does not have reads as null.
pub(super) fn field<T: DeserializeOwned, E: de::Error>(
    fields: &mut Map<String, Value>,
    name: &'static str,
) -> Result<T, E> {
    let value = fields.remove(name).unwrap_or_default();
    serde_json::from_value(value).map_err(|error| E::custom(format_args!("{name}: {error}")))
}

/// A queue a write added a job to beside its own, and when that job is due:
/// its workers wake once the write commits.
pub(crate) type Added = (Arc<QueueState>, i64);

/// The job that failed for good, as the one that tells of it says.
pub(super) struct Failure<'a> {
    pub(super) key: Option<&'a str>,
    /// Its value's JSON, which goes along as it is.
    pub(super) value: &'a [u8],
    pub(super) error: &'a str,
    pub(super) attempts: i64,
}

/// Adds the job that tells of a failure to the queue `queue` sends its
/// failures to, if it does. That queue's `max_waiting` refuses no failure: a
/// bound on what callers add must not lose the one trace of a job.
pub(super) fn tell(c: &Connection, queue: &QueueState, failure: &Failure<'_>, now: i64) -> Result<Option<Added>> {
    if queue.policy.failed_to.is_none() {
        return Ok(None);
    }
    let told = queue.told().ok_or_else(|| Error::internal("a queue open without the one its failures go to"))?;
    let value: &RawValue =
        serde_json::from_slice(failure.value).map_err(|error| Error::corrupt("a job's value").with_source(error))?;
    let failed = Failed {
        id: failure.key.map(str::to_owned),
        queue: queue.name.clone(),
        value,
        error: failure.error.to_owned(),
        attempts: u32::try_from(failure.attempts).unwrap_or(u32::MAX),
    };
    let encoded =
        serde_json::to_vec(&failed).map_err(|error| Error::internal("a failure's JSON").with_source(error))?;
    let at = claim::hold(&told, None, now);
    let job = NewJob {
        queue: told.id,
        id: rows::next_id(c)?,
        key: None,
        at,
        repeat: None,
        group: None,
        error: None,
        own: Own::default(),
        latest: None,
        value: &Kept::of(encoded),
    };
    rows::insert(c, &job)?;
    Ok(Some((told, at)))
}
