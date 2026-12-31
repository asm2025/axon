//! Opt-in retry with exponential backoff and full jitter.

use std::time::{Duration, SystemTime};

use tokio::time::{Instant, sleep};
use tracing::warn;

use crate::client::{build, request_span};
use crate::error::{retry_after, status_class};
use crate::redact::prepare;
use crate::stream::deadline_after;
use crate::{ErrorClass, HttpClient, HttpError, Method, RequestBuilder, Response, redact_url};

/// How often `HttpClient::send_with_retry` sends a request, and how long it waits in between.
#[derive(Clone, Debug)]
pub struct RetryPolicy {
    /// The most times the request is sent, the first one included; below 1 counts as 1.
    pub max_attempts: u32,
    /// The longest wait before the second attempt; it doubles with every further attempt.
    pub base_delay: Duration,
    /// The longest wait before any attempt, and the longest `Retry-After` that is waited out.
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    /// 3 attempts, a base delay of 200 ms and a maximum delay of 5 s.
    fn default() -> Self {
        Self {
            max_attempts: 3,
            base_delay: Duration::from_millis(200),
            max_delay: Duration::from_secs(5),
        }
    }
}

impl HttpClient {
    /// Sends `request` as `send` does, and sends it again, up to `policy.max_attempts` times in all,
    /// while the response is a 408, 429, 500, 502, 503 or 504 or no response arrives for a reason
    /// that may pass. All attempts carry the same `x-request-id`. A request whose body cannot be
    /// cloned is sent once.
    ///
    /// The wait before the next attempt is the response's `Retry-After`, or without one a random
    /// time below an exponentially growing cap. A `Retry-After` above `policy.max_delay` ends the
    /// retrying, and that response is returned.
    ///
    /// # Errors
    ///
    /// Returns `HttpError::RetryNotAllowed`, without sending anything, for a method other than `GET`,
    /// `HEAD`, `OPTIONS`, `TRACE`, `PUT` and `DELETE`; otherwise the errors of `send`, from the last
    /// attempt.
    pub async fn send_with_retry(
        &self,
        request: RequestBuilder,
        policy: &RetryPolicy,
    ) -> Result<Response, HttpError> {
        let mut request = build(request)?;
        self.apply_default_timeout(&mut request);
        if !is_idempotent(request.method()) {
            return Err(HttpError::RetryNotAllowed {
                method: request.method().clone(),
            });
        }
        let request_id = prepare(&mut request);
        let span = request_span(&request, &request_id);
        // The warnings repeat these: the span is a `debug` one, which a subscriber may filter out.
        let url = redact_url(request.url());
        let mut attempt = 1;
        loop {
            // The last attempt, and a request that cannot be copied, send the original.
            let copy = (attempt < policy.max_attempts)
                .then(|| request.try_clone())
                .flatten();
            let deadline = request
                .timeout()
                .map(|timeout| deadline_after(Instant::now(), *timeout));
            let Some(copy) = copy else {
                return self.execute(request, &span, attempt, deadline).await;
            };
            let outcome = self.execute(copy, &span, attempt, deadline).await;
            let Some(delay) = retry_delay(&outcome, policy, attempt) else {
                return outcome;
            };
            match &outcome {
                Ok(response) => {
                    let status = response.status().as_u16();
                    warn!(parent: &span, attempt, status, ?delay, %url, %request_id, "retrying");
                }
                Err(error) => {
                    let class = error.class();
                    warn!(parent: &span, attempt, ?class, ?delay, %url, %request_id, "retrying");
                }
            }
            // Frees the connection of the response before the wait.
            drop(outcome);
            sleep(delay).await;
            attempt += 1;
        }
    }
}

/// Whether sending a request with `method` twice has the effect of sending it once.
fn is_idempotent(method: &Method) -> bool {
    matches!(
        *method,
        Method::GET | Method::HEAD | Method::OPTIONS | Method::TRACE | Method::PUT | Method::DELETE
    )
}

/// How long to wait before sending again after attempt number `attempt` ended in `outcome`, or
/// `None` when `outcome` is final.
fn retry_delay(
    outcome: &Result<Response, HttpError>,
    policy: &RetryPolicy,
    attempt: u32,
) -> Option<Duration> {
    let (class, asked) = match outcome {
        Ok(response) => {
            let asked = retry_after(response, SystemTime::now());
            (status_class(response.status(), asked), asked)
        }
        Err(error) => (error.class(), None),
    };
    if class == ErrorClass::Permanent {
        return None;
    }
    match asked {
        Some(wait) => (wait <= policy.max_delay).then_some(wait),
        None => Some(full_jitter(backoff_cap(policy, attempt))),
    }
}

/// The longest wait after attempt number `attempt`, counted from 1:
/// `base_delay * 2^(attempt - 1)`, at most `max_delay`.
pub(crate) fn backoff_cap(policy: &RetryPolicy, attempt: u32) -> Duration {
    let factor = 2_u32.saturating_pow(attempt.saturating_sub(1));
    policy
        .base_delay
        .saturating_mul(factor)
        .min(policy.max_delay)
}

/// A random wait, uniform in `[0, cap]`.
pub(crate) fn full_jitter(cap: Duration) -> Duration {
    let nanos = u64::try_from(cap.as_nanos()).unwrap_or(u64::MAX);
    Duration::from_nanos(rand::random_range(0..=nanos))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn backoff_cap_doubles_and_saturates() {
        let policy = RetryPolicy {
            max_attempts: 3,
            base_delay: Duration::from_millis(100),
            max_delay: Duration::from_secs(1),
        };
        let caps: Vec<_> = (1..=5)
            .map(|attempt| backoff_cap(&policy, attempt).as_millis())
            .collect();
        assert_eq!(caps, [100, 200, 400, 800, 1000]);
        assert_eq!(backoff_cap(&policy, 200), Duration::from_secs(1));
    }

    #[test]
    fn full_jitter_stays_within_the_cap() {
        let cap = Duration::from_millis(50);
        let draws: Vec<_> = (0..1000).map(|_| full_jitter(cap)).collect();
        assert!(draws.iter().all(|draw| *draw <= cap));
        assert!(draws.iter().any(|draw| *draw != draws[0]));
        assert_eq!(full_jitter(Duration::ZERO), Duration::ZERO);
    }
}
