//! Tracing: `tracing-subscriber`'s `fmt`, filtered and formatted as `log` says. The records of the
//! `log` crate (from `reqwest` and `rustls-platform-verifier`, among others) go through the same
//! subscriber: the `tracing-log` feature makes `try_init` install the bridge.

use std::io::IsTerminal as _;
use std::panic::{self, Location};

use anyhow::Context as _;
use axon_config::{LogFormat, LogSettings};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;

/// The filter that `log.level` names: a level (`info`) or directives (`info,axon_api=debug`).
fn filter(level: &str) -> anyhow::Result<EnvFilter> {
    EnvFilter::try_new(level).with_context(|| format!("log.level {level:?} is not a valid filter"))
}

/// Installs the global subscriber: events at the level of `log.level`, as JSON or pretty text per
/// `log.format`, on standard output. Records of the `log` crate are events of it too.
///
/// # Errors
///
/// When `log.level` is not a valid filter, or a subscriber is already installed.
pub fn init_tracing(log: &LogSettings) -> anyhow::Result<()> {
    install(log, std::io::stdout)
}

/// Replaces the panic hook with one that logs where the panic happened and nothing it said. Rust's
/// default hook prints the payload to standard error, and the payload may hold anything a handler
/// formatted (a request body, a credential); the line this one writes carries the file and line
/// only, as an `error` event of the subscriber [`init_tracing`] installed. Call it after that.
pub fn install_panic_hook() {
    panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        tracing::error!(
            location = %location_text(info.location()),
            thread = thread.name().unwrap_or("unnamed"),
            "a thread panicked; the payload is not logged"
        );
    }));
}

/// `file:line:column` of a panic, or `unknown` when the runtime does not say.
fn location_text(location: Option<&Location<'_>>) -> String {
    location.map_or_else(
        || "unknown".to_owned(),
        |location| {
            format!(
                "{}:{}:{}",
                location.file(),
                location.line(),
                location.column()
            )
        },
    )
}

/// [`init_tracing`] onto `writer`.
fn install<W>(log: &LogSettings, writer: W) -> anyhow::Result<()>
where
    W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
{
    let filter = filter(&log.level)?;
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer);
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

    /// The writer of the test below.
    #[derive(Clone, Default)]
    struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// The only test of this binary that installs a global subscriber, and the only one that may.
    #[test]
    fn records_of_the_log_crate_reach_the_subscriber() {
        let sink = Sink::default();
        let writer = sink.clone();
        let settings = LogSettings {
            level: "warn".to_owned(),
            format: LogFormat::Json,
        };
        install(&settings, move || writer.clone()).unwrap();

        tracing_log::log::warn!(target: "reqwest::connect", "a record of the log crate");
        tracing_log::log::debug!(target: "reqwest::connect", "below the level");
        tracing::warn!("an event of tracing");

        let text = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
        assert!(text.contains("a record of the log crate"), "{text}");
        assert!(text.contains("an event of tracing"), "{text}");
        assert!(!text.contains("below the level"), "{text}");
        // Installed twice, it says so instead of replacing the first.
        assert!(install(&settings, std::io::sink).is_err());
    }

    #[test]
    fn a_location_is_file_line_and_column() {
        let here = Location::caller();
        let text = location_text(Some(here));
        assert_eq!(
            text,
            format!("{}:{}:{}", here.file(), here.line(), here.column())
        );
        assert!(text.contains("logging.rs"), "{text}");
        assert_eq!(location_text(None), "unknown");
    }

    /// The hook is process-wide: it is installed for the length of this test only, and the one that
    /// was there is put back.
    #[test]
    fn the_hook_logs_the_location_and_never_the_payload() {
        let sink = Sink::default();
        let writer = sink.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);
        let previous = panic::take_hook();
        install_panic_hook();

        let caught = panic::catch_unwind(|| {
            std::panic::resume_unwind(Box::new("secret-panic-payload"));
        });
        let formatted = panic::catch_unwind(|| {
            let secret = "secret-formatted-payload";
            panic!("{secret}");
        });

        panic::set_hook(previous);
        assert!(caught.is_err() && formatted.is_err());
        let text = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
        assert!(text.contains("a thread panicked"), "{text}");
        assert!(text.contains("logging.rs:"), "{text}");
        assert!(!text.contains("secret-"), "{text}");
    }

    #[test]
    fn a_bad_filter_names_the_setting() {
        let error = filter("axon_api=loud").unwrap_err();
        assert!(error.to_string().contains("log.level"), "{error:#}");
    }
}
