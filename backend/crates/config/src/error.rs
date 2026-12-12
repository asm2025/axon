//! Why the configuration cannot be loaded.

use std::fmt;
use std::io;
use std::path::PathBuf;

/// Why the configuration cannot be loaded.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("AXON_ENV must be development, qa or production, not {value:?}")]
    InvalidEnvironment { value: String },
    #[error("AXON_ENV is required in a release build: development, qa or production")]
    EnvironmentRequired,
    #[error("environment variable {variable} is not valid Unicode")]
    NonUnicode { variable: String },
    #[error("configuration file {}: {reason}", path.display())]
    ConfigFile { path: PathBuf, reason: String },
    #[error(
        "AXON_SECRETS_FILE names {}, which does not exist; run `vault unpack` to extract the vault",
        path.display()
    )]
    SecretsFileMissing { path: PathBuf },
    #[error("secrets file {}: {reason}", path.display())]
    SecretsFile { path: PathBuf, reason: String },
    /// The text of the line is never kept: it may be a secret.
    #[error("secrets file {}: line {line} is not a KEY=value line", path.display())]
    SecretsFileSyntax { path: PathBuf, line: usize },
    #[error("{variable} names {}, which cannot be read", path.display())]
    ValueFile {
        variable: String,
        path: PathBuf,
        source: io::Error,
    },
    #[error("invalid configuration:{}", issue_lines(.0))]
    Invalid(Vec<ConfigIssue>),
}

/// One wrong setting: the key, the layer that set it and what is wrong with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigIssue {
    pub key: String,
    pub layer: String,
    pub message: String,
}

impl fmt::Display for ConfigIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            key,
            layer,
            message,
        } = self;
        write!(f, "{key}: {message} (from {layer})")
    }
}

/// Each issue on its own line, indented.
fn issue_lines(issues: &[ConfigIssue]) -> String {
    issues.iter().fold(String::new(), |lines, issue| {
        lines + "\n  " + &issue.to_string()
    })
}
