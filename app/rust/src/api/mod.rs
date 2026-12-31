#![expect(unexpected_cfgs, reason = "the frb attribute macro emits codegen cfgs")]

//! The Dart-facing bridge API: session lifecycle, sign-in, sign-out, and the `/api/v1` methods.

pub mod types;

use std::collections::HashMap;
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

use axon_client::storage::{canonical_server_url, canonical_url_string};
use axon_client::{
    AxonClient, ClientKind, HttpOptions, LoopbackReceiver, OidcClient, RootSource, Session, Url,
};
use axon_core::wire::{
    CreateInviteRequest, CreateTeamRequest, DeleteMeRequest, DeleteTeamRequest, InviteCodeRequest,
    MakeTeamOwnerRequest, OwnerlessTeamQuery, RenameTeamRequest, SetMemberRoleRequest,
    UserListQuery, UserPatch,
};
use axon_core::{GatewayTokenId, TeamId, TeamInviteId, UserId};
use flutter_rust_bridge::{DartFnFuture, frb};
use secrecy::{ExposeSecret, SecretString};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

use crate::pending::{
    DesktopAuth, DesktopLogout, LOGOUT_TIMEOUT, MobileAuth, Pending, SIGN_IN_TIMEOUT,
};
use crate::store::{
    AppStore, BridgeBackend, CallbackBackend, build_store, platform_uses_file_lock,
};

pub use crate::error::{ApiError, ApiErrorKind, StorageError};
pub use types::*;

/// Initializes bridge state. Android's TLS verifier is initialized by the Kotlin `AxonTlsInit`
/// JNI hook before any TLS call, so this function has no platform work to do.
pub fn init_app() {}

fn default_http_options() -> HttpOptions {
    HttpOptions::new(
        RootSource::Platform,
        concat!("axon-app/", env!("CARGO_PKG_VERSION")),
    )
}

/// Validates and canonicalizes a server URL.
///
/// # Errors
///
/// Returns [`ApiErrorKind::InvalidUrl`] when the URL is invalid or insecure.
#[expect(
    clippy::needless_pass_by_value,
    reason = "flutter_rust_bridge exports owned String parameters"
)]
pub fn validate_server_url(raw: String) -> Result<String, ApiError> {
    let url = canonical_server_url(&raw)?;
    Ok(canonical_url_string(&url))
}

/// Reads the server's sign-in configuration without keeping a session.
///
/// # Errors
///
/// Returns the errors of the server URL, the HTTP request and decoding.
pub async fn discover_auth_config(server_url: String) -> Result<BridgeAuthConfig, ApiError> {
    let url = canonical_server_url(&server_url)?;
    let client = AxonClient::new(url, &default_http_options())?;
    Ok(client.auth_config().await?.into())
}

/// Creates one session over Dart's secure-storage callbacks.
///
/// # Errors
///
/// Returns [`ApiErrorKind::InvalidUrl`] for a bad server URL, and [`ApiErrorKind::Network`] when
/// the HTTP client cannot be built.
#[expect(
    clippy::needless_pass_by_value,
    reason = "flutter_rust_bridge exports owned String parameters"
)]
pub fn create_session(
    env: String,
    server_url: String,
    support_dir: String,
    get_secret: impl Fn(String) -> DartFnFuture<anyhow::Result<Option<String>>> + Send + Sync + 'static,
    set_secret: impl Fn(String, String) -> DartFnFuture<anyhow::Result<()>> + Send + Sync + 'static,
    delete_secret: impl Fn(String) -> DartFnFuture<anyhow::Result<()>> + Send + Sync + 'static,
) -> Result<AxonSession, ApiError> {
    let url = canonical_server_url(&server_url)?;
    let client = AxonClient::new(url.clone(), &default_http_options())?;
    let backend = BridgeBackend::Dart(CallbackBackend::new(get_secret, set_secret, delete_secret));
    let support_dir = PathBuf::from(support_dir);
    let store = build_store(&env, &url, &support_dir, backend, platform_uses_file_lock());
    Ok(AxonSession::new(
        client,
        store,
        SIGN_IN_TIMEOUT,
        LOGOUT_TIMEOUT,
        false,
    ))
}

/// One bridge session: the token store, the HTTP client and pending sign-in/sign-out waits.
#[frb(opaque)]
pub struct AxonSession {
    pub(crate) session: Session<AppStore>,
    pending: Pending,
    sign_in_timeout: Duration,
    logout_timeout: Duration,
    fail_logout_bind: bool,
}

impl AxonSession {
    pub(crate) fn new(
        client: AxonClient,
        store: AppStore,
        sign_in_timeout: Duration,
        logout_timeout: Duration,
        fail_logout_bind: bool,
    ) -> Self {
        Self {
            session: Session::new(client, store, ClientKind::App),
            pending: Pending::default(),
            sign_in_timeout,
            logout_timeout,
            fail_logout_bind,
        }
    }

    #[cfg(test)]
    pub(crate) fn pending_count(&self) -> usize {
        self.pending.count()
    }

    fn client(&self) -> &AxonClient {
        self.session.client()
    }

    /// Reads the server's sign-in configuration.
    ///
    /// # Errors
    ///
    /// Returns the errors of the HTTP request and decoding.
    pub async fn auth_config(&self) -> Result<BridgeAuthConfig, ApiError> {
        Ok(self.client().auth_config().await?.into())
    }

    /// Reads the server's liveness answer.
    ///
    /// # Errors
    ///
    /// Returns the errors of the HTTP request and decoding.
    pub async fn health(&self) -> Result<BridgeHealth, ApiError> {
        Ok(self.client().health().await?.into())
    }

    /// Reads the server's readiness answer.
    ///
    /// # Errors
    ///
    /// Returns the errors of the HTTP request and decoding.
    pub async fn ready(&self) -> Result<BridgeHealth, ApiError> {
        Ok(self.client().ready().await?.into())
    }

    /// Whether a session is stored.
    ///
    /// # Errors
    ///
    /// Returns [`ApiErrorKind::Storage`] when the store cannot be read.
    pub async fn is_signed_in(&self) -> Result<bool, ApiError> {
        Ok(self.session.is_signed_in().await?)
    }

    /// Validates `key` with the server and stores it when accepted.
    ///
    /// # Errors
    ///
    /// Returns the server's error for a refused key, or the storage error.
    pub async fn sign_in_with_api_key(&self, key: String) -> Result<(), ApiError> {
        self.session
            .sign_in_with_checked_api_key(SecretString::from(key))
            .await?;
        Ok(())
    }

    /// Starts a mobile PKCE sign-in for `redirect_uri`.
    ///
    /// # Errors
    ///
    /// Returns the errors of discovery, the URL or the random source.
    pub async fn start_mobile_pkce(
        &self,
        redirect_uri: String,
    ) -> Result<BridgePkceStart, ApiError> {
        let redirect = Url::parse(&redirect_uri).map_err(|_| {
            ApiError::fixed(ApiErrorKind::InvalidUrl, "the redirect URI is not valid")
        })?;
        let oidc = OidcClient::discover(self.client(), ClientKind::App).await?;
        let start = oidc.pkce(&redirect)?;
        let pending_id = self.pending.insert_mobile_auth(MobileAuth {
            pending: start.pending,
            oidc,
        });
        Ok(BridgePkceStart {
            pending_id: pending_id.to_string(),
            authorization_url: start.url.to_string(),
        })
    }

    /// Completes a mobile PKCE sign-in from the callback URL.
    ///
    /// # Errors
    ///
    /// Returns [`ApiErrorKind::Internal`] for an unknown pending id, [`ApiErrorKind::SignIn`] for
    /// a wrong state or invalid callback, and the errors of the token exchange and storage.
    pub async fn complete_mobile_pkce(
        &self,
        pending_id: String,
        callback_url: String,
    ) -> Result<(), ApiError> {
        let id = Uuid::parse_str(&pending_id)
            .map_err(|_| ApiError::internal("the sign-in is no longer pending"))?;
        let MobileAuth { pending, oidc } = self
            .pending
            .take_mobile_auth(id)
            .ok_or_else(|| ApiError::internal("the sign-in is no longer pending"))?;
        let callback = Url::parse(&callback_url).map_err(|_| {
            ApiError::fixed(ApiErrorKind::SignIn, "the sign-in callback is not valid")
        })?;
        let params: HashMap<String, String> = callback.query_pairs().into_owned().collect();
        if params.contains_key("error") {
            return Err(ApiError::fixed(
                ApiErrorKind::SignIn,
                "the identity provider refused the sign-in",
            ));
        }
        let code = params.get("code").ok_or_else(|| {
            ApiError::fixed(
                ApiErrorKind::SignIn,
                "the sign-in callback is missing the code parameter",
            )
        })?;
        let state = params.get("state").ok_or_else(|| {
            ApiError::fixed(
                ApiErrorKind::SignIn,
                "the sign-in callback is missing the state parameter",
            )
        })?;
        let tokens = pending.exchange(code, state).await?;
        self.session
            .sign_in_with_tokens_or_revoke(&oidc, tokens)
            .await?;
        Ok(())
    }

    /// Cancels a pending mobile PKCE sign-in. Unknown ids are harmless.
    ///
    /// # Errors
    ///
    /// This operation currently never fails.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "flutter_rust_bridge exports owned String parameters"
    )]
    pub fn cancel_mobile_pkce(&self, pending_id: String) -> Result<(), ApiError> {
        if let Ok(id) = Uuid::parse_str(&pending_id) {
            self.pending.cancel_mobile_auth(id);
        }
        Ok(())
    }

    /// Starts a desktop loopback PKCE sign-in.
    ///
    /// # Errors
    ///
    /// Returns the errors of discovery, the loopback listener and the random source.
    pub async fn start_desktop_pkce(&self) -> Result<BridgeDesktopPkceStart, ApiError> {
        let oidc = OidcClient::discover(self.client(), ClientKind::App).await?;
        let receiver = LoopbackReceiver::bind("/auth/callback").await?;
        let redirect = receiver.redirect_uri().clone();
        let start = oidc.pkce(&redirect)?;
        let pending_id = self.pending.insert_desktop_auth(DesktopAuth {
            receiver,
            pending: start.pending,
            oidc,
        });
        Ok(BridgeDesktopPkceStart {
            pending_id: pending_id.to_string(),
            authorization_url: start.url.to_string(),
        })
    }

    /// Waits for the desktop browser callback and saves the resulting session.
    ///
    /// # Errors
    ///
    /// Returns [`ApiErrorKind::Canceled`] when the wait was canceled or its id is unknown,
    /// [`ApiErrorKind::Timeout`] on timeout, and the errors of the callback, token exchange and
    /// storage.
    pub async fn wait_desktop_pkce(&self, pending_id: String) -> Result<(), ApiError> {
        let id = Uuid::parse_str(&pending_id).map_err(|_| ApiError::canceled())?;
        let (mut cancel, parts) = self
            .pending
            .take_desktop_auth(id)
            .ok_or_else(ApiError::canceled)?;
        let DesktopAuth {
            receiver,
            pending,
            oidc,
        } = parts;
        let callback = tokio::select! {
            biased;
            result = receiver.wait_authorization(&pending, self.sign_in_timeout) => {
                self.pending.finish_desktop_auth(id);
                result?
            }
            _ = &mut cancel => {
                self.pending.finish_desktop_auth(id);
                return Err(ApiError::canceled());
            }
        };
        let tokens = pending
            .exchange(
                callback.code.expose_secret(),
                callback.state.expose_secret(),
            )
            .await?;
        self.session
            .sign_in_with_tokens_or_revoke(&oidc, tokens)
            .await?;
        Ok(())
    }

    /// Cancels a pending desktop sign-in wait. Unknown ids are harmless.
    ///
    /// # Errors
    ///
    /// This operation currently never fails.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "flutter_rust_bridge exports owned String parameters"
    )]
    pub fn cancel_desktop_pkce(&self, pending_id: String) -> Result<(), ApiError> {
        if let Ok(id) = Uuid::parse_str(&pending_id) {
            self.pending.cancel_desktop_auth(id);
        }
        Ok(())
    }

    /// Signs out locally, revokes the refresh token, and starts the end-session redirect.
    ///
    /// With `logout_redirect_uri` as `None` this is the desktop loopback flow; with `Some` it uses
    /// the mobile private-use scheme URI.
    ///
    /// # Errors
    ///
    /// Returns [`ApiErrorKind::Storage`] when the local session cannot be cleared.
    pub async fn sign_out(
        &self,
        logout_redirect_uri: Option<String>,
    ) -> Result<BridgeSignOutResult, ApiError> {
        if let Some(uri) = logout_redirect_uri {
            return self.sign_out_mobile(&uri).await;
        }
        if self.fail_logout_bind {
            return self.sign_out_plain().await;
        }
        match LoopbackReceiver::bind("/auth/logout").await {
            Ok(receiver) => {
                let redirect = receiver.redirect_uri().clone();
                let outcome = self.session.sign_out_with_end_session(&redirect).await?;
                let result = BridgeSignOutResult {
                    was_signed_in: outcome.was_signed_in,
                    revocation: BridgeRevocation::from(outcome.revocation),
                    end_session_url: outcome.end_session.as_ref().map(|end| end.url.to_string()),
                    logout_pending_id: None,
                };
                if let Some(end_session) = outcome.end_session {
                    let id = self.pending.insert_desktop_logout(DesktopLogout {
                        receiver,
                        end_session,
                    });
                    Ok(BridgeSignOutResult {
                        logout_pending_id: Some(id.to_string()),
                        ..result
                    })
                } else {
                    drop(receiver);
                    Ok(result)
                }
            }
            Err(_) => self.sign_out_plain().await,
        }
    }

    /// Signs out locally without starting a browser end-session redirect.
    ///
    /// Used by server switching, where the old session is cleared before the new server URL is
    /// saved. The refresh token is still revoked when the provider names a revocation endpoint.
    ///
    /// # Errors
    ///
    /// Returns [`ApiErrorKind::Storage`] when the local session cannot be cleared.
    pub async fn sign_out_local(&self) -> Result<BridgeSignOutResult, ApiError> {
        self.sign_out_plain().await
    }

    async fn sign_out_mobile(
        &self,
        logout_redirect_uri: &str,
    ) -> Result<BridgeSignOutResult, ApiError> {
        let Ok(redirect) = Url::parse(logout_redirect_uri) else {
            return self.sign_out_plain().await;
        };
        let outcome = self.session.sign_out_with_end_session(&redirect).await?;
        let result = BridgeSignOutResult {
            was_signed_in: outcome.was_signed_in,
            revocation: BridgeRevocation::from(outcome.revocation),
            end_session_url: outcome.end_session.as_ref().map(|end| end.url.to_string()),
            logout_pending_id: None,
        };
        if let Some(end_session) = outcome.end_session {
            let id = self.pending.insert_mobile_logout(end_session);
            Ok(BridgeSignOutResult {
                logout_pending_id: Some(id.to_string()),
                ..result
            })
        } else {
            Ok(result)
        }
    }

    async fn sign_out_plain(&self) -> Result<BridgeSignOutResult, ApiError> {
        let outcome = self.session.sign_out().await?;
        Ok(BridgeSignOutResult {
            was_signed_in: outcome.was_signed_in,
            revocation: BridgeRevocation::from(outcome.revocation),
            end_session_url: None,
            logout_pending_id: None,
        })
    }

    /// Waits for the desktop post-logout redirect and checks its `state`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiErrorKind::Canceled`] when canceled, [`ApiErrorKind::Timeout`] on timeout,
    /// and [`ApiErrorKind::SignIn`] for a wrong or missing state.
    pub async fn wait_desktop_logout(&self, pending_id: String) -> Result<(), ApiError> {
        let id = Uuid::parse_str(&pending_id).map_err(|_| ApiError::canceled())?;
        let (mut cancel, parts) = self
            .pending
            .take_desktop_logout(id)
            .ok_or_else(ApiError::canceled)?;
        let DesktopLogout {
            receiver,
            end_session,
        } = parts;
        let callback = tokio::select! {
            biased;
            result = receiver.wait_logout(self.logout_timeout) => {
                self.pending.finish_desktop_logout(id);
                result?
            }
            _ = &mut cancel => {
                self.pending.finish_desktop_logout(id);
                return Err(ApiError::canceled());
            }
        };
        match callback.state {
            Some(state) if end_session.verify_state(state.expose_secret()).is_ok() => Ok(()),
            _ => Err(ApiError::wrong_state()),
        }
    }

    /// Cancels a pending desktop sign-out wait. Unknown ids are harmless.
    ///
    /// # Errors
    ///
    /// This operation currently never fails.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "flutter_rust_bridge exports owned String parameters"
    )]
    pub fn cancel_desktop_logout(&self, pending_id: String) -> Result<(), ApiError> {
        if let Ok(id) = Uuid::parse_str(&pending_id) {
            self.pending.cancel_desktop_logout(id);
        }
        Ok(())
    }

    /// Cancels a pending mobile sign-out without completing it. Unknown ids are harmless.
    ///
    /// # Errors
    ///
    /// This operation currently never fails.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "flutter_rust_bridge exports owned String parameters"
    )]
    pub fn cancel_mobile_logout(&self, pending_id: String) -> Result<(), ApiError> {
        if let Ok(id) = Uuid::parse_str(&pending_id) {
            self.pending.cancel_mobile_logout(id);
        }
        Ok(())
    }

    /// Completes a mobile sign-out from the callback URL and checks its `state`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiErrorKind::Internal`] for an unknown pending id and [`ApiErrorKind::SignIn`]
    /// for a missing or wrong state.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "flutter_rust_bridge exports owned String parameters"
    )]
    pub fn complete_mobile_logout(
        &self,
        pending_id: String,
        callback_url: String,
    ) -> Result<(), ApiError> {
        let id = Uuid::parse_str(&pending_id)
            .map_err(|_| ApiError::internal("the sign-out is no longer pending"))?;
        let end_session = self
            .pending
            .take_mobile_logout(id)
            .ok_or_else(|| ApiError::internal("the sign-out is no longer pending"))?;
        let callback = Url::parse(&callback_url).map_err(|_| ApiError::wrong_state())?;
        let state = callback
            .query_pairs()
            .find(|(name, _)| name == "state")
            .map(|(_, value)| value.into_owned())
            .ok_or_else(ApiError::wrong_state)?;
        end_session
            .verify_state(&state)
            .map_err(|_| ApiError::wrong_state())
    }

    /// The signed-in user.
    ///
    /// # Errors
    ///
    /// Returns the errors of the session request.
    pub async fn me(&self) -> Result<BridgeMe, ApiError> {
        Ok(self.session.me().await?.into())
    }

    /// Deletes the signed-in user's account.
    ///
    /// # Errors
    ///
    /// Returns the errors of the session request.
    pub async fn delete_me(&self, confirm_display_name: String) -> Result<(), ApiError> {
        self.session
            .delete_me(&DeleteMeRequest {
                confirm_display_name,
            })
            .await?;
        Ok(())
    }

    /// The signed-in user's gateway tokens.
    ///
    /// # Errors
    ///
    /// Returns the errors of the session request.
    pub async fn tokens(&self) -> Result<Vec<BridgeToken>, ApiError> {
        Ok(self
            .session
            .tokens()
            .await?
            .into_iter()
            .map(BridgeToken::from)
            .collect())
    }

    /// Creates a gateway token.
    ///
    /// # Errors
    ///
    /// Returns the errors of the request encoding, the session request and the timestamp.
    pub async fn create_token(
        &self,
        name: String,
        team_id: Option<String>,
        expires_at: Option<String>,
    ) -> Result<BridgeCreatedToken, ApiError> {
        let team_id: Option<TeamId> = team_id.as_deref().map(parse_id).transpose()?;
        let expires_at = expires_at.as_deref().map(parse_time).transpose()?;
        Ok(self
            .session
            .create_token(&axon_core::wire::CreateTokenRequest {
                name,
                team_id,
                expires_at,
            })
            .await?
            .into())
    }

    /// Revokes a gateway token.
    ///
    /// # Errors
    ///
    /// Returns the errors of the id and the session request.
    pub async fn revoke_token(&self, id: String) -> Result<(), ApiError> {
        let id: GatewayTokenId = parse_id(&id)?;
        self.session.revoke_token(id).await?;
        Ok(())
    }

    /// The signed-in user's teams.
    ///
    /// # Errors
    ///
    /// Returns the errors of the session request.
    pub async fn teams(&self) -> Result<Vec<BridgeTeamMembership>, ApiError> {
        Ok(self
            .session
            .teams()
            .await?
            .into_iter()
            .map(BridgeTeamMembership::from)
            .collect())
    }

    /// Creates a team.
    ///
    /// # Errors
    ///
    /// Returns the errors of the session request.
    pub async fn create_team(&self, name: String) -> Result<BridgeTeam, ApiError> {
        Ok(self
            .session
            .create_team(&CreateTeamRequest { name })
            .await?
            .into())
    }

    /// A team with its members.
    ///
    /// # Errors
    ///
    /// Returns the errors of the id and the session request.
    pub async fn team(&self, id: String) -> Result<BridgeTeamDetail, ApiError> {
        let id: TeamId = parse_id(&id)?;
        Ok(self.session.team(id).await?.into())
    }

    /// Renames a team.
    ///
    /// # Errors
    ///
    /// Returns the errors of the id and the session request.
    pub async fn rename_team(&self, id: String, name: String) -> Result<BridgeTeam, ApiError> {
        let id: TeamId = parse_id(&id)?;
        Ok(self
            .session
            .rename_team(id, &RenameTeamRequest { name })
            .await?
            .into())
    }

    /// Deletes a team.
    ///
    /// # Errors
    ///
    /// Returns the errors of the id and the session request.
    pub async fn delete_team(&self, id: String, confirm_name: String) -> Result<(), ApiError> {
        let id: TeamId = parse_id(&id)?;
        self.session
            .delete_team(id, &DeleteTeamRequest { confirm_name })
            .await?;
        Ok(())
    }

    /// The open invites of a team.
    ///
    /// # Errors
    ///
    /// Returns the errors of the id and the session request.
    pub async fn invites(&self, id: String) -> Result<Vec<BridgeInvite>, ApiError> {
        let id: TeamId = parse_id(&id)?;
        Ok(self
            .session
            .invites(id)
            .await?
            .into_iter()
            .map(BridgeInvite::from)
            .collect())
    }

    /// Creates an invite to a team.
    ///
    /// # Errors
    ///
    /// Returns the errors of the id and the session request.
    pub async fn create_invite(
        &self,
        id: String,
        email: Option<String>,
    ) -> Result<BridgeCreatedInvite, ApiError> {
        let id: TeamId = parse_id(&id)?;
        Ok(self
            .session
            .create_invite(id, &CreateInviteRequest { email })
            .await?
            .into())
    }

    /// Revokes an invite.
    ///
    /// # Errors
    ///
    /// Returns the errors of the ids and the session request.
    pub async fn revoke_invite(&self, id: String, invite_id: String) -> Result<(), ApiError> {
        let id: TeamId = parse_id(&id)?;
        let invite_id: TeamInviteId = parse_id(&invite_id)?;
        self.session.revoke_invite(id, invite_id).await?;
        Ok(())
    }

    /// Previews an invite code.
    ///
    /// # Errors
    ///
    /// Returns the errors of the session request.
    pub async fn inspect_invite(&self, code: String) -> Result<BridgeInvitePreview, ApiError> {
        Ok(self
            .session
            .inspect_invite(&InviteCodeRequest {
                code: axon_core::wire::Secret::new(code),
            })
            .await?
            .into())
    }

    /// Redeems an invite code.
    ///
    /// # Errors
    ///
    /// Returns the errors of the session request.
    pub async fn redeem_invite(&self, code: String) -> Result<BridgeTeamMembership, ApiError> {
        Ok(self
            .session
            .redeem_invite(&InviteCodeRequest {
                code: axon_core::wire::Secret::new(code),
            })
            .await?
            .into())
    }

    /// Changes a team member's role.
    ///
    /// # Errors
    ///
    /// Returns the errors of the ids and the session request.
    pub async fn set_member_role(
        &self,
        id: String,
        user_id: String,
        role: TeamRole,
    ) -> Result<(), ApiError> {
        let id: TeamId = parse_id(&id)?;
        let user_id: UserId = parse_id(&user_id)?;
        self.session
            .set_member_role(id, user_id, &SetMemberRoleRequest { role })
            .await?;
        Ok(())
    }

    /// Removes a team member.
    ///
    /// # Errors
    ///
    /// Returns the errors of the ids and the session request.
    pub async fn remove_member(&self, id: String, user_id: String) -> Result<(), ApiError> {
        let id: TeamId = parse_id(&id)?;
        let user_id: UserId = parse_id(&user_id)?;
        self.session.remove_member(id, user_id).await?;
        Ok(())
    }

    /// One page of users.
    ///
    /// # Errors
    ///
    /// Returns the errors of the session request.
    pub async fn users(
        &self,
        search: Option<String>,
        status: Option<UserStatus>,
        page: Option<u64>,
        page_size: Option<u64>,
    ) -> Result<BridgeUserPage, ApiError> {
        Ok(self
            .session
            .users(&UserListQuery {
                search,
                status,
                page,
                page_size,
            })
            .await?
            .into())
    }

    /// A user with their teams.
    ///
    /// # Errors
    ///
    /// Returns the errors of the id and the session request.
    pub async fn user(&self, id: String) -> Result<BridgeUserDetail, ApiError> {
        let id: UserId = parse_id(&id)?;
        Ok(self.session.user(id).await?.into())
    }

    /// Changes a user's role or status.
    ///
    /// # Errors
    ///
    /// Returns the errors of the id and the session request.
    pub async fn update_user(
        &self,
        id: String,
        role: Option<UserRole>,
        status: Option<UserStatus>,
    ) -> Result<BridgeUser, ApiError> {
        let id: UserId = parse_id(&id)?;
        Ok(self
            .session
            .update_user(id, &UserPatch { role, status })
            .await?
            .into())
    }

    /// Deletes a user.
    ///
    /// # Errors
    ///
    /// Returns the errors of the id and the session request.
    pub async fn delete_user(&self, id: String) -> Result<(), ApiError> {
        let id: UserId = parse_id(&id)?;
        self.session.delete_user(id).await?;
        Ok(())
    }

    /// One page of teams without an active owner.
    ///
    /// # Errors
    ///
    /// Returns the errors of the session request.
    pub async fn ownerless_teams(
        &self,
        page: Option<u64>,
        page_size: Option<u64>,
    ) -> Result<BridgeOwnerlessTeamPage, ApiError> {
        Ok(self
            .session
            .ownerless_teams(&OwnerlessTeamQuery { page, page_size })
            .await?
            .into())
    }

    /// Makes a team member an owner of a team without an active owner.
    ///
    /// # Errors
    ///
    /// Returns the errors of the ids and the session request.
    pub async fn make_team_owner(&self, id: String, user_id: String) -> Result<(), ApiError> {
        let id: TeamId = parse_id(&id)?;
        let user_id: UserId = parse_id(&user_id)?;
        self.session
            .make_team_owner(id, &MakeTeamOwnerRequest { user_id })
            .await?;
        Ok(())
    }

    /// Removes an owner from a team without an active owner.
    ///
    /// # Errors
    ///
    /// Returns the errors of the ids and the session request.
    pub async fn remove_team_owner(&self, id: String, user_id: String) -> Result<(), ApiError> {
        let id: TeamId = parse_id(&id)?;
        let user_id: UserId = parse_id(&user_id)?;
        self.session.remove_team_owner(id, user_id).await?;
        Ok(())
    }

    /// Deletes a team without an active owner.
    ///
    /// # Errors
    ///
    /// Returns the errors of the id and the session request.
    pub async fn delete_ownerless_team(
        &self,
        id: String,
        confirm_name: String,
    ) -> Result<(), ApiError> {
        let id: TeamId = parse_id(&id)?;
        self.session
            .delete_ownerless_team(id, &DeleteTeamRequest { confirm_name })
            .await?;
        Ok(())
    }
}

fn parse_id<T: FromStr>(raw: &str) -> Result<T, ApiError> {
    T::from_str(raw).map_err(|_| ApiError::internal("the request is not valid"))
}

fn parse_time(raw: &str) -> Result<OffsetDateTime, ApiError> {
    OffsetDateTime::parse(raw, &Rfc3339).map_err(|_| ApiError::internal("the time is not valid"))
}
