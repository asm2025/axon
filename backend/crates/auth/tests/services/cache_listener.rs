//! `spawn_listener`: the principal cache hears what any process changes.

use std::sync::Arc;
use std::time::Duration;

use axon_auth::testkit::auth_settings;
use axon_auth::{AuthContext, ListenerHandle, Principal, PrincipalCache, spawn_listener};
use axon_config::AuthMode;
use axon_core::{UserRole, UserStatus};
use axon_data::user_changes::UserChanges;
use axon_data::users::{self, UserRow};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tokio::time::{sleep, timeout};

use crate::support;

const LIMIT: Duration = Duration::from_secs(5);

fn context(pool: &PgPool) -> AuthContext {
    let settings = auth_settings("https://issuer.test", AuthMode::Oidc).unwrap();
    support::context(pool, settings)
}

/// The cache of one process.
fn cache(context: &AuthContext) -> Arc<PrincipalCache> {
    Arc::new(PrincipalCache::new(
        context.settings.principal_cache_ttl,
        Arc::clone(&context.clock),
    ))
}

/// Starts the listener of `cache`, which hears what commits from now on.
async fn listen(pool: &PgPool, cache: &Arc<PrincipalCache>) -> ListenerHandle {
    spawn_listener(UserChanges::listen(pool).await.unwrap(), Arc::clone(cache))
}

/// Caches the principal of `user`, as a request that loaded it would.
fn remember(cache: &PrincipalCache, user: &UserRow) {
    assert!(cache.insert(cache.ticket(), Principal::from(user)));
}

async fn eventually(mut holds: impl FnMut() -> bool) {
    timeout(LIMIT, async {
        while !holds() {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("not within 5 s");
}

async fn disable(pool: &PgPool, user: &UserRow) {
    let mut tx = pool.begin().await.unwrap();
    users::set_status(&mut tx, user.id, UserStatus::Disabled)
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

async fn close(pool: &PgPool) {
    timeout(LIMIT, pool.close())
        .await
        .expect("the listener holds its connection");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_status_change_in_one_process_evicts_in_another(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let context = context(&pool);
    let (first, second) = (cache(&context), cache(&context));
    let first_listener = listen(&pool, &first).await;
    let second_listener = listen(&pool, &second).await;
    remember(&first, &ada);
    remember(&second, &ada);
    assert!(first.get_by_subject(support::ISSUER, "ada").is_some());
    assert!(second.get_by_subject(support::ISSUER, "ada").is_some());

    disable(&pool, &ada).await;

    eventually(|| {
        first.get(ada.id).is_none()
            && first.get_by_subject(support::ISSUER, "ada").is_none()
            && second.get(ada.id).is_none()
            && second.get_by_subject(support::ISSUER, "ada").is_none()
    })
    .await;
    first_listener.stop().await;
    second_listener.stop().await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_deletion_evicts(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let context = context(&pool);
    let (first, second) = (cache(&context), cache(&context));
    let first_listener = listen(&pool, &first).await;
    let second_listener = listen(&pool, &second).await;
    remember(&first, &ada);
    remember(&second, &ada);
    assert!(first.get_by_subject(support::ISSUER, "ada").is_some());

    let mut tx = pool.begin().await.unwrap();
    users::delete(&mut tx, ada.id, context.clock.now())
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();

    eventually(|| {
        first.get(ada.id).is_none()
            && first.get_by_subject(support::ISSUER, "ada").is_none()
            && second.get(ada.id).is_none()
            && second.get_by_subject(support::ISSUER, "ada").is_none()
    })
    .await;
    first_listener.stop().await;
    second_listener.stop().await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_lost_connection_clears_the_cache(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let cache = cache(&context(&pool));
    let listener = listen(&pool, &cache).await;
    remember(&cache, &ada);

    terminate_listener(&pool).await;
    eventually(|| cache.is_empty()).await;

    remember(&cache, &ada);
    disable(&pool, &ada).await;
    eventually(|| cache.get(ada.id).is_none()).await;
    listener.stop().await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_failed_reconnection_clears_the_cache(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let options = pool.connect_options();
    // A pool of its own for the listener, so that changing where it connects touches nothing else.
    let listening = PgPoolOptions::new()
        .max_connections(2)
        .connect_with((*options).clone())
        .await
        .unwrap();
    let cache = cache(&context(&pool));
    let listener = listen(&listening, &cache).await;
    remember(&cache, &ada);

    // No reconnection can succeed, so only the error can have cleared the cache.
    listening.set_connect_options((*options).clone().database("axon_no_such_database"));
    terminate_listener(&pool).await;
    eventually(|| cache.is_empty()).await;

    // The task goes on after the error.
    listening.set_connect_options((*options).clone());
    remember(&cache, &ada);
    disable(&pool, &ada).await;
    eventually(|| cache.get(ada.id).is_none()).await;
    listener.stop().await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn stop_releases_the_connection(pool: PgPool) {
    let cache = cache(&context(&pool));
    let listener = listen(&pool, &cache).await;

    listener.stop().await;

    // The task owns its `UserChanges` and a share of the cache, so both are gone with it.
    assert_eq!(Arc::strong_count(&cache), 1);
    close(&pool).await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_watch_sees_the_listener_stop(pool: PgPool) {
    let cache = cache(&context(&pool));
    let listener = listen(&pool, &cache).await;
    let watch = listener.watch();
    assert!(watch.is_running());

    listener.stop().await;

    assert!(!watch.is_running());
    assert!(!watch.clone().is_running());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn dropping_the_handle_ends_the_task(pool: PgPool) {
    let cache = cache(&context(&pool));
    let listener = listen(&pool, &cache).await;

    drop(listener);

    // Before the pool closes, which would end the wait of a task that goes on.
    eventually(|| Arc::strong_count(&cache) == 1).await;
    close(&pool).await;
}
