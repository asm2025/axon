//! Authentication: the middleware that turns a request's credential into a [`Principal`], and the
//! extractors that read what it found.
//!
//! The middleware sits on a group of routes, as a `route_layer`, and stores the principal in the
//! request's extensions, so that the user rate limit inside it can key on the user. On `/api/v1`
//! the credential is `Authorization: Bearer` only. On `/v1` it is `Authorization: Bearer`, else
//! `x-api-key`. A credential that is missing, or does not read as text, is 401.

mod extract;
mod scope;

use std::time::Duration;

use axon_auth::{Credential, Principal, RouteGroup};
use axon_core::OwnerScope;
use axon_core::wire::ErrorCode;
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, HeaderMap};
use axum::http::{HeaderName, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;
use secrecy::SecretString;

pub use extract::{ActiveUser, Auth, RequireAdmin};
pub use scope::{
    AXON_OWNER_HEADER, GatewayAuth, NeededTeamRole, Scope, TeamMemberRole, TeamOwner, TeamScope,
};

/// The owner scope of a gateway token, stored beside the principal by [`authenticate`].
#[derive(Clone, Copy, Debug)]
pub(super) struct GatewayTokenScope(pub OwnerScope);

use crate::error::ApiError;
use crate::layers::client_ip::ClientIp;
use crate::layers::rate_limit::ProvisioningAdmitted;
use crate::state::ApiState;

/// The header a gateway client may carry its credential in.
const API_KEY: HeaderName = HeaderName::from_static("x-api-key");

/// The scheme of `Authorization` that carries a credential, compared without regard to case.
const BEARER: &str = "bearer";

/// Authenticates the request for `group` and stores the [`Principal`] in its extensions.
///
/// A new subject's sign-in is limited like the requests that provision a user: the gate is the
/// provisioning limit for the client address, unless the request carries [`ProvisioningAdmitted`],
/// which an invite route's layer put there after it charged that limit, and then nothing is
/// charged twice.
///
/// # Errors
///
/// 401 `unauthenticated` for a missing or refused credential, and what [`ApiError`] makes of the
/// other [`AuthError`](axon_auth::AuthError)s: 403 for a gateway token on `/api/v1`, a pending
/// account on `/v1` and a disabled one, 429 for a refused sign-in, 503 while the database or the
/// signing keys are out of reach.
pub(crate) async fn authenticate(
    group: RouteGroup,
    State(state): State<ApiState>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let credential = read_credential(request.headers(), group)
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthenticated))?;
    let admitted = request.extensions().get::<ProvisioningAdmitted>().is_some();
    let client = ClientIp::of(&request);
    let limiters = state.limiters();
    let gate = move || -> Result<(), Duration> {
        if admitted {
            Ok(())
        } else {
            limiters.provisioning_gate(client)
        }
    };
    let authenticated = state
        .parts()
        .authenticator
        .authenticate_gated(&credential, group, &gate)
        .await?;
    request.extensions_mut().insert(authenticated.principal);
    if let Some(scope) = authenticated.token_scope {
        request.extensions_mut().insert(GatewayTokenScope(scope));
    }
    Ok(next.run(request).await)
}

/// The credential a request carries for `group`, read into a secret at once. `None` for none, an
/// empty one, or one that is not text.
///
/// On `/v1`, an `Authorization` header that is not a usable `Bearer` (another scheme, or no token)
/// falls through to `x-api-key`. That is safe: the header is never used as a credential in its own
/// right, whatever it holds is not looked at, and the key must pass the same authentication as any
/// bearer. On `/api/v1` the key is never read, so the same header is simply 401.
fn read_credential(headers: &HeaderMap, group: RouteGroup) -> Option<Credential> {
    let from_authorization = headers.get(AUTHORIZATION).and_then(bearer);
    let value = match group {
        RouteGroup::Api => from_authorization,
        RouteGroup::Gateway => from_authorization.or_else(|| text(headers.get(API_KEY)?)),
    }?;
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    Some(Credential::new(SecretString::from(value.to_owned())))
}

/// A credential header's value as UTF-8 text; `None` for bytes that are not. Both credential
/// headers read it the same way, so a token outside ASCII gets the same answer from either.
fn text(value: &HeaderValue) -> Option<&str> {
    std::str::from_utf8(value.as_bytes()).ok()
}

/// The token of an `Authorization: Bearer <token>` value; `None` for another scheme or an empty
/// token, so that on `/v1` an empty `Bearer` falls through to `x-api-key` like any other header that
/// is not a usable bearer.
fn bearer(value: &HeaderValue) -> Option<&str> {
    let value = text(value)?;
    let (scheme, token) = value.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case(BEARER) && !token.is_empty()).then_some(token)
}

/// The principal that [`authenticate`] stored, or the fault of a route that sits outside it.
pub(super) fn principal_of(parts: &axum::http::request::Parts) -> Result<Principal, ApiError> {
    parts.extensions.get::<Principal>().cloned().ok_or_else(|| {
        // A route that reads a principal but is not behind the middleware: ours to fix, never the
        // client's, so it fails closed.
        tracing::error!("a route reads the principal outside authentication");
        ApiError::new(ErrorCode::Internal)
    })
}

/// The principal of an active user: [`principal_of`], and 403 `account_pending` or
/// `account_disabled` for any other.
pub(super) fn active_principal(parts: &axum::http::request::Parts) -> Result<Principal, ApiError> {
    let principal = principal_of(parts)?;
    principal.require_active()?;
    Ok(principal)
}

/// The principal of an active admin: [`active_principal`], and 403 `forbidden` for a member.
pub(super) fn admin_principal(parts: &axum::http::request::Parts) -> Result<Principal, ApiError> {
    let principal = principal_of(parts)?;
    principal.require_admin()?;
    Ok(principal)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.insert(
                HeaderName::from_static(name),
                HeaderValue::from_static(value),
            );
        }
        headers
    }

    fn present(headers: &HeaderMap, group: RouteGroup) -> bool {
        read_credential(headers, group).is_some()
    }

    #[test]
    fn api_reads_the_bearer_only() {
        let bearer = headers(&[("authorization", "Bearer abc")]);
        let lower = headers(&[("authorization", "bearer abc")]);
        let key = headers(&[("x-api-key", "abc")]);
        let basic = headers(&[("authorization", "Basic YTpi")]);

        assert!(present(&bearer, RouteGroup::Api));
        assert!(present(&lower, RouteGroup::Api));
        assert!(!present(&key, RouteGroup::Api));
        assert!(!present(&basic, RouteGroup::Api));
        assert!(!present(&HeaderMap::new(), RouteGroup::Api));
    }

    #[test]
    fn gateway_reads_the_bearer_then_the_api_key() {
        let key = headers(&[("x-api-key", "abc")]);
        let both = headers(&[("authorization", "Bearer abc"), ("x-api-key", "other")]);
        let basic_and_key = headers(&[("authorization", "Basic YTpi"), ("x-api-key", "abc")]);
        let basic = headers(&[("authorization", "Basic YTpi")]);

        assert!(present(&key, RouteGroup::Gateway));
        assert!(present(&both, RouteGroup::Gateway));
        assert!(present(&basic_and_key, RouteGroup::Gateway));
        assert!(!present(&basic, RouteGroup::Gateway));
        assert!(!present(&HeaderMap::new(), RouteGroup::Gateway));
    }

    #[test]
    fn an_empty_bearer_falls_through_to_the_api_key_on_the_gateway() {
        for empty in ["Bearer ", "Bearer    ", "Bearer \t"] {
            let with_key = headers(&[("authorization", empty), ("x-api-key", "abc")]);
            assert!(present(&with_key, RouteGroup::Gateway), "{empty:?}");
            assert!(
                bearer(&HeaderValue::from_static(empty)).is_none(),
                "{empty:?}"
            );
            // On `/api/v1` there is no key to fall to.
            assert!(!present(&with_key, RouteGroup::Api), "{empty:?}");
        }
    }

    #[test]
    fn a_utf8_bearer_token_is_read() {
        let token = "Bearer axk_中中";
        let value = HeaderValue::from_bytes(token.as_bytes()).unwrap();

        assert_eq!(bearer(&value), Some("axk_中中"));
    }

    #[test]
    fn a_utf8_api_key_is_read_like_a_utf8_bearer() {
        let mut key = HeaderMap::new();
        key.insert(
            API_KEY,
            HeaderValue::from_bytes("axk_中中".as_bytes()).unwrap(),
        );

        assert!(present(&key, RouteGroup::Gateway));
        assert!(!present(&key, RouteGroup::Api));

        let mut binary = HeaderMap::new();
        binary.insert(API_KEY, HeaderValue::from_bytes(b"\xff\xfe").unwrap());
        assert!(!present(&binary, RouteGroup::Gateway));
    }

    #[test]
    fn an_empty_or_unreadable_credential_is_none() {
        let empty = headers(&[("authorization", "Bearer ")]);
        let blank_key = headers(&[("x-api-key", "  ")]);
        assert!(!present(&empty, RouteGroup::Api));
        assert!(!present(&blank_key, RouteGroup::Gateway));
        assert!(!present(&empty, RouteGroup::Gateway));

        let mut binary = HeaderMap::new();
        binary.insert(
            AUTHORIZATION,
            HeaderValue::from_bytes(b"Bearer \xff\xfe").unwrap(),
        );
        assert!(!present(&binary, RouteGroup::Api));
    }
}
