//! The outbound address rule: what a client may connect to on a user's behalf.

use std::error::Error;
use std::fmt;
use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::Arc;

use ipnet::IpNet;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use url::Host;

use crate::Url;

/// One entry of the allowed hosts list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AllowedHost {
    Hostname { host: String, port: Option<u16> },
    Ip { ip: IpAddr, port: Option<u16> },
    Cidr(IpNet),
}

/// Why an allowed host entry could not be parsed. It holds a fixed reason and never echoes it.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{reason}")]
pub struct ParseAllowedHostError {
    reason: &'static str,
}

impl FromStr for AllowedHost {
    type Err = ParseAllowedHostError;

    fn from_str(entry: &str) -> Result<Self, Self::Err> {
        let invalid = |reason: &'static str| ParseAllowedHostError { reason };
        if entry.contains('*') || entry.chars().any(char::is_whitespace) {
            return Err(invalid(
                "an allowed host cannot contain a wildcard or whitespace",
            ));
        }
        if entry.contains('/') {
            let net: IpNet = entry
                .parse()
                .map_err(|_| invalid("the CIDR entry is not a valid IP network"))?;
            return Ok(Self::Cidr(net));
        }
        if let Ok(ip) = entry.parse::<IpAddr>() {
            return Ok(Self::Ip {
                ip: canonical_ip(ip),
                port: None,
            });
        }
        let (host_text, port) = split_host_port(entry).map_err(invalid)?;
        match Host::parse(host_text)
            .map_err(|_| invalid("the host is not a valid hostname or IP address"))?
        {
            Host::Domain(name) => Ok(Self::Hostname { host: name, port }),
            Host::Ipv4(address) => Ok(Self::Ip {
                ip: canonical_ip(IpAddr::V4(address)),
                port,
            }),
            Host::Ipv6(address) => Ok(Self::Ip {
                ip: canonical_ip(IpAddr::V6(address)),
                port,
            }),
        }
    }
}

impl fmt::Display for AllowedHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hostname { host, port } => match port {
                Some(port) => write!(f, "{host}:{port}"),
                None => f.write_str(host),
            },
            Self::Ip { ip, port } => match (ip, port) {
                (IpAddr::V6(ip), Some(port)) => write!(f, "[{ip}]:{port}"),
                (ip, Some(port)) => write!(f, "{ip}:{port}"),
                (ip, None) => write!(f, "{ip}"),
            },
            Self::Cidr(net) => write!(f, "{net}"),
        }
    }
}

fn parse_port(text: &str) -> Result<u16, &'static str> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("the port is not a number");
    }
    let port: u16 = text.parse().map_err(|_| "the port is not a number")?;
    if port == 0 {
        return Err("the port is zero");
    }
    Ok(port)
}

fn split_host_port(entry: &str) -> Result<(&str, Option<u16>), &'static str> {
    if let Some(rest) = entry.strip_prefix('[') {
        let Some((inside, after)) = rest.split_once(']') else {
            return Err("the bracketed IP address is not closed");
        };
        let Some(port_text) = after.strip_prefix(':') else {
            return Err("a bracketed IP address needs a port");
        };
        let port = parse_port(port_text)?;
        let end = 1 + inside.len() + 1;
        Ok((&entry[..end], Some(port)))
    } else {
        let colons = entry.bytes().filter(|byte| *byte == b':').count();
        match colons {
            0 => Ok((entry, None)),
            1 => {
                let (host, port_text) = entry
                    .split_once(':')
                    .ok_or("the host is not a valid hostname or IP address")?;
                Ok((host, Some(parse_port(port_text)?)))
            }
            _ => Err("the host is not a valid hostname or IP address"),
        }
    }
}

/// Why a URL is refused by the address rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressRefusal {
    SchemeNotAllowed,
    CredentialsNotAllowed,
    QueryNotAllowed,
    FragmentNotAllowed,
    MissingHost,
    PortNotAllowed,
    NonPublicIp,
    NoAddresses,
}

impl fmt::Display for AddressRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::SchemeNotAllowed => "the scheme is not allowed",
            Self::CredentialsNotAllowed => "the URL holds credentials",
            Self::QueryNotAllowed => "the URL holds a query",
            Self::FragmentNotAllowed => "the URL holds a fragment",
            Self::MissingHost => "the URL has no host",
            Self::PortNotAllowed => "the port is not allowed for this host",
            Self::NonPublicIp => "the address is not public",
            Self::NoAddresses => "the host has no address",
        };
        f.write_str(text)
    }
}

/// The outbound address rules. Its `Default` holds an empty list: the strictest rule.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddressPolicy {
    allowed: Vec<AllowedHost>,
}

impl AddressPolicy {
    #[must_use]
    pub fn new(allowed: Vec<AllowedHost>) -> Self {
        Self { allowed }
    }

    /// The rule for a URL a user sets: `check_request_url`, and no query.
    ///
    /// # Errors
    ///
    /// Returns `AddressRefusal::QueryNotAllowed` for a URL with a query, else the errors of
    /// [`check_request_url`](Self::check_request_url).
    pub fn check_base_url(&self, url: &Url) -> Result<(), AddressRefusal> {
        if url.query().is_some() {
            return Err(AddressRefusal::QueryNotAllowed);
        }
        self.check_request_url(url)
    }

    /// The rule `HttpClient` applies before it sends.
    ///
    /// # Errors
    ///
    /// Returns why `url` is refused.
    pub fn check_request_url(&self, url: &Url) -> Result<(), AddressRefusal> {
        if !url.username().is_empty() || url.password().is_some() {
            return Err(AddressRefusal::CredentialsNotAllowed);
        }
        if url.fragment().is_some() {
            return Err(AddressRefusal::FragmentNotAllowed);
        }
        let Some(host) = url.host() else {
            return Err(AddressRefusal::MissingHost);
        };
        let port = url.port_or_known_default();
        let permitted = self.written_host_permitted(&host, port);
        if let Host::Domain(name) = &host
            && !permitted
            && self.has_hostname(name)
        {
            return Err(AddressRefusal::PortNotAllowed);
        }
        match url.scheme() {
            "https" => {}
            "http" if permitted => {}
            _ => return Err(AddressRefusal::SchemeNotAllowed),
        }
        let written_ip = match host {
            Host::Domain(_) => None,
            Host::Ipv4(address) => Some(canonical_ip(IpAddr::V4(address))),
            Host::Ipv6(address) => Some(canonical_ip(IpAddr::V6(address))),
        };
        if let Some(ip) = written_ip
            && !is_public_ip(ip)
            && !self.ip_permitted(ip, port)
        {
            return Err(AddressRefusal::NonPublicIp);
        }
        Ok(())
    }

    fn written_host_permitted(&self, host: &Host<&str>, port: Option<u16>) -> bool {
        match host {
            Host::Domain(name) => self.allowed.iter().any(|entry| {
                matches!(
                    entry,
                    AllowedHost::Hostname { host, port: entry_port }
                        if host.as_str() == *name
                            && entry_port.is_none_or(|entry| Some(entry) == port)
                )
            }),
            Host::Ipv4(address) => self.ip_permitted(canonical_ip(IpAddr::V4(*address)), port),
            Host::Ipv6(address) => self.ip_permitted(canonical_ip(IpAddr::V6(*address)), port),
        }
    }

    fn ip_permitted(&self, ip: IpAddr, port: Option<u16>) -> bool {
        self.allowed.iter().any(|entry| match entry {
            AllowedHost::Ip {
                ip: allowed,
                port: entry_port,
            } => *allowed == ip && entry_port.is_none_or(|entry| Some(entry) == port),
            AllowedHost::Cidr(net) => net.contains(&ip),
            AllowedHost::Hostname { .. } => false,
        })
    }

    fn has_hostname(&self, name: &str) -> bool {
        self.allowed.iter().any(
            |entry| matches!(entry, AllowedHost::Hostname { host, .. } if host.as_str() == name),
        )
    }

    fn allows_resolved_ip(&self, ip: IpAddr) -> bool {
        let ip = canonical_ip(ip);
        self.allowed.iter().any(|entry| match entry {
            AllowedHost::Ip {
                ip: allowed,
                port: None,
            } => *allowed == ip,
            AllowedHost::Cidr(net) => net.contains(&ip),
            _ => false,
        })
    }
}

/// Whether `ip` is a public unicast address.
#[must_use]
pub fn is_public_ip(ip: IpAddr) -> bool {
    match canonical_ip(ip) {
        IpAddr::V4(address) => is_public_ipv4(address),
        IpAddr::V6(address) => is_public_ipv6(address),
    }
}

fn is_public_ipv4(ip: std::net::Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0
        || a == 10
        || (a == 100 && (b & 0xc0) == 64)
        || a == 127
        || (a == 169 && b == 254)
        || (a == 172 && (b & 0xf0) == 16)
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 0 && c == 2)
        || (a == 192 && b == 88 && c == 99)
        || (a == 192 && b == 168)
        || (a == 198 && (b & 0xfe) == 18)
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        || a >= 224)
}

fn is_public_ipv6(ip: std::net::Ipv6Addr) -> bool {
    let segments = ip.segments();
    let first = segments[0];
    let second = segments[1];
    if first & 0xe000 != 0x2000 {
        return false;
    }
    if first == 0x2001 && second < 0x0200 {
        return false;
    }
    if first == 0x2001 && second == 0x0db8 {
        return false;
    }
    if first == 0x2002 {
        return false;
    }
    if first == 0x3fff && second < 0x1000 {
        return false;
    }
    true
}

fn canonical_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        IpAddr::V4(v4) => IpAddr::V4(v4),
    }
}

/// Resolving hostnames.
pub(crate) type LookupError = Box<dyn Error + Send + Sync>;

pub(crate) trait Lookup: Send + Sync + fmt::Debug {
    fn lookup(
        &self,
        host: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<IpAddr>, LookupError>> + Send + '_>>;
}

#[derive(Debug)]
struct SystemLookup;

impl Lookup for SystemLookup {
    fn lookup(
        &self,
        host: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<IpAddr>, LookupError>> + Send + '_>> {
        let host = host.to_owned();
        Box::pin(async move {
            let addrs = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|error| Box::new(error) as LookupError)?;
            Ok(addrs.map(|addr| addr.ip()).collect())
        })
    }
}

/// A resolver error that names an address refusal.
#[derive(Debug, thiserror::Error)]
#[error("address refused: {0}")]
pub(crate) struct AddressRefusedError(pub(crate) AddressRefusal);

/// The resolver applied when an address policy is set.
///
/// It relies on [`AddressPolicy::check_request_url`] having run for the request, and on redirects
/// staying on the same origin.
#[derive(Clone)]
pub(crate) struct PolicyResolver {
    lookup: Arc<dyn Lookup>,
    policy: Arc<AddressPolicy>,
}

impl PolicyResolver {
    pub(crate) fn new(lookup: Arc<dyn Lookup>, policy: Arc<AddressPolicy>) -> Self {
        Self { lookup, policy }
    }

    pub(crate) fn system(policy: Arc<AddressPolicy>) -> Self {
        Self::new(Arc::new(SystemLookup), policy)
    }
}

impl fmt::Debug for PolicyResolver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PolicyResolver").finish_non_exhaustive()
    }
}

impl Resolve for PolicyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let lookup = Arc::clone(&self.lookup);
        let policy = Arc::clone(&self.policy);
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addresses = lookup.lookup(&host).await?;
            if addresses.is_empty() {
                return Err(
                    Box::new(AddressRefusedError(AddressRefusal::NoAddresses)) as LookupError
                );
            }
            if !policy.has_hostname(&host) {
                for address in &addresses {
                    if !(is_public_ip(*address) || policy.allows_resolved_ip(*address)) {
                        return Err(Box::new(AddressRefusedError(AddressRefusal::NonPublicIp))
                            as LookupError);
                    }
                }
            }
            Ok(Box::new(
                addresses
                    .into_iter()
                    .map(|address| std::net::SocketAddr::new(address, 0)),
            ) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, VecDeque};
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, SystemTime};

    use rcgen::{
        BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose,
        IsCa, KeyPair, KeyUsagePurpose,
    };
    use rustls::ServerConfig;
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    use tempfile::TempDir;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio_rustls::TlsAcceptor;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::testkit::test_options;
    use crate::tls::crypto_provider;
    use crate::{ErrorClass, HttpClient, HttpError, HttpOptions, Method, RootSource, StatusCode};

    fn hosts(entries: &[&str]) -> Vec<AllowedHost> {
        entries.iter().map(|entry| entry.parse().unwrap()).collect()
    }

    fn host_policy(entries: &[&str]) -> AddressPolicy {
        AddressPolicy::new(hosts(entries))
    }

    fn parse_url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn v4(text: &str) -> IpAddr {
        IpAddr::V4(text.parse::<Ipv4Addr>().unwrap())
    }

    fn v6(text: &str) -> IpAddr {
        IpAddr::V6(text.parse::<Ipv6Addr>().unwrap())
    }

    #[derive(Clone, Debug)]
    struct FakeLookup {
        entries: Arc<Mutex<HashMap<String, Vec<IpAddr>>>>,
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl FakeLookup {
        fn new(entries: &[(&str, &[&str])]) -> Self {
            let map = entries
                .iter()
                .map(|(name, ips)| {
                    (
                        (*name).to_owned(),
                        ips.iter().map(|text| ip(text)).collect(),
                    )
                })
                .collect();
            Self {
                entries: Arc::new(Mutex::new(map)),
                calls: Arc::new(Mutex::new(Vec::new())),
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }

        fn clear_calls(&self) {
            self.calls.lock().unwrap().clear();
        }
    }

    impl Lookup for FakeLookup {
        fn lookup(
            &self,
            host: &str,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<IpAddr>, LookupError>> + Send + '_>> {
            self.calls.lock().unwrap().push(host.to_owned());
            let answer = self
                .entries
                .lock()
                .unwrap()
                .get(host)
                .cloned()
                .unwrap_or_default();
            Box::pin(async move { Ok(answer) })
        }
    }

    #[derive(Debug)]
    struct ScriptedLookup {
        answers: Arc<Mutex<VecDeque<Vec<IpAddr>>>>,
    }

    impl ScriptedLookup {
        fn new(answers: &[&[&str]]) -> Self {
            let answers = answers
                .iter()
                .map(|ips| ips.iter().map(|text| ip(text)).collect())
                .collect();
            Self {
                answers: Arc::new(Mutex::new(answers)),
            }
        }
    }

    impl Lookup for ScriptedLookup {
        fn lookup(
            &self,
            _host: &str,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<IpAddr>, LookupError>> + Send + '_>> {
            let answer = self.answers.lock().unwrap().pop_front().unwrap_or_default();
            Box::pin(async move { Ok(answer) })
        }
    }

    fn refusal_of(error: &(dyn Error + 'static)) -> Option<AddressRefusal> {
        let mut current: Option<&(dyn Error + 'static)> = Some(error);
        while let Some(cause) = current {
            if let Some(refusal) = cause.downcast_ref::<AddressRefusedError>() {
                return Some(refusal.0);
            }
            current = cause.source();
        }
        None
    }

    async fn resolve(
        resolver: &PolicyResolver,
        name: &str,
    ) -> Result<Vec<SocketAddr>, Option<AddressRefusal>> {
        match resolver.resolve(name.parse::<Name>().unwrap()).await {
            Ok(addrs) => Ok(addrs.collect()),
            Err(error) => Err(refusal_of(error.as_ref())),
        }
    }

    #[test]
    fn refuses_every_non_public_ipv4_range_and_accepts_public() {
        for text in [
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "100.64.0.1",
            "100.127.255.254",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.254",
            "192.0.0.1",
            "192.0.2.1",
            "192.88.99.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
        ] {
            assert!(!is_public_ip(v4(text)), "{text}");
        }
        for text in [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "100.128.0.1",
            "172.32.0.1",
        ] {
            assert!(is_public_ip(v4(text)), "{text}");
        }
    }

    #[test]
    fn refuses_every_non_public_ipv6_range_and_accepts_public() {
        for text in [
            "::",
            "::1",
            "100::1",
            "2001::1",
            "2001:db8::1",
            "3fff::1",
            "3fff:fff::1",
            "2002:0101:0101::1",
            "64:ff9b::1.1.1.1",
            "64:ff9b:1::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
        ] {
            assert!(!is_public_ip(v6(text)), "{text}");
        }
        assert!(is_public_ip(v6("2606:2800:220:1:248:1893:25c8:1946")));
    }

    #[test]
    fn refuses_ipv4_embedded_in_ipv6() {
        for text in [
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::ffff:169.254.169.254",
            "::ffff:100.64.0.1",
            "::127.0.0.1",
            "::10.0.0.1",
            "64:ff9b::127.0.0.1",
            "2002:7f00:0001::",
        ] {
            assert!(!is_public_ip(v6(text)), "{text}");
        }
    }

    #[test]
    fn parses_and_validates_allowed_host_entries() {
        assert_eq!(
            "model.lan".parse::<AllowedHost>().unwrap(),
            AllowedHost::Hostname {
                host: "model.lan".into(),
                port: None
            }
        );
        assert_eq!(
            "MODEL.LAN:11434".parse::<AllowedHost>().unwrap(),
            AllowedHost::Hostname {
                host: "model.lan".into(),
                port: Some(11434)
            }
        );
        assert_eq!(
            "my_model:8000".parse::<AllowedHost>().unwrap(),
            AllowedHost::Hostname {
                host: "my_model".into(),
                port: Some(8000)
            }
        );
        assert_eq!(
            "bücher.lan".parse::<AllowedHost>().unwrap(),
            AllowedHost::Hostname {
                host: "xn--bcher-kva.lan".into(),
                port: None
            }
        );
        assert_eq!(
            "127.1".parse::<AllowedHost>().unwrap(),
            AllowedHost::Ip {
                ip: v4("127.0.0.1"),
                port: None
            }
        );
        assert_eq!(
            "192.168.1.5".parse::<AllowedHost>().unwrap(),
            AllowedHost::Ip {
                ip: v4("192.168.1.5"),
                port: None
            }
        );
        assert_eq!(
            "192.168.1.5:8080".parse::<AllowedHost>().unwrap(),
            AllowedHost::Ip {
                ip: v4("192.168.1.5"),
                port: Some(8080)
            }
        );
        assert_eq!(
            "::1".parse::<AllowedHost>().unwrap(),
            AllowedHost::Ip {
                ip: v6("::1"),
                port: None
            }
        );
        assert_eq!(
            "[::1]:8080".parse::<AllowedHost>().unwrap(),
            AllowedHost::Ip {
                ip: v6("::1"),
                port: Some(8080)
            }
        );
        assert_eq!(
            "10.0.0.0/8".parse::<AllowedHost>().unwrap(),
            AllowedHost::Cidr("10.0.0.0/8".parse::<IpNet>().unwrap())
        );
        assert_eq!(
            "fd00::/8".parse::<AllowedHost>().unwrap(),
            AllowedHost::Cidr("fd00::/8".parse::<IpNet>().unwrap())
        );

        for entry in [
            "10.0.0.0/8:8080",
            "[fd00::/8]:8080",
            "model.lan:0",
            "model.lan:99999",
            "model.lan:+80",
            "model.lan:",
            "http://model.lan",
            "model.lan/v1",
            "u@model.lan",
            "*.lan",
            "",
            " ",
            "model.lan\t",
        ] {
            assert!(entry.parse::<AllowedHost>().is_err(), "{entry:?}");
        }
    }

    #[test]
    fn allowed_host_display_round_trips() {
        for (text, entry) in [
            (
                "model.lan",
                AllowedHost::Hostname {
                    host: "model.lan".into(),
                    port: None,
                },
            ),
            (
                "model.lan:11434",
                AllowedHost::Hostname {
                    host: "model.lan".into(),
                    port: Some(11434),
                },
            ),
            (
                "192.168.1.5",
                AllowedHost::Ip {
                    ip: v4("192.168.1.5"),
                    port: None,
                },
            ),
            (
                "192.168.1.5:8080",
                AllowedHost::Ip {
                    ip: v4("192.168.1.5"),
                    port: Some(8080),
                },
            ),
            (
                "::1",
                AllowedHost::Ip {
                    ip: v6("::1"),
                    port: None,
                },
            ),
            (
                "[::1]:8080",
                AllowedHost::Ip {
                    ip: v6("::1"),
                    port: Some(8080),
                },
            ),
            (
                "10.0.0.0/8",
                AllowedHost::Cidr("10.0.0.0/8".parse::<IpNet>().unwrap()),
            ),
            (
                "fd00::/8",
                AllowedHost::Cidr("fd00::/8".parse::<IpNet>().unwrap()),
            ),
        ] {
            assert_eq!(entry.to_string(), text);
            assert_eq!(text.parse::<AllowedHost>().unwrap(), entry);
            assert_eq!(entry.to_string().parse::<AllowedHost>().unwrap(), entry);
        }
    }

    #[tokio::test]
    async fn rejects_scheme_credentials_query_and_fragment() {
        let policy = AddressPolicy::default();
        for (text, expected) in [
            ("http://1.1.1.1/", AddressRefusal::SchemeNotAllowed),
            ("ftp://1.1.1.1/", AddressRefusal::SchemeNotAllowed),
            (
                "https://u:p@1.1.1.1/",
                AddressRefusal::CredentialsNotAllowed,
            ),
            ("https://u@1.1.1.1/", AddressRefusal::CredentialsNotAllowed),
            ("https://1.1.1.1/#frag", AddressRefusal::FragmentNotAllowed),
        ] {
            let url = parse_url(text);
            assert_eq!(policy.check_base_url(&url), Err(expected), "{text}");
            assert_eq!(policy.check_request_url(&url), Err(expected), "{text}");
        }

        let url = parse_url("https://1.1.1.1/?key=SENTINEL");
        assert_eq!(
            policy.check_base_url(&url),
            Err(AddressRefusal::QueryNotAllowed)
        );
        assert_eq!(policy.check_request_url(&url), Ok(()));

        let url = parse_url("https://u:p@1.1.1.1/?key=SENTINEL");
        let error = HttpError::AddressRefused {
            url: crate::redact_url(&url),
            reason: AddressRefusal::CredentialsNotAllowed,
        };
        let rendered = format!("{error} {error:?}");
        assert!(!rendered.contains("SENTINEL"), "{rendered}");
        assert!(!rendered.contains("u:p"), "{rendered}");
        assert!(rendered.contains("key=[REDACTED]"), "{rendered}");
    }

    #[tokio::test]
    async fn the_client_refuses_credentials_and_a_fragment_in_the_url() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let port = server.address().port();
        let options = test_options().with_address_policy(host_policy(&["127.0.0.1"]));
        let client = HttpClient::new(&options).unwrap();
        for (text, expected) in [
            (
                format!("http://user:SENTINEL@127.0.0.1:{port}/"),
                AddressRefusal::CredentialsNotAllowed,
            ),
            (
                format!("http://SENTINEL@127.0.0.1:{port}/"),
                AddressRefusal::CredentialsNotAllowed,
            ),
            (
                format!("http://127.0.0.1:{port}/#SENTINEL"),
                AddressRefusal::FragmentNotAllowed,
            ),
        ] {
            let request = || client.request(Method::GET, parse_url(&text));
            let errors = [
                client.send(request()).await.unwrap_err(),
                client
                    .send_with_retry(request(), &crate::RetryPolicy::default())
                    .await
                    .unwrap_err(),
                client
                    .send_with_timeouts(request(), crate::CallTimeouts::default())
                    .await
                    .unwrap_err(),
            ];
            for error in errors {
                assert!(
                    matches!(error, HttpError::AddressRefused { reason, .. } if reason == expected),
                    "{error:?}"
                );
                let rendered = format!("{error} {error:?}");
                assert!(!rendered.contains("SENTINEL"), "{rendered}");
            }
        }
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn http_is_allowed_only_when_written_host_is_permitted() {
        for entries in [&["10.0.0.0/8"][..], &["10.0.0.5"][..]] {
            let policy = host_policy(entries);
            assert_eq!(
                policy.check_request_url(&parse_url("http://10.0.0.5/")),
                Ok(())
            );
            assert_eq!(
                policy.check_request_url(&parse_url("http://internal.example/")),
                Err(AddressRefusal::SchemeNotAllowed)
            );
            assert_eq!(
                policy.check_request_url(&parse_url("https://internal.example/")),
                Ok(())
            );
            let resolver = PolicyResolver::new(
                Arc::new(FakeLookup::new(&[("internal.example", &["10.0.0.5"])])),
                Arc::new(policy),
            );
            assert!(resolve(&resolver, "internal.example").await.is_ok());
        }

        let policy = host_policy(&["internal.example"]);
        assert_eq!(
            policy.check_request_url(&parse_url("http://internal.example/")),
            Ok(())
        );
    }

    #[tokio::test]
    async fn ip_with_port_matches_written_host_only() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let port = server.address().port();
        let other = if port == 65535 { port - 1 } else { port + 1 };
        let lookup = FakeLookup::new(&[("alias.example", &["127.0.0.1"])]);
        let options =
            test_options().with_address_policy(host_policy(&[&format!("127.0.0.1:{port}")]));
        let client = HttpClient::new_with_lookup(&options, Arc::new(lookup.clone()), None).unwrap();

        let url = parse_url(&format!("http://127.0.0.1:{port}/"));
        let response = client.send(client.request(Method::GET, url)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let url = parse_url(&format!("https://127.0.0.1:{other}/"));
        let error = client
            .send(client.request(Method::GET, url))
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                HttpError::AddressRefused {
                    reason: AddressRefusal::NonPublicIp,
                    ..
                }
            ),
            "{error:?}"
        );

        lookup.clear_calls();
        let url = parse_url(&format!("https://alias.example:{port}/"));
        let error = client
            .send(client.request(Method::GET, url))
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                HttpError::AddressRefused {
                    reason: AddressRefusal::NonPublicIp,
                    ..
                }
            ),
            "{error:?}"
        );
        assert_eq!(error.class(), ErrorClass::Permanent);
    }

    #[tokio::test]
    async fn hostname_port_entry_refuses_every_other_port() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let port = server.address().port();
        let other = if port == 80 || port == 65535 {
            port - 1
        } else {
            port + 1
        };
        let lookup = FakeLookup::new(&[("model.lan", &["127.0.0.1"])]);
        let options =
            test_options().with_address_policy(host_policy(&[&format!("model.lan:{port}")]));
        let client = HttpClient::new_with_lookup(&options, Arc::new(lookup.clone()), None).unwrap();

        let url = parse_url(&format!("http://model.lan:{port}/"));
        let response = client.send(client.request(Method::GET, url)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        lookup.clear_calls();

        for url in [
            format!("http://model.lan:{other}/"),
            format!("https://model.lan:{other}/"),
        ] {
            let error = client
                .send(client.request(Method::GET, parse_url(&url)))
                .await
                .unwrap_err();
            assert!(
                matches!(
                    error,
                    HttpError::AddressRefused {
                        reason: AddressRefusal::PortNotAllowed,
                        ..
                    }
                ),
                "{error:?}"
            );
        }
        assert!(lookup.calls().is_empty(), "{:?}", lookup.calls());

        let policy_both =
            host_policy(&[&format!("model.lan:{port}"), &format!("model.lan:{other}")]);
        assert_eq!(
            policy_both.check_request_url(&parse_url(&format!("http://model.lan:{port}/"))),
            Ok(())
        );
        assert_eq!(
            policy_both.check_request_url(&parse_url(&format!("http://model.lan:{other}/"))),
            Ok(())
        );
        let policy_bare = host_policy(&["model.lan"]);
        for port in [port, other, 12345] {
            assert_eq!(
                policy_bare.check_request_url(&parse_url(&format!("http://model.lan:{port}/"))),
                Ok(())
            );
        }
    }

    #[test]
    fn a_public_host_listed_with_a_port_is_refused_on_others() {
        let policy = host_policy(&["api.example:8443"]);
        assert_eq!(
            policy.check_request_url(&parse_url("https://api.example/")),
            Err(AddressRefusal::PortNotAllowed)
        );
        let policy = host_policy(&["api.example:8443", "api.example:443"]);
        assert_eq!(
            policy.check_request_url(&parse_url("https://api.example/")),
            Ok(())
        );
    }

    #[tokio::test]
    async fn a_trailing_dot_does_not_match_an_entry() {
        let lookup = FakeLookup::new(&[
            ("model.lan", &["127.0.0.1"]),
            ("model.lan.", &["127.0.0.1"]),
        ]);
        let options = test_options().with_address_policy(host_policy(&["model.lan:443"]));
        let client = HttpClient::new_with_lookup(&options, Arc::new(lookup), None).unwrap();
        let error = client
            .send(client.request(Method::GET, parse_url("https://model.lan.:444/")))
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                HttpError::AddressRefused {
                    reason: AddressRefusal::NonPublicIp,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    async fn plain_proxy() -> (u16, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hits);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let counter = Arc::clone(&counter);
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                        match stream.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(read) => request.extend_from_slice(&chunk[..read]),
                        }
                    }
                    counter.fetch_add(1, Ordering::SeqCst);
                    let _ = stream
                        .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok")
                        .await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        (port, hits)
    }

    #[tokio::test]
    async fn a_private_proxy_name_needs_an_entry() {
        let (port, hits) = plain_proxy().await;
        let lookup = FakeLookup::new(&[("proxy.lan", &["127.0.0.1"])]);
        let options = test_options()
            .with_address_policy(host_policy(&["origin.example"]))
            .with_system_proxy(true);
        let proxy = reqwest::Proxy::all(format!("http://proxy.lan:{port}")).unwrap();
        let client =
            HttpClient::new_with_lookup(&options, Arc::new(lookup.clone()), Some(proxy.clone()))
                .unwrap();
        let error = client
            .send(client.request(Method::GET, parse_url("http://origin.example/")))
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                HttpError::AddressRefused {
                    reason: AddressRefusal::NonPublicIp,
                    ..
                }
            ),
            "{error:?}"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        let options = test_options()
            .with_address_policy(host_policy(&[
                "origin.example",
                &format!("proxy.lan:{port}"),
            ]))
            .with_system_proxy(true);
        let client = HttpClient::new_with_lookup(&options, Arc::new(lookup), Some(proxy)).unwrap();
        let response = client
            .send(client.request(Method::GET, parse_url("http://origin.example/")))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_proxy_set_by_ip_address_needs_no_entry() {
        let (port, hits) = plain_proxy().await;
        let lookup = FakeLookup::new(&[]);
        let options = test_options()
            .with_address_policy(host_policy(&["origin.example"]))
            .with_system_proxy(true);
        let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{port}")).unwrap();
        let client =
            HttpClient::new_with_lookup(&options, Arc::new(lookup.clone()), Some(proxy)).unwrap();
        let response = client
            .send(client.request(Method::GET, parse_url("http://origin.example/")))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(lookup.calls().is_empty(), "{:?}", lookup.calls());

        let error = client
            .send(client.request(
                Method::GET,
                parse_url(&format!("https://127.0.0.1:{port}/")),
            ))
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                HttpError::AddressRefused {
                    reason: AddressRefusal::NonPublicIp,
                    ..
                }
            ),
            "{error:?}"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn mixed_public_and_private_dns_is_refused() {
        let lookup = FakeLookup::new(&[("dual.example", &["93.184.216.34", "127.0.0.1"])]);
        let options = test_options().with_address_policy(AddressPolicy::default());
        let client = HttpClient::new_with_lookup(&options, Arc::new(lookup), None).unwrap();
        let error = client
            .send(client.request(Method::GET, parse_url("https://dual.example/")))
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                HttpError::AddressRefused {
                    reason: AddressRefusal::NonPublicIp,
                    ..
                }
            ),
            "{error:?}"
        );
        assert_eq!(error.class(), ErrorClass::Permanent);
    }

    const DAY: Duration = Duration::from_hours(24);

    fn cert_params(common_name: &str, subject_alt_names: &[&str]) -> CertificateParams {
        let names: Vec<String> = subject_alt_names.iter().map(ToString::to_string).collect();
        let mut params = CertificateParams::new(names).unwrap();
        params
            .distinguished_name
            .push(DnType::CommonName, common_name);
        params.not_before = (SystemTime::now() - DAY).into();
        params.not_after = (SystemTime::now() + 30 * DAY).into();
        params
    }

    async fn serve_tls(name: &str) -> (u16, PathBuf, TempDir) {
        let mut ca_params = cert_params("axon test CA", &[]);
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca_params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let ca = CertifiedIssuer::self_signed(ca_params, KeyPair::generate().unwrap()).unwrap();

        let mut leaf_params = cert_params(name, &[name]);
        leaf_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let leaf_key = KeyPair::generate().unwrap();
        let leaf = leaf_params.signed_by(&leaf_key, &ca).unwrap();

        let dir = TempDir::new().unwrap();
        let ca_file = dir.path().join("ca.pem");
        std::fs::write(&ca_file, ca.pem()).unwrap();

        let config = ServerConfig::builder_with_provider(crypto_provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![leaf.der().clone()],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der())),
            )
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    let Ok(mut tls) = acceptor.accept(stream).await else {
                        return;
                    };
                    let mut request = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                        match tls.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(read) => request.extend_from_slice(&chunk[..read]),
                        }
                    }
                    let _ = tls
                        .write_all(
                            b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok",
                        )
                        .await;
                    let _ = tls.shutdown().await;
                });
            }
        });
        (port, ca_file, dir)
    }

    #[tokio::test]
    async fn dns_rebinding_is_refused_on_reconnect() {
        let resolver = PolicyResolver::new(
            Arc::new(ScriptedLookup::new(&[&["93.184.216.34"], &["127.0.0.1"]])),
            Arc::new(AddressPolicy::default()),
        );
        assert!(resolve(&resolver, "rebind.example").await.is_ok());
        assert_eq!(
            resolve(&resolver, "rebind.example").await,
            Err(Some(AddressRefusal::NonPublicIp))
        );

        let (port, ca_file, _dir) = serve_tls("rebind.example").await;
        let lookup = ScriptedLookup::new(&[&["127.0.0.1"], &["10.0.0.99"]]);
        let mut options = test_options().with_address_policy(host_policy(&["127.0.0.1"]));
        options.extra_ca_files = vec![ca_file];
        let client = HttpClient::new_with_lookup(&options, Arc::new(lookup), None).unwrap();
        let url = parse_url(&format!("https://rebind.example:{port}/"));
        let response = client
            .send(client.request(Method::GET, url.clone()))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let error = client
            .send(client.request(Method::GET, url))
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                HttpError::AddressRefused {
                    reason: AddressRefusal::NonPublicIp,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn redirects_stay_on_same_origin_and_never_reach_loopback() {
        let first = MockServer::start().await;
        let second = MockServer::start().await;
        let port = first.address().port();
        let options =
            test_options().with_address_policy(host_policy(&[&format!("127.0.0.1:{port}")]));
        let client = HttpClient::new(&options).unwrap();

        Mock::given(method("GET"))
            .and(path("/redir"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("location", format!("{}/secret", second.uri())),
            )
            .mount(&first)
            .await;
        Mock::given(method("GET"))
            .and(path("/same"))
            .respond_with(ResponseTemplate::new(302).insert_header("location", "/target"))
            .mount(&first)
            .await;
        Mock::given(method("GET"))
            .and(path("/target"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&first)
            .await;
        Mock::given(method("GET"))
            .and(path("/secret"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&second)
            .await;

        let response = client
            .send(client.request(Method::GET, parse_url(&format!("{}/redir", first.uri()))))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FOUND);
        assert!(second.received_requests().await.unwrap().is_empty());

        let response = client
            .send(client.request(Method::GET, parse_url(&format!("{}/same", first.uri()))))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[test]
    fn address_policy_disables_system_proxy_by_default() {
        let options = HttpOptions::new(RootSource::Native, "axon-test")
            .with_address_policy(AddressPolicy::default());
        assert!(!options.system_proxy);
        assert!(options.address_policy.is_some());
        assert!(options.with_system_proxy(true).system_proxy);
    }
}
