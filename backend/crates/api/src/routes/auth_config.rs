//! `GET /api/v1/auth/config`: what a client needs to sign in. No authentication.

use axon_config::AuthMode;
use axon_core::wire::{self, AuthConfig, Problem};
use axum::Json;
use axum::extract::State;

use crate::convert::{auth_mode, without_root_slash};
use crate::state::ApiState;

/// How clients sign in: the mode and, in `oidc` mode, the identity provider's issuer, the
/// audiences, the scopes to request and the client ids. Public: a client reads it before it has a
/// token.
#[utoipa::path(
    get,
    path = "/auth/config",
    tag = "auth",
    responses(
        (status = 200, description = "The sign-in configuration.", body = AuthConfig),
        (
            status = 429,
            description = "Too many requests from this address; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        )
    )
)]
pub(crate) async fn auth_config(State(state): State<ApiState>) -> Json<AuthConfig> {
    let settings = &state.parts().settings;
    let oidc = &settings.auth.oidc;
    let issuer = match settings.auth.mode {
        AuthMode::Oidc => oidc.issuer.as_ref(),
        AuthMode::ApiKey => None,
    };
    Json(AuthConfig {
        mode: auth_mode(settings.auth.mode),
        web_url: settings.server.web_url.as_ref().map(without_root_slash),
        oidc: issuer.map(|issuer| wire::OidcConfig {
            issuer: without_root_slash(issuer),
            audiences: oidc.audiences.clone(),
            scopes: oidc.scopes.clone(),
            web_client_id: oidc.web_client_id.clone(),
            app_client_id: oidc.app_client_id.clone(),
            cli_client_id: oidc.cli_client_id.clone(),
        }),
    })
}
