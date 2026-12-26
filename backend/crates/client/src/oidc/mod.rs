//! The OIDC client: discovery of the issuer, the token endpoint, the refresh grant, the device
//! authorization grant and the authorization code grant with PKCE.

mod device;
mod pkce;

use std::fmt;
use std::time::Duration;

use aws_lc_rs::constant_time;
use axon_core::wire::{AuthConfig, AuthMode};
use axon_http::header::CONTENT_TYPE;
use axon_http::{HttpClient, HttpError, Method, Response, Url, read_json};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use url::form_urlencoded;

use crate::client::{AxonClient, decode};
use crate::error::{ClientError, OAuthError};
use crate::url_rule::check_url;

pub use crate::error::ClientKind;
pub use device::DeviceCode;
use device::Sleep;
pub use pkce::{PkcePending, PkceStart};

/// The OIDC client of one issuer: its endpoints, the client id and scopes it signs in with, and
/// the sleep the device flow waits with.
#[derive(Clone)]
pub struct OidcClient {
    http: HttpClient,
    /// The issuer, without a trailing `/`.
    issuer: String,
    client_id: String,
    /// The scopes, joined by a space, as the device authorization form carries them.
    scope: String,
    token_endpoint: Url,
    device_authorization_endpoint: Option<Url>,
    authorization_endpoint: Option<Url>,
    revocation_endpoint: Option<Url>,
    end_session_endpoint: Option<Url>,
    sleep: Sleep,
}

/// How an attempt to revoke a refresh token ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Revocation {
    /// The provider accepted the revocation request.
    Revoked,
    /// There was no refresh token to revoke.
    NotApplicable,
    /// The discovery document names no revocation endpoint.
    NotSupported,
    /// The request failed or the provider answered with an error.
    Failed,
}

/// The URL of the provider's end-session endpoint, with the state that verifies its redirect.
/// Its `Debug` prints neither the state nor the URL's `state` parameter.
pub struct EndSession {
    /// The end-session URL to open in the caller's browser.
    pub url: Url,
    state: SecretString,
}

impl fmt::Debug for EndSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = self.url.clone();
        let pairs: Vec<(String, String)> = shown
            .query_pairs()
            .map(|(name, value)| {
                let value = if name == "state" {
                    "[REDACTED]".to_owned()
                } else {
                    value.into_owned()
                };
                (name.into_owned(), value)
            })
            .collect();
        shown.set_query(None);
        {
            let mut query = shown.query_pairs_mut();
            for (name, value) in pairs {
                query.append_pair(&name, &value);
            }
        }
        f.debug_struct("EndSession")
            .field("url", &shown.as_str())
            .field("state", &"[REDACTED]")
            .finish()
    }
}

impl EndSession {
    /// Verifies the `state` of the post-logout redirect against the one this URL carried.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::StateMismatch`] when `returned_state` does not match.
    pub fn verify_state(&self, returned_state: &str) -> Result<(), ClientError> {
        if constant_time::verify_slices_are_equal(
            returned_state.as_bytes(),
            self.state.expose_secret().as_bytes(),
        )
        .is_ok()
        {
            Ok(())
        } else {
            Err(ClientError::StateMismatch)
        }
    }
}

/// The tokens a grant returned, with the issuer that minted them.
#[derive(Clone)]
pub struct TokenSet {
    /// The issuer of the [`OidcClient`] that ran the grant, without a trailing `/`.
    pub issuer: String,
    /// The access token sent as the bearer credential.
    pub access_token: SecretString,
    /// How long the access token lasts, when the identity provider said so.
    pub expires_in: Option<Duration>,
    /// The refresh token, when the identity provider issued one.
    pub refresh_token: Option<SecretString>,
}

impl fmt::Debug for TokenSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenSet")
            .field("issuer", &self.issuer)
            .field("access_token", &"[REDACTED]")
            .field("expires_in", &self.expires_in)
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

/// The parts of `<issuer>/.well-known/openid-configuration` this client reads.
#[derive(Deserialize)]
struct DiscoveryDocument {
    issuer: String,
    #[serde(default)]
    token_endpoint: Option<Url>,
    #[serde(default)]
    device_authorization_endpoint: Option<Url>,
    #[serde(default)]
    authorization_endpoint: Option<Url>,
    #[serde(default)]
    revocation_endpoint: Option<Url>,
    #[serde(default)]
    end_session_endpoint: Option<Url>,
}

/// The body of an OAuth error answer (RFC 6749 section 5.2).
#[derive(Deserialize)]
struct OAuthErrorBody {
    error: String,
    #[serde(default)]
    error_description: Option<String>,
}

/// A token response. `id_token` and `scope` are ignored.
#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    token_type: String,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    refresh_token: Option<String>,
}

/// The longest access-token lifetime accepted from an identity provider: ten years. Anything beyond
/// it is a hostile or broken answer, not a lifetime to wait for a refresh.
const MAX_TOKEN_LIFETIME_SECS: u64 = 10 * 365 * 24 * 60 * 60;

impl OidcClient {
    /// Reads `GET /api/v1/auth/config` through `client` and discovers the issuer it names for
    /// `kind`.
    ///
    /// # Errors
    ///
    /// The errors of [`AxonClient::auth_config`], and those of [`OidcClient::from_config`].
    pub async fn discover(client: &AxonClient, kind: ClientKind) -> Result<Self, ClientError> {
        let config = client.auth_config().await?;
        Self::from_config(client.http(), &config, kind).await
    }

    /// Builds the client from an auth config the caller already holds: the issuer, the client id
    /// for `kind`, the scopes and the endpoints of `<issuer>/.well-known/openid-configuration`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::UnsupportedAuthMode`] unless `config` is in `oidc` mode with an
    /// `oidc` section, [`ClientError::ClientNotConfigured`] when `config` names no client id for
    /// `kind`, [`ClientError::InsecureUrl`] when the issuer or an endpoint fails [`check_url`],
    /// [`ClientError::IssuerMismatch`] when the discovery document names another issuer,
    /// [`ClientError::MissingEndpoint`] when it lacks `token_endpoint`, and the errors of sending
    /// the discovery request or decoding its body.
    pub async fn from_config(
        http: &HttpClient,
        config: &AuthConfig,
        kind: ClientKind,
    ) -> Result<Self, ClientError> {
        if !matches!(config.mode, AuthMode::Oidc) {
            return Err(ClientError::UnsupportedAuthMode);
        }
        let oidc = config
            .oidc
            .as_ref()
            .ok_or(ClientError::UnsupportedAuthMode)?;
        let client_id = match kind {
            ClientKind::Cli => oidc.cli_client_id.as_deref(),
            ClientKind::App => oidc.app_client_id.as_deref(),
        }
        .ok_or(ClientError::ClientNotConfigured { kind })?
        .to_owned();
        let issuer = normalize_issuer(&oidc.issuer);
        // An issuer that does not parse as a URL, or a well-known URL that cannot be built from
        // it, is deliberately reported as `MissingEndpoint { name: "issuer" }`, even though its
        // Display speaks of the discovery document: the error keeps fixed text and echoes no
        // configured value, and no separate variant is needed.
        let issuer_url =
            Url::parse(issuer).map_err(|_| ClientError::MissingEndpoint { name: "issuer" })?;
        check_url(&issuer_url)?;

        // Built as text, not with `Url::join`, which would drop the last path segment of an
        // issuer such as `https://kc.example/realms/axon`.
        let well_known = Url::parse(&format!(
            "{}/.well-known/openid-configuration",
            issuer.trim_end_matches('/')
        ))
        .map_err(|_| ClientError::MissingEndpoint { name: "issuer" })?;
        let response = http.send(http.request(Method::GET, well_known)).await?;
        if !response.status().is_success() {
            return Err(ClientError::UnexpectedStatus {
                status: response.status(),
            });
        }
        let document: DiscoveryDocument = decode(response).await?;

        if normalize_issuer(&document.issuer) != issuer {
            return Err(ClientError::IssuerMismatch);
        }
        let token_endpoint = document
            .token_endpoint
            .ok_or(ClientError::MissingEndpoint {
                name: "token_endpoint",
            })?;
        check_url(&token_endpoint)?;
        if let Some(endpoint) = &document.device_authorization_endpoint {
            check_url(endpoint)?;
        }
        if let Some(endpoint) = &document.authorization_endpoint {
            check_url(endpoint)?;
        }
        if let Some(endpoint) = &document.revocation_endpoint {
            check_url(endpoint)?;
        }
        if let Some(endpoint) = &document.end_session_endpoint {
            check_url(endpoint)?;
        }

        Ok(Self {
            http: http.clone(),
            issuer: issuer.to_owned(),
            client_id,
            scope: oidc.scopes.join(" "),
            token_endpoint,
            device_authorization_endpoint: document.device_authorization_endpoint,
            authorization_endpoint: document.authorization_endpoint,
            revocation_endpoint: document.revocation_endpoint,
            end_session_endpoint: document.end_session_endpoint,
            sleep: device::default_sleep(),
        })
    }

    /// The client id the server configured for this kind of client.
    #[must_use]
    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    /// The issuer, without a trailing `/`.
    #[must_use]
    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    /// Replaces the sleep the device flow waits with, for tests that record the intervals.
    #[must_use]
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the sleep hook lets the device flow's unit tests record the intervals"
        )
    )]
    pub(crate) fn with_sleep(mut self, sleep: Sleep) -> Self {
        self.sleep = sleep;
        self
    }

    /// Exchanges `refresh_token` for a new set of tokens. The request carries the client id and
    /// no scope, so the identity provider keeps the granted scopes.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::OAuth`] when the identity provider answers an OAuth error or a
    /// token type other than `Bearer`, [`ClientError::UnexpectedStatus`] for any other non-2xx
    /// answer, and the errors of sending the request or decoding its body.
    pub async fn refresh(&self, refresh_token: &SecretString) -> Result<TokenSet, ClientError> {
        self.token_request(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token.expose_secret()),
            ("client_id", self.client_id.as_str()),
        ])
        .await
    }

    /// Posts `form` to the token endpoint and reads the tokens. This is the one path every grant
    /// uses.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::OAuth`] when the identity provider answers an OAuth error or a
    /// token type other than `Bearer`, [`ClientError::UnexpectedStatus`] for any other non-2xx
    /// answer, and the errors of sending the request or decoding its body.
    pub(crate) async fn token_request(
        &self,
        form: &[(&str, &str)],
    ) -> Result<TokenSet, ClientError> {
        let response = self.post_form(self.token_endpoint.clone(), form).await?;
        if !response.status().is_success() {
            return Err(error_response(response).await);
        }
        let answer: TokenResponse = decode(response).await?;
        if !answer.token_type.eq_ignore_ascii_case("bearer") {
            return Err(ClientError::OAuth(OAuthError {
                code: "unsupported_token_type".to_owned(),
                description: None,
            }));
        }
        if answer
            .expires_in
            .is_some_and(|seconds| seconds > MAX_TOKEN_LIFETIME_SECS)
        {
            return Err(ClientError::OAuth(OAuthError {
                code: "invalid_expires_in".to_owned(),
                description: None,
            }));
        }
        Ok(TokenSet {
            issuer: self.issuer.clone(),
            access_token: SecretString::from(answer.access_token),
            expires_in: answer.expires_in.map(Duration::from_secs),
            refresh_token: answer.refresh_token.map(SecretString::from),
        })
    }

    /// Asks the provider to revoke `refresh_token` (RFC 7009), when discovery named a revocation
    /// endpoint. Best effort: every failure is [`Revocation::Failed`], and the token is never
    /// logged or returned.
    pub async fn revoke(&self, refresh_token: &SecretString) -> Revocation {
        let Some(endpoint) = self.revocation_endpoint.clone() else {
            return Revocation::NotSupported;
        };
        let form = [
            ("token", refresh_token.expose_secret()),
            ("token_type_hint", "refresh_token"),
            ("client_id", self.client_id.as_str()),
        ];
        match self.post_form(endpoint, &form).await {
            Ok(response) if response.status().is_success() => Revocation::Revoked,
            _ => Revocation::Failed,
        }
    }

    /// Builds the provider's end-session URL for `post_logout_redirect_uri` with `client_id` and a
    /// fresh `state`, when discovery named an end-session endpoint. It carries no `id_token_hint`,
    /// because a session keeps no ID token, and `post_logout_redirect_uri` is not checked by
    /// [`check_url`](crate::check_url): on mobile it uses a private-use scheme.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Random`] when the random source fails.
    pub fn end_session(
        &self,
        post_logout_redirect_uri: &Url,
    ) -> Result<Option<EndSession>, ClientError> {
        let Some(endpoint) = &self.end_session_endpoint else {
            return Ok(None);
        };
        let state = pkce::random_base64url::<{ pkce::STATE_BYTES }>()?;
        let mut url = endpoint.clone();
        url.query_pairs_mut()
            .append_pair("client_id", &self.client_id)
            .append_pair(
                "post_logout_redirect_uri",
                post_logout_redirect_uri.as_str(),
            )
            .append_pair("state", &state);
        Ok(Some(EndSession {
            url,
            state: SecretString::from(state),
        }))
    }

    /// Posts `form` to `url` as an `application/x-www-form-urlencoded` body, without retrying.
    async fn post_form(&self, url: Url, form: &[(&str, &str)]) -> Result<Response, ClientError> {
        let request = self
            .http
            .request(Method::POST, url)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(encode_form(form));
        Ok(self.http.send(request).await?)
    }
}

/// `issuer` without one trailing `/`, the form issuers are compared and stored in.
fn normalize_issuer(issuer: &str) -> &str {
    issuer.strip_suffix('/').unwrap_or(issuer)
}

/// Encodes `form` as an `application/x-www-form-urlencoded` body.
fn encode_form(form: &[(&str, &str)]) -> String {
    let mut serializer = form_urlencoded::Serializer::new(String::new());
    for (name, value) in form {
        serializer.append_pair(name, value);
    }
    serializer.finish()
}

/// Turns a non-2xx answer from an OAuth endpoint into [`ClientError::OAuth`] when it is a 4xx
/// with an OAuth error body, and [`ClientError::UnexpectedStatus`] otherwise.
async fn error_response(response: Response) -> ClientError {
    let status = response.status();
    if status.is_client_error() {
        match read_json::<OAuthErrorBody>(response).await {
            Ok(body) => {
                return ClientError::OAuth(OAuthError {
                    code: body.error,
                    description: body.error_description,
                });
            }
            Err(HttpError::Decode { .. }) => {}
            Err(error) => return ClientError::Http(error),
        }
    }
    ClientError::UnexpectedStatus { status }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use axon_core::wire::{AuthConfig, AuthMode, OidcConfig};
    use axon_http::HttpClient;
    use axon_http::testkit::test_client;
    use serde_json::{Value, json};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::{ClientKind, OidcClient, Sleep};

    /// The auth config the tests give an `OidcClient`: `oidc` mode with both client ids, naming
    /// `issuer` as the identity provider.
    pub(crate) fn config(issuer: &str) -> AuthConfig {
        AuthConfig {
            mode: AuthMode::Oidc,
            web_url: None,
            oidc: Some(OidcConfig {
                issuer: issuer.to_owned(),
                audiences: vec!["axon-test".to_owned()],
                scopes: vec![
                    "openid".to_owned(),
                    "profile".to_owned(),
                    "offline_access".to_owned(),
                ],
                web_client_id: Some("axon-test-web".to_owned()),
                app_client_id: Some("axon-test-app".to_owned()),
                cli_client_id: Some("axon-test-cli".to_owned()),
            }),
        }
    }

    /// An HTTP client for the tests.
    pub(crate) fn http() -> HttpClient {
        test_client().expect("the test HTTP client builds")
    }

    /// An `OidcClient` for the CLI kind, discovered at `issuer`.
    pub(crate) async fn client_for(issuer: &str) -> OidcClient {
        let http = http();
        OidcClient::from_config(&http, &config(issuer), ClientKind::Cli)
            .await
            .expect("the OIDC client is configured")
    }

    /// A sleep hook that records each interval instead of waiting.
    pub(crate) fn recording_sleep() -> (Sleep, Arc<Mutex<Vec<Duration>>>) {
        let slept = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&slept);
        let sleep: Sleep = Arc::new(
            move |duration: Duration| -> Pin<Box<dyn Future<Output = ()> + Send>> {
                record.lock().unwrap().push(duration);
                Box::pin(std::future::ready(()))
            },
        );
        (sleep, slept)
    }

    /// A sleep hook that returns at once.
    pub(crate) fn no_sleep() -> Sleep {
        Arc::new(|_: Duration| -> Pin<Box<dyn Future<Output = ()> + Send>> {
            Box::pin(std::future::ready(()))
        })
    }

    /// The intervals a [`recording_sleep`] hook recorded.
    pub(crate) fn sleeps(slept: &Mutex<Vec<Duration>>) -> Vec<Duration> {
        slept.lock().unwrap().clone()
    }

    /// Mounts a discovery document at `well_known_path` whose `issuer` is `issuer` and whose
    /// endpoints live under `base`.
    pub(crate) async fn mount_discovery_at(
        server: &MockServer,
        well_known_path: &str,
        issuer: &str,
        base: &str,
    ) {
        let document = json!({
            "issuer": issuer,
            "token_endpoint": format!("{base}/token"),
            "device_authorization_endpoint": format!("{base}/device_authorization"),
            "authorization_endpoint": format!("{base}/authorize"),
        });
        Mock::given(method("GET"))
            .and(path(well_known_path))
            .respond_with(ResponseTemplate::new(200).set_body_json(document))
            .mount(server)
            .await;
    }

    /// Mounts the discovery document of a server whose issuer is its own URI.
    pub(crate) async fn mount_discovery(server: &MockServer) {
        let base = server.uri();
        mount_discovery_at(server, "/.well-known/openid-configuration", &base, &base).await;
    }

    /// Mounts `POST /device_authorization` answering `body`.
    pub(crate) async fn mount_device_authorization(server: &MockServer, body: &Value) {
        Mock::given(method("POST"))
            .and(path("/device_authorization"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server)
            .await;
    }

    /// Mounts `POST /token` answering `status` with `body` every time.
    pub(crate) async fn mount_token_response(server: &MockServer, status: u16, body: Value) {
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(server)
            .await;
    }

    /// A device authorization answer for `base`.
    pub(crate) fn device_authorization_body(
        base: &str,
        device_code: &str,
        user_code: &str,
        expires_in: u64,
        interval: u64,
    ) -> Value {
        json!({
            "device_code": device_code,
            "user_code": user_code,
            "verification_uri": format!("{base}/device"),
            "verification_uri_complete": format!("{base}/device?user_code={user_code}"),
            "expires_in": expires_in,
            "interval": interval,
        })
    }

    /// A token answer carrying `access` and `refresh`.
    pub(crate) fn tokens_body(access: &str, refresh: &str) -> Value {
        json!({
            "access_token": access,
            "token_type": "Bearer",
            "expires_in": 300,
            "refresh_token": refresh,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use axon_api::testkit::TestIssuer;
    use axon_core::wire::{AuthConfig, AuthMode};
    use axon_http::{HttpError, MAX_BODY_BYTES, Url};
    use secrecy::{ExposeSecret, SecretString};
    use serde_json::json;
    use url::form_urlencoded;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    use super::test_support::{
        client_for, config, device_authorization_body, http, mount_device_authorization,
        mount_discovery, mount_discovery_at, mount_token_response, no_sleep, tokens_body,
    };
    use super::{ClientKind, OidcClient};
    use crate::error::{ClientError, OAuthError};

    /// The form fields of a recorded request.
    fn form_fields(request: &Request) -> BTreeMap<String, String> {
        form_urlencoded::parse(&request.body).into_owned().collect()
    }

    #[tokio::test]
    async fn discovery_reads_the_endpoints() {
        let issuer = TestIssuer::start().await.unwrap();
        let base = issuer.issuer();
        let client = client_for(&base).await;

        assert_eq!(client.issuer(), base);
        assert_eq!(client.client_id(), "axon-test-cli");
        assert_eq!(client.token_endpoint.as_str(), format!("{base}/token"));
        assert_eq!(
            client.device_authorization_endpoint.as_ref(),
            Some(&Url::parse(&format!("{base}/device_authorization")).unwrap())
        );
        assert_eq!(
            client.authorization_endpoint.as_ref(),
            Some(&Url::parse(&format!("{base}/authorize")).unwrap())
        );
    }

    #[tokio::test]
    async fn discovery_matches_the_issuer_with_or_without_slash() {
        let issuer = TestIssuer::start().await.unwrap();
        let base = issuer.issuer();
        for configured in [base.clone(), format!("{base}/")] {
            let client = client_for(&configured).await;
            assert_eq!(client.issuer(), base, "{configured}");
        }

        // The document's issuer carries the slash instead.
        let server = MockServer::start().await;
        let wire = server.uri();
        mount_discovery_at(
            &server,
            "/.well-known/openid-configuration",
            &format!("{wire}/"),
            &wire,
        )
        .await;
        let client = client_for(&wire).await;
        assert_eq!(client.issuer(), wire);
    }

    #[tokio::test]
    async fn discovery_keeps_an_issuer_path() {
        let server = MockServer::start().await;
        let base = server.uri();
        let issuer = format!("{base}/realms/axon");
        mount_discovery_at(
            &server,
            "/realms/axon/.well-known/openid-configuration",
            &issuer,
            &issuer,
        )
        .await;

        for configured in [issuer.clone(), format!("{issuer}/")] {
            let client = client_for(&configured).await;
            assert_eq!(client.issuer(), issuer, "{configured}");
            assert_eq!(client.token_endpoint.as_str(), format!("{issuer}/token"));
        }

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 2);
        assert!(
            requests.iter().all(
                |request| request.url.path() == "/realms/axon/.well-known/openid-configuration"
            ),
            "{requests:?}"
        );
    }

    #[tokio::test]
    async fn discovery_refuses_a_foreign_issuer() {
        let server = MockServer::start().await;
        let base = server.uri();
        mount_discovery_at(
            &server,
            "/.well-known/openid-configuration",
            "https://other.example",
            &base,
        )
        .await;

        let http = http();
        let Err(error) = OidcClient::from_config(&http, &config(&base), ClientKind::Cli).await
        else {
            panic!("a foreign issuer was accepted");
        };
        assert!(matches!(error, ClientError::IssuerMismatch), "{error:?}");
    }

    #[tokio::test]
    async fn discovery_refuses_insecure_endpoints() {
        let server = MockServer::start().await;
        let base = server.uri();
        let document = json!({
            "issuer": base,
            "token_endpoint": "http://idp.example.com/token",
            "device_authorization_endpoint": format!("{base}/device_authorization"),
            "authorization_endpoint": format!("{base}/authorize"),
        });
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(document))
            .mount(&server)
            .await;

        let http = http();
        let Err(error) = OidcClient::from_config(&http, &config(&base), ClientKind::Cli).await
        else {
            panic!("an insecure token endpoint was accepted");
        };
        assert!(
            matches!(error, ClientError::InsecureUrl { .. }),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn discovery_refuses_insecure_revocation_and_end_session_endpoints() {
        for (field, insecure) in [
            ("revocation_endpoint", "http://idp.example.com/revoke"),
            ("end_session_endpoint", "http://idp.example.com/end_session"),
        ] {
            let server = MockServer::start().await;
            let base = server.uri();
            let document = json!({
                "issuer": base,
                "token_endpoint": format!("{base}/token"),
                "device_authorization_endpoint": format!("{base}/device_authorization"),
                "authorization_endpoint": format!("{base}/authorize"),
                field: insecure,
            });
            Mock::given(method("GET"))
                .and(path("/.well-known/openid-configuration"))
                .respond_with(ResponseTemplate::new(200).set_body_json(document))
                .mount(&server)
                .await;

            let Err(error) =
                OidcClient::from_config(&http(), &config(&base), ClientKind::Cli).await
            else {
                panic!("an insecure {field} was accepted");
            };
            assert!(
                matches!(error, ClientError::InsecureUrl { .. }),
                "{field}: {error:?}"
            );
        }
    }

    #[tokio::test]
    async fn revoke_sends_form_and_handles_missing_and_failing_endpoints() {
        let server = MockServer::start().await;
        let base = server.uri();
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "issuer": base,
                "token_endpoint": format!("{base}/token"),
                "revocation_endpoint": format!("{base}/revoke"),
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/revoke"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let client = client_for(&base).await;

        let revocation = client.revoke(&SecretString::from("refresh-secret")).await;
        assert_eq!(revocation, super::Revocation::Revoked);
        let requests = server.received_requests().await.unwrap();
        let revoke_request = requests
            .iter()
            .find(|request| request.url.path() == "/revoke")
            .expect("a revocation request");
        assert_eq!(
            form_fields(revoke_request),
            BTreeMap::from([
                ("token".to_owned(), "refresh-secret".to_owned()),
                ("token_type_hint".to_owned(), "refresh_token".to_owned()),
                ("client_id".to_owned(), "axon-test-cli".to_owned()),
            ])
        );

        let failing = MockServer::start().await;
        let failing_base = failing.uri();
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "issuer": failing_base,
                "token_endpoint": format!("{failing_base}/token"),
                "revocation_endpoint": format!("{failing_base}/revoke"),
            })))
            .mount(&failing)
            .await;
        Mock::given(method("POST"))
            .and(path("/revoke"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&failing)
            .await;
        let failing_client = client_for(&failing_base).await;
        assert_eq!(
            failing_client
                .revoke(&SecretString::from("refresh-secret"))
                .await,
            super::Revocation::Failed
        );

        let absent = MockServer::start().await;
        mount_discovery(&absent).await;
        let absent_client = client_for(&absent.uri()).await;
        assert_eq!(
            absent_client
                .revoke(&SecretString::from("refresh-secret"))
                .await,
            super::Revocation::NotSupported
        );
        assert!(
            absent
                .received_requests()
                .await
                .unwrap()
                .iter()
                .all(|request| request.url.path() != "/revoke")
        );
    }

    #[tokio::test]
    async fn end_session_url_has_expected_params_and_no_id_token_hint() {
        let server = MockServer::start().await;
        let base = server.uri();
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "issuer": base,
                "token_endpoint": format!("{base}/token"),
                "end_session_endpoint": format!("{base}/end_session"),
            })))
            .mount(&server)
            .await;
        let client = client_for(&base).await;
        let redirect = Url::parse("io.github.asm2025.axon.dev:/auth/logout").unwrap();

        let end_session = client
            .end_session(&redirect)
            .unwrap()
            .expect("an end-session URL");
        let params: BTreeMap<String, String> = end_session
            .url
            .query_pairs()
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect();
        assert_eq!(end_session.url.path(), "/end_session");
        assert_eq!(params["client_id"], "axon-test-cli");
        assert_eq!(params["post_logout_redirect_uri"], redirect.as_str());
        assert_eq!(params["state"].len(), 22);
        assert!(!params.contains_key("id_token_hint"));

        let state = params["state"].clone();
        assert!(end_session.verify_state(&state).is_ok());
        let error = end_session.verify_state("wrong-state").unwrap_err();
        assert!(matches!(error, ClientError::StateMismatch), "{error:?}");
        let debug = format!("{end_session:?}");
        assert!(!debug.contains(&state), "{debug}");
        assert!(debug.contains("EndSession"), "{debug}");

        let absent = MockServer::start().await;
        mount_discovery(&absent).await;
        let absent_client = client_for(&absent.uri()).await;
        assert!(absent_client.end_session(&redirect).unwrap().is_none());
    }

    #[tokio::test]
    async fn the_kind_picks_the_client_id() {
        let issuer = TestIssuer::start().await.unwrap();
        let base = issuer.issuer();
        let http = http();

        let cli = OidcClient::from_config(&http, &config(&base), ClientKind::Cli)
            .await
            .unwrap();
        assert_eq!(cli.client_id(), "axon-test-cli");
        let app = OidcClient::from_config(&http, &config(&base), ClientKind::App)
            .await
            .unwrap();
        assert_eq!(app.client_id(), "axon-test-app");

        let mut without_cli = config(&base);
        without_cli.oidc.as_mut().unwrap().cli_client_id = None;
        let Err(error) = OidcClient::from_config(&http, &without_cli, ClientKind::Cli).await else {
            panic!("a missing client id was accepted");
        };
        assert!(
            matches!(
                error,
                ClientError::ClientNotConfigured {
                    kind: ClientKind::Cli
                }
            ),
            "{error:?}"
        );

        let api_key = AuthConfig {
            mode: AuthMode::ApiKey,
            web_url: None,
            oidc: None,
        };
        let Err(error) = OidcClient::from_config(&http, &api_key, ClientKind::Cli).await else {
            panic!("an api_key config was accepted");
        };
        assert!(
            matches!(error, ClientError::UnsupportedAuthMode),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn grant_forms_carry_the_client_id() {
        let server = MockServer::start().await;
        let base = server.uri();
        mount_discovery(&server).await;
        mount_device_authorization(
            &server,
            &device_authorization_body(&base, "device-1", "USERCODE", 600, 1),
        )
        .await;
        mount_token_response(&server, 200, tokens_body("access-1", "refresh-1")).await;

        let client = client_for(&base).await.with_sleep(no_sleep());
        client.device(|_| {}).await.unwrap();
        client
            .refresh(&SecretString::from("refresh-1"))
            .await
            .unwrap();

        let requests = server.received_requests().await.unwrap();
        let forms = |request_path: &str| -> Vec<BTreeMap<String, String>> {
            requests
                .iter()
                .filter(|request| {
                    request.method == wiremock::http::Method::POST
                        && request.url.path() == request_path
                })
                .map(form_fields)
                .collect()
        };

        let authorization = BTreeMap::from([
            ("client_id".to_owned(), "axon-test-cli".to_owned()),
            (
                "scope".to_owned(),
                "openid profile offline_access".to_owned(),
            ),
        ]);
        let poll = BTreeMap::from([
            (
                "grant_type".to_owned(),
                "urn:ietf:params:oauth:grant-type:device_code".to_owned(),
            ),
            ("device_code".to_owned(), "device-1".to_owned()),
            ("client_id".to_owned(), "axon-test-cli".to_owned()),
        ]);
        let refresh = BTreeMap::from([
            ("grant_type".to_owned(), "refresh_token".to_owned()),
            ("refresh_token".to_owned(), "refresh-1".to_owned()),
            ("client_id".to_owned(), "axon-test-cli".to_owned()),
        ]);

        assert_eq!(forms("/device_authorization"), [authorization]);
        assert_eq!(forms("/token"), [poll, refresh]);
    }

    #[tokio::test]
    async fn refresh_rotates() {
        let issuer = TestIssuer::start().await.unwrap();
        let base = issuer.issuer();
        let client = client_for(&base).await.with_sleep(no_sleep());

        let tokens = client
            .device(|code| {
                assert!(issuer.approve_device(&code.user_code, "alice"));
            })
            .await
            .unwrap();
        assert_eq!(tokens.issuer, base);
        let old = tokens.refresh_token.expect("a refresh token");

        let refreshed = client.refresh(&old).await.unwrap();
        assert_eq!(refreshed.issuer, base);
        let new = refreshed.refresh_token.expect("a rotated refresh token");
        assert_ne!(new.expose_secret(), old.expose_secret());
        assert_eq!(issuer.refresh_tokens_accepted(), [old.expose_secret()]);

        let Err(error) = client.refresh(&old).await else {
            panic!("a spent refresh token was accepted");
        };
        let ClientError::OAuth(oauth) = &error else {
            panic!("expected an OAuth error, got {error:?}");
        };
        assert_eq!(oauth.code, "invalid_grant");
        assert_eq!(issuer.refresh_reuse_attempts(), 1);
    }

    #[tokio::test]
    async fn token_type_must_be_bearer() {
        let server = MockServer::start().await;
        let base = server.uri();
        mount_discovery(&server).await;
        mount_token_response(
            &server,
            200,
            json!({
                "access_token": "access",
                "token_type": "mac",
                "expires_in": 300,
            }),
        )
        .await;

        let client = client_for(&base).await;
        let Err(error) = client.refresh(&SecretString::from("refresh")).await else {
            panic!("a mac token type was accepted");
        };
        let ClientError::OAuth(oauth) = &error else {
            panic!("expected an OAuth error, got {error:?}");
        };
        assert_eq!(oauth.code, "unsupported_token_type");
        assert_eq!(
            error.to_string(),
            "the identity provider answered unsupported_token_type"
        );
    }

    #[tokio::test]
    async fn a_negative_expires_in_is_a_typed_error() {
        let server = MockServer::start().await;
        mount_discovery(&server).await;
        mount_token_response(
            &server,
            200,
            json!({
                "access_token": "access",
                "token_type": "Bearer",
                "expires_in": -1,
            }),
        )
        .await;
        let client = client_for(&server.uri()).await;

        let error = client
            .refresh(&SecretString::from("refresh"))
            .await
            .unwrap_err();

        assert!(
            matches!(error, ClientError::Http(HttpError::Decode { .. })),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_huge_expires_in_is_a_typed_error() {
        let server = MockServer::start().await;
        mount_discovery(&server).await;
        mount_token_response(
            &server,
            200,
            json!({
                "access_token": "access",
                "token_type": "Bearer",
                "expires_in": u64::MAX,
            }),
        )
        .await;
        let client = client_for(&server.uri()).await;

        let error = client
            .refresh(&SecretString::from("refresh"))
            .await
            .unwrap_err();

        let ClientError::OAuth(oauth) = &error else {
            panic!("expected an OAuth error, got {error:?}");
        };
        assert_eq!(oauth.code, "invalid_expires_in");
        assert_eq!(
            error.to_string(),
            "the identity provider answered invalid_expires_in"
        );
    }

    #[tokio::test]
    async fn a_huge_token_body_is_a_typed_error() {
        let server = MockServer::start().await;
        mount_discovery(&server).await;
        let body = vec![b'x'; MAX_BODY_BYTES + 1];
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
            .mount(&server)
            .await;
        let client = client_for(&server.uri()).await;

        let error = client
            .refresh(&SecretString::from("refresh"))
            .await
            .unwrap_err();

        assert!(
            matches!(error, ClientError::Http(HttpError::TooLarge { limit, .. }) if limit == MAX_BODY_BYTES),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_long_oauth_error_description_is_typed_and_hidden() {
        let server = MockServer::start().await;
        mount_discovery(&server).await;
        let description = "secret-description ".repeat(10_000);
        mount_token_response(
            &server,
            400,
            json!({
                "error": "invalid_grant",
                "error_description": description.clone(),
            }),
        )
        .await;
        let client = client_for(&server.uri()).await;

        let error = client
            .refresh(&SecretString::from("refresh"))
            .await
            .unwrap_err();

        let ClientError::OAuth(oauth) = &error else {
            panic!("expected an OAuth error, got {error:?}");
        };
        assert_eq!(oauth.code, "invalid_grant");
        assert_eq!(oauth.description.as_deref(), Some(description.as_str()));
        let text = error.to_string();
        assert!(text.contains("invalid_grant"), "{text}");
        assert!(!text.contains("secret-description"), "{text}");
    }

    #[test]
    fn oauth_error_display_hides_the_description() {
        let error = ClientError::OAuth(OAuthError {
            code: "invalid_grant".to_owned(),
            description: Some("the secret-text was wrong".to_owned()),
        });

        let text = error.to_string();
        assert!(text.contains("invalid_grant"), "{text}");
        assert!(!text.contains("secret-text"), "{text}");
    }

    #[test]
    fn token_set_debug_hides_secrets() {
        let tokens = super::TokenSet {
            issuer: "https://idp.example".to_owned(),
            access_token: SecretString::from("access-secret"),
            expires_in: Some(Duration::from_secs(300)),
            refresh_token: Some(SecretString::from("refresh-secret")),
        };

        let debug = format!("{tokens:?}");
        assert!(!debug.contains("access-secret"), "{debug}");
        assert!(!debug.contains("refresh-secret"), "{debug}");
        assert!(debug.contains("TokenSet"), "{debug}");
        assert!(debug.contains("https://idp.example"), "{debug}");
    }
}
