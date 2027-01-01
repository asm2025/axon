//! The settings tree. Its defaults live in `backend/config/default.toml`, so no field has one in
//! code beyond an absent list being empty and an absent optional URL being `None`.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::time::Duration;

use axon_http::{AddressPolicy, AllowedHost, HttpOptions, RootSource};
use figment::value::magic::RelativePathBuf;
use ipnet::IpNet;
use secrecy::SecretString;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use url::Url;

use crate::redact;

/// What is said about a text that does not parse as a URL. It never repeats the text.
pub(crate) const INVALID_URL: &str = "is not a valid URL";

/// Every setting of the server.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub server: ServerSettings,
    pub database: DatabaseSettings,
    pub auth: AuthSettings,
    pub crypto: CryptoSettings,
    pub audit: AuditSettings,
    pub rate_limit: RateLimitSettings,
    pub http: HttpSettings,
    pub gateway: GatewaySettings,
    /// Per-provider overrides, keyed by provider id.
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderSettings>,
    pub worker: WorkerSettings,
    pub log: LogSettings,
}

impl Settings {
    /// The origins that may call the API from a browser: `server.cors.allowed_origins`, or the
    /// origin of `server.web_url` when the list is empty.
    #[must_use]
    pub fn cors_origins(&self) -> Vec<String> {
        let allowed = &self.server.cors.allowed_origins;
        if !allowed.is_empty() {
            return allowed.clone();
        }
        self.server
            .web_url
            .iter()
            .map(Url::origin)
            // An opaque origin serializes as `null`, which sandboxed pages send.
            .filter(url::Origin::is_tuple)
            .map(|origin| origin.ascii_serialization())
            .collect()
    }

    /// The effective settings, with `"[REDACTED]"` in place of every secret, for the startup log.
    #[must_use]
    pub fn redacted(&self) -> serde_json::Value {
        // No field can fail to serialize: a path that is not Unicode is written lossily.
        serde_json::to_value(self).unwrap_or_default()
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ServerSettings {
    pub api_bind: SocketAddr,
    pub worker_bind: SocketAddr,
    pub tls: TlsSettings,
    /// Each entry is a CIDR or a bare address, taken as a network of one host.
    #[serde(default, deserialize_with = "networks")]
    pub trusted_proxies: Vec<IpNet>,
    /// The API's public URL.
    #[serde(default, deserialize_with = "optional_url")]
    pub public_url: Option<Url>,
    /// The web app's public URL.
    #[serde(default, deserialize_with = "optional_url")]
    pub web_url: Option<Url>,
    #[serde(with = "crate::duration")]
    pub shutdown_timeout: Duration,
    pub cors: CorsSettings,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TlsSettings {
    pub enabled: bool,
    pub cert_path: Option<ConfigPath>,
    pub key_path: Option<ConfigPath>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CorsSettings {
    #[serde(default)]
    pub allowed_origins: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DatabaseSettings {
    #[serde(deserialize_with = "url")]
    pub url: Url,
    #[serde(serialize_with = "redact::secret")]
    pub username: SecretString,
    #[serde(serialize_with = "redact::secret")]
    pub password: SecretString,
    pub max_connections: NonZeroU32,
    #[serde(with = "crate::duration")]
    pub acquire_timeout: Duration,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AuthSettings {
    pub mode: AuthMode,
    /// The local key of `api_key` mode.
    #[serde(serialize_with = "redact::optional_secret")]
    pub api_key: Option<SecretString>,
    #[serde(with = "crate::duration")]
    pub principal_cache_ttl: Duration,
    pub oidc: OidcSettings,
    pub bootstrap: BootstrapSettings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    Oidc,
    ApiKey,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OidcSettings {
    #[serde(default, deserialize_with = "optional_url")]
    pub issuer: Option<Url>,
    #[serde(default)]
    pub audiences: Vec<String>,
    pub web_client_id: Option<String>,
    pub app_client_id: Option<String>,
    pub cli_client_id: Option<String>,
    #[serde(default)]
    pub scopes: Vec<String>,
    /// The signature algorithms a token may use.
    #[serde(default)]
    pub algorithms: Vec<JwtAlgorithm>,
    #[serde(with = "crate::duration")]
    pub leeway: Duration,
    #[serde(with = "crate::duration")]
    pub jwks_refresh_interval: Duration,
    pub claims: ClaimNames,
    pub userinfo: UserinfoMode,
    #[serde(default, deserialize_with = "optional_url")]
    pub account_url: Option<Url>,
}

/// An asymmetric JWS algorithm, spelled as JOSE names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum JwtAlgorithm {
    #[serde(rename = "RS256")]
    Rs256,
    #[serde(rename = "RS384")]
    Rs384,
    #[serde(rename = "RS512")]
    Rs512,
    #[serde(rename = "PS256")]
    Ps256,
    #[serde(rename = "PS384")]
    Ps384,
    #[serde(rename = "PS512")]
    Ps512,
    #[serde(rename = "ES256")]
    Es256,
    #[serde(rename = "ES384")]
    Es384,
    #[serde(rename = "EdDSA")]
    EdDsa,
}

/// The names of the claims the profile fields are read from.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ClaimNames {
    pub email: String,
    pub email_verified: String,
    pub name: String,
    pub preferred_username: String,
}

/// When the userinfo endpoint is asked for profile claims.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UserinfoMode {
    Fallback,
    Always,
    Never,
}

/// Who becomes the first admin.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BootstrapSettings {
    pub admin_email: Option<String>,
    pub admin_subject: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CryptoSettings {
    /// The versioned envelope master keys.
    #[serde(default, serialize_with = "redact::secrets")]
    pub keys: Vec<SecretString>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AuditSettings {
    #[serde(with = "crate::duration")]
    pub retention: Duration,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RateLimitSettings {
    /// Per IP address, for every request.
    pub ip: RateLimit,
    /// Per IP address, for requests that provision a user.
    pub provisioning: RateLimit,
    /// Per user, for authenticated requests.
    pub user: RateLimit,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RateLimit {
    pub per_minute: NonZeroU32,
    pub burst: NonZeroU32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HttpSettings {
    #[serde(with = "crate::duration")]
    pub connect_timeout: Duration,
    #[serde(with = "crate::duration")]
    pub request_timeout: Duration,
    pub user_agent: Option<String>,
    #[serde(default)]
    pub extra_ca_files: Vec<ConfigPath>,
}

impl HttpSettings {
    /// The options of the server's outbound HTTP clients: the platform's certificate store plus
    /// `extra_ca_files`, and `axon/<version>` as the user agent unless one is set.
    #[must_use]
    pub fn to_options(&self) -> HttpOptions {
        let user_agent = self
            .user_agent
            .clone()
            .unwrap_or_else(|| concat!("axon/", env!("CARGO_PKG_VERSION")).to_owned());
        HttpOptions {
            roots: RootSource::Native,
            extra_ca_files: self
                .extra_ca_files
                .iter()
                .map(ConfigPath::resolved)
                .collect(),
            connect_timeout: self.connect_timeout,
            request_timeout: self.request_timeout,
            user_agent,
            system_proxy: true,
            host_rate_limit: None,
            address_policy: None,
        }
    }

    /// The options of the provider HTTP clients: the platform's certificate store plus
    /// `extra_ca_files`, the address rule of `gateway.allowed_private_hosts`, and the system
    /// proxy as `gateway.use_system_proxy` says.
    #[must_use]
    pub fn to_provider_options(&self, gateway: &GatewaySettings) -> HttpOptions {
        let mut options = self.to_options();
        options.address_policy = Some(AddressPolicy::new(gateway.allowed_private_hosts.clone()));
        options.system_proxy = gateway.use_system_proxy;
        options
    }
}

/// The settings of the gateway and its outbound provider calls.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GatewaySettings {
    /// Hosts an operator permits anyway, for a model server on the same network.
    #[serde(
        default,
        deserialize_with = "allowed_hosts",
        serialize_with = "serialize_allowed_hosts"
    )]
    pub allowed_private_hosts: Vec<AllowedHost>,
    /// Whether provider clients use the system proxy.
    #[serde(default)]
    pub use_system_proxy: bool,
    /// How long a step may wait for its first content.
    #[serde(with = "crate::duration")]
    pub first_byte_timeout: Duration,
    /// How long a call may take to get an answer from a step.
    #[serde(with = "crate::duration")]
    pub first_answer_timeout: Duration,
    /// The longest wait for the provider's next event after the first content.
    #[serde(with = "crate::duration")]
    pub idle_timeout: Duration,
    /// How long a whole call may run.
    #[serde(with = "crate::duration")]
    pub total_timeout: Duration,
    /// The largest request body the gateway accepts, in bytes.
    pub max_body_bytes: usize,
    /// The most concurrent gateway calls one user may hold.
    pub max_concurrent_calls: NonZeroU32,
}

/// The settings of one provider.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderSettings {
    /// How long a step of this provider may wait for its first content.
    #[serde(default, with = "crate::duration::option")]
    pub first_byte_timeout: Option<Duration>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkerSettings {
    /// The interval of the `audit_retention` task.
    #[serde(with = "crate::duration")]
    pub audit_retention: Duration,
    /// The interval of the `secrets_rewrap` task.
    #[serde(with = "crate::duration")]
    pub secrets_rewrap: Duration,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LogSettings {
    pub format: LogFormat,
    pub level: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LogFormat {
    Pretty,
    Json,
}

/// A path from the configuration. One that a TOML file sets resolves against that file's directory.
#[derive(Clone, Debug, Deserialize)]
#[serde(transparent)]
pub struct ConfigPath(RelativePathBuf);

impl ConfigPath {
    /// The path to open: as written, or joined to the directory of the file that sets it.
    #[must_use]
    pub fn resolved(&self) -> PathBuf {
        self.0.relative()
    }

    /// Whether a file set this path, and not a variable or the secrets file.
    #[must_use]
    pub fn from_file(&self) -> bool {
        self.0.metadata_path().is_some()
    }
}

impl Serialize for ConfigPath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.resolved().to_string_lossy())
    }
}

/// `Url`'s own `Deserialize` repeats the whole text in its error, credentials included.
fn parse_url<E: de::Error>(text: &str) -> Result<Url, E> {
    Url::parse(text).map_err(|_| E::custom(INVALID_URL))
}

fn url<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Url, D::Error> {
    parse_url(&String::deserialize(deserializer)?)
}

fn optional_url<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Url>, D::Error> {
    Option::<String>::deserialize(deserializer)?
        .map(|text| parse_url(&text))
        .transpose()
}

/// An entry of `trusted_proxies`.
struct Network(IpNet);

impl<'de> Deserialize<'de> for Network {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse::<IpNet>()
            .or_else(|_| text.parse::<IpAddr>().map(IpNet::from))
            .map(Self)
            .map_err(|_| de::Error::custom("is not a CIDR or an IP address"))
    }
}

fn networks<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<IpNet>, D::Error> {
    let entries = Vec::<Network>::deserialize(deserializer)?;
    Ok(entries
        .into_iter()
        .map(|Network(network)| network)
        .collect())
}

fn allowed_hosts<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<AllowedHost>, D::Error> {
    Vec::<String>::deserialize(deserializer)?
        .into_iter()
        .map(|entry| entry.parse::<AllowedHost>().map_err(de::Error::custom))
        .collect()
}

fn serialize_allowed_hosts<S: Serializer>(
    hosts: &[AllowedHost],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    hosts
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .serialize(serializer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::tests::non_unicode;

    /// The dump is one serialization of all the settings, so no path may fail it.
    #[test]
    fn a_path_that_is_not_unicode_serializes() {
        let path = ConfigPath(RelativePathBuf::from(non_unicode()));
        assert_eq!(serde_json::to_value(path).unwrap(), "\u{fffd}");
    }
}
