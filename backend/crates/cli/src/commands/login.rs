//! `axon login`: the OAuth 2.0 device flow or the local API key prompt.

use std::io::Write as _;

use axon_client::{ClientError, ClientKind, OidcClient, Session, StatusCode, TokenStore};
use axon_core::wire::{AuthConfig, AuthMode, ErrorCode};
use secrecy::{ExposeSecret, SecretString};

use crate::args::LoginArgs;
use crate::commands::{client_for, emit_insecure_warning, session_for};
use crate::config::{CliConfig, CliPaths, canonical_url_string, resolve_server_url, server_key};
use crate::env::CliEnv;
use crate::error::{CliError, ExitStatus};
use crate::output::{render_device_prompt, render_whoami};
use crate::store::file::InsecureFileStore;
use crate::store::lock::FileLock;
use crate::store::{CliStore, OpenedStore, StorePurpose, open_store};

/// Runs `axon login`.
///
/// # Errors
///
/// Returns a usage error for an invalid server URL, an empty key or a flag that does not fit the
/// auth mode; [`CliError::ApiKeyRejected`] for a key the server refuses; and the errors of the
/// store, the device flow and the server.
pub async fn run(args: LoginArgs, env: &mut CliEnv) -> Result<ExitStatus, CliError> {
    let cli_config = CliConfig::load_async(&env.paths).await?;
    let server = resolve_server_url(
        args.server.as_deref(),
        env.axon_server.as_deref(),
        &cli_config,
    )?;
    let opened = open_store(
        &env.paths,
        &server,
        StorePurpose::Login {
            insecure_file_store: args.insecure_file_store,
        },
        env.keyring.clone(),
    )
    .await?
    .ok_or_else(|| CliError::Other(anyhow::anyhow!("the login store did not open")))?;
    let OpenedStore {
        store,
        insecure_warning_path,
    } = opened;
    if let Some(path) = &insecure_warning_path {
        let palette = env.palette_for_stderr(&cli_config);
        emit_insecure_warning(env, palette, path)?;
    }
    let is_keyring = matches!(&store, CliStore::Keyring(_));
    let client = client_for(&server, env)?;
    let auth_config = client.auth_config().await?;
    match auth_config.mode {
        AuthMode::ApiKey => {
            login_api_key(&args, env, &cli_config, &server, client, store, is_keyring).await
        }
        AuthMode::Oidc => {
            login_oidc(
                &args,
                env,
                &cli_config,
                &server,
                client,
                &auth_config,
                store,
                is_keyring,
            )
            .await
        }
        AuthMode::Unknown => Err(CliError::Other(anyhow::anyhow!(
            "the server's auth mode is unknown"
        ))),
    }
}

async fn login_api_key(
    args: &LoginArgs,
    env: &mut CliEnv,
    cli_config: &CliConfig,
    server: &axon_client::Url,
    client: axon_client::AxonClient,
    store: CliStore,
    is_keyring: bool,
) -> Result<ExitStatus, CliError> {
    let key = if args.api_key_stdin {
        env.read_stdin().await?
    } else {
        if !env.stdin_is_tty {
            return Err(CliError::Usage(
                "standard input is not a terminal; pass --api-key-stdin or use an interactive terminal"
                    .to_owned(),
            ));
        }
        env.prompt_secret("API key: ").await?
    };
    let key = SecretString::from(key.expose_secret().trim());
    if key.expose_secret().is_empty() {
        return Err(CliError::Usage("the API key is empty".to_owned()));
    }

    let session = session_for(client, store, env);
    let me = match session.sign_in_with_checked_api_key(key.clone()).await {
        Ok(me) => me,
        Err(ClientError::Api(api))
            if api.status == StatusCode::UNAUTHORIZED
                && api.problem.code == ErrorCode::Unauthenticated =>
        {
            return Err(CliError::ApiKeyRejected);
        }
        Err(error) => return Err(error.into()),
    };
    finish_sign_in(args, env, cli_config, server, &session, is_keyring).await?;
    let palette = env.palette_for_stdout(cli_config);
    env.write_stdout(&render_whoami(&me, &palette))?;
    Ok(ExitStatus::Ok)
}

#[expect(
    clippy::too_many_arguments,
    reason = "the function needs the login flags, environment, config, server, client, auth config and store"
)]
async fn login_oidc(
    args: &LoginArgs,
    env: &mut CliEnv,
    cli_config: &CliConfig,
    server: &axon_client::Url,
    client: axon_client::AxonClient,
    auth_config: &AuthConfig,
    store: CliStore,
    is_keyring: bool,
) -> Result<ExitStatus, CliError> {
    if args.api_key_stdin {
        return Err(CliError::Usage(
            "--api-key-stdin is only valid in api_key mode".to_owned(),
        ));
    }
    let oidc = OidcClient::from_config(client.http(), auth_config, ClientKind::Cli).await?;
    let palette = env.palette_for_stderr(cli_config);
    let no_browser = args.no_browser;
    let tokens = {
        let stderr = &mut env.stderr;
        let browser = env.open_browser.clone();
        oidc.device(move |code| {
            let prompt = render_device_prompt(code, &palette);
            let _ = stderr.write_all(prompt.as_bytes());
            let _ = stderr.flush();
            if !no_browser {
                let target = code
                    .verification_uri_complete
                    .clone()
                    .unwrap_or_else(|| code.verification_uri.clone());
                let browser = browser.clone();
                drop(tokio::task::spawn_blocking(move || {
                    let _ = browser(&target);
                }));
            }
        })
        .await?
    };

    let session = session_for(client, store, env);
    session.sign_in_with_tokens_or_revoke(&oidc, tokens).await?;

    let me = match session.me().await {
        Ok(me) => Some(me),
        Err(error) if error.is_transient() => None,
        Err(error) => {
            let _ = session.sign_out().await;
            return Err(error.into());
        }
    };
    finish_sign_in(args, env, cli_config, server, &session, is_keyring).await?;
    if let Some(me) = me {
        let palette = env.palette_for_stdout(cli_config);
        env.write_stdout(&render_whoami(&me, &palette))?;
    } else {
        let palette = env.palette_for_stderr(cli_config);
        env.write_stderr(&format!(
            "{}\n",
            palette.warning("▲ Warning: signed in, but the profile could not be read.")
        ))?;
    }
    Ok(ExitStatus::Ok)
}

/// What a sign-in changes besides its own session: a keyring sign-in removes the insecure file, and
/// `config.toml` may get a new default server. It runs only once the server has accepted the
/// sign-in, so a refused one changes neither. When it fails, `session` is signed out again.
async fn finish_sign_in(
    args: &LoginArgs,
    env: &CliEnv,
    cli_config: &CliConfig,
    server: &axon_client::Url,
    session: &Session<CliStore>,
    is_keyring: bool,
) -> Result<(), CliError> {
    let finished = async {
        if is_keyring {
            remove_insecure_file(&env.paths, server).await?;
        }
        update_config_if_needed(env, cli_config, args.server.as_deref(), server).await
    }
    .await;
    if finished.is_err() {
        let _ = session.sign_out().await;
    }
    finished
}

async fn update_config_if_needed(
    env: &CliEnv,
    cli_config: &CliConfig,
    server_flag: Option<&str>,
    server: &axon_client::Url,
) -> Result<(), CliError> {
    if server_flag.is_some() || cli_config.server.is_none() {
        CliConfig::save_server_async(&env.paths, &canonical_url_string(server)).await?;
    }
    Ok(())
}

async fn remove_insecure_file(paths: &CliPaths, server: &axon_client::Url) -> Result<(), CliError> {
    let hash = server_key(server);
    let file = InsecureFileStore::new(
        paths.insecure_session_file(&hash),
        FileLock::new(paths.lock_file(&hash)),
    );
    let _guard = file.lock().await.map_err(ClientError::from)?;
    file.clear().await.map_err(ClientError::from)?;
    Ok(())
}
