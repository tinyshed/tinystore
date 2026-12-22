//! The cryptography every TLS connection of the store's speaks with: a node's
//! links' and a bucket's requests'.

use std::sync::Arc;

/// rustls on ring, which builds with a C compiler alone: aws-lc, the one with
/// post-quantum key exchange, asks for CMake and an assembler on every
/// machine that builds the crate.
#[expect(deprecated, reason = "deprecated for its key exchange, not for a fault: aws-lc costs a build its CMake")]
pub(crate) fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}
