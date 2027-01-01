//! The versions of the Model Context Protocol a server speaks, and which one
//! each request is answered by. Up to `2025-11-25` a client opens with
//! `initialize` and both keep the version agreed there; from `2026-07-28` no
//! handshake is left, and each request names its version and what its client
//! can do in its `_meta`. The specification calls the two eras legacy and
//! modern, and so does this module.
//!
//! A server speaks both at once. The era is read from each request alone,
//! never from what came before, so that two clients behind one pipe, or one
//! that probes before it chooses, never get each other's answers:
//!
//! ```text
//! tools/list with the version in _meta     modern
//! server/discover                          modern, the method of no older version
//! initialize, tools/list without _meta     legacy
//! ```

use serde_json::{Map, Value, json};

/// The versions whose every request names them in its `_meta`.
pub(super) const MODERN: [&str; 1] = ["2026-07-28"];

/// The versions agreed in `initialize`, the newest first.
const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
const CLIENT_KEY: &str = "io.modelcontextprotocol/clientInfo";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Era {
    Legacy,
    Modern,
}

impl Era {
    /// The era a request is answered by, or why a modern one is refused: a
    /// field its `_meta` must hold is missing, or its version is one this
    /// server does not speak.
    pub(super) fn of(method: &str, params: &Value) -> Result<Era, Refusal> {
        let meta = params.get("_meta").and_then(Value::as_object);
        let names = |key| meta.is_some_and(|meta| meta.contains_key(key));
        let modern = method == "server/discover" || [VERSION_KEY, CAPABILITIES_KEY, CLIENT_KEY].into_iter().any(names);
        if !modern {
            return Ok(Era::Legacy);
        }
        let version = field(meta, VERSION_KEY, Value::as_str, "a string")?;
        // before the rest of _meta, which another version may shape in its own way
        if !MODERN.contains(&version) {
            return Err(Refusal::unsupported(version));
        }
        field(meta, CAPABILITIES_KEY, Value::as_object, "an object")?;
        Ok(Era::Modern)
    }
}

/// A field that every modern request holds in its `_meta`.
fn field<'a, T>(
    meta: Option<&'a Map<String, Value>>,
    key: &str,
    read: impl Fn(&'a Value) -> Option<T>,
    shape: &str,
) -> Result<T, Refusal> {
    let given = meta.and_then(|meta| meta.get(key)).and_then(read);
    given.ok_or_else(|| Refusal::params(format!("_meta must hold {key}, {shape}")))
}

/// The version `initialize` answers: the one the client asks for where this
/// server speaks it, or else the newest agreed that way, which the client
/// may leave over.
pub(super) fn agreed(params: &Value) -> &'static str {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    LEGACY.into_iter().find(|&version| Some(version) == asked).unwrap_or(LEGACY[0])
}

/// A request refused as the protocol's own error, not as a tool's.
#[derive(Debug)]
pub(super) struct Refusal {
    code: i64,
    message: String,
    data: Option<Value>,
}

impl Refusal {
    fn new(code: i64, message: String) -> Refusal {
        Refusal { code, message, data: None }
    }

    /// A line that is not JSON.
    pub(super) fn unread(message: String) -> Refusal {
        Refusal::new(-32700, message)
    }

    /// JSON that is not a request the server can take.
    pub(super) fn request(message: String) -> Refusal {
        Refusal::new(-32600, message)
    }

    pub(super) fn method(name: &str) -> Refusal {
        Refusal::new(-32601, format!("no method {name}"))
    }

    pub(super) fn params(message: String) -> Refusal {
        Refusal::new(-32602, message)
    }

    /// `UnsupportedProtocolVersionError`. It lists the modern versions alone:
    /// the client picks one of them for its next request's `_meta`, where a
    /// legacy version would be refused again.
    fn unsupported(version: &str) -> Refusal {
        let data = json!({ "supported": MODERN, "requested": version });
        Refusal { data: Some(data), ..Refusal::new(-32022, "Unsupported protocol version".to_owned()) }
    }

    pub(super) fn answer(self, id: &Value) -> Value {
        let mut error = json!({ "code": self.code, "message": self.message });
        if let Some(data) = self.data {
            error["data"] = data;
        }
        json!({ "jsonrpc": "2.0", "id": id, "error": error })
    }
}

#[cfg(test)]
#[path = "versions_tests.rs"]
mod tests;
