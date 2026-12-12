//! The HTTP client: the one `reqwest` factory of the workspace.

use std::path::PathBuf;

use crate::{HttpOptions, Method, RequestBuilder, Url, tls};

/// Why `HttpClient::new` failed.
#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    #[error("cannot read CA file {path}: {reason}")]
    CaFile { path: PathBuf, reason: String },
    #[error("CA file {path} holds no PEM certificate")]
    CaFileEmpty { path: PathBuf },
    #[error(
        "no trusted root certificates: the platform store is empty and no extra CA file is set"
    )]
    NoRootCertificates,
    #[error("cannot set up TLS")]
    Tls(#[from] rustls::Error),
    #[error("cannot build the HTTP client")]
    Client(#[source] reqwest::Error),
}

/// An HTTP client with the TLS roots, timeouts and user agent of its `HttpOptions`.
#[derive(Clone, Debug)]
pub struct HttpClient {
    client: reqwest::Client,
}

impl HttpClient {
    /// Builds a client. This reads the extra CA files and, for `RootSource::Native`, the platform
    /// certificate store.
    ///
    /// # Errors
    ///
    /// Returns a `BuildError` when a CA file cannot be used, when there is no trusted root, or when
    /// TLS or the client cannot be set up.
    pub fn new(options: &HttpOptions) -> Result<Self, BuildError> {
        let config = tls::client_config(options)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "axon-http is the only reqwest factory (01)"
        )]
        let builder = reqwest::Client::builder();
        let client = builder
            .tls_backend_preconfigured(config)
            .connect_timeout(options.connect_timeout)
            .timeout(options.request_timeout)
            .user_agent(&options.user_agent)
            .gzip(true)
            .build()
            .map_err(BuildError::Client)?;
        Ok(Self { client })
    }

    /// Starts a request to `url`.
    #[must_use = "a request does nothing until it is sent"]
    pub fn request(&self, method: Method, url: Url) -> RequestBuilder {
        self.client.request(method, url)
    }
}
