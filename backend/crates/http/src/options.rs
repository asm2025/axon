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
    /// No platform roots: only the extra CA files are trusted, so an `https` server is refused
    /// unless one of them signed it. The client builds on a machine that has no certificate store
    /// (a container image without `ca-certificates`), which `Native` and, on Linux, `Platform`
    /// cannot. See [`HttpOptions::plain_http_only`].
    Empty,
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
    /// Whether requests go through the proxy the system sets (`HTTP_PROXY`, `HTTPS_PROXY` and
    /// `NO_PROXY`, or the platform's own settings). On unless [`HttpOptions::without_system_proxy`].
    pub system_proxy: bool,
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
            system_proxy: true,
        }
    }

    /// The same options, for a client that only talks plain `http`: no platform root is loaded
    /// ([`RootSource::Empty`]), so the client builds without a certificate store and any `https`
    /// request fails its handshake.
    #[must_use]
    pub const fn plain_http_only(mut self) -> Self {
        self.roots = RootSource::Empty;
        self
    }

    /// The same options, with every request sent direct: for a client that only talks to this
    /// host, whose loopback probe a proxy in the environment must not carry.
    #[must_use]
    pub const fn without_system_proxy(mut self) -> Self {
        self.system_proxy = false;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_proxy_is_used_unless_the_options_say_otherwise() {
        let options = HttpOptions::new(RootSource::Native, "axon-test");
        assert!(options.system_proxy);
        assert!(!options.without_system_proxy().system_proxy);
    }

    #[test]
    fn plain_http_only_trusts_no_platform_root() {
        let options = HttpOptions::new(RootSource::Platform, "axon-test").plain_http_only();
        assert_eq!(options.roots, RootSource::Empty);
    }
}
