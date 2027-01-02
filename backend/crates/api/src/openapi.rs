//! The `OpenAPI` description of the API, the spec endpoint that serves it, and Swagger UI.
//!
//! [`document`] is built from the same `OpenApiRouter`s that [`router`](crate::router) mounts, so
//! a route cannot be served without being described, and the routes of the test kit (plain axum
//! routes) are never in it. `backend/openapi.json` is that document, written by `cargo xtask
//! openapi`; it names placeholder identity-provider URLs (`https://idp.invalid/...`), because the
//! real ones belong to a deployment. `GET /api/openapi.json` serves the document with the
//! deployment's own endpoints and scopes patched in.

use std::sync::OnceLock;

use axon_config::{AuthMode, Environment};
use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::routing::get;
use url::Url;
use utoipa::openapi::security::{
    ApiKey, ApiKeyValue, AuthorizationCode, Flow, Http, HttpAuthScheme, OAuth2, Scopes,
    SecurityScheme,
};
use utoipa::openapi::{ComponentsBuilder, InfoBuilder, OpenApi, OpenApiBuilder, RefOr};
use utoipa_axum::router::OpenApiRouter;
use utoipa_swagger_ui::{Config, SwaggerUi, oauth};

use crate::routes;
use crate::state::ApiState;

/// Where the spec is served; Swagger UI reads it from here.
pub(crate) const SPEC_PATH: &str = "/api/openapi.json";

/// Where Swagger UI is served, in `development` and `qa`.
const DOCS_PATH: &str = "/docs";

/// The authorization endpoint of the committed document: no real provider is behind it.
const PLACEHOLDER_AUTHORIZE: &str = "https://idp.invalid/authorize";

/// The token endpoint of the committed document.
const PLACEHOLDER_TOKEN: &str = "https://idp.invalid/token";

/// The scopes of the committed document: the defaults of `auth.oidc.scopes`.
const PLACEHOLDER_SCOPES: [&str; 4] = ["openid", "profile", "email", "offline_access"];

/// The name of the `OAuth2` scheme of the handlers' `security(...)`.
const OIDC_SCHEME: &str = "oidc";

/// The name of the bearer scheme of the handlers' `security(...)`.
const BEARER_SCHEME: &str = "bearer";

/// The name of the `x-api-key` scheme of the gateway handlers' `security(...)`.
const API_KEY_SCHEME: &str = "api_key";

/// The file Swagger UI sends the identity provider back to, relative to `server.public_url`.
const REDIRECT_FILE: &str = "docs/oauth2-redirect.html";

/// The `OpenAPI` document of the API: `/api/v1/*`, `/health` and `/ready`, with the `oidc` and
/// `bearer` security schemes. The identity provider's URLs are placeholders; see the module
/// documentation.
#[must_use]
pub fn document() -> OpenApi {
    static DOCUMENT: OnceLock<OpenApi> = OnceLock::new();
    DOCUMENT.get_or_init(build).clone()
}

fn build() -> OpenApi {
    let base = OpenApiBuilder::new()
        .info(
            InfoBuilder::new()
                .title("axon")
                .version(env!("CARGO_PKG_VERSION"))
                .build(),
        )
        .components(Some(
            ComponentsBuilder::new()
                .security_scheme(
                    OIDC_SCHEME,
                    oidc_scheme(
                        PLACEHOLDER_AUTHORIZE,
                        PLACEHOLDER_TOKEN,
                        PLACEHOLDER_SCOPES.iter().map(|scope| (*scope).to_owned()),
                    ),
                )
                .security_scheme(BEARER_SCHEME, bearer_scheme())
                .security_scheme(API_KEY_SCHEME, api_key_scheme())
                .build(),
        ))
        .build();
    // The invite routes are in a router of their own because of their layer order, not because they
    // are described apart.
    let api = routes::public()
        .merge(routes::authenticated())
        .merge(routes::provisioning());
    OpenApiRouter::<ApiState>::with_openapi(base)
        .merge(routes::probes())
        .nest("/api/v1", api)
        .nest("/v1", routes::gateway::gateway())
        .into_openapi()
}

/// The sign-in of `oidc` mode: the authorization code flow with PKCE, which the web client and
/// Swagger UI use.
fn oidc_scheme(
    authorize: &str,
    token: &str,
    scopes: impl IntoIterator<Item = String>,
) -> SecurityScheme {
    let scopes: Scopes = scopes
        .into_iter()
        .map(|scope| {
            let description = scope_description(&scope);
            (scope, description)
        })
        .collect();
    SecurityScheme::OAuth2(OAuth2::with_description(
        [Flow::AuthorizationCode(AuthorizationCode::new(
            authorize, token, scopes,
        ))],
        "Sign in with the deployment's identity provider (authorization code with PKCE). \
         Send the access token as `Authorization: Bearer`.",
    ))
}

/// What a scope asks for, for the ones the defaults name; any other scope is described by its name.
fn scope_description(scope: &str) -> String {
    match scope {
        "openid" => "Sign in",
        "profile" => "Your name",
        "email" => "Your email address",
        "offline_access" => "Stay signed in with a refresh token",
        other => other,
    }
    .to_owned()
}

fn bearer_scheme() -> SecurityScheme {
    SecurityScheme::Http(Http::new(HttpAuthScheme::Bearer))
}

fn api_key_scheme() -> SecurityScheme {
    SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::new("x-api-key")))
}

/// `document()` with the endpoints of the identity provider and the scopes of `auth.oidc.scopes`
/// patched in. It is the document itself in `api_key` mode, and until discovery has loaded.
fn served(state: &ApiState) -> OpenApi {
    let mut document = document();
    let settings = &state.parts().settings;
    let endpoints = state
        .parts()
        .discovery
        .as_deref()
        .and_then(|discovery| discovery.loaded())
        .and_then(|loaded| {
            Some((
                loaded.authorization_endpoint.as_ref()?,
                loaded.token_endpoint.as_ref()?,
            ))
        });
    if let (AuthMode::Oidc, Some((authorize, token)), Some(components)) =
        (settings.auth.mode, endpoints, document.components.as_mut())
    {
        components.security_schemes.insert(
            OIDC_SCHEME.to_owned(),
            RefOr::T(oidc_scheme(
                authorize.as_str(),
                token.as_str(),
                settings.auth.oidc.scopes.iter().cloned(),
            )),
        );
    }
    document
}

async fn spec(State(state): State<ApiState>) -> Json<OpenApi> {
    Json(served(&state))
}

/// `GET /api/openapi.json` and, outside `production`, Swagger UI at `/docs`. Not behind
/// authentication: a client reads the spec to learn how to sign in. The caller puts the IP limit
/// around them.
pub(crate) fn routes(state: &ApiState) -> Router<ApiState> {
    let router = Router::new().route(SPEC_PATH, get(spec));
    match state.parts().environment {
        Environment::Development | Environment::Qa => router.merge(swagger_ui(state)),
        Environment::Production => router,
    }
}

/// Where Swagger UI sends the identity provider back to: `docs/oauth2-redirect.html` under
/// `public_url`, whether or not `public_url` ends in a slash (`https://h/app` and `https://h/app/`
/// both give `https://h/app/docs/oauth2-redirect.html`, and a URL of a host only gives
/// `https://h/docs/oauth2-redirect.html`).
///
/// # Errors
///
/// [`url::ParseError`] when `public_url` cannot be a base.
pub(crate) fn swagger_redirect(public_url: &Url) -> Result<Url, url::ParseError> {
    // A base without a trailing slash would lose its last path segment in the join.
    let mut base = public_url.clone();
    if !base.path().ends_with('/') {
        let path = format!("{}/", base.path());
        base.set_path(&path);
    }
    base.join(REDIRECT_FILE)
}

/// Swagger UI over the served spec, signing in with the web client and PKCE.
fn swagger_ui(state: &ApiState) -> Router<ApiState> {
    let settings = &state.parts().settings;
    let oidc = &settings.auth.oidc;
    let mut sign_in = oauth::Config::new()
        .scopes(oidc.scopes.clone())
        .use_pkce_with_authorization_code_grant(true);
    if let Some(client_id) = &oidc.web_client_id {
        sign_in = sign_in.client_id(client_id);
    }
    let mut config = Config::with_oauth_config([SPEC_PATH], sign_in);
    if let Some(public_url) = &settings.server.public_url {
        match swagger_redirect(public_url) {
            Ok(redirect) => config = config.oauth2_redirect_url(redirect),
            Err(error) => tracing::warn!(
                error = &error as &dyn std::error::Error,
                "server.public_url cannot take the Swagger UI redirect file; Swagger UI sign-in is left unconfigured"
            ),
        }
    }
    SwaggerUi::new(DOCS_PATH).config(config).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swagger_redirect_keeps_the_path_prefix_of_the_public_url() {
        for public_url in [
            "https://api.test/app",
            "https://api.test/app/",
            "https://api.test/app?x=1",
        ] {
            let url = Url::parse(public_url).unwrap();
            assert_eq!(
                swagger_redirect(&url).unwrap().as_str(),
                "https://api.test/app/docs/oauth2-redirect.html",
                "{public_url}"
            );
        }
        let deep = Url::parse("https://api.test/a/b").unwrap();
        assert_eq!(
            swagger_redirect(&deep).unwrap().as_str(),
            "https://api.test/a/b/docs/oauth2-redirect.html"
        );
    }

    #[test]
    fn swagger_redirect_joins_a_host_only_public_url() {
        for public_url in ["https://api.test", "https://api.test/"] {
            let url = Url::parse(public_url).unwrap();
            assert_eq!(
                swagger_redirect(&url).unwrap().as_str(),
                "https://api.test/docs/oauth2-redirect.html",
                "{public_url}"
            );
        }
    }
}
