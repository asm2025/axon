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
