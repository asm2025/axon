//! The injectable environment of every CLI command.

use std::io::{self, BufRead, IsTerminal as _, Read as _, Write as _};
use std::sync::Arc;

use axon_client::{HttpOptions, RootSource, Url};
use axon_core::{Clock, SystemClock};
use secrecy::SecretString;

use crate::config::{CliConfig, CliPaths};
use crate::error::CliError;
use crate::output::{ColorLevel, Palette, resolve_color};
use crate::store::CliStore;
use crate::store::keyring::{OsKeyringBackend, SecretBackend};

/// Reads the hidden API-key prompt; called on a blocking thread.
pub type PromptSecret = Arc<dyn Fn(&str) -> Result<SecretString, CliError> + Send + Sync>;

/// Opens a URL in the system browser; called on a blocking thread.
pub type OpenBrowser = Arc<dyn Fn(&Url) -> Result<(), String> + Send + Sync>;

/// Everything a command reads from and writes to: streams, TTY flags, environment variables,
/// paths, the HTTP client options, the clock, the prompt and browser hooks, and the keyring.
#[expect(
    clippy::struct_excessive_bools,
    reason = "the environment carries the TTY flags of all three streams and the ANSI support flag"
)]
pub struct CliEnv {
    /// Standard output.
    pub stdout: Box<dyn io::Write + Send>,
    /// Standard error.
    pub stderr: Box<dyn io::Write + Send>,
    /// Standard input, read at most once.
    pub stdin: Option<Box<dyn BufRead + Send>>,
    /// Whether standard input is a terminal.
    pub stdin_is_tty: bool,
    /// Whether standard output is a terminal.
    pub stdout_is_tty: bool,
    /// Whether standard error is a terminal.
    pub stderr_is_tty: bool,
    /// `AXON_SERVER`, when set.
    pub axon_server: Option<String>,
    /// `NO_COLOR`, when set.
    pub no_color: Option<String>,
    /// `COLORTERM`, when set.
    pub colorterm: Option<String>,
    /// The CLI's config, lock and session paths.
    pub paths: CliPaths,
    /// The options for the HTTP client.
    pub http_options: HttpOptions,
    /// The clock.
    pub clock: Arc<dyn Clock>,
    /// Reads a secret from the terminal.
    pub prompt_secret: PromptSecret,
    /// Opens a URL in the browser.
    pub open_browser: OpenBrowser,
    /// The OS keyring backend.
    pub keyring: Arc<dyn SecretBackend>,
    /// A store injected by tests, overriding the keyring and file stores.
    pub store_override: Option<CliStore>,
    /// Whether the console accepts ANSI colors.
    pub ansi_supported: bool,
}

impl CliEnv {
    /// The production environment: standard streams, platform paths, the system clock, the OS
    /// keyring, an interactive secret prompt and the system browser.
    ///
    /// # Errors
    ///
    /// Returns [`CliError::Other`] when the platform config directory cannot be located.
    pub fn real() -> Result<Self, CliError> {
        let ansi_supported = anstyle_query::windows::enable_ansi_colors() != Some(false);
        let prompt_secret: PromptSecret = Arc::new(|prompt: &str| {
            let mut error = io::stderr().lock();
            error.write_all(prompt.as_bytes()).map_err(CliError::Io)?;
            error.flush().map_err(CliError::Io)?;
            drop(error);
            rpassword::read_password()
                .map(SecretString::from)
                .map_err(CliError::Io)
        });
        let open_browser: OpenBrowser = Arc::new(|url: &Url| {
            open::that_detached(url.as_str()).map_err(|error| error.to_string())
        });
        Ok(Self {
            stdout: Box::new(io::stdout()),
            stderr: Box::new(io::stderr()),
            stdin: Some(Box::new(io::BufReader::new(io::stdin()))),
            stdin_is_tty: io::stdin().is_terminal(),
            stdout_is_tty: io::stdout().is_terminal(),
            stderr_is_tty: io::stderr().is_terminal(),
            axon_server: std::env::var("AXON_SERVER").ok(),
            no_color: std::env::var("NO_COLOR").ok(),
            colorterm: std::env::var("COLORTERM").ok(),
            paths: CliPaths::from_env()?,
            http_options: HttpOptions::new(
                RootSource::Platform,
                format!("axon-cli/{}", env!("CARGO_PKG_VERSION")),
            ),
            clock: Arc::new(SystemClock),
            prompt_secret,
            open_browser,
            keyring: Arc::new(OsKeyringBackend),
            store_override: None,
            ansi_supported,
        })
    }

    /// Writes `text` to standard output.
    ///
    /// # Errors
    ///
    /// Returns [`CliError::Io`] when the write fails.
    pub fn write_stdout(&mut self, text: &str) -> Result<(), CliError> {
        self.stdout.write_all(text.as_bytes()).map_err(CliError::Io)
    }

    /// Writes `text` to standard error.
    ///
    /// # Errors
    ///
    /// Returns [`CliError::Io`] when the write fails.
    pub fn write_stderr(&mut self, text: &str) -> Result<(), CliError> {
        self.stderr.write_all(text.as_bytes()).map_err(CliError::Io)
    }

    /// Flushes both output streams.
    ///
    /// # Errors
    ///
    /// Returns [`CliError::Io`] when a flush fails.
    pub fn flush(&mut self) -> Result<(), CliError> {
        self.stdout.flush().map_err(CliError::Io)?;
        self.stderr.flush().map_err(CliError::Io)
    }

    fn color_level(&self, config: &CliConfig, is_tty: bool) -> ColorLevel {
        resolve_color(
            config.color,
            self.no_color.as_deref(),
            self.colorterm.as_deref(),
            is_tty,
            self.ansi_supported,
        )
    }

    /// The palette for standard output under `config`.
    #[must_use]
    pub fn palette_for_stdout(&self, config: &CliConfig) -> Palette {
        Palette::new(self.color_level(config, self.stdout_is_tty))
    }

    /// The palette for standard error under `config`.
    #[must_use]
    pub fn palette_for_stderr(&self, config: &CliConfig) -> Palette {
        Palette::new(self.color_level(config, self.stderr_is_tty))
    }

    /// Runs the secret prompt on a blocking thread.
    ///
    /// # Errors
    ///
    /// Returns the error of the prompt closure, or [`CliError::Other`] when the blocking task
    /// fails.
    pub async fn prompt_secret(&self, prompt: &str) -> Result<SecretString, CliError> {
        let prompt = prompt.to_owned();
        let secret = Arc::clone(&self.prompt_secret);
        tokio::task::spawn_blocking(move || secret(&prompt))
            .await
            .map_err(|_| CliError::Other(anyhow::anyhow!("the secret prompt task failed")))?
    }

    /// Reads a secret from standard input, to its end, on a blocking thread. Input can be read only
    /// once.
    ///
    /// # Errors
    ///
    /// Returns [`CliError::Io`] when reading fails, and [`CliError::Other`] when input was
    /// already read or the blocking task fails.
    pub async fn read_stdin(&mut self) -> Result<SecretString, CliError> {
        let mut stdin = self
            .stdin
            .take()
            .ok_or_else(|| CliError::Other(anyhow::anyhow!("standard input was already read")))?;
        tokio::task::spawn_blocking(move || {
            let mut text = String::new();
            stdin.read_to_string(&mut text).map_err(CliError::Io)?;
            Ok(SecretString::from(text))
        })
        .await
        .map_err(|_| CliError::Other(anyhow::anyhow!("the standard input task failed")))?
    }
}
