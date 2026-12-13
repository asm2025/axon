//! Auth: token verification, principals, bootstrap and the gateway-token and team services.

pub mod codes;
mod context;
mod error;
mod principal;

pub use context::AuthContext;
pub use error::{AuthError, ServiceError, Unauthenticated};
pub use principal::{Principal, emails_match};
