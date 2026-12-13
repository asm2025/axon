//! The client address of a request: the peer, or, behind a trusted proxy, the address the proxy
//! forwarded.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use axum::extract::{ConnectInfo, Request, State};
use axum::http::header::HeaderName;
use axum::middleware::Next;
use axum::response::Response;
use ipnet::IpNet;

/// The `X-Forwarded-For` header.
const FORWARDED_FOR: HeaderName = HeaderName::from_static("x-forwarded-for");

/// The address of the client of a request, canonical, set as a request extension by
/// [`resolve_layer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ClientIp(pub IpAddr);

/// The address of a request that does not say where it came from: only an in-process test that
/// forgot `ConnectInfo`, or a layer placed outside [`resolve_layer`] by mistake.
const NOWHERE: IpAddr = IpAddr::V4(Ipv4Addr::UNSPECIFIED);

impl ClientIp {
    /// The client address [`resolve_layer`] set on `request`, or `0.0.0.0` when it set none.
    pub(crate) fn of<B>(request: &axum::http::Request<B>) -> IpAddr {
        request
            .extensions()
            .get::<Self>()
            .map_or(NOWHERE, |client| client.0)
    }
}

/// Where the client is, given the address of the connection and the `X-Forwarded-For` values.
///
/// The peer and every entry are canonicalized first, so an IPv4 proxy seen through a dual-stack
/// listener as `::ffff:10.0.0.2` still matches `10.0.0.0/8`. A peer that is not in `trusted` is the
/// client, whatever the header says. Otherwise the entries (all the values, comma-separated, in
/// header order) are read from the right, skipping trusted addresses; the first untrusted address
/// is the client. An entry may carry a port or brackets (`203.0.113.9:443`, `[2001:db8::1]`,
/// `[2001:db8::1]:443`), as some proxies write it. An entry that does not parse stops the walk and
/// the last trusted hop is the client; when every entry is trusted, the leftmost is.
pub(crate) fn resolve_client_ip(peer: IpAddr, forwarded_for: &[&str], trusted: &[IpNet]) -> IpAddr {
    let is_trusted = |ip: &IpAddr| trusted.iter().any(|network| network.contains(ip));
    let peer = peer.to_canonical();
    if !is_trusted(&peer) {
        return peer;
    }
    let mut client = peer;
    for entry in forwarded_for
        .iter()
        .flat_map(|value| value.split(','))
        .rev()
    {
        let Some(ip) = parse_entry(entry) else {
            return client;
        };
        let ip = ip.to_canonical();
        if !is_trusted(&ip) {
            return ip;
        }
        client = ip;
    }
    client
}

/// The address of an `X-Forwarded-For` entry: a bare address, or one with a port or brackets.
fn parse_entry(entry: &str) -> Option<IpAddr> {
    let entry = entry.trim();
    entry
        .parse::<IpAddr>()
        .ok()
        .or_else(|| entry.parse::<SocketAddr>().ok().map(|socket| socket.ip()))
        .or_else(|| {
            entry
                .strip_prefix('[')
                .and_then(|rest| rest.strip_suffix(']'))
                .and_then(|inner| inner.parse::<Ipv6Addr>().ok())
                .map(IpAddr::V6)
        })
}

/// The key a client is limited by: an IPv4 address as it is, an IPv6 address by its `/64`, since a
/// host usually holds a whole `/64` and could otherwise spread its requests across addresses.
pub(crate) fn rate_key(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let [a, b, c, d, ..] = v6.segments();
            IpAddr::V6([a, b, c, d, 0, 0, 0, 0].into())
        }
        v4 @ IpAddr::V4(_) => v4,
    }
}

/// Sets the [`ClientIp`] extension. A request without `ConnectInfo` (only an in-process test that
/// forgot it) is `0.0.0.0`.
pub(crate) async fn resolve_layer(
    State(trusted): State<Arc<[IpNet]>>,
    mut request: Request,
    next: Next,
) -> Response {
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map_or(NOWHERE, |info| info.0.ip());
    // A value that is not text cannot be an address; it reads as an entry that does not parse.
    let values: Vec<&str> = request
        .headers()
        .get_all(FORWARDED_FOR)
        .iter()
        .map(|value| value.to_str().unwrap_or_default())
        .collect();
    let ip = resolve_client_ip(peer, &values, &trusted);
    request.extensions_mut().insert(ClientIp(ip));
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn net(text: &str) -> IpNet {
        text.parse().unwrap()
    }

    #[test]
    fn client_ip_resolution() {
        let ten = [net("10.0.0.0/8")];
        // (peer, header values, trusted, client)
        let cases: Vec<(&str, Vec<&str>, &[IpNet], &str)> = vec![
            // An untrusted peer is the client, whatever it sends.
            ("192.0.2.1", vec!["203.0.113.9"], &ten, "192.0.2.1"),
            ("192.0.2.1", vec!["203.0.113.9"], &[], "192.0.2.1"),
            ("10.0.0.1", vec!["203.0.113.9"], &ten, "203.0.113.9"),
            (
                "10.0.0.1",
                vec!["198.51.100.7, 10.0.0.2"],
                &ten,
                "198.51.100.7",
            ),
            // No header: the peer.
            ("10.0.0.1", vec![], &ten, "10.0.0.1"),
            // An entry that does not parse stops the walk at the last trusted hop.
            ("10.0.0.1", vec!["garbage, 10.0.0.2"], &ten, "10.0.0.2"),
            ("10.0.0.1", vec!["203.0.113.9, garbage"], &ten, "10.0.0.1"),
            ("10.0.0.1", vec![""], &ten, "10.0.0.1"),
            // Every entry trusted: the leftmost.
            ("10.0.0.1", vec!["10.0.0.3, 10.0.0.2"], &ten, "10.0.0.3"),
            // Two values read as one list.
            (
                "10.0.0.1",
                vec!["198.51.100.7", "10.0.0.2"],
                &ten,
                "198.51.100.7",
            ),
            // A client cannot put itself first: the right-most untrusted entry wins.
            (
                "10.0.0.1",
                vec!["203.0.113.50, 198.51.100.7, 10.0.0.2"],
                &ten,
                "198.51.100.7",
            ),
            // A dual-stack listener shows an IPv4 peer as an IPv4-mapped IPv6 address.
            ("::ffff:10.0.0.1", vec!["203.0.113.9"], &ten, "203.0.113.9"),
            ("10.0.0.1", vec!["::ffff:203.0.113.9"], &ten, "203.0.113.9"),
            (
                "10.0.0.1",
                vec!["203.0.113.9, ::ffff:10.0.0.2"],
                &ten,
                "203.0.113.9",
            ),
            ("::ffff:192.0.2.1", vec!["203.0.113.9"], &ten, "192.0.2.1"),
            // Entries with a port or brackets, as some proxies write them.
            ("10.0.0.1", vec!["203.0.113.9:443"], &ten, "203.0.113.9"),
            ("10.0.0.1", vec!["[2001:db8::9]"], &ten, "2001:db8::9"),
            ("10.0.0.1", vec!["[2001:db8::9]:443"], &ten, "2001:db8::9"),
            (
                "10.0.0.1",
                vec!["198.51.100.7, 10.0.0.2:8080"],
                &ten,
                "198.51.100.7",
            ),
            // Brackets around an IPv4 address, or around nothing, are not an address.
            ("10.0.0.1", vec!["[203.0.113.9]"], &ten, "10.0.0.1"),
            ("10.0.0.1", vec!["[]"], &ten, "10.0.0.1"),
        ];
        for (peer, values, trusted, expected) in cases {
            assert_eq!(
                resolve_client_ip(ip(peer), &values, trusted),
                ip(expected),
                "peer {peer}, header {values:?}"
            );
        }

        // IPv6 peer and entries.
        let proxies = [net("2001:db8:a::/48")];
        assert_eq!(
            resolve_client_ip(
                ip("2001:db8:a::1"),
                &["2001:db8:ffff::9, 2001:db8:a::2"],
                &proxies
            ),
            ip("2001:db8:ffff::9")
        );
        assert_eq!(
            resolve_client_ip(ip("2001:db8:b::1"), &["2001:db8:ffff::9"], &proxies),
            ip("2001:db8:b::1")
        );
        // A bare address in the config is a network of one host.
        assert_eq!(
            resolve_client_ip(ip("10.0.0.1"), &["203.0.113.9"], &[net("10.0.0.1/32")]),
            ip("203.0.113.9")
        );
    }

    #[test]
    fn rate_keys_group_ipv6_by_64() {
        assert_eq!(
            rate_key(ip("2001:db8:1:2::1")),
            rate_key(ip("2001:db8:1:2:ffff::9"))
        );
        assert_ne!(
            rate_key(ip("2001:db8:1:2::1")),
            rate_key(ip("2001:db8:1:3::1"))
        );
        assert_eq!(rate_key(ip("192.0.2.1")), ip("192.0.2.1"));
        assert_ne!(rate_key(ip("192.0.2.1")), rate_key(ip("192.0.2.2")));
        // An IPv4-mapped address is the IPv4 address.
        assert_eq!(rate_key(ip("::ffff:192.0.2.1")), ip("192.0.2.1"));
    }
}
