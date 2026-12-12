//! Configuration: environments, layering, secrets file and the redacted dump.

mod environment;
mod error;
mod load;
mod settings;
mod sources;

// Declared with the settings that map onto `HttpOptions`; the mapping comes with validation.
use axon_http as _;

pub use environment::{BuildProfile, Environment, env_from_os, process_env};
pub use error::{ConfigError, ConfigIssue};
pub use load::{LoadedConfig, load};
pub use settings::{
    AuditSettings, AuthMode, AuthSettings, BootstrapSettings, ClaimNames, ConfigPath, CorsSettings,
    CryptoSettings, DatabaseSettings, HttpSettings, JwtAlgorithm, LogFormat, LogSettings,
    OidcSettings, RateLimit, RateLimitSettings, ServerSettings, Settings, TlsSettings,
    UserinfoMode, WorkerSettings,
};
