//! Who a bearer credential stands for: the sign-in through the identity provider, which provisions
//! the user, copies the profile and applies the bootstrap rule, and the gates on the account.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use axon_config::{AuthMode, ClaimNames, UserinfoMode};
use axon_core::{OwnerScope, UserId, UserRole, UserStatus};
use axon_data::audit::AuditEvent;
use axon_data::tokens;
use axon_data::users::{self, NewUser, Profile, UserRow};
use axon_data::{DataError, LOCAL_ISSUER};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Map, Value};
use subtle::ConstantTimeEq as _;
use tracing::{debug, instrument, warn};

use crate::codes::{GATEWAY_TOKEN_PREFIX, has_gateway_shape, hash_secret};
use crate::oidc::{
    OidcDiscovery, OidcError, OidcVerifier, VerifiedToken, VerifyError, normalize_issuer,
};
use crate::principal::{flag_claim, profile_from_claims, text_claim};
use crate::{
    AuthContext, AuthError, Principal, PrincipalCache, Unauthenticated, bootstrap, emails_match,
};

/// How often a sign-in tries to provision a user that others insert and delete at the same time.
const PROVISION_ATTEMPTS: usize = 3;

/// A credential that names nothing there is.
const UNKNOWN_TOKEN: AuthError = AuthError::Unauthenticated(Unauthenticated::UnknownToken);

/// What [`Authenticator::authenticate_gated`] asks before a sign-in provisions a new user: `Ok`
/// lets it, `Err(wait)` refuses it, and the client is told to retry after `wait`.
pub type ProvisioningGate<'a> = dyn Fn() -> Result<(), Duration> + Send + Sync + 'a;

/// What a request presents as its bearer: an access token, a gateway token or the local key.
pub struct Credential(SecretString);

impl Credential {
    #[must_use]
    pub fn new(secret: SecretString) -> Self {
        Self(secret)
    }
}

impl fmt::Debug for Credential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Credential([REDACTED])")
    }
}

/// Which routes a request is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteGroup {
    /// `/api/v1`, where a `pending` user is let in, to see their own account.
    Api,
    /// `/v1`, for active users only.
    Gateway,
}

/// Who a credential stands for, and the fixed owner scope of a gateway token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Authenticated {
    pub principal: Principal,
    /// Fixed owner scope for a gateway token; `None` for an OIDC access token or the local key.
    pub token_scope: Option<OwnerScope>,
}

/// Turns a credential into the [`Principal`] it stands for.
pub struct Authenticator {
    ctx: AuthContext,
    cache: Arc<PrincipalCache>,
    mode: Mode,
}

enum Mode {
    Oidc {
        /// Normalized, as `users.issuer` stores it.
        issuer: String,
        verifier: Arc<OidcVerifier>,
        discovery: Arc<OidcDiscovery>,
    },
    ApiKey {
        local_user: UserId,
    },
}

/// What one sign-in says about its user.
struct SignIn {
    issuer: String,
    subject: String,
    profile: Profile,
    /// Set when userinfo was asked and gave no answer.
    unanswered: Option<Unanswered>,
}

/// What the token says by itself of the claims that [`Profile`] cannot show as missing.
struct Unanswered {
    /// The token's `email_verified`, when it states a boolean.
    verified: Option<bool>,
    /// Whether the token states a name.
    named: bool,
}

/// Whether `secret` is the local `key`, compared in constant time. A key that does not have the
/// shape of a gateway token is no key at all, so an empty or malformed bearer never matches a
/// setting that is empty or malformed.
fn matches_local_key(key: Option<&SecretString>, secret: &str) -> bool {
    key.map(ExposeSecret::expose_secret)
        .filter(|key| has_gateway_shape(key))
        .is_some_and(|key| bool::from(key.as_bytes().ct_eq(secret.as_bytes())))
}

impl Authenticator {
    /// An authenticator for the mode of `ctx.settings`. In `oidc` mode `oidc` verifies the tokens;
    /// in `api_key` mode it is not used, and the local user is made sure of.
    ///
    /// # Errors
    ///
    /// [`AuthError::Unavailable`] when `oidc` mode is given no provider or names no issuer, when
    /// `api_key` mode has no key of the shape of a gateway token (`axon-config` checks it too), and
    /// when the database cannot be reached; [`AuthError::Internal`] when it refuses.
    pub async fn start(
        ctx: AuthContext,
        cache: Arc<PrincipalCache>,
        oidc: Option<(Arc<OidcVerifier>, Arc<OidcDiscovery>)>,
    ) -> Result<Self, AuthError> {
        let mode = match ctx.settings.mode {
            AuthMode::Oidc => {
                let (verifier, discovery) = oidc.ok_or(AuthError::Unavailable)?;
                let issuer = ctx.settings.oidc.issuer.as_ref();
                let issuer = issuer.ok_or(AuthError::Unavailable)?;
                Mode::Oidc {
                    issuer: normalize_issuer(issuer.as_str()).to_owned(),
                    verifier,
                    discovery,
                }
            }
            AuthMode::ApiKey => {
                // Without a usable key every request would be refused: fail at boot, not then.
                let key = ctx
                    .settings
                    .api_key
                    .as_ref()
                    .map(ExposeSecret::expose_secret);
                if !key.is_some_and(has_gateway_shape) {
                    return Err(AuthError::Unavailable);
                }
                Mode::ApiKey {
                    local_user: ensure_local_user(&ctx).await?,
                }
            }
        };
        Ok(Self { ctx, cache, mode })
    }

    /// The user `credential` stands for, on the routes of `group`. Anyone who presents a verified
    /// token may become a new user: [`Authenticator::authenticate_gated`] lets the caller limit that.
    ///
    /// # Errors
    ///
    /// [`AuthError::Unauthenticated`] for a credential that does not hold,
    /// [`AuthError::AccountDisabled`], [`AuthError::AccountPending`] on [`RouteGroup::Gateway`],
    /// [`AuthError::GatewayTokenNotAllowed`] for a gateway token on [`RouteGroup::Api`] in `oidc`
    /// mode, [`AuthError::Unavailable`] while the signing keys or the database are out of reach,
    /// [`AuthError::Internal`] when the database refuses, and [`AuthError::Code`] when a gateway
    /// token cannot be hashed.
    pub async fn authenticate(
        &self,
        credential: &Credential,
        group: RouteGroup,
    ) -> Result<Authenticated, AuthError> {
        self.authenticate_gated(credential, group, &|| Ok(())).await
    }

    /// Like [`Authenticator::authenticate`], and asks `provisioning_gate` before it provisions a
    /// user. The gate is called at most once, and only when the subject of a verified access token
    /// is neither cached nor known to the database, so that a user who is already known is never
    /// refused by it. It is called before userinfo is asked and before anything is inserted;
    /// `Err(wait)` ends the sign-in with [`AuthError::RateLimited`], and nobody is provisioned.
    ///
    /// One path is not gated: a user known to the database who is deleted while the sign-in is in
    /// flight is provisioned anew by the update step without asking the gate.
    ///
    /// # Errors
    ///
    /// Those of [`Authenticator::authenticate`], and [`AuthError::RateLimited`] when the gate
    /// refuses.
    #[instrument(skip_all, fields(group = ?group))]
    pub async fn authenticate_gated(
        &self,
        credential: &Credential,
        group: RouteGroup,
        provisioning_gate: &ProvisioningGate<'_>,
    ) -> Result<Authenticated, AuthError> {
        let secret = credential.0.expose_secret();
        match &self.mode {
            Mode::ApiKey { local_user } => self.with_local_key(secret, *local_user, group).await,
            Mode::Oidc {
                issuer,
                verifier,
                discovery,
            } => {
                if !secret.starts_with(GATEWAY_TOKEN_PREFIX) {
                    return self
                        .with_access_token(
                            issuer,
                            verifier,
                            discovery,
                            credential,
                            group,
                            provisioning_gate,
                        )
                        .await;
                }
                match group {
                    RouteGroup::Api => Err(AuthError::GatewayTokenNotAllowed),
                    RouteGroup::Gateway => self.with_gateway_token(secret, issuer, group).await,
                }
            }
        }
    }

    /// `api_key` mode: the local key stands for the local user. A gateway token of the local user
    /// is accepted on the gateway routes only.
    async fn with_local_key(
        &self,
        secret: &str,
        local_user: UserId,
        group: RouteGroup,
    ) -> Result<Authenticated, AuthError> {
        if self.is_local_key(secret) {
            let local = self.principal(local_user).await?;
            let principal = account_gate(local.ok_or(UNKNOWN_TOKEN)?, group)?;
            return Ok(Authenticated {
                principal,
                token_scope: None,
            });
        }
        match group {
            RouteGroup::Api => Err(AuthError::Unauthenticated(Unauthenticated::WrongKey)),
            RouteGroup::Gateway if secret.starts_with(GATEWAY_TOKEN_PREFIX) => {
                self.with_gateway_token(secret, LOCAL_ISSUER, group).await
            }
            // An access token of an identity provider, which this mode does not use.
            RouteGroup::Gateway => Err(AuthError::Unauthenticated(Unauthenticated::WrongMode)),
        }
    }

    /// Whether `secret` is `auth.api_key`, compared in constant time.
    fn is_local_key(&self, secret: &str) -> bool {
        matches_local_key(self.ctx.settings.api_key.as_ref(), secret)
    }

    /// `oidc` mode: the access token is verified, and its user is provisioned on first sight.
    async fn with_access_token(
        &self,
        issuer: &str,
        verifier: &OidcVerifier,
        discovery: &OidcDiscovery,
        credential: &Credential,
        group: RouteGroup,
        provisioning_gate: &ProvisioningGate<'_>,
    ) -> Result<Authenticated, AuthError> {
        let token = verifier
            .verify(credential.0.expose_secret())
            .await
            .map_err(|error| match error {
                VerifyError::NotLoaded => AuthError::Unavailable,
                VerifyError::Rejected(reason) => AuthError::Unauthenticated(reason),
            })?;
        let principal = match self.cache.get_by_subject(issuer, &token.subject) {
            Some(principal) => principal,
            None => {
                self.load(issuer, discovery, &credential.0, token, provisioning_gate)
                    .await?
            }
        };
        let principal = account_gate(principal, group)?;
        Ok(Authenticated {
            principal,
            token_scope: None,
        })
    }

    /// A gateway token, which only the users of the current mode (`mode_issuer`) can hold. Nothing
    /// is asked of the database unless the credential has the shape of a token.
    async fn with_gateway_token(
        &self,
        secret: &str,
        mode_issuer: &str,
        group: RouteGroup,
    ) -> Result<Authenticated, AuthError> {
        if !has_gateway_shape(secret) {
            return Err(AuthError::Unauthenticated(Unauthenticated::Malformed));
        }
        let hash = hash_secret(secret)?;
        let now = self.ctx.clock.now();
        let live = {
            let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
            tokens::find_live_by_hash(&mut conn, &hash, now).await?
        };
        let live = live.ok_or(UNKNOWN_TOKEN)?;
        if live.owner_issuer != mode_issuer {
            return Err(AuthError::Unauthenticated(Unauthenticated::WrongMode));
        }
        let owner = self.principal(live.user_id).await?;
        let principal = account_gate(owner.ok_or(UNKNOWN_TOKEN)?, group)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the composite foreign key binds the live token to an existing membership"
        )]
        let scope = match live.team_id {
            Some(team) => OwnerScope::team(principal.actor(), team),
            None => OwnerScope::personal(principal.actor()),
        };
        // Only a token that was let through counts as used.
        let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
        tokens::touch(&mut conn, live.id, now).await?;
        Ok(Authenticated {
            principal,
            token_scope: Some(scope),
        })
    }

    /// The principal of the user `id`, from the cache or else from the database, which it is then
    /// cached from. The profile is not updated: only a sign-in writes it. `None` when there is no
    /// such user.
    async fn principal(&self, id: UserId) -> Result<Option<Principal>, AuthError> {
        if let Some(cached) = self.cache.get(id) {
            return Ok(Some(cached));
        }
        // Before anything is read: a change committed from here on keeps this load out of the cache.
        let ticket = self.cache.ticket();
        let found = {
            let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
            users::get(&mut conn, id).await?
        };
        let Some(user) = found else {
            return Ok(None);
        };
        let principal = Principal::from(&user);
        self.cache.insert(ticket, principal.clone());
        Ok(Some(principal))
    }

    /// The principal of a verified token that is not cached: the user is provisioned or brought up
    /// to date, and then cached, whatever its status. `provisioning_gate` is asked once, only for a
    /// subject that no user has, and before userinfo is.
    async fn load(
        &self,
        issuer: &str,
        discovery: &OidcDiscovery,
        access_token: &SecretString,
        token: VerifiedToken,
        provisioning_gate: &ProvisioningGate<'_>,
    ) -> Result<Principal, AuthError> {
        // Before anything is read: a change committed from here on keeps this load out of the cache.
        let ticket = self.cache.ticket();
        let found = {
            let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
            users::find_by_subject(&mut conn, issuer, &token.subject).await?
        };
        let user = if let Some(found) = found {
            let sign_in = self
                .read_sign_in(issuer, discovery, access_token, token)
                .await;
            self.update_known(found, &sign_in).await?
        } else {
            // The gate is charged here even when another request then wins the insert race.
            provisioning_gate().map_err(|retry_after| AuthError::RateLimited { retry_after })?;
            let sign_in = self
                .read_sign_in(issuer, discovery, access_token, token)
                .await;
            // Another request may insert the user first: `provision` settles that.
            self.provision(&sign_in).await?
        };
        let principal = Principal::from(&user);
        self.cache.insert(ticket, principal.clone());
        Ok(principal)
    }

    /// The profile of a verified token, with what userinfo adds to it as `auth.oidc.userinfo` says.
    async fn read_sign_in(
        &self,
        issuer: &str,
        discovery: &OidcDiscovery,
        access_token: &SecretString,
        token: VerifiedToken,
    ) -> SignIn {
        let settings = &self.ctx.settings.oidc;
        let names = &settings.claims;
        let VerifiedToken {
            subject,
            mut claims,
        } = token;
        let ask = match settings.userinfo {
            UserinfoMode::Never => false,
            UserinfoMode::Always => true,
            UserinfoMode::Fallback => {
                text_claim(&claims, &names.email).is_none()
                    || flag_claim(&claims, &names.email_verified).is_none()
                    || text_claim(&claims, &names.name).is_none()
            }
        };
        let mut failed = false;
        if ask {
            match discovery.userinfo(access_token).await {
                Ok(answer) if answer.get("sub").and_then(Value::as_str) == Some(&subject) => {
                    merge(&mut claims, answer, names);
                }
                Ok(_) => {
                    warn!("userinfo answered for another subject; its answer is not used");
                    failed = true;
                }
                // There is nothing to ask, so the token is all the provider says.
                Err(OidcError::NoUserinfo) => debug!("the identity provider has no userinfo"),
                Err(error) => {
                    warn!(
                        error = &error as &dyn std::error::Error,
                        "cannot ask userinfo"
                    );
                    failed = true;
                }
            }
        }
        let unanswered = failed.then(|| Unanswered {
            verified: flag_claim(&claims, &names.email_verified),
            named: text_claim(&claims, &names.name).is_some(),
        });
        SignIn {
            issuer: issuer.to_owned(),
            profile: profile_from_claims(&claims, names, &subject),
            subject,
            unanswered,
        }
    }

    /// Writes the sign-in of the user `found`, and promotes them when they are `pending` and the
    /// bootstrap rule names them.
    async fn update_known(&self, found: UserRow, sign_in: &SignIn) -> Result<UserRow, AuthError> {
        let Some((user, profile)) = self.write_sign_in(found.id, sign_in).await? else {
            // Deleted since it was read: they sign in as a new user, from what the sign-in says.
            return self.provision(sign_in).await;
        };
        if user.status != UserStatus::Pending
            || !bootstrap::matches(&self.ctx.settings.bootstrap, &user.subject, &profile)
        {
            return Ok(user);
        }
        if let Some(admin) = bootstrap::promote(&self.ctx, user.id).await? {
            return Ok(admin);
        }
        // There is an admin, or the user changed since the write: by another request's promotion,
        // say. Answer with what they are now.
        let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
        let current = users::get(&mut conn, user.id).await?;
        Ok(current.unwrap_or(user))
    }

    /// Writes the profile of a sign-in to the user `id`, and returns the row with the profile that
    /// was written. `None` when there is no such user.
    async fn write_sign_in(
        &self,
        id: UserId,
        sign_in: &SignIn,
    ) -> Result<Option<(UserRow, Profile)>, DataError> {
        let now = self.ctx.clock.now();
        let Some(unanswered) = &sign_in.unanswered else {
            let profile = copy(&sign_in.profile);
            let mut conn = self.ctx.pool.acquire().await?;
            let user = users::update_profile(&mut conn, id, &profile, now).await?;
            return Ok(user.map(|user| (user, profile)));
        };
        // Part of what is written comes from the row, so no one else may write it in between: a
        // sign-in that userinfo answered may just have taken the verification away.
        let mut tx = self.ctx.pool.begin().await?;
        let Some(stored) = users::get_for_update(&mut tx, id).await? else {
            return Ok(None);
        };
        let profile = keeping_stored(&sign_in.profile, unanswered, &stored);
        let user = users::update_profile(&mut tx, id, &profile, now).await?;
        tx.commit().await?;
        Ok(user.map(|user| (user, profile)))
    }

    /// The new user of a sign-in, or the one that another request inserted first.
    async fn provision(&self, sign_in: &SignIn) -> Result<UserRow, AuthError> {
        for _ in 0..PROVISION_ATTEMPTS {
            if let Some(user) = self.insert_user(sign_in).await? {
                return Ok(user);
            }
            let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
            let winner =
                users::find_by_subject(&mut conn, &sign_in.issuer, &sign_in.subject).await?;
            if let Some(winner) = winner {
                return Ok(winner);
            }
        }
        // Each winner was deleted before it could be read.
        Err(AuthError::Unavailable)
    }

    /// Inserts the user, as an active admin when the bootstrap rule names them and there is none,
    /// and records it, all in one transaction. `None`, with nothing kept, when the user exists.
    async fn insert_user(&self, sign_in: &SignIn) -> Result<Option<UserRow>, DataError> {
        let ctx = &self.ctx;
        let mut tx = ctx.pool.begin().await?;
        let admin = bootstrap::matches(&ctx.settings.bootstrap, &sign_in.subject, &sign_in.profile)
            && bootstrap::lock_vacancy(&mut tx).await?;
        let (role, status) = if admin {
            (UserRole::Admin, UserStatus::Active)
        } else {
            (UserRole::Member, UserStatus::Pending)
        };
        let new = NewUser {
            id: UserId::generate(&*ctx.ids),
            issuer: sign_in.issuer.clone(),
            subject: sign_in.subject.clone(),
            profile: copy(&sign_in.profile),
            role,
            status,
        };
        let Some(inserted) = users::insert(&mut tx, &new).await? else {
            // The `owners` row goes with the transaction.
            tx.rollback().await?;
            return Ok(None);
        };
        // An insert leaves `last_seen_at` empty.
        let now = ctx.clock.now();
        let seen = users::update_profile(&mut tx, inserted.id, &new.profile, now).await?;
        let user = seen.unwrap_or(inserted);
        let provisioned = AuditEvent::UserProvisioned {
            user: user.id,
            status,
        };
        ctx.audit.record(&mut tx, &provisioned).await?;
        if admin {
            let granted = AuditEvent::BootstrapAdminGranted { user: user.id };
            ctx.audit.record(&mut tx, &granted).await?;
        }
        tx.commit().await?;
        Ok(Some(user))
    }
}

/// The local user of `api_key` mode, inserted or restored as an active admin.
async fn ensure_local_user(ctx: &AuthContext) -> Result<UserId, DataError> {
    let mut tx = ctx.pool.begin().await?;
    let local = users::ensure_local_admin(&mut tx, UserId::generate(&*ctx.ids)).await?;
    tx.commit().await?;
    Ok(local.id)
}

/// Lets `principal` pass to the routes of `group`, unless its account does not allow it.
fn account_gate(principal: Principal, group: RouteGroup) -> Result<Principal, AuthError> {
    match (principal.status, group) {
        (UserStatus::Disabled, _) => Err(AuthError::AccountDisabled),
        (UserStatus::Pending, RouteGroup::Gateway) => Err(AuthError::AccountPending),
        (UserStatus::Pending, RouteGroup::Api) | (UserStatus::Active, _) => Ok(principal),
    }
}

/// Puts what userinfo answered over the token's `claims`. A verification belongs to an address: when
/// userinfo names one that the token does not state itself, the token's `email_verified` does not
/// apply to it.
fn merge(claims: &mut Map<String, Value>, answer: Map<String, Value>, names: &ClaimNames) {
    let token = text_claim(claims, &names.email);
    let another_address = text_claim(&answer, &names.email)
        .is_some_and(|answered| token.is_none_or(|token| !emails_match(token, answered)));
    if another_address {
        claims.remove(&names.email_verified);
    }
    claims.extend(answer);
}

/// The profile of a known user when userinfo gave no answer: what the token lacks stays as `stored`,
/// so that an outage of the provider clears nothing. The stored verification stays with the stored
/// address only, so that it verifies no other.
fn keeping_stored(token: &Profile, unanswered: &Unanswered, stored: &UserRow) -> Profile {
    let mut profile = copy(token);
    if !unanswered.named {
        profile.display_name.clone_from(&stored.display_name);
    }
    if profile.email.is_some() && unanswered.verified.is_some() {
        return profile;
    }
    profile.email = profile.email.or_else(|| stored.email.clone());
    let same_address = match (&profile.email, &stored.email) {
        (Some(email), Some(stored)) => emails_match(email, stored),
        (email, stored) => email.is_none() && stored.is_none(),
    };
    profile.email_verified =
        same_address && stored.email_verified && unanswered.verified != Some(false);
    profile
}

/// `Profile` is not `Clone`.
fn copy(profile: &Profile) -> Profile {
    Profile {
        email: profile.email.clone(),
        email_verified: profile.email_verified,
        display_name: profile.display_name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use axon_config::AuthMode;
    use axon_core::{ManualClock, SequentialIdGenerator, SystemIdGenerator};
    use axon_data::audit::AuditLog;
    use axon_http::testkit::test_client;
    use sqlx::PgPool;

    use super::*;
    use crate::oidc::VerifierConfig;
    use crate::testkit::{TestIssuer, auth_settings, t0};

    #[test]
    fn a_credential_is_never_printed() {
        let credential = Credential::new(SecretString::from("axk_secret"));

        assert_eq!(format!("{credential:?}"), "Credential([REDACTED])");
    }

    #[test]
    fn only_a_gateway_shaped_key_is_a_key() {
        let key = SecretString::from(crate::testkit::LOCAL_KEY);
        assert!(matches_local_key(Some(&key), crate::testkit::LOCAL_KEY));
        assert!(!matches_local_key(Some(&key), ""));
        assert!(!matches_local_key(Some(&key), "axk_"));
        assert!(!matches_local_key(None, ""));
        // A setting that is not a key is matched by nothing, not even by itself.
        for bad in [
            "",
            "axk_",
            "axk_short",
            "not a key",
            "axk_!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!",
        ] {
            let setting = SecretString::from(bad);
            assert!(!matches_local_key(Some(&setting), bad), "{bad:?}");
        }
    }

    /// An authenticator in `oidc` mode that trusts `issuer`.
    async fn authenticator(pool: &PgPool, issuer: &TestIssuer) -> Authenticator {
        let settings = auth_settings(&issuer.issuer(), AuthMode::Oidc).unwrap();
        let ids = Arc::new(SequentialIdGenerator::new());
        let ctx = AuthContext {
            pool: pool.clone(),
            clock: Arc::new(ManualClock::new(t0())),
            ids: ids.clone(),
            audit: Arc::new(AuditLog::new(ids)),
            settings: Arc::new(settings),
        };
        let discovery = Arc::new(OidcDiscovery::new(test_client().unwrap(), &issuer.issuer()));
        let config = VerifierConfig::from_settings(&ctx.settings.oidc).unwrap();
        let verifier = Arc::new(OidcVerifier::new(
            config,
            discovery.clone(),
            Arc::clone(&ctx.clock),
        ));
        let cache = Arc::new(PrincipalCache::new(
            ctx.settings.principal_cache_ttl,
            Arc::clone(&ctx.clock),
        ));
        Authenticator::start(ctx, cache, Some((verifier, discovery)))
            .await
            .unwrap()
    }

    #[sqlx::test(migrator = "axon_data::MIGRATOR")]
    async fn a_known_user_deleted_mid_load_is_provisioned_anew(pool: PgPool) {
        let issuer = TestIssuer::start().await.unwrap();
        let auth = authenticator(&pool, &issuer).await;
        let stored = NewUser {
            id: UserId::generate(&SystemIdGenerator),
            issuer: issuer.issuer(),
            subject: "alice".to_owned(),
            profile: Profile {
                email: Some("alice@example.test".to_owned()),
                email_verified: true,
                display_name: "Alice".to_owned(),
            },
            role: UserRole::Member,
            status: UserStatus::Active,
        };
        let mut tx = pool.begin().await.unwrap();
        let found = users::insert(&mut tx, &stored).await.unwrap().unwrap();
        tx.commit().await.unwrap();
        let mut tx = pool.begin().await.unwrap();
        users::delete(&mut tx, found.id, t0())
            .await
            .unwrap()
            .unwrap();
        tx.commit().await.unwrap();
        // A sign-in whose userinfo call failed, with a token that states no profile claim.
        let sign_in = SignIn {
            issuer: issuer.issuer(),
            subject: "alice".to_owned(),
            profile: Profile {
                email: None,
                email_verified: false,
                display_name: "alice".to_owned(),
            },
            unanswered: Some(Unanswered {
                verified: None,
                named: false,
            }),
        };

        let user = auth.update_known(found.clone(), &sign_in).await.unwrap();

        assert_ne!(user.id, found.id);
        assert_eq!(user.status, UserStatus::Pending);
        assert_eq!(user.role, UserRole::Member);
        // Nothing of the deleted user comes back.
        assert_eq!(user.email, None);
        assert!(!user.email_verified);
        assert_eq!(user.display_name, "alice");
    }
}
