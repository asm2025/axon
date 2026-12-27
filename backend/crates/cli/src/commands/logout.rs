//! `axon logout`: clear the stored sessions and revoke their refresh tokens where possible.

use axon_client::{Revocation, SignOutOutcome};

use crate::args::LogoutArgs;
use crate::commands::{client_for, emit_insecure_warning, session_for};
use crate::config::{CliConfig, resolve_server_url};
use crate::env::CliEnv;
use crate::error::{CliError, ExitStatus};
use crate::output::{render_logout, render_logout_json};
use crate::store::{LogoutStores, open_all_for_logout};

/// Runs `axon logout`.
///
/// # Errors
///
/// Returns a usage error for an invalid server URL, a store error after attempting both stores,
/// and the errors of rendering the outcome.
pub async fn run(args: LogoutArgs, env: &mut CliEnv) -> Result<ExitStatus, CliError> {
    let config = CliConfig::load_async(&env.paths).await?;
    let server = resolve_server_url(args.server.as_deref(), env.axon_server.as_deref(), &config)?;
    let client = client_for(&server, env)?;
    let stores = if let Some(store) = env.store_override.clone() {
        LogoutStores {
            file: None,
            keyring: Ok(Some(store)),
        }
    } else {
        open_all_for_logout(&env.paths, &server, env.keyring.clone()).await
    };

    let mut outcomes: Vec<SignOutOutcome> = Vec::new();
    let mut first_error: Option<CliError> = None;

    if let Some(opened) = stores.file {
        if let Some(path) = &opened.insecure_warning_path {
            let palette = env.palette_for_stderr(&config);
            emit_insecure_warning(env, palette, path)?;
        }
        let session = session_for(client.clone(), opened.store, env);
        match session.sign_out().await {
            Ok(outcome) => outcomes.push(outcome),
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(CliError::Client(error));
                }
            }
        }
    }

    match stores.keyring {
        Ok(Some(store)) => {
            let session = session_for(client, store, env);
            match session.sign_out().await {
                Ok(outcome) => outcomes.push(outcome),
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(CliError::Client(error));
                    }
                }
            }
        }
        Ok(None) => {}
        Err(error) => {
            if first_error.is_none() {
                first_error = Some(error);
            }
        }
    }

    if !outcomes.is_empty() || first_error.is_none() {
        let combined = combine_outcomes(&outcomes);
        let text = if args.json {
            render_logout_json(&combined)?
        } else {
            let palette = env.palette_for_stdout(&config);
            render_logout(&combined, &palette)
        };
        env.write_stdout(&text)?;
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(ExitStatus::Ok),
    }
}

fn combine_outcomes(outcomes: &[SignOutOutcome]) -> SignOutOutcome {
    let was_signed_in = outcomes.iter().any(|outcome| outcome.was_signed_in);
    let revocation = outcomes
        .iter()
        .map(|outcome| outcome.revocation)
        .max_by_key(|revocation| revocation_rank(*revocation))
        .unwrap_or(Revocation::NotApplicable);
    SignOutOutcome {
        was_signed_in,
        revocation,
        end_session: None,
    }
}

fn revocation_rank(revocation: Revocation) -> u8 {
    match revocation {
        Revocation::Failed => 3,
        Revocation::NotSupported => 2,
        Revocation::Revoked => 1,
        Revocation::NotApplicable => 0,
    }
}
