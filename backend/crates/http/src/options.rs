//! What a caller chooses about an HTTP client.

use std::path::PathBuf;
use std::time::Duration;

use crate::{AddressPolicy, HostRateLimit};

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
    /// cannot. A client that only speaks plain `http` (the container healthcheck) uses it with no
    /// extra CA file: any `https` request then fails its handshake.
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
    /// The per-host outbound rate limit, if any.
    pub host_rate_limit: Option<HostRateLimit>,
    /// The outbound address rule, if any.
    pub address_policy: Option<AddressPolicy>,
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
            host_rate_limit: None,
            address_policy: None,
        }
    }

    /// The same options, with an outbound address rule and the system proxy off.
    #[must_use]
    pub fn with_address_policy(mut self, policy: AddressPolicy) -> Self {
        self.address_policy = Some(policy);
        self.system_proxy = false;
        self
    }

    /// The same options, with the system proxy on or off.
    #[must_use]
    pub const fn with_system_proxy(mut self, enabled: bool) -> Self {
        self.system_proxy = enabled;
        self
    }

    /// The same options, with a per-host outbound rate limit.
    #[must_use]
    pub const fn with_host_rate_limit(mut self, limit: HostRateLimit) -> Self {
        self.host_rate_limit = Some(limit);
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
}
