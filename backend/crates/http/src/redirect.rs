//! Which redirects the client follows.

use reqwest::redirect::Policy;

use crate::Url;

/// The most redirects one request follows.
const MAX_REDIRECTS: usize = 5;

/// Follows up to `MAX_REDIRECTS` redirects that stay on the origin of the first URL, and returns any
/// other 3xx response to the caller, so no request reaches another origin.
pub(crate) fn same_origin_policy() -> Policy {
    Policy::custom(|attempt| {
        // `previous` starts with the first URL, so its length counts this redirect too.
        let follow = attempt.previous().len() <= MAX_REDIRECTS
            && attempt
                .previous()
                .first()
                .is_some_and(|first| same_origin(first, attempt.url()));
        if follow {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

fn same_origin(first: &Url, next: &Url) -> bool {
    first.scheme() == next.scheme()
        && first.host_str() == next.host_str()
        && first.port_or_known_default() == next.port_or_known_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_origin_compares_scheme_host_and_port() {
        for (first, next, same) in [
            ("https://h.example/a", "https://h.example/b?c=d#e", true),
            ("https://h.example/", "https://h.example:443/", true),
            ("http://h.example:80/", "http://h.example/", true),
            ("https://h.example/", "https://H.EXAMPLE/", true),
            ("https://h.example/", "https://u@h.example/", true),
            ("https://h.example/", "http://h.example/", false),
            ("http://h.example/", "https://h.example/", false),
            ("https://h.example:8443/", "http://h.example:8443/", false),
            ("https://h.example/", "https://other.example/", false),
            ("https://h.example/", "https://sub.h.example/", false),
            ("https://h.example/", "https://h.example:8443/", false),
            ("http://127.0.0.1:1000/", "http://127.0.0.1:1001/", false),
        ] {
            let urls = [first, next].map(|url| Url::parse(url).unwrap());
            assert_eq!(same_origin(&urls[0], &urls[1]), same, "{first} {next}");
        }
    }
}
