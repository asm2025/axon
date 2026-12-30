//! A per-host outbound rate limiter.

use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use governor::clock::{Clock, DefaultClock};
use governor::middleware::NoOpMiddleware;
use governor::state::keyed::DefaultKeyedStateStore;
use governor::{Quota, RateLimiter};
use tokio::time::Instant;

use crate::{BuildError, Url};

/// How often a host may be called: `quota` requests per `period`, with `burst` immediate slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostRateLimit {
    pub quota: NonZeroU32,
    pub period: Duration,
    pub burst: NonZeroU32,
}

impl HostRateLimit {
    /// `rate` requests per second, with `burst` immediate slots.
    #[must_use]
    pub const fn per_second(rate: NonZeroU32, burst: NonZeroU32) -> Self {
        Self {
            quota: rate,
            period: Duration::from_secs(1),
            burst,
        }
    }

    /// `rate` requests per minute, with `burst` immediate slots.
    #[must_use]
    pub const fn per_minute(rate: NonZeroU32, burst: NonZeroU32) -> Self {
        Self {
            quota: rate,
            period: Duration::from_secs(60),
            burst,
        }
    }
}

/// Waiting for a slot would pass the deadline of the call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SlotTimeout;

type KeyedLimiter<C> =
    RateLimiter<String, DefaultKeyedStateStore<String>, C, NoOpMiddleware<<C as Clock>::Instant>>;

/// A per-host rate limiter running on `C`.
pub(crate) struct HostRateLimiterWithClock<C: Clock> {
    limiter: Arc<KeyedLimiter<C>>,
    calls: Arc<AtomicUsize>,
}

impl<C: Clock> Clone for HostRateLimiterWithClock<C> {
    fn clone(&self) -> Self {
        Self {
            limiter: Arc::clone(&self.limiter),
            calls: Arc::clone(&self.calls),
        }
    }
}

impl<C: Clock + std::fmt::Debug> std::fmt::Debug for HostRateLimiterWithClock<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostRateLimiter")
            .field("calls", &self.calls.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

fn quota_of(limit: HostRateLimit) -> Result<Quota, BuildError> {
    if limit.period.is_zero() {
        return Err(BuildError::InvalidRateLimit);
    }
    let replenish = limit
        .period
        .checked_div(limit.quota.get())
        .ok_or(BuildError::InvalidRateLimit)?;
    if replenish.is_zero() {
        return Err(BuildError::InvalidRateLimit);
    }
    Quota::with_period(replenish)
        .map(|quota| quota.allow_burst(limit.burst))
        .ok_or(BuildError::InvalidRateLimit)
}

impl<C: Clock> HostRateLimiterWithClock<C> {
    pub(crate) fn new_with_clock(limit: HostRateLimit, clock: C) -> Result<Self, BuildError> {
        let quota = quota_of(limit)?;
        let limiter = RateLimiter::new(quota, DefaultKeyedStateStore::default(), clock);
        Ok(Self {
            limiter: Arc::new(limiter),
            calls: Arc::new(AtomicUsize::new(0)),
        })
    }

    pub(crate) fn try_acquire(&self, url: &Url) -> Result<(), Duration> {
        if self
            .calls
            .fetch_add(1, Ordering::Relaxed)
            .is_multiple_of(256)
        {
            self.limiter.retain_recent();
        }
        let key = url.host_str().unwrap_or_default().to_owned();
        match self.limiter.check_key(&key) {
            Ok(()) => Ok(()),
            Err(not_until) => Err(not_until.wait_time_from(self.limiter.clock().now())),
        }
    }
}

/// The per-host rate limiter of `HttpClient`.
pub(crate) type HostRateLimiter = HostRateLimiterWithClock<DefaultClock>;

impl HostRateLimiter {
    pub(crate) fn new(limit: HostRateLimit) -> Result<Self, BuildError> {
        Self::new_with_clock(limit, DefaultClock::default())
    }

    /// Waits for a slot for the host of `url`, or fails at once when the wait would pass
    /// `deadline`.
    pub(crate) async fn acquire(
        &self,
        url: &Url,
        deadline: Option<Instant>,
    ) -> Result<(), SlotTimeout> {
        loop {
            match self.try_acquire(url) {
                Ok(()) => return Ok(()),
                Err(wait) => {
                    if let Some(deadline) = deadline {
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        if wait > remaining {
                            return Err(SlotTimeout);
                        }
                    }
                    tokio::time::sleep(wait).await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::time::Duration;

    use governor::clock::FakeRelativeClock;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::testkit::test_options;
    use crate::{CallTimeouts, ErrorClass, HttpClient, HttpError, Method};

    fn limit(quota: u32, period: Duration, burst: u32) -> HostRateLimit {
        HostRateLimit {
            quota: NonZeroU32::new(quota).unwrap(),
            period,
            burst: NonZeroU32::new(burst).unwrap(),
        }
    }

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn invalid_zero_period_or_sub_nanosecond_interval_is_rejected() {
        let zero_period = HostRateLimit {
            quota: NonZeroU32::new(1).unwrap(),
            period: Duration::ZERO,
            burst: NonZeroU32::new(1).unwrap(),
        };
        assert!(matches!(
            HostRateLimiter::new(zero_period),
            Err(BuildError::InvalidRateLimit)
        ));
        let sub_nanosecond = HostRateLimit {
            quota: NonZeroU32::new(2).unwrap(),
            period: Duration::from_nanos(1),
            burst: NonZeroU32::new(1).unwrap(),
        };
        assert!(matches!(
            HostRateLimiter::new(sub_nanosecond),
            Err(BuildError::InvalidRateLimit)
        ));
    }

    #[test]
    fn burst_refill_and_host_isolation_with_fake_clock() {
        let clock = FakeRelativeClock::default();
        let limiter = HostRateLimiterWithClock::new_with_clock(
            limit(1, Duration::from_secs(1), 2),
            clock.clone(),
        )
        .unwrap();
        let api = url("https://api.example/");
        let upper = url("https://API.EXAMPLE/");
        let other = url("https://other.example/");

        assert_eq!(limiter.try_acquire(&api), Ok(()));
        assert_eq!(limiter.try_acquire(&api), Ok(()));
        let wait = limiter.try_acquire(&api).unwrap_err();
        assert_eq!(wait, Duration::from_secs(1));
        assert_eq!(limiter.try_acquire(&upper), Err(wait));
        assert_eq!(limiter.try_acquire(&other), Ok(()));

        clock.advance(wait);
        assert_eq!(limiter.try_acquire(&api), Ok(()));
    }

    #[tokio::test]
    async fn acquire_fails_at_once_when_the_wait_passes_the_deadline() {
        let limiter = HostRateLimiter::new(limit(1, Duration::from_millis(300), 1)).unwrap();
        let api = url("https://api.example/");
        limiter.acquire(&api, None).await.unwrap();

        let started = Instant::now();
        let result = limiter
            .acquire(&api, Some(Instant::now() + Duration::from_millis(50)))
            .await;
        assert_eq!(result, Err(SlotTimeout));
        assert!(started.elapsed() < Duration::from_millis(100));

        limiter
            .acquire(&api, Some(Instant::now() + Duration::from_secs(2)))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn http_client_applies_per_host_rate_limit() {
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::method("GET"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let mut options = test_options();
        options.request_timeout = Duration::from_secs(5);
        options.host_rate_limit = Some(limit(1, Duration::from_millis(200), 1));
        let client = HttpClient::new(&options).unwrap();
        let target = url(&format!("{}/", server.uri()));
        client
            .send(client.request(Method::GET, target.clone()))
            .await
            .unwrap();
        let started = Instant::now();
        client
            .send(client.request(Method::GET, target))
            .await
            .unwrap();
        assert!(started.elapsed() >= Duration::from_millis(150));
        assert_eq!(server.received_requests().await.unwrap().len(), 2);

        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::method("GET"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let mut options = test_options();
        options.request_timeout = Duration::from_millis(50);
        options.host_rate_limit = Some(limit(1, Duration::from_millis(500), 1));
        let client = HttpClient::new(&options).unwrap();
        let target = url(&format!("{}/", server.uri()));
        client
            .send(client.request(Method::GET, target.clone()))
            .await
            .unwrap();

        let started = Instant::now();
        let request = client.request(Method::GET, target.clone());
        let Err(error) = client
            .send_with_timeouts(
                request,
                CallTimeouts {
                    first_byte: Some(Duration::from_millis(50)),
                    ..Default::default()
                },
            )
            .await
        else {
            panic!("the request was sent");
        };
        assert!(matches!(error, HttpError::Timeout { .. }), "{error:?}");
        assert_eq!(error.class(), ErrorClass::Transient);
        assert!(started.elapsed() < Duration::from_millis(200));

        let error = client
            .send(client.request(Method::GET, target))
            .await
            .unwrap_err();
        assert!(matches!(error, HttpError::Timeout { .. }), "{error:?}");
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}
