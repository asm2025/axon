//! The `axon` binary: `server` and `cli` features choose which subcommands a build carries.
//!
//! The binary does not use `tokio`: `axon-server` builds its own runtime for each command.

use std::process::ExitCode;

// Each feature links its crate now, so a single-feature build carries exactly that crate; contract
// 04 calls into the client's.
#[cfg(feature = "cli")]
use axon_cli as _;
use clap::Parser;
#[cfg(feature = "server")]
use clap::Subcommand;

#[cfg(all(feature = "server", feature = "cli"))]
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (features: server, cli)");
#[cfg(all(feature = "server", not(feature = "cli")))]
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (features: server)");
#[cfg(all(feature = "cli", not(feature = "server")))]
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (features: cli)");
#[cfg(not(any(feature = "server", feature = "cli")))]
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (features: none)");

/// Command line of the `axon` binary. Contract 04 adds the client subcommands of `cli`.
#[derive(Parser, Debug)]
#[command(
    name = "axon",
    bin_name = "axon",
    version = VERSION,
    about = "Axon gateway server and command line client",
    arg_required_else_help = true
)]
struct Cli {
    #[cfg(feature = "server")]
    #[command(subcommand)]
    command: Command,
}

/// The subcommands of the `server` feature.
#[cfg(feature = "server")]
#[derive(Subcommand, Debug)]
enum Command {
    /// Run the API and the worker, as `AXON_ROLE` says, until SIGTERM or Ctrl-C
    Serve,
    /// Ask the local server for `/health`: exit 0 when it answers, 1 when it does not
    Healthcheck,
}

fn main() -> ExitCode {
    #[cfg(feature = "server")]
    {
        let Cli { command } = Cli::parse();
        match command {
            Command::Serve => axon_server::serve_main(),
            Command::Healthcheck => axon_server::healthcheck_main(),
        }
    }
    #[cfg(not(feature = "server"))]
    {
        let Cli {} = Cli::parse();
        ExitCode::SUCCESS
    }
}
