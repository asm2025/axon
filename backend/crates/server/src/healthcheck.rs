//! `axon healthcheck`: the probe of the Docker `HEALTHCHECK`.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use anyhow::Context as _;
use axon_config::{BuildProfile, ServerSettings, load};
use axon_http::{HttpClient, HttpOptions, Method, RootSource, Url, error_for_status};

use crate::role::Role;

/// How long the probe waits for the server to connect and to answer.
const TIMEOUT: Duration = Duration::from_secs(5);

/// `axon healthcheck`: loads the configuration from `vars` like `serve`, then asks the local port
/// of the role for `/health`.
///
/// # Errors
///
/// When the configuration or `AXON_ROLE` is invalid, or [`check_health`] fails.
pub async fn healthcheck(vars: BTreeMap<String, String>) -> anyhow::Result<()> {
    let loaded = load(&vars, BuildProfile::current())?;
    let role = Role::from_vars(&vars)?;
    check_health(&loaded.settings.server, role).await
}

/// Calls `GET /health` over plain HTTP on the port of `role` (`server.api_bind` for `all` and
/// `api`, `server.worker_bind` for `worker`), on loopback when the bind address is unspecified.
///
/// # Errors
///
/// When `server.tls.enabled` is on (the probe is for containers, where the server never
/// terminates TLS), or the server does not answer 2xx within five seconds.
pub async fn check_health(server: &ServerSettings, role: Role) -> anyhow::Result<()> {
    if server.tls.enabled {
        anyhow::bail!(
            "the healthcheck is for containers, where the server does not terminate TLS; \
             server.tls.enabled is on"
        );
    }
    let bind = match role {
        Role::Worker => server.worker_bind,
        Role::All | Role::Api => server.api_bind,
    };
    let target = SocketAddr::new(reachable(bind.ip()), bind.port());
    let url = Url::parse(&format!("http://{target}/health"))
        .with_context(|| format!("{target} is not a usable address"))?;

    // Plain HTTP needs no trusted root, and the platform verifiers and the native store refuse to
    // build on an image without CA certificates (Linux), so the client reads none. The probe goes
    // direct: a container with `HTTP_PROXY` and no `NO_PROXY` would otherwise send a loopback
    // request through the proxy and report itself unhealthy.
    let mut options = HttpOptions::new(RootSource::Platform, "axon-healthcheck")
        .plain_http_only()
        .without_system_proxy();
    options.connect_timeout = TIMEOUT;
    options.request_timeout = TIMEOUT;
    let client = HttpClient::new(&options).context("cannot build the HTTP client")?;
    let response = client.send(client.request(Method::GET, url)).await?;
    error_for_status(response)?;
    Ok(())
}

/// The address to connect to for a server bound to `bind`: an unspecified address cannot be
/// connected to, so it stands for the machine itself.
fn reachable(bind: IpAddr) -> IpAddr {
    match bind {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unspecified_bind_is_reached_on_loopback() {
        let parse = |text: &str| text.parse::<IpAddr>().unwrap();
        assert_eq!(reachable(parse("0.0.0.0")), parse("127.0.0.1"));
        assert_eq!(reachable(parse("::")), parse("::1"));
        assert_eq!(reachable(parse("10.1.2.3")), parse("10.1.2.3"));
        assert_eq!(reachable(parse("127.0.0.1")), parse("127.0.0.1"));
    }
}
