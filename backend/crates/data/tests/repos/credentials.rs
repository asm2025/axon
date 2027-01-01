//! The provider credentials repository.

use std::collections::BTreeMap;

use axon_core::{
    KeyStatus, OwnerId, ProviderCredentialId, SystemIdGenerator, UserId, UserRole, UserStatus,
};
use axon_data::credentials::{
    self, CheckResult, CredentialPatch, CredentialRow, NewCredential, SealedCredentialRow,
    UpdateOutcome,
};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::support;

fn id(n: u128) -> ProviderCredentialId {
    ProviderCredentialId::from_uuid(Uuid::from_u128(n))
}

fn generated_id() -> ProviderCredentialId {
    ProviderCredentialId::generate(&SystemIdGenerator)
}

fn at(second: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_800_000_000 + second).unwrap()
}

fn config(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|&(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
}

async fn provider(pool: &PgPool, id: &str) {
    sqlx::query("INSERT INTO providers (id, enabled, experimental) VALUES ($1, true, false)")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
}

#[expect(
    clippy::too_many_arguments,
    reason = "a test fixture spelling out every field of a key"
)]
async fn insert_key(
    pool: &PgPool,
    id: ProviderCredentialId,
    owner: OwnerId,
    provider_id: &str,
    label: &str,
    secret: Option<&[u8]>,
    config: &BTreeMap<String, String>,
    hint: Option<&str>,
    actor: UserId,
) -> CredentialRow {
    let new = NewCredential {
        id,
        owner_id: owner,
        provider_id,
        label,
        secret,
        config,
        settings: &axon_core::gateway::KeySettings::default(),
        hint,
        status: KeyStatus::Unchecked,
        checked_at: None,
        notice_accepted_at: None,
        actor,
    };
    let mut tx = pool.begin().await.unwrap();
    let row = credentials::insert(&mut tx, &new).await.unwrap();
    tx.commit().await.unwrap();
    row
}

async fn set_created_at(pool: &PgPool, id: ProviderCredentialId, created_at: OffsetDateTime) {
    sqlx::query("UPDATE provider_credentials SET created_at = $2 WHERE id = $1")
        .bind(id.as_uuid())
        .bind(created_at)
        .execute(pool)
        .await
        .unwrap();
}

async fn get(pool: &PgPool, owner: OwnerId, id: ProviderCredentialId) -> Option<CredentialRow> {
    let mut connection = pool.acquire().await.unwrap();
    credentials::get_for_owner(&mut connection, owner, id)
        .await
        .unwrap()
}

async fn get_sealed(
    pool: &PgPool,
    owner: OwnerId,
    id: ProviderCredentialId,
) -> Option<SealedCredentialRow> {
    let mut connection = pool.acquire().await.unwrap();
    credentials::get_sealed_for_owner(&mut connection, owner, id)
        .await
        .unwrap()
}

async fn list(pool: &PgPool, owner: OwnerId) -> Vec<CredentialRow> {
    let mut connection = pool.acquire().await.unwrap();
    credentials::list_for_owner(&mut connection, owner)
        .await
        .unwrap()
}

fn patch<'a>(actor: UserId) -> CredentialPatch<'a> {
    CredentialPatch {
        label: None,
        is_default: None,
        config: None,
        settings: None,
        secret: None,
        hint: None,
        status: None,
        checked_at: None,
        rotated_at: None,
        expected_revision: None,
        actor,
    }
}

async fn update(
    pool: &PgPool,
    owner: OwnerId,
    id: ProviderCredentialId,
    patch: &CredentialPatch<'_>,
) -> UpdateOutcome {
    let mut tx = pool.begin().await.unwrap();
    let outcome = credentials::update(&mut tx, owner, id, patch)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    outcome
}

#[expect(
    clippy::too_many_arguments,
    reason = "the repository function takes each field it writes"
)]
async fn rotate(
    pool: &PgPool,
    owner: OwnerId,
    id: ProviderCredentialId,
    expected_revision: i64,
    secret: &[u8],
    hint: Option<&str>,
    status: KeyStatus,
    checked_at: Option<OffsetDateTime>,
    rotated_at: OffsetDateTime,
    actor: UserId,
) -> UpdateOutcome {
    let mut tx = pool.begin().await.unwrap();
    let outcome = credentials::rotate(
        &mut tx,
        owner,
        id,
        expected_revision,
        secret,
        hint,
        status,
        checked_at,
        rotated_at,
        actor,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    outcome
}

async fn set_status(
    pool: &PgPool,
    owner: OwnerId,
    id: ProviderCredentialId,
    expected_revision: i64,
    status: KeyStatus,
    checked_at: OffsetDateTime,
    actor: UserId,
) -> UpdateOutcome {
    let mut tx = pool.begin().await.unwrap();
    let check = CheckResult {
        expected_revision,
        previous_checked_at: None,
        status,
        checked_at,
    };
    let outcome = credentials::set_status(&mut tx, owner, id, &check, actor)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    outcome
}

async fn delete(pool: &PgPool, owner: OwnerId, id: ProviderCredentialId) -> Option<CredentialRow> {
    let mut tx = pool.begin().await.unwrap();
    let row = credentials::delete_and_promote_default(&mut tx, owner, id)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    row
}

fn updated(outcome: UpdateOutcome) -> CredentialRow {
    match outcome {
        UpdateOutcome::Updated(row) => Some(row),
        UpdateOutcome::NotFound | UpdateOutcome::RevisionMoved => None,
    }
    .expect("the write updates a row")
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn insert_sets_first_key_default_and_later_keys_not(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = support::user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    for provider_id in ["groq", "gemini"] {
        provider(&pool, provider_id).await;
    }
    let owner = OwnerId::from(ada.id);
    let other = OwnerId::from(bob.id);
    let cfg = config(&[("base_url", "https://api.test")]);
    let secret = [0x11; 32];

    let first = insert_key(
        &pool,
        generated_id(),
        owner,
        "groq",
        "first",
        Some(&secret),
        &cfg,
        Some("sk-a...wxyz"),
        ada.id,
    )
    .await;
    assert!(first.is_default);
    assert_eq!(first.revision, 1);
    assert!(first.has_secret);
    assert_eq!(first.owner_id, owner);
    assert_eq!(first.provider_id, "groq");
    assert_eq!(first.label, "first");
    assert_eq!(first.config, cfg);
    assert_eq!(first.hint.as_deref(), Some("sk-a...wxyz"));
    assert_eq!(first.status, KeyStatus::Unchecked);
    assert_eq!(first.checked_at, None);
    assert_eq!(first.rotated_at, None);
    assert_eq!(first.notice_accepted_at, None);
    assert_eq!(first.route_names, Vec::<String>::new());
    assert_eq!(first.created_by, ada.id);
    assert_eq!(first.updated_by, ada.id);
    assert_eq!(first.created_at, first.updated_at);

    let empty = BTreeMap::new();
    let second = insert_key(
        &pool,
        generated_id(),
        owner,
        "groq",
        "keyless",
        None,
        &empty,
        None,
        ada.id,
    )
    .await;
    assert!(!second.is_default);
    assert!(!second.has_secret);
    assert_eq!(second.hint, None);

    // Another owner and another provider each start with their own default.
    let bob_first = insert_key(
        &pool,
        generated_id(),
        other,
        "groq",
        "bob's",
        None,
        &empty,
        None,
        bob.id,
    )
    .await;
    assert!(bob_first.is_default);
    let gemini = insert_key(
        &pool,
        generated_id(),
        owner,
        "gemini",
        "gemini",
        None,
        &empty,
        None,
        ada.id,
    )
    .await;
    assert!(gemini.is_default);

    assert_eq!(get(&pool, owner, first.id).await, Some(first.clone()));
    assert_eq!(get(&pool, other, first.id).await, None);
    assert_eq!(get(&pool, owner, generated_id()).await, None);

    let sealed = get_sealed(&pool, owner, first.id).await.unwrap();
    assert_eq!(sealed.row, first);
    assert_eq!(sealed.secret.as_deref(), Some(secret.as_slice()));
    assert_eq!(get_sealed(&pool, other, first.id).await, None);
    let keyless = get_sealed(&pool, owner, second.id).await.unwrap();
    assert_eq!(keyless.row, second);
    assert_eq!(keyless.secret, None);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn list_for_owner_isolates_owners_and_orders(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = support::user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    for provider_id in ["alpha", "beta"] {
        provider(&pool, provider_id).await;
    }
    let owner = OwnerId::from(ada.id);
    let other = OwnerId::from(bob.id);
    let empty = BTreeMap::new();

    let default_alpha = insert_key(
        &pool,
        id(5),
        owner,
        "alpha",
        "default",
        None,
        &empty,
        None,
        ada.id,
    )
    .await;
    set_created_at(&pool, default_alpha.id, at(30)).await;
    for (key_id, label, created) in [
        (id(2), "old", at(10)),
        (id(3), "tie low", at(20)),
        (id(4), "tie high", at(20)),
    ] {
        let row = insert_key(
            &pool, key_id, owner, "alpha", label, None, &empty, None, ada.id,
        )
        .await;
        assert!(!row.is_default);
        set_created_at(&pool, row.id, created).await;
    }
    let beta = insert_key(
        &pool,
        id(1),
        owner,
        "beta",
        "beta",
        None,
        &empty,
        None,
        ada.id,
    )
    .await;
    assert!(beta.is_default);
    set_created_at(&pool, beta.id, at(1)).await;
    let bob_key = insert_key(
        &pool,
        id(6),
        other,
        "alpha",
        "bob",
        None,
        &empty,
        None,
        bob.id,
    )
    .await;
    assert!(bob_key.is_default);

    let ordered: Vec<_> = list(&pool, owner)
        .await
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ordered, [id(5), id(2), id(3), id(4), id(1)]);
    assert_eq!(
        list(&pool, other)
            .await
            .into_iter()
            .map(|row| row.id)
            .collect::<Vec<_>>(),
        [id(6)]
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn update_promotes_default_and_keeps_revision_for_other_fields(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    provider(&pool, "groq").await;
    let owner = OwnerId::from(ada.id);
    let empty = BTreeMap::new();

    let first = insert_key(
        &pool,
        generated_id(),
        owner,
        "groq",
        "one",
        None,
        &empty,
        None,
        ada.id,
    )
    .await;
    assert!(first.is_default);
    let second = insert_key(
        &pool,
        generated_id(),
        owner,
        "groq",
        "two",
        None,
        &empty,
        None,
        ada.id,
    )
    .await;
    assert!(!second.is_default);

    let mut promote = patch(ada.id);
    promote.label = Some("renamed");
    promote.is_default = Some(true);
    let promoted = updated(update(&pool, owner, second.id, &promote).await);
    assert_eq!(promoted.label, "renamed");
    assert!(promoted.is_default);
    assert_eq!(promoted.revision, 1, "label and default keep the revision");
    assert_eq!(promoted.updated_by, ada.id);
    assert!(promoted.updated_at >= second.updated_at);

    let old_default = get(&pool, owner, first.id).await.unwrap();
    assert!(!old_default.is_default);
    assert_eq!(old_default.revision, 1);

    let mut status = patch(ada.id);
    status.status = Some(KeyStatus::Valid);
    status.checked_at = Some(Some(at(10)));
    let checked = updated(update(&pool, owner, second.id, &status).await);
    assert_eq!(checked.status, KeyStatus::Valid);
    assert_eq!(checked.checked_at, Some(at(10)));
    assert_eq!(checked.revision, 1, "status keeps the revision");
    assert_eq!(checked.label, "renamed");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn update_with_is_default_keeps_the_default_on_unknown_id_or_old_revision(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    provider(&pool, "groq").await;
    let owner = OwnerId::from(ada.id);
    let empty = BTreeMap::new();

    let first = insert_key(
        &pool,
        generated_id(),
        owner,
        "groq",
        "one",
        None,
        &empty,
        None,
        ada.id,
    )
    .await;
    let second = insert_key(
        &pool,
        generated_id(),
        owner,
        "groq",
        "two",
        None,
        &empty,
        None,
        ada.id,
    )
    .await;
    assert!(first.is_default);

    let mut stale = patch(ada.id);
    stale.is_default = Some(true);
    stale.expected_revision = Some(2);
    assert_eq!(
        update(&pool, owner, second.id, &stale).await,
        UpdateOutcome::RevisionMoved
    );
    assert!(
        get(&pool, owner, first.id).await.unwrap().is_default,
        "an old revision leaves the old default"
    );
    assert!(!get(&pool, owner, second.id).await.unwrap().is_default);

    let mut unknown = patch(ada.id);
    unknown.is_default = Some(true);
    assert_eq!(
        update(&pool, owner, generated_id(), &unknown).await,
        UpdateOutcome::NotFound
    );
    assert!(get(&pool, owner, first.id).await.unwrap().is_default);
    assert!(!get(&pool, owner, second.id).await.unwrap().is_default);

    let mut promote = patch(ada.id);
    promote.is_default = Some(true);
    promote.expected_revision = Some(1);
    let promoted = updated(update(&pool, owner, second.id, &promote).await);
    assert!(promoted.is_default);
    assert!(!get(&pool, owner, first.id).await.unwrap().is_default);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn writes_with_an_old_revision_return_revision_moved_and_change_nothing(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    provider(&pool, "groq").await;
    let owner = OwnerId::from(ada.id);
    let first_config = config(&[("base_url", "https://old.test")]);
    let second_config = config(&[("base_url", "https://new.test")]);
    let third_config = config(&[("base_url", "https://third.test")]);
    let old_secret = [0x11; 32];
    let new_secret = [0x22; 32];

    let key = insert_key(
        &pool,
        generated_id(),
        owner,
        "groq",
        "one",
        Some(&old_secret),
        &first_config,
        Some("old-hint"),
        ada.id,
    )
    .await;
    let mut bump = patch(ada.id);
    bump.config = Some(&second_config);
    bump.expected_revision = Some(1);
    let bumped = updated(update(&pool, owner, key.id, &bump).await);
    assert_eq!(bumped.revision, 2);
    assert_eq!(bumped.config, second_config);

    let before = get(&pool, owner, key.id).await.unwrap();
    let mut stale = patch(ada.id);
    stale.label = Some("changed");
    stale.config = Some(&third_config);
    stale.secret = Some(&new_secret);
    stale.hint = Some(Some("new-hint"));
    stale.status = Some(KeyStatus::Valid);
    stale.checked_at = Some(Some(at(10)));
    stale.rotated_at = Some(at(10));
    stale.expected_revision = Some(1);
    assert_eq!(
        update(&pool, owner, key.id, &stale).await,
        UpdateOutcome::RevisionMoved
    );
    assert_eq!(
        rotate(
            &pool,
            owner,
            key.id,
            1,
            &new_secret,
            Some("new-hint"),
            KeyStatus::Valid,
            Some(at(10)),
            at(10),
            ada.id,
        )
        .await,
        UpdateOutcome::RevisionMoved
    );
    assert_eq!(
        set_status(&pool, owner, key.id, 1, KeyStatus::Valid, at(10), ada.id,).await,
        UpdateOutcome::RevisionMoved
    );

    let after = get(&pool, owner, key.id).await.unwrap();
    assert_eq!(after, before);
    let sealed = get_sealed(&pool, owner, key.id).await.unwrap();
    assert_eq!(sealed.secret.as_deref(), Some(old_secret.as_slice()));

    let missing = generated_id();
    let mut label = patch(ada.id);
    label.label = Some("changed");
    assert_eq!(
        update(&pool, owner, missing, &label).await,
        UpdateOutcome::NotFound
    );
    assert_eq!(
        rotate(
            &pool,
            owner,
            missing,
            1,
            &new_secret,
            None,
            KeyStatus::Valid,
            None,
            at(10),
            ada.id,
        )
        .await,
        UpdateOutcome::NotFound
    );
    assert_eq!(
        set_status(&pool, owner, missing, 1, KeyStatus::Valid, at(10), ada.id).await,
        UpdateOutcome::NotFound
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn revision_rises_for_secret_or_config_and_stays_otherwise(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = support::user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    provider(&pool, "groq").await;
    let owner = OwnerId::from(ada.id);
    let first_config = config(&[("base_url", "https://one.test")]);
    let second_config = config(&[("base_url", "https://two.test")]);
    let first_secret = [0x11; 32];
    let second_secret = [0x22; 32];
    let rotated_secret = [0x33; 32];
    let rewrapped_secret = [0x44; 32];

    let key = insert_key(
        &pool,
        generated_id(),
        owner,
        "groq",
        "one",
        Some(&first_secret),
        &first_config,
        Some("initial-hint"),
        ada.id,
    )
    .await;
    assert_eq!(key.revision, 1);

    let mut label = patch(ada.id);
    label.label = Some("renamed");
    let renamed = updated(update(&pool, owner, key.id, &label).await);
    assert_eq!(renamed.revision, 1);
    assert_eq!(renamed.label, "renamed");

    let mut status = patch(ada.id);
    status.status = Some(KeyStatus::Valid);
    status.checked_at = Some(Some(at(10)));
    let checked = updated(update(&pool, owner, key.id, &status).await);
    assert_eq!(checked.revision, 1);
    assert_eq!(checked.status, KeyStatus::Valid);
    assert_eq!(checked.checked_at, Some(at(10)));

    let failed = updated(
        set_status(
            &pool,
            owner,
            key.id,
            1,
            KeyStatus::AuthFailed,
            at(20),
            ada.id,
        )
        .await,
    );
    assert_eq!(failed.revision, 1);
    assert_eq!(failed.status, KeyStatus::AuthFailed);
    assert_eq!(failed.checked_at, Some(at(20)));

    // Promoting another key changes the default without moving either revision.
    let empty = BTreeMap::new();
    let second = insert_key(
        &pool,
        generated_id(),
        owner,
        "groq",
        "two",
        None,
        &empty,
        None,
        ada.id,
    )
    .await;
    let mut promote = patch(ada.id);
    promote.is_default = Some(true);
    let promoted = updated(update(&pool, owner, second.id, &promote).await);
    assert_eq!(promoted.revision, 1);
    assert_eq!(get(&pool, owner, key.id).await.unwrap().revision, 1);

    let mut change_config = patch(ada.id);
    change_config.config = Some(&second_config);
    change_config.expected_revision = Some(1);
    let reconfigured = updated(update(&pool, owner, key.id, &change_config).await);
    assert_eq!(reconfigured.revision, 2);
    assert_eq!(reconfigured.config, second_config);

    let mut change_secret = patch(ada.id);
    change_secret.secret = Some(&second_secret);
    change_secret.hint = Some(Some("second-hint"));
    change_secret.rotated_at = Some(at(30));
    change_secret.expected_revision = Some(2);
    let rotated = updated(update(&pool, owner, key.id, &change_secret).await);
    assert_eq!(rotated.revision, 3);
    assert_eq!(rotated.hint.as_deref(), Some("second-hint"));
    assert_eq!(rotated.rotated_at, Some(at(30)));
    assert_eq!(
        get_sealed(&pool, owner, key.id)
            .await
            .unwrap()
            .secret
            .as_deref(),
        Some(second_secret.as_slice())
    );

    // Clearing the hint keeps the revision.
    let mut clear_hint = patch(ada.id);
    clear_hint.hint = Some(None);
    let cleared = updated(update(&pool, owner, key.id, &clear_hint).await);
    assert_eq!(cleared.revision, 3);
    assert_eq!(cleared.hint, None);

    // A re-wrap leaves the revision and the audit-visible times alone.
    let before = get(&pool, owner, key.id).await.unwrap();
    let mut connection = pool.acquire().await.unwrap();
    assert!(
        credentials::compare_and_swap_secret(
            &mut connection,
            key.id,
            &second_secret,
            &rewrapped_secret,
        )
        .await
        .unwrap()
    );
    drop(connection);
    let after = get(&pool, owner, key.id).await.unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.updated_at, before.updated_at);
    assert_eq!(after.updated_by, before.updated_by);
    assert_eq!(after.rotated_at, before.rotated_at);
    assert_eq!(
        get_sealed(&pool, owner, key.id)
            .await
            .unwrap()
            .secret
            .as_deref(),
        Some(rewrapped_secret.as_slice())
    );

    let rotated = updated(
        rotate(
            &pool,
            owner,
            key.id,
            3,
            &rotated_secret,
            Some("third-hint"),
            KeyStatus::Valid,
            Some(at(40)),
            at(40),
            ada.id,
        )
        .await,
    );
    assert_eq!(rotated.revision, 4);
    assert_eq!(rotated.status, KeyStatus::Valid);
    assert_eq!(rotated.checked_at, Some(at(40)));
    assert_eq!(rotated.rotated_at, Some(at(40)));
    assert_eq!(rotated.hint.as_deref(), Some("third-hint"));
    assert_eq!(
        get_sealed(&pool, owner, key.id)
            .await
            .unwrap()
            .secret
            .as_deref(),
        Some(rotated_secret.as_slice())
    );

    let failed = updated(
        set_status(
            &pool,
            owner,
            key.id,
            4,
            KeyStatus::AuthFailed,
            at(50),
            bob.id,
        )
        .await,
    );
    assert_eq!(failed.revision, 4);
    assert_eq!(failed.status, KeyStatus::AuthFailed);
    assert_eq!(failed.checked_at, Some(at(50)));
    assert_eq!(failed.created_by, ada.id);
    assert_eq!(failed.updated_by, bob.id);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn set_status_keeps_the_check_that_started_last(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let owner = OwnerId::from(ada.id);
    provider(&pool, "groq").await;
    let id = generated_id();
    insert_key(
        &pool,
        id,
        owner,
        "groq",
        "key",
        None,
        &BTreeMap::new(),
        None,
        ada.id,
    )
    .await;
    let write = async |previous: Option<i64>, started: i64, status: KeyStatus| {
        let check = CheckResult {
            expected_revision: 1,
            previous_checked_at: previous.map(at),
            status,
            checked_at: at(started),
        };
        let mut tx = pool.begin().await.unwrap();
        let outcome = credentials::set_status(&mut tx, owner, id, &check, ada.id)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        outcome
    };

    // An older check that ends first does not hold back a newer one that read the same key.
    updated(write(None, 10, KeyStatus::AuthFailed).await);
    updated(write(None, 20, KeyStatus::Valid).await);
    // An older one that ends later is refused.
    assert_eq!(
        write(None, 15, KeyStatus::AuthFailed).await,
        UpdateOutcome::RevisionMoved
    );
    let row = get(&pool, owner, id).await.unwrap();
    assert_eq!(row.status, KeyStatus::Valid);
    assert_eq!(row.checked_at, Some(at(20)));
    // A stored time ahead of this clock, unchanged since it was read, does not block the write.
    let row = updated(write(Some(20), 12, KeyStatus::Unchecked).await);
    assert_eq!(row.status, KeyStatus::Unchecked);
    assert_eq!(row.checked_at, Some(at(12)));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn delete_and_promote_default_promotes_the_oldest_remaining_key(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    provider(&pool, "groq").await;
    let owner = OwnerId::from(ada.id);
    let empty = BTreeMap::new();

    let first = insert_key(
        &pool,
        generated_id(),
        owner,
        "groq",
        "one",
        None,
        &empty,
        None,
        ada.id,
    )
    .await;
    set_created_at(&pool, first.id, at(30)).await;
    let second = insert_key(
        &pool,
        generated_id(),
        owner,
        "groq",
        "two",
        None,
        &empty,
        None,
        ada.id,
    )
    .await;
    set_created_at(&pool, second.id, at(20)).await;
    let third = insert_key(
        &pool,
        generated_id(),
        owner,
        "groq",
        "three",
        None,
        &empty,
        None,
        ada.id,
    )
    .await;
    set_created_at(&pool, third.id, at(10)).await;
    assert!(first.is_default);
    assert!(!second.is_default);
    assert!(!third.is_default);

    let deleted = delete(&pool, owner, first.id).await.unwrap();
    assert_eq!(deleted.id, first.id);
    assert!(deleted.is_default);
    assert_eq!(get(&pool, owner, first.id).await, None);
    assert!(get(&pool, owner, third.id).await.unwrap().is_default);
    assert!(!get(&pool, owner, second.id).await.unwrap().is_default);

    // Deleting a non-default key leaves the default where it is.
    let deleted = delete(&pool, owner, second.id).await.unwrap();
    assert_eq!(deleted.id, second.id);
    assert!(!deleted.is_default);
    assert!(get(&pool, owner, third.id).await.unwrap().is_default);

    assert_eq!(delete(&pool, owner, generated_id()).await, None);

    let deleted = delete(&pool, owner, third.id).await.unwrap();
    assert_eq!(deleted.id, third.id);
    assert_eq!(list(&pool, owner).await, Vec::new());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn stale_secrets_keyset_pagination_cas_and_count(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    provider(&pool, "groq").await;
    let owner = OwnerId::from(ada.id);
    let empty = BTreeMap::new();
    let current = [1_u8, 0, 0, 0, 2];
    let stale = [1_u8, 0, 0, 0, 1];
    let old = |tag: u8| {
        let mut bytes = stale.to_vec();
        bytes.push(tag);
        bytes
    };
    let now_current = |tag: u8| {
        let mut bytes = current.to_vec();
        bytes.push(tag);
        bytes
    };

    let first = insert_key(
        &pool,
        id(1),
        owner,
        "groq",
        "one",
        Some(&old(1)),
        &empty,
        None,
        ada.id,
    )
    .await;
    insert_key(
        &pool,
        id(2),
        owner,
        "groq",
        "two",
        Some(&now_current(2)),
        &empty,
        None,
        ada.id,
    )
    .await;
    let third = insert_key(
        &pool,
        id(3),
        owner,
        "groq",
        "three",
        Some(&old(3)),
        &empty,
        None,
        ada.id,
    )
    .await;
    insert_key(
        &pool,
        id(4),
        owner,
        "groq",
        "keyless",
        None,
        &empty,
        None,
        ada.id,
    )
    .await;
    let fifth = insert_key(
        &pool,
        id(5),
        owner,
        "groq",
        "five",
        Some(&old(5)),
        &empty,
        None,
        ada.id,
    )
    .await;

    let mut connection = pool.acquire().await.unwrap();
    assert_eq!(
        credentials::list_stale_secrets(&mut connection, &current, None, 2)
            .await
            .unwrap(),
        vec![(first.id, old(1)), (third.id, old(3))]
    );
    assert_eq!(
        credentials::list_stale_secrets(&mut connection, &current, Some(third.id), 2)
            .await
            .unwrap(),
        vec![(fifth.id, old(5))]
    );
    assert_eq!(
        credentials::list_stale_secrets(&mut connection, &current, Some(fifth.id), 2)
            .await
            .unwrap(),
        Vec::new()
    );
    assert_eq!(
        credentials::count_stale_secrets(&mut connection, &current)
            .await
            .unwrap(),
        3
    );

    let before = get(&pool, owner, third.id).await.unwrap();
    assert!(
        credentials::compare_and_swap_secret(&mut connection, third.id, &old(3), &now_current(9),)
            .await
            .unwrap()
    );
    let after = get(&pool, owner, third.id).await.unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.updated_at, before.updated_at);
    assert_eq!(after.updated_by, before.updated_by);
    assert_eq!(after.rotated_at, before.rotated_at);
    assert_eq!(
        get_sealed(&pool, owner, third.id).await.unwrap().secret,
        Some(now_current(9))
    );
    assert_eq!(
        credentials::list_stale_secrets(&mut connection, &current, None, 10)
            .await
            .unwrap(),
        vec![(first.id, old(1)), (fifth.id, old(5))]
    );
    assert_eq!(
        credentials::count_stale_secrets(&mut connection, &current)
            .await
            .unwrap(),
        2
    );

    // A mismatch changes nothing.
    assert!(
        !credentials::compare_and_swap_secret(&mut connection, first.id, &old(3), &now_current(7),)
            .await
            .unwrap()
    );
    assert_eq!(
        get_sealed(&pool, owner, first.id).await.unwrap().secret,
        Some(old(1))
    );
    assert!(
        !credentials::compare_and_swap_secret(
            &mut connection,
            generated_id(),
            &old(1),
            &now_current(7),
        )
        .await
        .unwrap()
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn debug_redacts_hint_and_secret(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let at = at(0);
    let row = CredentialRow {
        id: generated_id(),
        owner_id: OwnerId::from(ada.id),
        provider_id: "groq".to_owned(),
        label: "label".to_owned(),
        has_secret: true,
        config: config(&[("base_url", "https://proxy.test/SENTINEL_CONFIG_VALUE")]),
        settings: axon_core::gateway::KeySettings::default(),
        hint: Some("SENTINEL_HINT_VALUE".to_owned()),
        status: KeyStatus::Valid,
        is_default: true,
        revision: 1,
        checked_at: None,
        rotated_at: None,
        notice_accepted_at: None,
        route_names: Vec::new(),
        created_by: ada.id,
        updated_by: ada.id,
        created_at: at,
        updated_at: at,
    };

    let debug = format!("{row:?}");
    assert!(debug.contains("CredentialRow"));
    assert!(debug.contains("label"));
    assert!(!debug.contains("SENTINEL_HINT_VALUE"), "{debug}");
    assert!(!debug.contains("SENTINEL_CONFIG_VALUE"), "{debug}");
    assert!(debug.contains("base_url"), "{debug}");
    assert!(debug.contains("[REDACTED]"), "{debug}");

    let secret = b"SENTINEL_SECRET_VALUE".to_vec();
    let secret_debug = format!("{secret:?}");
    let length = secret.len();
    let sealed = SealedCredentialRow {
        row: row.clone(),
        secret: Some(secret),
    };
    let debug = format!("{sealed:?}");
    assert!(!debug.contains(&secret_debug), "{debug}");
    assert!(
        debug.contains(&format!("Some({length})")),
        "the secret shows its length only: {debug}"
    );

    let keyless = SealedCredentialRow {
        row: CredentialRow {
            hint: None,
            has_secret: false,
            ..row
        },
        secret: None,
    };
    let debug = format!("{keyless:?}");
    assert!(debug.contains("hint: None"), "{debug}");
    assert!(debug.contains("secret: None"), "{debug}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn credential_settings_round_trip_ignore_unknown_and_keep_revision(pool: PgPool) {
    use axon_core::gateway::{EffortMap, EffortValue, KeySettings, ModelSettings};
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    sqlx::query("INSERT INTO providers (id, enabled, experimental) VALUES ('groq', true, false)")
        .execute(&pool)
        .await
        .unwrap();
    let owner = OwnerId::from(ada.id);
    let ids = axon_core::SystemIdGenerator;
    let id = ProviderCredentialId::generate(&ids);
    let config = BTreeMap::new();
    let settings = KeySettings {
        reasoning_efforts: Some(EffortMap(BTreeMap::from([("high".to_owned(), None)]))),
        models: BTreeMap::from([(
            "m".to_owned(),
            ModelSettings {
                reasoning_efforts: Some(EffortMap(BTreeMap::from([(
                    "low".to_owned(),
                    Some(EffortValue::Number(4096.into())),
                )]))),
            },
        )]),
    };
    let new = NewCredential {
        id,
        owner_id: owner,
        provider_id: "groq",
        label: "k",
        secret: Some(&[1, 2, 3]),
        config: &config,
        settings: &settings,
        hint: None,
        status: KeyStatus::Unchecked,
        checked_at: None,
        notice_accepted_at: None,
        actor: ada.id,
    };
    let mut tx = pool.begin().await.unwrap();
    let inserted = credentials::insert(&mut tx, &new).await.unwrap();
    assert_eq!(inserted.settings, settings);
    let sealed = credentials::get_sealed_for_owner(&mut tx, owner, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sealed.row.settings, settings);

    // Updating the settings alone leaves the revision as it is.
    let change = CredentialPatch {
        label: None,
        is_default: None,
        config: None,
        settings: Some(&KeySettings::default()),
        secret: None,
        hint: None,
        status: None,
        checked_at: None,
        rotated_at: None,
        expected_revision: None,
        actor: ada.id,
    };
    let updated = credentials::update(&mut tx, owner, id, &change)
        .await
        .unwrap();
    let UpdateOutcome::Updated(updated) = updated else {
        panic!("expected updated");
    };
    assert_eq!(updated.revision, inserted.revision);
    assert!(updated.settings.is_empty());

    // An unknown field in the stored JSON is ignored.
    sqlx::query(
        "UPDATE provider_credentials SET settings = '{\"unknown\":true,\"reasoning_efforts\":{\"low\":null}}' WHERE id = $1",
    )
    .bind(id.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    let read = credentials::get_for_owner(&mut tx, owner, id)
        .await
        .unwrap()
        .unwrap();
    assert!(
        read.settings
            .reasoning_efforts
            .as_ref()
            .unwrap()
            .contains_key("low")
    );

    // A stored value that is not an object is refused by the database.
    let refused = sqlx::query("UPDATE provider_credentials SET settings = '[]' WHERE id = $1")
        .bind(id.as_uuid())
        .execute(&mut *tx)
        .await
        .unwrap_err();
    assert_eq!(
        refused.as_database_error().unwrap().constraint(),
        Some("provider_credentials_settings_check")
    );
    tx.rollback().await.unwrap();
}
