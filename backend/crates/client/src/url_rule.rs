//! Which URLs the client may use, and how it keeps the base URL's path.

use axon_http::{Url, redact_url};
use url::Host;

use crate::error::ClientError;

/// Checks that `url` is one the client may use: `https`, or `http` on a loopback host, without
/// credentials, a query or a fragment.
///
/// `http` is accepted only for the exact host name `localhost` (ASCII case-insensitive) or an IP
/// address that is loopback (`127.0.0.0/8` and `::1`). A name that only looks local, such as
/// `localhost.example.com` or `127.0.0.1.nip.io`, is refused.
///
/// # Errors
///
/// Returns [`ClientError::InsecureUrl`] with the redacted `url` when it does not meet the rule.
pub fn check_url(url: &Url) -> Result<(), ClientError> {
    let scheme_ok = match url.scheme() {
        "https" => url.host().is_some(),
        "http" => url.host().as_ref().is_some_and(is_loopback),
        _ => false,
    };
    let plain = url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    if scheme_ok && plain {
        Ok(())
    } else {
        Err(ClientError::InsecureUrl {
            url: redact_url(url),
        })
    }
}

/// Whether `host` is the exact name `localhost` or a loopback IP address.
fn is_loopback(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(name) => name.eq_ignore_ascii_case("localhost"),
        Host::Ipv4(ip) => ip.is_loopback(),
        Host::Ipv6(ip) => ip.is_loopback(),
    }
}

/// Checks `base` with [`check_url`] and returns it with exactly one trailing `/` on its path.
pub(crate) fn checked_base(mut base: Url) -> Result<Url, ClientError> {
    check_url(&base)?;
    let path = format!("{}/", base.path().trim_end_matches('/'));
    if base.path() != path {
        base.set_path(&path);
    }
    Ok(base)
}

#[cfg(test)]
mod tests {
    use axon_http::Url;

    use super::{check_url, checked_base};
    use crate::error::ClientError;

    #[test]
    fn only_https_or_loopback() {
        for url in [
            "https://host/axon",
            "https://host.example:8443/",
            "https://127.0.0.1/",
            "http://localhost/",
            "http://LOCALHOST:8080",
            "http://127.0.0.1/",
            "http://127.0.0.2",
            "http://[::1]",
        ] {
            let parsed = Url::parse(url).unwrap();
            assert!(check_url(&parsed).is_ok(), "{url}");
        }

        for url in [
            "http://localhost.example.com",
            "http://127.0.0.1.nip.io",
            "http://user:pw@127.0.0.1",
            "ftp://127.0.0.1",
            "http://10.0.0.5",
            "https://host/axon?x=1",
            "https://host/axon#frag",
            "https://user@host/axon",
        ] {
            let parsed = Url::parse(url).unwrap();
            let error = check_url(&parsed).unwrap_err();
            assert!(
                matches!(&error, ClientError::InsecureUrl { .. }),
                "{url}: {error:?}"
            );
            assert!(!error.to_string().contains("pw"), "{url}: {error}");
        }
    }

    #[test]
    fn a_base_keeps_exactly_one_trailing_slash() {
        for (url, expected) in [
            ("https://host", "https://host/"),
            ("https://host/", "https://host/"),
            ("https://host/axon", "https://host/axon/"),
            ("https://host/axon/", "https://host/axon/"),
            ("https://host/axon//", "https://host/axon/"),
        ] {
            let base = checked_base(Url::parse(url).unwrap()).unwrap();
            assert_eq!(base.as_str(), expected, "{url}");
        }
    }
}
