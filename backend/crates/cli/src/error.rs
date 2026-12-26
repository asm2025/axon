//! The errors of the CLI and the exit status each one maps to.

use std::io;

use axon_client::ClientError;

/// The process exit status of a finished command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitStatus {
    /// Success.
    Ok = 0,
    /// A runtime, API, authentication or store failure.
    Failure = 1,
    /// A usage error or a missing cargo feature.
    Usage = 2,
}

/// Why a CLI command failed.
#[derive(Debug, thiserror::Error)]
pub enum CliError {
    /// The command line, configuration or environment is invalid.
    #[error("{0}")]
    Usage(String),
    /// The client failed.
    #[error(transparent)]
    Client(#[from] ClientError),
    /// The command needs a signed-in session.
    #[error("not signed in")]
    NotSignedIn,
    /// The operating system has no keyring service.
    #[error(
        "no OS keyring service is available; use `axon login --insecure-file-store` to store the session in an owner-only file"
    )]
    NoKeyring,
    /// The operating system's keyring is locked or has no default keyring.
    #[error("the OS keyring is locked; unlock it or create a default keyring")]
    KeyringLocked,
    /// The server rejected the local API key.
    #[error("the server rejected the API key")]
    ApiKeyRejected,
    /// A local file operation failed.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// Any other failure.
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl CliError {
    /// The exit status the command reports.
    #[must_use]
    pub fn exit_status(&self) -> ExitStatus {
        match self {
            Self::Usage(_) => ExitStatus::Usage,
            Self::Client(_)
            | Self::NotSignedIn
            | Self::NoKeyring
            | Self::KeyringLocked
            | Self::ApiKeyRejected
            | Self::Io(_)
            | Self::Other(_) => ExitStatus::Failure,
        }
    }
}
