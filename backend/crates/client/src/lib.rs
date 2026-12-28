#![expect(
    clippy::result_large_err,
    reason = "ClientError::Api carries the full problem document the API answered with"
)]

//! Client: the typed Rust client of the `/api/v1` API and its sign-in flows.
//!
//! [`AxonClient`] holds a checked base URL and the HTTP client. A base URL may be `https`, or
//! `http` only on a loopback host (`localhost`, `127.0.0.0/8` or `::1`), and it may carry no
//! credentials, query or fragment; [`check_url`] enforces the same rule on every endpoint learned
//! from an identity provider's discovery document, so a token or authorization code never goes to
//! an insecure URL.
//!
//! The session signs in against the identity provider and attaches the stored credential to each
//! request. When the access token is expired, or the server answers 401, the session refreshes once:
//! in process under a single-flight gate, and across processes under the store's lock after
//! reloading the store. A refresh token is presented only to the issuer that minted it. A refused
//! refresh clears the stored session and reports [`ClientError::NotSignedIn`] (or the 401 that
//! started it); a failed refresh keeps the store as it is, so the next call tries again.
//!
//! Every `/api/v1` operation has one typed method on [`Session`], taking and returning the
//! `axon_core::wire` types.
//!
//! The token stores live with the callers: this crate defines the store contract, and the CLI and
//! the app bring their own implementations.

mod api;
mod client;
mod error;
#[cfg(any(test, feature = "loopback"))]
mod loopback;
pub mod oidc;
mod session;
pub mod storage;
mod store;
mod url_rule;

pub use axon_http::{HttpError, HttpOptions, RootSource, StatusCode, Url};
pub use client::AxonClient;
pub use error::{ApiError, ClientError, ClientKind, LoopbackError, OAuthError};
#[cfg(any(test, feature = "loopback"))]
pub use loopback::{AuthorizationCallback, LogoutCallback, LoopbackReceiver};
pub use oidc::{DeviceCode, EndSession, OidcClient, PkcePending, PkceStart, Revocation, TokenSet};
pub use session::{REFRESH_SKEW, Session, SignOutOutcome};
pub use store::{MemoryStore, StoreError, StoredSession, TokenStore};
pub use url_rule::check_url;
