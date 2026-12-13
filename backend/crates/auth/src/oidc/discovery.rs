//! The provider's discovery document, and what it points at: the signing keys and userinfo.

use std::future::Future;
use std::pin::Pin;

use axon_http::{HttpClient, HttpError, Method, RequestBuilder, Url, error_for_status, read_json};
use jsonwebtoken::jwk::JwkSet;
use secrecy::{ExposeSecret as _, SecretString};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use tokio::sync::OnceCell;
use tracing::instrument;

use super::normalize_issuer;

/// A future a trait object can return.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Where the signing keys come from.
pub trait JwksSource: Send + Sync {
    /// The provider's key set as it is now.
    fn fetch(&self) -> BoxFuture<'_, Result<JwkSet, OidcError>>;
}

/// Why the identity provider could not be asked, or what it answered could not be used.
#[derive(Debug, thiserror::Error)]
pub enum OidcError {
    #[error("cannot reach the identity provider")]
    Http(#[source] HttpError),
    #[error("the identity provider sent a document this build cannot read")]
    Document,
    #[error("the discovery document names another issuer")]
    IssuerMismatch,
    #[error("the identity provider has no userinfo endpoint")]
    NoUserinfo,
}

impl From<HttpError> for OidcError {
    fn from(error: HttpError) -> Self {
        match error {
            HttpError::Decode { .. } => Self::Document,
            error => Self::Http(error),
        }
    }
}

/// The parts of `<issuer>/.well-known/openid-configuration` this build reads.
#[derive(Clone, Debug, Deserialize)]
pub struct DiscoveryDocument {
    pub issuer: String,
    pub jwks_uri: Url,
    pub userinfo_endpoint: Option<Url>,
    pub authorization_endpoint: Option<Url>,
    pub token_endpoint: Option<Url>,
    pub device_authorization_endpoint: Option<Url>,
}

/// The identity provider of one issuer.
pub struct OidcDiscovery {
    http: HttpClient,
    /// Normalized.
    issuer: String,
    document: OnceCell<DiscoveryDocument>,
}

impl OidcDiscovery {
    /// The provider at `issuer`. Nothing is asked for yet.
    #[must_use]
    pub fn new(http: HttpClient, issuer: &str) -> Self {
        Self {
            http,
            issuer: normalize_issuer(issuer).to_owned(),
            document: OnceCell::new(),
        }
    }

    /// The discovery document, fetched once and then kept. A failure is not kept.
    ///
    /// # Errors
    ///
    /// [`OidcError::Http`] or [`OidcError::Document`] when it cannot be fetched or read, and
    /// [`OidcError::IssuerMismatch`] when it names another issuer.
    pub async fn document(&self) -> Result<&DiscoveryDocument, OidcError> {
        self.document.get_or_try_init(|| self.load()).await
    }

    /// What the provider's userinfo endpoint says about the bearer of `access_token`.
    ///
    /// # Errors
    ///
    /// [`OidcError::NoUserinfo`] when the provider has no such endpoint, and the errors of
    /// [`OidcDiscovery::document`].
    #[instrument(skip_all)]
    pub async fn userinfo(
        &self,
        access_token: &SecretString,
    ) -> Result<Map<String, Value>, OidcError> {
        let endpoint = self
            .document()
            .await?
            .userinfo_endpoint
            .clone()
            .ok_or(OidcError::NoUserinfo)?;
        let request = self.get(endpoint).bearer_auth(access_token.expose_secret());
        self.read(request).await
    }

    async fn load(&self) -> Result<DiscoveryDocument, OidcError> {
        let url = format!("{}/.well-known/openid-configuration", self.issuer);
        let url = Url::parse(&url).map_err(|_| OidcError::Document)?;
        let document: DiscoveryDocument = self.read(self.get(url)).await?;
        if normalize_issuer(&document.issuer) != self.issuer {
            return Err(OidcError::IssuerMismatch);
        }
        Ok(document)
    }

    fn get(&self, url: Url) -> RequestBuilder {
        self.http.request(Method::GET, url)
    }

    async fn read<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T, OidcError> {
        let response = error_for_status(self.http.send(request).await?)?;
        Ok(read_json(response).await?)
    }
}

impl JwksSource for OidcDiscovery {
    fn fetch(&self) -> BoxFuture<'_, Result<JwkSet, OidcError>> {
        Box::pin(async move {
            let url = self.document().await?.jwks_uri.clone();
            self.read(self.get(url)).await
        })
    }
}
