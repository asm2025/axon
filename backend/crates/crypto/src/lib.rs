//! Crypto: versioned master keys and sealing of stored secrets.
//!
//! Each value is sealed with a fresh 256-bit data key under AES-256-GCM; the data key is wrapped
//! with AES-256-GCM under the current master key. The value's associated data names its place
//! (table, column, row id), so a value copied elsewhere does not open; the wrap's associated data
//! is the blob's header (format and master key version), so `Keyring::rewrap` can move a data key
//! to a new master key without touching the value. The blob layout is documented on [`Sealed`].
//!
//! # Rotating the master key
//!
//! The highest version in `crypto.keys` seals; every listed version opens. To rotate, add
//! `v<N+1>` to the list, let the re-wrap task re-wrap every sealed value, then remove the old
//! version. Removing a version first makes every value it sealed unreadable.

mod aad;
mod envelope;
mod keys;
mod sealed;

pub use aad::Aad;
pub use envelope::CryptoError;
pub use keys::{EntryFault, KeyVersion, Keyring, KeyringError};
pub use sealed::{HEADER_LEN, Sealed};
