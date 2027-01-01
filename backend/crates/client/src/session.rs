//! The signed-in session: the stored credential, the single-flight refresh and the 401 retry.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use axon_core::wire::{AuthMode, ErrorCode, Me, OidcConfig};
use axon_core::{Clock, SystemClock};
use axon_http::{Response, StatusCode, Url};
use secrecy::{ExposeSecret, SecretString};
use serde::de::DeserializeOwned;
use time::OffsetDateTime;
use tokio::sync::{Mutex, RwLock};
use tracing::debug;

use crate::client::{AxonClient, Call, decode};
use crate::error::{ClientError, ClientKind, OAuthError};
use crate::oidc::{EndSession, OidcClient, Revocation, TokenSet};
use crate::store::{MemoryStore, StoredSession, TokenStore};

/// How close to its expiry an access token is refreshed before a request is sent. For an access
/// token this session obtained itself with a lifetime under twice this skew, half its lifetime is
/// used instead, so a short-lived token is not refreshed before every request.
pub const REFRESH_SKEW: Duration = Duration::from_secs(30);

/// How long sign-out waits for resolving the identity provider and revoking the refresh token.
const SIGN_OUT_TIMEOUT: Duration = Duration::from_secs(10);

/// How sign-out ended: whether there was a session, how revoking its refresh token ended, and the
/// provider's end-session URL when one was asked for and the provider names an endpoint.
#[derive(Debug)]
pub struct SignOutOutcome {
    /// Whether a session was stored before sign-out.
    pub was_signed_in: bool,
    /// Whether the refresh token was revoked.
    pub revocation: Revocation,
    /// The end-session URL, when one was asked for and built.
    pub end_session: Option<EndSession>,
}

/// The signed-in session over a token [`TokenStore`]: it attaches the stored credential to each
/// request, refreshes it when it is about to expire or the server answers 401, and keeps the
/// refresh single flight across tasks and across processes.
pub struct Session<S: TokenStore> {
    client: AxonClient,
    store: S,
    kind: ClientKind,
    clock: Arc<dyn Clock>,
    cached: Mutex<Option<StoredSession>>,
    gate: Mutex<RefreshState>,
    attempts: AtomicU64,
    oidc: RwLock<Option<OidcClient>>,
    /// The last access token this session obtained, with the skew its lifetime calls for. A
    /// `std` mutex: it is never held across an `await`.
    issued: StdMutex<Option<Issued>>,
    /// The deadline sign-out gives resolving the provider and revoking.
    sign_out_timeout: Duration,
}

/// What the in-process refresh gate remembers about the last attempt.
struct RefreshState {
    last_failure: Option<Arc<ClientError>>,
    /// Whether `last_failure` came after the grant rotated the session and it could not be saved;
    /// the rotated session is cached in memory.
    last_failure_after_grant: bool,
    /// A rotated session the store could not save, while the store may still hold the spent
    /// refresh token it replaced.
    unsaved: Option<Unsaved>,
}

/// A rotated session that is held in memory only.
struct Unsaved {
    /// The refresh token the store holds: the identity provider has already spent it, so it must
    /// never be presented again.
    spent_refresh_token: SecretString,
    /// The session the grant returned.
    rotated: StoredSession,
}

/// An access token this session obtained, and how close to its expiry it is refreshed.
struct Issued {
    access_token: SecretString,
    skew: time::Duration,
}

impl RefreshState {
    fn clear_failure(&mut self) {
        self.last_failure = None;
        self.last_failure_after_grant = false;
    }
}

/// Why a refresh runs: before a request whose token is not fresh, or after a 401.
#[derive(Clone, Copy)]
enum Cause {
    Early,
    Unauthorized,
}

/// How a refresh ended.
enum RefreshResult {
    /// This call ran the grant and saved what it returned.
    Rotated,
    /// Another task or process had already refreshed or signed in again.
    Adopted,
    /// The refresh was refused; the store and the cache are cleared.
    Refused,
    /// This call ran the grant and it failed.
    Failed(ClientError),
    /// This call ran the grant, got new tokens, but could not save them; the rotated session is
    /// cached in memory.
    SaveFailed(ClientError),
    /// An attempt another call ran while this call waited failed; the error is shared.
    SharedFailure(Arc<ClientError>),
    /// Another call's grant rotated the session but could not save it; the error is shared and
    /// the rotated session is cached in memory.
    SharedSaveFailure(Arc<ClientError>),
}

impl RefreshResult {
    const fn outcome(&self) -> &'static str {
        match self {
            Self::Rotated => "rotated",
            Self::Adopted => "adopted",
            Self::Refused => "refused",
            Self::Failed(_) => "failed",
            Self::SaveFailed(_) => "save_failed",
            Self::SharedFailure(_) => "shared_failure",
            Self::SharedSaveFailure(_) => "shared_save_failure",
        }
    }
}

impl<S: TokenStore> Session<S> {
    /// Builds a session over `client` and `store`, reading the system clock.
    #[must_use]
    pub fn new(client: AxonClient, store: S, kind: ClientKind) -> Self {
        Self {
            client,
            store,
            kind,
            clock: Arc::new(SystemClock),
            cached: Mutex::new(None),
            gate: Mutex::new(RefreshState {
                last_failure: None,
                last_failure_after_grant: false,
                unsaved: None,
            }),
            attempts: AtomicU64::new(0),
            oidc: RwLock::new(None),
            issued: StdMutex::new(None),
            sign_out_timeout: SIGN_OUT_TIMEOUT,
        }
    }

    /// Replaces the clock the session reads, for tests.
    #[must_use]
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// Replaces the sign-out deadline, for tests.
    #[must_use]
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the timeout hook lets the sign-out unit tests shorten the deadline"
        )
    )]
    pub(crate) fn with_sign_out_timeout(mut self, timeout: Duration) -> Self {
        self.sign_out_timeout = timeout;
        self
    }

    /// The client the session sends through.
    #[must_use]
    pub fn client(&self) -> &AxonClient {
        &self.client
    }

    /// The store the session keeps its credential in.
    #[must_use]
    pub fn store(&self) -> &S {
        &self.store
    }

    /// Saves OIDC `tokens` and caches them. Their expiry is the current time plus
    /// `tokens.expires_in`. A refresh in flight finishes first (see [`Session::sign_out`]).
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Store`] when the store cannot be locked or save the session.
    pub async fn sign_in_with_tokens(&self, tokens: TokenSet) -> Result<(), ClientError> {
        let TokenSet {
            issuer,
            access_token,
            expires_in,
            refresh_token,
        } = tokens;
        let expires_at = self.deadline(expires_in);
        self.record_issued(&access_token, expires_in);
        let session = StoredSession::Oidc {
            issuer: issuer.clone(),
            access_token,
            expires_at,
            refresh_token,
        };
        self.replace_session(Some(session)).await?;
        // A cached OIDC client for another issuer must not drive this session's refresh.
        let cached_for_other_issuer = {
            let oidc = self.oidc.read().await;
            oidc.as_ref().is_some_and(|client| {
                without_trailing_slash(client.issuer()) != without_trailing_slash(&issuer)
            })
        };
        if cached_for_other_issuer {
            *self.oidc.write().await = None;
        }
        Ok(())
    }

    /// Saves a local API `key` and caches it. A refresh in flight finishes first (see
    /// [`Session::sign_out`]).
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Store`] when the store cannot be locked or save the session.
    pub async fn sign_in_with_api_key(&self, key: SecretString) -> Result<(), ClientError> {
        self.replace_session(Some(StoredSession::ApiKey { key }))
            .await
    }

    /// Checks `key` with `GET /api/v1/me` on a scratch session that shares this one's client, kind
    /// and clock, then saves it. A refused key changes nothing. When the save fails and the store
    /// holds the new key, the key is removed again.
    ///
    /// # Errors
    ///
    /// Returns the server's error when it refuses the key, or the store error.
    pub async fn sign_in_with_checked_api_key(&self, key: SecretString) -> Result<Me, ClientError> {
        let scratch =
            Session::<MemoryStore>::new(self.client.clone(), MemoryStore::default(), self.kind)
                .with_clock(Arc::clone(&self.clock));
        scratch.sign_in_with_api_key(key.clone()).await?;
        let me = scratch.me().await?;
        if let Err(error) = self.sign_in_with_api_key(key.clone()).await {
            let stored_matches = matches!(
                self.store.load().await,
                Ok(Some(StoredSession::ApiKey { key: stored }))
                    if stored.expose_secret() == key.expose_secret()
            );
            if stored_matches {
                let _ = self.sign_out().await;
            }
            return Err(error);
        }
        Ok(me)
    }

    /// Saves `tokens`. When the save fails, the new refresh token is revoked: by signing out when
    /// the store holds it, otherwise directly at `oidc`. When `tokens` has no refresh token and the
    /// store then loads as empty, it signs out too, which removes a half-written entry.
    ///
    /// # Errors
    ///
    /// Returns the store error of the failed save.
    pub async fn sign_in_with_tokens_or_revoke(
        &self,
        oidc: &OidcClient,
        tokens: TokenSet,
    ) -> Result<(), ClientError> {
        let new_refresh = tokens.refresh_token.clone();
        if let Err(error) = self.sign_in_with_tokens(tokens).await {
            if let Some(refresh) = &new_refresh {
                let holds_new = matches!(
                    self.store.load().await,
                    Ok(Some(StoredSession::Oidc {
                        refresh_token: Some(stored),
                        ..
                    })) if stored.expose_secret() == refresh.expose_secret()
                );
                if holds_new {
                    let _ = self.sign_out().await;
                } else {
                    let _ = oidc.revoke(refresh).await;
                }
            } else if matches!(self.store.load().await, Ok(None)) {
                let _ = self.sign_out().await;
            }
            return Err(error);
        }
        Ok(())
    }

    /// Clears the stored session and the cached one, then revokes the refresh token best effort at
    /// the issuer that minted it, and reports how revocation ended. A refresh in flight, in this
    /// process or in another sharing the store, finishes first, so its tokens cannot be saved over
    /// the sign-out; a rotated token still held in memory is the one revoked.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Store`] when the store cannot be locked or cleared. Discovery, issuer
    /// and revocation failures never prevent the local sign-out; they report
    /// [`Revocation::Failed`].
    pub async fn sign_out(&self) -> Result<SignOutOutcome, ClientError> {
        self.sign_out_inner(None).await
    }

    /// Like [`Session::sign_out`], and also builds the provider's end-session URL for
    /// `post_logout_redirect_uri` when the session was OIDC and the provider names an endpoint.
    ///
    /// # Errors
    ///
    /// The errors of [`Session::sign_out`].
    pub async fn sign_out_with_end_session(
        &self,
        post_logout_redirect_uri: &Url,
    ) -> Result<SignOutOutcome, ClientError> {
        self.sign_out_inner(Some(post_logout_redirect_uri)).await
    }

    /// The sign-out algorithm: under the gate and the store lock, reconcile any unsaved rotation,
    /// clear the store first, then resolve the provider and revoke within one deadline.
    async fn sign_out_inner(
        &self,
        post_logout_redirect_uri: Option<&Url>,
    ) -> Result<SignOutOutcome, ClientError> {
        let mut gate = self.gate.lock().await;
        let _store_guard = self.store.lock().await?;

        let (loaded, load_failed) = match self.store.load().await {
            Ok(loaded) => (loaded, false),
            Err(_) => (None, true),
        };
        let mut signed_out = loaded;
        if let Some(unsaved) = gate.unsaved.as_ref() {
            let still_spent = matches!(
                &signed_out,
                Some(StoredSession::Oidc { refresh_token: Some(stored), .. })
                    if stored.expose_secret() == unsaved.spent_refresh_token.expose_secret()
            );
            if still_spent || load_failed {
                signed_out = Some(unsaved.rotated.clone());
            }
        }

        self.store.clear().await?;
        *self.cached.lock().await = None;
        gate.unsaved = None;

        // Without a readable store only a rotation held in memory can still be revoked.
        if load_failed && signed_out.is_none() {
            return Ok(SignOutOutcome {
                was_signed_in: true,
                revocation: Revocation::Failed,
                end_session: None,
            });
        }
        let Some(session) = signed_out else {
            return Ok(SignOutOutcome {
                was_signed_in: false,
                revocation: Revocation::NotApplicable,
                end_session: None,
            });
        };
        match session {
            StoredSession::ApiKey { .. } => Ok(SignOutOutcome {
                was_signed_in: true,
                revocation: Revocation::NotApplicable,
                end_session: None,
            }),
            StoredSession::Oidc {
                issuer,
                refresh_token,
                ..
            } => {
                if refresh_token.is_none() && post_logout_redirect_uri.is_none() {
                    return Ok(SignOutOutcome {
                        was_signed_in: true,
                        revocation: Revocation::NotApplicable,
                        end_session: None,
                    });
                }
                let resolved = tokio::time::timeout(self.sign_out_timeout, async {
                    let oidc = self.resolve_for_sign_out(&issuer).await?;
                    if without_trailing_slash(oidc.issuer()) != without_trailing_slash(&issuer) {
                        return Err(ClientError::IssuerMismatch);
                    }
                    let revocation = match &refresh_token {
                        Some(token) => oidc.revoke(token).await,
                        None => Revocation::NotApplicable,
                    };
                    let end_session = match post_logout_redirect_uri {
                        Some(uri) => oidc.end_session(uri)?,
                        None => None,
                    };
                    Ok::<_, ClientError>((revocation, end_session))
                })
                .await;
                match resolved {
                    Ok(Ok((revocation, end_session))) => Ok(SignOutOutcome {
                        was_signed_in: true,
                        revocation,
                        end_session,
                    }),
                    _ => Ok(SignOutOutcome {
                        was_signed_in: true,
                        revocation: Revocation::Failed,
                        end_session: None,
                    }),
                }
            }
        }
    }

    /// Resolves the OIDC client for sign-out: the cached client when its issuer matches the stored
    /// issuer, otherwise the auth config's client. The caller checks the issuer before sending the
    /// refresh token.
    async fn resolve_for_sign_out(&self, stored_issuer: &str) -> Result<OidcClient, ClientError> {
        if let Some(client) = self.oidc.read().await.clone()
            && without_trailing_slash(client.issuer()) == without_trailing_slash(stored_issuer)
        {
            return Ok(client);
        }
        let config = self.client.auth_config().await?;
        let oidc = OidcClient::from_config(self.client.http(), &config, self.kind).await?;
        *self.oidc.write().await = Some(oidc.clone());
        Ok(oidc)
    }

    /// Saves `session`, or clears the store when it is `None`, and caches the result. It holds
    /// the refresh gate and the store lock, as a refresh does from its reload to its save, so a
    /// refresh in flight here or in another process finishes first and cannot write its tokens
    /// over a sign-in or a sign-out.
    async fn replace_session(&self, session: Option<StoredSession>) -> Result<(), ClientError> {
        let mut gate = self.gate.lock().await;
        let _store_guard = self.store.lock().await?;
        match &session {
            Some(session) => self.store.save(session).await?,
            None => self.store.clear().await?,
        }
        // The store now holds what the user chose, so no rotated session waits to be saved.
        gate.unsaved = None;
        *self.cached.lock().await = session;
        Ok(())
    }

    /// Whether a session is stored.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Store`] when the store cannot be read.
    pub async fn is_signed_in(&self) -> Result<bool, ClientError> {
        Ok(self.current_session().await?.is_some())
    }

    /// Sends `call` with the session's credential, refreshing when needed, and decodes the JSON
    /// body.
    ///
    /// # Errors
    ///
    /// Returns the errors of loading the session, of refreshing it, of sending the request and of
    /// decoding its body.
    pub(crate) async fn call<T: DeserializeOwned>(&self, call: Call) -> Result<T, ClientError> {
        let response = self.send_with_refresh(&call).await?;
        decode(response).await
    }

    /// Sends `call` with the session's credential and drops the empty answer of a 204.
    ///
    /// # Errors
    ///
    /// Returns the errors of loading the session, of refreshing it and of sending the request.
    pub(crate) async fn call_empty(&self, call: Call) -> Result<(), ClientError> {
        self.send_with_refresh(&call).await?;
        Ok(())
    }

    /// The cached session, loaded from the store on first use.
    async fn current_session(&self) -> Result<Option<StoredSession>, ClientError> {
        let mut cached = self.cached.lock().await;
        if cached.is_none() {
            *cached = self.store.load().await?;
        }
        Ok(cached.clone())
    }

    /// The expiry time for an access token issued now with `expires_in`.
    fn deadline(&self, expires_in: Option<Duration>) -> Option<OffsetDateTime> {
        let expires_in = expires_in?;
        let seconds = i64::try_from(expires_in.as_secs()).unwrap_or(i64::MAX);
        self.clock
            .now()
            .checked_add(time::Duration::seconds(seconds))
    }

    /// Sends `call`, refreshing early when the stored token is not fresh.
    async fn send_with_refresh(&self, call: &Call) -> Result<Response, ClientError> {
        let mut session = self
            .current_session()
            .await?
            .ok_or(ClientError::NotSignedIn)?;

        if self.needs_early_refresh(&session) {
            match self.refresh(&session, Cause::Early).await {
                RefreshResult::Rotated | RefreshResult::Adopted => {
                    session = self
                        .current_session()
                        .await?
                        .ok_or(ClientError::NotSignedIn)?;
                }
                RefreshResult::Refused => return Err(ClientError::NotSignedIn),
                // A rotated session that could not be saved is always an error: the old refresh
                // token is spent, so the old access token must not be sent in its place.
                RefreshResult::SaveFailed(error) => return Err(error),
                RefreshResult::SharedSaveFailure(error) => {
                    return Err(ClientError::RefreshFailed(error));
                }
                // An early refresh whose token has not yet expired sends the request with the
                // token it has; once it has expired, the failure is returned.
                RefreshResult::Failed(error) => {
                    if self.has_expired(&session) {
                        return Err(error);
                    }
                }
                RefreshResult::SharedFailure(error) => {
                    if self.has_expired(&session) {
                        return Err(ClientError::RefreshFailed(error));
                    }
                }
            }
        }

        match self.send_with_session(call, &session).await {
            Ok(response) => Ok(response),
            Err(error) => self.retry_after_unauthorized(call, &session, error).await,
        }
    }

    /// Sends `call` with `session`'s credential. A local key refused by a server now in `oidc`
    /// mode clears the session and reports [`ClientError::NotSignedIn`].
    async fn send_with_session(
        &self,
        call: &Call,
        session: &StoredSession,
    ) -> Result<Response, ClientError> {
        match session {
            StoredSession::ApiKey { key } => match self.client.send(call, Some(key)).await {
                Err(error) if is_gateway_token_not_allowed(&error) => {
                    let config = self.client.auth_config().await?;
                    if matches!(config.mode, AuthMode::Oidc) {
                        self.clear_session().await?;
                        Err(ClientError::NotSignedIn)
                    } else {
                        Err(error)
                    }
                }
                other => other,
            },
            StoredSession::Oidc { access_token, .. } => {
                self.client.send(call, Some(access_token)).await
            }
        }
    }

    /// After a 401 from an OIDC session, refreshes once and retries the request with the new
    /// credential. Every other error is returned as it is.
    async fn retry_after_unauthorized(
        &self,
        call: &Call,
        session: &StoredSession,
        error: ClientError,
    ) -> Result<Response, ClientError> {
        if !matches!(session, StoredSession::Oidc { .. }) || !is_unauthorized(&error) {
            return Err(error);
        }
        match self.refresh(session, Cause::Unauthorized).await {
            RefreshResult::Rotated | RefreshResult::Adopted => {
                let current = self
                    .current_session()
                    .await?
                    .ok_or(ClientError::NotSignedIn)?;
                self.send_with_session(call, &current).await
            }
            RefreshResult::Refused => Err(error),
            RefreshResult::Failed(failure) | RefreshResult::SaveFailed(failure) => Err(failure),
            RefreshResult::SharedFailure(failure) | RefreshResult::SharedSaveFailure(failure) => {
                Err(ClientError::RefreshFailed(failure))
            }
        }
    }

    async fn clear_session(&self) -> Result<(), ClientError> {
        self.replace_session(None).await
    }

    /// Whether `session` should refresh before a request: it is OIDC with a refresh token and its
    /// access token is not fresh.
    fn needs_early_refresh(&self, session: &StoredSession) -> bool {
        matches!(
            session,
            StoredSession::Oidc {
                refresh_token: Some(_),
                ..
            }
        ) && !self.is_fresh(session)
    }

    /// Whether `session` can be used without refreshing: a local key, or an access token with no
    /// expiry or with more than its skew left (see [`REFRESH_SKEW`]).
    fn is_fresh(&self, session: &StoredSession) -> bool {
        match session {
            StoredSession::ApiKey { .. } => true,
            StoredSession::Oidc {
                access_token,
                expires_at,
                ..
            } => expires_at.is_none_or(|expires_at| {
                self.clock
                    .now()
                    .checked_add(self.skew_for(access_token))
                    .is_some_and(|deadline| expires_at > deadline)
            }),
        }
    }

    /// How close to its expiry `access_token` is refreshed: the skew its lifetime calls for when
    /// this session obtained it, and [`REFRESH_SKEW`] for a token whose lifetime it does not know,
    /// such as one another process saved.
    fn skew_for(&self, access_token: &SecretString) -> time::Duration {
        let issued = self.issued.lock().unwrap_or_else(PoisonError::into_inner);
        issued
            .as_ref()
            .filter(|issued| issued.access_token.expose_secret() == access_token.expose_secret())
            .map_or_else(skew, |issued| issued.skew)
    }

    /// Remembers `access_token`, which this session just obtained, with the skew its lifetime
    /// calls for: [`REFRESH_SKEW`], or half the lifetime when that is shorter.
    fn record_issued(&self, access_token: &SecretString, expires_in: Option<Duration>) {
        let skew = expires_in.map_or_else(skew, |lifetime| {
            let half = lifetime / 2;
            if half < REFRESH_SKEW {
                time::Duration::try_from(half).unwrap_or_else(|_| skew())
            } else {
                skew()
            }
        });
        *self.issued.lock().unwrap_or_else(PoisonError::into_inner) = Some(Issued {
            access_token: access_token.clone(),
            skew,
        });
    }

    /// Whether `session`'s access token has reached or passed its expiry.
    fn has_expired(&self, session: &StoredSession) -> bool {
        match session {
            StoredSession::ApiKey { .. } => false,
            StoredSession::Oidc { expires_at, .. } => {
                expires_at.is_some_and(|expires_at| self.clock.now() >= expires_at)
            }
        }
    }

    /// Runs the refresh algorithm and logs its outcome once.
    async fn refresh(&self, stale: &StoredSession, cause: Cause) -> RefreshResult {
        let started = self.attempts.load(Ordering::SeqCst);
        let mut gate = self.gate.lock().await;
        let result = self.refresh_locked(&mut gate, started, stale, cause).await;
        debug!(outcome = result.outcome(), "token refresh");
        result
    }

    /// The refresh algorithm of the plan (Decisions, "Refresh algorithm"). The gate is held
    /// throughout, and the store lock from the reload through the save.
    async fn refresh_locked(
        &self,
        gate: &mut RefreshState,
        started: u64,
        stale: &StoredSession,
        cause: Cause,
    ) -> RefreshResult {
        // Step 2: another task may already have refreshed or signed in again.
        let cached = self.cached.lock().await.clone();
        let Some(cached) = cached else {
            // A refresh that ran while this call waited was refused and cleared the cache.
            return RefreshResult::Refused;
        };
        if !same_session(&cached, stale) && self.is_fresh(&cached) {
            return RefreshResult::Adopted;
        }

        // Step 3: an attempt that ran while this call waited failed; share its error.
        if self.attempts.load(Ordering::SeqCst) != started
            && let Some(failure) = gate.last_failure.clone()
        {
            return if gate.last_failure_after_grant {
                RefreshResult::SharedSaveFailure(failure)
            } else {
                RefreshResult::SharedFailure(failure)
            };
        }

        // Step 4: under the store lock, reload to see what another process saved.
        let _store_guard = match self.store.lock().await {
            Ok(guard) => guard,
            Err(error) => return self.failed_attempt(gate, error.into()),
        };
        let loaded = match self.store.load().await {
            Ok(loaded) => loaded,
            Err(error) => return self.failed_attempt(gate, error.into()),
        };
        let Some(stored) = self.reconcile_unsaved(gate, loaded).await else {
            return self.refuse_locked(gate).await;
        };
        if !same_session(&stored, stale) && self.is_fresh(&stored) {
            *self.cached.lock().await = Some(stored);
            return RefreshResult::Adopted;
        }
        let StoredSession::Oidc {
            issuer,
            refresh_token: Some(refresh_token),
            ..
        } = &stored
        else {
            return self.refuse_locked(gate).await;
        };

        // Steps 5 and 6: resolve the OIDC client and bind the refresh token to its issuer.
        let oidc = match self.resolve_oidc(cause).await {
            Ok(oidc) => oidc,
            Err(RefreshResult::Failed(error)) => return self.failed_attempt(gate, error),
            Err(RefreshResult::Refused) => return self.refuse_locked(gate).await,
            Err(result) => return result,
        };
        if without_trailing_slash(oidc.issuer()) != without_trailing_slash(issuer) {
            return self.refuse_locked(gate).await;
        }

        // Step 7: the grant. The counter counts finished attempts: it moves when an attempt ends,
        // so every call that waited while it ran sees it move and shares the outcome.
        match oidc.refresh(refresh_token).await {
            Ok(tokens) => {
                self.record_issued(&tokens.access_token, tokens.expires_in);
                let new_session = StoredSession::Oidc {
                    issuer: tokens.issuer,
                    access_token: tokens.access_token,
                    expires_at: self.deadline(tokens.expires_in),
                    refresh_token: tokens.refresh_token.or_else(|| Some(refresh_token.clone())),
                };
                let saved = self.store.save(&new_session).await;
                // Cache the rotated session even when the save fails: the old refresh token is
                // spent at the identity provider, so this process must keep using the new tokens.
                *self.cached.lock().await = Some(new_session.clone());
                match saved {
                    Ok(()) => {
                        gate.clear_failure();
                        gate.unsaved = None;
                        self.attempts.fetch_add(1, Ordering::SeqCst);
                        RefreshResult::Rotated
                    }
                    Err(error) => {
                        // The store still holds the token it held before: the one just presented,
                        // or the older one an earlier unsaved rotation replaced.
                        let spent_refresh_token = gate.unsaved.take().map_or_else(
                            || refresh_token.clone(),
                            |unsaved| unsaved.spent_refresh_token,
                        );
                        gate.unsaved = Some(Unsaved {
                            spent_refresh_token,
                            rotated: new_session,
                        });
                        self.save_failed_attempt(gate, error.into())
                    }
                }
            }
            Err(error) if is_refusal(&error) => {
                gate.clear_failure();
                self.refuse_locked(gate).await
            }
            Err(error) => self.failed_attempt(gate, error),
        }
    }

    /// The OIDC client for the refresh. After a 401 it re-reads the auth config, applies the
    /// mode-switch rule and replaces the cached client when the issuer or client id changed. An
    /// early refresh uses the cached client and discovers one from the auth config when none is
    /// cached.
    async fn resolve_oidc(&self, cause: Cause) -> Result<OidcClient, RefreshResult> {
        match cause {
            Cause::Early => {
                if let Some(client) = self.oidc.read().await.clone() {
                    return Ok(client);
                }
                let config = match self.client.auth_config().await {
                    Ok(config) => config,
                    Err(error) => return Err(RefreshResult::Failed(error)),
                };
                self.store_oidc_client(&config).await
            }
            Cause::Unauthorized => {
                let config = match self.client.auth_config().await {
                    Ok(config) => config,
                    Err(error) => return Err(RefreshResult::Failed(error)),
                };
                if !matches!(config.mode, AuthMode::Oidc) {
                    // The caller refuses the refresh under the gate.
                    return Err(RefreshResult::Refused);
                }
                let cached = self.oidc.read().await.clone();
                let still_configured = cached.as_ref().is_some_and(|client| {
                    config.oidc.as_ref().is_some_and(|oidc| {
                        without_trailing_slash(&oidc.issuer) == client.issuer()
                            && configured_client_id(oidc, self.kind) == Some(client.client_id())
                    })
                });
                if let Some(client) = cached
                    && still_configured
                {
                    return Ok(client);
                }
                self.store_oidc_client(&config).await
            }
        }
    }

    /// Discovers the OIDC client of `config` and replaces the cached one.
    async fn store_oidc_client(
        &self,
        config: &axon_core::wire::AuthConfig,
    ) -> Result<OidcClient, RefreshResult> {
        match OidcClient::from_config(self.client.http(), config, self.kind).await {
            Ok(client) => {
                *self.oidc.write().await = Some(client.clone());
                Ok(client)
            }
            Err(error) => Err(RefreshResult::Failed(error)),
        }
    }

    /// Records a failed refresh attempt for the calls that waited on it and returns its error.
    fn failed_attempt(&self, gate: &mut RefreshState, error: ClientError) -> RefreshResult {
        self.record_failed_attempt(gate, &error, false);
        RefreshResult::Failed(error)
    }

    /// Records a failed save of a rotated session for the calls that waited on it and returns its
    /// error.
    fn save_failed_attempt(&self, gate: &mut RefreshState, error: ClientError) -> RefreshResult {
        self.record_failed_attempt(gate, &error, true);
        RefreshResult::SaveFailed(error)
    }

    /// Moves the attempt counter and records `error` for the calls that waited on this attempt.
    fn record_failed_attempt(
        &self,
        gate: &mut RefreshState,
        error: &ClientError,
        after_grant: bool,
    ) {
        self.attempts.fetch_add(1, Ordering::SeqCst);
        gate.last_failure = Some(Arc::new(error.clone()));
        gate.last_failure_after_grant = after_grant;
    }

    /// Moves the attempt counter for a finished refusal and returns it.
    fn refused_attempt(&self) -> RefreshResult {
        self.attempts.fetch_add(1, Ordering::SeqCst);
        RefreshResult::Refused
    }

    /// Refuses the refresh inside the gate: clears the store and the cached session. A store
    /// error that keeps the refusal from clearing the session is a failed attempt, shared like any
    /// other, and keeps any unsaved rotation, so the spent token in the store is still never sent.
    async fn refuse_locked(&self, gate: &mut RefreshState) -> RefreshResult {
        if let Err(error) = self.store.clear().await {
            return self.failed_attempt(gate, error.into());
        }
        *self.cached.lock().await = None;
        gate.unsaved = None;
        self.refused_attempt()
    }

    /// The session to refresh from, given what the store `loaded`. When a rotated session could
    /// not be saved and the store still holds the spent refresh token it replaced, the rotated
    /// session is used instead, and saved again; a failed save keeps it waiting in the gate.
    /// When the store holds anything else, another process has saved or cleared the session since,
    /// and the store wins.
    async fn reconcile_unsaved(
        &self,
        gate: &mut RefreshState,
        loaded: Option<StoredSession>,
    ) -> Option<StoredSession> {
        let Some(unsaved) = gate.unsaved.take() else {
            return loaded;
        };
        let still_spent = matches!(
            &loaded,
            Some(StoredSession::Oidc { refresh_token: Some(stored), .. })
                if stored.expose_secret() == unsaved.spent_refresh_token.expose_secret()
        );
        if !still_spent {
            return loaded;
        }
        let rotated = unsaved.rotated.clone();
        if self.store.save(&rotated).await.is_err() {
            // The store still holds the spent token; the in-memory session stays the one to use.
            gate.unsaved = Some(unsaved);
        }
        Some(rotated)
    }
}

/// The refresh skew as a `time::Duration`.
fn skew() -> time::Duration {
    let seconds = i64::try_from(REFRESH_SKEW.as_secs()).unwrap_or(i64::MAX);
    time::Duration::seconds(seconds)
}

/// Whether two stored sessions hold the same session. A refresh that returns the same access token
/// but rotates the refresh token, or moves its expiry, still makes a new session.
fn same_session(a: &StoredSession, b: &StoredSession) -> bool {
    match (a, b) {
        (StoredSession::ApiKey { key: a }, StoredSession::ApiKey { key: b }) => {
            a.expose_secret() == b.expose_secret()
        }
        (
            StoredSession::Oidc {
                issuer: a_issuer,
                access_token: a_access,
                expires_at: a_expires,
                refresh_token: a_refresh,
            },
            StoredSession::Oidc {
                issuer: b_issuer,
                access_token: b_access,
                expires_at: b_expires,
                refresh_token: b_refresh,
            },
        ) => {
            a_issuer == b_issuer
                && a_access.expose_secret() == b_access.expose_secret()
                && a_expires == b_expires
                && same_option_secret(a_refresh.as_ref(), b_refresh.as_ref())
        }
        _ => false,
    }
}

/// Whether two optional secrets are both absent or both hold the same text.
fn same_option_secret(a: Option<&SecretString>, b: Option<&SecretString>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.expose_secret() == b.expose_secret(),
        (None, None) => true,
        _ => false,
    }
}

/// Whether `error` is the API's own 401, a problem document; a proxy's HTML 401 is not.
fn is_unauthorized(error: &ClientError) -> bool {
    matches!(error, ClientError::Api(api) if api.status == StatusCode::UNAUTHORIZED)
}

/// Whether `error` is the server's refusal of a local key under a server in `oidc` mode.
fn is_gateway_token_not_allowed(error: &ClientError) -> bool {
    matches!(
        error,
        ClientError::Api(api)
            if api.status == StatusCode::FORBIDDEN
                && api.problem.code == ErrorCode::GatewayTokenNotAllowed
    )
}

/// Whether an OAuth error ends the refresh token for good.
fn is_refusal(error: &ClientError) -> bool {
    matches!(
        error,
        ClientError::OAuth(OAuthError { code, .. })
            if matches!(
                code.as_str(),
                "invalid_grant" | "invalid_client" | "unauthorized_client"
            )
    )
}

/// The client id `oidc` configures for `kind`.
fn configured_client_id(oidc: &OidcConfig, kind: ClientKind) -> Option<&str> {
    match kind {
        ClientKind::Cli => oidc.cli_client_id.as_deref(),
        ClientKind::App => oidc.app_client_id.as_deref(),
    }
}

/// `issuer` without one trailing `/`, the form issuers are compared in.
fn without_trailing_slash(issuer: &str) -> &str {
    issuer.strip_suffix('/').unwrap_or(issuer)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use axon_api::testkit::TestIssuer;
    use axon_core::ManualClock;
    use axon_core::wire::{ErrorCode, Me};
    use axon_http::Url;
    use axon_http::testkit::{bridge_log_records, capture_logs_at, test_options};
    use axon_http::{HttpError, StatusCode};
    use secrecy::{ExposeSecret, SecretString};
    use serde_json::{Value, json};
    use time::OffsetDateTime;
    use tracing::Level;
    use url::form_urlencoded;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    use super::{REFRESH_SKEW, Session};
    use crate::client::{AxonClient, Call};
    use crate::error::{ClientError, ClientKind};
    use crate::oidc::test_support;
    use crate::oidc::{Revocation, TokenSet};
    use crate::store::{MemoryStore, StoreError, StoredSession, TokenStore};

    const START_UNIX: i64 = 1_765_000_000;
    const USER_ID: &str = "0190e8a0-0000-7000-8000-000000000001";
    // `TestIssuer`'s access tokens live 300 s (`LIFETIME` in `axon-auth`'s testkit), so a clock
    // set this far past the sign-in time is one second beyond the token's expiry.
    const TOKEN_LIFETIME_SECS: i64 = 300;
    const PAST_EXPIRY_SECS: i64 = TOKEN_LIFETIME_SECS + 1;

    fn start_time() -> OffsetDateTime {
        OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(START_UNIX)
    }

    fn me_body() -> Value {
        json!({
            "user": {
                "id": USER_ID,
                "display_name": "alice",
                "email": null,
                "email_verified": false,
                "role": "member",
                "status": "active",
                "last_seen_at": null,
                "created_at": "2026-01-01T00:00:00Z",
            },
            "teams": [],
            "account_url": null,
        })
    }

    fn client_for(base: &str) -> AxonClient {
        AxonClient::new(Url::parse(base).unwrap(), &test_options()).unwrap()
    }

    fn session_for<S: TokenStore>(api: &MockServer, store: S, clock: &ManualClock) -> Session<S> {
        Session::new(client_for(&api.uri()), store, ClientKind::Cli)
            .with_clock(Arc::new(clock.clone()))
    }

    fn tokens(
        issuer: &str,
        access: &str,
        refresh: Option<&str>,
        expires_in: Option<Duration>,
    ) -> TokenSet {
        TokenSet {
            issuer: issuer.to_owned(),
            access_token: SecretString::from(access),
            expires_in,
            refresh_token: refresh.map(SecretString::from),
        }
    }

    fn problem_response(status: u16, title: &str, code: &str) -> ResponseTemplate {
        let body = json!({
            "type": format!("urn:axon:problem:{code}"),
            "title": title,
            "status": status,
            "code": code,
        });
        ResponseTemplate::new(status).set_body_raw(body.to_string(), "application/problem+json")
    }

    fn unauthorized() -> ResponseTemplate {
        problem_response(401, "Authentication required", "unauthenticated")
    }

    fn me_ok() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(me_body())
    }

    fn oidc_config_response(issuer: &str) -> ResponseTemplate {
        let body = json!({
            "mode": "oidc",
            "web_url": "https://web.example",
            "oidc": {
                "issuer": issuer,
                "audiences": ["axon-test"],
                "scopes": ["openid", "profile", "email", "offline_access"],
                "web_client_id": "axon-test-web",
                "app_client_id": "axon-test-app",
                "cli_client_id": "axon-test-cli",
            },
        });
        ResponseTemplate::new(200).set_body_json(body)
    }

    async fn mount_oidc_config(api: &MockServer, issuer: &str) {
        Mock::given(method("GET"))
            .and(path("/api/v1/auth/config"))
            .respond_with(oidc_config_response(issuer))
            .mount(api)
            .await;
    }

    async fn mount_api_key_config(api: &MockServer) {
        Mock::given(method("GET"))
            .and(path("/api/v1/auth/config"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"mode": "api_key"})))
            .mount(api)
            .await;
    }

    async fn mount_me_for(api: &MockServer, token: &str) {
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .and(header("authorization", format!("Bearer {token}")))
            .respond_with(me_ok())
            .mount(api)
            .await;
    }

    async fn mount_me_any_ok(api: &MockServer) {
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .respond_with(me_ok())
            .mount(api)
            .await;
    }

    async fn mount_me_unauthorized(api: &MockServer) {
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .respond_with(unauthorized())
            .mount(api)
            .await;
    }

    async fn mount_me_unauthorized_for(api: &MockServer, token: &str) {
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .and(header("authorization", format!("Bearer {token}")))
            .respond_with(unauthorized())
            .mount(api)
            .await;
    }

    async fn requests(
        server: &MockServer,
        request_method: wiremock::http::Method,
        request_path: &str,
    ) -> Vec<Request> {
        server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter(|request| {
                request.method == request_method && request.url.path() == request_path
            })
            .collect()
    }

    async fn auth_config_reads(api: &MockServer) -> usize {
        requests(api, wiremock::http::Method::GET, "/api/v1/auth/config")
            .await
            .len()
    }

    async fn me_requests(api: &MockServer) -> Vec<Request> {
        requests(api, wiremock::http::Method::GET, "/api/v1/me").await
    }

    async fn token_requests(idp: &MockServer) -> Vec<Request> {
        requests(idp, wiremock::http::Method::POST, "/token").await
    }

    fn bearer(request: &Request) -> Option<&str> {
        request
            .headers
            .get("authorization")?
            .to_str()
            .ok()?
            .strip_prefix("Bearer ")
    }

    fn form(request: &Request) -> BTreeMap<String, String> {
        form_urlencoded::parse(&request.body).into_owned().collect()
    }

    struct StoredOidc {
        issuer: String,
        access_token: String,
        expires_at: Option<OffsetDateTime>,
        refresh_token: Option<String>,
    }

    async fn stored_oidc(store: &MemoryStore) -> StoredOidc {
        let Some(StoredSession::Oidc {
            issuer,
            access_token,
            expires_at,
            refresh_token,
        }) = store.load().await.unwrap()
        else {
            panic!("no OIDC session stored");
        };
        StoredOidc {
            issuer,
            access_token: access_token.expose_secret().to_owned(),
            expires_at,
            refresh_token: refresh_token
                .as_ref()
                .map(|token| token.expose_secret().to_owned()),
        }
    }

    async fn device_tokens(issuer: &TestIssuer) -> TokenSet {
        let client = test_support::client_for(&issuer.issuer())
            .await
            .with_sleep(test_support::no_sleep());
        client
            .device(|code| {
                assert!(issuer.approve_device(&code.user_code, "alice"));
            })
            .await
            .unwrap()
    }

    /// A live refresh token of `issuer`, with `access` as the access token, so that a refresh
    /// returns an access token visibly different from it.
    async fn live_tokens(issuer: &TestIssuer, access: &str) -> TokenSet {
        let mut granted = device_tokens(issuer).await;
        granted.access_token = SecretString::from(access);
        granted
    }

    /// A store over a [`MemoryStore`] whose saves, clears or locks fail while the matching flag is
    /// set.
    #[derive(Clone)]
    struct FaultyStore {
        inner: MemoryStore,
        fail_loads: Arc<AtomicBool>,
        fail_saves: Arc<AtomicBool>,
        fail_clears: Arc<AtomicBool>,
        fail_locks: Arc<AtomicBool>,
    }

    impl FaultyStore {
        fn new() -> Self {
            Self {
                inner: MemoryStore::default(),
                fail_loads: Arc::new(AtomicBool::new(false)),
                fail_saves: Arc::new(AtomicBool::new(false)),
                fail_clears: Arc::new(AtomicBool::new(false)),
                fail_locks: Arc::new(AtomicBool::new(false)),
            }
        }
    }

    impl TokenStore for FaultyStore {
        type Lock = <MemoryStore as TokenStore>::Lock;

        async fn load(&self) -> Result<Option<StoredSession>, StoreError> {
            if self.fail_loads.load(Ordering::SeqCst) {
                return Err(StoreError::new(std::io::Error::other(
                    "the test store refuses loads",
                )));
            }
            self.inner.load().await
        }

        async fn save(&self, session: &StoredSession) -> Result<(), StoreError> {
            if self.fail_saves.load(Ordering::SeqCst) {
                return Err(StoreError::new(std::io::Error::other(
                    "the test store refuses saves",
                )));
            }
            self.inner.save(session).await
        }

        async fn clear(&self) -> Result<(), StoreError> {
            if self.fail_clears.load(Ordering::SeqCst) {
                return Err(StoreError::new(std::io::Error::other(
                    "the test store refuses clears",
                )));
            }
            self.inner.clear().await
        }

        async fn lock(&self) -> Result<Self::Lock, StoreError> {
            if self.fail_locks.load(Ordering::SeqCst) {
                return Err(StoreError::new(std::io::Error::other(
                    "the test store refuses locks",
                )));
            }
            self.inner.lock().await
        }
    }

    #[test]
    fn session_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Session<MemoryStore>>();
    }

    #[tokio::test]
    async fn not_signed_in() {
        let api = MockServer::start().await;
        let clock = ManualClock::new(start_time());
        let session = session_for(&api, MemoryStore::default(), &clock);

        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();

        assert!(matches!(error, ClientError::NotSignedIn), "{error:?}");
        assert!(api.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_fresh_token_is_reused() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        mount_me_for(&api, "access-1").await;
        let clock = ManualClock::new(start_time());
        let session = session_for(&api, MemoryStore::default(), &clock);
        session
            .sign_in_with_tokens(tokens(
                &issuer.issuer(),
                "access-1",
                Some("rt-1"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();

        session.call::<Me>(Call::get("api/v1/me")).await.unwrap();
        session.call::<Me>(Call::get("api/v1/me")).await.unwrap();

        assert_eq!(issuer.refresh_tokens_accepted(), Vec::<String>::new());
        assert_eq!(auth_config_reads(&api).await, 0);
        let me = me_requests(&api).await;
        assert_eq!(me.len(), 2);
        assert!(me.iter().all(|request| bearer(request) == Some("access-1")));
    }

    #[tokio::test]
    async fn an_expiring_token_refreshes_first() {
        assert_eq!(REFRESH_SKEW, Duration::from_secs(30));
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        mount_oidc_config(&api, &issuer.issuer()).await;
        mount_me_any_ok(&api).await;
        let original = live_tokens(&issuer, "old-access").await;
        let old_access = original.access_token.expose_secret().to_owned();
        let old_refresh = original
            .refresh_token
            .as_ref()
            .expect("a refresh token")
            .expose_secret()
            .to_owned();
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = session_for(&api, store.clone(), &clock);
        session.sign_in_with_tokens(original).await.unwrap();

        // At expires_at - 10 s the token is inside the refresh skew.
        clock.set(start_time() + time::Duration::seconds(290));
        session.call::<Me>(Call::get("api/v1/me")).await.unwrap();

        let me = me_requests(&api).await;
        assert_eq!(me.len(), 1);
        let carried = bearer(&me[0]).expect("a bearer").to_owned();
        assert_ne!(carried, old_access);
        let stored = stored_oidc(&store).await;
        assert_eq!(stored.access_token, carried);
        let new_refresh = stored.refresh_token.expect("a rotated refresh token");
        assert_ne!(new_refresh, old_refresh);
        assert_eq!(issuer.refresh_tokens_accepted(), [old_refresh]);
        assert_eq!(
            stored.expires_at,
            Some(start_time() + time::Duration::seconds(290 + TOKEN_LIFETIME_SECS))
        );
    }

    #[tokio::test]
    async fn no_early_refresh_without_a_refresh_token() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        mount_me_for(&api, "access-1").await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = session_for(&api, store.clone(), &clock);
        session
            .sign_in_with_tokens(tokens(
                &issuer.issuer(),
                "access-1",
                None,
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();

        clock.set(start_time() + time::Duration::seconds(290));
        session.call::<Me>(Call::get("api/v1/me")).await.unwrap();

        assert_eq!(issuer.refresh_tokens_accepted(), Vec::<String>::new());
        assert_eq!(auth_config_reads(&api).await, 0);
        let stored = stored_oidc(&store).await;
        assert_eq!(stored.access_token, "access-1");
        assert!(stored.refresh_token.is_none());
        assert_eq!(
            stored.expires_at,
            Some(start_time() + time::Duration::seconds(300))
        );
    }

    #[tokio::test]
    async fn a_failed_early_refresh_uses_the_current_token() {
        let idp = MockServer::start().await;
        test_support::mount_discovery(&idp).await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&idp)
            .await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &idp.uri()).await;
        mount_me_for(&api, "access-current").await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = session_for(&api, store.clone(), &clock);
        session
            .sign_in_with_tokens(tokens(
                &idp.uri(),
                "access-current",
                Some("rt-1"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();

        // 20 s before expiry, the failed refresh falls back to the current token.
        clock.set(start_time() + time::Duration::seconds(280));
        session.call::<Me>(Call::get("api/v1/me")).await.unwrap();
        assert_eq!(me_requests(&api).await.len(), 1);
        let kept = stored_oidc(&store).await;
        assert_eq!(kept.access_token, "access-current");
        assert_eq!(kept.refresh_token.as_deref(), Some("rt-1"));
        assert_eq!(
            kept.expires_at,
            Some(start_time() + time::Duration::seconds(300))
        );

        // Once the token has passed its expiry, the same failure is returned.
        clock.set(start_time() + time::Duration::seconds(PAST_EXPIRY_SECS));
        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                ClientError::UnexpectedStatus { status }
                    if status == StatusCode::SERVICE_UNAVAILABLE
            ),
            "{error:?}"
        );
        assert_eq!(me_requests(&api).await.len(), 1);
    }

    #[tokio::test]
    async fn a_refused_early_refresh_is_not_signed_in() {
        let idp = MockServer::start().await;
        test_support::mount_discovery(&idp).await;
        test_support::mount_token_response(&idp, 400, json!({"error": "invalid_grant"})).await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &idp.uri()).await;
        mount_me_any_ok(&api).await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = session_for(&api, store.clone(), &clock);
        session
            .sign_in_with_tokens(tokens(
                &idp.uri(),
                "access-1",
                Some("unknown-rt"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();

        clock.set(start_time() + time::Duration::seconds(290));
        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();

        assert!(matches!(error, ClientError::NotSignedIn), "{error:?}");
        assert!(me_requests(&api).await.is_empty());
        assert!(store.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_401_refreshes_once_then_retries() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        mount_oidc_config(&api, &issuer.issuer()).await;
        let original = live_tokens(&issuer, "old-access").await;
        let old_access = original.access_token.expose_secret().to_owned();
        let old_refresh = original
            .refresh_token
            .as_ref()
            .expect("a refresh token")
            .expose_secret()
            .to_owned();
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .and(header("authorization", format!("Bearer {old_access}")))
            .respond_with(unauthorized())
            .mount(&api)
            .await;
        mount_me_any_ok(&api).await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = session_for(&api, store.clone(), &clock);
        session.sign_in_with_tokens(original).await.unwrap();

        let me = session.call::<Me>(Call::get("api/v1/me")).await.unwrap();

        assert_eq!(me.user.id.to_string(), USER_ID);
        let requests = me_requests(&api).await;
        assert_eq!(requests.len(), 2);
        assert_eq!(bearer(&requests[0]), Some(old_access.as_str()));
        let stored = stored_oidc(&store).await;
        assert_eq!(stored.issuer, issuer.issuer());
        assert_ne!(stored.access_token, old_access);
        assert_eq!(bearer(&requests[1]), Some(stored.access_token.as_str()));
        assert_ne!(stored.refresh_token.as_deref(), Some(old_refresh.as_str()));
        assert_eq!(issuer.refresh_tokens_accepted(), [old_refresh]);
    }

    #[tokio::test]
    async fn a_second_401_is_reported() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        mount_oidc_config(&api, &issuer.issuer()).await;
        mount_me_unauthorized(&api).await;
        let clock = ManualClock::new(start_time());
        let session = session_for(&api, MemoryStore::default(), &clock);
        session
            .sign_in_with_tokens(device_tokens(&issuer).await)
            .await
            .unwrap();

        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();

        assert!(
            matches!(&error, ClientError::Api(api_error) if api_error.status == StatusCode::UNAUTHORIZED),
            "{error:?}"
        );
        assert_eq!(error.code(), Some(ErrorCode::Unauthenticated));
        assert_eq!(issuer.refresh_tokens_accepted().len(), 1);
        assert_eq!(me_requests(&api).await.len(), 2);
    }

    #[tokio::test]
    async fn a_refused_refresh_clears_the_store() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        mount_oidc_config(&api, &issuer.issuer()).await;
        mount_me_unauthorized(&api).await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = session_for(&api, store.clone(), &clock);
        session
            .sign_in_with_tokens(tokens(
                &issuer.issuer(),
                "access-1",
                Some("rt-unknown"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();

        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();

        assert!(
            matches!(&error, ClientError::Api(api_error) if api_error.status == StatusCode::UNAUTHORIZED),
            "{error:?}"
        );
        assert_eq!(error.code(), Some(ErrorCode::Unauthenticated));
        assert!(store.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_failed_refresh_keeps_the_session() {
        let idp = MockServer::start().await;
        test_support::mount_discovery(&idp).await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(503))
            .up_to_n_times(1)
            .mount(&idp)
            .await;
        test_support::mount_token_response(
            &idp,
            200,
            test_support::tokens_body("access-2", "rt-2"),
        )
        .await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &idp.uri()).await;
        mount_me_unauthorized_for(&api, "access-1").await;
        mount_me_for(&api, "access-2").await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = session_for(&api, store.clone(), &clock);
        session
            .sign_in_with_tokens(tokens(
                &idp.uri(),
                "access-1",
                Some("rt-1"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();

        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                ClientError::UnexpectedStatus { status }
                    if status == StatusCode::SERVICE_UNAVAILABLE
            ),
            "{error:?}"
        );
        let kept = stored_oidc(&store).await;
        assert_eq!(kept.access_token, "access-1");
        assert_eq!(kept.refresh_token.as_deref(), Some("rt-1"));

        session.call::<Me>(Call::get("api/v1/me")).await.unwrap();

        let refreshed = stored_oidc(&store).await;
        assert_eq!(refreshed.issuer, idp.uri());
        assert_eq!(refreshed.access_token, "access-2");
        assert_eq!(refreshed.refresh_token.as_deref(), Some("rt-2"));
        let forms: Vec<_> = token_requests(&idp).await.iter().map(form).collect();
        assert_eq!(forms.len(), 2);
        for form in &forms {
            assert_eq!(form.get("refresh_token").map(String::as_str), Some("rt-1"));
            assert_eq!(
                form.get("grant_type").map(String::as_str),
                Some("refresh_token")
            );
        }
    }

    #[tokio::test]
    async fn a_failed_save_keeps_the_rotated_session_in_memory() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        mount_oidc_config(&api, &issuer.issuer()).await;
        mount_me_any_ok(&api).await;
        let clock = ManualClock::new(start_time());
        let store = FaultyStore::new();
        let session = Session::new(client_for(&api.uri()), store.clone(), ClientKind::Cli)
            .with_clock(Arc::new(clock.clone()));
        session
            .sign_in_with_tokens(live_tokens(&issuer, "old-access").await)
            .await
            .unwrap();
        // 20 s before expiry: inside the 30 s skew, but the old access token has not expired.
        clock.set(start_time() + time::Duration::seconds(280));

        store.fail_saves.store(true, Ordering::SeqCst);
        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();
        assert!(matches!(error, ClientError::Store(_)), "{error:?}");
        assert_eq!(issuer.refresh_tokens_accepted().len(), 1);
        assert!(me_requests(&api).await.is_empty());

        // The old refresh token is spent, so the next call uses the cached new access token
        // instead of presenting it again.
        let me = session.call::<Me>(Call::get("api/v1/me")).await.unwrap();
        assert_eq!(me.user.id.to_string(), USER_ID);
        assert_eq!(issuer.refresh_tokens_accepted().len(), 1);
        assert_eq!(issuer.refresh_reuse_attempts(), 0);
        let requests = me_requests(&api).await;
        assert_eq!(requests.len(), 1);
        let carried = bearer(&requests[0]).expect("a bearer");
        assert_ne!(carried, "old-access");
        assert_eq!(stored_oidc(&store.inner).await.access_token, "old-access");
    }

    #[tokio::test]
    async fn a_pre_rotation_store_failure_uses_the_current_token() {
        let idp = MockServer::start().await;
        let api = MockServer::start().await;
        mount_me_for(&api, "access-current").await;
        let clock = ManualClock::new(start_time());
        let store = FaultyStore::new();
        let session = Session::new(client_for(&api.uri()), store.clone(), ClientKind::Cli)
            .with_clock(Arc::new(clock.clone()));
        session
            .sign_in_with_tokens(tokens(
                &idp.uri(),
                "access-current",
                Some("rt-1"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();

        // Sign-in takes the store lock too, so the lock fails only from here on.
        store.fail_locks.store(true, Ordering::SeqCst);

        // 20 s before expiry: inside the 30 s skew, so the refresh fails at the store lock before
        // any grant; the still-valid access token is used.
        clock.set(start_time() + time::Duration::seconds(280));
        let me = session.call::<Me>(Call::get("api/v1/me")).await.unwrap();
        assert_eq!(me.user.id.to_string(), USER_ID);
        let requests = me_requests(&api).await;
        assert_eq!(requests.len(), 1);
        assert_eq!(bearer(&requests[0]), Some("access-current"));
        assert!(idp.received_requests().await.unwrap().is_empty());
        let kept = stored_oidc(&store.inner).await;
        assert_eq!(kept.access_token, "access-current");
        assert_eq!(kept.refresh_token.as_deref(), Some("rt-1"));
    }

    #[tokio::test]
    async fn a_failed_refusal_clear_advances_the_attempt_once() {
        let idp = MockServer::start().await;
        test_support::mount_discovery(&idp).await;
        test_support::mount_token_response(&idp, 400, json!({"error": "invalid_grant"})).await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &idp.uri()).await;
        let clock = ManualClock::new(start_time());
        let store = FaultyStore::new();
        store.fail_clears.store(true, Ordering::SeqCst);
        let session = Session::new(client_for(&api.uri()), store.clone(), ClientKind::Cli)
            .with_clock(Arc::new(clock.clone()));
        session
            .sign_in_with_tokens(tokens(
                &idp.uri(),
                "access-1",
                Some("unknown-rt"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();
        clock.set(start_time() + time::Duration::seconds(PAST_EXPIRY_SECS));

        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();
        assert!(matches!(error, ClientError::Store(_)), "{error:?}");
        assert_eq!(session.attempts.load(Ordering::SeqCst), 1);
        assert!(store.load().await.unwrap().is_some());
    }

    #[tokio::test]
    async fn an_unreachable_idp_keeps_the_session() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let idp = MockServer::start().await;
        let base = idp.uri();
        let document = json!({
            "issuer": &base,
            "token_endpoint": format!("http://127.0.0.1:{port}/token"),
        });
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(document))
            .mount(&idp)
            .await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &base).await;
        mount_me_unauthorized(&api).await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        // A closed loopback port refuses the connection only after about 2 s on Windows, so the
        // connect timeout is raised above the test options' 2 s to see the refused connection.
        let mut options = test_options();
        options.connect_timeout = Duration::from_secs(10);
        let session = Session::new(
            AxonClient::new(Url::parse(&api.uri()).unwrap(), &options).unwrap(),
            store.clone(),
            ClientKind::Cli,
        )
        .with_clock(Arc::new(clock));
        session
            .sign_in_with_tokens(tokens(
                &base,
                "access-1",
                Some("rt-1"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();

        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();

        assert!(
            matches!(&error, ClientError::Http(HttpError::Connect { .. })),
            "{error:?}"
        );
        let kept = stored_oidc(&store).await;
        assert_eq!(kept.access_token, "access-1");
        assert_eq!(kept.refresh_token.as_deref(), Some("rt-1"));
        assert_eq!(
            kept.expires_at,
            Some(start_time() + time::Duration::seconds(300))
        );
    }

    #[tokio::test]
    async fn refusal_codes_clear_the_store() {
        for code in ["invalid_grant", "invalid_client", "unauthorized_client"] {
            let idp = MockServer::start().await;
            test_support::mount_discovery(&idp).await;
            test_support::mount_token_response(&idp, 400, json!({"error": code})).await;
            let api = MockServer::start().await;
            mount_oidc_config(&api, &idp.uri()).await;
            mount_me_unauthorized(&api).await;
            let clock = ManualClock::new(start_time());
            let store = MemoryStore::default();
            let session = session_for(&api, store.clone(), &clock);
            session
                .sign_in_with_tokens(tokens(
                    &idp.uri(),
                    "access-1",
                    Some("rt-1"),
                    Some(Duration::from_secs(300)),
                ))
                .await
                .unwrap();

            let error = session
                .call::<Me>(Call::get("api/v1/me"))
                .await
                .unwrap_err();

            assert!(
                matches!(&error, ClientError::Api(api_error) if api_error.status == StatusCode::UNAUTHORIZED),
                "{code}: {error:?}"
            );
            assert_eq!(error.code(), Some(ErrorCode::Unauthenticated), "{code}");
            assert!(store.load().await.unwrap().is_none(), "{code}");
        }

        let idp = MockServer::start().await;
        test_support::mount_discovery(&idp).await;
        test_support::mount_token_response(&idp, 400, json!({"error": "invalid_scope"})).await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &idp.uri()).await;
        mount_me_unauthorized(&api).await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = session_for(&api, store.clone(), &clock);
        session
            .sign_in_with_tokens(tokens(
                &idp.uri(),
                "access-1",
                Some("rt-1"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();

        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();

        let ClientError::OAuth(oauth) = &error else {
            panic!("expected an OAuth error, got {error:?}");
        };
        assert_eq!(oauth.code, "invalid_scope");
        assert!(store.load().await.unwrap().is_some());
    }

    #[tokio::test]
    async fn a_refresh_token_never_leaves_its_issuer() {
        let issuer = TestIssuer::start().await.unwrap();
        let signed_in = device_tokens(&issuer).await;
        let issuer_uri = issuer.issuer();

        let idp = MockServer::start().await;
        test_support::mount_discovery(&idp).await;
        test_support::mount_token_response(
            &idp,
            200,
            test_support::tokens_body("access-other", "rt-other"),
        )
        .await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &idp.uri()).await;
        mount_me_unauthorized(&api).await;

        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = session_for(&api, store.clone(), &clock);
        session
            .sign_in_with_tokens(signed_in.clone())
            .await
            .unwrap();

        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();

        assert!(
            matches!(&error, ClientError::Api(api_error) if api_error.status == StatusCode::UNAUTHORIZED),
            "{error:?}"
        );
        assert!(store.load().await.unwrap().is_none());
        assert!(token_requests(&idp).await.is_empty());
        assert_eq!(issuer.refresh_tokens_accepted(), Vec::<String>::new());

        // A new process with nothing cached names the same new issuer and must refuse the same way.
        let store = MemoryStore::default();
        let saved = StoredSession::Oidc {
            issuer: issuer_uri,
            access_token: signed_in.access_token.clone(),
            expires_at: Some(start_time() + time::Duration::seconds(300)),
            refresh_token: signed_in.refresh_token.clone(),
        };
        store.save(&saved).await.unwrap();
        let clock = ManualClock::new(start_time());
        let session = session_for(&api, store.clone(), &clock);

        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();

        assert!(
            matches!(&error, ClientError::Api(api_error) if api_error.status == StatusCode::UNAUTHORIZED),
            "{error:?}"
        );
        assert!(store.load().await.unwrap().is_none());
        assert!(token_requests(&idp).await.is_empty());
        assert_eq!(issuer.refresh_tokens_accepted(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn concurrent_calls_share_one_refresh() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        mount_oidc_config(&api, &issuer.issuer()).await;
        mount_me_any_ok(&api).await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = Arc::new(session_for(&api, store.clone(), &clock));
        session
            .sign_in_with_tokens(live_tokens(&issuer, "old-access").await)
            .await
            .unwrap();
        clock.set(start_time() + time::Duration::seconds(PAST_EXPIRY_SECS));

        let mut handles = Vec::new();
        for _ in 0..10 {
            let session = Arc::clone(&session);
            handles.push(tokio::spawn(async move {
                session.call::<Me>(Call::get("api/v1/me")).await
            }));
        }
        for handle in handles {
            handle.await.unwrap().unwrap();
        }

        assert_eq!(issuer.refresh_tokens_accepted().len(), 1);
        let requests = me_requests(&api).await;
        assert_eq!(requests.len(), 10);
        let carried: Vec<&str> = requests
            .iter()
            .filter_map(|request| bearer(request))
            .collect();
        assert_eq!(carried.len(), 10);
        let refreshed = carried[0];
        assert!(carried.iter().all(|token| *token == refreshed));
        assert_eq!(stored_oidc(&store).await.access_token, refreshed);
    }

    #[tokio::test]
    async fn concurrent_calls_share_one_failed_refresh() {
        let idp = MockServer::start().await;
        test_support::mount_discovery(&idp).await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(503).set_delay(Duration::from_millis(200)))
            .mount(&idp)
            .await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &idp.uri()).await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = Arc::new(session_for(&api, store.clone(), &clock));
        session
            .sign_in_with_tokens(tokens(
                &idp.uri(),
                "access-1",
                Some("rt-1"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();
        clock.set(start_time() + time::Duration::seconds(PAST_EXPIRY_SECS));

        let mut handles = Vec::new();
        for _ in 0..10 {
            let session = Arc::clone(&session);
            handles.push(tokio::spawn(async move {
                session.call::<Me>(Call::get("api/v1/me")).await
            }));
        }
        let mut raw = 0;
        let mut shared = 0;
        for handle in handles {
            match handle.await.unwrap() {
                Err(ClientError::UnexpectedStatus { status })
                    if status == StatusCode::SERVICE_UNAVAILABLE =>
                {
                    raw += 1;
                }
                Err(ClientError::RefreshFailed(inner)) => {
                    assert!(
                        matches!(
                            inner.as_ref(),
                            ClientError::UnexpectedStatus { status }
                                if *status == StatusCode::SERVICE_UNAVAILABLE
                        ),
                        "{inner:?}"
                    );
                    shared += 1;
                }
                other => panic!("unexpected result: {other:?}"),
            }
        }
        assert_eq!((raw, shared), (1, 9));
        assert_eq!(token_requests(&idp).await.len(), 1);
        let kept = stored_oidc(&store).await;
        assert_eq!(kept.access_token, "access-1");
        assert_eq!(kept.refresh_token.as_deref(), Some("rt-1"));
        assert_eq!(
            kept.expires_at,
            Some(start_time() + time::Duration::seconds(300))
        );

        // A call that starts after the failed grant tries again.
        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                ClientError::UnexpectedStatus { status }
                    if status == StatusCode::SERVICE_UNAVAILABLE
            ),
            "{error:?}"
        );
        assert_eq!(token_requests(&idp).await.len(), 2);
    }

    #[tokio::test]
    async fn concurrent_calls_share_one_discovery_failure() {
        let idp = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(503).set_delay(Duration::from_millis(200)))
            .mount(&idp)
            .await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &idp.uri()).await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = Arc::new(session_for(&api, store.clone(), &clock));
        session
            .sign_in_with_tokens(tokens(
                &idp.uri(),
                "access-1",
                Some("rt-1"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();
        clock.set(start_time() + time::Duration::seconds(PAST_EXPIRY_SECS));

        let mut handles = Vec::new();
        for _ in 0..10 {
            let session = Arc::clone(&session);
            handles.push(tokio::spawn(async move {
                session.call::<Me>(Call::get("api/v1/me")).await
            }));
        }
        let mut raw = 0;
        let mut shared = 0;
        for handle in handles {
            match handle.await.unwrap() {
                Err(ClientError::UnexpectedStatus { status })
                    if status == StatusCode::SERVICE_UNAVAILABLE =>
                {
                    raw += 1;
                }
                Err(ClientError::RefreshFailed(inner)) => {
                    assert!(
                        matches!(
                            inner.as_ref(),
                            ClientError::UnexpectedStatus { status }
                                if *status == StatusCode::SERVICE_UNAVAILABLE
                        ),
                        "{inner:?}"
                    );
                    shared += 1;
                }
                other => panic!("unexpected result: {other:?}"),
            }
        }
        assert_eq!((raw, shared), (1, 9));
        let discovery = "/.well-known/openid-configuration";
        assert_eq!(
            requests(&idp, wiremock::http::Method::GET, discovery)
                .await
                .len(),
            1
        );

        // A call that starts after the failed discovery tries again.
        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                ClientError::UnexpectedStatus { status }
                    if status == StatusCode::SERVICE_UNAVAILABLE
            ),
            "{error:?}"
        );
        assert_eq!(
            requests(&idp, wiremock::http::Method::GET, discovery)
                .await
                .len(),
            2
        );
    }

    #[tokio::test]
    async fn concurrent_calls_share_a_transport_failure() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let idp = MockServer::start().await;
        let base = idp.uri();
        let document = json!({
            "issuer": &base,
            "token_endpoint": format!("http://127.0.0.1:{port}/token"),
        });
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(document))
            .mount(&idp)
            .await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &base).await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        // As in `an_unreachable_idp_keeps_the_session`, the longer connect timeout lets a closed
        // loopback port on Windows refuse the connection instead of timing out.
        let mut options = test_options();
        options.connect_timeout = Duration::from_secs(10);
        let session = Arc::new(
            Session::new(
                AxonClient::new(Url::parse(&api.uri()).unwrap(), &options).unwrap(),
                store.clone(),
                ClientKind::Cli,
            )
            .with_clock(Arc::new(clock.clone())),
        );
        session
            .sign_in_with_tokens(tokens(
                &base,
                "access-1",
                Some("rt-1"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();
        clock.set(start_time() + time::Duration::seconds(PAST_EXPIRY_SECS));

        let mut handles = Vec::new();
        for _ in 0..10 {
            let session = Arc::clone(&session);
            handles.push(tokio::spawn(async move {
                session.call::<Me>(Call::get("api/v1/me")).await
            }));
        }
        let mut raw = 0;
        let mut shared = 0;
        for handle in handles {
            match handle.await.unwrap() {
                Err(ClientError::Http(HttpError::Connect { .. })) => raw += 1,
                Err(ClientError::RefreshFailed(inner)) => {
                    assert!(
                        matches!(inner.as_ref(), ClientError::Http(HttpError::Connect { .. })),
                        "{inner:?}"
                    );
                    shared += 1;
                }
                other => panic!("unexpected result: {other:?}"),
            }
        }
        assert_eq!((raw, shared), (1, 9));
        let kept = stored_oidc(&store).await;
        assert_eq!(kept.access_token, "access-1");
        assert_eq!(kept.refresh_token.as_deref(), Some("rt-1"));
        assert!(me_requests(&api).await.is_empty());
    }

    #[tokio::test]
    async fn a_session_saved_by_another_process_is_adopted() {
        let api = MockServer::start().await;
        mount_me_any_ok(&api).await;
        let store = MemoryStore::default();
        let clock = ManualClock::new(start_time());
        let session_a = session_for(&api, store.clone(), &clock);
        let session_b = session_for(&api, store.clone(), &clock);
        session_a
            .sign_in_with_tokens(tokens(
                "https://idp.example",
                "old-access",
                Some("rt-1"),
                Some(Duration::from_secs(10)),
            ))
            .await
            .unwrap();
        clock.set(start_time() + time::Duration::seconds(20));
        session_b
            .sign_in_with_api_key(SecretString::from("api-key-1"))
            .await
            .unwrap();

        session_a.call::<Me>(Call::get("api/v1/me")).await.unwrap();

        let requests = me_requests(&api).await;
        assert_eq!(requests.len(), 1);
        assert_eq!(bearer(&requests[0]), Some("api-key-1"));
        assert_eq!(auth_config_reads(&api).await, 0);
    }

    #[tokio::test]
    async fn a_proxy_401_starts_no_refresh() {
        let api = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .respond_with(
                ResponseTemplate::new(401).set_body_raw("<html>Unauthorized</html>", "text/html"),
            )
            .mount(&api)
            .await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = session_for(&api, store.clone(), &clock);
        session
            .sign_in_with_tokens(tokens(
                "https://idp.example",
                "access-1",
                Some("rt-1"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();

        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();

        assert!(
            matches!(error, ClientError::UnexpectedStatus { status } if status == StatusCode::UNAUTHORIZED),
            "{error:?}"
        );
        assert_eq!(auth_config_reads(&api).await, 0);
        let kept = stored_oidc(&store).await;
        assert_eq!(kept.access_token, "access-1");
        assert_eq!(kept.refresh_token.as_deref(), Some("rt-1"));
    }

    #[tokio::test]
    async fn two_sessions_share_one_rotation() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        mount_oidc_config(&api, &issuer.issuer()).await;
        mount_me_any_ok(&api).await;
        let store = MemoryStore::default();
        let clock = ManualClock::new(start_time());
        let first = session_for(&api, store.clone(), &clock);
        let second = session_for(&api, store.clone(), &clock);
        first
            .sign_in_with_tokens(live_tokens(&issuer, "old-access").await)
            .await
            .unwrap();
        clock.set(start_time() + time::Duration::seconds(PAST_EXPIRY_SECS));
        assert!(second.is_signed_in().await.unwrap());

        let (a, b) = tokio::join!(
            first.call::<Me>(Call::get("api/v1/me")),
            second.call::<Me>(Call::get("api/v1/me")),
        );
        a.unwrap();
        b.unwrap();

        assert_eq!(issuer.refresh_tokens_accepted().len(), 1);
        assert_eq!(issuer.refresh_reuse_attempts(), 0);
        let requests = me_requests(&api).await;
        assert_eq!(requests.len(), 2);
        let first_token = bearer(&requests[0]).expect("a bearer");
        let second_token = bearer(&requests[1]).expect("a bearer");
        assert_eq!(first_token, second_token);
        assert_eq!(stored_oidc(&store).await.access_token, first_token);
    }

    #[tokio::test]
    async fn an_api_key_401_is_reported_without_refresh() {
        let api = MockServer::start().await;
        mount_me_unauthorized(&api).await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = session_for(&api, store.clone(), &clock);
        session
            .sign_in_with_api_key(SecretString::from("api-key-1"))
            .await
            .unwrap();

        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();

        assert!(
            matches!(&error, ClientError::Api(api_error) if api_error.status == StatusCode::UNAUTHORIZED),
            "{error:?}"
        );
        assert_eq!(error.code(), Some(ErrorCode::Unauthenticated));
        assert_eq!(auth_config_reads(&api).await, 0);
        assert!(matches!(
            store.load().await.unwrap(),
            Some(StoredSession::ApiKey { .. })
        ));
    }

    #[tokio::test]
    async fn an_api_key_session_after_a_switch_to_oidc_is_signed_out() {
        let api = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .respond_with(problem_response(
                403,
                "Gateway token not allowed",
                "gateway_token_not_allowed",
            ))
            .mount(&api)
            .await;
        mount_oidc_config(&api, "https://idp.example").await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = session_for(&api, store.clone(), &clock);
        session
            .sign_in_with_api_key(SecretString::from("api-key-1"))
            .await
            .unwrap();

        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();

        assert!(matches!(error, ClientError::NotSignedIn), "{error:?}");
        assert!(store.load().await.unwrap().is_none());
        assert_eq!(auth_config_reads(&api).await, 1);

        // While the server is still in api_key mode the 403 is reported as is.
        let api = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .respond_with(problem_response(
                403,
                "Gateway token not allowed",
                "gateway_token_not_allowed",
            ))
            .mount(&api)
            .await;
        mount_api_key_config(&api).await;
        let store = MemoryStore::default();
        let session = session_for(&api, store.clone(), &clock);
        session
            .sign_in_with_api_key(SecretString::from("api-key-1"))
            .await
            .unwrap();

        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();

        assert!(
            matches!(&error, ClientError::Api(api_error) if api_error.status == StatusCode::FORBIDDEN),
            "{error:?}"
        );
        assert_eq!(error.code(), Some(ErrorCode::GatewayTokenNotAllowed));
        assert_eq!(auth_config_reads(&api).await, 1);
        assert!(matches!(
            store.load().await.unwrap(),
            Some(StoredSession::ApiKey { .. })
        ));
    }

    #[tokio::test]
    async fn a_mode_switch_reads_as_unauthenticated() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/auth/config"))
            .respond_with(oidc_config_response(&issuer.issuer()))
            .up_to_n_times(1)
            .mount(&api)
            .await;
        mount_api_key_config(&api).await;
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .respond_with(unauthorized())
            .up_to_n_times(1)
            .mount(&api)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .respond_with(me_ok())
            .up_to_n_times(1)
            .mount(&api)
            .await;
        mount_me_unauthorized(&api).await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = session_for(&api, store.clone(), &clock);
        session
            .sign_in_with_tokens(device_tokens(&issuer).await)
            .await
            .unwrap();

        session.call::<Me>(Call::get("api/v1/me")).await.unwrap();
        assert_eq!(issuer.refresh_tokens_accepted().len(), 1);

        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();

        assert!(
            matches!(&error, ClientError::Api(api_error) if api_error.status == StatusCode::UNAUTHORIZED),
            "{error:?}"
        );
        assert_eq!(error.code(), Some(ErrorCode::Unauthenticated));
        assert_eq!(issuer.refresh_tokens_accepted().len(), 1);
        assert!(store.load().await.unwrap().is_none());
        assert_eq!(auth_config_reads(&api).await, 2);
    }

    #[tokio::test]
    async fn call_empty_accepts_a_204() {
        let api = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&api)
            .await;
        let clock = ManualClock::new(start_time());
        let session = session_for(&api, MemoryStore::default(), &clock);
        session
            .sign_in_with_api_key(SecretString::from("api-key-1"))
            .await
            .unwrap();

        session.call_empty(Call::get("api/v1/me")).await.unwrap();
    }

    #[tokio::test]
    async fn logs_hold_no_tokens() {
        bridge_log_records();
        let idp = MockServer::start().await;
        test_support::mount_discovery(&idp).await;
        test_support::mount_token_response(
            &idp,
            200,
            test_support::tokens_body("access-new-secret", "refresh-new-secret"),
        )
        .await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &idp.uri()).await;
        mount_me_for(&api, "access-new-secret").await;
        let clock = ManualClock::new(start_time());
        let session = session_for(&api, MemoryStore::default(), &clock);
        session
            .sign_in_with_tokens(tokens(
                &idp.uri(),
                "access-old-secret",
                Some("refresh-old-secret"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();
        clock.set(start_time() + time::Duration::seconds(PAST_EXPIRY_SECS));

        let (logs, _guard) = capture_logs_at(Level::TRACE);
        session.call::<Me>(Call::get("api/v1/me")).await.unwrap();
        let text = logs.text();

        assert!(text.contains("rotated"), "{text}");
        for secret in [
            "access-old-secret",
            "refresh-old-secret",
            "access-new-secret",
            "refresh-new-secret",
        ] {
            assert!(!text.contains(secret), "{secret} reached the logs: {text}");
        }
    }

    #[tokio::test]
    async fn a_failed_save_never_presents_the_spent_token() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        mount_oidc_config(&api, &issuer.issuer()).await;
        mount_me_any_ok(&api).await;
        let clock = ManualClock::new(start_time());
        let store = FaultyStore::new();
        let session = Session::new(client_for(&api.uri()), store.clone(), ClientKind::Cli)
            .with_clock(Arc::new(clock.clone()));
        session
            .sign_in_with_tokens(live_tokens(&issuer, "old-access").await)
            .await
            .unwrap();
        let spent = stored_oidc(&store.inner).await.refresh_token;

        clock.set(start_time() + time::Duration::seconds(280));
        store.fail_saves.store(true, Ordering::SeqCst);
        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();
        assert!(matches!(error, ClientError::Store(_)), "{error:?}");
        store.fail_saves.store(false, Ordering::SeqCst);

        // The rotated access token, held in memory only, now nears its own expiry. The store
        // still holds the spent refresh token, which must not be presented again.
        clock.set(start_time() + time::Duration::seconds(280 + 280));
        session.call::<Me>(Call::get("api/v1/me")).await.unwrap();
        assert_eq!(issuer.refresh_tokens_accepted().len(), 2);
        assert_eq!(issuer.refresh_reuse_attempts(), 0);
        let requests = me_requests(&api).await;
        let carried = bearer(requests.last().unwrap()).expect("a bearer");
        let kept = stored_oidc(&store.inner).await;
        assert_eq!(kept.access_token, carried);
        assert_ne!(kept.refresh_token, spent);
    }

    #[tokio::test]
    async fn a_save_that_keeps_failing_keeps_the_rotation_in_memory() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        mount_oidc_config(&api, &issuer.issuer()).await;
        mount_me_any_ok(&api).await;
        let clock = ManualClock::new(start_time());
        let store = FaultyStore::new();
        let session = Session::new(client_for(&api.uri()), store.clone(), ClientKind::Cli)
            .with_clock(Arc::new(clock.clone()));
        session
            .sign_in_with_tokens(live_tokens(&issuer, "old-access").await)
            .await
            .unwrap();
        store.fail_saves.store(true, Ordering::SeqCst);

        // Two rotations that cannot be saved: each presents the token the last one returned.
        for (step, at) in [(1, 280), (2, 560)] {
            clock.set(start_time() + time::Duration::seconds(at));
            let error = session
                .call::<Me>(Call::get("api/v1/me"))
                .await
                .unwrap_err();
            assert!(matches!(error, ClientError::Store(_)), "{error:?}");
            assert_eq!(issuer.refresh_tokens_accepted().len(), step);
            assert_eq!(issuer.refresh_reuse_attempts(), 0);
        }
        assert_eq!(stored_oidc(&store.inner).await.access_token, "old-access");

        // Once the store accepts saves again, the in-memory session is saved and refreshed.
        store.fail_saves.store(false, Ordering::SeqCst);
        clock.set(start_time() + time::Duration::seconds(840));
        session.call::<Me>(Call::get("api/v1/me")).await.unwrap();
        assert_eq!(issuer.refresh_tokens_accepted().len(), 3);
        assert_eq!(issuer.refresh_reuse_attempts(), 0);
        let requests = me_requests(&api).await;
        let carried = bearer(requests.last().unwrap()).expect("a bearer");
        assert_eq!(stored_oidc(&store.inner).await.access_token, carried);
    }

    #[tokio::test]
    async fn a_failed_save_yields_to_a_sign_in_elsewhere() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        mount_oidc_config(&api, &issuer.issuer()).await;
        mount_me_any_ok(&api).await;
        let clock = ManualClock::new(start_time());
        let store = FaultyStore::new();
        let session = Session::new(client_for(&api.uri()), store.clone(), ClientKind::Cli)
            .with_clock(Arc::new(clock.clone()));
        session
            .sign_in_with_tokens(live_tokens(&issuer, "old-access").await)
            .await
            .unwrap();
        clock.set(start_time() + time::Duration::seconds(280));
        store.fail_saves.store(true, Ordering::SeqCst);
        session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();
        store.fail_saves.store(false, Ordering::SeqCst);

        // Another process signs in with a local key; its session wins over the unsaved rotation.
        let other = Session::new(client_for(&api.uri()), store.clone(), ClientKind::Cli);
        other
            .sign_in_with_api_key(SecretString::from("axk_other"))
            .await
            .unwrap();
        clock.set(start_time() + time::Duration::seconds(280 + 280));
        session.call::<Me>(Call::get("api/v1/me")).await.unwrap();
        let requests = me_requests(&api).await;
        assert_eq!(bearer(requests.last().unwrap()), Some("axk_other"));
        assert_eq!(issuer.refresh_tokens_accepted().len(), 1);
        assert!(matches!(
            store.load().await.unwrap(),
            Some(StoredSession::ApiKey { .. })
        ));
    }

    /// A session over `store` whose expired token starts a refresh that `idp` answers after
    /// 400 ms, and the call that runs it, so a test can act while the grant is in flight.
    async fn slow_refresh_in_flight(
        api: &MockServer,
        idp: &MockServer,
        store: MemoryStore,
    ) -> (
        Arc<Session<MemoryStore>>,
        tokio::task::JoinHandle<Result<Me, ClientError>>,
    ) {
        test_support::mount_discovery(idp).await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(test_support::tokens_body("access-2", "rt-2"))
                    .set_delay(Duration::from_millis(400)),
            )
            .mount(idp)
            .await;
        mount_oidc_config(api, &idp.uri()).await;
        mount_me_any_ok(api).await;
        let clock = ManualClock::new(start_time());
        let session = Arc::new(session_for(api, store, &clock));
        session
            .sign_in_with_tokens(tokens(
                &idp.uri(),
                "access-1",
                Some("rt-1"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();
        clock.set(start_time() + time::Duration::seconds(PAST_EXPIRY_SECS));
        let background = Arc::clone(&session);
        let call = tokio::spawn(async move { background.call::<Me>(Call::get("api/v1/me")).await });
        // Let the call reach the grant.
        tokio::time::sleep(Duration::from_millis(150)).await;
        (session, call)
    }

    #[tokio::test]
    async fn a_sign_out_during_a_refresh_stays_signed_out() {
        let (api, idp) = (MockServer::start().await, MockServer::start().await);
        let store = MemoryStore::default();
        let (session, call) = slow_refresh_in_flight(&api, &idp, store.clone()).await;

        session.sign_out().await.unwrap();
        call.await.unwrap().unwrap();

        assert_eq!(token_requests(&idp).await.len(), 1);
        assert!(store.load().await.unwrap().is_none());
        assert!(!session.is_signed_in().await.unwrap());
    }

    #[tokio::test]
    async fn a_sign_out_elsewhere_during_a_refresh_stays_signed_out() {
        let (api, idp) = (MockServer::start().await, MockServer::start().await);
        let store = MemoryStore::default();
        let (_session, call) = slow_refresh_in_flight(&api, &idp, store.clone()).await;

        let other = Session::new(client_for(&api.uri()), store.clone(), ClientKind::Cli);
        other.sign_out().await.unwrap();
        call.await.unwrap().unwrap();

        assert_eq!(token_requests(&idp).await.len(), 1);
        assert!(store.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_sign_in_during_a_refresh_is_kept() {
        let (api, idp) = (MockServer::start().await, MockServer::start().await);
        let store = MemoryStore::default();
        let (session, call) = slow_refresh_in_flight(&api, &idp, store.clone()).await;

        session
            .sign_in_with_api_key(SecretString::from("axk_new"))
            .await
            .unwrap();
        call.await.unwrap().unwrap();

        assert!(matches!(
            store.load().await.unwrap(),
            Some(StoredSession::ApiKey { .. })
        ));
        session.call::<Me>(Call::get("api/v1/me")).await.unwrap();
        let requests = me_requests(&api).await;
        assert_eq!(bearer(requests.last().unwrap()), Some("axk_new"));
    }

    async fn mount_discovery_with(idp: &MockServer, extra: &[(&str, String)]) {
        let base = idp.uri();
        let mut document = json!({
            "issuer": base,
            "token_endpoint": format!("{base}/token"),
            "device_authorization_endpoint": format!("{base}/device_authorization"),
            "authorization_endpoint": format!("{base}/authorize"),
        });
        for (name, value) in extra {
            document[*name] = json!(value);
        }
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(document))
            .mount(idp)
            .await;
    }

    async fn sign_in_oidc_for_sign_out(
        issuer: &str,
        api: &MockServer,
        store: MemoryStore,
    ) -> (Session<MemoryStore>, String, String) {
        mount_oidc_config(api, issuer).await;
        let clock = ManualClock::new(start_time());
        let session = session_for(api, store, &clock);
        let granted = tokens(
            issuer,
            "access-secret",
            Some("refresh-secret"),
            Some(Duration::from_secs(300)),
        );
        session.sign_in_with_tokens(granted).await.unwrap();
        (
            session,
            "access-secret".to_owned(),
            "refresh-secret".to_owned(),
        )
    }

    #[tokio::test]
    async fn sign_out_revokes_refresh_token_and_clears_store() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        let store = MemoryStore::default();
        let (session, _access, refresh) =
            sign_in_oidc_for_sign_out(&issuer.issuer(), &api, store.clone()).await;

        let outcome = session.sign_out().await.unwrap();

        assert!(outcome.was_signed_in);
        assert_eq!(outcome.revocation, Revocation::Revoked);
        assert!(outcome.end_session.is_none());
        assert!(store.load().await.unwrap().is_none());
        assert_eq!(issuer.revoked_tokens(), vec![refresh.clone()]);
        let oidc = test_support::client_for(&issuer.issuer()).await;
        let error = oidc
            .refresh(&SecretString::from(refresh))
            .await
            .unwrap_err();
        let ClientError::OAuth(oauth) = &error else {
            panic!("expected an OAuth error, got {error:?}");
        };
        assert_eq!(oauth.code, "invalid_grant");
    }

    #[tokio::test]
    async fn sign_out_clears_store_when_revocation_fails() {
        let issuer = TestIssuer::start().await.unwrap();
        issuer.fail_revocation(true);
        let api = MockServer::start().await;
        let store = MemoryStore::default();
        let (session, _access, _refresh) =
            sign_in_oidc_for_sign_out(&issuer.issuer(), &api, store.clone()).await;

        let outcome = session.sign_out().await.unwrap();

        assert!(outcome.was_signed_in);
        assert_eq!(outcome.revocation, Revocation::Failed);
        assert!(outcome.end_session.is_none());
        assert!(store.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn sign_out_clears_store_when_load_fails() {
        let api = MockServer::start().await;
        let store = FaultyStore::new();
        let session = Session::new(client_for(&api.uri()), store.clone(), ClientKind::Cli);
        store
            .inner
            .save(&StoredSession::Oidc {
                issuer: "https://idp.example".to_owned(),
                access_token: SecretString::from("access"),
                expires_at: None,
                refresh_token: Some(SecretString::from("refresh")),
            })
            .await
            .unwrap();
        store.fail_loads.store(true, Ordering::SeqCst);

        let outcome = session.sign_out().await.unwrap();

        assert!(outcome.was_signed_in);
        assert_eq!(outcome.revocation, Revocation::Failed);
        assert!(outcome.end_session.is_none());
        store.fail_loads.store(false, Ordering::SeqCst);
        assert!(store.inner.load().await.unwrap().is_none());

        let store = FaultyStore::new();
        let session = Session::new(client_for(&api.uri()), store.clone(), ClientKind::Cli);
        store
            .inner
            .save(&StoredSession::ApiKey {
                key: SecretString::from("axk_key"),
            })
            .await
            .unwrap();
        store.fail_clears.store(true, Ordering::SeqCst);
        let error = session.sign_out().await.unwrap_err();
        assert!(matches!(error, ClientError::Store(_)), "{error:?}");
    }

    #[tokio::test]
    async fn sign_out_gives_up_on_a_hung_provider() {
        let idp = MockServer::start().await;
        let base = idp.uri();
        mount_discovery_with(&idp, &[("revocation_endpoint", format!("{base}/revoke"))]).await;
        Mock::given(method("POST"))
            .and(path("/revoke"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
            .mount(&idp)
            .await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &base).await;
        let store = MemoryStore::default();
        let clock = ManualClock::new(start_time());
        let session = Session::new(client_for(&api.uri()), store.clone(), ClientKind::Cli)
            .with_clock(Arc::new(clock))
            .with_sign_out_timeout(Duration::from_millis(200));
        session
            .sign_in_with_tokens(tokens(
                &base,
                "access",
                Some("refresh"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();

        let started = Instant::now();
        let outcome = session.sign_out().await.unwrap();

        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(outcome.revocation, Revocation::Failed);
        assert!(store.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn sign_out_reports_not_supported_without_revocation_endpoint() {
        let idp = MockServer::start().await;
        test_support::mount_discovery(&idp).await;
        let api = MockServer::start().await;
        let store = MemoryStore::default();
        let (session, _access, _refresh) =
            sign_in_oidc_for_sign_out(&idp.uri(), &api, store.clone()).await;

        let outcome = session.sign_out().await.unwrap();

        assert_eq!(outcome.revocation, Revocation::NotSupported);
        assert!(store.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn sign_out_never_sends_refresh_token_to_foreign_issuer() {
        let other = MockServer::start().await;
        let base = other.uri();
        mount_discovery_with(
            &other,
            &[
                ("revocation_endpoint", format!("{base}/revoke")),
                ("end_session_endpoint", format!("{base}/end_session")),
            ],
        )
        .await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &base).await;
        let store = MemoryStore::default();
        let clock = ManualClock::new(start_time());
        let session = session_for(&api, store.clone(), &clock);
        session
            .sign_in_with_tokens(tokens(
                "https://issuer-a.example",
                "access",
                Some("refresh"),
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();

        let redirect = Url::parse("http://127.0.0.1:9999/auth/logout").unwrap();
        let outcome = session.sign_out_with_end_session(&redirect).await.unwrap();

        assert!(outcome.was_signed_in);
        assert_eq!(outcome.revocation, Revocation::Failed);
        assert!(outcome.end_session.is_none());
        assert!(store.load().await.unwrap().is_none());
        assert!(
            requests(&other, wiremock::http::Method::POST, "/revoke")
                .await
                .is_empty()
        );
    }

    #[tokio::test]
    async fn sign_out_revokes_unsaved_rotated_token() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        mount_oidc_config(&api, &issuer.issuer()).await;
        mount_me_any_ok(&api).await;
        let clock = ManualClock::new(start_time());
        let store = FaultyStore::new();
        let session = Session::new(client_for(&api.uri()), store.clone(), ClientKind::Cli)
            .with_clock(Arc::new(clock.clone()));
        session
            .sign_in_with_tokens(live_tokens(&issuer, "old-access").await)
            .await
            .unwrap();
        let spent = stored_oidc(&store.inner).await.refresh_token.unwrap();
        clock.set(start_time() + time::Duration::seconds(PAST_EXPIRY_SECS));
        store.fail_saves.store(true, Ordering::SeqCst);
        let error = session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();
        assert!(matches!(error, ClientError::Store(_)), "{error:?}");
        let rotated = {
            let gate = session.gate.lock().await;
            let unsaved = gate.unsaved.as_ref().expect("an unsaved rotation");
            match &unsaved.rotated {
                StoredSession::Oidc {
                    refresh_token: Some(token),
                    ..
                } => token.expose_secret().to_owned(),
                _ => panic!("the unsaved rotation holds no refresh token"),
            }
        };
        assert_ne!(rotated, spent);

        let outcome = session.sign_out().await.unwrap();

        assert_eq!(outcome.revocation, Revocation::Revoked);
        assert_eq!(issuer.revoked_tokens(), [rotated]);
        assert!(store.inner.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn sign_out_revokes_an_unsaved_rotation_when_the_load_fails() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        mount_oidc_config(&api, &issuer.issuer()).await;
        mount_me_any_ok(&api).await;
        let clock = ManualClock::new(start_time());
        let store = FaultyStore::new();
        let session = Session::new(client_for(&api.uri()), store.clone(), ClientKind::Cli)
            .with_clock(Arc::new(clock.clone()));
        session
            .sign_in_with_tokens(live_tokens(&issuer, "old-access").await)
            .await
            .unwrap();
        let spent = stored_oidc(&store.inner).await.refresh_token.unwrap();
        clock.set(start_time() + time::Duration::seconds(PAST_EXPIRY_SECS));
        store.fail_saves.store(true, Ordering::SeqCst);
        session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();
        store.fail_loads.store(true, Ordering::SeqCst);

        let outcome = session.sign_out().await.unwrap();

        assert!(outcome.was_signed_in);
        assert_eq!(outcome.revocation, Revocation::Revoked);
        let revoked = issuer.revoked_tokens();
        assert_eq!(revoked.len(), 1);
        assert_ne!(revoked[0], spent, "the spent token was revoked");
        assert!(store.inner.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn sign_out_keeps_an_unsaved_rotation_when_clear_fails() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        mount_oidc_config(&api, &issuer.issuer()).await;
        mount_me_any_ok(&api).await;
        let clock = ManualClock::new(start_time());
        let store = FaultyStore::new();
        let session = Session::new(client_for(&api.uri()), store.clone(), ClientKind::Cli)
            .with_clock(Arc::new(clock.clone()));
        session
            .sign_in_with_tokens(live_tokens(&issuer, "old-access").await)
            .await
            .unwrap();
        clock.set(start_time() + time::Duration::seconds(PAST_EXPIRY_SECS));
        store.fail_saves.store(true, Ordering::SeqCst);
        session
            .call::<Me>(Call::get("api/v1/me"))
            .await
            .unwrap_err();
        let rotated = {
            let gate = session.gate.lock().await;
            let unsaved = gate.unsaved.as_ref().expect("an unsaved rotation");
            match &unsaved.rotated {
                StoredSession::Oidc {
                    refresh_token: Some(token),
                    ..
                } => token.expose_secret().to_owned(),
                _ => panic!("the unsaved rotation holds no refresh token"),
            }
        };
        store.fail_clears.store(true, Ordering::SeqCst);

        let error = session.sign_out().await.unwrap_err();
        assert!(matches!(error, ClientError::Store(_)), "{error:?}");
        assert!(
            session.gate.lock().await.unsaved.is_some(),
            "the unsaved rotation was lost when the clear failed"
        );

        store.fail_clears.store(false, Ordering::SeqCst);
        let outcome = session.sign_out().await.unwrap();
        assert_eq!(outcome.revocation, Revocation::Revoked);
        assert_eq!(issuer.revoked_tokens(), [rotated]);
    }

    #[tokio::test]
    async fn sign_out_in_api_key_mode_and_when_signed_out_is_not_applicable() {
        let api = MockServer::start().await;
        let store = MemoryStore::default();
        let clock = ManualClock::new(start_time());
        let session = session_for(&api, store.clone(), &clock);
        session
            .sign_in_with_api_key(SecretString::from("axk_key"))
            .await
            .unwrap();

        let outcome = session.sign_out().await.unwrap();
        assert!(outcome.was_signed_in);
        assert_eq!(outcome.revocation, Revocation::NotApplicable);
        assert!(outcome.end_session.is_none());
        assert!(store.load().await.unwrap().is_none());

        let outcome = session.sign_out().await.unwrap();
        assert!(!outcome.was_signed_in);
        assert_eq!(outcome.revocation, Revocation::NotApplicable);
        assert!(outcome.end_session.is_none());
    }

    #[tokio::test]
    async fn sign_out_without_a_refresh_token_is_not_applicable() {
        let idp = MockServer::start().await;
        let base = idp.uri();
        mount_discovery_with(&idp, &[("revocation_endpoint", format!("{base}/revoke"))]).await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &base).await;
        let store = MemoryStore::default();
        let clock = ManualClock::new(start_time());
        let session = session_for(&api, store.clone(), &clock);
        session
            .sign_in_with_tokens(tokens(
                &base,
                "access",
                None,
                Some(Duration::from_secs(300)),
            ))
            .await
            .unwrap();

        let outcome = session.sign_out().await.unwrap();

        assert!(outcome.was_signed_in);
        assert_eq!(outcome.revocation, Revocation::NotApplicable);
        assert!(store.load().await.unwrap().is_none());
        assert!(
            requests(&idp, wiremock::http::Method::POST, "/revoke")
                .await
                .is_empty()
        );
    }

    #[tokio::test]
    async fn sign_out_with_end_session_builds_url_for_oidc_only() {
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        let store = MemoryStore::default();
        let (session, _access, _refresh) =
            sign_in_oidc_for_sign_out(&issuer.issuer(), &api, store).await;
        let redirect = Url::parse("http://127.0.0.1:9999/auth/logout").unwrap();

        let outcome = session.sign_out_with_end_session(&redirect).await.unwrap();
        assert_eq!(outcome.revocation, Revocation::Revoked);
        let end_session = outcome.end_session.expect("an end-session URL");
        let state = end_session
            .url
            .query_pairs()
            .find(|(name, _)| name == "state")
            .map(|(_, value)| value.into_owned())
            .expect("a state parameter");
        assert!(end_session.verify_state(&state).is_ok());

        let api_key_session = session_for(
            &api,
            MemoryStore::default(),
            &ManualClock::new(start_time()),
        );
        api_key_session
            .sign_in_with_api_key(SecretString::from("axk_key"))
            .await
            .unwrap();
        let outcome = api_key_session
            .sign_out_with_end_session(&redirect)
            .await
            .unwrap();
        assert!(outcome.end_session.is_none());
    }

    #[tokio::test]
    async fn sign_out_logs_no_secrets() {
        bridge_log_records();
        let issuer = TestIssuer::start().await.unwrap();
        let api = MockServer::start().await;
        let store = MemoryStore::default();
        let clock = ManualClock::new(start_time());
        let session = session_for(&api, store, &clock);
        mount_oidc_config(&api, &issuer.issuer()).await;
        let granted = device_tokens(&issuer).await;
        let access = granted.access_token.expose_secret().to_owned();
        let refresh = granted
            .refresh_token
            .as_ref()
            .expect("a refresh token")
            .expose_secret()
            .to_owned();
        session.sign_in_with_tokens(granted).await.unwrap();
        let redirect = Url::parse("http://127.0.0.1:9999/auth/logout").unwrap();

        let (logs, _guard) = capture_logs_at(Level::TRACE);
        let outcome = session.sign_out_with_end_session(&redirect).await.unwrap();
        let state = outcome
            .end_session
            .expect("an end-session URL")
            .url
            .query_pairs()
            .find(|(name, _)| name == "state")
            .map(|(_, value)| value.into_owned())
            .expect("a state parameter");
        let text = logs.text();

        for secret in [access.as_str(), refresh.as_str(), state.as_str()] {
            assert!(!text.contains(secret), "a secret reached the logs: {text}");
        }
    }

    /// A token answer whose access token lives 20 s, under twice the refresh skew.
    fn short_tokens_body(access: &str, refresh: &str) -> Value {
        json!({
            "access_token": access,
            "token_type": "Bearer",
            "expires_in": 20,
            "refresh_token": refresh,
        })
    }

    #[tokio::test]
    async fn a_short_lived_token_is_not_refreshed_before_every_call() {
        let idp = MockServer::start().await;
        test_support::mount_discovery(&idp).await;
        test_support::mount_token_response(&idp, 200, short_tokens_body("access-2", "rt-2")).await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &idp.uri()).await;
        mount_me_any_ok(&api).await;
        let clock = ManualClock::new(start_time());
        let session = session_for(&api, MemoryStore::default(), &clock);
        session
            .sign_in_with_tokens(tokens(
                &idp.uri(),
                "access-1",
                Some("rt-1"),
                Some(Duration::from_secs(20)),
            ))
            .await
            .unwrap();

        // Half the 20 s lifetime is the skew: 20 s and 15 s left are fresh.
        for at in [0, 5] {
            clock.set(start_time() + time::Duration::seconds(at));
            session.call::<Me>(Call::get("api/v1/me")).await.unwrap();
        }
        assert!(token_requests(&idp).await.is_empty());

        // 8 s left: refresh once, and the new 20 s token is fresh for the next call.
        clock.set(start_time() + time::Duration::seconds(12));
        session.call::<Me>(Call::get("api/v1/me")).await.unwrap();
        session.call::<Me>(Call::get("api/v1/me")).await.unwrap();
        assert_eq!(token_requests(&idp).await.len(), 1);
        let requests = me_requests(&api).await;
        let carried: Vec<_> = requests.iter().filter_map(bearer).collect();
        assert_eq!(carried, ["access-1", "access-1", "access-2", "access-2"]);
    }

    #[tokio::test]
    async fn concurrent_calls_share_one_short_lived_refresh() {
        let idp = MockServer::start().await;
        test_support::mount_discovery(&idp).await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(short_tokens_body("access-2", "rt-2"))
                    .set_delay(Duration::from_millis(100)),
            )
            .mount(&idp)
            .await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &idp.uri()).await;
        mount_me_any_ok(&api).await;
        let clock = ManualClock::new(start_time());
        let session = Arc::new(session_for(&api, MemoryStore::default(), &clock));
        session
            .sign_in_with_tokens(tokens(
                &idp.uri(),
                "access-1",
                Some("rt-1"),
                Some(Duration::from_secs(20)),
            ))
            .await
            .unwrap();
        clock.set(start_time() + time::Duration::seconds(21));

        let mut handles = Vec::new();
        for _ in 0..10 {
            let session = Arc::clone(&session);
            handles.push(tokio::spawn(async move {
                session.call::<Me>(Call::get("api/v1/me")).await
            }));
        }
        for handle in handles {
            handle.await.unwrap().unwrap();
        }
        assert_eq!(token_requests(&idp).await.len(), 1);
    }

    #[derive(Clone)]
    struct WriteThenFailStore {
        inner: MemoryStore,
    }

    impl TokenStore for WriteThenFailStore {
        type Lock = <MemoryStore as TokenStore>::Lock;

        async fn load(&self) -> Result<Option<StoredSession>, StoreError> {
            self.inner.load().await
        }

        async fn save(&self, session: &StoredSession) -> Result<(), StoreError> {
            self.inner.save(session).await?;
            Err(StoreError::new(std::io::Error::other(
                "the test store fails after writing",
            )))
        }

        async fn clear(&self) -> Result<(), StoreError> {
            self.inner.clear().await
        }

        async fn lock(&self) -> Result<Self::Lock, StoreError> {
            self.inner.lock().await
        }
    }

    #[derive(Clone)]
    struct RecordingStore {
        inner: MemoryStore,
        clears: Arc<std::sync::atomic::AtomicUsize>,
        fail_saves: bool,
    }

    impl RecordingStore {
        fn new() -> Self {
            Self {
                inner: MemoryStore::default(),
                clears: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
                fail_saves: true,
            }
        }

        fn clear_count(&self) -> usize {
            self.clears.load(Ordering::SeqCst)
        }
    }

    impl TokenStore for RecordingStore {
        type Lock = <MemoryStore as TokenStore>::Lock;

        async fn load(&self) -> Result<Option<StoredSession>, StoreError> {
            self.inner.load().await
        }

        async fn save(&self, session: &StoredSession) -> Result<(), StoreError> {
            if self.fail_saves {
                return Err(StoreError::new(std::io::Error::other(
                    "the test store refuses saves",
                )));
            }
            self.inner.save(session).await
        }

        async fn clear(&self) -> Result<(), StoreError> {
            self.clears.fetch_add(1, Ordering::SeqCst);
            self.inner.clear().await
        }

        async fn lock(&self) -> Result<Self::Lock, StoreError> {
            self.inner.lock().await
        }
    }

    async fn idp_with_revocation(idp: &MockServer) {
        let base = idp.uri();
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "issuer": base,
                "token_endpoint": format!("{base}/token"),
                "revocation_endpoint": format!("{base}/revoke"),
                "authorization_endpoint": format!("{base}/authorize"),
            })))
            .mount(idp)
            .await;
        Mock::given(method("POST"))
            .and(path("/revoke"))
            .respond_with(ResponseTemplate::new(200))
            .mount(idp)
            .await;
    }

    #[tokio::test]
    async fn checked_api_key_is_not_saved_when_the_server_refuses_it() {
        let api = MockServer::start().await;
        mount_me_unauthorized_for(&api, "bad-key").await;
        let clock = ManualClock::new(start_time());
        let store = MemoryStore::default();
        let session = session_for(&api, store.clone(), &clock);
        let error = session
            .sign_in_with_checked_api_key(SecretString::from("bad-key"))
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            ClientError::Api(ref api) if api.code() == ErrorCode::Unauthenticated
        ));
        assert!(store.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn checked_api_key_is_removed_when_the_save_fails_after_writing_it() {
        let api = MockServer::start().await;
        mount_me_for(&api, "good-key").await;
        let clock = ManualClock::new(start_time());
        let store = WriteThenFailStore {
            inner: MemoryStore::default(),
        };
        let session = session_for(&api, store.clone(), &clock);
        let error = session
            .sign_in_with_checked_api_key(SecretString::from("good-key"))
            .await
            .unwrap_err();
        assert!(matches!(error, ClientError::Store(_)));
        assert!(store.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn failed_token_save_revokes_the_new_refresh_token() {
        let idp = MockServer::start().await;
        idp_with_revocation(&idp).await;
        let oidc = test_support::client_for(&idp.uri()).await;
        let api = MockServer::start().await;
        mount_oidc_config(&api, &idp.uri()).await;
        let clock = ManualClock::new(start_time());

        let failing = FaultyStore::new();
        failing.fail_saves.store(true, Ordering::SeqCst);
        let session = session_for(&api, failing, &clock);
        let error = session
            .sign_in_with_tokens_or_revoke(
                &oidc,
                tokens(
                    &idp.uri(),
                    "access-new",
                    Some("rt-new"),
                    Some(Duration::from_secs(300)),
                ),
            )
            .await
            .unwrap_err();
        assert!(matches!(error, ClientError::Store(_)));
        let revocations = requests(&idp, wiremock::http::Method::POST, "/revoke").await;
        assert_eq!(revocations.len(), 1);
        assert_eq!(
            form(&revocations[0]).get("token").map(String::as_str),
            Some("rt-new")
        );

        let idp2 = MockServer::start().await;
        idp_with_revocation(&idp2).await;
        let oidc2 = test_support::client_for(&idp2.uri()).await;
        let api2 = MockServer::start().await;
        mount_oidc_config(&api2, &idp2.uri()).await;
        let holding = WriteThenFailStore {
            inner: MemoryStore::default(),
        };
        let session2 = session_for(&api2, holding.clone(), &clock);
        let error = session2
            .sign_in_with_tokens_or_revoke(
                &oidc2,
                tokens(
                    &idp2.uri(),
                    "access-new-2",
                    Some("rt-new-2"),
                    Some(Duration::from_secs(300)),
                ),
            )
            .await
            .unwrap_err();
        assert!(matches!(error, ClientError::Store(_)));
        let revocations2 = requests(&idp2, wiremock::http::Method::POST, "/revoke").await;
        assert_eq!(revocations2.len(), 1);
        assert_eq!(
            form(&revocations2[0]).get("token").map(String::as_str),
            Some("rt-new-2")
        );
        assert!(holding.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn failed_token_save_without_a_refresh_token_clears_a_half_written_store() {
        let api = MockServer::start().await;
        let idp = MockServer::start().await;
        idp_with_revocation(&idp).await;
        let oidc = test_support::client_for(&idp.uri()).await;
        let clock = ManualClock::new(start_time());

        let store = RecordingStore::new();
        let session = session_for(&api, store.clone(), &clock);
        let error = session
            .sign_in_with_tokens_or_revoke(
                &oidc,
                tokens(
                    &idp.uri(),
                    "access-only",
                    None,
                    Some(Duration::from_secs(300)),
                ),
            )
            .await
            .unwrap_err();
        assert!(matches!(error, ClientError::Store(_)));
        assert_eq!(store.clear_count(), 1);

        let earlier = RecordingStore::new();
        earlier
            .inner
            .save(&StoredSession::ApiKey {
                key: SecretString::from("earlier-key"),
            })
            .await
            .unwrap();
        let session2 = session_for(&api, earlier.clone(), &clock);
        let error = session2
            .sign_in_with_tokens_or_revoke(
                &oidc,
                tokens(
                    &idp.uri(),
                    "access-only-2",
                    None,
                    Some(Duration::from_secs(300)),
                ),
            )
            .await
            .unwrap_err();
        assert!(matches!(error, ClientError::Store(_)));
        assert_eq!(earlier.clear_count(), 0);
        assert!(matches!(
            earlier.load().await.unwrap(),
            Some(StoredSession::ApiKey { .. })
        ));
    }

    #[test]
    fn is_transient_covers_network_429_5xx_and_refresh_failed() {
        let api_error = |status: StatusCode| {
            ClientError::Api(crate::error::ApiError {
                status,
                problem: axon_core::wire::Problem {
                    kind: "urn:axon:problem:unknown".to_owned(),
                    title: "unknown".to_owned(),
                    status: u16::from(status),
                    code: ErrorCode::Unknown,
                    request_id: None,
                    detail: None,
                    teams: None,
                    capability: None,
                    resets_at: None,
                    attempts: None,
                },
                retry_after: None,
            })
        };
        assert!(
            ClientError::Http(HttpError::RetryNotAllowed {
                method: axon_http::Method::POST,
            })
            .is_transient()
        );
        assert!(api_error(StatusCode::TOO_MANY_REQUESTS).is_transient());
        assert!(api_error(StatusCode::INTERNAL_SERVER_ERROR).is_transient());
        assert!(
            ClientError::UnexpectedStatus {
                status: StatusCode::SERVICE_UNAVAILABLE,
            }
            .is_transient()
        );
        assert!(
            ClientError::RefreshFailed(Arc::new(ClientError::UnexpectedStatus {
                status: StatusCode::BAD_GATEWAY,
            }))
            .is_transient()
        );
        assert!(!ClientError::NotSignedIn.is_transient());
        assert!(!api_error(StatusCode::BAD_REQUEST).is_transient());
        assert!(
            !ClientError::UnexpectedStatus {
                status: StatusCode::NOT_FOUND,
            }
            .is_transient()
        );
        assert!(!ClientError::RefreshFailed(Arc::new(ClientError::NotSignedIn)).is_transient());
    }
}
