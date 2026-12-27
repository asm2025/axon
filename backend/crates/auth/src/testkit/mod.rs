//! A test identity provider on a `wiremock` server, the tokens it signs, and the settings that
//! point at it.

mod jwks;
mod keys;
mod oauth;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use axon_config::{
    AuthMode, AuthSettings, BootstrapSettings, ClaimNames, JwtAlgorithm, OidcSettings, UserinfoMode,
};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use secrecy::SecretString;
use serde_json::{Map, Value, json};
use time::{Duration, OffsetDateTime};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

pub use self::jwks::StaticJwks;
use self::keys::SigningKey;
/// The HTTP client the tests give an `OidcDiscovery`, so a crate above this one needs no `axon-http`
/// dependency of its own.
pub use axon_http::testkit::{
    LogBuffer, bridge_log_records, capture_logs, capture_logs_at, test_client,
};

/// The local key of the settings [`auth_settings`] returns.
pub const LOCAL_KEY: &str = "axk_TestLocalKey0000000000000000000000000000000";

/// The audience of the test tokens and of the test settings.
const AUDIENCE: &str = "axon-test";

/// How long after its `iat` a test token expires.
const LIFETIME: Duration = Duration::minutes(5);

/// Why the test kit could not do what it was asked.
#[derive(Debug, thiserror::Error)]
pub enum TestkitError {
    #[error("cannot generate a test key")]
    Key,
    #[error("cannot sign a test token")]
    Sign(#[source] jsonwebtoken::errors::Error),
    #[error("the issuer is not a URL")]
    Url(#[source] url::ParseError),
}

/// The time of the tests: tokens are issued at it, and a test's `ManualClock` starts at it.
#[must_use]
pub fn t0() -> OffsetDateTime {
    OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000)
}

/// Settings that trust `issuer` in `mode`, with [`LOCAL_KEY`] as the local key.
///
/// # Errors
///
/// [`TestkitError::Url`] when `issuer` is not a URL.
pub fn auth_settings(issuer: &str, mode: AuthMode) -> Result<AuthSettings, TestkitError> {
    Ok(AuthSettings {
        mode,
        api_key: Some(SecretString::from(LOCAL_KEY)),
        principal_cache_ttl: std::time::Duration::from_mins(5),
        oidc: OidcSettings {
            issuer: Some(Url::parse(issuer).map_err(TestkitError::Url)?),
            audiences: vec![AUDIENCE.to_owned()],
            web_client_id: Some("axon-test-web".to_owned()),
            app_client_id: Some("axon-test-app".to_owned()),
            cli_client_id: Some("axon-test-cli".to_owned()),
            scopes: ["openid", "profile", "email", "offline_access"]
                .map(str::to_owned)
                .to_vec(),
            algorithms: vec![JwtAlgorithm::Rs256, JwtAlgorithm::Es256],
            leeway: std::time::Duration::from_mins(1),
            jwks_refresh_interval: std::time::Duration::from_hours(1),
            claims: ClaimNames {
                email: "email".to_owned(),
                email_verified: "email_verified".to_owned(),
                name: "name".to_owned(),
                preferred_username: "preferred_username".to_owned(),
            },
            userinfo: UserinfoMode::Fallback,
            account_url: None,
        },
        bootstrap: BootstrapSettings {
            admin_email: None,
            admin_subject: None,
        },
    })
}

/// The keys the issuer signs with until the next rotation.
struct Keys {
    rsa: SigningKey,
    ec: SigningKey,
}

impl Keys {
    fn generate(generation: u32) -> Result<Self, TestkitError> {
        Ok(Self {
            rsa: SigningKey::rsa(format!("rsa-{generation}"))?,
            ec: SigningKey::ec(format!("ec-{generation}"))?,
        })
    }
}

/// What the running server answers from.
struct State {
    keys: Arc<Keys>,
    generation: u32,
    jwks_requests: usize,
    userinfo_requests: usize,
    userinfo: HashMap<String, Value>,
    userinfo_failing: bool,
    revocation_failing: bool,
    revoked_tokens: Vec<String>,
    end_session_requests: Vec<BTreeMap<String, String>>,
    oauth: oauth::OAuth,
}

/// Every change to the state is a single assignment or insert, so a poisoned one is still whole.
fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An identity provider that runs for as long as this value lives.
pub struct TestIssuer {
    server: MockServer,
    state: Arc<Mutex<State>>,
}

impl TestIssuer {
    /// Starts a server with fresh keys. It serves the discovery document, `/jwks` and `/userinfo`.
    ///
    /// # Errors
    ///
    /// [`TestkitError::Key`] when a key cannot be generated.
    pub async fn start() -> Result<Self, TestkitError> {
        let state = Arc::new(Mutex::new(State {
            keys: Arc::new(Keys::generate(1)?),
            generation: 1,
            jwks_requests: 0,
            userinfo_requests: 0,
            userinfo: HashMap::new(),
            userinfo_failing: false,
            revocation_failing: false,
            revoked_tokens: Vec::new(),
            end_session_requests: Vec::new(),
            oauth: oauth::OAuth::default(),
        }));
        let server = MockServer::start().await;
        let issuer = Self { server, state };

        let base = issuer.issuer();
        let discovery = json!({
            "issuer": base,
            "jwks_uri": format!("{base}/jwks"),
            "userinfo_endpoint": format!("{base}/userinfo"),
            "authorization_endpoint": format!("{base}/authorize"),
            "token_endpoint": format!("{base}/token"),
            "device_authorization_endpoint": format!("{base}/device_authorization"),
            "revocation_endpoint": format!("{base}/revoke"),
            "end_session_endpoint": format!("{base}/end_session"),
        });
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(discovery))
            .mount(&issuer.server)
            .await;
        Mock::given(method("GET"))
            .and(path("/jwks"))
            .respond_with(Jwks(Arc::clone(&issuer.state)))
            .mount(&issuer.server)
            .await;
        Mock::given(method("GET"))
            .and(path("/userinfo"))
            .respond_with(Userinfo(Arc::clone(&issuer.state)))
            .mount(&issuer.server)
            .await;
        oauth::mount(&issuer.server, &issuer.state, &base).await;
        Ok(issuer)
    }

    /// The issuer URL, without a trailing slash.
    #[must_use]
    pub fn issuer(&self) -> String {
        self.server.uri()
    }

    /// How many times `/jwks` has been asked for.
    #[must_use]
    pub fn jwks_requests(&self) -> usize {
        lock(&self.state).jwks_requests
    }

    /// How many times `/userinfo` has been asked for.
    #[must_use]
    pub fn userinfo_requests(&self) -> usize {
        lock(&self.state).userinfo_requests
    }

    /// Replaces both keys with fresh ones under new key ids.
    ///
    /// # Errors
    ///
    /// [`TestkitError::Key`] when a key cannot be generated; the old keys then stay.
    pub fn rotate_keys(&self) -> Result<(), TestkitError> {
        let mut state = lock(&self.state);
        let generation = state.generation + 1;
        state.keys = Arc::new(Keys::generate(generation)?);
        state.generation = generation;
        Ok(())
    }

    /// A token for `subject`, signed with the current keys. It is valid for the test settings: from
    /// this issuer, for `axon-test`, issued at [`t0`] for five minutes, RS256.
    pub fn token(&self, subject: &str) -> TokenBuilder {
        TokenBuilder::new(Arc::clone(&lock(&self.state).keys), self.issuer(), subject)
    }

    /// The algorithm confusion attack: a token that says HS256, with the RSA public key's DER as
    /// the MAC key.
    ///
    /// # Errors
    ///
    /// [`TestkitError::Key`] or [`TestkitError::Sign`].
    pub fn hs256_with_public_key(&self, subject: &str) -> Result<String, TestkitError> {
        let token = self.token(subject);
        let rsa = &token.keys.rsa;
        let mut header = Header::new(Algorithm::HS256);
        header.kid = Some(rsa.kid.clone());
        let mac_key =
            EncodingKey::from_secret(&rsa.rsa_public_der()?).map_err(TestkitError::Sign)?;
        signed(&header, &token.claims(), &mac_key, Algorithm::HS256)
    }

    /// A token that says it needs no signature (`alg` `none`) and has none.
    #[must_use]
    pub fn unsigned(&self, subject: &str) -> String {
        let claims = self.token(subject).claims();
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"none"}"#);
        let claims = URL_SAFE_NO_PAD.encode(claims.to_string());
        format!("{header}.{claims}.")
    }

    /// What `/userinfo` answers to a bearer token whose `sub` is `subject`.
    pub fn set_userinfo(&self, subject: &str, claims: Value) {
        lock(&self.state)
            .userinfo
            .insert(subject.to_owned(), claims);
    }

    /// While `failing`, `/userinfo` answers 500.
    pub fn fail_userinfo(&self, failing: bool) {
        lock(&self.state).userinfo_failing = failing;
    }

    /// While `failing`, `/revoke` answers 500.
    pub fn fail_revocation(&self, failing: bool) {
        lock(&self.state).revocation_failing = failing;
    }

    /// The tokens presented to `/revoke`, in order.
    #[must_use]
    pub fn revoked_tokens(&self) -> Vec<String> {
        lock(&self.state).revoked_tokens.clone()
    }

    /// The query parameters of each `/end_session` request, in order.
    #[must_use]
    pub fn end_session_requests(&self) -> Vec<BTreeMap<String, String>> {
        lock(&self.state).end_session_requests.clone()
    }
}

/// The `kid` of a token's header.
enum Kid {
    OfTheKey,
    Set(Option<String>),
}

/// A token still to be signed. Changes to the claims apply in the order they are made.
#[must_use = "a builder signs nothing until `sign`"]
pub struct TokenBuilder {
    keys: Arc<Keys>,
    issuer: String,
    subject: String,
    now: OffsetDateTime,
    /// Claims to set (`Some`) or to drop (`None`), over the defaults.
    changes: Vec<(String, Option<Value>)>,
    es256: bool,
    kid: Kid,
    header_alg: Option<Algorithm>,
}

impl TokenBuilder {
    fn new(keys: Arc<Keys>, issuer: String, subject: &str) -> Self {
        Self {
            keys,
            issuer,
            subject: subject.to_owned(),
            now: t0(),
            changes: Vec::new(),
            es256: false,
            kid: Kid::OfTheKey,
            header_alg: None,
        }
    }

    /// Issues the token at `now`: the default `iat`, `nbf` and `exp` follow it.
    pub fn at(mut self, now: OffsetDateTime) -> Self {
        self.now = now;
        self
    }

    pub fn issuer(self, issuer: &str) -> Self {
        self.claim("iss", json!(issuer))
    }

    pub fn audience(self, audience: Value) -> Self {
        self.claim("aud", audience)
    }

    pub fn expires(self, at: OffsetDateTime) -> Self {
        self.claim("exp", json!(at.unix_timestamp()))
    }

    pub fn not_before(self, at: OffsetDateTime) -> Self {
        self.claim("nbf", json!(at.unix_timestamp()))
    }

    pub fn claim(mut self, name: &str, value: Value) -> Self {
        self.changes.push((name.to_owned(), Some(value)));
        self
    }

    /// Drops a claim.
    pub fn without(mut self, name: &str) -> Self {
        self.changes.push((name.to_owned(), None));
        self
    }

    /// Signs with the ES256 key.
    pub fn es256(mut self) -> Self {
        self.es256 = true;
        self
    }

    /// Names `kid` in the header, or no key at all, instead of the signing key.
    pub fn kid(mut self, kid: Option<&str>) -> Self {
        self.kid = Kid::Set(kid.map(str::to_owned));
        self
    }

    /// Claims `alg` in the header while still signing with the chosen key.
    pub fn header_alg(mut self, alg: Algorithm) -> Self {
        self.header_alg = Some(alg);
        self
    }

    /// The token in its compact form.
    ///
    /// # Errors
    ///
    /// [`TestkitError::Sign`].
    pub fn sign(self) -> Result<String, TestkitError> {
        let claims = self.claims();
        let key = if self.es256 {
            &self.keys.ec
        } else {
            &self.keys.rsa
        };
        let mut header = Header::new(self.header_alg.unwrap_or(key.alg));
        header.kid = match self.kid {
            Kid::OfTheKey => Some(key.kid.clone()),
            Kid::Set(kid) => kid,
        };
        signed(&header, &claims, &key.encoding, key.alg)
    }

    fn claims(&self) -> Value {
        let now = self.now.unix_timestamp();
        let mut claims = Map::from_iter([
            ("iss".to_owned(), json!(self.issuer)),
            ("sub".to_owned(), json!(self.subject)),
            ("aud".to_owned(), json!(AUDIENCE)),
            ("iat".to_owned(), json!(now)),
            ("nbf".to_owned(), json!(now)),
            (
                "exp".to_owned(),
                json!(self.now.saturating_add(LIFETIME).unix_timestamp()),
            ),
        ]);
        for (name, value) in &self.changes {
            match value {
                Some(value) => claims.insert(name.clone(), value.clone()),
                None => claims.remove(name),
            };
        }
        Value::Object(claims)
    }
}

/// The compact form of `header` and `claims`, signed with `key` by `alg`, whatever the header says.
fn signed(
    header: &Header,
    claims: &Value,
    key: &EncodingKey,
    alg: Algorithm,
) -> Result<String, TestkitError> {
    let header = serde_json::to_vec(header).map_err(|error| TestkitError::Sign(error.into()))?;
    let message = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(header),
        URL_SAFE_NO_PAD.encode(claims.to_string())
    );
    let signature =
        jsonwebtoken::crypto::sign(message.as_bytes(), key, alg).map_err(TestkitError::Sign)?;
    Ok(format!("{message}.{signature}"))
}

/// `GET /jwks`: the current public keys.
struct Jwks(Arc<Mutex<State>>);

impl Respond for Jwks {
    fn respond(&self, _: &Request) -> ResponseTemplate {
        let mut state = lock(&self.0);
        state.jwks_requests += 1;
        let keys = JwkSet {
            keys: vec![state.keys.rsa.jwk.clone(), state.keys.ec.jwk.clone()],
        };
        ResponseTemplate::new(200).set_body_json(keys)
    }
}

/// `GET /userinfo`: the claims set for the bearer's subject.
struct Userinfo(Arc<Mutex<State>>);

impl Respond for Userinfo {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut state = lock(&self.0);
        state.userinfo_requests += 1;
        if state.userinfo_failing {
            return ResponseTemplate::new(500);
        }
        request
            .headers
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .and_then(subject_of)
            .and_then(|subject| state.userinfo.get(&subject))
            .map_or_else(
                || ResponseTemplate::new(401),
                |claims| ResponseTemplate::new(200).set_body_json(claims),
            )
    }
}

/// The `sub` a JWT states. Nothing is verified: the test issuer only picks an answer by it.
fn subject_of(token: &str) -> Option<String> {
    let claims: Value = jsonwebtoken::dangerous::insecure_decode_claims(token).ok()?;
    claims.get("sub")?.as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use axon_config::AuthMode;
    use axon_http::testkit::test_client;
    use axon_http::{Method, Response, StatusCode, Url, read_json};
    use jsonwebtoken::jwk::{Jwk, JwkSet};
    use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
    use serde_json::{Value, json};
    use time::Duration;
    use url::form_urlencoded;

    use super::*;
    use crate::codes::has_gateway_shape;

    async fn get(url: &str, bearer: Option<&str>) -> Response {
        let client = test_client().unwrap();
        let mut request = client.request(Method::GET, Url::parse(url).unwrap());
        if let Some(token) = bearer {
            request = request.bearer_auth(token);
        }
        client.send(request).await.unwrap()
    }

    async fn post_form(url: &str, pairs: &[(&str, &str)]) -> Response {
        let client = test_client().unwrap();
        let mut serializer = form_urlencoded::Serializer::new(String::new());
        for (name, value) in pairs {
            serializer.append_pair(name, value);
        }
        let request = client
            .request(Method::POST, Url::parse(url).unwrap())
            .header("content-type", "application/x-www-form-urlencoded")
            .body(serializer.finish());
        client.send(request).await.unwrap()
    }

    async fn jwks(issuer: &TestIssuer) -> JwkSet {
        let response = get(&format!("{}/jwks", issuer.issuer()), None).await;
        read_json(response).await.unwrap()
    }

    fn kids(set: &JwkSet) -> Vec<String> {
        set.keys
            .iter()
            .map(|key| key.common.key_id.clone().unwrap())
            .collect()
    }

    /// The claims of `token`, with its signature checked against `jwk`.
    fn verified(token: &str, jwk: &Jwk, alg: Algorithm) -> Value {
        let mut validation = Validation::new(alg);
        validation.validate_exp = false;
        validation.set_audience(&["axon-test"]);
        decode::<Value>(token, &DecodingKey::from_jwk(jwk).unwrap(), &validation)
            .unwrap()
            .claims
    }

    /// The claims of `token` as it states them.
    fn stated(token: &str) -> Value {
        jsonwebtoken::dangerous::insecure_decode_claims(token).unwrap()
    }

    #[tokio::test]
    async fn discovery_names_its_endpoints() {
        let issuer = TestIssuer::start().await.unwrap();
        let base = issuer.issuer();
        assert!(!base.ends_with('/'), "{base}");

        let response = get(&format!("{base}/.well-known/openid-configuration"), None).await;
        let document: Value = read_json(response).await.unwrap();

        assert_eq!(document["issuer"], json!(base));
        for name in [
            "jwks_uri",
            "userinfo_endpoint",
            "authorization_endpoint",
            "token_endpoint",
            "device_authorization_endpoint",
            "revocation_endpoint",
            "end_session_endpoint",
        ] {
            let endpoint = document[name].as_str().unwrap();
            assert!(endpoint.starts_with(&format!("{base}/")), "{name}");
        }
    }

    #[tokio::test]
    async fn revocation_invalidates_a_live_refresh_token_and_can_fail() {
        let issuer = TestIssuer::start().await.unwrap();
        let base = issuer.issuer();
        let device: Value = read_json(
            post_form(
                &format!("{base}/device_authorization"),
                &[("client_id", "axon-test-cli")],
            )
            .await,
        )
        .await
        .unwrap();
        let user_code = device["user_code"].as_str().unwrap();
        let device_code = device["device_code"].as_str().unwrap();
        assert!(issuer.approve_device(user_code, "alice"));
        let tokens: Value = read_json(
            post_form(
                &format!("{base}/token"),
                &[
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ("client_id", "axon-test-cli"),
                    ("device_code", device_code),
                ],
            )
            .await,
        )
        .await
        .unwrap();
        let refresh_token = tokens["refresh_token"].as_str().unwrap().to_owned();

        let revoked = post_form(
            &format!("{base}/revoke"),
            &[
                ("client_id", "axon-test-cli"),
                ("token", refresh_token.as_str()),
            ],
        )
        .await;
        assert_eq!(revoked.status(), StatusCode::OK);
        assert_eq!(issuer.revoked_tokens(), vec![refresh_token.clone()]);

        let refused: Value = read_json(
            post_form(
                &format!("{base}/token"),
                &[
                    ("grant_type", "refresh_token"),
                    ("client_id", "axon-test-cli"),
                    ("refresh_token", refresh_token.as_str()),
                ],
            )
            .await,
        )
        .await
        .unwrap();
        assert_eq!(refused["error"], json!("invalid_grant"));

        let unknown = post_form(
            &format!("{base}/revoke"),
            &[("client_id", "axon-test-cli"), ("token", "unknown-token")],
        )
        .await;
        assert_eq!(unknown.status(), StatusCode::OK);

        issuer.fail_revocation(true);
        let failed = post_form(
            &format!("{base}/revoke"),
            &[("client_id", "axon-test-cli"), ("token", "another-token")],
        )
        .await;
        assert_eq!(failed.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }

    #[tokio::test]
    async fn end_session_redirects_with_state() {
        let issuer = TestIssuer::start().await.unwrap();
        let response = get(
            &format!(
                "{}/end_session?client_id=axon-test-app&post_logout_redirect_uri=http%3A%2F%2F127.0.0.1%3A9999%2Fauth%2Flogout&state=abc",
                issuer.issuer()
            ),
            None,
        )
        .await;

        assert_eq!(response.status(), StatusCode::FOUND);
        let location = response
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap();
        assert_eq!(location, "http://127.0.0.1:9999/auth/logout?state=abc");
        let recorded = issuer.end_session_requests();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0]["client_id"], "axon-test-app");
        assert_eq!(
            recorded[0]["post_logout_redirect_uri"],
            "http://127.0.0.1:9999/auth/logout"
        );
        assert_eq!(recorded[0]["state"], "abc");
    }

    #[tokio::test]
    async fn tokens_verify_against_the_served_jwks() {
        let issuer = TestIssuer::start().await.unwrap();
        let set = jwks(&issuer).await;

        for (builder, alg) in [
            (issuer.token("alice"), Algorithm::RS256),
            (issuer.token("alice").es256(), Algorithm::ES256),
        ] {
            let token = builder.sign().unwrap();
            let header = decode_header(&token).unwrap();
            assert_eq!(header.alg, alg);
            let jwk = set.find(&header.kid.unwrap()).unwrap();

            let now = t0().unix_timestamp();
            assert_eq!(
                verified(&token, jwk, alg),
                json!({
                    "iss": issuer.issuer(),
                    "sub": "alice",
                    "aud": "axon-test",
                    "iat": now,
                    "nbf": now,
                    "exp": now + 300,
                })
            );
        }
    }

    #[tokio::test]
    async fn rotation_replaces_the_keys() {
        let issuer = TestIssuer::start().await.unwrap();
        let old = kids(&jwks(&issuer).await);
        assert_eq!(old, ["rsa-1", "ec-1"]);

        issuer.rotate_keys().unwrap();

        let set = jwks(&issuer).await;
        assert_eq!(kids(&set), ["rsa-2", "ec-2"]);
        let token = issuer.token("alice").sign().unwrap();
        let kid = decode_header(&token).unwrap().kid.unwrap();
        assert_eq!(kid, "rsa-2");
        verified(&token, set.find(&kid).unwrap(), Algorithm::RS256);
        assert_eq!(issuer.jwks_requests(), 2);
    }

    #[tokio::test]
    async fn userinfo_answers_for_the_bearer_subject() {
        let issuer = TestIssuer::start().await.unwrap();
        let url = format!("{}/userinfo", issuer.issuer());
        let claims = json!({ "sub": "alice", "email": "alice@example.test" });
        issuer.set_userinfo("alice", claims.clone());
        let alice = issuer.token("alice").sign().unwrap();
        let bob = issuer.token("bob").sign().unwrap();

        let answered: Value = read_json(get(&url, Some(&alice)).await).await.unwrap();
        assert_eq!(answered, claims);
        for bearer in [Some(bob.as_str()), Some("not a token"), None] {
            assert_eq!(get(&url, bearer).await.status(), StatusCode::UNAUTHORIZED);
        }

        issuer.fail_userinfo(true);
        let failed = get(&url, Some(&alice)).await;
        assert_eq!(failed.status(), StatusCode::INTERNAL_SERVER_ERROR);
        issuer.fail_userinfo(false);
        assert_eq!(get(&url, Some(&alice)).await.status(), StatusCode::OK);
        // Every request counts, however it was answered.
        assert_eq!(issuer.userinfo_requests(), 6);
    }

    #[tokio::test]
    async fn the_builder_changes_claims_and_header() {
        let issuer = TestIssuer::start().await.unwrap();
        let later = t0() + Duration::hours(1);

        let shifted = stated(&issuer.token("alice").at(later).sign().unwrap());
        assert_eq!(shifted["iat"], json!(later.unix_timestamp()));
        assert_eq!(shifted["nbf"], json!(later.unix_timestamp()));
        assert_eq!(shifted["exp"], json!(later.unix_timestamp() + 300));

        let token = issuer
            .token("alice")
            .issuer("https://elsewhere.test")
            .audience(json!(["a", "b"]))
            .expires(later)
            .not_before(t0() - Duration::hours(1))
            .claim("email", json!("alice@example.test"))
            .without("iat")
            .kid(None)
            .sign()
            .unwrap();
        assert_eq!(decode_header(&token).unwrap().kid, None);
        assert_eq!(
            stated(&token),
            json!({
                "iss": "https://elsewhere.test",
                "sub": "alice",
                "aud": ["a", "b"],
                "nbf": (t0() - Duration::hours(1)).unix_timestamp(),
                "exp": later.unix_timestamp(),
                "email": "alice@example.test",
            })
        );

        let confused = issuer
            .token("alice")
            .header_alg(Algorithm::ES256)
            .kid(Some("made-up"))
            .sign()
            .unwrap();
        let header = decode_header(&confused).unwrap();
        assert_eq!(header.alg, Algorithm::ES256);
        assert_eq!(header.kid.as_deref(), Some("made-up"));
        // The signature is still the RSA key's.
        let set = jwks(&issuer).await;
        let rsa = DecodingKey::from_jwk(set.find("rsa-1").unwrap()).unwrap();
        let (message, signature) = confused.rsplit_once('.').unwrap();
        assert!(
            jsonwebtoken::crypto::verify(signature, message.as_bytes(), &rsa, Algorithm::RS256)
                .unwrap()
        );
    }

    #[tokio::test]
    async fn a_token_issued_at_the_end_of_time_does_not_overflow() {
        let issuer = TestIssuer::start().await.unwrap();
        let end = time::OffsetDateTime::new_utc(time::Date::MAX, time::Time::MAX);

        let token = issuer.token("alice").at(end).sign().unwrap();

        assert_eq!(stated(&token)["exp"], json!(end.unix_timestamp()));
    }

    #[tokio::test]
    async fn forged_tokens_are_what_they_claim_to_be() {
        let issuer = TestIssuer::start().await.unwrap();

        let token = issuer.hs256_with_public_key("alice").unwrap();
        let header = decode_header(&token).unwrap();
        assert_eq!(header.alg, Algorithm::HS256);
        assert_eq!(header.kid.as_deref(), Some("rsa-1"));
        let public = lock(&issuer.state).keys.rsa.rsa_public_der().unwrap();
        // It is the public key: it verifies what the private key signs.
        let genuine = issuer.token("alice").sign().unwrap();
        let (message, signature) = genuine.rsplit_once('.').unwrap();
        let rsa = DecodingKey::from_rsa_der(&public);
        assert!(
            jsonwebtoken::crypto::verify(signature, message.as_bytes(), &rsa, Algorithm::RS256)
                .unwrap()
        );
        let (message, signature) = token.rsplit_once('.').unwrap();
        assert!(
            jsonwebtoken::crypto::verify(
                signature,
                message.as_bytes(),
                &DecodingKey::from_secret(&public).unwrap(),
                Algorithm::HS256
            )
            .unwrap()
        );
        assert_eq!(stated(&token)["sub"], json!("alice"));

        let unsigned = issuer.unsigned("alice");
        let parts: Vec<&str> = unsigned.split('.').collect();
        assert_eq!(parts.len(), 3);
        // `{"alg":"none"}`
        assert_eq!(parts[0], "eyJhbGciOiJub25lIn0");
        assert_eq!(parts[2], "");
        assert_eq!(stated(&unsigned)["sub"], json!("alice"));
    }

    #[test]
    fn settings_point_at_the_issuer() {
        let settings = auth_settings("https://idp.test", AuthMode::ApiKey).unwrap();

        assert_eq!(settings.mode, AuthMode::ApiKey);
        assert_eq!(
            settings.oidc.issuer.as_ref().map(Url::as_str),
            Some("https://idp.test/")
        );
        assert_eq!(settings.oidc.audiences, ["axon-test"]);
        assert_eq!(
            settings.oidc.web_client_id.as_deref(),
            Some("axon-test-web")
        );
        assert_eq!(
            settings.oidc.app_client_id.as_deref(),
            Some("axon-test-app")
        );
        assert_eq!(
            settings.oidc.cli_client_id.as_deref(),
            Some("axon-test-cli")
        );
        assert_eq!(
            settings.oidc.scopes,
            ["openid", "profile", "email", "offline_access"]
        );
        assert!(has_gateway_shape(LOCAL_KEY));
        assert!(matches!(
            auth_settings("not a url", AuthMode::Oidc),
            Err(TestkitError::Url(_))
        ));
    }
}
