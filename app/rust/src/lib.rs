//! The Rust bridge of the Flutter app: a Dart-facing layer over `axon-client` and `axon-core`.

#[allow(unsafe_code, clippy::all, clippy::pedantic, clippy::unwrap_used)]
mod frb_generated;

mod android_tls;
pub mod api;
mod error;
mod pending;
mod store;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;

#[cfg(test)]
mod tests;

pub use api::types::*;
pub use api::{AxonSession, create_session, discover_auth_config, init_app, validate_server_url};
pub use error::{ApiError, ApiErrorKind, StorageError};
