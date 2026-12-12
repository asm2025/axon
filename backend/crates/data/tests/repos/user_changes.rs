//! The `axon_user_changed` notifications and their listener.

use std::time::Duration;

use axon_core::{UserId, UserRole, UserStatus};
use axon_data::user_changes::{CHANNEL, UserChange, UserChanges};
use axon_data::users::{self, Profile};
use axon_data::{DataError, TOMBSTONE_USER_ID};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use time::OffsetDateTime;
use tokio::net::TcpListener;
use tokio::time::timeout;

use crate::support;

async fn receive(changes: &mut UserChanges) -> Result<UserChange, DataError> {
    timeout(Duration::from_secs(5), changes.next())
        .await
        .expect("no change within 5 s")
}

async fn expect_nothing(changes: &mut UserChanges) {
    let received = timeout(Duration::from_millis(500), changes.next()).await;
    assert!(received.is_err(), "received {received:?}");
}

async fn set_status(pool: &PgPool, id: UserId, status: UserStatus) {
    let mut tx = pool.begin().await.unwrap();
    users::set_status(&mut tx, id, status)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
}

/// Ends the backend of the listener of this test's database.
async fn terminate_listener(pool: &PgPool) {
    let terminated: Vec<bool> = sqlx::query_scalar(
        "SELECT pg_terminate_backend(pid) FROM pg_stat_activity
         WHERE datname = current_database() AND query LIKE 'LISTEN%'",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(terminated, [true]);
}

/// A pool of its own for a listener, so that changing where it connects touches nothing else.
async fn pool_for_the_listener(pool: &PgPool) -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn committed_changes_are_delivered(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let mut changes = UserChanges::listen(&pool).await.unwrap();

    set_status(&pool, ada.id, UserStatus::Disabled).await;
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(ada.id)
    );

    let mut tx = pool.begin().await.unwrap();
    users::set_role(&mut tx, ada.id, UserRole::Admin)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(ada.id)
    );

    let mut tx = pool.begin().await.unwrap();
    assert!(users::delete(&mut tx, ada.id).await.unwrap());
    tx.commit().await.unwrap();
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(ada.id)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn ensure_local_admin_notifies_only_on_a_change(pool: PgPool) {
    let mut changes = UserChanges::listen(&pool).await.unwrap();

    let local = support::local_admin(&pool).await;
    support::local_admin(&pool).await;
    expect_nothing(&mut changes).await;

    set_status(&pool, local.id, UserStatus::Disabled).await;
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(local.id)
    );
    support::local_admin(&pool).await;
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(local.id)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn rolled_back_changes_are_not(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let mut changes = UserChanges::listen(&pool).await.unwrap();

    let mut tx = pool.begin().await.unwrap();
    users::set_status(&mut tx, ada.id, UserStatus::Disabled)
        .await
        .unwrap();
    tx.rollback().await.unwrap();

    expect_nothing(&mut changes).await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn profile_updates_are_not_notified(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let mut changes = UserChanges::listen(&pool).await.unwrap();
    let profile = Profile {
        email: None,
        email_verified: false,
        display_name: "Ada".to_owned(),
    };

    let mut connection = pool.acquire().await.unwrap();
    users::update_profile(&mut connection, ada.id, &profile, OffsetDateTime::now_utc())
        .await
        .unwrap()
        .unwrap();

    expect_nothing(&mut changes).await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_payload_that_is_not_an_id_is_skipped(pool: PgPool) {
    let mut changes = UserChanges::listen(&pool).await.unwrap();

    for payload in ["not-a-uuid".to_owned(), TOMBSTONE_USER_ID.to_string()] {
        sqlx::query("SELECT pg_notify($1, $2)")
            .bind(CHANNEL)
            .bind(payload)
            .execute(&pool)
            .await
            .unwrap();
    }

    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(TOMBSTONE_USER_ID)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_dropped_connection_reports_reconnected(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let mut changes = UserChanges::listen(&pool).await.unwrap();

    terminate_listener(&pool).await;
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Reconnected
    );

    set_status(&pool, ada.id, UserStatus::Disabled).await;
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(ada.id)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_failed_reconnection_is_retried(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let options = pool.connect_options();
    let listening = pool_for_the_listener(&pool).await;
    let mut changes = UserChanges::listen(&listening).await.unwrap();

    listening.set_connect_options((*options).clone().database("axon_no_such_database"));
    terminate_listener(&pool).await;
    let error = receive(&mut changes).await.unwrap_err();
    assert!(matches!(error, DataError::Query(_)), "{error:?}");

    listening.set_connect_options((*options).clone());
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Reconnected
    );
    set_status(&pool, ada.id, UserStatus::Disabled).await;
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Changed(ada.id)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_abandoned_reconnection_is_still_reported(pool: PgPool) {
    let options = pool.connect_options();
    let listening = pool_for_the_listener(&pool).await;
    let mut changes = UserChanges::listen(&listening).await.unwrap();
    // A server that never answers, so that the reconnection is under way when `next` is dropped.
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = silent.local_addr().unwrap().port();

    listening.set_connect_options((*options).clone().host("127.0.0.1").port(port));
    terminate_listener(&pool).await;
    expect_nothing(&mut changes).await;

    listening.set_connect_options((*options).clone());
    assert_eq!(
        receive(&mut changes).await.unwrap(),
        UserChange::Reconnected
    );
}
