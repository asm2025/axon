//! Keys: sealed provider credentials, their hints and default key, and batch re-wrapping.
//!
//! Every secret is sealed with the associated data of its row in `provider_credentials.secret`, so
//! a value copied to another row does not open. The store checks the live user status and team
//! role of every write under the data crate's lock order, records key audit events, and keeps one
//! default key per owner and provider.

mod error;
mod hint;
mod store;

pub use error::KeysError;
pub use hint::{MIN_HINT_CHARS, compute_hint};
pub use store::{
    CreateStoredKey, DEFAULT_REWRAP_BATCH, KeyStore, OpenedKey, RewrapReport, UpdateStoredKey,
    rewrap_all,
};
