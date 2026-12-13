//! The extractors that hand a handler the [`Principal`] the authentication middleware found.
//!
//! None of them authenticates: they read the request's extensions. A route that uses one without
//! sitting behind the middleware fails with a 500, never with access.

use std::future::{Future, ready};

use axon_auth::Principal;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;

use super::{active_principal, admin_principal, principal_of};
use crate::error::ApiError;
use crate::state::ApiState;

/// The principal of the request, whatever its status: a pending user reaches the routes that take
/// this, and only those.
pub struct Auth(pub Principal);

impl FromRequestParts<ApiState> for Auth {
    type Rejection = ApiError;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &ApiState,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> {
        ready(principal_of(parts).map(Self))
    }
}

/// The principal of an active user: 403 `account_pending` or `account_disabled` otherwise.
pub struct ActiveUser(pub Principal);

impl FromRequestParts<ApiState> for ActiveUser {
    type Rejection = ApiError;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &ApiState,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> {
        ready(active_principal(parts).map(Self))
    }
}

/// The principal of an active admin: what [`ActiveUser`] refuses, and 403 `forbidden` for a member.
pub struct RequireAdmin(pub Principal);

impl FromRequestParts<ApiState> for RequireAdmin {
    type Rejection = ApiError;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &ApiState,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> {
        ready(admin_principal(parts).map(Self))
    }
}

/// The principal of a request to a gateway route (`/v1`), where the middleware has already refused
/// a pending or disabled account. It checks the status again, so a route mounted on the wrong
/// group never hands a pending user through.
pub struct GatewayAuth(pub Principal);

impl FromRequestParts<ApiState> for GatewayAuth {
    type Rejection = ApiError;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &ApiState,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> {
        ready(active_principal(parts).map(Self))
    }
}
