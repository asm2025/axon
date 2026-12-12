//! Configuration: environments, layering, secrets file and the redacted dump.

mod environment;
mod error;

pub use environment::{BuildProfile, Environment, env_from_os, process_env};
pub use error::ConfigError;
