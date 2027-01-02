//! The routes. Each handler's `#[utoipa::path]` is collected by the routers below into the
//! `OpenAPI` document.
//!
//! The routes of `/api/v1` carry paths relative to it (`/me`): [`router`](crate::router) nests them
//! there, and whoever builds the document nests their description the same way. They come in two
//! groups, because only the second sits behind authentication.

pub(crate) mod admin;
pub(crate) mod admin_providers;
pub(crate) mod admin_teams;
pub(crate) mod auth_config;
pub(crate) mod gateway;
pub(crate) mod health;
pub(crate) mod invites;
pub(crate) mod keys;
pub(crate) mod me;
pub(crate) mod models;
pub(crate) mod problems;
#[expect(
    clippy::module_inception,
    reason = "the route endpoints live in their own module beside the others"
)]
pub(crate) mod routes;
pub(crate) mod teams;
pub(crate) mod tokens;

use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::state::ApiState;

/// `/health` and `/ready`, for the probes of a container.
pub(crate) fn probes() -> OpenApiRouter<ApiState> {
    OpenApiRouter::new()
        .routes(routes!(health::health))
        .routes(routes!(health::ready))
}

/// The routes of `/api/v1` that need no credential.
pub(crate) fn public() -> OpenApiRouter<ApiState> {
    OpenApiRouter::new().routes(routes!(auth_config::auth_config))
}

/// The routes of `/api/v1` that sit behind authentication, apart from the two invite routes (see
/// [`provisioning`]).
pub(crate) fn authenticated() -> OpenApiRouter<ApiState> {
    OpenApiRouter::new()
        .routes(routes!(me::me, me::delete_me))
        .routes(routes!(tokens::list_tokens, tokens::create_token))
        .routes(routes!(tokens::revoke_token))
        .routes(routes!(admin::list_users))
        .routes(routes!(
            admin::get_user,
            admin::update_user,
            admin::delete_user
        ))
        .routes(routes!(admin::audit_log))
        .routes(routes!(admin_providers::list_admin_providers))
        .routes(routes!(admin_providers::update_admin_provider))
        .routes(routes!(keys::list_personal_keys, keys::create_personal_key))
        .routes(routes!(
            keys::get_personal_key,
            keys::update_personal_key,
            keys::delete_personal_key
        ))
        .routes(routes!(keys::rotate_personal_key))
        .routes(routes!(keys::check_personal_key))
        .routes(routes!(admin_teams::list_ownerless_teams))
        .routes(routes!(admin_teams::make_team_owner))
        .routes(routes!(admin_teams::remove_team_owner))
        .routes(routes!(admin_teams::delete_ownerless_team))
        .routes(routes!(teams::list_teams, teams::create_team))
        .routes(routes!(
            teams::get_team,
            teams::rename_team,
            teams::delete_team
        ))
        .routes(routes!(teams::list_invites, teams::create_invite))
        .routes(routes!(teams::revoke_invite))
        .routes(routes!(keys::list_team_keys, keys::create_team_key))
        .routes(routes!(
            keys::get_team_key,
            keys::update_team_key,
            keys::delete_team_key
        ))
        .routes(routes!(keys::rotate_team_key))
        .routes(routes!(keys::check_team_key))
        .routes(routes!(
            routes::list_personal_routes,
            routes::create_personal_route
        ))
        .routes(routes!(
            routes::get_personal_route,
            routes::update_personal_route,
            routes::delete_personal_route
        ))
        .routes(routes!(routes::list_team_routes, routes::create_team_route))
        .routes(routes!(
            routes::get_team_route,
            routes::update_team_route,
            routes::delete_team_route
        ))
        .routes(routes!(models::list_models))
        .routes(routes!(models::list_personal_key_models))
        .routes(routes!(models::list_team_key_models))
        .routes(routes!(teams::set_member_role, teams::remove_member))
}

/// The two invite routes of `/api/v1`. They sit behind authentication like [`authenticated`], and
/// outside it sits the provisioning rate limit, which a request that carries an invite code must
/// pass first. The document of the API lists them with the others.
pub(crate) fn provisioning() -> OpenApiRouter<ApiState> {
    OpenApiRouter::new()
        .routes(routes!(invites::inspect_invite))
        .routes(routes!(invites::redeem_invite))
}
