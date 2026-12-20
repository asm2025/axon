//! The device authorization grant (RFC 8628).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use axon_http::Url;
use serde::Deserialize;

use crate::client::decode;
use crate::error::ClientError;
use crate::url_rule::check_url;

use super::{OidcClient, TokenSet, error_response};

/// The device grant's `grant_type`.
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// The poll interval when the authorization answer names none (RFC 8628 section 3.2).
const DEFAULT_INTERVAL: Duration = Duration::from_secs(5);

/// What `slow_down` adds to the interval for every later sleep (RFC 8628 section 3.5).
const SLOW_DOWN_STEP: Duration = Duration::from_secs(5);

/// A sleep the device flow waits with. The default is `tokio::time::sleep`.
pub(crate) type Sleep =
    Arc<dyn Fn(Duration) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// The code the user approves at the verification page.
#[derive(Clone, Debug)]
pub struct DeviceCode {
    /// The code the user types or compares at the verification page.
    pub user_code: String,
    /// The page the user opens.
    pub verification_uri: Url,
    /// The page with the user code already filled in, when the provider offers one.
    pub verification_uri_complete: Option<Url>,
    /// How long the device code stays valid.
    pub expires_in: Duration,
}

/// The default sleep of the device flow.
pub(crate) fn default_sleep() -> Sleep {
    Arc::new(
        |duration: Duration| -> Pin<Box<dyn Future<Output = ()> + Send>> {
            Box::pin(tokio::time::sleep(duration))
        },
    )
}

/// The device authorization answer (RFC 8628 section 3.2).
#[derive(Deserialize)]
struct DeviceAuthorization {
    device_code: String,
    user_code: String,
    verification_uri: Url,
    #[serde(default)]
    verification_uri_complete: Option<Url>,
    expires_in: u64,
    #[serde(default)]
    interval: Option<u64>,
}

impl OidcClient {
    /// Runs the device authorization grant: posts the device authorization form, hands `on_code`
    /// the code to show the user, and polls the token endpoint until the user approves, denies or
    /// the code expires.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::MissingEndpoint`] when discovery named no
    /// `device_authorization_endpoint`, [`ClientError::InsecureUrl`] when the verification URI
    /// fails [`check_url`], [`ClientError::DeviceDenied`] or [`ClientError::DeviceExpired`] when
    /// the provider answers `access_denied` or `expired_token` or the code's lifetime elapses,
    /// [`ClientError::OAuth`] for any other OAuth error, and the errors of sending the requests
    /// or decoding their bodies.
    pub async fn device(
        &self,
        on_code: impl FnOnce(&DeviceCode) + Send,
    ) -> Result<TokenSet, ClientError> {
        let endpoint =
            self.device_authorization_endpoint
                .clone()
                .ok_or(ClientError::MissingEndpoint {
                    name: "device_authorization_endpoint",
                })?;
        let response = self
            .post_form(
                endpoint,
                &[
                    ("client_id", self.client_id.as_str()),
                    ("scope", self.scope.as_str()),
                ],
            )
            .await?;
        if !response.status().is_success() {
            return Err(error_response(response).await);
        }
        let answer: DeviceAuthorization = decode(response).await?;

        check_url(&answer.verification_uri)?;
        if let Some(complete) = &answer.verification_uri_complete {
            // The complete URI carries the user code in its query, which `check_url` refuses
            // because a base URL's query would be dropped when a path is joined to it. Its
            // scheme, host, credentials and fragment meet the same rule.
            let mut plain = complete.clone();
            plain.set_query(None);
            check_url(&plain)?;
        }
        let DeviceAuthorization {
            device_code,
            user_code,
            verification_uri,
            verification_uri_complete,
            expires_in,
            interval,
        } = answer;
        let expires_in = Duration::from_secs(expires_in);
        on_code(&DeviceCode {
            user_code,
            verification_uri,
            verification_uri_complete,
            expires_in,
        });

        let mut interval = interval.map_or(DEFAULT_INTERVAL, Duration::from_secs);
        let mut waited = Duration::ZERO;
        loop {
            (self.sleep)(interval).await;
            waited = waited.saturating_add(interval);
            if waited >= expires_in {
                return Err(ClientError::DeviceExpired);
            }
            let poll = self
                .token_request(&[
                    ("grant_type", DEVICE_GRANT),
                    ("device_code", device_code.as_str()),
                    ("client_id", self.client_id.as_str()),
                ])
                .await;
            match poll {
                Ok(tokens) => return Ok(tokens),
                Err(ClientError::OAuth(error)) => match error.code.as_str() {
                    "authorization_pending" => {}
                    "slow_down" => interval = interval.saturating_add(SLOW_DOWN_STEP),
                    "access_denied" => return Err(ClientError::DeviceDenied),
                    "expired_token" => return Err(ClientError::DeviceExpired),
                    _ => return Err(ClientError::OAuth(error)),
                },
                Err(error) => return Err(error),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use axon_api::testkit::TestIssuer;
    use axon_http::testkit::{bridge_log_records, capture_logs_at};
    use serde_json::json;
    use tracing::Level;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::super::test_support::{
        client_for, device_authorization_body, mount_device_authorization, mount_discovery,
        mount_token_response, no_sleep, recording_sleep, sleeps, tokens_body,
    };
    use crate::error::ClientError;

    #[tokio::test]
    async fn device_flow_ends_in_tokens() {
        let issuer = TestIssuer::start().await.unwrap();
        let base = issuer.issuer();
        let (sleep, slept) = recording_sleep();
        let client = client_for(&base).await.with_sleep(sleep);

        let tokens = client
            .device(|code| {
                assert!(issuer.approve_device(&code.user_code, "alice"));
                assert_eq!(code.verification_uri.as_str(), format!("{base}/device"));
            })
            .await
            .unwrap();

        assert!(tokens.refresh_token.is_some());
        assert_eq!(tokens.issuer, base);
        assert_eq!(tokens.expires_in, Some(Duration::from_secs(300)));
        assert_eq!(sleeps(&slept), [Duration::from_secs(1)]);
    }

    #[tokio::test]
    async fn slow_down_adds_five_seconds() {
        let issuer = TestIssuer::start().await.unwrap();
        let base = issuer.issuer();
        issuer.slow_down_next(2);
        let (sleep, slept) = recording_sleep();
        let client = client_for(&base).await.with_sleep(sleep);

        let tokens = client
            .device(|code| {
                assert!(issuer.approve_device(&code.user_code, "alice"));
            })
            .await
            .unwrap();

        assert!(tokens.refresh_token.is_some());
        assert_eq!(
            sleeps(&slept),
            [
                Duration::from_secs(1),
                Duration::from_secs(6),
                Duration::from_secs(11)
            ]
        );
    }

    #[tokio::test]
    async fn pending_polls_until_approved() {
        let server = MockServer::start().await;
        let base = server.uri();
        mount_discovery(&server).await;
        mount_device_authorization(
            &server,
            &device_authorization_body(&base, "pending-code", "USERCODE", 600, 1),
        )
        .await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(400).set_body_json(json!({"error": "authorization_pending"})),
            )
            .up_to_n_times(2)
            .expect(2)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(tokens_body("access", "refresh")),
            )
            .expect(1)
            .mount(&server)
            .await;

        let client = client_for(&base).await.with_sleep(no_sleep());
        let tokens = client.device(|_| {}).await.unwrap();

        assert_eq!(tokens.issuer, base);
        assert!(tokens.refresh_token.is_some());
        server.verify().await;
        let polls = server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter(|request| request.url.path() == "/token")
            .count();
        assert_eq!(polls, 3);
    }

    #[tokio::test]
    async fn access_denied_and_expiry() {
        let server = MockServer::start().await;
        let base = server.uri();

        // access_denied
        mount_discovery(&server).await;
        mount_device_authorization(
            &server,
            &device_authorization_body(&base, "dc", "USER", 600, 1),
        )
        .await;
        mount_token_response(&server, 400, json!({"error": "access_denied"})).await;
        let client = client_for(&base).await.with_sleep(no_sleep());
        let Err(error) = client.device(|_| {}).await else {
            panic!("access_denied ended in tokens");
        };
        assert!(matches!(error, ClientError::DeviceDenied), "{error:?}");

        // expired_token
        server.reset().await;
        mount_discovery(&server).await;
        mount_device_authorization(
            &server,
            &device_authorization_body(&base, "dc", "USER", 600, 1),
        )
        .await;
        mount_token_response(&server, 400, json!({"error": "expired_token"})).await;
        let client = client_for(&base).await.with_sleep(no_sleep());
        let Err(error) = client.device(|_| {}).await else {
            panic!("expired_token ended in tokens");
        };
        assert!(matches!(error, ClientError::DeviceExpired), "{error:?}");

        // The deadline counts the intervals waited: the second sleep reaches it, so no poll
        // follows.
        server.reset().await;
        mount_discovery(&server).await;
        mount_device_authorization(
            &server,
            &device_authorization_body(&base, "dc", "USER", 3, 2),
        )
        .await;
        mount_token_response(&server, 400, json!({"error": "authorization_pending"})).await;
        let (sleep, slept) = recording_sleep();
        let client = client_for(&base).await.with_sleep(sleep);
        let Err(error) = client.device(|_| {}).await else {
            panic!("an endless pending ended in tokens");
        };
        assert!(matches!(error, ClientError::DeviceExpired), "{error:?}");
        assert_eq!(
            sleeps(&slept),
            [Duration::from_secs(2), Duration::from_secs(2)]
        );
        let polls = server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter(|request| request.url.path() == "/token")
            .count();
        assert_eq!(polls, 1);
    }

    #[tokio::test]
    async fn device_refuses_an_insecure_verification_uri() {
        let server = MockServer::start().await;
        let base = server.uri();
        mount_discovery(&server).await;
        mount_device_authorization(
            &server,
            &json!({
                "device_code": "dc",
                "user_code": "USER",
                "verification_uri": "http://idp.example.com/device",
                "expires_in": 600,
                "interval": 1,
            }),
        )
        .await;

        let called = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&called);
        let client = client_for(&base).await.with_sleep(no_sleep());
        let Err(error) = client
            .device(move |_| flag.store(true, Ordering::Relaxed))
            .await
        else {
            panic!("an insecure verification URI was accepted");
        };
        assert!(
            matches!(&error, ClientError::InsecureUrl { .. }),
            "{error:?}"
        );
        assert!(!called.load(Ordering::Relaxed));
        let polls = server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter(|request| request.url.path() == "/token")
            .count();
        assert_eq!(polls, 0);
    }

    #[tokio::test]
    async fn device_refuses_a_missing_device_authorization_endpoint() {
        let server = MockServer::start().await;
        let base = server.uri();
        let document = json!({
            "issuer": &base,
            "token_endpoint": format!("{base}/token"),
        });
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(document))
            .mount(&server)
            .await;

        let called = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&called);
        let client = client_for(&base).await.with_sleep(no_sleep());
        let Err(error) = client
            .device(move |_| flag.store(true, Ordering::Relaxed))
            .await
        else {
            panic!("a missing device authorization endpoint was accepted");
        };
        assert!(
            matches!(
                error,
                ClientError::MissingEndpoint {
                    name: "device_authorization_endpoint"
                }
            ),
            "{error:?}"
        );
        assert!(!called.load(Ordering::Relaxed));
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 1, "{requests:?}");
    }

    #[tokio::test]
    async fn device_refuses_an_insecure_complete_verification_uri() {
        let server = MockServer::start().await;
        let base = server.uri();
        mount_discovery(&server).await;
        mount_device_authorization(
            &server,
            &json!({
                "device_code": "dc",
                "user_code": "USER",
                "verification_uri": format!("{base}/device"),
                "verification_uri_complete": "http://idp.example.com/device?user_code=USER",
                "expires_in": 600,
                "interval": 1,
            }),
        )
        .await;

        let called = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&called);
        let client = client_for(&base).await.with_sleep(no_sleep());
        let Err(error) = client
            .device(move |_| flag.store(true, Ordering::Relaxed))
            .await
        else {
            panic!("an insecure complete verification URI was accepted");
        };
        assert!(
            matches!(&error, ClientError::InsecureUrl { .. }),
            "{error:?}"
        );
        assert!(!called.load(Ordering::Relaxed));
        let polls = server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter(|request| request.url.path() == "/token")
            .count();
        assert_eq!(polls, 0);
    }

    #[tokio::test]
    async fn device_flow_logs_no_secrets() {
        bridge_log_records();
        let server = MockServer::start().await;
        let base = server.uri();
        mount_discovery(&server).await;
        mount_device_authorization(
            &server,
            &device_authorization_body(&base, "device-code-secret", "USERCODE", 600, 1),
        )
        .await;
        mount_token_response(&server, 200, tokens_body("access-secret", "refresh-secret")).await;
        let client = client_for(&base).await.with_sleep(no_sleep());

        let (logs, _guard) = capture_logs_at(Level::TRACE);
        client.device(|_| {}).await.unwrap();

        let text = logs.text();
        for secret in ["device-code-secret", "access-secret", "refresh-secret"] {
            assert!(!text.contains(secret), "{secret} reached the logs: {text}");
        }
    }
}
