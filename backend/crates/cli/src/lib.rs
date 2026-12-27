//! CLI: the client subcommands the `axon` binary links with its `cli` feature; contract 04 fills it.

#![expect(
    clippy::result_large_err,
    reason = "CliError::Client carries axon-client's ClientError, with the full API problem document"
)]

pub mod args;
pub mod commands;
pub mod config;
pub mod env;
pub mod error;
pub mod output;
pub mod store;

use std::process::ExitCode;

use crate::config::CliConfig;
use crate::output::{ColorLevel, Palette, render_error};

pub use args::CliCommand;
pub use env::CliEnv;
pub use error::{CliError, ExitStatus};

/// Runs one client command against `env`, rendering any error to standard error, and returns the
/// exit status.
pub async fn execute(command: CliCommand, env: &mut CliEnv) -> ExitStatus {
    let result = match command {
        CliCommand::Login(args) => commands::login::run(args, env).await,
        CliCommand::Logout(args) => commands::logout::run(args, env).await,
        CliCommand::Whoami(args) => commands::whoami::run(args, env).await,
        CliCommand::Status(args) => commands::status::run(args, env).await,
        CliCommand::Tokens { command } => commands::tokens::run(command, env).await,
    };
    match result {
        Ok(status) => status,
        Err(error) => {
            let config = CliConfig::load_async(&env.paths).await.unwrap_or_default();
            let palette = env.palette_for_stderr(&config);
            let text = render_error(&error, &palette);
            let _ = env.write_stderr(&text);
            error.exit_status()
        }
    }
}

/// Runs one client command on a new tokio runtime and returns the process exit code. The `axon`
/// binary calls this from its `cli` feature.
pub fn run_main(command: CliCommand) -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("✕ cannot start the runtime: {error}");
            return ExitCode::from(ExitStatus::Failure as u8);
        }
    };
    let mut env = match CliEnv::real() {
        Ok(env) => env,
        Err(error) => {
            let palette = Palette::new(ColorLevel::None);
            eprint!("{}", render_error(&error, &palette));
            return ExitCode::from(error.exit_status() as u8);
        }
    };
    let status = runtime.block_on(execute(command, &mut env));
    let _ = env.flush();
    ExitCode::from(status as u8)
}
