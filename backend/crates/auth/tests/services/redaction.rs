//! No secret reaches an audit row, a `Debug` or a log: gateway tokens, invite codes, JWTs and the
//! local key.

use axon_auth::codes::{INVITE_CODE_PREFIX, generate_invite_code};
use axon_auth::testkit::{LOCAL_KEY, TestIssuer, auth_settings, bridge_log_records, capture_logs};
use axon_auth::{Credential, Principal, RouteGroup, Teams, Tokens};
use axon_config::AuthMode;
use axon_core::{UserRole, UserStatus};
use secrecy::{ExposeSecret as _, SecretString};
use sqlx::PgPool;

use crate::support::{self, ISSUER, start_oidc_on};

/// Fails when `text` holds any of `secrets`, or the part of one after its prefix.
fn assert_clean(what: &str, text: &str, secrets: &[(&str, &str)]) {
    for (name, secret) in secrets {
        assert!(!text.contains(secret), "{what} shows the {name}: {text}");
        if let Some((_, body)) = secret.split_once('_') {
            assert!(!text.contains(body), "{what} shows the {name}: {text}");
        }
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn no_secret_in_audit_rows_or_debug(pool: PgPool) {
    let issuer = TestIssuer::start().await.unwrap();
    let started = start_oidc_on(&pool, &issuer).await;
    let row = support::user(&pool, "alice", UserRole::Member, UserStatus::Active).await;
    let alice = Principal::from(&row);
    let row = support::user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    let bob = Principal::from(&row);
    let tokens = Tokens::new(started.ctx.clone());
    let teams = Teams::new(started.ctx.clone());

    let created = tokens.create(&alice, "ci", None, None).await.unwrap();
    let token = created.token.expose_secret().to_owned();
    let team = teams.create(&alice, "Crew").await.unwrap().id;
    let invited = teams.create_invite(&alice, team, None).await.unwrap();
    let code = invited.code.expose_secret().to_owned();
    // A JWT that fails: valid in form, signed by the issuer, and long expired.
    let jwt = issuer
        .token("alice")
        .at(started.ctx.clock.now() - time::Duration::days(1))
        .sign()
        .unwrap();
    let secrets = [
        ("gateway token", token.as_str()),
        ("invite code", code.as_str()),
        ("JWT", jwt.as_str()),
        ("local key", LOCAL_KEY),
    ];

    // The errors met on the way, in both forms.
    let mut errors: Vec<(String, String)> = Vec::new();
    let mut note = |debug: String, display: String| errors.push((debug, display));
    let failed_jwt = started.call(&jwt, RouteGroup::Api).await.unwrap_err();
    note(format!("{failed_jwt:?}"), failed_jwt.to_string());
    let refused_token = started.call(&token, RouteGroup::Api).await.unwrap_err();
    note(format!("{refused_token:?}"), refused_token.to_string());
    let (unknown, _) = generate_invite_code().unwrap();
    let results = [
        teams.redeem_invite(&bob, &unknown).await.unwrap_err(),
        teams
            .inspect_invite(&bob, &SecretString::from(code.replace("axi_", "axk_")))
            .await
            .unwrap_err(),
        teams.create_invite(&bob, team, None).await.unwrap_err(),
        teams.get(&bob, team).await.unwrap_err(),
    ];
    teams.redeem_invite(&bob, &invited.code).await.unwrap();
    let used = teams.redeem_invite(&bob, &invited.code).await.unwrap_err();
    for error in results.iter().chain([&used]) {
        note(format!("{error:?}"), error.to_string());
    }
    // There is something to look at.
    assert_eq!(errors.len(), 2 + results.len() + 1);
    for (debug, display) in &errors {
        assert_clean("the Debug of an error", debug, &secrets);
        assert_clean("the Display of an error", display, &secrets);
    }

    // The audit log, row by row, as JSON.
    let rows: Vec<String> = sqlx::query_scalar("SELECT row_to_json(a)::text FROM audit_log a")
        .fetch_all(&pool)
        .await
        .unwrap();
    let all = rows.join("\n");
    for kind in [
        "gateway_token_created",
        "team_created",
        "team_invite_created",
        "team_member_joined",
    ] {
        assert!(all.contains(kind), "{kind} is not in the audit log");
    }
    for row in &rows {
        assert_clean("an audit row", row, &secrets);
    }

    // The types that hold a secret.
    let credential_jwt = format!("{:?}", Credential::new(SecretString::from(jwt.clone())));
    let credential_key = format!("{:?}", Credential::new(SecretString::from(LOCAL_KEY)));
    let created_token = format!("{created:?}");
    let created_invite = format!("{invited:?}");
    let settings = format!("{:?}", auth_settings(ISSUER, AuthMode::ApiKey).unwrap());
    for (what, text) in [
        ("Credential", &credential_jwt),
        ("Credential", &credential_key),
        ("CreatedToken", &created_token),
        ("CreatedInvite", &created_invite),
        ("AuthSettings", &settings),
    ] {
        assert_clean(&format!("the Debug of {what}"), text, &secrets);
    }
    // The secrets are hidden, not merely absent, and the rest is shown.
    for text in [&credential_jwt, &credential_key] {
        assert!(text.contains("REDACTED"), "{text}");
    }
    assert!(created_token.contains("REDACTED"), "{created_token}");
    assert!(created_invite.contains("REDACTED"), "{created_invite}");
    assert!(created_invite.contains("CreatedInvite"), "{created_invite}");
    assert!(settings.contains("ApiKey"), "{settings}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn logs_never_show_invite_codes(pool: PgPool) {
    bridge_log_records();
    let (logs, _guard) = capture_logs();
    let started = support::start_oidc(&pool).await;
    let alice =
        Principal::from(&support::user(&pool, "alice", UserRole::Member, UserStatus::Active).await);
    let bob =
        Principal::from(&support::user(&pool, "bob", UserRole::Member, UserStatus::Active).await);
    let carol =
        Principal::from(&support::user(&pool, "carol", UserRole::Member, UserStatus::Active).await);
    let teams = Teams::new(started.ctx.clone());
    let team = teams.create(&alice, "Crew").await.unwrap().id;

    // A valid code through all three methods, then the same code once it is used, a code of the
    // right shape nobody made, and a malformed one.
    let created = teams.create_invite(&alice, team, None).await.unwrap();
    let valid = created.code.expose_secret().to_owned();
    teams.inspect_invite(&bob, &created.code).await.unwrap();
    teams.redeem_invite(&bob, &created.code).await.unwrap();
    let (unknown, _) = generate_invite_code().unwrap();
    let malformed = SecretString::from(format!(
        "{INVITE_CODE_PREFIX}{}",
        "Zz9".repeat(11)[..32].to_owned()
    ));
    for code in [&created.code, &unknown, &malformed] {
        assert!(teams.inspect_invite(&carol, code).await.is_err());
        assert!(teams.redeem_invite(&carol, code).await.is_err());
    }
    let secrets = [
        ("valid code", valid),
        ("unknown code", unknown.expose_secret().to_owned()),
        ("malformed code", malformed.expose_secret().to_owned()),
    ];

    let output = logs.text();
    // The capture sees what the code and the database layer do: were it deaf, the checks below
    // would pass for nothing.
    for expected in ["create_invite", "redeem_invite", "sqlx::query"] {
        assert!(output.contains(expected), "the capture lacks {expected:?}");
    }
    for (what, secret) in &secrets {
        for piece in [secret.as_str(), &secret[INVITE_CODE_PREFIX.len()..]] {
            assert!(!output.contains(piece), "the logs show the {what}");
        }
    }
    // And the check itself can fail: a logged code is found.
    tracing::trace!(code = %secrets[0].1, "a mistake");
    assert!(logs.text().contains(&secrets[0].1));
}
