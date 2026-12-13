//! Server: the composition root that builds the services and runs the API and worker roles.
//!
//! The `axon` binary stays free of `tokio`: [`serve_main`] and [`healthcheck_main`] build their own
//! runtime, and end it with a one-second `shutdown_timeout` rather than by dropping it, which waits
//! for every task and could hold the process past `server.shutdown_timeout` after
//! [`Running::shutdown`] gave up on one.

pub mod audit_retention;
mod boot;
mod healthcheck;
mod listen;
mod logging;
mod role;
pub mod worker;

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::time::Duration;

pub use boot::{Running, ServerConfig, serve, start};
pub use healthcheck::{check_health, healthcheck};
pub use logging::init_tracing;
pub use role::{Role, RoleError};

/// How long the runtime waits for its tasks once the command is done.
const RUNTIME_GRACE: Duration = Duration::from_secs(1);

/// `axon serve`, with the process environment and its own runtime. An error prints as
/// `error: …` on standard error and is exit code 1.
pub fn serve_main() -> ExitCode {
    run(serve)
}

/// `axon healthcheck`, with the process environment and its own runtime: exit code 0 when the
/// server answers, 1 otherwise, with the reason on standard error.
pub fn healthcheck_main() -> ExitCode {
    run(healthcheck)
}

fn run<F>(command: impl FnOnce(BTreeMap<String, String>) -> F) -> ExitCode
where
    F: Future<Output = anyhow::Result<()>>,
{
    let outcome = axon_config::process_env()
        .map_err(anyhow::Error::from)
        .and_then(|vars| {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|error| anyhow::Error::from(error).context("cannot start the runtime"))?;
            let outcome = runtime.block_on(command(vars));
            // Dropping the runtime would wait for every task, however long it runs.
            runtime.shutdown_timeout(RUNTIME_GRACE);
            outcome
        });
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
