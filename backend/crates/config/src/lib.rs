//! Configuration: environments, layering, secrets file and the redacted dump.

mod duration;
mod environment;
mod error;
mod load;
mod redact;
mod settings;
mod sources;
mod validate;

pub use axon_http::{AddressPolicy, AddressRefusal, AllowedHost};
pub use environment::{BuildProfile, Environment, env_from_os, process_env};
pub use error::{ConfigError, ConfigIssue};
pub use load::{LoadedConfig, load};
pub use settings::{
    AuditSettings, AuthMode, AuthSettings, BootstrapSettings, ClaimNames, ConfigPath, CorsSettings,
    CryptoSettings, DatabaseSettings, GatewaySettings, HttpSettings, JwtAlgorithm, LogFormat,
    LogSettings, OidcSettings, ProviderSettings, RateLimit, RateLimitSettings, ServerSettings,
    Settings, TlsSettings, UserinfoMode, WorkerSettings,
};
