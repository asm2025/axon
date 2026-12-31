//! The full journey from a device sign-in to tokens and back out: the bootstrap admin signs in
//! against the in-process router and the test issuer, creates a gateway token, lists it, and signs
//! out.

use axon_api::testkit::TestOptions;
use axon_client::{ClientError, ClientKind, MemoryStore, OidcClient, Session};
use axon_core::wire::{CreateTokenRequest, UserRole, UserStatus};
use sqlx::PgPool;

use crate::support::{prepare_sign_in, serve};

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn device_sign_in_to_tokens(pool: PgPool) {
    let served = serve(
        pool,
        TestOptions {
            bootstrap_email: Some("admin@example.com".to_owned()),
            ..TestOptions::default()
        },
    )
    .await;
    prepare_sign_in(&served, "admin", Some("admin@example.com"));
    let oidc = OidcClient::discover(&served.client, ClientKind::Cli)
        .await
        .unwrap();
    let tokens = oidc
        .device(|code| {
            assert!(served.app.issuer.approve_device(&code.user_code, "admin"));
        })
        .await
        .unwrap();
    let session = Session::new(
        served.client.clone(),
        MemoryStore::default(),
        ClientKind::Cli,
    );
    session.sign_in_with_tokens(tokens).await.unwrap();

    let me = session.me().await.unwrap();
    assert_eq!(me.user.display_name, "admin");
    assert_eq!(me.user.email.as_deref(), Some("admin@example.com"));
    assert_eq!(me.user.role, UserRole::Admin);
    assert_eq!(me.user.status, UserStatus::Active);

    let created = session
        .create_token(&CreateTokenRequest {
            team_id: None,
            name: "laptop".to_owned(),
            expires_at: None,
        })
        .await
        .unwrap();
    let listed = session.tokens().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, created.token.id);
    assert_eq!(listed[0].name, "laptop");

    session.sign_out().await.unwrap();
    let error = session.me().await.unwrap_err();
    assert!(matches!(error, ClientError::NotSignedIn), "{error:?}");
}
