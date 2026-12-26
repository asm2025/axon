//! The `axon` binary: `server` and `cli` features choose which subcommands a build carries.
//!
//! The binary does not use `tokio`: `axon-server` and `axon-cli` build their own runtimes for
//! their commands.

use std::process::ExitCode;

#[cfg(feature = "cli")]
use axon_cli::args::{LoginArgs, LogoutArgs, StatusArgs, TokensCommand, WhoamiArgs};
use clap::{Parser, Subcommand};

#[cfg(all(feature = "server", feature = "cli"))]
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (features: server, cli)");
#[cfg(all(feature = "server", not(feature = "cli")))]
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (features: server)");
#[cfg(all(feature = "cli", not(feature = "server")))]
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (features: cli)");
#[cfg(not(any(feature = "server", feature = "cli")))]
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (features: none)");

/// Command line of the `axon` binary: the server commands of `server`, the client commands of
/// `cli`, and hidden stubs that name a missing feature.
#[derive(Parser, Debug)]
#[command(
    name = "axon",
    bin_name = "axon",
    version = VERSION,
    about = "Axon gateway server and command line client",
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

/// The subcommands of the enabled features and the hidden stubs of the disabled ones.
#[derive(Subcommand, Debug)]
enum Command {
    /// Run the API and the worker, as `AXON_ROLE` says, until SIGTERM or Ctrl-C
    #[cfg(feature = "server")]
    Serve,
    /// Ask the local server for `/health`: exit 0 when it answers, 1 when it does not
    #[cfg(feature = "server")]
    Healthcheck,
    #[cfg(feature = "cli")]
    Login(LoginArgs),
    #[cfg(feature = "cli")]
    Logout(LogoutArgs),
    #[cfg(feature = "cli")]
    Whoami(WhoamiArgs),
    #[cfg(feature = "cli")]
    Status(StatusArgs),
    #[cfg(feature = "cli")]
    Tokens {
        #[command(subcommand)]
        command: TokensCommand,
    },
    #[cfg(not(feature = "server"))]
    #[command(hide = true, disable_help_flag = true)]
    Serve(StubArgs),
    #[cfg(not(feature = "server"))]
    #[command(hide = true, disable_help_flag = true)]
    Healthcheck(StubArgs),
    #[cfg(not(feature = "cli"))]
    #[command(hide = true, disable_help_flag = true)]
    Login(StubArgs),
    #[cfg(not(feature = "cli"))]
    #[command(hide = true, disable_help_flag = true)]
    Logout(StubArgs),
    #[cfg(not(feature = "cli"))]
    #[command(hide = true, disable_help_flag = true)]
    Whoami(StubArgs),
    #[cfg(not(feature = "cli"))]
    #[command(hide = true, disable_help_flag = true)]
    Status(StubArgs),
    #[cfg(not(feature = "cli"))]
    #[command(hide = true, disable_help_flag = true)]
    Tokens(StubArgs),
}

#[cfg(any(not(feature = "server"), not(feature = "cli")))]
#[derive(clap::Args, Debug)]
#[expect(
    dead_code,
    reason = "a missing-feature stub takes and ignores any arguments"
)]
struct StubArgs {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    args: Vec<String>,
}

#[cfg(any(not(feature = "server"), not(feature = "cli")))]
fn missing_feature(command: &str, feature: &str) -> ExitCode {
    eprintln!(
        "error: '{command}' requires the '{feature}' feature, which this build does not include"
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let Cli { command } = Cli::parse();
    match command {
        #[cfg(feature = "server")]
        Command::Serve => axon_server::serve_main(),
        #[cfg(feature = "server")]
        Command::Healthcheck => axon_server::healthcheck_main(),
        #[cfg(feature = "cli")]
        Command::Login(args) => axon_cli::run_main(axon_cli::CliCommand::Login(args)),
        #[cfg(feature = "cli")]
        Command::Logout(args) => axon_cli::run_main(axon_cli::CliCommand::Logout(args)),
        #[cfg(feature = "cli")]
        Command::Whoami(args) => axon_cli::run_main(axon_cli::CliCommand::Whoami(args)),
        #[cfg(feature = "cli")]
        Command::Status(args) => axon_cli::run_main(axon_cli::CliCommand::Status(args)),
        #[cfg(feature = "cli")]
        Command::Tokens { command } => axon_cli::run_main(axon_cli::CliCommand::Tokens { command }),
        #[cfg(not(feature = "server"))]
        Command::Serve(_) => missing_feature("serve", "server"),
        #[cfg(not(feature = "server"))]
        Command::Healthcheck(_) => missing_feature("healthcheck", "server"),
        #[cfg(not(feature = "cli"))]
        Command::Login(_) => missing_feature("login", "cli"),
        #[cfg(not(feature = "cli"))]
        Command::Logout(_) => missing_feature("logout", "cli"),
        #[cfg(not(feature = "cli"))]
        Command::Whoami(_) => missing_feature("whoami", "cli"),
        #[cfg(not(feature = "cli"))]
        Command::Status(_) => missing_feature("status", "cli"),
        #[cfg(not(feature = "cli"))]
        Command::Tokens(_) => missing_feature("tokens", "cli"),
    }
}
