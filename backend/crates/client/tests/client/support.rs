//! What the client tests share: a `TestApp` served on a loopback socket, the client and sessions
//! over it, and the sign-in helpers.

use std::future::Future;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use axon_api::testkit::{TestApp, TestOptions};
use axon_client::{AxonClient, ClientError, ClientKind, MemoryStore, OidcClient, Session};
use axon_http::Url;
use axon_http::testkit::test_options;
use secrecy::SecretString;
use serde_json::json;
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::task::JoinHandle;

/// How long [`until`] waits for a call to finish, and how often it asks.
const UNTIL_TIMEOUT: Duration = Duration::from_secs(2);
const UNTIL_STEP: Duration = Duration::from_millis(20);

/// A running `TestApp` served on a loopback port, with the client that talks to it.
pub struct Served {
    pub app: TestApp,
    pub client: AxonClient,
    task: JoinHandle<()>,
}

impl Drop for Served {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Serves the router of a `TestApp` over `pool` on `127.0.0.1:0`, and builds a client for it.
pub async fn serve(pool: PgPool, options: TestOptions) -> Served {
    let app = TestApp::start(pool, options).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app.router.clone();
    let task = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    let base = Url::parse(&format!("http://{addr}")).unwrap();
    let client = AxonClient::new(base, &test_options()).unwrap();
    Served { app, client, task }
}

/// Sets the app's clock to the wall clock and sets the issuer's userinfo for `subject`, so a
/// sign-in through the device flow provisions or updates the user with this profile. Every test
/// that signs in calls it first.
pub fn prepare_sign_in(served: &Served, subject: &str, email: Option<&str>) {
    served.app.clock.set(OffsetDateTime::now_utc());
    let mut claims = json!({ "sub": subject, "name": subject });
    if let Some(email) = email {
        claims["email"] = json!(email);
        claims["email_verified"] = json!(true);
    }
    served.app.issuer.set_userinfo(subject, claims);
}

/// Signs a session in for `subject` through the device flow. The poll waits the issuer's 1 s
/// interval for real.
pub async fn signed_in(
    served: &Served,
    subject: &str,
    email: Option<&str>,
) -> Session<MemoryStore> {
    prepare_sign_in(served, subject, email);
    let oidc = OidcClient::discover(&served.client, ClientKind::Cli)
        .await
        .unwrap();
    let tokens = oidc
        .device(|code| {
            assert!(served.app.issuer.approve_device(&code.user_code, subject));
        })
        .await
        .unwrap();
    let session = Session::new(
        served.client.clone(),
        MemoryStore::default(),
        ClientKind::Cli,
    );
    session.sign_in_with_tokens(tokens).await.unwrap();
    session
}

/// A session over the local key of an app in `api_key` mode.
pub async fn api_key_session(served: &Served) -> Session<MemoryStore> {
    let key = served.app.local_key().unwrap().to_owned();
    let session = Session::new(
        served.client.clone(),
        MemoryStore::default(),
        ClientKind::Cli,
    );
    session
        .sign_in_with_api_key(SecretString::from(key))
        .await
        .unwrap();
    session
}

/// Repeats `call` every 20 ms until `done` holds, for up to 2 s, and returns the last result.
#[expect(
    clippy::result_large_err,
    reason = "ClientError::Api carries the full problem document the API answered with"
)]
pub async fn until<T, F, Fut>(
    mut call: F,
    done: impl Fn(&Result<T, ClientError>) -> bool,
) -> Result<T, ClientError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, ClientError>>,
{
    let started = Instant::now();
    loop {
        let result = call().await;
        if done(&result) || started.elapsed() >= UNTIL_TIMEOUT {
            return result;
        }
        tokio::time::sleep(UNTIL_STEP).await;
    }
}
