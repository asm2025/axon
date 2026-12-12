//! Crypto: versioned master keys and sealing of stored secrets.

mod keys;

pub use keys::{EntryFault, KeyVersion, Keyring, KeyringError};
