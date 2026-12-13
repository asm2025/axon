//! `OpenID` Connect: the discovery document, the signing keys and the verification of access tokens.

mod discovery;
mod verifier;

use std::time::Duration;

use axon_config::{JwtAlgorithm, OidcSettings};

pub use discovery::{BoxFuture, DiscoveryDocument, JwksSource, OidcDiscovery, OidcError};
pub use verifier::{KID_REFETCH_INTERVAL, OidcVerifier, VerifiedToken, VerifyError};

/// `issuer` without one trailing `/`, the form issuers are compared and stored in. The `Url` type
/// adds that slash to a host-only URL, which providers leave out.
#[must_use]
pub fn normalize_issuer(issuer: &str) -> &str {
    issuer.strip_suffix('/').unwrap_or(issuer)
}

/// What a token is verified against.
#[derive(Clone, Debug)]
pub struct VerifierConfig {
    /// The normalized issuer.
    pub issuer: String,
    /// A token must name one of these in `aud`.
    pub audiences: Vec<String>,
    /// The signature algorithms a token may use.
    pub algorithms: Vec<JwtAlgorithm>,
    /// How far the clocks of the provider and of this process may differ.
    pub leeway: Duration,
}

impl VerifierConfig {
    /// The settings as a verifier reads them, or `None` when they name no issuer.
    #[must_use]
    pub fn from_settings(oidc: &OidcSettings) -> Option<Self> {
        let issuer = oidc.issuer.as_ref()?;
        Some(Self {
            issuer: normalize_issuer(issuer.as_str()).to_owned(),
            audiences: oidc.audiences.clone(),
            algorithms: oidc.algorithms.clone(),
            leeway: oidc.leeway,
        })
    }
}
