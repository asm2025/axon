//! The API client: a checked base URL, the requests it sends and the responses it decodes.

use axon_core::wire::{AuthConfig, Health};
use axon_http::header::{AUTHORIZATION, CONTENT_TYPE};
use axon_http::{HttpClient, HttpOptions, Method, Response, Url, read_json};
use secrecy::{ExposeSecret, SecretString};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{ClientError, response_error};
use crate::url_rule::checked_base;

/// The client of one server: its checked base URL and the HTTP client that sends its requests.
#[derive(Clone)]
pub struct AxonClient {
    base: Url,
    http: HttpClient,
}

impl AxonClient {
    /// Builds a client for `base`, which must pass [`check_url`](crate::check_url). The base keeps
    /// its path, with exactly one trailing `/`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::InsecureUrl`] when `base` fails the URL rule, and
    /// [`ClientError::Build`] when the HTTP client cannot be built from `options`.
    pub fn new(base: Url, options: &HttpOptions) -> Result<Self, ClientError> {
        let base = checked_base(base)?;
        let http = HttpClient::new(options)?;
        Ok(Self { base, http })
    }

    /// The base URL, checked and ending with `/`.
    #[must_use]
    pub fn base_url(&self) -> &Url {
        &self.base
    }

    /// The HTTP client the requests go through.
    #[must_use]
    pub fn http(&self) -> &HttpClient {
        &self.http
    }

    /// The server's sign-in configuration (`GET /api/v1/auth/config`).
    ///
    /// # Errors
    ///
    /// Returns the errors of sending the request, and [`ClientError::Http`] with
    /// `HttpError::Decode` when the body is not an `AuthConfig`.
    pub async fn auth_config(&self) -> Result<AuthConfig, ClientError> {
        let response = self.send(&Call::get("api/v1/auth/config"), None).await?;
        decode(response).await
    }

    /// The server's liveness answer (`GET /health`).
    ///
    /// # Errors
    ///
    /// Returns the errors of sending the request, and [`ClientError::Http`] with
    /// `HttpError::Decode` when the body is not a `Health`.
    pub async fn health(&self) -> Result<Health, ClientError> {
        let response = self.send(&Call::get("health"), None).await?;
        decode(response).await
    }

    /// The server's readiness answer (`GET /ready`).
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Api`] when the server answers 503 with a problem document, the
    /// errors of sending the request, and [`ClientError::Http`] with `HttpError::Decode` when the
    /// body is not a `Health`.
    pub async fn ready(&self) -> Result<Health, ClientError> {
        let response = self.send(&Call::get("ready"), None).await?;
        decode(response).await
    }

    /// Sends `call`, with `bearer` as the `Authorization: Bearer` credential when given, and
    /// returns a 2xx response.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Api`] or [`ClientError::UnexpectedStatus`] for any other status, and
    /// [`ClientError::Http`] when the request cannot be sent or the response cannot be read.
    pub(crate) async fn send(
        &self,
        call: &Call,
        bearer: Option<&SecretString>,
    ) -> Result<Response, ClientError> {
        let mut url = self
            .base
            .join(&call.path)
            .map_err(|_| ClientError::Encode)?;
        if !call.query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (name, value) in &call.query {
                pairs.append_pair(name, value);
            }
        }

        let mut request = self.http.request(call.method.clone(), url);
        if let Some(secret) = bearer {
            request = request.header(AUTHORIZATION, format!("Bearer {}", secret.expose_secret()));
        }
        if let Some(body) = &call.body {
            request = request
                .header(CONTENT_TYPE, "application/json")
                .body(body.clone());
        }

        let response = self.http.send(request).await?;
        if response.status().is_success() {
            Ok(response)
        } else {
            Err(response_error(response).await)
        }
    }
}

/// A request to the API, before it is sent. A `path` is relative to the base URL; a leading `/`
/// is trimmed so the base URL's path is kept, and a path that cannot be joined to the base URL
/// reports [`ClientError::Encode`]. The JSON body is serialized once, so a request rebuilt after a
/// refresh carries the same bytes.
#[derive(Clone)]
pub(crate) struct Call {
    method: Method,
    path: String,
    query: Vec<(&'static str, String)>,
    body: Option<Vec<u8>>,
}

impl Call {
    /// A `GET` request for `path`, relative to the base URL. A leading `/` is trimmed.
    #[must_use]
    pub(crate) fn get(path: impl Into<String>) -> Self {
        Self::new(Method::GET, path)
    }

    /// A `DELETE` request for `path`, relative to the base URL. A leading `/` is trimmed.
    #[must_use]
    pub(crate) fn delete(path: impl Into<String>) -> Self {
        Self::new(Method::DELETE, path)
    }

    fn new(method: Method, path: impl Into<String>) -> Self {
        let path: String = path.into();
        // `Url::join` resolves a leading `/` against the origin root, which would drop the base
        // URL's path.
        let path = path.trim_start_matches('/').to_owned();
        Self {
            method,
            path,
            query: Vec::new(),
            body: None,
        }
    }

    /// Replaces the request's method.
    #[must_use]
    pub(crate) fn method(mut self, method: Method) -> Self {
        self.method = method;
        self
    }

    /// Adds a query parameter. The value is percent-encoded when the URL is built.
    #[must_use]
    pub(crate) fn query(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.query.push((name, value.into()));
        self
    }

    /// Serializes `value` as the JSON body.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Encode`] when `value` cannot be serialized, such as a wire enum that
    /// holds `Unknown`.
    pub(crate) fn json(mut self, value: &impl Serialize) -> Result<Self, ClientError> {
        let body = serde_json::to_vec(value).map_err(|_| ClientError::Encode)?;
        self.body = Some(body);
        Ok(self)
    }
}

/// The JSON body of `response` as `T`.
///
/// # Errors
///
/// Returns [`ClientError::Http`] when the body cannot be read or is not the JSON of a `T`, with
/// `HttpError::Decode` in the latter case.
pub(crate) async fn decode<T: DeserializeOwned>(response: Response) -> Result<T, ClientError> {
    read_json(response).await.map_err(ClientError::Http)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use axon_core::wire::{AuthMode, ErrorCode, Problem, UserPatch, UserRole};
    use axon_http::testkit::test_options;
    use axon_http::{HttpError, Method, StatusCode, Url};
    use secrecy::SecretString;
    use serde_json::json;
    use wiremock::matchers::{body_json, header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::{AxonClient, Call};
    use crate::error::{ApiError, ClientError};

    fn client_for(base: &str) -> AxonClient {
        AxonClient::new(Url::parse(base).unwrap(), &test_options()).unwrap()
    }

    async fn serve_auth_config(server: &MockServer, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path("/api/v1/auth/config"))
            .respond_with(response)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn base_url_with_a_path_keeps_it() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/axon/api/v1/auth/config"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(r#"{"mode":"api_key"}"#, "application/json"),
            )
            .expect(3)
            .mount(&server)
            .await;

        for suffix in ["/axon", "/axon/"] {
            let client = client_for(&format!("{}{suffix}", server.uri()));
            assert_eq!(client.base_url().path(), "/axon/", "{suffix}");
            let config = client.auth_config().await.unwrap();
            assert_eq!(config.mode, AuthMode::ApiKey, "{suffix}");
        }
        let client = client_for(&format!("{}/axon", server.uri()));
        let call = Call::get("/api/v1/auth/config");
        assert_eq!(call.path, "api/v1/auth/config");
        let response = client.send(&call, None).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        server.verify().await;
    }

    #[tokio::test]
    async fn auth_config_decodes_both_modes() {
        let server = MockServer::start().await;
        let client = client_for(&server.uri());

        serve_auth_config(
            &server,
            ResponseTemplate::new(200).set_body_raw(
                json!({
                    "mode": "oidc",
                    "web_url": "https://web.example",
                    "oidc": {
                        "issuer": "https://idp.example",
                        "audiences": ["axon-api"],
                        "scopes": ["openid", "profile"],
                        "web_client_id": "axon-web",
                        "app_client_id": "axon-app",
                        "cli_client_id": "axon-cli",
                    }
                })
                .to_string(),
                "application/json",
            ),
        )
        .await;
        let config = client.auth_config().await.unwrap();
        assert_eq!(config.mode, AuthMode::Oidc);
        assert_eq!(config.web_url.as_deref(), Some("https://web.example"));
        let oidc = config.oidc.unwrap();
        assert_eq!(oidc.issuer, "https://idp.example");
        assert_eq!(oidc.cli_client_id.as_deref(), Some("axon-cli"));

        server.reset().await;
        serve_auth_config(
            &server,
            ResponseTemplate::new(200).set_body_raw(r#"{"mode":"api_key"}"#, "application/json"),
        )
        .await;
        let config = client.auth_config().await.unwrap();
        assert_eq!(config.mode, AuthMode::ApiKey);
        assert!(config.oidc.is_none());
        assert!(config.web_url.is_none());
    }

    #[tokio::test]
    async fn problems_become_api_errors() {
        let server = MockServer::start().await;
        let client = client_for(&server.uri());
        let body = json!({
            "type": "urn:axon:problem:rate_limited",
            "title": "Too many requests",
            "status": 429,
            "code": "rate_limited",
        });

        for content_type in [
            "application/problem+json",
            "Application/Problem+JSON; charset=utf-8",
        ] {
            server.reset().await;
            serve_auth_config(
                &server,
                ResponseTemplate::new(429)
                    .set_body_raw(body.to_string(), content_type)
                    .insert_header("retry-after", "7"),
            )
            .await;

            let error = client.auth_config().await.unwrap_err();
            let ClientError::Api(api) = &error else {
                panic!("expected Api error, got {error:?}");
            };
            assert_eq!(api.status, StatusCode::TOO_MANY_REQUESTS, "{content_type}");
            assert_eq!(api.problem.code, ErrorCode::RateLimited, "{content_type}");
            assert_eq!(
                api.retry_after,
                Some(Duration::from_secs(7)),
                "{content_type}"
            );
            assert_eq!(error.code(), Some(ErrorCode::RateLimited), "{content_type}");
        }
    }

    #[tokio::test]
    async fn a_proxy_error_page_is_unexpected_status() {
        let server = MockServer::start().await;
        serve_auth_config(
            &server,
            ResponseTemplate::new(502).set_body_raw("<html>Bad Gateway</html>", "text/html"),
        )
        .await;

        let error = client_for(&server.uri()).auth_config().await.unwrap_err();
        assert!(
            matches!(
                &error,
                ClientError::UnexpectedStatus { status } if *status == StatusCode::BAD_GATEWAY
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_redirect_to_another_origin_is_unexpected_status() {
        let server = MockServer::start().await;
        serve_auth_config(
            &server,
            ResponseTemplate::new(302).insert_header("location", "https://other.example/sso"),
        )
        .await;

        let error = client_for(&server.uri()).auth_config().await.unwrap_err();
        assert!(
            matches!(
                &error,
                ClientError::UnexpectedStatus { status } if *status == StatusCode::FOUND
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn an_unknown_problem_code_is_unknown() {
        let server = MockServer::start().await;
        let body = json!({
            "type": "urn:axon:problem:brand_new",
            "title": "Something new",
            "status": 404,
            "code": "brand_new",
        });
        serve_auth_config(
            &server,
            ResponseTemplate::new(404).set_body_raw(body.to_string(), "application/problem+json"),
        )
        .await;

        let error = client_for(&server.uri()).auth_config().await.unwrap_err();
        assert!(
            matches!(&error, ClientError::Api(api) if api.problem.code == ErrorCode::Unknown),
            "{error:?}"
        );
        assert_eq!(error.code(), Some(ErrorCode::Unknown));
    }

    #[tokio::test]
    async fn bad_json_is_a_decode_error() {
        let server = MockServer::start().await;
        serve_auth_config(
            &server,
            ResponseTemplate::new(200).set_body_raw("{", "application/json"),
        )
        .await;

        let error = client_for(&server.uri()).auth_config().await.unwrap_err();
        assert!(
            matches!(&error, ClientError::Http(HttpError::Decode { .. })),
            "{error:?}"
        );
    }

    #[test]
    fn unknown_enum_values_are_not_encoded() {
        let patch = UserPatch {
            role: Some(UserRole::Unknown),
            status: None,
        };
        let Err(error) = Call::get("api/v1/x").json(&patch) else {
            panic!("an unknown enum value was encoded")
        };
        assert!(matches!(&error, ClientError::Encode), "{error:?}");
        assert_eq!(error.to_string(), "the request cannot be encoded");
    }

    #[test]
    fn refresh_failed_keeps_the_code() {
        let api = ApiError {
            status: StatusCode::TOO_MANY_REQUESTS,
            problem: Problem {
                kind: "urn:axon:problem:rate_limited".to_owned(),
                title: "Too many requests".to_owned(),
                status: 429,
                code: ErrorCode::RateLimited,
                request_id: None,
                detail: None,
                teams: None,
                capability: None,
                resets_at: None,
                attempts: None,
            },
            retry_after: Some(Duration::from_secs(7)),
        };
        let inner = Arc::new(ClientError::Api(api));
        let error = ClientError::RefreshFailed(Arc::clone(&inner));

        assert_eq!(error.code(), Some(ErrorCode::RateLimited));
        let source = std::error::Error::source(&error).expect("the inner error is the source");
        let found = source
            .downcast_ref::<ClientError>()
            .expect("the source is the inner ClientError");
        assert!(std::ptr::eq(found, inner.as_ref()));

        let cloned = error.clone();
        assert_eq!(cloned.code(), Some(ErrorCode::RateLimited));
        let cloned_source =
            std::error::Error::source(&cloned).expect("the cloned error keeps its source");
        let cloned_found = cloned_source
            .downcast_ref::<ClientError>()
            .expect("the source is the inner ClientError");
        assert!(std::ptr::eq(cloned_found, inner.as_ref()));
    }

    #[tokio::test]
    async fn health_and_ready_decode_status_and_503_problem() {
        let server = MockServer::start().await;
        let client = client_for(&server.uri());
        Mock::given(method("GET"))
            .and(path("/health"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"status": "ok"})))
            .mount(&server)
            .await;
        let ready = json!({
            "type": "urn:axon:problem:service_unavailable",
            "title": "Service unavailable",
            "status": 503,
            "code": "service_unavailable",
        });
        Mock::given(method("GET"))
            .and(path("/ready"))
            .respond_with(
                ResponseTemplate::new(503)
                    .set_body_raw(ready.to_string(), "application/problem+json")
                    .insert_header("retry-after", "5"),
            )
            .mount(&server)
            .await;

        let health = client.health().await.unwrap();
        assert_eq!(health.status, "ok");

        let error = client.ready().await.unwrap_err();
        let ClientError::Api(api) = &error else {
            panic!("expected Api error, got {error:?}");
        };
        assert_eq!(api.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(api.problem.code, ErrorCode::ServiceUnavailable);
        assert_eq!(api.retry_after, Some(Duration::from_secs(5)));
    }

    #[tokio::test]
    async fn a_call_sends_method_query_body_and_bearer() {
        let server = MockServer::start().await;
        Mock::given(method("PATCH"))
            .and(path("/api/v1/x"))
            .and(query_param("page", "2"))
            .and(header("authorization", "Bearer secret-token"))
            .and(body_json(json!({"role": "member"})))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;

        let client = client_for(&server.uri());
        let bearer = SecretString::from("secret-token");
        assert_eq!(Call::delete("api/v1/x").method, Method::DELETE);
        let call = Call::get("api/v1/x")
            .method(Method::PATCH)
            .query("page", "2")
            .json(&json!({"role": "member"}))
            .unwrap();
        let response = client.send(&call, Some(&bearer)).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        server.verify().await;
    }
}
