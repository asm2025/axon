//! The providers repository.

use axon_data::providers::{self, ProviderRow, ProviderSeed};
use sqlx::PgPool;

async fn upsert(pool: &PgPool, seeds: &[(&str, bool)]) {
    let seeds: Vec<ProviderSeed<'_>> = seeds
        .iter()
        .map(|&(id, experimental)| ProviderSeed { id, experimental })
        .collect();
    let mut tx = pool.begin().await.unwrap();
    providers::upsert_all(&mut tx, &seeds).await.unwrap();
    tx.commit().await.unwrap();
}

async fn list(pool: &PgPool) -> Vec<ProviderRow> {
    let mut connection = pool.acquire().await.unwrap();
    providers::list(&mut connection).await.unwrap()
}

async fn get(pool: &PgPool, id: &str) -> Option<ProviderRow> {
    let mut connection = pool.acquire().await.unwrap();
    providers::get(&mut connection, id).await.unwrap()
}

async fn set_enabled(pool: &PgPool, id: &str, enabled: bool) -> Option<(ProviderRow, bool)> {
    let mut tx = pool.begin().await.unwrap();
    let result = providers::set_enabled(&mut tx, id, enabled).await.unwrap();
    tx.commit().await.unwrap();
    result
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn upsert_all_starts_from_experimental_and_keeps_admin_choices(pool: PgPool) {
    upsert(&pool, &[("beta", true), ("alpha", false)]).await;

    let alpha = get(&pool, "alpha").await.unwrap();
    assert!(alpha.enabled);
    assert!(!alpha.experimental);
    assert_eq!(alpha.created_at, alpha.updated_at);
    let beta = get(&pool, "beta").await.unwrap();
    assert!(!beta.enabled, "experimental providers start turned off");
    assert!(beta.experimental);
    assert_eq!(list(&pool).await, vec![alpha.clone(), beta.clone()]);
    assert_eq!(get(&pool, "missing").await, None);

    let (disabled, changed) = set_enabled(&pool, "alpha", false).await.unwrap();
    assert!(changed);
    assert!(!disabled.enabled);
    assert!(disabled.updated_at > disabled.created_at);

    let (again, changed) = set_enabled(&pool, "alpha", false).await.unwrap();
    assert!(!changed, "setting the same value changes nothing");
    assert_eq!(again, disabled);
    assert_eq!(set_enabled(&pool, "missing", true).await, None);

    // A re-sync updates `experimental` and preserves what an admin chose for `enabled`.
    upsert(&pool, &[("alpha", true), ("beta", false), ("gamma", false)]).await;
    let alpha = get(&pool, "alpha").await.unwrap();
    assert!(!alpha.enabled, "admin change kept");
    assert!(alpha.experimental, "experimental updated");
    assert!(alpha.updated_at > disabled.updated_at);
    let beta = get(&pool, "beta").await.unwrap();
    assert!(!beta.enabled, "untouched enabled kept");
    assert!(!beta.experimental, "experimental updated");
    let gamma = get(&pool, "gamma").await.unwrap();
    assert!(gamma.enabled);
    assert!(!gamma.experimental);
    assert_eq!(
        list(&pool)
            .await
            .into_iter()
            .map(|provider| provider.id)
            .collect::<Vec<_>>(),
        ["alpha", "beta", "gamma"]
    );
}
