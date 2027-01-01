//! The key store: sealing, hints, default key, lock and role rules, and batch re-wrapping.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use axon_core::{
    Actor, Clock, IdGenerator, KeyStatus, ManualClock, OwnerScope, ProviderCredentialId,
    SequentialIdGenerator, SystemIdGenerator, TeamId, TeamRole, UserId, UserRole, UserStatus,
};
use axon_crypto::{CryptoError, Keyring, Sealed};
use axon_data::TOMBSTONE_USER_ID;
use axon_data::audit::AuditLog;
use axon_data::credentials::{self, CheckResult, CredentialRow};
use axon_data::teams::{self, TeamRow};
use axon_data::users::{self, NewUser, Profile, UserRow};
use axon_http::testkit::capture_logs;
use axon_keys::{
    CreateStoredKey, DEFAULT_REWRAP_BATCH, KeyStore, KeysError, MIN_HINT_CHARS, UpdateStoredKey,
    compute_hint, rewrap_all,
};
use secrecy::{ExposeSecret, SecretString};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use time::OffsetDateTime;
use tokio::time::{sleep, timeout};

/// The base64 of 32 copies of `0x11`, a `v1` master key.
const K1: &str = "v1:ERERERERERERERERERERERERERERERERERERERERERE=";
/// The base64 of 32 copies of `0x22`, a `v2` master key.
const K2: &str = "v2:IiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiI=";

/// The services' time: 2027-01-15T08:00:00Z.
fn t0() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap()
}

fn keyring(entries: &[&str]) -> Keyring {
    let secrets: Vec<SecretString> = entries
        .iter()
        .map(|entry| SecretString::from((*entry).to_owned()))
        .collect();
    Keyring::parse(&secrets).unwrap()
}

fn v1() -> Keyring {
    keyring(&[K1])
}

fn v2_v1() -> Keyring {
    keyring(&[K2, K1])
}

fn v2_only() -> Keyring {
    keyring(&[K2])
}

/// The ids, clock and audit log shared by the stores of one test.
struct Shared {
    ids: Arc<dyn IdGenerator>,
    clock: ManualClock,
    audit: Arc<AuditLog>,
}

impl Shared {
    fn new() -> Self {
        let ids: Arc<dyn IdGenerator> = Arc::new(SequentialIdGenerator::new());
        let clock = ManualClock::new(t0());
        let audit = Arc::new(AuditLog::new(Arc::clone(&ids)));
        Self { ids, clock, audit }
    }

    fn store(&self, pool: &PgPool, keyring: Keyring) -> KeyStore {
        let clock: Arc<dyn Clock> = Arc::new(self.clock.clone());
        KeyStore::new(
            pool.clone(),
            Arc::new(keyring),
            Arc::clone(&self.ids),
            clock,
            Arc::clone(&self.audit),
        )
    }
}

#[expect(clippy::disallowed_methods, reason = "tests build actors directly")]
fn actor(user: &UserRow) -> Actor {
    Actor::new(user.id, user.role)
}

#[expect(
    clippy::disallowed_methods,
    reason = "tests build team scopes directly"
)]
fn team_scope(actor: Actor, team: TeamId) -> OwnerScope {
    OwnerScope::team(actor, team)
}

fn base_patch<'a>() -> UpdateStoredKey<'a> {
    UpdateStoredKey {
        label: None,
        is_default: None,
        config: None,
        settings: None,
        secret: None,
        status: None,
        checked_at: None,
        expected_revision: None,
    }
}

fn rename_patch<'a>() -> UpdateStoredKey<'a> {
    UpdateStoredKey {
        label: Some("renamed"),
        ..base_patch()
    }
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

async fn insert_user(pool: &PgPool, name: &str, status: UserStatus) -> UserRow {
    let user = NewUser {
        id: UserId::generate(&SystemIdGenerator),
        issuer: "https://issuer.test".to_owned(),
        subject: name.to_owned(),
        profile: Profile {
            email: Some(format!("{name}@example.test")),
            email_verified: false,
            display_name: name.to_owned(),
        },
        role: UserRole::Member,
        status,
    };
    let mut tx = pool.begin().await.unwrap();
    let row = users::insert(&mut tx, &user).await.unwrap().unwrap();
    tx.commit().await.unwrap();
    row
}

async fn create_team(pool: &PgPool, name: &str, creator: UserId) -> TeamRow {
    let mut tx = pool.begin().await.unwrap();
    let id = TeamId::generate(&SystemIdGenerator);
    let row = teams::create(&mut tx, id, name, creator).await.unwrap();
    tx.commit().await.unwrap();
    row
}

async fn add_owner(pool: &PgPool, team: TeamId, user: UserId) {
    let mut conn = pool.acquire().await.unwrap();
    assert!(
        teams::add_member(&mut conn, team, user, TeamRole::Owner)
            .await
            .unwrap()
    );
}

async fn create_key(
    store: &KeyStore,
    scope: OwnerScope,
    provider_id: &str,
    label: &str,
    secret: Option<&SecretString>,
    config: &BTreeMap<String, String>,
) -> CredentialRow {
    let input = CreateStoredKey {
        provider_id,
        label,
        secret,
        config,
        settings: &axon_core::gateway::KeySettings::default(),
        status: KeyStatus::Unchecked,
        checked_at: None,
        notice_accepted_at: None,
    };
    store.create(scope, &input).await.unwrap()
}

async fn wide_pool(pool: &PgPool) -> PgPool {
    PgPoolOptions::new()
        .max_connections(8)
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap()
}

async fn rotated_events(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE kind = 'provider_key_rotated'")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn seal_open_round_trip_and_aad_binds_to_row(pool: PgPool) {
    provider(&pool, "groq").await;
    let alice = insert_user(&pool, "alice", UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let store = Shared::new().store(&pool, v1());
    let cfg = config(&[("base_url", "https://api.test")]);
    let secret = SecretString::from("sk-initial-1234567890abcdef");
    let row = create_key(&store, scope, "groq", "main", Some(&secret), &cfg).await;
    assert!(row.has_secret);
    assert_eq!(row.hint.as_deref(), Some("sk-i...cdef"));

    let opened = store.open(scope, row.id).await.unwrap();
    assert_eq!(opened.row.id, row.id);
    assert_eq!(
        opened.secret.as_ref().unwrap().expose_secret(),
        secret.expose_secret()
    );

    let other = SecretString::from("sk-other-0987654321zyxwvu");
    let copy = create_key(&store, scope, "groq", "copy", Some(&other), &cfg).await;
    let first_sealed: Vec<u8> =
        sqlx::query_scalar("SELECT secret FROM provider_credentials WHERE id = $1")
            .bind(row.id.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    sqlx::query("UPDATE provider_credentials SET secret = $2 WHERE id = $1")
        .bind(copy.id.as_uuid())
        .bind(&first_sealed)
        .execute(&pool)
        .await
        .unwrap();
    let error = store.open(scope, copy.id).await.unwrap_err();
    assert!(
        matches!(error, KeysError::Crypto(CryptoError::Unseal)),
        "{error:?}"
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn hint_requires_minimum_length(pool: PgPool) {
    assert_eq!(MIN_HINT_CHARS, 20);
    assert_eq!(
        compute_hint(&SecretString::from("1234567890123456789")),
        None
    );
    assert_eq!(
        compute_hint(&SecretString::from("abcd123456789012wxyz")),
        Some("abcd...wxyz".to_owned())
    );
    let multibyte = SecretString::from("αβγδεζηθικλμνξοπρστυ");
    assert_eq!(multibyte.expose_secret().chars().count(), 20);
    assert_eq!(compute_hint(&multibyte), Some("αβγδ...ρστυ".to_owned()));

    provider(&pool, "groq").await;
    let alice = insert_user(&pool, "alice", UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let store = Shared::new().store(&pool, v1());
    let cfg = config(&[("base_url", "https://api.test")]);
    let row = create_key(&store, scope, "groq", "keyless", None, &cfg).await;
    assert_eq!(row.hint, None);
    assert!(!row.has_secret);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn concurrent_first_key_creates_pick_one_default(pool: PgPool) {
    provider(&pool, "groq").await;
    let alice = insert_user(&pool, "alice", UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let wide = wide_pool(&pool).await;
    let store = Shared::new().store(&wide, v1());
    let cfg = config(&[("base_url", "https://api.test")]);
    let first = SecretString::from("sk-first-1234567890abcdef");
    let second = SecretString::from("sk-second-1234567890abcdef");
    let one = create_key(&store, scope, "groq", "first", Some(&first), &cfg);
    let two = create_key(&store, scope, "groq", "second", Some(&second), &cfg);
    let (one, two) = tokio::join!(one, two);
    assert_ne!(one.id, two.id);

    let rows = store.list(scope).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows.iter().filter(|row| row.is_default).count(), 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn deleting_default_key_promotes_oldest_remaining(pool: PgPool) {
    provider(&pool, "groq").await;
    let alice = insert_user(&pool, "alice", UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let store = Shared::new().store(&pool, v1());
    let cfg = config(&[("base_url", "https://api.test")]);
    let secret = SecretString::from("sk-1234567890abcdefghijkl");
    let first = create_key(&store, scope, "groq", "one", Some(&secret), &cfg).await;
    let second = create_key(&store, scope, "groq", "two", Some(&secret), &cfg).await;
    let third = create_key(&store, scope, "groq", "three", Some(&secret), &cfg).await;
    assert!(first.is_default);
    assert!(!second.is_default);
    assert!(!third.is_default);

    let deleted = store.delete(scope, first.id).await.unwrap();
    assert_eq!(deleted.id, first.id);
    let rows = store.list(scope).await.unwrap();
    assert_eq!(rows.len(), 2);
    let two = rows.iter().find(|row| row.id == second.id).unwrap();
    let three = rows.iter().find(|row| row.id == third.id).unwrap();
    assert!(two.is_default);
    assert!(!three.is_default);

    let promote = UpdateStoredKey {
        is_default: Some(true),
        ..base_patch()
    };
    let promoted = store.update(scope, third.id, &promote).await.unwrap();
    assert!(promoted.is_default);
    for row in store.list(scope).await.unwrap() {
        assert_eq!(row.is_default, row.id == third.id);
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn unsetting_default_directly_is_rejected(pool: PgPool) {
    provider(&pool, "groq").await;
    let alice = insert_user(&pool, "alice", UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let store = Shared::new().store(&pool, v1());
    let cfg = config(&[("base_url", "https://api.test")]);
    let secret = SecretString::from("sk-1234567890abcdefghijkl");
    let default = create_key(&store, scope, "groq", "one", Some(&secret), &cfg).await;
    let second = create_key(&store, scope, "groq", "two", Some(&secret), &cfg).await;

    let unset = UpdateStoredKey {
        is_default: Some(false),
        ..base_patch()
    };
    let error = store.update(scope, default.id, &unset).await.unwrap_err();
    assert!(matches!(error, KeysError::Validation(_)), "{error:?}");
    let rows = store.list(scope).await.unwrap();
    assert!(
        rows.iter()
            .find(|row| row.id == default.id)
            .unwrap()
            .is_default
    );

    let unchanged = store.update(scope, second.id, &unset).await.unwrap();
    assert!(!unchanged.is_default);
    let rows = store.list(scope).await.unwrap();
    assert!(
        rows.iter()
            .find(|row| row.id == default.id)
            .unwrap()
            .is_default
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn update_rotates_only_with_a_secret(pool: PgPool) {
    provider(&pool, "groq").await;
    let alice = insert_user(&pool, "alice", UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let shared = Shared::new();
    let store = shared.store(&pool, v1());
    let cfg = config(&[("base_url", "https://api.test")]);
    let long = SecretString::from("sk-long-secret-1234567890");
    let long_hint = compute_hint(&long);
    assert!(long_hint.is_some());
    let created = create_key(&store, scope, "groq", "main", Some(&long), &cfg).await;
    assert_eq!(created.hint, long_hint);
    assert_eq!(created.rotated_at, None);
    let second = create_key(&store, scope, "groq", "second", Some(&long), &cfg).await;

    let row = store
        .update(
            scope,
            created.id,
            &UpdateStoredKey {
                label: Some("renamed"),
                ..base_patch()
            },
        )
        .await
        .unwrap();
    assert_eq!(row.label, "renamed");
    assert_eq!(row.revision, created.revision);
    assert_eq!(row.rotated_at, None);
    assert_eq!(row.hint, long_hint);
    assert_eq!(rotated_events(&pool).await, 0);

    let row = store
        .update(
            scope,
            second.id,
            &UpdateStoredKey {
                is_default: Some(true),
                ..base_patch()
            },
        )
        .await
        .unwrap();
    assert!(row.is_default);
    assert_eq!(row.revision, second.revision);
    assert_eq!(row.rotated_at, None);
    assert_eq!(row.hint, long_hint);
    assert_eq!(rotated_events(&pool).await, 0);

    let changed = config(&[("base_url", "https://changed.test")]);
    let row = store
        .update(
            scope,
            created.id,
            &UpdateStoredKey {
                config: Some(&changed),
                expected_revision: Some(created.revision),
                ..base_patch()
            },
        )
        .await
        .unwrap();
    assert_eq!(row.config, changed);
    assert_eq!(row.rotated_at, None);
    assert_eq!(row.hint, long_hint);
    assert_eq!(rotated_events(&pool).await, 0);

    let short = SecretString::from("1234567890123456789");
    assert_eq!(compute_hint(&short), None);
    let changed_again = config(&[("base_url", "https://again.test")]);
    let rotated = store
        .update(
            scope,
            created.id,
            &UpdateStoredKey {
                config: Some(&changed_again),
                secret: Some(&short),
                expected_revision: Some(row.revision),
                ..base_patch()
            },
        )
        .await
        .unwrap();
    assert_eq!(rotated.config, changed_again);
    assert_eq!(rotated.rotated_at, Some(shared.clock.now()));
    assert_eq!(rotated.hint, None);
    assert!(rotated.has_secret);
    assert_eq!(rotated_events(&pool).await, 1);
    let opened = store.open(scope, created.id).await.unwrap();
    assert_eq!(
        opened.secret.unwrap().expose_secret(),
        short.expose_secret()
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn writes_after_a_check_conflict_when_the_revision_moved(pool: PgPool) {
    provider(&pool, "groq").await;
    let alice = insert_user(&pool, "alice", UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let shared = Shared::new();
    let store = shared.store(&pool, v1());
    let cfg1 = config(&[("base_url", "https://one.test")]);
    let cfg2 = config(&[("base_url", "https://two.test")]);
    let cfg3 = config(&[("base_url", "https://three.test")]);
    let initial = SecretString::from("sk-initial-1234567890abcdef");
    let key = create_key(&store, scope, "groq", "main", Some(&initial), &cfg1).await;
    let revision = key.revision;

    // The first writer rotates.
    let first_secret = SecretString::from("sk-first-rotate-1234567890");
    let checked = t0() + time::Duration::seconds(5);
    let rotated = store
        .rotate(
            scope,
            key.id,
            revision,
            &first_secret,
            KeyStatus::Valid,
            Some(checked),
        )
        .await
        .unwrap();
    assert_eq!(rotated.revision, revision + 1);

    let other = SecretString::from("sk-other-attempt-1234567890");
    assert!(matches!(
        store
            .rotate(scope, key.id, revision, &other, KeyStatus::AuthFailed, None)
            .await,
        Err(KeysError::Conflict)
    ));
    assert!(matches!(
        store
            .set_status(
                scope,
                key.id,
                &CheckResult {
                    expected_revision: revision,
                    previous_checked_at: key.checked_at,
                    status: KeyStatus::AuthFailed,
                    checked_at: checked + time::Duration::seconds(1),
                },
            )
            .await,
        Err(KeysError::Conflict)
    ));
    assert!(matches!(
        store
            .update(
                scope,
                key.id,
                &UpdateStoredKey {
                    config: Some(&cfg2),
                    expected_revision: Some(revision),
                    ..base_patch()
                },
            )
            .await,
        Err(KeysError::Conflict)
    ));
    let row = store.get(scope, key.id).await.unwrap();
    assert_eq!(row.status, KeyStatus::Valid);
    assert_eq!(row.checked_at, Some(checked));
    assert_eq!(row.config, cfg1);
    assert_eq!(row.revision, revision + 1);
    assert_eq!(
        store
            .open(scope, key.id)
            .await
            .unwrap()
            .secret
            .unwrap()
            .expose_secret(),
        first_secret.expose_secret()
    );

    // The first writer changes the config.
    let revision = row.revision;
    let updated = store
        .update(
            scope,
            key.id,
            &UpdateStoredKey {
                config: Some(&cfg2),
                expected_revision: Some(revision),
                ..base_patch()
            },
        )
        .await
        .unwrap();
    assert_eq!(updated.revision, revision + 1);
    assert_eq!(updated.config, cfg2);
    assert!(matches!(
        store
            .rotate(scope, key.id, revision, &other, KeyStatus::AuthFailed, None)
            .await,
        Err(KeysError::Conflict)
    ));
    assert!(matches!(
        store
            .set_status(
                scope,
                key.id,
                &CheckResult {
                    expected_revision: revision,
                    previous_checked_at: key.checked_at,
                    status: KeyStatus::AuthFailed,
                    checked_at: checked + time::Duration::seconds(2),
                },
            )
            .await,
        Err(KeysError::Conflict)
    ));
    assert!(matches!(
        store
            .update(
                scope,
                key.id,
                &UpdateStoredKey {
                    config: Some(&cfg3),
                    expected_revision: Some(revision),
                    ..base_patch()
                },
            )
            .await,
        Err(KeysError::Conflict)
    ));
    let row = store.get(scope, key.id).await.unwrap();
    assert_eq!(row.config, cfg2);
    assert_eq!(row.status, KeyStatus::Valid);
    assert_eq!(row.revision, revision + 1);
    assert_eq!(
        store
            .open(scope, key.id)
            .await
            .unwrap()
            .secret
            .unwrap()
            .expose_secret(),
        first_secret.expose_secret()
    );

    // `config` or `secret` without an expected revision.
    assert!(matches!(
        store
            .update(
                scope,
                key.id,
                &UpdateStoredKey {
                    config: Some(&cfg3),
                    ..base_patch()
                },
            )
            .await,
        Err(KeysError::Conflict)
    ));
    assert!(matches!(
        store
            .update(
                scope,
                key.id,
                &UpdateStoredKey {
                    secret: Some(&other),
                    ..base_patch()
                },
            )
            .await,
        Err(KeysError::Conflict)
    ));

    // A keyless key gains a secret before its URL is changed.
    let keyless = create_key(&store, scope, "groq", "keyless", None, &cfg1).await;
    assert!(!keyless.has_secret);
    let gained = SecretString::from("sk-gained-1234567890abcdef");
    let gained_row = store
        .update(
            scope,
            keyless.id,
            &UpdateStoredKey {
                secret: Some(&gained),
                expected_revision: Some(keyless.revision),
                ..base_patch()
            },
        )
        .await
        .unwrap();
    assert!(gained_row.has_secret);
    assert_eq!(gained_row.revision, keyless.revision + 1);
    assert!(matches!(
        store
            .update(
                scope,
                keyless.id,
                &UpdateStoredKey {
                    config: Some(&cfg2),
                    expected_revision: Some(keyless.revision),
                    ..base_patch()
                },
            )
            .await,
        Err(KeysError::Conflict)
    ));
    let row = store.get(scope, keyless.id).await.unwrap();
    assert_eq!(row.config, cfg1);
    assert_eq!(row.revision, gained_row.revision);
    assert_eq!(
        store
            .open(scope, keyless.id)
            .await
            .unwrap()
            .secret
            .unwrap()
            .expose_secret(),
        gained.expose_secret()
    );

    // A master key re-wrap between the read and the write does not conflict.
    let before = store.get(scope, keyless.id).await.unwrap();
    let report = shared
        .store(&pool, v2_v1())
        .rewrap_all(DEFAULT_REWRAP_BATCH)
        .await
        .unwrap();
    assert_eq!(report.rewrapped, 2);
    assert_eq!(report.failed, 0);
    assert_eq!(report.remaining, 0);
    let after = store.get(scope, keyless.id).await.unwrap();
    assert_eq!(after.revision, before.revision);
    let row = store
        .update(
            scope,
            keyless.id,
            &UpdateStoredKey {
                config: Some(&cfg3),
                expected_revision: Some(before.revision),
                ..base_patch()
            },
        )
        .await
        .unwrap();
    assert_eq!(row.config, cfg3);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn writes_wait_for_a_demotion_or_a_deletion_and_then_see_it(pool: PgPool) {
    provider(&pool, "groq").await;
    let owner = insert_user(&pool, "owner", UserStatus::Active).await;
    let second = insert_user(&pool, "second", UserStatus::Active).await;
    let team = create_team(&pool, "Crew", owner.id).await;
    add_owner(&pool, team.id, second.id).await;
    let scope = team_scope(actor(&owner), team.id);
    let wide = wide_pool(&pool).await;
    let store = Shared::new().store(&wide, v1());
    let cfg = config(&[("base_url", "https://api.test")]);
    let secret = SecretString::from("sk-1234567890abcdefghijkl");
    let key = create_key(&store, scope, "groq", "main", Some(&secret), &cfg).await;

    let mut held = pool.begin().await.unwrap();
    assert!(teams::lock(&mut held, team.id).await.unwrap());
    assert!(
        teams::set_member_role(&mut held, team.id, owner.id, TeamRole::Member)
            .await
            .unwrap()
    );
    let task_store = store.clone();
    let handle = tokio::spawn(async move {
        let patch = rename_patch();
        task_store.update(scope, key.id, &patch).await
    });
    sleep(Duration::from_millis(200)).await;
    assert!(
        !handle.is_finished(),
        "the write did not wait for the demotion"
    );
    held.commit().await.unwrap();
    let outcome = timeout(Duration::from_secs(5), handle)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(outcome, Err(KeysError::Forbidden)), "{outcome:?}");
    assert_eq!(store.get(scope, key.id).await.unwrap().label, "main");

    let victim = insert_user(&pool, "victim", UserStatus::Active).await;
    let team = create_team(&pool, "Second", victim.id).await;
    let scope = team_scope(actor(&victim), team.id);
    let key = create_key(&store, scope, "groq", "main", Some(&secret), &cfg).await;
    let mut held = pool.begin().await.unwrap();
    let deleted = users::delete(&mut held, victim.id, OffsetDateTime::now_utc())
        .await
        .unwrap();
    assert!(deleted.is_some());
    let task_store = store.clone();
    let handle = tokio::spawn(async move {
        let patch = rename_patch();
        task_store.update(scope, key.id, &patch).await
    });
    sleep(Duration::from_millis(200)).await;
    assert!(
        !handle.is_finished(),
        "the write did not wait for the deletion"
    );
    held.commit().await.unwrap();
    let outcome = timeout(Duration::from_secs(5), handle)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(outcome, Err(KeysError::NotFound)), "{outcome:?}");
    let row = store.get(scope, key.id).await.unwrap();
    assert_eq!(row.created_by, TOMBSTONE_USER_ID);
    assert_eq!(row.label, "main");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn writes_recheck_live_user_status_and_team_owner_role(pool: PgPool) {
    provider(&pool, "groq").await;
    let store = Shared::new().store(&pool, v1());
    let cfg = config(&[("base_url", "https://api.test")]);
    let secret = SecretString::from("sk-1234567890abcdefghijkl");

    let disabled = insert_user(&pool, "disabled", UserStatus::Active).await;
    let personal = OwnerScope::personal(actor(&disabled));
    let key = create_key(&store, personal, "groq", "main", Some(&secret), &cfg).await;
    let mut tx = pool.begin().await.unwrap();
    users::set_status(&mut tx, disabled.id, UserStatus::Disabled)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let error = store
        .update(personal, key.id, &rename_patch())
        .await
        .unwrap_err();
    assert!(matches!(error, KeysError::AccountDisabled), "{error:?}");

    let pending = insert_user(&pool, "pending", UserStatus::Pending).await;
    let pending_scope = OwnerScope::personal(actor(&pending));
    let error = store
        .update(pending_scope, key.id, &rename_patch())
        .await
        .unwrap_err();
    assert!(matches!(error, KeysError::AccountPending), "{error:?}");

    let owner = insert_user(&pool, "owner", UserStatus::Active).await;
    let team = create_team(&pool, "Crew", owner.id).await;
    let scope = team_scope(actor(&owner), team.id);
    let team_key = create_key(&store, scope, "groq", "team", Some(&secret), &cfg).await;
    let mut tx = pool.begin().await.unwrap();
    assert!(
        teams::set_member_role(&mut tx, team.id, owner.id, TeamRole::Member)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    let error = store
        .update(scope, team_key.id, &rename_patch())
        .await
        .unwrap_err();
    assert!(matches!(error, KeysError::Forbidden), "{error:?}");

    let mut tx = pool.begin().await.unwrap();
    assert!(
        teams::remove_member(&mut tx, team.id, owner.id)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    let error = store
        .update(scope, team_key.id, &rename_patch())
        .await
        .unwrap_err();
    assert!(matches!(error, KeysError::NotFound), "{error:?}");

    let bob = insert_user(&pool, "bob", UserStatus::Active).await;
    let bob_scope = OwnerScope::personal(actor(&bob));
    assert!(matches!(
        store.get(bob_scope, key.id).await,
        Err(KeysError::NotFound)
    ));
    assert!(matches!(
        store.open(bob_scope, key.id).await,
        Err(KeysError::NotFound)
    ));
    assert!(matches!(
        store.update(bob_scope, key.id, &rename_patch()).await,
        Err(KeysError::NotFound)
    ));
    assert!(matches!(
        store.delete(bob_scope, key.id).await,
        Err(KeysError::NotFound)
    ));
    assert_eq!(store.list(bob_scope).await.unwrap(), Vec::new());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn rewrap_cas_does_not_overwrite_concurrent_rotation(pool: PgPool) {
    provider(&pool, "groq").await;
    let alice = insert_user(&pool, "alice", UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let shared = Shared::new();
    let store = shared.store(&pool, v1());
    let cfg = config(&[("base_url", "https://api.test")]);
    let mut secrets: BTreeMap<ProviderCredentialId, SecretString> = BTreeMap::new();
    for n in 0..5 {
        let secret = SecretString::from(format!("sk-key-{n}-1234567890abcdef"));
        let row = create_key(
            &store,
            scope,
            "groq",
            &format!("key-{n}"),
            Some(&secret),
            &cfg,
        )
        .await;
        secrets.insert(row.id, secret);
    }
    let keyless = create_key(&store, scope, "groq", "keyless", None, &cfg).await;
    let before: Vec<(
        ProviderCredentialId,
        Option<OffsetDateTime>,
        OffsetDateTime,
        i64,
    )> = store
        .list(scope)
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.id, row.rotated_at, row.updated_at, row.revision))
        .collect();
    assert_eq!(before.len(), 6);
    let target_id = *secrets.keys().next().unwrap();
    let old_bytes: Vec<u8> =
        sqlx::query_scalar("SELECT secret FROM provider_credentials WHERE id = $1")
            .bind(target_id.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(old_bytes[4], 1, "the target starts sealed under v1");

    let store2 = shared.store(&pool, v2_v1());
    let report = store2.rewrap_all(2).await.unwrap();
    assert_eq!(report.rewrapped, 5);
    assert_eq!(report.skipped, 0);
    assert_eq!(report.failed, 0);
    assert_eq!(report.remaining, 0);

    for row in store2.list(scope).await.unwrap() {
        let original = before.iter().find(|(id, ..)| *id == row.id).unwrap();
        assert_eq!(row.rotated_at, original.1);
        assert_eq!(row.updated_at, original.2);
        assert_eq!(row.revision, original.3);
    }
    let store_v2 = shared.store(&pool, v2_only());
    for (id, secret) in &secrets {
        let opened = store_v2.open(scope, *id).await.unwrap();
        assert_eq!(
            opened.secret.unwrap().expose_secret(),
            secret.expose_secret()
        );
    }
    assert!(
        store_v2
            .open(scope, keyless.id)
            .await
            .unwrap()
            .secret
            .is_none()
    );

    let target = store2.get(scope, target_id).await.unwrap();
    let rotated_secret = SecretString::from("sk-rotated-concurrently-1234567890");
    let rotated = store2
        .rotate(
            scope,
            target_id,
            target.revision,
            &rotated_secret,
            KeyStatus::Valid,
            Some(shared.clock.now()),
        )
        .await
        .unwrap();
    // The re-wrap task read `old_bytes` (the v1 blob) before the rotation above; its CAS must
    // not overwrite the rotated secret that replaced it.
    let replacement = v2_v1()
        .rewrap(&Sealed::from_bytes(old_bytes.clone()).unwrap())
        .unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let written = credentials::compare_and_swap_secret(
        &mut conn,
        target_id,
        &old_bytes,
        replacement.as_bytes(),
    )
    .await
    .unwrap();
    assert!(!written);
    let opened = store_v2.open(scope, target_id).await.unwrap();
    assert_eq!(
        opened.secret.unwrap().expose_secret(),
        rotated_secret.expose_secret()
    );
    assert_eq!(opened.row.revision, rotated.revision);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn rewrap_skips_a_bad_value_and_continues(pool: PgPool) {
    provider(&pool, "groq").await;
    let alice = insert_user(&pool, "alice", UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let shared = Shared::new();
    let store = shared.store(&pool, v1());
    let cfg = config(&[("base_url", "https://api.test")]);
    let mut secrets: BTreeMap<ProviderCredentialId, SecretString> = BTreeMap::new();
    for n in 0..4 {
        let secret = SecretString::from(format!("sk-good-{n}-1234567890abcdef"));
        let row = create_key(
            &store,
            scope,
            "groq",
            &format!("key-{n}"),
            Some(&secret),
            &cfg,
        )
        .await;
        secrets.insert(row.id, secret);
    }
    let ids: Vec<ProviderCredentialId> = secrets.keys().copied().collect();
    let bad_short = ids[0];
    let bad_version = ids[1];
    sqlx::query(
        "UPDATE provider_credentials SET secret = substring(secret FROM 1 FOR 10) WHERE id = $1",
    )
    .bind(bad_short.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE provider_credentials SET secret = set_byte(secret, 4, 9) WHERE id = $1")
        .bind(bad_version.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

    let (logs, _guard) = capture_logs();
    let keyring = v2_v1();
    let report = rewrap_all(&pool, &keyring, 2).await.unwrap();
    assert_eq!(report.rewrapped, 2);
    assert_eq!(report.skipped, 0);
    assert_eq!(report.failed, 2);
    assert_eq!(report.remaining, 2);

    let store_v2 = shared.store(&pool, v2_only());
    for id in &ids[2..] {
        let opened = store_v2.open(scope, *id).await.unwrap();
        assert_eq!(
            opened.secret.unwrap().expose_secret(),
            secrets[id].expose_secret()
        );
    }
    let text = logs.text();
    assert!(
        text.contains(&bad_short.to_string()),
        "the log misses the first failed id:\n{text}"
    );
    assert!(
        text.contains(&bad_version.to_string()),
        "the log misses the second failed id:\n{text}"
    );
    assert!(text.contains("WARN"), "no warning in:\n{text}");
    for secret in secrets.values() {
        assert!(
            !text.contains(secret.expose_secret()),
            "the log shows a secret:\n{text}"
        );
    }
    for material in [K1.trim_start_matches("v1:"), K2.trim_start_matches("v2:")] {
        assert!(
            !text.contains(material),
            "the log shows key material:\n{text}"
        );
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn secrets_and_hints_never_appear_in_debug_logs_errors_or_audit(pool: PgPool) {
    provider(&pool, "groq").await;
    let alice = insert_user(&pool, "alice", UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let shared = Shared::new();
    let store = shared.store(&pool, v1());
    let cfg = config(&[("base_url", "https://api.test")]);
    let secret = SecretString::from("sk_SENTINEL_SECRET_VALUE_9999");
    let hint = "sk_S...9999";
    let label = "LABEL_SENTINEL";
    assert_eq!(compute_hint(&secret).as_deref(), Some(hint));
    let (logs, _guard) = capture_logs();

    let created = create_key(&store, scope, "groq", label, Some(&secret), &cfg).await;
    assert_eq!(created.hint.as_deref(), Some(hint));
    let opened = store.open(scope, created.id).await.unwrap();
    let opened_debug = format!("{opened:?}");
    assert!(opened_debug.contains("REDACTED"), "{opened_debug}");
    assert!(opened_debug.contains("OpenedKey"), "{opened_debug}");
    let rotated = store
        .rotate(
            scope,
            created.id,
            created.revision,
            &secret,
            KeyStatus::Valid,
            None,
        )
        .await
        .unwrap();
    let rotated_debug = format!("{rotated:?}");
    assert!(rotated_debug.contains("REDACTED"), "{rotated_debug}");
    let second = create_key(&store, scope, "groq", "second", Some(&secret), &cfg).await;
    let report = shared
        .store(&pool, v2_v1())
        .rewrap_all(DEFAULT_REWRAP_BATCH)
        .await
        .unwrap();
    assert_eq!(report.rewrapped, 2);
    assert_eq!(report.failed, 0);
    let rewrapped = store.get(scope, created.id).await.unwrap();
    let rewrapped_debug = format!("{rewrapped:?}");
    assert!(rewrapped_debug.contains("REDACTED"), "{rewrapped_debug}");

    let mut errors = Vec::new();
    let mut note = |error: KeysError| {
        errors.push(format!("{error:?}"));
        errors.push(error.to_string());
    };
    note(store.open(scope, second.id).await.unwrap_err());
    note(
        store
            .update(
                scope,
                created.id,
                &UpdateStoredKey {
                    is_default: Some(false),
                    ..base_patch()
                },
            )
            .await
            .unwrap_err(),
    );
    note(
        store
            .update(
                scope,
                created.id,
                &UpdateStoredKey {
                    secret: Some(&secret),
                    expected_revision: Some(created.revision),
                    ..base_patch()
                },
            )
            .await
            .unwrap_err(),
    );
    let deleted = store.delete(scope, second.id).await.unwrap();
    let deleted_debug = format!("{deleted:?}");
    assert!(deleted_debug.contains("REDACTED"), "{deleted_debug}");
    note(store.open(scope, second.id).await.unwrap_err());

    let created_debug = format!("{created:?}");
    let current = store.get(scope, created.id).await.unwrap();
    let current_debug = format!("{current:?}");
    for text in [
        &opened_debug,
        &created_debug,
        &rotated_debug,
        &rewrapped_debug,
        &deleted_debug,
        &current_debug,
    ] {
        assert!(
            !text.contains(secret.expose_secret()),
            "a Debug shows the secret: {text}"
        );
        assert!(!text.contains(hint), "a Debug shows the hint: {text}");
    }
    for text in &errors {
        assert!(
            !text.contains(secret.expose_secret()),
            "an error shows the secret: {text}"
        );
        assert!(!text.contains(hint), "an error shows the hint: {text}");
    }

    let rows: Vec<String> = sqlx::query_scalar("SELECT row_to_json(a)::text FROM audit_log a")
        .fetch_all(&pool)
        .await
        .unwrap();
    let all = rows.join("\n");
    for kind in [
        "provider_key_created",
        "provider_key_rotated",
        "provider_key_deleted",
    ] {
        assert!(all.contains(kind), "{kind} is not in the audit log");
    }
    for row in &rows {
        assert!(
            !row.contains(secret.expose_secret()),
            "an audit row shows the secret: {row}"
        );
        assert!(!row.contains(hint), "an audit row shows the hint: {row}");
        assert!(!row.contains(label), "an audit row shows the label: {row}");
    }

    let text = logs.text();
    assert!(
        !text.contains(secret.expose_secret()),
        "the logs show the secret:\n{text}"
    );
    assert!(!text.contains(hint), "the logs show the hint:\n{text}");
    tracing::trace!(leak = %secret.expose_secret(), "capture check");
    assert!(
        logs.text().contains(secret.expose_secret()),
        "the capture is deaf"
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn get_default_providers_with_keys_and_mark_auth_failed_respect_owner_and_revision(
    pool: PgPool,
) {
    provider(&pool, "groq").await;
    provider(&pool, "gemini").await;
    let ada = insert_user(&pool, "ada", UserStatus::Active).await;
    let bob = insert_user(&pool, "bob", UserStatus::Active).await;
    let team = create_team(&pool, "Team", ada.id).await;
    {
        let mut conn = pool.acquire().await.unwrap();
        assert!(
            teams::add_member(&mut conn, team.id, bob.id, TeamRole::Member)
                .await
                .unwrap()
        );
    }
    let shared = Shared::new();
    let store = shared.store(&pool, v1());
    let cfg = BTreeMap::new();
    let ada_scope = OwnerScope::personal(actor(&ada));
    let bob_scope = OwnerScope::personal(actor(&bob));
    let team_owner_scope = team_scope(actor(&ada), team.id);
    let team_member_scope = team_scope(actor(&bob), team.id);
    let secret = SecretString::from("sk-secret-1234567890abcdef");

    let first = create_key(&store, ada_scope, "groq", "first", Some(&secret), &cfg).await;
    let second = create_key(&store, ada_scope, "groq", "second", Some(&secret), &cfg).await;
    create_key(&store, ada_scope, "gemini", "gemini", Some(&secret), &cfg).await;
    let bob_key = create_key(&store, bob_scope, "groq", "bob", Some(&secret), &cfg).await;
    let team_key = create_key(
        &store,
        team_owner_scope,
        "groq",
        "team",
        Some(&secret),
        &cfg,
    )
    .await;

    let default = store.get_default(ada_scope, "groq").await.unwrap().unwrap();
    assert_eq!(default.id, first.id);
    let bob_default = store.get_default(bob_scope, "groq").await.unwrap().unwrap();
    assert_eq!(bob_default.id, bob_key.id);
    let team_default = store
        .get_default(team_member_scope, "groq")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(team_default.id, team_key.id);
    assert!(
        store
            .get_default(ada_scope, "openrouter")
            .await
            .unwrap()
            .is_none()
    );

    let providers = store.providers_with_keys(ada_scope).await.unwrap();
    assert_eq!(
        providers,
        BTreeSet::from(["gemini".to_owned(), "groq".to_owned()])
    );
    let bob_providers = store.providers_with_keys(bob_scope).await.unwrap();
    assert_eq!(bob_providers, BTreeSet::from(["groq".to_owned()]));
    let team_providers = store.providers_with_keys(team_member_scope).await.unwrap();
    assert_eq!(team_providers, BTreeSet::from(["groq".to_owned()]));

    // The matching revision is marked, and marking an already marked key changes nothing.
    assert!(
        store
            .mark_auth_failed(ada_scope, second.id, second.revision)
            .await
            .unwrap()
    );
    let row = store.get(ada_scope, second.id).await.unwrap();
    assert_eq!(row.status, KeyStatus::AuthFailed);
    assert_eq!(row.revision, second.revision);
    assert!(
        !store
            .mark_auth_failed(ada_scope, second.id, second.revision)
            .await
            .unwrap()
    );
    // An `auth_failed` key still counts for its provider.
    assert!(
        store
            .providers_with_keys(ada_scope)
            .await
            .unwrap()
            .contains("groq")
    );

    // A wrong revision or another owner leaves the key alone.
    assert!(
        !store
            .mark_auth_failed(ada_scope, first.id, first.revision + 1)
            .await
            .unwrap()
    );
    assert!(
        !store
            .mark_auth_failed(bob_scope, first.id, first.revision)
            .await
            .unwrap()
    );
    assert_eq!(
        store.get(ada_scope, first.id).await.unwrap().status,
        KeyStatus::Unchecked
    );

    // Rotation moves the revision, so the old revision can no longer mark the key.
    let rotated = store
        .rotate(
            ada_scope,
            first.id,
            first.revision,
            &SecretString::from("sk-rotated-1234567890abcdef"),
            KeyStatus::Valid,
            None,
        )
        .await
        .unwrap();
    assert_eq!(rotated.revision, first.revision + 1);
    assert!(
        !store
            .mark_auth_failed(ada_scope, first.id, first.revision)
            .await
            .unwrap()
    );
    assert_eq!(
        store.get(ada_scope, first.id).await.unwrap().status,
        KeyStatus::Valid
    );

    // A team member without an owner role can mark a team key as failed.
    assert!(
        store
            .mark_auth_failed(team_member_scope, team_key.id, team_key.revision)
            .await
            .unwrap()
    );
    assert_eq!(
        store
            .get(team_owner_scope, team_key.id)
            .await
            .unwrap()
            .status,
        KeyStatus::AuthFailed
    );
}
