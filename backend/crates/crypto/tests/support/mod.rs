//! Helpers shared by the integration tests.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use axon_crypto::Keyring;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use secrecy::SecretString;

/// A `crypto.keys` entry: `<version>:` and the base64 of 32 copies of `byte`.
pub fn entry(version: &str, byte: u8) -> SecretString {
    SecretString::from(format!("{version}:{}", STANDARD.encode([byte; 32])))
}

/// A keyring of `entries`; panics on a parse error.
pub fn keyring(entries: &[SecretString]) -> Keyring {
    Keyring::parse(entries).unwrap()
}
