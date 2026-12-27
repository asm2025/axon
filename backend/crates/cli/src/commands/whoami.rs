//! `axon whoami`: the signed-in identity, role, status and teams.

use crate::args::WhoamiArgs;
use crate::commands::{client_for, open_for_use, session_for};
use crate::config::{CliConfig, resolve_server_url};
use crate::env::CliEnv;
use crate::error::{CliError, ExitStatus};
use crate::output::{render_whoami, render_whoami_json};

/// Runs `axon whoami`.
///
/// # Errors
///
/// Returns a usage error for an invalid server URL, [`CliError::NotSignedIn`] when no session is
/// stored, and the errors of reading the store and fetching the identity.
pub async fn run(args: WhoamiArgs, env: &mut CliEnv) -> Result<ExitStatus, CliError> {
    let config = CliConfig::load_async(&env.paths).await?;
    let server = resolve_server_url(args.server.as_deref(), env.axon_server.as_deref(), &config)?;
    let client = client_for(&server, env)?;
    let opened = open_for_use(env, &server, &config)
        .await?
        .ok_or(CliError::NotSignedIn)?;
    let session = session_for(client, opened.store, env);
    let me = session.me().await?;
    let text = if args.json {
        render_whoami_json(&me)?
    } else {
        let palette = env.palette_for_stdout(&config);
        render_whoami(&me, &palette)
    };
    env.write_stdout(&text)?;
    Ok(ExitStatus::Ok)
}
