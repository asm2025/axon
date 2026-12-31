//! Auth: token verification, principals, bootstrap and the gateway-token and team services.
//!
//! # Credentials
//!
//! A request carries one bearer credential, and [`Authenticator::authenticate`] turns it into a
//! [`Principal`] for a [`RouteGroup`]:
//!
//! | Mode      | Credential                       | `/api/v1` ([`RouteGroup::Api`])        | Gateway routes ([`RouteGroup::Gateway`])    |
//! |-----------|----------------------------------|----------------------------------------|---------------------------------------------|
//! | `oidc`    | access token (a JWT) of the provider | verified; the user is provisioned      | verified; the user is provisioned           |
//! | `oidc`    | gateway token (`axk_` and 43)    | [`AuthError::GatewayTokenNotAllowed`]  | accepted when its owner is of the issuer    |
//! | `api_key` | the local key (`auth.api_key`)   | accepted: the local admin              | accepted: the local admin                   |
//! | `api_key` | gateway token of the local admin | refused                                | accepted                                    |
//! | `api_key` | anything else                    | refused                                | refused                                     |
//!
//! A disabled account is refused on both groups ([`AuthError::AccountDisabled`]); a pending one
//! only on the gateway routes ([`AuthError::AccountPending`]), because on `/api/v1` it may read its
//! own profile and use an invite. The reasons inside [`AuthError::Unauthenticated`] are for the log:
//! the HTTP layer (F6) answers every one alike.
//!
//! # What F6 wires at boot
//!
//! - **One principal cache.** Build one `Arc<PrincipalCache>` with `auth.principal_cache_ttl` and
//!   the same `Clock` as the [`AuthContext`], and give that same `Arc` to [`Authenticator::start`]
//!   and to [`spawn_listener`], whose [`UserChanges`](axon_data::user_changes::UserChanges) comes
//!   from `UserChanges::listen(pool)`. A second cache would never hear an eviction. Readiness
//!   reports [`ListenerWatch::is_running`], from the [`ListenerWatch`] that `ListenerHandle::watch`
//!   gives while the handle stays with shutdown: a listener that panicked leaves each cached
//!   principal stale for up to `auth.principal_cache_ttl`.
//! - **Signing keys.** Spawn `OidcVerifier::keep_fresh(settings.oidc.jwks_refresh_interval)` as a
//!   task on an `Arc<OidcVerifier>`, and report readiness from `OidcVerifier::is_ready`. Nothing
//!   loads the keys on demand: until the task has fetched them, `verify` answers
//!   `NotLoaded`, which [`Authenticator`] turns into [`AuthError::Unavailable`]. The discovery
//!   document is read once per process and kept: the keys at its `jwks_uri` are refreshed, but a
//!   provider that moves `jwks_uri` or `userinfo_endpoint` is followed only after a restart.
//! - **The admin check.** Call [`startup_admin_check`] once at boot. It looks at the environment
//!   itself: only `qa` and `production`, only in `oidc` mode and only without a bootstrap rule, can
//!   fail it.
//! - **The authenticator.** Call [`Authenticator::start`] at boot. In `api_key` mode it makes sure
//!   the local admin exists and is active, and fails for a missing or malformed key. Serve requests
//!   with [`Authenticator::authenticate_gated`], whose gate is asked once, and only for a verified
//!   access token whose subject is neither cached nor known to the database: it limits the
//!   sign-ins of *new* subjects, and never refuses a user that exists. A refusal is
//!   [`AuthError::RateLimited`], with nobody provisioned and userinfo not asked.
//!   [`Authenticator::authenticate`] is the same with a gate that always admits.
//! - **The pool.** `database.max_connections` must count the connection the listener holds for the
//!   life of the process, and one spare while it replaces a connection that went silent.
//! - **Shutdown.** `ListenerHandle::stop` comes before `PgPool::close`: the pool waits for every
//!   connection to come back, and the listener's would not.
//! - **Statuses.** [`ServiceError::Busy`] (a lock that kept changing; the same request can succeed
//!   later) has no status of its own here: F6 chooses it.
//!
//! # How stale a principal can be
//!
//! A [`Principal`] is a copy of the user row, held up to `auth.principal_cache_ttl`. A changed role
//! or status is seen by the other processes on the next `LISTEN` notification, which evicts the
//! user from their caches; when the listener is down (or has lost its connection, which clears the
//! cache) that is at most `principal_cache_ttl` later.
//!
//! The services that write on behalf of a principal do not trust the copy. Each re-reads the acting
//! user inside its transaction, after the lock it may have queued on, and refuses an account that is
//! no longer allowed (a deleted one is [`ServiceError::NotFound`], except where noted):
//!
//! - [`Users::update`] and an admin's [`Users::delete`]: an active admin, after the admin lock and
//!   the last-admin guard (a deleted one is [`ServiceError::Forbidden`]); [`Users::delete_me`]
//!   reads its own row under the same locks and requires it active and the confirmation to match.
//! - [`Teams::make_owner`], [`Teams::remove_owner`] and [`Teams::delete_ownerless`]: an active
//!   admin, after the admin lock and before the team lock.
//! - Every [`Teams`] change that takes the team lock (rename, delete, member roles, removals, invite
//!   revocation): an active user who still has the role, after the team lock.
//! - [`Teams::create`], [`Teams::create_invite`] and [`Tokens::create`]: an active user, before the
//!   commit (for the invite and the token, after the lock on the team or the user row).
//! - [`Teams::redeem_invite`]: a user who is not disabled (a pending user joins and stays pending)
//!   and, for an invite restricted to an email, who has that address verified in the row, before
//!   the commit. A profile change evicts no cache, so the copy may still hold an address the row
//!   has lost.
//!
//! What is left reads or acts without a lock a disabling could be queued behind: [`Users::me`],
//! the lists and getters, and [`Tokens::revoke`], whose one `UPDATE` touches only the token's own
//! row. They check the principal alone, so a change that commits while they run is seen by the next
//! request, as it would be had the request come a moment earlier.

mod authenticate;
mod bootstrap;
mod cache;
pub mod codes;
mod context;
mod error;
pub mod keys;
mod listener;
mod names;
pub mod oidc;
mod principal;
mod teams;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
mod tokens;
mod users;

pub use authenticate::{Authenticated, Authenticator, Credential, ProvisioningGate, RouteGroup};
pub use bootstrap::{StartupError, startup_admin_check};
pub use cache::{LoadTicket, PrincipalCache};
pub use context::AuthContext;
pub use error::{AuthError, ServiceError, Unauthenticated};
pub use listener::{ListenerHandle, ListenerWatch, spawn_listener};
pub use principal::{Principal, emails_match};
pub use teams::{CreatedInvite, INVITE_LIFETIME, InvitePreview, TeamDetail, Teams};
pub use tokens::{CreatedToken, MAX_LIVE_TOKENS, Tokens};
pub use users::{Me, UserDetail, UserPatch, Users};
