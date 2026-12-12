//! A mock server and a client for it, for the tests of this crate and of the crates above it.

use std::time::Duration;

use wiremock::MockServer;

use crate::{BuildError, HttpClient, HttpOptions, RootSource};

/// Options with the platform certificate store, short timeouts and the user agent `axon-test`.
#[must_use]
pub fn test_options() -> HttpOptions {
    let mut options = HttpOptions::new(RootSource::Native, "axon-test");
    options.connect_timeout = Duration::from_secs(2);
    options.request_timeout = Duration::from_secs(5);
    options
}

/// A client built from `test_options`.
///
/// # Errors
///
/// Returns a `BuildError` when the client cannot be built.
pub fn test_client() -> Result<HttpClient, BuildError> {
    HttpClient::new(&test_options())
}

/// A started `wiremock` server and a client built from `test_options`.
///
/// # Errors
///
/// Returns a `BuildError` when the client cannot be built.
pub async fn mock_server() -> Result<(MockServer, HttpClient), BuildError> {
    let client = test_client()?;
    Ok((MockServer::start().await, client))
}
