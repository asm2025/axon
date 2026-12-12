//! `connect` and create-if-missing. These tests are about databases that do not exist yet, so they
//! create and drop their own instead of using `#[sqlx::test]`.

#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::env;
use std::error::Error;
use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use axon_config::DatabaseSettings;
use axon_data::{DataError, connect, migrate};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use secrecy::SecretString;
use sqlx::{AssertSqlSafe, Connection, PgConnection};
use tokio::net::TcpListener;
use url::Url;
use uuid::Uuid;

/// The server the tests run against. No message here repeats it: it holds the password.
fn server_url() -> Url {
    let Ok(text) = env::var("DATABASE_URL") else {
        panic!("set the DATABASE_URL variable to a Postgres server");
    };
    Url::parse(&text).expect("DATABASE_URL is not a URL")
}

/// Settings for `database` on that server, with the credentials moved into the secrets, as the
/// configuration wants them.
fn settings_for(database: &str) -> DatabaseSettings {
    let decode = |text: &str| -> SecretString {
        percent_decode_str(text)
            .decode_utf8()
            .expect("the credentials of DATABASE_URL are not UTF-8")
            .into_owned()
            .into()
    };
    let mut url = server_url();
    let username = decode(url.username());
    let password = decode(url.password().unwrap_or_default());
    url.set_username("").unwrap();
    url.set_password(None).unwrap();
    url.set_path(&utf8_percent_encode(database, NON_ALPHANUMERIC).to_string());
    DatabaseSettings {
        url,
        username,
        password,
        max_connections: NonZeroU32::new(2).unwrap(),
        acquire_timeout: Duration::from_secs(5),
    }
}

/// A connection to the database `DATABASE_URL` names, for what a test does around `connect`.
async fn admin() -> PgConnection {
    PgConnection::connect(server_url().as_str()).await.unwrap()
}

/// Runs a statement that takes an identifier or a literal no parameter can stand for.
async fn run(sql: String) {
    sqlx::raw_sql(AssertSqlSafe(sql))
        .execute(&mut admin().await)
        .await
        .unwrap();
}

fn quoted(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}

/// `FORCE`, so a pool that is still open cannot make the drop fail.
async fn drop_database(name: &str) {
    run(format!(
        "DROP DATABASE IF EXISTS {} WITH (FORCE)",
        quoted(name)
    ))
    .await;
}

fn unique_name(prefix: &str) -> String {
    format!("{prefix}{}", Uuid::now_v7().simple())
}

#[tokio::test]
async fn creates_a_missing_database_and_migrates_it() {
    let name = unique_name("axon_pool_");

    // Nothing here panics before the database is dropped.
    let outcome: Result<i64, Box<dyn Error>> = async {
        let pool = connect(&settings_for(&name)).await?;
        migrate(&pool).await?;
        let users = sqlx::query_scalar("SELECT count(*) FROM users")
            .fetch_one(&pool)
            .await?;
        migrate(&pool).await?;
        pool.close().await;
        Ok(users)
    }
    .await;
    drop_database(&name).await;

    assert_eq!(outcome.unwrap(), 1, "only the tombstone user");
}

#[tokio::test]
async fn transactions_are_read_committed_whatever_the_server_says() {
    let name = unique_name("axon_isolation_");
    run(format!("CREATE DATABASE {}", quoted(&name))).await;
    run(format!(
        "ALTER DATABASE {} SET default_transaction_isolation = 'repeatable read'",
        quoted(&name)
    ))
    .await;

    let outcome: Result<String, Box<dyn Error>> = async {
        let pool = connect(&settings_for(&name)).await?;
        let isolation = sqlx::query_scalar("SHOW default_transaction_isolation")
            .fetch_one(&pool)
            .await?;
        pool.close().await;
        Ok(isolation)
    }
    .await;
    drop_database(&name).await;

    assert_eq!(outcome.unwrap(), "read committed");
}

#[tokio::test]
async fn creates_a_database_whose_name_needs_quoting() {
    for prefix in ["axon-", "axon \"q\" "] {
        let name = unique_name(prefix);

        let outcome: Result<(String, i64), Box<dyn Error>> = async {
            let pool = connect(&settings_for(&name)).await?;
            let current = sqlx::query_scalar("SELECT current_database()::text")
                .fetch_one(&pool)
                .await?;
            pool.close().await;
            let listed = sqlx::query_scalar("SELECT count(*) FROM pg_database WHERE datname = $1")
                .bind(&name)
                .fetch_one(&mut admin().await)
                .await?;
            Ok((current, listed))
        }
        .await;
        drop_database(&name).await;
        let (current, listed) = outcome.unwrap();

        assert_eq!(current, name);
        assert_eq!(listed, 1, "{name}");
    }
}

#[tokio::test]
async fn concurrent_creates_both_succeed() {
    let name = unique_name("axon_race_");
    let settings = settings_for(&name);

    let (first, second) = tokio::join!(connect(&settings), connect(&settings));
    let outcomes = [first, second];
    for pool in outcomes.iter().flatten() {
        pool.close().await;
    }
    drop_database(&name).await;

    for outcome in outcomes {
        outcome.unwrap();
    }
}

#[tokio::test]
async fn a_role_without_createdb_gets_the_error() {
    let role = unique_name("axon_nocreate_");
    let password = Uuid::now_v7().simple().to_string();
    let database = unique_name("axon_denied_");
    run(format!(
        "CREATE ROLE {} LOGIN PASSWORD '{password}'",
        quoted(&role)
    ))
    .await;
    let mut settings = settings_for(&database);
    settings.username = role.clone().into();
    settings.password = password.into();

    let result = connect(&settings).await;
    // Should `connect` wrongly succeed, its database goes before the role.
    if let Ok(pool) = &result {
        pool.close().await;
    }
    drop_database(&database).await;
    run(format!("DROP ROLE {}", quoted(&role))).await;

    let Err(error @ DataError::CreateDatabase { .. }) = result else {
        panic!("expected `CreateDatabase`, got {:?}", result.err());
    };
    let text = error.to_string();
    assert!(text.contains(&database), "{text}");
    assert!(text.contains("CREATEDB"), "{text}");
}

#[tokio::test]
async fn connect_errors_never_show_the_password() {
    let password = unique_name("hunter2-");
    let mut settings = settings_for("postgres");
    settings.password = password.clone().into();

    let Err(error) = connect(&settings).await else {
        panic!("the server accepted a wrong password: it must not use `trust`");
    };

    let mut texts = vec![error.to_string(), format!("{error:?}")];
    let mut source = error.source();
    while let Some(cause) = source {
        texts.push(cause.to_string());
        texts.push(format!("{cause:?}"));
        source = cause.source();
    }
    assert!(texts.iter().all(|text| !text.contains(&password)));
    assert!(
        matches!(&error, DataError::Connect(cause) if cause.code() == Some("28P01")),
        "{error:?}"
    );
    // Trying again with the same password cannot help.
    assert!(!error.is_unavailable(), "{error:?}");
}

#[tokio::test]
async fn a_url_without_a_database_is_refused() {
    for path in ["", "/"] {
        let mut settings = settings_for("unused");
        settings.url.set_path(path);

        let result = connect(&settings).await;

        assert!(
            matches!(result, Err(DataError::NoDatabaseName)),
            "path {path:?}"
        );
    }
}

/// Settings that point at a port of this machine.
fn settings_at_port(port: u16) -> DatabaseSettings {
    let mut settings = settings_for("axon");
    settings.url.set_host(Some("127.0.0.1")).unwrap();
    settings.url.set_port(Some(port)).unwrap();
    settings
}

#[tokio::test]
async fn an_unreachable_server_is_unavailable() {
    let result = connect(&settings_at_port(1)).await;

    let Err(error) = result else {
        panic!("something answers on port 1");
    };
    assert!(error.is_unavailable(), "{error:?}");
}

#[tokio::test]
async fn a_silent_server_times_out() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut settings = settings_at_port(listener.local_addr().unwrap().port());
    settings.acquire_timeout = Duration::from_secs(1);
    let server = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((socket, _)) = listener.accept().await {
            held.push(socket);
        }
    });

    let started = Instant::now();
    let result = connect(&settings).await;
    let elapsed = started.elapsed();
    server.abort();

    let Err(error) = result else {
        panic!("a silent server cannot be connected to");
    };
    assert!(matches!(error, DataError::ConnectTimeout), "{error:?}");
    assert!(error.is_unavailable());
    assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");
}
