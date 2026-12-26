//! The authorization code grant with PKCE (RFC 7636).

use std::fmt;

use aws_lc_rs::constant_time;
use aws_lc_rs::digest::{SHA256, digest};
use axon_http::Url;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use secrecy::{ExposeSecret, SecretString};

use crate::error::ClientError;

use super::{OidcClient, TokenSet};

/// The bytes of the PKCE verifier: 32 bytes encode to 43 base64url characters.
const VERIFIER_BYTES: usize = 32;

/// The bytes of the `state` parameter: 16 bytes encode to 22 base64url characters.
pub(super) const STATE_BYTES: usize = 16;

/// A started authorization code sign-in: the URL to open and the pending code exchange.
pub struct PkceStart {
    /// The authorization URL to open in the caller's browser.
    pub url: Url,
    /// The state that redeems the authorization code the identity provider redirects with.
    pub pending: PkcePending,
}

/// An authorization code sign-in awaiting the identity provider's redirect. Its `Debug` prints
/// neither the verifier nor the state.
#[derive(Clone)]
pub struct PkcePending {
    client: OidcClient,
    /// The redirect URI exactly as the authorization URL carried it.
    redirect_uri: String,
    verifier: SecretString,
    state: SecretString,
}

impl fmt::Debug for PkcePending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PkcePending")
            .field("issuer", &self.client.issuer())
            .field("redirect_uri", &self.redirect_uri)
            .finish_non_exhaustive()
    }
}

impl OidcClient {
    /// Starts an authorization code sign-in with PKCE (RFC 7636): builds the authorization URL
    /// for `redirect_uri` and returns it with the pending exchange.
    ///
    /// `redirect_uri` is not checked by [`check_url`](crate::check_url): on mobile it uses a
    /// private-use scheme, and the identity provider accepts only registered ones.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::MissingEndpoint`] when discovery named no `authorization_endpoint`
    /// and [`ClientError::Random`] when the random source fails.
    pub fn pkce(&self, redirect_uri: &Url) -> Result<PkceStart, ClientError> {
        let mut url = self
            .authorization_endpoint
            .clone()
            .ok_or(ClientError::MissingEndpoint {
                name: "authorization_endpoint",
            })?;
        let verifier = random_base64url::<VERIFIER_BYTES>()?;
        let state = random_base64url::<STATE_BYTES>()?;
        let challenge = s256_challenge(&verifier);
        {
            let mut query = url.query_pairs_mut();
            query
                .append_pair("response_type", "code")
                .append_pair("client_id", &self.client_id)
                .append_pair("redirect_uri", redirect_uri.as_str())
                .append_pair("scope", &self.scope)
                .append_pair("state", &state)
                .append_pair("code_challenge", &challenge)
                .append_pair("code_challenge_method", "S256");
        }
        Ok(PkceStart {
            url,
            pending: PkcePending {
                client: self.clone(),
                redirect_uri: redirect_uri.as_str().to_owned(),
                verifier: SecretString::from(verifier),
                state: SecretString::from(state),
            },
        })
    }
}

impl PkcePending {
    /// Whether `returned` is the state this pending sign-in sent, compared in constant time.
    pub(crate) fn matches_state(&self, returned: &str) -> bool {
        constant_time::verify_slices_are_equal(
            returned.as_bytes(),
            self.state.expose_secret().as_bytes(),
        )
        .is_ok()
    }

    /// Redeems the authorization code for tokens. The pending is consumed, so the code is
    /// exchanged once. A `returned_state` other than the one the authorization URL carried is
    /// refused with [`ClientError::StateMismatch`] before any request is sent.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::StateMismatch`] when `returned_state` does not match, and the
    /// errors of the token request: [`ClientError::OAuth`] when the identity provider answers an
    /// OAuth error or a token type other than `Bearer`, [`ClientError::UnexpectedStatus`] for
    /// any other non-2xx answer, and the errors of sending the request or decoding its body.
    pub async fn exchange(self, code: &str, returned_state: &str) -> Result<TokenSet, ClientError> {
        if !self.matches_state(returned_state) {
            return Err(ClientError::StateMismatch);
        }
        let Self {
            client,
            redirect_uri,
            verifier,
            state: _,
        } = self;
        client
            .token_request(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", redirect_uri.as_str()),
                ("code_verifier", verifier.expose_secret()),
                ("client_id", client.client_id()),
            ])
            .await
    }
}

/// `BYTES` random bytes, base64url without padding.
pub(super) fn random_base64url<const BYTES: usize>() -> Result<String, ClientError> {
    let mut bytes = [0_u8; BYTES];
    aws_lc_rs::rand::fill(&mut bytes).map_err(|_| ClientError::Random)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// The S256 code challenge of `verifier`: base64url without padding of its SHA-256.
fn s256_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use axon_api::testkit::TestIssuer;
    use axon_http::Url;
    use axon_http::testkit::{bridge_log_records, capture_logs_at};
    use secrecy::ExposeSecret;
    use tracing::Level;
    use url::form_urlencoded;
    use wiremock::MockServer;

    use super::super::test_support::{
        client_for, config, device_authorization_body, http, mount_device_authorization,
        mount_discovery, mount_token_response, tokens_body,
    };
    use super::super::{ClientKind, OidcClient};
    use crate::error::ClientError;

    /// The query parameters of `url`, decoded.
    fn query_params(url: &Url) -> BTreeMap<String, String> {
        url.query_pairs()
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect()
    }

    /// An `OidcClient` for the app kind, discovered at `issuer`.
    async fn app_client(issuer: &str) -> OidcClient {
        OidcClient::from_config(&http(), &config(issuer), ClientKind::App)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn authorization_url_has_the_pkce_parameters() {
        let issuer = TestIssuer::start().await.unwrap();
        let base = issuer.issuer();
        let client = client_for(&base).await;
        let redirect = Url::parse("http://127.0.0.1:43210/auth/callback").unwrap();

        let start = client.pkce(&redirect).unwrap();

        let endpoint = format!("{base}/authorize");
        let query = start
            .url
            .query()
            .expect("the authorization URL has a query");
        assert_eq!(
            start
                .url
                .as_str()
                .strip_suffix(query)
                .and_then(|url| url.strip_suffix('?')),
            Some(endpoint.as_str())
        );
        let params = query_params(&start.url);
        let names: Vec<&str> = params.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            [
                "client_id",
                "code_challenge",
                "code_challenge_method",
                "redirect_uri",
                "response_type",
                "scope",
                "state"
            ]
        );
        assert_eq!(params["response_type"], "code");
        assert_eq!(params["client_id"], "axon-test-cli");
        assert_eq!(params["redirect_uri"], redirect.as_str());
        assert_eq!(params["scope"], "openid profile offline_access");
        assert_eq!(params["code_challenge_method"], "S256");
        assert_eq!(params["code_challenge"].len(), 43);
        assert_eq!(params["state"].len(), 22);
    }

    #[tokio::test]
    async fn verifier_and_state_are_fresh() {
        let issuer = TestIssuer::start().await.unwrap();
        let base = issuer.issuer();
        let client = client_for(&base).await;
        let redirect = Url::parse("http://127.0.0.1:43210/auth/callback").unwrap();

        let first = client.pkce(&redirect).unwrap();
        let second = client.pkce(&redirect).unwrap();

        assert_ne!(
            first.pending.verifier.expose_secret(),
            second.pending.verifier.expose_secret()
        );
        assert_ne!(
            first.pending.state.expose_secret(),
            second.pending.state.expose_secret()
        );
        let first_params = query_params(&first.url);
        let second_params = query_params(&second.url);
        assert_ne!(first_params["state"], second_params["state"]);
        assert_ne!(
            first_params["code_challenge"],
            second_params["code_challenge"]
        );
    }

    #[tokio::test]
    async fn the_code_exchanges_once() {
        let issuer = TestIssuer::start().await.unwrap();
        let base = issuer.issuer();
        let client = app_client(&base).await;
        let redirect = Url::parse("http://127.0.0.1:43210/auth/callback").unwrap();
        let start = client.pkce(&redirect).unwrap();
        let params = query_params(&start.url);
        let challenge = params["code_challenge"].clone();
        let state = params["state"].clone();

        let code =
            issuer.authorization_code("alice", "axon-test-app", redirect.as_str(), &challenge);
        let tokens = start.pending.exchange(&code, &state).await.unwrap();

        assert_eq!(tokens.issuer, base);
        assert!(tokens.refresh_token.is_some());
        assert_eq!(tokens.expires_in, Some(Duration::from_secs(300)));
    }

    #[tokio::test]
    async fn a_private_use_redirect_is_accepted() {
        let issuer = TestIssuer::start().await.unwrap();
        let base = issuer.issuer();
        let client = client_for(&base).await;
        let redirect = Url::parse("io.github.asm2025.axon.dev:/auth/callback").unwrap();

        let start = client.pkce(&redirect).unwrap();

        let params = query_params(&start.url);
        assert_eq!(
            params["redirect_uri"],
            "io.github.asm2025.axon.dev:/auth/callback"
        );
    }

    #[tokio::test]
    async fn a_wrong_state_sends_nothing() {
        let server = MockServer::start().await;
        let base = server.uri();
        mount_discovery(&server).await;
        mount_device_authorization(
            &server,
            &device_authorization_body(&base, "device-code", "USERCODE", 600, 1),
        )
        .await;
        mount_token_response(&server, 200, tokens_body("access-secret", "refresh-secret")).await;
        let client = client_for(&base).await;
        let redirect = Url::parse("http://127.0.0.1:43210/auth/callback").unwrap();
        let start = client.pkce(&redirect).unwrap();

        let Err(error) = start.pending.exchange("code-secret", "wrong-state").await else {
            panic!("a wrong state was accepted");
        };
        assert!(matches!(error, ClientError::StateMismatch), "{error:?}");
        assert_eq!(
            error.to_string(),
            "the authorization response does not match this sign-in"
        );

        let requests = server.received_requests().await.unwrap();
        let token_requests = requests
            .iter()
            .filter(|request| request.url.path() == "/token")
            .count();
        assert_eq!(token_requests, 0);
    }

    #[tokio::test]
    async fn a_wrong_verifier_is_invalid_grant() {
        let issuer = TestIssuer::start().await.unwrap();
        let base = issuer.issuer();
        let client = app_client(&base).await;
        let redirect = Url::parse("http://127.0.0.1:43210/auth/callback").unwrap();
        let start = client.pkce(&redirect).unwrap();
        let state = query_params(&start.url)["state"].clone();
        let other_challenge =
            query_params(&client.pkce(&redirect).unwrap().url)["code_challenge"].clone();

        let code = issuer.authorization_code(
            "alice",
            "axon-test-app",
            redirect.as_str(),
            &other_challenge,
        );
        let Err(error) = start.pending.exchange(&code, &state).await else {
            panic!("a code made for another challenge was accepted");
        };
        let ClientError::OAuth(oauth) = &error else {
            panic!("expected an OAuth error, got {error:?}");
        };
        assert_eq!(oauth.code, "invalid_grant");
    }

    #[tokio::test]
    async fn a_missing_authorization_endpoint_is_an_error() {
        let server = MockServer::start().await;
        let base = server.uri();
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path(
                "/.well-known/openid-configuration",
            ))
            .respond_with(
                wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "issuer": base,
                    "token_endpoint": format!("{base}/token"),
                    "device_authorization_endpoint": format!("{base}/device_authorization"),
                })),
            )
            .mount(&server)
            .await;
        let client = client_for(&base).await;
        let redirect = Url::parse("http://127.0.0.1:43210/auth/callback").unwrap();

        let Err(error) = client.pkce(&redirect) else {
            panic!("a missing authorization endpoint was accepted");
        };
        assert!(
            matches!(
                error,
                ClientError::MissingEndpoint {
                    name: "authorization_endpoint"
                }
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn pkce_pending_debug_hides_secrets() {
        let issuer = TestIssuer::start().await.unwrap();
        let base = issuer.issuer();
        let client = client_for(&base).await;
        let redirect = Url::parse("http://127.0.0.1:43210/auth/callback").unwrap();
        let start = client.pkce(&redirect).unwrap();
        let verifier = start.pending.verifier.expose_secret().to_owned();
        let state = start.pending.state.expose_secret().to_owned();

        let debug = format!("{:?}", start.pending);
        assert!(debug.contains("PkcePending"), "{debug}");
        assert!(!debug.contains(&verifier), "{debug}");
        assert!(!debug.contains(&state), "{debug}");
    }

    #[tokio::test]
    async fn pkce_logs_no_secrets() {
        bridge_log_records();
        let server = MockServer::start().await;
        let base = server.uri();
        mount_discovery(&server).await;
        mount_token_response(&server, 200, tokens_body("access-secret", "refresh-secret")).await;
        let client = client_for(&base).await;
        let redirect = Url::parse("http://127.0.0.1:43210/auth/callback").unwrap();
        let first = client.pkce(&redirect).unwrap();
        let state = query_params(&first.url)["state"].clone();
        let second = client.pkce(&redirect).unwrap();
        let second_state = query_params(&second.url)["state"].clone();

        let (logs, _guard) = capture_logs_at(Level::TRACE);
        let tokens = first.pending.exchange("code-secret", &state).await.unwrap();
        assert_eq!(tokens.access_token.expose_secret(), "access-secret");
        assert_eq!(
            tokens
                .refresh_token
                .as_ref()
                .map(ExposeSecret::expose_secret),
            Some("refresh-secret")
        );

        let requests = server.received_requests().await.unwrap();
        let token_request = requests
            .iter()
            .find(|request| request.url.path() == "/token")
            .expect("a token request");
        let form: BTreeMap<String, String> = form_urlencoded::parse(&token_request.body)
            .into_owned()
            .collect();
        let verifier = form.get("code_verifier").expect("the verifier").clone();
        assert_eq!(
            form.get("grant_type").map(String::as_str),
            Some("authorization_code")
        );
        assert_eq!(form.get("code").map(String::as_str), Some("code-secret"));
        assert_eq!(
            form.get("redirect_uri").map(String::as_str),
            Some(redirect.as_str())
        );
        assert_eq!(
            form.get("client_id").map(String::as_str),
            Some("axon-test-cli")
        );

        let text = logs.text();
        for secret in [
            "code-secret",
            verifier.as_str(),
            state.as_str(),
            "access-secret",
            "refresh-secret",
        ] {
            assert!(!text.contains(secret), "{secret} reached the logs: {text}");
        }

        let Err(error) = second
            .pending
            .exchange("code-secret", "returned-state-secret")
            .await
        else {
            panic!("a wrong state was accepted");
        };
        assert!(matches!(error, ClientError::StateMismatch), "{error:?}");
        let display = error.to_string();
        let debug = format!("{error:?}");
        for text in [display.as_str(), debug.as_str()] {
            assert!(!text.contains(&second_state), "{text}");
            assert!(!text.contains("returned-state-secret"), "{text}");
        }
    }
}
