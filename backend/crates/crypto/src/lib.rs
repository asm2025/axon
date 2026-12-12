//! Crypto: versioned master keys and sealing of stored secrets.
//!
//! Each value is sealed with a fresh 256-bit data key under AES-256-GCM; the data key is wrapped
//! with AES-256-GCM under the current master key. The value's associated data names its place
//! (table, column, row id), so a value copied elsewhere does not open; the wrap's associated data
//! is the blob's header (format and master key version). The blob layout is in [`Sealed`]'s
//! module.

mod aad;
mod envelope;
mod keys;
mod sealed;

pub use aad::Aad;
pub use envelope::CryptoError;
pub use keys::{EntryFault, KeyVersion, Keyring, KeyringError};
pub use sealed::Sealed;
