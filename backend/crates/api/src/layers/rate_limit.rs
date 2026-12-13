//! The rate limits: per client IP, per client IP for what provisions a user, and per user.
//!
//! Each is a `tower_governor` configuration whose period is `60 s / per_minute` and whose burst is
//! `burst`. A refused request is the problem `rate_limited` with a `Retry-After`.

use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axon_config::{RateLimit, RateLimitSettings};
use axon_core::UserId;
use axon_core::wire::ErrorCode;
use axum::body::Body;
use axum::http::{Request, Response};
use axum::response::IntoResponse;
use governor::clock::{Clock, DefaultClock};
use governor::middleware::NoOpMiddleware;
use tower::layer::util::Stack;
use tower::{Layer, Service};
use tower_governor::GovernorLayer;
use tower_governor::errors::GovernorError;
use tower_governor::governor::{GovernorConfig, GovernorConfigBuilder};
use tower_governor::key_extractor::KeyExtractor;

use super::client_ip::{ClientIp, rate_key};
use crate::ApiBuildError;
use crate::error::ApiError;

/// What [`RateLimiters`] builds a configuration with.
type Config<K> = Arc<GovernorConfig<K, NoOpMiddleware>>;

/// A layer that limits by key `K`.
pub(crate) type LimitLayer<K> = GovernorLayer<K, NoOpMiddleware, Body>;

/// The IP limit's key: the client address through [`rate_key`]. A request that carries no
/// [`ClientIp`] (the layer that sets it is missing) shares the key of `0.0.0.0`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ClientIpKey;

impl KeyExtractor for ClientIpKey {
    type Key = IpAddr;

    fn extract<T>(&self, request: &Request<T>) -> Result<Self::Key, GovernorError> {
        Ok(rate_key(client_ip_of(request)))
    }
}

fn client_ip_of<T>(request: &Request<T>) -> IpAddr {
    request
        .extensions()
        .get::<ClientIp>()
        .map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |client| client.0)
}

/// What the user limit counts a request against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum UserLimitKey {
    User(UserId),
    /// A request without a principal (the layer sits outside authentication by mistake), counted
    /// as the client it comes from.
    Client(IpAddr),
}

/// The user limit's key: the user of the request's `Principal`, or the client address when there
/// is none.
#[derive(Clone, Copy, Debug)]
pub(crate) struct UserKey;

impl KeyExtractor for UserKey {
    type Key = UserLimitKey;

    fn extract<T>(&self, request: &Request<T>) -> Result<Self::Key, GovernorError> {
        Ok(request
            .extensions()
            .get::<axon_auth::Principal>()
            .map_or_else(
                || UserLimitKey::Client(rate_key(client_ip_of(request))),
                |principal| UserLimitKey::User(principal.user_id),
            ))
    }
}

/// Marks a request that the provisioning layer let through, so that authentication does not charge
/// the provisioning limit a second time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProvisioningAdmitted;

/// The three limiters of the API. A clone shares the counters.
#[derive(Clone, Debug)]
pub struct RateLimiters {
    ip: Config<ClientIpKey>,
    provisioning: Config<ClientIpKey>,
    user: Config<UserKey>,
}

impl RateLimiters {
    /// The limiters of `settings`.
    ///
    /// # Errors
    ///
    /// [`ApiBuildError::Limiter`] when a limit is too high for its period to be a whole number of
    /// nanoseconds.
    pub(crate) fn new(settings: &RateLimitSettings) -> Result<Self, ApiBuildError> {
        Ok(Self {
            ip: build(&settings.ip, ClientIpKey)?,
            provisioning: build(&settings.provisioning, ClientIpKey)?,
            user: build(&settings.user, UserKey)?,
        })
    }

    /// Forgets the keys whose quota has fully replenished, so a limiter does not keep one entry for
    /// every client it ever saw. The server calls it once a minute.
    pub fn retain_recent(&self) {
        self.ip.limiter().retain_recent();
        self.ip.limiter().shrink_to_fit();
        self.provisioning.limiter().retain_recent();
        self.provisioning.limiter().shrink_to_fit();
        self.user.limiter().retain_recent();
        self.user.limiter().shrink_to_fit();
    }

    /// The IP limit, for every request of a group.
    pub(crate) fn ip_layer(&self) -> LimitLayer<ClientIpKey> {
        layer(&self.ip)
    }

    /// The provisioning limit for a request that provisions a user, which it marks with
    /// [`ProvisioningAdmitted`] when it lets it through.
    pub(crate) fn provisioning_layer(&self) -> Stack<MarkAdmitted, LimitLayer<ClientIpKey>> {
        Stack::new(MarkAdmitted, layer(&self.provisioning))
    }

    /// The user limit, to sit inside authentication.
    pub(crate) fn user_layer(&self) -> LimitLayer<UserKey> {
        layer(&self.user)
    }

    /// Charges the provisioning limit for the client `ip`. The same counters as
    /// [`RateLimiters::provisioning_layer`], for the check that authentication makes when a token
    /// names a subject that has no user yet.
    ///
    /// # Errors
    ///
    /// What the client should wait, by the rule of every refusal (see [`retry_after`]), until the
    /// limit lets `ip` through again.
    pub(crate) fn provisioning_gate(&self, ip: IpAddr) -> Result<(), Duration> {
        self.provisioning
            .limiter()
            .check_key(&rate_key(ip))
            .map_err(|refused| {
                retry_after(
                    refused
                        .wait_time_from(DefaultClock::default().now())
                        .as_secs(),
                )
            })
    }
}

/// What a refusal tells the client to wait: the limiter reports whole seconds, rounded down, so one
/// more makes sure the client does not come back a fraction of a second early. The problem renderer
/// floors it at one second. Every limit of the API (the layers and the gate) answers by this rule.
fn retry_after(whole_seconds: u64) -> Duration {
    Duration::from_secs(whole_seconds.saturating_add(1))
}

fn build<K: KeyExtractor>(limit: &RateLimit, key: K) -> Result<Config<K>, ApiBuildError> {
    GovernorConfigBuilder::default()
        .period(Duration::from_secs(60) / limit.per_minute.get())
        .burst_size(limit.burst.get())
        .key_extractor(key)
        .finish()
        .map(Arc::new)
        .ok_or(ApiBuildError::Limiter)
}

fn layer<K: KeyExtractor>(config: &Config<K>) -> LimitLayer<K> {
    GovernorLayer::new(Arc::clone(config)).error_handler(|error| refused(&error))
}

/// The problem `rate_limited`, with the `Retry-After` of [`retry_after`].
fn refused(error: &GovernorError) -> Response<Body> {
    match error {
        GovernorError::TooManyRequests { wait_time, .. } => ApiError::new(ErrorCode::RateLimited)
            .with_retry_after(retry_after(*wait_time))
            .into_response(),
        GovernorError::UnableToExtractKey | GovernorError::Other { .. } => {
            ApiError::new(ErrorCode::Internal).into_response()
        }
    }
}

/// The layer that inserts [`ProvisioningAdmitted`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct MarkAdmitted;

impl<S> Layer<S> for MarkAdmitted {
    type Service = MarkAdmittedService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        MarkAdmittedService { inner }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct MarkAdmittedService<S> {
    inner: S,
}

impl<S, B> Service<Request<B>> for MarkAdmittedService<S>
where
    S: Service<Request<B>, Error = Infallible>,
{
    type Response = S::Response;
    type Error = Infallible;
    type Future = S::Future;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, mut request: Request<B>) -> Self::Future {
        request.extensions_mut().insert(ProvisioningAdmitted);
        self.inner.call(request)
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use axum::Router;
    use axum::routing::get;
    use http_body_util::BodyExt as _;
    use serde_json::Value;
    use tower::ServiceExt as _;

    use super::*;

    fn limit(per_minute: u32, burst: u32) -> RateLimit {
        RateLimit {
            per_minute: NonZeroU32::new(per_minute).unwrap(),
            burst: NonZeroU32::new(burst).unwrap(),
        }
    }

    fn limiters(ip: u32, provisioning: u32, user: u32) -> RateLimiters {
        RateLimiters::new(&RateLimitSettings {
            ip: limit(60, ip),
            provisioning: limit(6, provisioning),
            user: limit(60, user),
        })
        .unwrap()
    }

    async fn admitted(request: Request<Body>) -> &'static str {
        if request.extensions().get::<ProvisioningAdmitted>().is_some() {
            "admitted"
        } else {
            "plain"
        }
    }

    fn from(ip: &str) -> Request<Body> {
        let mut request = Request::get("/").body(Body::empty()).unwrap();
        request
            .extensions_mut()
            .insert(ClientIp(ip.parse().unwrap()));
        request
    }

    async fn status_of(router: &Router, request: Request<Body>) -> (u16, Response<Body>) {
        let response = router.clone().oneshot(request).await.unwrap();
        (response.status().as_u16(), response)
    }

    #[tokio::test]
    async fn the_provisioning_layer_marks_what_it_admits_and_refuses_the_rest() {
        let limiters = limiters(100, 2, 100);
        let router = Router::new()
            .route("/", get(admitted))
            .layer(limiters.provisioning_layer());

        for _ in 0..2 {
            let (status, response) = status_of(&router, from("192.0.2.1")).await;
            assert_eq!(status, 200);
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert_eq!(&body[..], b"admitted");
        }

        let (status, response) = status_of(&router, from("192.0.2.1")).await;
        assert_eq!(status, 429);
        // 6 a minute is one every 10 s; the wait is just under 10 s, the header says whole seconds.
        let retry: u64 = response.headers()["retry-after"]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!((1..=10).contains(&retry), "{retry}");
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let problem: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(problem["code"], "rate_limited");
        assert_eq!(problem["status"], 429);

        // Another client has a quota of its own.
        let (status, _) = status_of(&router, from("192.0.2.2")).await;
        assert_eq!(status, 200);
    }

    #[tokio::test]
    async fn the_gate_and_the_layer_share_one_quota() {
        let limiters = limiters(100, 2, 100);
        let router = Router::new()
            .route("/", get(admitted))
            .layer(limiters.provisioning_layer());
        let client: IpAddr = "192.0.2.1".parse().unwrap();

        assert_eq!(status_of(&router, from("192.0.2.1")).await.0, 200);
        assert_eq!(limiters.provisioning_gate(client), Ok(()));
        // One every 10 s: the wait is just under that, so the whole seconds rounded down plus one
        // are 10 (11 only at the exact boundary).
        let wait = limiters.provisioning_gate(client).unwrap_err();
        assert!(
            wait >= Duration::from_secs(1) && wait <= Duration::from_secs(11),
            "{wait:?}"
        );
        assert_eq!(status_of(&router, from("192.0.2.1")).await.0, 429);

        // The gate keys an IPv6 client by its /64, like the layer.
        let one: IpAddr = "2001:db8:1:2::1".parse().unwrap();
        let other: IpAddr = "2001:db8:1:2:ffff::9".parse().unwrap();
        assert_eq!(limiters.provisioning_gate(one), Ok(()));
        assert_eq!(limiters.provisioning_gate(other), Ok(()));
        assert!(limiters.provisioning_gate(one).is_err());
    }

    #[tokio::test]
    async fn the_user_limit_counts_each_user_apart() {
        use axon_core::{UserRole, UserStatus};

        let limiters = limiters(100, 100, 1);
        let router = Router::new()
            .route("/", get(admitted))
            .layer(limiters.user_layer());
        let principal = |id: UserId| axon_auth::Principal {
            user_id: id,
            issuer: "https://issuer.test".to_owned(),
            subject: "subject".to_owned(),
            role: UserRole::Member,
            status: UserStatus::Active,
            email: None,
            email_verified: false,
            display_name: "name".to_owned(),
        };
        let request = |principal: Option<axon_auth::Principal>, ip: &str| {
            let mut request = from(ip);
            if let Some(principal) = principal {
                request.extensions_mut().insert(principal);
            }
            request
        };
        let (first, second) = (
            UserId::from_uuid(uuid::Uuid::now_v7()),
            UserId::from_uuid(uuid::Uuid::now_v7()),
        );

        // The user, not the address, is the key.
        assert_eq!(
            status_of(&router, request(Some(principal(first)), "192.0.2.1"))
                .await
                .0,
            200
        );
        assert_eq!(
            status_of(&router, request(Some(principal(first)), "192.0.2.2"))
                .await
                .0,
            429
        );
        assert_eq!(
            status_of(&router, request(Some(principal(second)), "192.0.2.1"))
                .await
                .0,
            200
        );

        // Without a principal the client address is the key.
        assert_eq!(status_of(&router, request(None, "192.0.2.9")).await.0, 200);
        assert_eq!(status_of(&router, request(None, "192.0.2.9")).await.0, 429);
    }

    #[test]
    fn a_refusal_waits_the_whole_seconds_plus_one() {
        // The layers and the gate answer by one rule: the limiter's whole seconds, rounded down,
        // and one more, which the problem renderer shows as `Retry-After`.
        assert_eq!(retry_after(0), Duration::from_secs(1));
        assert_eq!(retry_after(9), Duration::from_secs(10));
        assert_eq!(retry_after(u64::MAX), Duration::from_secs(u64::MAX));
    }

    #[test]
    fn retain_recent_keeps_a_key_that_is_not_replenished() {
        let limiters = limiters(2, 2, 2);
        let client: IpAddr = "192.0.2.1".parse().unwrap();
        assert_eq!(limiters.provisioning_gate(client), Ok(()));
        limiters.retain_recent();
        // Still counted: the quota is not replenished yet.
        assert_eq!(limiters.provisioning_gate(client), Ok(()));
        assert!(limiters.provisioning_gate(client).is_err());
    }

    #[test]
    fn retain_recent_drops_the_replenished_keys_of_every_limiter() {
        // One every millisecond, with a burst of one: a key is replenished a few milliseconds on.
        let limiters = RateLimiters::new(&RateLimitSettings {
            ip: limit(60_000, 1),
            provisioning: limit(60_000, 1),
            user: limit(60_000, 1),
        })
        .unwrap();
        let client: IpAddr = "192.0.2.1".parse().unwrap();
        let user = UserLimitKey::User(UserId::from_uuid(uuid::Uuid::now_v7()));
        assert!(limiters.ip.limiter().check_key(&client).is_ok());
        assert_eq!(limiters.provisioning_gate(client), Ok(()));
        assert!(limiters.user.limiter().check_key(&user).is_ok());
        for len in [
            limiters.ip.limiter().len(),
            limiters.provisioning.limiter().len(),
            limiters.user.limiter().len(),
        ] {
            assert_eq!(len, 1);
        }

        std::thread::sleep(Duration::from_millis(50));
        limiters.retain_recent();

        assert_eq!(limiters.ip.limiter().len(), 0, "ip");
        assert_eq!(limiters.provisioning.limiter().len(), 0, "provisioning");
        assert_eq!(limiters.user.limiter().len(), 0, "user");
    }
}
