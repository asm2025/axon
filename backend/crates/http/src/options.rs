//! What a caller chooses about an HTTP client.

use std::path::PathBuf;
use std::time::Duration;

/// Where the trusted TLS roots come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootSource {
    /// The platform certificate store, loaded once when the client is built.
    Native,
    /// The operating system's certificate verifier.
    Platform,
}

/// The options `HttpClient::new` builds a client from.
#[derive(Clone, Debug)]
pub struct HttpOptions {
    pub roots: RootSource,
    /// PEM files whose certificates are trusted in addition to `roots`.
    pub extra_ca_files: Vec<PathBuf>,
    pub connect_timeout: Duration,
    /// The time limit of a whole request, from connecting to the last body byte.
    pub request_timeout: Duration,
    pub user_agent: String,
}

impl HttpOptions {
    /// Options with a 10 s connect timeout, a 30 s request timeout and no extra CA file.
    #[must_use]
    pub fn new(roots: RootSource, user_agent: impl Into<String>) -> Self {
        Self {
            roots,
            extra_ca_files: Vec::new(),
            connect_timeout: Duration::from_secs(10),
            request_timeout: Duration::from_secs(30),
            user_agent: user_agent.into(),
        }
    }
}
