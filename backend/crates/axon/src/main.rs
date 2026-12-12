//! The `axon` binary: `server` and `cli` features choose which subcommands a build carries.

use clap::Parser;

#[cfg(all(feature = "server", feature = "cli"))]
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (features: server, cli)");
#[cfg(all(feature = "server", not(feature = "cli")))]
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (features: server)");
#[cfg(all(feature = "cli", not(feature = "server")))]
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (features: cli)");
#[cfg(not(any(feature = "server", feature = "cli")))]
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (features: none)");

/// Command line of the `axon` binary. F6 and contract 04 add the subcommands.
#[derive(Parser, Debug)]
#[command(
    name = "axon",
    bin_name = "axon",
    version = VERSION,
    about = "Axon gateway server and command line client",
    arg_required_else_help = true
)]
struct Cli {}

fn main() {
    let Cli {} = Cli::parse();
}
