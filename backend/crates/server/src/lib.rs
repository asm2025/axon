//! Server: the composition root that builds the services and runs the API and worker roles
//! (contract 02, sections "Process roles", "Worker" and `axon-server`).
//!
//! The `axon` binary stays free of `tokio`: [`serve_main`] and [`healthcheck_main`] build their own
//! runtime, and end it with a one-second `shutdown_timeout` rather than by dropping it, which waits
//! for every task and could hold the process past `server.shutdown_timeout` after
//! [`Running::shutdown`] gave up on one.
//!
//! # Roles
//!
//! `AXON_ROLE` selects what a process runs ([`Role`]): `api` (the API listener), `worker` (the
//! periodic tasks and their health listener) or `all`, the default when it is unset or empty. Any
//! other value fails the start.
//!
//! # What [`start`] wires
//!
//! `crypto.keys` is parsed and the bootstrap check (`startup_admin_check`) runs first, for every
//! role; a malformed master key fails the boot for all of them. The registered providers are then
//! synced into the `providers` table. Then:
//!
//! - `api`: the principal cache, in `oidc` mode the verifier and discovery (the identity provider
//!   is not waited for: a background task loads its keys, and until it has, access tokens answer
//!   503 and `/ready` is not ready), the authenticator, the user-change listener, the router of
//!   `axon-api`, the once-a-minute pruning of its rate limiters, and the listener on
//!   `server.api_bind`.
//! - `worker`: the `audit_retention` and `secrets_rewrap` tasks and any `extra_tasks`, the
//!   `/health` and `/ready` listener on `server.worker_bind` (database ping only), and one
//!   polling loop per task. The schedule is the `worker_tasks` table, so each interval runs once
//!   however many workers run.
//!
//! Both listeners are bound before `start` returns, so a port in use fails the boot. With
//! `server.tls.enabled` they serve TLS 1.2 and 1.3 (ALPN `h2`, `http/1.1`) from the configured
//! certificate and key; otherwise plain HTTP. Every connection carries its peer address for the
//! client IP and the rate limits.
//!
//! # Running and stopping
//!
//! [`serve`] loads the configuration, starts logging (with the `log` crate's records, and a panic
//! hook that logs where a panic happened and never what it said), connects, migrates, starts the role and
//! waits for SIGINT or SIGTERM (Ctrl-C on Windows). A signal while it starts ends it with exit
//! code 0. If an HTTP listener ends before a shutdown was asked for, whether on an error, a panic of
//! its task or with no reason, [`Running::failure`] returns why: the listener is gone for good, so
//! the server shuts down in the same way and exits 1 with that error.
//!
//! [`Running::shutdown`] works inside one deadline, `server.shutdown_timeout`, for all of it,
//! keeping `min(2 s, timeout / 4)` at the end for what follows the connections. In this order: the
//! listeners stop accepting and the worker loops stop claiming; requests in flight and running
//! ticks finish (the listeners get the rest of the timeout minus that reserve as their grace
//! period); the JWKS refresh and the limiter pruning are aborted; the queued usage events are
//! drained, so a stream that a cut connection canceled still records its row; the user-change
//! listener stops; the pool closes (it waits for every connection to come back, so the listener
//! goes first). A step that passes the deadline is abandoned with a warning and what it left
//! running is aborted. A second signal during the shutdown stops waiting and exits 1.
//!
//! # `healthcheck`
//!
//! [`healthcheck`] is the probe of the Docker `HEALTHCHECK`: it loads the configuration like
//! `serve`, then calls `GET /health` over plain HTTP, directly (no system proxy), on
//! `server.api_bind` (`api` and `all`) or `server.worker_bind` (`worker`), on loopback when the
//! address is unspecified, with a five-second limit. It refuses to run when `server.tls.enabled`
//! is on. Exit code 0 when the server answers 2xx, 1 otherwise.

pub mod audit_retention;
mod boot;
mod healthcheck;
mod listen;
mod logging;
mod role;
pub mod secrets_rewrap;
mod task;
pub mod worker;

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::time::Duration;

pub use boot::{Running, ServerConfig, serve, start, start_with_registry};
pub use healthcheck::{check_health, healthcheck};
pub use logging::{init_tracing, install_panic_hook};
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
