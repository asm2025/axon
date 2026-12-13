//! Auth: token verification, principals, bootstrap and the gateway-token and team services.

mod authenticate;
mod bootstrap;
mod cache;
pub mod codes;
mod context;
mod error;
mod listener;
mod names;
pub mod oidc;
mod principal;
mod teams;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
mod tokens;
mod users;

pub use authenticate::{Authenticator, Credential, RouteGroup};
pub use bootstrap::{StartupError, startup_admin_check};
pub use cache::{LoadTicket, PrincipalCache};
pub use context::AuthContext;
pub use error::{AuthError, ServiceError, Unauthenticated};
pub use listener::{ListenerHandle, spawn_listener};
pub use principal::{Principal, emails_match};
pub use teams::{CreatedInvite, INVITE_LIFETIME, InvitePreview, TeamDetail, Teams};
pub use tokens::{CreatedToken, MAX_LIVE_TOKENS, Tokens};
pub use users::{Me, UserDetail, UserPatch, Users};
