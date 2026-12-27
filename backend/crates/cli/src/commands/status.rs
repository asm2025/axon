//! `axon status`: the server URL, probes, auth mode and signed-in identity.

use axon_client::{ClientError, HttpError, StatusCode};
use axon_core::wire::{ErrorCode, Health};

use crate::args::StatusArgs;
use crate::commands::{client_for, emit_insecure_warning, session_for};
use crate::config::{CliConfig, canonical_url_string, resolve_server_url};
use crate::env::CliEnv;
use crate::error::{CliError, ExitStatus};
use crate::output::{ProbeState, StatusReport, render_status, render_status_json};
use crate::store::{OpenedStore, StorePurpose, open_store};

/// Runs `axon status`.
///
/// # Errors
///
/// Returns a usage error for an invalid server URL and the errors of writing the output. Probe,
/// session-store and identity failures are reported in the output and never change the exit
/// status beyond the probes themselves.
pub async fn run(args: StatusArgs, env: &mut CliEnv) -> Result<ExitStatus, CliError> {
    let config = CliConfig::load_async(&env.paths).await?;
    let server = resolve_server_url(args.server.as_deref(), env.axon_server.as_deref(), &config)?;
    let client = client_for(&server, env)?;

    let health = probe_state(&client.health().await);
    let ready = probe_state(&client.ready().await);
    let (auth_mode, issuer) = match client.auth_config().await {
        Ok(auth_config) => {
            let issuer = auth_config.oidc.map(|oidc| oidc.issuer);
            (Some(auth_config.mode), issuer)
        }
        Err(_) => (None, None),
    };

    let signed_in: Option<bool>;
    let mut identity = None;
    let mut identity_note = None;

    let store_result = if let Some(store) = env.store_override.clone() {
        Ok(Some(OpenedStore {
            store,
            insecure_warning_path: None,
        }))
    } else {
        open_store(&env.paths, &server, StorePurpose::Use, env.keyring.clone()).await
    };

    match store_result {
        Ok(Some(opened)) => {
            if let Some(path) = &opened.insecure_warning_path {
                let palette = env.palette_for_stderr(&config);
                emit_insecure_warning(env, palette, path)?;
            }
            let session = session_for(client.clone(), opened.store, env);
            match session.is_signed_in().await {
                Ok(true) => {
                    signed_in = Some(true);
                    match session.me().await {
                        Ok(me) => identity = Some(me),
                        Err(error) => identity_note = Some(identity_error_note(&error)),
                    }
                }
                Ok(false) => signed_in = Some(false),
                Err(error) => {
                    signed_in = None;
                    identity_note = Some(store_error_note(&error));
                }
            }
        }
        Ok(None) => signed_in = Some(false),
        Err(error) => {
            signed_in = None;
            identity_note = Some(match error {
                CliError::KeyringLocked => "keyring locked".to_owned(),
                other => other.to_string(),
            });
        }
    }

    let report = StatusReport {
        server: canonical_url_string(&server),
        health,
        ready,
        auth_mode,
        issuer,
        signed_in,
        identity,
        identity_note,
    };
    let text = if args.json {
        render_status_json(&report)?
    } else {
        let palette = env.palette_for_stdout(&config);
        render_status(&report, &palette)
    };
    env.write_stdout(&text)?;
    Ok(if health == ProbeState::Ok && ready == ProbeState::Ok {
        ExitStatus::Ok
    } else {
        ExitStatus::Failure
    })
}

fn probe_state(result: &Result<Health, ClientError>) -> ProbeState {
    match result {
        Ok(_) => ProbeState::Ok,
        Err(ClientError::Http(
            HttpError::Timeout { .. } | HttpError::Connect { .. } | HttpError::Request { .. },
        )) => ProbeState::Unreachable,
        Err(_) => ProbeState::Unavailable,
    }
}

fn identity_error_note(error: &ClientError) -> String {
    match error {
        ClientError::Api(api) if api.problem.code == ErrorCode::AccountDisabled => {
            "account disabled".to_owned()
        }
        ClientError::Api(api) if api.problem.code == ErrorCode::AccountPending => {
            "account pending".to_owned()
        }
        ClientError::Api(api)
            if api.status == StatusCode::UNAUTHORIZED
                || api.problem.code == ErrorCode::Unauthenticated =>
        {
            "session expired".to_owned()
        }
        ClientError::NotSignedIn => "session expired".to_owned(),
        ClientError::RefreshFailed(inner) => identity_error_note(inner),
        ClientError::Store(_) => "the session store could not be read".to_owned(),
        other => other.to_string(),
    }
}

fn store_error_note(error: &ClientError) -> String {
    match error {
        ClientError::Store(_) => "the session store could not be read".to_owned(),
        other => other.to_string(),
    }
}
