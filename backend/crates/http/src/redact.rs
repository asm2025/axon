//! Keeping secrets out of URLs and headers that reach errors and logs.

use std::fmt;

use uuid::Uuid;

use crate::header::{AUTHORIZATION, COOKIE, Entry, HeaderName, HeaderValue, PROXY_AUTHORIZATION};
use crate::{Request, Url};

const REDACTED: &str = "[REDACTED]";

/// The query parameters whose values are secrets, compared ignoring ASCII case.
const SECRET_PARAMETERS: &[&str] = &[
    "access_token",
    "refresh_token",
    "id_token",
    "token",
    "code",
    "key",
    "api_key",
    "apikey",
    "client_secret",
    "password",
    "sig",
    "signature",
    "x-amz-signature",
    "x-amz-security-token",
    "x-amz-credential",
    "client_assertion",
    "assertion",
    "code_verifier",
    "device_code",
    "subject_token",
    "actor_token",
    "sslpassword",
    "pwd",
    "secret",
];

const X_API_KEY: HeaderName = HeaderName::from_static("x-api-key");
const X_REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// The text of a URL without its secrets, safe to log and to put in an error message.
#[derive(Clone, PartialEq, Eq)]
pub struct RedactedUrl(String);

impl fmt::Display for RedactedUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for RedactedUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// `url` with any userinfo and the value of every secret query parameter replaced by `[REDACTED]`,
/// and without its fragment.
#[must_use]
pub fn redact_url(url: &Url) -> RedactedUrl {
    // The result is built as text: a `Url` setter would percent-encode the brackets. In a
    // serialized URL the first `#` starts the fragment, the first `?` before it starts the query,
    // and userinfo ends at the first `@` after `://`, because it percent-encodes its own.
    let text = url.as_str();
    let text = text.split_once('#').map_or(text, |(before, _)| before);
    let (base, query) = match text.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (text, None),
    };

    let has_userinfo = !url.username().is_empty() || url.password().is_some();
    let mut redacted = match base.split_once("://") {
        Some((scheme, rest)) if has_userinfo => {
            let host = rest.split_once('@').map_or(rest, |(_, host)| host);
            format!("{scheme}://{REDACTED}@{host}")
        }
        _ => base.to_owned(),
    };

    if let Some(query) = query {
        redacted.push('?');
        // `query_pairs` decodes each name as a server would, and skips empty segments.
        let mut names = url.query_pairs().map(|(name, _)| name);
        for (index, segment) in query.split('&').enumerate() {
            if index > 0 {
                redacted.push('&');
            }
            let name = if segment.is_empty() {
                None
            } else {
                names.next()
            };
            let secret = name.is_some_and(|name| {
                SECRET_PARAMETERS
                    .iter()
                    .any(|secret| name.eq_ignore_ascii_case(secret))
            });
            match segment.split_once('=') {
                Some((raw_name, _)) if secret => {
                    redacted.push_str(raw_name);
                    redacted.push('=');
                    redacted.push_str(REDACTED);
                }
                _ => redacted.push_str(segment),
            }
        }
    }
    RedactedUrl(redacted)
}

/// Makes `request` ready to send and returns its request id: adds an `x-request-id` unless it has
/// one, and marks the credential headers sensitive so their `Debug` does not print them.
pub(crate) fn prepare(request: &mut Request) -> String {
    let headers = request.headers_mut();
    for name in [AUTHORIZATION, PROXY_AUTHORIZATION, X_API_KEY, COOKIE] {
        if let Entry::Occupied(mut entry) = headers.entry(name) {
            for value in entry.iter_mut() {
                value.set_sensitive(true);
            }
        }
    }
    if let Some(id) = headers.get(X_REQUEST_ID) {
        return String::from_utf8_lossy(id.as_bytes()).into_owned();
    }
    let id = Uuid::now_v7().to_string();
    // A hyphenated UUID is always a valid header value.
    if let Ok(value) = HeaderValue::from_str(&id) {
        headers.insert(X_REQUEST_ID, value);
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::test_client;
    use crate::{Method, Url};

    fn redacted(url: &str) -> String {
        redact_url(&Url::parse(url).unwrap()).to_string()
    }

    #[test]
    fn redact_url_hides_credentials_and_token_parameters() {
        assert_eq!(
            redacted("https://user:pw@h.example/p?access_token=a&Key=b&page=2#frag"),
            "https://[REDACTED]@h.example/p?access_token=[REDACTED]&Key=[REDACTED]&page=2"
        );
        assert_eq!(
            redacted("https://h.example:8443/p/q"),
            "https://h.example:8443/p/q"
        );
    }

    #[test]
    fn redact_url_handles_partial_credentials_and_encoded_names() {
        assert_eq!(
            redacted("https://user@h.example/"),
            "https://[REDACTED]@h.example/"
        );
        assert_eq!(
            redacted("https://:pw@h.example/"),
            "https://[REDACTED]@h.example/"
        );
        assert_eq!(
            redacted("https://h.example/?&access%5Ftoken=a&&code&sig=b=c&monkey=d"),
            "https://h.example/?&access%5Ftoken=[REDACTED]&&code&sig=[REDACTED]&monkey=d"
        );
        let url = Url::parse("https://h.example/?token=a").unwrap();
        assert_eq!(
            format!("{:?}", redact_url(&url)),
            "https://h.example/?token=[REDACTED]"
        );
    }

    #[test]
    fn redact_url_hides_signed_url_and_oauth_parameters() {
        for name in [
            "x-amz-signature",
            "X-Amz-Security-Token",
            "X-Amz-Credential",
            "client_assertion",
            "assertion",
            "code_verifier",
            "device_code",
            "subject_token",
            "actor_token",
            "sslpassword",
            "pwd",
            "secret",
        ] {
            assert_eq!(
                redacted(&format!("https://h.example/?{name}=SENTINEL&page=2")),
                format!("https://h.example/?{name}=[REDACTED]&page=2")
            );
        }
    }

    #[test]
    fn prepare_adds_a_v7_request_id_and_hides_credential_headers() {
        let client = test_client().unwrap();
        let url = Url::parse("https://h.example/").unwrap();
        let mut request = client
            .request(Method::GET, url.clone())
            .header("authorization", "Bearer SENTINEL-A")
            .header("x-api-key", "SENTINEL-B")
            .header("cookie", "s=SENTINEL-C")
            .header("proxy-authorization", "Basic SENTINEL-D")
            .header("cookie", "t=SENTINEL-E")
            .build()
            .unwrap();
        let id = prepare(&mut request);
        assert_eq!(request.headers()["x-request-id"], id.as_str());
        assert_eq!(uuid::Uuid::parse_str(&id).unwrap().get_version_num(), 7);
        let debug = format!("{request:?}");
        assert!(!debug.contains("SENTINEL"), "{debug}");

        let mut request = client
            .request(Method::GET, url)
            .header("x-request-id", "abc")
            .build()
            .unwrap();
        assert_eq!(prepare(&mut request), "abc");
        let ids: Vec<_> = request.headers().get_all("x-request-id").iter().collect();
        assert_eq!(ids, ["abc"]);
    }
}
