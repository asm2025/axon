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
    /// [`OidcError::Http`] or [`OidcError::Document`] when it cannot be fetched or read,
    /// [`OidcError::IssuerMismatch`] when it names another issuer, and [`OidcError::Document`]
    /// when the issuer is `https` and the keys or userinfo are not.
    pub async fn document(&self) -> Result<&DiscoveryDocument, OidcError> {
        self.document.get_or_try_init(|| self.load()).await
    }

    /// The discovery document if it has been fetched, and `None` before. It never fetches.
    #[must_use]
    pub fn loaded(&self) -> Option<&DiscoveryDocument> {
        self.document.get()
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
        let document = self.read(self.get(url)).await?;
        check_document(&self.issuer, &document)?;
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

/// Whether `document` may be used for the provider at `issuer`: it names that issuer, and one
/// reached over `https` names no endpoint, of those the process or the clients it serves call, that
/// is not `https` too.
fn check_document(issuer: &str, document: &DiscoveryDocument) -> Result<(), OidcError> {
    if normalize_issuer(&document.issuer) != issuer {
        return Err(OidcError::IssuerMismatch);
    }
    let secure = Url::parse(issuer).is_ok_and(|url| url.scheme() == "https");
    let called = [
        Some(&document.jwks_uri),
        document.userinfo_endpoint.as_ref(),
        document.authorization_endpoint.as_ref(),
        document.token_endpoint.as_ref(),
        document.device_authorization_endpoint.as_ref(),
    ];
    if secure
        && called
            .into_iter()
            .flatten()
            .any(|url| url.scheme() != "https")
    {
        return Err(OidcError::Document);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn document(issuer: &str, jwks_uri: &str, userinfo: Option<&str>) -> DiscoveryDocument {
        serde_json::from_value(json!({
            "issuer": issuer,
            "jwks_uri": jwks_uri,
            "userinfo_endpoint": userinfo,
        }))
        .unwrap()
    }

    #[test]
    fn an_https_issuer_names_only_https_endpoints() {
        let issuer = "https://idp.test";
        let keys = "https://idp.test/jwks";
        let userinfo = "https://api.idp.test/userinfo";

        for good in [Some(userinfo), None] {
            check_document(issuer, &document(issuer, keys, good)).unwrap();
        }
        for (jwks_uri, userinfo) in [
            ("http://idp.test/jwks", Some(userinfo)),
            ("http://idp.test/jwks", None),
            (keys, Some("http://idp.test/userinfo")),
            ("ftp://idp.test/jwks", None),
        ] {
            let refused = check_document(issuer, &document(issuer, jwks_uri, userinfo));
            assert!(
                matches!(refused, Err(OidcError::Document)),
                "{jwks_uri} {userinfo:?}: {refused:?}"
            );
        }
    }

    #[test]
    fn an_https_issuer_names_only_https_oauth_endpoints() {
        let issuer = "https://idp.test";
        let base = json!({
            "issuer": issuer,
            "jwks_uri": "https://idp.test/jwks",
            "authorization_endpoint": "https://idp.test/authorize",
            "token_endpoint": "https://idp.test/token",
            "device_authorization_endpoint": "https://idp.test/device",
        });
        let parse = |value: serde_json::Value| -> DiscoveryDocument {
            serde_json::from_value(value).unwrap()
        };
        check_document(issuer, &parse(base.clone())).unwrap();

        for field in [
            "authorization_endpoint",
            "token_endpoint",
            "device_authorization_endpoint",
        ] {
            let mut value = base.clone();
            value[field] = json!("http://idp.test/plain");
            let refused = check_document(issuer, &parse(value));
            assert!(matches!(refused, Err(OidcError::Document)), "{field}");
        }
        // An endpoint that is absent is no reason to refuse.
        let mut value = base;
        value["device_authorization_endpoint"] = serde_json::Value::Null;
        check_document(issuer, &parse(value)).unwrap();
    }

    #[test]
    fn an_http_issuer_may_name_http_endpoints() {
        let issuer = "http://localhost:8080";
        let document = document(
            issuer,
            "http://localhost:8080/jwks",
            Some("http://localhost:8080/userinfo"),
        );

        check_document(issuer, &document).unwrap();
    }
}
