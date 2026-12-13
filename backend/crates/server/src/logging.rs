//! Tracing: `tracing-subscriber`'s `fmt`, filtered and formatted as `log` says.

use std::io::IsTerminal as _;

use anyhow::Context as _;
use axon_config::{LogFormat, LogSettings};
use tracing_subscriber::EnvFilter;

/// The filter that `log.level` names: a level (`info`) or directives (`info,axon_api=debug`).
fn filter(level: &str) -> anyhow::Result<EnvFilter> {
    EnvFilter::try_new(level).with_context(|| format!("log.level {level:?} is not a valid filter"))
}

/// Installs the global subscriber: events at the level of `log.level`, as JSON or pretty text per
/// `log.format`, on standard output.
///
/// # Errors
///
/// When `log.level` is not a valid filter, or a subscriber is already installed.
pub fn init_tracing(log: &LogSettings) -> anyhow::Result<()> {
    let filter = filter(&log.level)?;
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    let installed = match log.format {
        LogFormat::Json => builder.json().with_ansi(false).try_init(),
        LogFormat::Pretty => builder
            .pretty()
            .with_ansi(std::io::stdout().is_terminal())
            .try_init(),
    };
    installed.map_err(|error| anyhow::anyhow!("cannot install the log subscriber: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_and_directives_parse() {
        for level in ["debug", "info", "warn,axon_api=debug"] {
            assert!(filter(level).is_ok(), "{level}");
        }
    }

    #[test]
    fn a_bad_filter_names_the_setting() {
        let error = filter("axon_api=loud").unwrap_err();
        assert!(error.to_string().contains("log.level"), "{error:#}");
    }
}
