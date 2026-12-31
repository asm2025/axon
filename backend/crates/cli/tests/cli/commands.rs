use std::sync::Arc;
use std::time::{Duration, Instant};

use axon_api::testkit::{AuthMode, LOCAL_KEY, TestOptions};
use axon_cli::args::{
    CliCommand, LoginArgs, LogoutArgs, StatusArgs, TokensCommand, TokensCreateArgs, TokensListArgs,
    TokensRevokeArgs, WhoamiArgs,
};
use axon_cli::config::server_key;
use axon_cli::error::ExitStatus;
use axon_cli::store::keyring::{BackendError, KeyringStore};
use axon_cli::store::lock::FileLock;
use axon_client::{ClientKind, OidcClient, StoredSession, TokenStore, Url};
use axon_core::wire::{CreateTeamRequest, Me, Token, UserPatch, UserRole, UserStatus};
use secrecy::SecretString;
use serde_json::{Value, json};
use sqlx::PgPool;
use time::OffsetDateTime;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::support::{
    FakeKeyring, RunOptions, Runner, login_with_approval, prepare_sign_in, serve, signed_in,
};

fn login_command(api_key_stdin: bool) -> CliCommand {
    CliCommand::Login(LoginArgs {
        server: None,
        api_key_stdin,
        no_browser: false,
        insecure_file_store: false,
    })
}

fn logout_command() -> CliCommand {
    CliCommand::Logout(LogoutArgs {
        server: None,
        json: false,
    })
}

fn whoami_command() -> CliCommand {
    CliCommand::Whoami(WhoamiArgs {
        server: None,
        json: false,
    })
}

fn whoami_json_command() -> CliCommand {
    CliCommand::Whoami(WhoamiArgs {
        server: None,
        json: true,
    })
}

fn status_command(json: bool) -> CliCommand {
    CliCommand::Status(StatusArgs { server: None, json })
}

fn tokens_create_command(expires: Option<u32>) -> CliCommand {
    CliCommand::Tokens {
        command: TokensCommand::Create(TokensCreateArgs {
            name: "ci".to_owned(),
            team: None,
            expires,
            server: None,
            json: false,
        }),
    }
}

fn tokens_create_team_command(name: &str, team: &str) -> CliCommand {
    CliCommand::Tokens {
        command: TokensCommand::Create(TokensCreateArgs {
            name: name.to_owned(),
            team: Some(team.to_owned()),
            expires: None,
            server: None,
            json: false,
        }),
    }
}

fn tokens_list_command(json: bool) -> CliCommand {
    CliCommand::Tokens {
        command: TokensCommand::List(TokensListArgs { server: None, json }),
    }
}

fn tokens_revoke_command(id: &str) -> CliCommand {
    CliCommand::Tokens {
        command: TokensCommand::Revoke(TokensRevokeArgs {
            id: id.to_owned(),
            server: None,
            json: false,
        }),
    }
}

fn oidc_auth_config(issuer: &str) -> Value {
    json!({
        "mode": "oidc",
        "web_url": "https://web.example",
        "oidc": {
            "issuer": issuer,
            "audiences": ["axon-test"],
            "scopes": ["openid", "profile", "email", "offline_access"],
            "web_client_id": "axon-test-web",
            "app_client_id": "axon-test-app",
            "cli_client_id": "axon-test-cli",
        },
    })
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn oidc_journey_login_whoami_status_tokens_and_logout(pool: PgPool) {
    let served = serve(
        pool,
        TestOptions {
            bootstrap_email: Some("admin@example.com".to_owned()),
            ..TestOptions::default()
        },
    )
    .await;
    let admin = signed_in(&served, "admin", Some("admin@example.com")).await;
    assert_eq!(admin.me().await.unwrap().user.role, UserRole::Admin);
    prepare_sign_in(&served, "member", Some("member@example.com"));

    let keyring = Arc::new(FakeKeyring::new());
    let runner = Runner::new(&served.base, keyring.clone());

    let login = login_with_approval(
        &served,
        &runner,
        "member",
        login_command(false),
        RunOptions::default(),
    )
    .await;
    assert_eq!(login.status, ExitStatus::Ok, "{}", login.stderr);

    let pending = runner
        .run_with(whoami_json_command(), RunOptions::default())
        .await;
    assert_eq!(pending.status, ExitStatus::Ok, "{}", pending.stderr);
    let pending_me: Me = serde_json::from_str(&pending.stdout).unwrap();
    assert_eq!(pending_me.user.display_name, "member");
    assert_eq!(pending_me.user.status, UserStatus::Pending);
    let human_pending = runner.run(whoami_command()).await;
    assert!(
        human_pending.stdout.contains("member"),
        "{}",
        human_pending.stdout
    );
    assert!(
        human_pending.stdout.contains("Pending"),
        "{}",
        human_pending.stdout
    );

    let approved = admin
        .update_user(
            pending_me.user.id,
            &UserPatch {
                role: None,
                status: Some(UserStatus::Active),
            },
        )
        .await
        .unwrap();
    assert_eq!(approved.status, UserStatus::Active);
    let started = Instant::now();
    let active_me = loop {
        let out = runner
            .run_with(whoami_json_command(), RunOptions::default())
            .await;
        if out.status == ExitStatus::Ok
            && let Ok(me) = serde_json::from_str::<Me>(&out.stdout)
            && me.user.status == UserStatus::Active
        {
            break me;
        }
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "the principal cache did not evict; last stdout: {} {}",
            out.stdout,
            out.stderr
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(active_me.user.display_name, "member");
    let human_active = runner.run(whoami_command()).await;
    assert!(
        human_active.stdout.contains("Active"),
        "{}",
        human_active.stdout
    );

    let status = runner
        .run_with(status_command(false), RunOptions::default())
        .await;
    assert_eq!(status.status, ExitStatus::Ok, "{}", status.stderr);
    assert!(status.stdout.contains("Health: ● Ok"), "{}", status.stdout);
    assert!(status.stdout.contains("Ready: ● Ok"), "{}", status.stdout);
    let status_json = runner
        .run_with(status_command(true), RunOptions::default())
        .await;
    assert_eq!(status_json.status, ExitStatus::Ok, "{}", status_json.stderr);
    let report: Value = serde_json::from_str(&status_json.stdout).unwrap();
    assert_eq!(report["health"], "ok");
    assert_eq!(report["ready"], "ok");
    assert_eq!(report["auth_mode"], "oidc");
    assert_eq!(report["signed_in"], true);
    assert_eq!(report["identity"]["user"]["status"], "active");

    let created = runner.run(tokens_create_command(Some(30))).await;
    assert_eq!(created.status, ExitStatus::Ok, "{}", created.stderr);
    let secret = created.stdout.trim_end_matches('\n');
    assert_eq!(created.stdout.len(), 48, "{:?}", created.stdout);
    assert_eq!(created.stdout.lines().count(), 1, "{:?}", created.stdout);
    assert!(secret.starts_with("axk_"), "{secret}");
    assert_eq!(secret.len(), 47);
    assert!(
        created.stderr.contains("Save this token now"),
        "{}",
        created.stderr
    );

    let prefix_mask = format!("{}••••", &secret[..12]);
    let listed = runner.run(tokens_list_command(false)).await;
    assert_eq!(listed.status, ExitStatus::Ok, "{}", listed.stderr);
    assert!(listed.stdout.contains(&prefix_mask), "{}", listed.stdout);
    let listed_json = runner
        .run_with(tokens_list_command(true), RunOptions::default())
        .await;
    assert_eq!(listed_json.status, ExitStatus::Ok, "{}", listed_json.stderr);
    let listed: Vec<Token> = serde_json::from_str(&listed_json.stdout).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "ci");
    let token_id = listed[0].id;

    let member = signed_in(&served, "member", Some("member@example.com")).await;
    let api_tokens = member.tokens().await.unwrap();
    assert!(
        api_tokens
            .iter()
            .any(|token| token.id == token_id && token.name == "ci"),
        "{api_tokens:?}"
    );

    let revoked = runner
        .run(tokens_revoke_command(&token_id.to_string()))
        .await;
    assert_eq!(revoked.status, ExitStatus::Ok, "{}", revoked.stderr);
    let after_revoke = runner
        .run_with(tokens_list_command(true), RunOptions::default())
        .await;
    assert_eq!(
        after_revoke.status,
        ExitStatus::Ok,
        "{}",
        after_revoke.stderr
    );
    let after: Vec<Token> = serde_json::from_str(&after_revoke.stdout).unwrap();
    assert!(after.is_empty(), "{after:?}");

    let refresh = keyring
        .stored_refresh_token()
        .expect("a stored refresh token");
    let logout = runner.run(logout_command()).await;
    assert_eq!(logout.status, ExitStatus::Ok, "{}", logout.stderr);
    assert!(keyring.entries().is_empty());
    assert!(
        served.app.issuer.revoked_tokens().contains(&refresh),
        "{:?}",
        served.app.issuer.revoked_tokens()
    );

    let after_logout = runner
        .run_with(whoami_json_command(), RunOptions::default())
        .await;
    assert_eq!(after_logout.status, ExitStatus::Failure);
    assert!(
        after_logout.stderr.contains("not signed in"),
        "{}",
        after_logout.stderr
    );
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn api_key_login_prompt_stdin_wrong_key_and_logout(pool: PgPool) {
    let served = serve(
        pool,
        TestOptions {
            mode: AuthMode::ApiKey,
            ..TestOptions::default()
        },
    )
    .await;
    let keyring = Arc::new(FakeKeyring::new());
    let runner = Runner::new(&served.base, keyring.clone());

    let wrong = format!("{}x", &LOCAL_KEY[..LOCAL_KEY.len() - 1]);
    assert_eq!(wrong.len(), LOCAL_KEY.len());
    let rejected = runner
        .run_with(login_command(true), RunOptions::default().stdin(&wrong))
        .await;
    assert_eq!(rejected.status, ExitStatus::Failure);
    assert!(keyring.entries().is_empty());

    let stdin_login = runner
        .run_with(login_command(true), RunOptions::default().stdin(LOCAL_KEY))
        .await;
    assert_eq!(stdin_login.status, ExitStatus::Ok, "{}", stdin_login.stderr);
    assert!(!keyring.entries().is_empty());
    let who = runner.run(whoami_command()).await;
    assert_eq!(who.status, ExitStatus::Ok, "{}", who.stderr);
    assert!(who.stdout.contains("Local admin"), "{}", who.stdout);
    let logout = runner.run(logout_command()).await;
    assert_eq!(logout.status, ExitStatus::Ok, "{}", logout.stderr);
    assert!(keyring.entries().is_empty());
    assert!(
        logout.stdout.contains("no refresh token to revoke"),
        "{}",
        logout.stdout
    );

    let prompt_login = runner
        .run_with(
            login_command(false),
            RunOptions::default().stdin_is_tty(true).prompt(LOCAL_KEY),
        )
        .await;
    assert_eq!(
        prompt_login.status,
        ExitStatus::Ok,
        "{}",
        prompt_login.stderr
    );
    let who = runner.run(whoami_command()).await;
    assert_eq!(who.status, ExitStatus::Ok, "{}", who.stderr);
    assert!(who.stdout.contains("Local admin"), "{}", who.stdout);
    let status = runner
        .run_with(status_command(true), RunOptions::default())
        .await;
    assert_eq!(status.status, ExitStatus::Ok, "{}", status.stderr);
    let report: Value = serde_json::from_str(&status.stdout).unwrap();
    assert_eq!(report["auth_mode"], "api_key");
    assert_eq!(report["identity"]["user"]["display_name"], "Local admin");
    let logout = runner.run(logout_command()).await;
    assert_eq!(logout.status, ExitStatus::Ok, "{}", logout.stderr);
    assert!(keyring.entries().is_empty());
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn logout_clears_session_when_revocation_fails_or_endpoint_missing(pool: PgPool) {
    let served = serve(pool, TestOptions::default()).await;
    prepare_sign_in(&served, "member", Some("member@example.com"));
    let keyring = Arc::new(FakeKeyring::new());
    let runner = Runner::new(&served.base, keyring.clone());
    let login = login_with_approval(
        &served,
        &runner,
        "member",
        login_command(false),
        RunOptions::default(),
    )
    .await;
    assert_eq!(login.status, ExitStatus::Ok, "{}", login.stderr);

    served.app.issuer.fail_revocation(true);
    let logout = runner.run(logout_command()).await;
    assert_eq!(logout.status, ExitStatus::Ok, "{}", logout.stderr);
    assert!(keyring.entries().is_empty());
    assert!(
        logout.stdout.contains("could not be revoked"),
        "{}",
        logout.stdout
    );

    let server = MockServer::start().await;
    let base = server.uri();
    Mock::given(method("GET"))
        .and(path("/api/v1/auth/config"))
        .respond_with(ResponseTemplate::new(200).set_body_json(oidc_auth_config(&base)))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/.well-known/openid-configuration"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "issuer": base,
            "token_endpoint": format!("{base}/token"),
            "device_authorization_endpoint": format!("{base}/device_authorization"),
            "authorization_endpoint": format!("{base}/authorize"),
        })))
        .mount(&server)
        .await;
    let keyring = Arc::new(FakeKeyring::new());
    let url = Url::parse(&base).unwrap();
    let runner = Runner::new(&url, keyring.clone());
    let store = KeyringStore::new(
        keyring.clone(),
        &url,
        FileLock::new(runner.paths().lock_file(&server_key(&url))),
    );
    store
        .save(&StoredSession::Oidc {
            issuer: base.clone(),
            access_token: SecretString::from("access"),
            expires_at: None,
            refresh_token: Some(SecretString::from("refresh-1")),
        })
        .await
        .unwrap();

    let logout = runner.run(logout_command()).await;
    assert_eq!(logout.status, ExitStatus::Ok, "{}", logout.stderr);
    assert!(keyring.entries().is_empty());
    assert!(
        logout.stdout.contains("no revocation endpoint"),
        "{}",
        logout.stdout
    );
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn store_left_between_writes_recovers_on_whoami(pool: PgPool) {
    let served = serve(pool, TestOptions::default()).await;
    prepare_sign_in(&served, "member", None);
    let oidc = OidcClient::discover(&served.client, ClientKind::Cli)
        .await
        .unwrap();
    let tokens = oidc
        .device(|code| {
            assert!(served.app.issuer.approve_device(&code.user_code, "member"));
        })
        .await
        .unwrap();
    let refresh = tokens.refresh_token.expect("a refresh token");

    let keyring = Arc::new(FakeKeyring::new());
    let runner = Runner::new(&served.base, keyring.clone());
    let store = KeyringStore::new(
        keyring.clone(),
        &served.base,
        FileLock::new(runner.paths().lock_file(&server_key(&served.base))),
    );
    keyring.fail_write_on(2, BackendError::Other("the second write failed".to_owned()));
    store
        .save(&StoredSession::Oidc {
            issuer: served.app.issuer.issuer(),
            access_token: SecretString::from("expired-access"),
            expires_at: Some(OffsetDateTime::UNIX_EPOCH),
            refresh_token: Some(refresh),
        })
        .await
        .unwrap_err();
    assert!(keyring.raw_for_suffix("#primary").is_some());
    assert!(keyring.raw_for_suffix("#access").is_none());

    let who = runner.run(whoami_command()).await;

    assert_eq!(who.status, ExitStatus::Ok, "{}", who.stderr);
    assert!(who.stdout.contains("member"), "{}", who.stdout);
    assert_eq!(served.app.issuer.refresh_tokens_accepted().len(), 1);
    assert!(keyring.raw_for_suffix("#primary").is_some());
    assert!(keyring.raw_for_suffix("#access").is_some());
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn two_processes_share_one_rotation_against_issuer(pool: PgPool) {
    let served = serve(pool, TestOptions::default()).await;
    prepare_sign_in(&served, "member", None);
    let oidc = OidcClient::discover(&served.client, ClientKind::Cli)
        .await
        .unwrap();
    let tokens = oidc
        .device(|code| {
            assert!(served.app.issuer.approve_device(&code.user_code, "member"));
        })
        .await
        .unwrap();
    let refresh = tokens.refresh_token.expect("a refresh token");

    let keyring = Arc::new(FakeKeyring::new());
    let runner = Runner::new(&served.base, keyring.clone());
    let store = KeyringStore::new(
        keyring.clone(),
        &served.base,
        FileLock::new(runner.paths().lock_file(&server_key(&served.base))),
    );
    store
        .save(&StoredSession::Oidc {
            issuer: served.app.issuer.issuer(),
            access_token: SecretString::from("expired-access"),
            expires_at: Some(OffsetDateTime::UNIX_EPOCH),
            refresh_token: Some(refresh),
        })
        .await
        .unwrap();
    let second = runner.clone();

    let (first_out, second_out) =
        tokio::join!(runner.run(whoami_command()), second.run(whoami_command()),);

    assert_eq!(first_out.status, ExitStatus::Ok, "{}", first_out.stderr);
    assert_eq!(second_out.status, ExitStatus::Ok, "{}", second_out.stderr);
    assert_eq!(served.app.issuer.refresh_tokens_accepted().len(), 1);
    assert_eq!(served.app.issuer.refresh_reuse_attempts(), 0);
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn secrets_never_appear_in_stderr_or_config_file(pool: PgPool) {
    let served = serve(
        pool.clone(),
        TestOptions {
            bootstrap_email: Some("admin@example.com".to_owned()),
            ..TestOptions::default()
        },
    )
    .await;
    prepare_sign_in(&served, "admin", Some("admin@example.com"));
    let keyring = Arc::new(FakeKeyring::new());
    let runner = Runner::new(&served.base, keyring.clone());
    let login = login_with_approval(
        &served,
        &runner,
        "admin",
        login_command(false),
        RunOptions::default(),
    )
    .await;
    assert_eq!(login.status, ExitStatus::Ok, "{}", login.stderr);
    let who = runner.run(whoami_command()).await;
    assert_eq!(who.status, ExitStatus::Ok, "{}", who.stderr);
    let created = runner.run(tokens_create_command(None)).await;
    assert_eq!(created.status, ExitStatus::Ok, "{}", created.stderr);
    let gateway_secret = created.stdout.trim_end_matches('\n').to_owned();
    let refresh = keyring.stored_refresh_token().expect("a refresh token");
    let logout = runner.run(logout_command()).await;
    assert_eq!(logout.status, ExitStatus::Ok, "{}", logout.stderr);
    let config = std::fs::read_to_string(runner.paths().config_file()).unwrap();

    for text in [
        login.stderr,
        who.stderr,
        created.stderr,
        logout.stderr,
        config,
    ] {
        for secret in [refresh.as_str(), gateway_secret.as_str(), LOCAL_KEY, "eyJ"] {
            assert!(!text.contains(secret), "{secret} leaked in:\n{text}");
        }
    }

    let api_key_served = serve(
        pool,
        TestOptions {
            mode: AuthMode::ApiKey,
            ..TestOptions::default()
        },
    )
    .await;
    let keyring = Arc::new(FakeKeyring::new());
    let runner = Runner::new(&api_key_served.base, keyring.clone());
    let login = runner
        .run_with(login_command(true), RunOptions::default().stdin(LOCAL_KEY))
        .await;
    assert_eq!(login.status, ExitStatus::Ok, "{}", login.stderr);
    let who = runner.run(whoami_command()).await;
    assert_eq!(who.status, ExitStatus::Ok, "{}", who.stderr);
    let created = runner.run(tokens_create_command(None)).await;
    assert_eq!(created.status, ExitStatus::Ok, "{}", created.stderr);
    let gateway_secret = created.stdout.trim_end_matches('\n').to_owned();
    let logout = runner.run(logout_command()).await;
    assert_eq!(logout.status, ExitStatus::Ok, "{}", logout.stderr);
    let config = std::fs::read_to_string(runner.paths().config_file()).unwrap();
    for text in [
        login.stderr,
        who.stderr,
        created.stderr,
        logout.stderr,
        config,
    ] {
        for secret in [LOCAL_KEY, gateway_secret.as_str()] {
            assert!(!text.contains(secret), "{secret} leaked in:\n{text}");
        }
    }
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn tokens_create_team_resolves_case_insensitively_and_exits_2_on_ambiguity(pool: PgPool) {
    let served = serve(
        pool,
        TestOptions {
            bootstrap_email: Some("admin@example.com".to_owned()),
            ..TestOptions::default()
        },
    )
    .await;
    prepare_sign_in(&served, "admin", Some("admin@example.com"));
    let keyring = Arc::new(FakeKeyring::new());
    let runner = Runner::new(&served.base, keyring.clone());
    let login = login_with_approval(
        &served,
        &runner,
        "admin",
        login_command(false),
        RunOptions::default(),
    )
    .await;
    assert_eq!(login.status, ExitStatus::Ok, "{}", login.stderr);
    let admin = signed_in(&served, "admin", Some("admin@example.com")).await;
    let core = admin
        .create_team(&CreateTeamRequest {
            name: "Core".to_owned(),
        })
        .await
        .unwrap();
    let core_lower = admin
        .create_team(&CreateTeamRequest {
            name: "core".to_owned(),
        })
        .await
        .unwrap();

    let ambiguous = runner.run(tokens_create_team_command("ci", "CORE")).await;
    assert_eq!(ambiguous.status, ExitStatus::Usage, "{}", ambiguous.stderr);
    assert!(
        ambiguous.stderr.contains(&core.id.to_string()),
        "{}",
        ambiguous.stderr
    );
    assert!(
        ambiguous.stderr.contains(&core_lower.id.to_string()),
        "{}",
        ambiguous.stderr
    );
    let listed = runner
        .run_with(tokens_list_command(true), RunOptions::default())
        .await;
    assert_eq!(listed.status, ExitStatus::Ok, "{}", listed.stderr);
    let tokens: Vec<Token> = serde_json::from_str(&listed.stdout).unwrap();
    assert!(tokens.is_empty(), "{tokens:?}");

    let created = runner
        .run(tokens_create_team_command("ci", &core.id.to_string()))
        .await;
    assert_eq!(created.status, ExitStatus::Ok, "{}", created.stderr);
    let secret = created.stdout.trim_end_matches('\n');
    assert_eq!(created.stdout.len(), 48, "{:?}", created.stdout);
    assert_eq!(created.stdout.lines().count(), 1, "{:?}", created.stdout);
    assert!(secret.starts_with("axk_"), "{secret}");
    assert!(created.stderr.contains("Core"), "{}", created.stderr);

    let listed = runner.run(tokens_list_command(false)).await;
    assert_eq!(listed.status, ExitStatus::Ok, "{}", listed.stderr);
    assert!(listed.stdout.contains("OWNER"), "{}", listed.stdout);
    assert!(listed.stdout.contains("Core"), "{}", listed.stdout);
    let listed_json = runner
        .run_with(tokens_list_command(true), RunOptions::default())
        .await;
    assert_eq!(listed_json.status, ExitStatus::Ok, "{}", listed_json.stderr);
    let tokens: Vec<Token> = serde_json::from_str(&listed_json.stdout).unwrap();
    let team_token = tokens
        .iter()
        .find(|token| token.team_id == Some(core.id))
        .unwrap();
    assert_eq!(team_token.team_name.as_deref(), Some("Core"));

    let whoami = served
        .app
        .call(
            axum::http::Method::GET,
            "/v1/testkit/whoami",
            Some(secret),
            None,
        )
        .await;
    assert_eq!(whoami.status, 200, "{:?}", whoami.body);
    assert_eq!(whoami.body["owner"], core.id.to_string());
    assert_eq!(whoami.body["is_personal"], false);

    let infra = admin
        .create_team(&CreateTeamRequest {
            name: "Infra".to_owned(),
        })
        .await
        .unwrap();
    let created_infra = runner
        .run(tokens_create_team_command("infra-ci", "infra"))
        .await;
    assert_eq!(
        created_infra.status,
        ExitStatus::Ok,
        "{}",
        created_infra.stderr
    );
    let listed_json = runner
        .run_with(tokens_list_command(true), RunOptions::default())
        .await;
    let tokens: Vec<Token> = serde_json::from_str(&listed_json.stdout).unwrap();
    let infra_token = tokens
        .iter()
        .find(|token| token.name == "infra-ci")
        .unwrap();
    assert_eq!(infra_token.team_id, Some(infra.id));
    assert_eq!(infra_token.team_name.as_deref(), Some("Infra"));

    let missing = runner
        .run(tokens_create_team_command("ci", "nonexistent"))
        .await;
    assert_eq!(missing.status, ExitStatus::Usage, "{}", missing.stderr);
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn tokens_create_refuses_a_blank_team_before_opening_a_session(pool: PgPool) {
    let served = serve(pool, TestOptions::default()).await;
    let runner = Runner::new(&served.base, Arc::new(FakeKeyring::new()));
    for team in ["", "   "] {
        let out = runner.run(tokens_create_team_command("ci", team)).await;
        assert_eq!(out.status, ExitStatus::Usage, "{team:?}: {}", out.stderr);
        assert!(
            !out.stderr.contains("not signed in"),
            "{team:?}: {}",
            out.stderr
        );
        assert!(out.stderr.contains("--team"), "{team:?}: {}", out.stderr);
    }
}
