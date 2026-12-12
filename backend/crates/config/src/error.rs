//! Why the configuration cannot be loaded.

/// Why the configuration cannot be loaded.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("AXON_ENV must be development, qa or production, not {value:?}")]
    InvalidEnvironment { value: String },
    #[error("AXON_ENV is required in a release build: development, qa or production")]
    EnvironmentRequired,
    #[error("environment variable {variable} is not valid Unicode")]
    NonUnicode { variable: String },
}
