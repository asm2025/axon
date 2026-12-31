//! `axon tokens list|create|revoke`.

use axon_core::GatewayTokenId;
use axon_core::wire::CreateTokenRequest;

use crate::args::{TokensCommand, TokensCreateArgs, TokensListArgs, TokensRevokeArgs};
use crate::commands::{client_for, open_for_use, session_for};
use crate::config::{CliConfig, resolve_server_url};
use crate::env::CliEnv;
use crate::error::{CliError, ExitStatus};
use crate::output::{
    render_token_created_json, render_token_created_notice, render_token_created_stdout,
    render_token_revoked, render_token_revoked_json, render_tokens_list, render_tokens_list_json,
};

/// Runs the `tokens` subcommand.
///
/// # Errors
///
/// Returns a usage error for an invalid token id or expiry, [`CliError::NotSignedIn`] when no
/// session is stored, and the errors of the API and the session store.
pub async fn run(command: TokensCommand, env: &mut CliEnv) -> Result<ExitStatus, CliError> {
    match command {
        TokensCommand::List(args) => list(args, env).await,
        TokensCommand::Create(args) => create(args, env).await,
        TokensCommand::Revoke(args) => revoke(args, env).await,
    }
}

async fn list(args: TokensListArgs, env: &mut CliEnv) -> Result<ExitStatus, CliError> {
    let config = CliConfig::load_async(&env.paths).await?;
    let server = resolve_server_url(args.server.as_deref(), env.axon_server.as_deref(), &config)?;
    let client = client_for(&server, env)?;
    let opened = open_for_use(env, &server, &config)
        .await?
        .ok_or(CliError::NotSignedIn)?;
    let session = session_for(client, opened.store, env);
    let tokens = session.tokens().await?;
    let text = if args.json {
        render_tokens_list_json(&tokens)?
    } else {
        let palette = env.palette_for_stdout(&config);
        render_tokens_list(&tokens, &palette)
    };
    env.write_stdout(&text)?;
    Ok(ExitStatus::Ok)
}

async fn create(args: TokensCreateArgs, env: &mut CliEnv) -> Result<ExitStatus, CliError> {
    let expires_at = match args.expires {
        None => None,
        Some(0) => {
            return Err(CliError::Usage(
                "--expires must be at least 1 day".to_owned(),
            ));
        }
        Some(days) => {
            let span = time::Duration::days(i64::from(days));
            Some(
                env.clock
                    .now()
                    .checked_add(span)
                    .ok_or_else(|| CliError::Usage("--expires is out of range".to_owned()))?,
            )
        }
    };
    let config = CliConfig::load_async(&env.paths).await?;
    let server = resolve_server_url(args.server.as_deref(), env.axon_server.as_deref(), &config)?;
    let client = client_for(&server, env)?;
    let opened = open_for_use(env, &server, &config)
        .await?
        .ok_or(CliError::NotSignedIn)?;
    let session = session_for(client, opened.store, env);
    let created = session
        .create_token(&CreateTokenRequest {
            name: args.name,
            team_id: None,
            expires_at,
        })
        .await?;
    if args.json {
        let text = render_token_created_json(&created)?;
        env.write_stdout(&text)?;
    } else {
        env.write_stdout(&render_token_created_stdout(&created))?;
        let palette = env.palette_for_stderr(&config);
        env.write_stderr(&render_token_created_notice(&created, &palette))?;
    }
    Ok(ExitStatus::Ok)
}

async fn revoke(args: TokensRevokeArgs, env: &mut CliEnv) -> Result<ExitStatus, CliError> {
    let id: GatewayTokenId = args
        .id
        .parse()
        .map_err(|_| CliError::Usage("the token id is not a valid UUID".to_owned()))?;
    let config = CliConfig::load_async(&env.paths).await?;
    let server = resolve_server_url(args.server.as_deref(), env.axon_server.as_deref(), &config)?;
    let client = client_for(&server, env)?;
    let opened = open_for_use(env, &server, &config)
        .await?
        .ok_or(CliError::NotSignedIn)?;
    let session = session_for(client, opened.store, env);
    session.revoke_token(id).await?;
    let text = if args.json {
        render_token_revoked_json(id)?
    } else {
        let palette = env.palette_for_stdout(&config);
        render_token_revoked(id, &palette)
    };
    env.write_stdout(&text)?;
    Ok(ExitStatus::Ok)
}
