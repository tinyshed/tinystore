//! A message is a map from field numbers to values. A request is read whole or
//! refused: a field this server does not know is `unimplemented`, since an
//! answer to a request read in part answers another question. A refusal is a
//! `Failure`, the message a stream that failed ends with.

use super::protocol::Failure;
use crate::reason::Reason;
use crate::{Error, ErrorKind, reasons};

impl Failure {
    pub(crate) fn invalid(message: impl Into<String>) -> Failure {
        Failure { code: "invalid".to_owned(), message: message.into(), what: None }
    }

    /// A method or a field this server does not have, naming it and the
    /// server's version, so the client knows which server to upgrade.
    pub(crate) fn unimplemented(missing: impl Into<String>) -> Failure {
        let missing = missing.into();
        let message = format!("{missing}: not in tinystore {}", env!("CARGO_PKG_VERSION"));
        Failure::because(reasons::STORE_OLDER_SERVER, message).naming("field", missing)
    }

    pub(crate) fn internal(message: impl Into<String>) -> Failure {
        Failure { code: "internal".to_owned(), message: message.into(), what: None }
    }

    pub(crate) fn cancelled(message: impl Into<String>) -> Failure {
        Failure { code: "cancelled".to_owned(), message: message.into(), what: None }
    }

    pub(crate) fn permission(message: impl Into<String>) -> Failure {
        Failure { code: "permission".to_owned(), message: message.into(), what: None }
    }

    /// What a connection whose token only reads may not do.
    pub(crate) fn read_only(message: impl Into<String>) -> Failure {
        Failure::because(reasons::STORE_READ_ONLY, message)
    }

    pub(crate) fn because(reason: Reason, message: impl Into<String>) -> Failure {
        Failure { code: reason.code.to_owned(), message: message.into(), what: None }.naming("reason", reason.name)
    }

    pub(crate) fn unavailable(message: impl Into<String>) -> Failure {
        Failure { code: "unavailable".to_owned(), message: message.into(), what: None }
    }

    /// The same failure with one more name of the item it is about.
    pub(crate) fn naming(mut self, name: &str, value: impl Into<String>) -> Failure {
        self.what.get_or_insert_default().insert(name.to_owned(), value.into());
        self
    }
}

impl From<Error> for Failure {
    /// The error's code, its text, and its facts by their names in `what`.
    fn from(error: Error) -> Failure {
        let failure = Failure { code: code_of(error.kind()).to_owned(), message: error.to_string(), what: None };
        error.facts().iter().fold(failure, |failure, (name, value)| failure.naming(name, value.clone()))
    }
}

/// The kind a code names, as `code_of` writes it; none for a code that names
/// no kind of the core's, as `permission`.
#[cfg(any(feature = "client", feature = "blobs"))]
pub(crate) fn kind_of(code: &str) -> Option<ErrorKind> {
    // from the last, internal, since a disk's error is said with its code too
    ErrorKind::ALL.into_iter().rev().find(|kind| code_of(*kind) == code)
}

/// An error kind's code, the same in every SDK's error classes.
pub(crate) fn code_of(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::Invalid => "invalid",
        ErrorKind::NotFound => "not_found",
        ErrorKind::Conflict => "conflict",
        ErrorKind::TooOld => "too_old",
        ErrorKind::TooNew => "too_new",
        ErrorKind::Limit => "limit",
        ErrorKind::Closed => "closed",
        ErrorKind::Corrupt => "corrupt",
        ErrorKind::InUse => "in_use",
        ErrorKind::Suspended => "suspended",
        ErrorKind::Unavailable => "unavailable",
        ErrorKind::Cancelled => "cancelled",
        ErrorKind::OutcomeUnknown => "outcome_unknown",
        ErrorKind::CommittedLocally => "committed_locally",
        ErrorKind::Lost => "lost",
        // The wire has no code of its own for a disk's error: the server's fault.
        ErrorKind::Io | ErrorKind::Internal => "internal",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // contract: ERR-08
    #[test]
    fn a_failure_carries_the_reason_as_a_fact_and_its_message_as_it_was() {
        let failure = Failure::from(reasons::TX_BYPASSED.error("a write").within("sql app"));
        assert_eq!((failure.code.as_str(), failure.message.as_str()), ("invalid", "sql app: a write: invalid"));
        let what = failure.what.unwrap();
        assert_eq!(what.len(), 1, "no fix goes over the wire: the server does not know the reader's language");
        assert_eq!(what["reason"], "tx/bypassed");
        let refused = Failure::read_only("a read connection writes nothing");
        assert_eq!((refused.code.as_str(), &*refused.what.unwrap()["reason"]), ("permission", "store/read-only"));
    }
}
