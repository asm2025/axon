//! `axon tokens list|create|revoke`.

use axon_core::wire::{CreateTokenRequest, TeamMembership};
use axon_core::{GatewayTokenId, TeamId};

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

/// Resolves `selector`, a team id or a name matched case-insensitively, to one of `memberships`.
///
/// # Errors
///
/// [`CliError::Usage`] when `selector` is blank, matches no team, or matches more than one.
fn resolve_team_selector(
    selector: &str,
    memberships: &[TeamMembership],
) -> Result<TeamId, CliError> {
    let needle = selector.trim();
    if needle.is_empty() {
        return Err(CliError::Usage("--team must not be blank".to_owned()));
    }
    let parsed: Option<TeamId> = needle.parse().ok();
    let lowered = needle.to_lowercase();
    let mut matched: Vec<(TeamId, &str)> = Vec::new();
    for membership in memberships {
        let team = &membership.team;
        let id_match = parsed == Some(team.id);
        let name_match = team.name.to_lowercase() == lowered;
        if (id_match || name_match) && !matched.iter().any(|(id, _)| *id == team.id) {
            matched.push((team.id, &team.name));
        }
    }
    match matched.as_slice() {
        [(id, _)] => Ok(*id),
        [] => Err(CliError::Usage(format!("no team matches {needle:?}"))),
        _ => {
            let listing: Vec<String> = matched
                .iter()
                .map(|(id, name)| format!("  {id}  {name}"))
                .collect();
            Err(CliError::Usage(format!(
                "more than one team matches {needle:?}:\n{}",
                listing.join("\n")
            )))
        }
    }
}

async fn create(args: TokensCreateArgs, env: &mut CliEnv) -> Result<ExitStatus, CliError> {
    if let Some(team) = &args.team
        && team.trim().is_empty()
    {
        return Err(CliError::Usage("--team must not be blank".to_owned()));
    }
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
    let team_id = match &args.team {
        Some(selector) => {
            let memberships = session.teams().await?;
            Some(resolve_team_selector(selector, &memberships)?)
        }
        None => None,
    };
    let created = session
        .create_token(&CreateTokenRequest {
            name: args.name,
            team_id,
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

#[cfg(test)]
mod tests {
    use axon_core::TeamId;
    use axon_core::wire::{Team, TeamMembership, TeamRole};

    use super::*;
    use crate::error::ExitStatus;

    fn membership(id: &str, name: &str) -> TeamMembership {
        TeamMembership {
            team: Team {
                id: id.parse().unwrap(),
                name: name.to_owned(),
                created_at: time::OffsetDateTime::UNIX_EPOCH,
            },
            role: TeamRole::Owner,
            invited_by: None,
        }
    }

    fn memberships() -> Vec<TeamMembership> {
        vec![
            membership("0190e8a0-0000-7000-8000-000000000101", "Platform"),
            membership("0190e8a0-0000-7000-8000-000000000102", "Core"),
            membership("0190e8a0-0000-7000-8000-000000000103", "core"),
            membership("0190e8a0-0000-7000-8000-000000000104", "Équipe"),
            membership(
                "0190e8a0-0000-7000-8000-000000000107",
                "0190e8a0-0000-7000-8000-000000000108",
            ),
            membership("0190e8a0-0000-7000-8000-000000000108", "Collision"),
        ]
    }

    fn id(value: &str) -> TeamId {
        value.parse().unwrap()
    }

    fn usage(result: Result<TeamId, CliError>) -> String {
        match result {
            Err(error @ CliError::Usage(_)) => {
                assert_eq!(error.exit_status(), ExitStatus::Usage);
                error.to_string()
            }
            other => panic!("expected a usage error, got {other:?}"),
        }
    }

    #[test]
    fn resolve_team_selector_matches_ids_and_names() {
        let all = memberships();
        let platform = id("0190e8a0-0000-7000-8000-000000000101");

        assert_eq!(
            resolve_team_selector("0190e8a0-0000-7000-8000-000000000101", &all).unwrap(),
            platform
        );
        assert_eq!(
            resolve_team_selector("0190E8A0-0000-7000-8000-000000000101", &all).unwrap(),
            platform
        );
        assert_eq!(resolve_team_selector("Platform", &all).unwrap(), platform);
        assert_eq!(resolve_team_selector("pLaTfOrM", &all).unwrap(), platform);
        assert_eq!(
            resolve_team_selector("ÉQUIPE", &all).unwrap(),
            id("0190e8a0-0000-7000-8000-000000000104")
        );
    }

    #[test]
    fn resolve_team_selector_refuses_ambiguity_and_missing_teams() {
        let all = memberships();

        let message = usage(resolve_team_selector("CORE", &all));
        assert!(message.contains("0190e8a0-0000-7000-8000-000000000102"));
        assert!(message.contains("0190e8a0-0000-7000-8000-000000000103"));

        let message = usage(resolve_team_selector(
            "0190e8a0-0000-7000-8000-000000000108",
            &all,
        ));
        assert!(message.contains("0190e8a0-0000-7000-8000-000000000107"));
        assert!(message.contains("0190e8a0-0000-7000-8000-000000000108"));

        usage(resolve_team_selector("nonexistent", &all));
        usage(resolve_team_selector("", &all));
        usage(resolve_team_selector("   ", &all));
    }
}
