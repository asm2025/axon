//! `ProviderKeys`, `AdminProviders`, `ProviderRegistry` and the fake provider's behavior.

#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axon_config::{AddressPolicy, AllowedHost};
use axon_core::gateway::Content;
use axon_core::{
    Actor, Clock, IdGenerator, KeyStatus, ManualClock, OwnerScope, SequentialIdGenerator,
    SystemIdGenerator, TeamId, TeamRole, UserId, UserRole, UserStatus,
};
use axon_crypto::Keyring;
use axon_data::audit::AuditLog;
use axon_data::credentials::CredentialRow;
use axon_data::teams::{self, TeamRow};
use axon_data::users::{self, NewUser, Profile, UserRow};
use axon_keys::{CreateStoredKey, KeyStore};
use axon_router::testkit::{
    CheckBehavior, FakeProvider, account_and_secret, api_key, custom, keyless,
    optional_secret_with_notice, personal_only,
};
use axon_router::{
    AdminProviders, CreateKeyInput, KEY_CHECK_TIMEOUT, KeyFieldKind, KeyFieldSpec,
    OpenedCredential, ProviderDescriptor, ProviderError, ProviderKeys, ProviderRegistry,
    RegistryError, RouterError, UpdateKeyInput,
};
use secrecy::{ExposeSecret, SecretString};
use sqlx::PgPool;
use time::OffsetDateTime;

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

    fn clock(&self) -> Arc<dyn Clock> {
        Arc::new(self.clock.clone())
    }

    fn store(&self, pool: &PgPool, keyring: Keyring) -> KeyStore {
        KeyStore::new(
            pool.clone(),
            Arc::new(keyring),
            Arc::clone(&self.ids),
            self.clock(),
            Arc::clone(&self.audit),
        )
    }

    fn keys(
        &self,
        pool: &PgPool,
        registry: &Arc<ProviderRegistry>,
        keyring: Keyring,
        address_policy: AddressPolicy,
    ) -> ProviderKeys {
        ProviderKeys::new(
            self.store(pool, keyring),
            Arc::clone(registry),
            pool.clone(),
            self.clock(),
            address_policy,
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

fn fake(descriptor: ProviderDescriptor) -> Arc<FakeProvider> {
    Arc::new(FakeProvider::new(descriptor))
}

fn registry_of(providers: Vec<Arc<FakeProvider>>) -> Arc<ProviderRegistry> {
    let mut registry = ProviderRegistry::new();
    for provider in providers {
        registry.register(provider).unwrap();
    }
    Arc::new(registry)
}

fn config(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|&(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
}

fn secret(text: &str) -> SecretString {
    SecretString::from(text.to_owned())
}

fn empty_update<'a>() -> UpdateKeyInput<'a> {
    UpdateKeyInput {
        label: None,
        is_default: None,
        config: None,
        secret: None,
        settings: None,
    }
}

fn validation_text(err: &RouterError) -> &'static str {
    match err {
        RouterError::Validation(text) => text,
        other => panic!("expected validation, got {other:?}"),
    }
}

async fn enable_provider(pool: &PgPool, id: &str) {
    sqlx::query(
        "INSERT INTO providers (id, enabled, experimental) VALUES ($1, true, false)
         ON CONFLICT (id) DO UPDATE SET enabled = true",
    )
    .bind(id)
    .execute(pool)
    .await
    .unwrap();
}

async fn set_provider_enabled(pool: &PgPool, id: &str, enabled: bool) {
    sqlx::query("UPDATE providers SET enabled = $2 WHERE id = $1")
        .bind(id)
        .bind(enabled)
        .execute(pool)
        .await
        .unwrap();
}

async fn provider_enabled(pool: &PgPool, id: &str) -> Option<bool> {
    sqlx::query_scalar("SELECT enabled FROM providers WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await
        .unwrap()
}

async fn provider_experimental(pool: &PgPool, id: &str) -> Option<bool> {
    sqlx::query_scalar("SELECT experimental FROM providers WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await
        .unwrap()
}

async fn audit_count(pool: &PgPool, kind: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE kind = $1")
        .bind(kind)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn insert_user(pool: &PgPool, name: &str, role: UserRole, status: UserStatus) -> UserRow {
    let user = NewUser {
        id: UserId::generate(&SystemIdGenerator),
        issuer: "https://issuer.test".to_owned(),
        subject: name.to_owned(),
        profile: Profile {
            email: Some(format!("{name}@example.test")),
            email_verified: false,
            display_name: name.to_owned(),
        },
        role,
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

async fn create_key(
    keys: &ProviderKeys,
    scope: OwnerScope,
    provider_id: &str,
    label: &str,
    secret: Option<&SecretString>,
    config: &BTreeMap<String, String>,
) -> Result<CredentialRow, RouterError> {
    create_key_with_notice(keys, scope, provider_id, label, secret, config, false).await
}

async fn create_key_with_notice(
    keys: &ProviderKeys,
    scope: OwnerScope,
    provider_id: &str,
    label: &str,
    secret: Option<&SecretString>,
    config: &BTreeMap<String, String>,
    accept_notice: bool,
) -> Result<CredentialRow, RouterError> {
    let input = CreateKeyInput {
        provider_id,
        label,
        secret,
        config,
        accept_notice,
        settings: None,
    };
    keys.create(scope, &input).await
}

#[test]
fn registry_rejects_bad_descriptors() {
    let mut registry = ProviderRegistry::new();
    registry.register(fake(api_key())).unwrap();
    assert!(matches!(
        registry.register(fake(api_key())),
        Err(RegistryError::DuplicateProviderId)
    ));

    let mut empty_id = api_key();
    empty_id.id = "";
    assert!(matches!(
        registry.register(fake(empty_id)),
        Err(RegistryError::EmptyProviderId)
    ));

    let mut two_secrets = api_key();
    two_secrets.id = "two-secrets";
    two_secrets.key_fields.push(KeyFieldSpec {
        name: "second",
        label: "Second",
        kind: KeyFieldKind::Secret,
        required: false,
        recheck_on_change: false,
        require_secret_on_change: false,
    });
    assert!(matches!(
        registry.register(fake(two_secrets)),
        Err(RegistryError::MultipleSecretFields)
    ));

    let mut empty_name = api_key();
    empty_name.id = "empty-name";
    empty_name.key_fields.push(KeyFieldSpec {
        name: "",
        label: "Empty",
        kind: KeyFieldKind::Text,
        required: false,
        recheck_on_change: false,
        require_secret_on_change: false,
    });
    assert!(matches!(
        registry.register(fake(empty_name)),
        Err(RegistryError::EmptyFieldName)
    ));

    let mut repeated_name = api_key();
    repeated_name.id = "repeated-name";
    repeated_name.key_fields.push(KeyFieldSpec {
        name: "api_key",
        label: "Repeated",
        kind: KeyFieldKind::Text,
        required: false,
        recheck_on_change: false,
        require_secret_on_change: false,
    });
    assert!(matches!(
        registry.register(fake(repeated_name)),
        Err(RegistryError::DuplicateFieldName)
    ));

    let mut sorted = ProviderRegistry::new();
    for id in ["zeta", "alpha", "mid"] {
        let mut descriptor = api_key();
        descriptor.id = id;
        sorted.register(fake(descriptor)).unwrap();
    }
    let ids: Vec<&str> = sorted.descriptors().map(|d| d.id).collect();
    assert_eq!(ids, ["alpha", "mid", "zeta"]);
    let iterated: Vec<&str> = sorted.iter().map(|p| p.descriptor().id).collect();
    assert_eq!(iterated, ["alpha", "mid", "zeta"]);
    assert!(sorted.get("mid").is_some());
    assert!(sorted.get("missing").is_none());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn create_and_rotate_handle_refused_unreachable_notice_disabled_and_personal_only(
    pool: PgPool,
) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let aihorde = fake(optional_secret_with_notice());
    let kaggle = fake(personal_only());
    let ollama = fake(keyless());
    let registry = registry_of(vec![
        Arc::clone(&groq),
        Arc::clone(&aihorde),
        Arc::clone(&kaggle),
        Arc::clone(&ollama),
    ]);
    for id in ["groq", "aihorde", "kaggle", "ollama"] {
        enable_provider(&pool, id).await;
    }
    let alice = insert_user(&pool, "alice", UserRole::Member, UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let keys = shared.keys(&pool, &registry, v1(), AddressPolicy::default());
    let store = shared.store(&pool, v1());
    let cfg = BTreeMap::new();
    let good = secret("sk-valid-1234567890abcdef");

    let valid = create_key(&keys, scope, "groq", "valid", Some(&good), &cfg)
        .await
        .unwrap();
    assert_eq!(valid.status, KeyStatus::Valid);
    assert!(valid.checked_at.is_some());

    for behavior in [CheckBehavior::AuthFailed, CheckBehavior::Rejected] {
        groq.set_check_behavior(behavior);
        let before = keys.list(scope).await.unwrap().len();
        let err = create_key(&keys, scope, "groq", "refused", Some(&good), &cfg)
            .await
            .unwrap_err();
        assert!(
            matches!(err, RouterError::Validation(_)),
            "{behavior:?}: {err:?}"
        );
        assert_eq!(keys.list(scope).await.unwrap().len(), before);
    }

    groq.set_check_behavior(CheckBehavior::Ok);
    let target = create_key(&keys, scope, "groq", "rotate target", Some(&good), &cfg)
        .await
        .unwrap();
    let replacement = secret("sk-other-0987654321zyxwvu");
    for behavior in [CheckBehavior::AuthFailed, CheckBehavior::Rejected] {
        groq.set_check_behavior(behavior);
        let err = keys
            .rotate(scope, target.id, &replacement)
            .await
            .unwrap_err();
        assert!(
            matches!(err, RouterError::Validation(_)),
            "{behavior:?}: {err:?}"
        );
        let opened = store.open(scope, target.id).await.unwrap().secret.unwrap();
        assert_eq!(opened.expose_secret(), good.expose_secret());
    }

    for (behavior, label) in [
        (CheckBehavior::Transient, "transient"),
        (CheckBehavior::Timeout, "timeout"),
        (CheckBehavior::RateLimited, "rate limited"),
        (CheckBehavior::ModelNotFound, "model not found"),
        (CheckBehavior::ContextLengthExceeded, "context too long"),
    ] {
        groq.set_check_behavior(behavior);
        let row = create_key(&keys, scope, "groq", label, Some(&good), &cfg)
            .await
            .unwrap();
        assert_eq!(row.status, KeyStatus::Unchecked, "{behavior:?}");
        assert!(row.checked_at.is_none(), "{behavior:?}");
    }

    let err = create_key_with_notice(&keys, scope, "aihorde", "no notice", None, &cfg, false)
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::Validation(_)));
    let accepted = create_key_with_notice(&keys, scope, "aihorde", "accepted", None, &cfg, true)
        .await
        .unwrap();
    assert!(!accepted.has_secret);
    assert!(accepted.notice_accepted_at.is_some());

    let bob = insert_user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    let team = create_team(&pool, "eng", bob.id).await;
    let team_scope = team_scope(actor(&bob), team.id);
    let err = create_key(&keys, team_scope, "kaggle", "team", Some(&good), &cfg)
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::Forbidden), "{err:?}");
    let personal = create_key(&keys, scope, "kaggle", "personal", Some(&good), &cfg)
        .await
        .unwrap();
    assert_eq!(personal.status, KeyStatus::Valid);

    let err = create_key(&keys, scope, "ollama", "keyless", None, &cfg)
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::Validation(_)));

    groq.set_check_behavior(CheckBehavior::Ok);
    let target = create_key(&keys, scope, "groq", "disabled target", Some(&good), &cfg)
        .await
        .unwrap();
    let other = create_key(&keys, scope, "groq", "other", Some(&good), &cfg)
        .await
        .unwrap();
    set_provider_enabled(&pool, "groq", false).await;
    let calls = groq.check_calls();
    for err in [
        create_key(&keys, scope, "groq", "off", Some(&good), &cfg)
            .await
            .unwrap_err(),
        keys.rotate(scope, target.id, &replacement)
            .await
            .unwrap_err(),
        keys.check(scope, target.id).await.unwrap_err(),
        keys.update(
            scope,
            other.id,
            &UpdateKeyInput {
                secret: Some(&replacement),
                ..empty_update()
            },
        )
        .await
        .unwrap_err(),
    ] {
        assert!(matches!(err, RouterError::Validation(_)), "{err:?}");
    }
    assert_eq!(groq.check_calls(), calls);
    let unchanged = keys
        .update(
            scope,
            other.id,
            &UpdateKeyInput {
                config: Some(&cfg),
                ..empty_update()
            },
        )
        .await
        .unwrap();
    assert_eq!(unchanged, other);
    let renamed = keys
        .update(
            scope,
            other.id,
            &UpdateKeyInput {
                label: Some("renamed"),
                ..empty_update()
            },
        )
        .await
        .unwrap();
    assert_eq!(renamed.label, "renamed");
    let promoted = keys
        .update(
            scope,
            other.id,
            &UpdateKeyInput {
                is_default: Some(true),
                ..empty_update()
            },
        )
        .await
        .unwrap();
    assert!(promoted.is_default);

    enable_provider(&pool, "ghost").await;
    let err = create_key(&keys, scope, "ghost", "ghost", Some(&good), &cfg)
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::Validation(_)));
    let ghost = store
        .create(
            scope,
            &CreateStoredKey {
                provider_id: "ghost",
                label: "ghost key",
                secret: Some(&good),
                config: &cfg,
                status: KeyStatus::Unchecked,
                checked_at: None,
                notice_accepted_at: None,
                settings: &axon_core::gateway::KeySettings::default(),
            },
        )
        .await
        .unwrap();
    for err in [
        keys.rotate(scope, ghost.id, &replacement)
            .await
            .unwrap_err(),
        keys.check(scope, ghost.id).await.unwrap_err(),
        keys.update(
            scope,
            ghost.id,
            &UpdateKeyInput {
                secret: Some(&replacement),
                ..empty_update()
            },
        )
        .await
        .unwrap_err(),
    ] {
        assert!(matches!(err, RouterError::Validation(_)), "{err:?}");
    }
    let unchanged = keys
        .update(
            scope,
            ghost.id,
            &UpdateKeyInput {
                config: Some(&cfg),
                ..empty_update()
            },
        )
        .await
        .unwrap();
    assert_eq!(unchanged, ghost);
    let renamed = keys
        .update(
            scope,
            ghost.id,
            &UpdateKeyInput {
                label: Some("ghost renamed"),
                ..empty_update()
            },
        )
        .await
        .unwrap();
    assert_eq!(renamed.label, "ghost renamed");
    let promoted = keys
        .update(
            scope,
            ghost.id,
            &UpdateKeyInput {
                is_default: Some(true),
                ..empty_update()
            },
        )
        .await
        .unwrap();
    assert!(promoted.is_default);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn custom_url_change_requires_secret_and_rejects_secret_without_url_change(pool: PgPool) {
    let shared = Shared::new();
    let custom_fake = fake(custom());
    let cloudflare_fake = fake(account_and_secret());
    let groq_fake = fake(api_key());
    let registry = registry_of(vec![
        Arc::clone(&custom_fake),
        Arc::clone(&cloudflare_fake),
        Arc::clone(&groq_fake),
    ]);
    for id in ["custom", "cloudflare", "groq"] {
        enable_provider(&pool, id).await;
    }
    let alice = insert_user(&pool, "alice", UserRole::Member, UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let policy = AddressPolicy::default();
    let keys = shared.keys(&pool, &registry, v1(), policy);
    let store = shared.store(&pool, v1());
    let good = secret("sk-custom-1234567890abcdef");

    for refused in [
        "https://10.0.0.1/v1",
        "http://api.example.test/v1",
        "http://10.0.0.1/v1",
    ] {
        let cfg = config(&[("base_url", refused)]);
        let err = create_key(&keys, scope, "custom", "refused url", Some(&good), &cfg)
            .await
            .unwrap_err();
        assert!(
            matches!(err, RouterError::Validation(_)),
            "{refused}: {err:?}"
        );
    }

    let allowlisted = AddressPolicy::new(vec!["10.0.0.1".parse::<AllowedHost>().unwrap()]);
    let allowed_keys = shared.keys(&pool, &registry, v1(), allowlisted);
    let allowed_cfg = config(&[("base_url", "https://10.0.0.1/v1")]);
    create_key(
        &allowed_keys,
        scope,
        "custom",
        "allowed",
        Some(&good),
        &allowed_cfg,
    )
    .await
    .unwrap();

    let url_a = "https://api.example.test/v1";
    let url_b = "https://other.example.test/v1";
    let cfg_a = config(&[("base_url", url_a)]);
    let cfg_b = config(&[("base_url", url_b)]);
    let key = create_key(&keys, scope, "custom", "custom", Some(&good), &cfg_a)
        .await
        .unwrap();

    let calls = custom_fake.check_calls();
    let replacement = secret("sk-new-1234567890abcdef");
    let err = keys
        .update(
            scope,
            key.id,
            &UpdateKeyInput {
                config: Some(&cfg_b),
                ..empty_update()
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::Validation(_)), "{err:?}");
    assert_eq!(custom_fake.check_calls(), calls);

    let err = keys
        .update(
            scope,
            key.id,
            &UpdateKeyInput {
                secret: Some(&replacement),
                ..empty_update()
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::Validation(_)), "{err:?}");
    assert_eq!(custom_fake.check_calls(), calls);

    let err = keys
        .update(
            scope,
            key.id,
            &UpdateKeyInput {
                config: Some(&cfg_a),
                secret: Some(&replacement),
                ..empty_update()
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::Validation(_)), "{err:?}");
    assert_eq!(custom_fake.check_calls(), calls);

    let rotated_before = audit_count(&pool, "provider_key_rotated").await;
    let updated = keys
        .update(
            scope,
            key.id,
            &UpdateKeyInput {
                config: Some(&cfg_b),
                secret: Some(&replacement),
                ..empty_update()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        updated.config.get("base_url").map(String::as_str),
        Some(url_b)
    );
    assert_eq!(custom_fake.check_calls(), calls + 1);
    assert_eq!(
        custom_fake.last_secret().unwrap().expose_secret(),
        replacement.expose_secret()
    );
    assert_eq!(custom_fake.last_config(), Some(cfg_b.clone()));
    assert_eq!(
        audit_count(&pool, "provider_key_rotated").await,
        rotated_before + 1
    );
    let opened = store.open(scope, key.id).await.unwrap().secret.unwrap();
    assert_eq!(opened.expose_secret(), replacement.expose_secret());

    let keyless = create_key(&keys, scope, "custom", "keyless custom", None, &cfg_a)
        .await
        .unwrap();
    assert!(!keyless.has_secret);
    let calls = custom_fake.check_calls();
    let updated = keys
        .update(
            scope,
            keyless.id,
            &UpdateKeyInput {
                config: Some(&cfg_b),
                ..empty_update()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        updated.config.get("base_url").map(String::as_str),
        Some(url_b)
    );
    assert_eq!(custom_fake.check_calls(), calls + 1);
    assert_eq!(custom_fake.last_config(), Some(cfg_b.clone()));
    assert_eq!(updated.status, KeyStatus::Valid);

    let cf_secret = secret("sk-cloudflare-1234567890abcdef");
    let cf_cfg = config(&[("account_id", "acct-1")]);
    let cf_key = create_key(&keys, scope, "cloudflare", "cf", Some(&cf_secret), &cf_cfg)
        .await
        .unwrap();
    let cf_new = config(&[("account_id", "acct-2")]);
    cloudflare_fake.set_check_behavior(CheckBehavior::AuthFailed);
    let err = keys
        .update(
            scope,
            cf_key.id,
            &UpdateKeyInput {
                config: Some(&cf_new),
                ..empty_update()
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::Validation(_)), "{err:?}");
    let stored = keys.get(scope, cf_key.id).await.unwrap();
    assert_eq!(
        stored.config.get("account_id").map(String::as_str),
        Some("acct-1")
    );
    assert_eq!(stored.status, KeyStatus::Valid);
    assert_eq!(
        cloudflare_fake.last_secret().unwrap().expose_secret(),
        cf_secret.expose_secret()
    );
    assert_eq!(cloudflare_fake.last_config(), Some(cf_new.clone()));

    cloudflare_fake.set_check_behavior(CheckBehavior::Transient);
    let updated = keys
        .update(
            scope,
            cf_key.id,
            &UpdateKeyInput {
                config: Some(&cf_new),
                ..empty_update()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        updated.config.get("account_id").map(String::as_str),
        Some("acct-2")
    );
    assert_eq!(cloudflare_fake.last_config(), Some(cf_new.clone()));
    assert_eq!(updated.status, KeyStatus::Unchecked);
    assert!(updated.checked_at.is_none());

    let calls = cloudflare_fake.check_calls();
    let cf_newer = config(&[("account_id", "acct-3")]);
    let err = keys
        .update(
            scope,
            cf_key.id,
            &UpdateKeyInput {
                config: Some(&cf_newer),
                secret: Some(&replacement),
                ..empty_update()
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::Validation(_)), "{err:?}");
    assert_eq!(cloudflare_fake.check_calls(), calls);

    groq_fake.set_check_behavior(CheckBehavior::Ok);
    let groq_key = create_key(&keys, scope, "groq", "groq", Some(&good), &BTreeMap::new())
        .await
        .unwrap();
    let calls = groq_fake.check_calls();
    let err = keys
        .update(
            scope,
            groq_key.id,
            &UpdateKeyInput {
                secret: Some(&replacement),
                ..empty_update()
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::Validation(_)), "{err:?}");
    assert_eq!(groq_fake.check_calls(), calls);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn patch_without_a_change(pool: PgPool) {
    let shared = Shared::new();
    let custom_fake = fake(custom());
    let registry = registry_of(vec![Arc::clone(&custom_fake)]);
    enable_provider(&pool, "custom").await;
    let alice = insert_user(&pool, "alice", UserRole::Member, UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let keys = shared.keys(&pool, &registry, v1(), AddressPolicy::default());
    let good = secret("sk-patch-1234567890abcdef");
    let stored_cfg = config(&[("base_url", "https://api.example.test/v1")]);
    let key = create_key(&keys, scope, "custom", "custom", Some(&good), &stored_cfg)
        .await
        .unwrap();

    let err = keys
        .update(scope, key.id, &empty_update())
        .await
        .unwrap_err();
    assert_eq!(validation_text(&err), "the patch changes nothing");

    let calls = custom_fake.check_calls();
    let unchanged = keys
        .update(
            scope,
            key.id,
            &UpdateKeyInput {
                config: Some(&stored_cfg),
                ..empty_update()
            },
        )
        .await
        .unwrap();
    assert_eq!(custom_fake.check_calls(), calls);
    assert_eq!(unchanged.revision, key.revision);
    assert_eq!(unchanged, key);

    let replacement = secret("sk-new-1234567890abcdef");
    let err = keys
        .update(
            scope,
            key.id,
            &UpdateKeyInput {
                config: Some(&stored_cfg),
                secret: Some(&replacement),
                ..empty_update()
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::Validation(_)), "{err:?}");
    assert_eq!(custom_fake.check_calls(), calls);

    let slash_cfg = config(&[("base_url", "https://api.example.test/v1/")]);
    let err = keys
        .update(
            scope,
            key.id,
            &UpdateKeyInput {
                config: Some(&slash_cfg),
                ..empty_update()
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::Validation(_)), "{err:?}");
    assert_eq!(custom_fake.check_calls(), calls);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn rotate_replaces_a_secret_that_cannot_be_opened(pool: PgPool) {
    let shared = Shared::new();
    let custom_fake = fake(custom());
    let registry = registry_of(vec![Arc::clone(&custom_fake)]);
    enable_provider(&pool, "custom").await;
    let alice = insert_user(&pool, "alice", UserRole::Member, UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let keys = shared.keys(&pool, &registry, v1(), AddressPolicy::default());
    let cfg = config(&[("base_url", "https://api.example.test/v1")]);
    let good = secret("sk-v1-1234567890abcdefghij");
    let key = create_key(&keys, scope, "custom", "v1 key", Some(&good), &cfg)
        .await
        .unwrap();

    let v2_keys = shared.keys(&pool, &registry, v2_only(), AddressPolicy::default());
    let err = v2_keys.check(scope, key.id).await.unwrap_err();
    assert!(matches!(err, RouterError::Internal(_)), "{err:?}");

    let new_secret = secret("sk-v2-0987654321zyxwvutsrq");
    let rotated = v2_keys.rotate(scope, key.id, &new_secret).await.unwrap();
    assert_eq!(rotated.status, KeyStatus::Valid);
    let store_v2 = shared.store(&pool, v2_only());
    let opened = store_v2.open(scope, key.id).await.unwrap().secret.unwrap();
    assert_eq!(opened.expose_secret(), new_secret.expose_secret());

    custom_fake.set_check_behavior(CheckBehavior::Ok);
    let second = create_key(&keys, scope, "custom", "v1 patch key", Some(&good), &cfg)
        .await
        .unwrap();
    let patch_secret = secret("sk-patch-0987654321zyxwvutsrq");
    let moved = config(&[("base_url", "https://moved.example.test/v1")]);
    let updated = v2_keys
        .update(
            scope,
            second.id,
            &UpdateKeyInput {
                config: Some(&moved),
                secret: Some(&patch_secret),
                ..empty_update()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        updated.config.get("base_url").map(String::as_str),
        Some("https://moved.example.test/v1")
    );
    let opened = store_v2
        .open(scope, second.id)
        .await
        .unwrap()
        .secret
        .unwrap();
    assert_eq!(opened.expose_secret(), patch_secret.expose_secret());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn check_updates_status_on_existing_key(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&groq)]);
    enable_provider(&pool, "groq").await;
    let alice = insert_user(&pool, "alice", UserRole::Member, UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let keys = shared.keys(&pool, &registry, v1(), AddressPolicy::default());
    let good = secret("sk-check-1234567890abcdef");
    let created = create_key(&keys, scope, "groq", "main", Some(&good), &BTreeMap::new())
        .await
        .unwrap();
    assert_eq!(created.status, KeyStatus::Valid);
    assert_eq!(created.checked_at, Some(t0()));

    shared.clock.advance(time::Duration::seconds(10));
    groq.set_check_behavior(CheckBehavior::AuthFailed);
    let failed = keys.check(scope, created.id).await.unwrap();
    assert_eq!(failed.status, KeyStatus::AuthFailed);
    assert_eq!(failed.checked_at, Some(t0() + time::Duration::seconds(10)));

    shared.clock.advance(time::Duration::seconds(10));
    groq.set_check_behavior(CheckBehavior::Transient);
    let unchecked = keys.check(scope, created.id).await.unwrap();
    assert_eq!(unchecked.status, KeyStatus::Unchecked);
    assert_eq!(
        unchecked.checked_at,
        Some(t0() + time::Duration::seconds(20))
    );

    shared.clock.advance(time::Duration::seconds(10));
    groq.set_check_behavior(CheckBehavior::Ok);
    let valid = keys.check(scope, created.id).await.unwrap();
    assert_eq!(valid.status, KeyStatus::Valid);
    assert_eq!(valid.checked_at, Some(t0() + time::Duration::seconds(30)));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn delete_succeeds_even_when_provider_disabled_or_unregistered(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&groq)]);
    enable_provider(&pool, "groq").await;
    let alice = insert_user(&pool, "alice", UserRole::Member, UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let keys = shared.keys(&pool, &registry, v1(), AddressPolicy::default());
    let store = shared.store(&pool, v1());
    let good = secret("sk-delete-1234567890abcdef");
    let key = create_key(&keys, scope, "groq", "main", Some(&good), &BTreeMap::new())
        .await
        .unwrap();
    set_provider_enabled(&pool, "groq", false).await;
    let deleted = keys.delete(scope, key.id).await.unwrap();
    assert_eq!(deleted.id, key.id);

    enable_provider(&pool, "ghost").await;
    let ghost = store
        .create(
            scope,
            &CreateStoredKey {
                provider_id: "ghost",
                label: "ghost",
                secret: Some(&good),
                config: &BTreeMap::new(),
                status: KeyStatus::Unchecked,
                checked_at: None,
                notice_accepted_at: None,
                settings: &axon_core::gateway::KeySettings::default(),
            },
        )
        .await
        .unwrap();
    let deleted = keys.delete(scope, ghost.id).await.unwrap();
    assert_eq!(deleted.id, ghost.id);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn config_and_secret_input_rules(pool: PgPool) {
    let shared = Shared::new();
    let custom_fake = fake(custom());
    let groq_fake = fake(api_key());
    let mut extended_desc = custom();
    extended_desc.id = "extended";
    extended_desc.display_name = "Extended";
    extended_desc.key_fields.push(KeyFieldSpec {
        name: "region",
        label: "Region",
        kind: KeyFieldKind::Text,
        required: false,
        recheck_on_change: false,
        require_secret_on_change: false,
    });
    let extended_fake = fake(extended_desc);
    let mut textonly_desc = api_key();
    textonly_desc.id = "textonly";
    textonly_desc.display_name = "Text only";
    textonly_desc.key_fields = vec![KeyFieldSpec {
        name: "endpoint",
        label: "Endpoint",
        kind: KeyFieldKind::Text,
        required: true,
        recheck_on_change: false,
        require_secret_on_change: false,
    }];
    let textonly_fake = fake(textonly_desc);
    let registry = registry_of(vec![
        Arc::clone(&custom_fake),
        Arc::clone(&groq_fake),
        Arc::clone(&extended_fake),
        Arc::clone(&textonly_fake),
    ]);
    for id in ["custom", "groq", "extended", "textonly"] {
        enable_provider(&pool, id).await;
    }
    let alice = insert_user(&pool, "alice", UserRole::Member, UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let keys = shared.keys(&pool, &registry, v1(), AddressPolicy::default());
    let store = shared.store(&pool, v1());
    let good = secret("sk-rules-1234567890abcdef");
    let valid_cfg = config(&[("base_url", "https://api.example.test/v1")]);
    let existing = create_key(&keys, scope, "custom", "existing", Some(&good), &valid_cfg)
        .await
        .unwrap();

    let long_value = format!("https://api.example.test/{}", "x".repeat(2050));
    let cases: Vec<(BTreeMap<String, String>, Vec<&str>)> = vec![
        (
            config(&[
                ("base_url", "https://api.example.test/v1"),
                ("MYSTERY_FIELD", "MYSTERY_VALUE"),
            ]),
            vec!["MYSTERY_FIELD", "MYSTERY_VALUE"],
        ),
        (
            config(&[
                ("base_url", "https://api.example.test/v1"),
                ("api_key", "SENTINEL_CONFIG_VALUE"),
            ]),
            vec!["api_key", "SENTINEL_CONFIG_VALUE"],
        ),
        (config(&[]), vec!["base_url"]),
        (config(&[("base_url", "   ")]), vec!["base_url"]),
        (
            config(&[("base_url", &long_value)]),
            vec!["base_url", long_value.as_str()],
        ),
        (
            config(&[("base_url", "https://api.example.test/\u{7}")]),
            vec!["base_url", "api.example.test"],
        ),
    ];
    let calls = custom_fake.check_calls();
    for (bad, forbidden) in &cases {
        let err = create_key(&keys, scope, "custom", "bad", Some(&good), bad)
            .await
            .unwrap_err();
        let text = validation_text(&err);
        for token in forbidden {
            assert!(!text.contains(token), "{text:?} holds {token:?}");
        }
        let err = keys
            .update(
                scope,
                existing.id,
                &UpdateKeyInput {
                    config: Some(bad),
                    ..empty_update()
                },
            )
            .await
            .unwrap_err();
        let text = validation_text(&err);
        for token in forbidden {
            assert!(!text.contains(token), "{text:?} holds {token:?}");
        }
    }
    assert_eq!(custom_fake.check_calls(), calls);

    let long_secret = format!("sk-{}", "x".repeat(4100));
    for (index, (bad_secret, forbidden)) in [
        (secret("   "), "   "),
        (secret("sk-\nvalue"), "sk-\nvalue"),
        (secret(&long_secret), long_secret.as_str()),
    ]
    .into_iter()
    .enumerate()
    {
        let err = create_key(
            &keys,
            scope,
            "custom",
            "bad secret",
            Some(&bad_secret),
            &valid_cfg,
        )
        .await
        .unwrap_err();
        let text = validation_text(&err);
        assert!(!text.contains("api_key"));
        assert!(
            !text.contains(forbidden),
            "the validation text holds the secret at index {index}"
        );
    }
    let moved_cfg = config(&[("base_url", "https://moved.example.test/v1")]);
    let bad_patch_secret = secret("   ");
    let err = keys
        .update(
            scope,
            existing.id,
            &UpdateKeyInput {
                config: Some(&moved_cfg),
                secret: Some(&bad_patch_secret),
                ..empty_update()
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::Validation(_)), "{err:?}");

    let spaced = secret("   sk-1234567890abcdefghij  ");
    let trimmed = "sk-1234567890abcdefghij";
    let row = create_key(
        &keys,
        scope,
        "groq",
        "spaced",
        Some(&spaced),
        &BTreeMap::new(),
    )
    .await
    .unwrap();
    assert_eq!(row.hint.as_deref(), Some("sk-1...ghij"));
    assert_eq!(groq_fake.last_secret().unwrap().expose_secret(), trimmed);
    let opened = store.open(scope, row.id).await.unwrap().secret.unwrap();
    assert_eq!(opened.expose_secret(), trimmed);

    let ext_cfg = config(&[
        ("base_url", "https://api.example.test/v1"),
        ("region", "us"),
    ]);
    let ext = create_key(&keys, scope, "extended", "ext", Some(&good), &ext_cfg)
        .await
        .unwrap();
    let ext_new = config(&[("base_url", "https://api.example.test/v1")]);
    let updated = keys
        .update(
            scope,
            ext.id,
            &UpdateKeyInput {
                config: Some(&ext_new),
                ..empty_update()
            },
        )
        .await
        .unwrap();
    assert_eq!(updated.config, ext_new);
    assert!(!updated.config.contains_key("region"));

    let err = create_key(
        &keys,
        scope,
        "textonly",
        "with secret",
        Some(&good),
        &config(&[("endpoint", "https://endpoint.test")]),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, RouterError::Validation(_)), "{err:?}");
    let no_secret = create_key(
        &keys,
        scope,
        "textonly",
        "no secret",
        None,
        &config(&[("endpoint", "https://endpoint.test")]),
    )
    .await
    .unwrap();
    assert!(!no_secret.has_secret);
    let err = keys.rotate(scope, no_secret.id, &good).await.unwrap_err();
    assert!(matches!(err, RouterError::Validation(_)), "{err:?}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_key_changed_during_its_check_is_not_overwritten(pool: PgPool) {
    let shared = Shared::new();
    let custom_fake = fake(custom());
    let registry = registry_of(vec![Arc::clone(&custom_fake)]);
    enable_provider(&pool, "custom").await;
    let alice = insert_user(&pool, "alice", UserRole::Member, UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let keys = shared.keys(&pool, &registry, v1(), AddressPolicy::default());
    let store = shared.store(&pool, v1());
    let good = secret("sk-gate-1234567890abcdef");
    let cfg_a = config(&[("base_url", "https://api.example.test/v1")]);
    let key = create_key(&keys, scope, "custom", "gate", Some(&good), &cfg_a)
        .await
        .unwrap();
    let moved = config(&[("base_url", "https://moved.example.test/v1")]);
    let patch_secret = secret("sk-patch-1234567890abcdef");

    custom_fake.set_check_behavior(CheckBehavior::Gate);
    let id = key.id;
    let rotate_keys = keys.clone();
    let rotate_secret = secret("sk-rotate-0987654321zyxwvu");
    let handle = tokio::spawn(async move { rotate_keys.rotate(scope, id, &rotate_secret).await });
    custom_fake.wait_until_gate().await;
    let updated = keys
        .update(
            scope,
            id,
            &UpdateKeyInput {
                config: Some(&moved),
                secret: Some(&patch_secret),
                ..empty_update()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        updated.config.get("base_url").map(String::as_str),
        Some("https://moved.example.test/v1")
    );
    custom_fake.release_gate();
    // Well under `KEY_CHECK_TIMEOUT`: the released gate ends the check, not its time limit.
    let result = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(result, Err(RouterError::Conflict)), "{result:?}");
    let stored = keys.get(scope, id).await.unwrap();
    assert_eq!(
        stored.config.get("base_url").map(String::as_str),
        Some("https://moved.example.test/v1")
    );
    let opened = store.open(scope, id).await.unwrap().secret.unwrap();
    assert_eq!(opened.expose_secret(), patch_secret.expose_secret());

    custom_fake.set_check_behavior(CheckBehavior::Ok);
    let second = create_key(&keys, scope, "custom", "gate check", Some(&good), &cfg_a)
        .await
        .unwrap();
    let second_id = second.id;
    let second_revision = second.revision;
    custom_fake.set_check_behavior(CheckBehavior::Gate);
    let check_keys = keys.clone();
    let handle = tokio::spawn(async move { check_keys.check(scope, second_id).await });
    custom_fake.wait_until_gate().await;
    let rotated_secret = secret("sk-second-0987654321zyxwvu");
    let rotated = keys
        .rotate(scope, second_id, &rotated_secret)
        .await
        .unwrap();
    assert_eq!(rotated.status, KeyStatus::Valid);
    assert_eq!(rotated.revision, second_revision + 1);
    custom_fake.set_check_behavior(CheckBehavior::AuthFailed);
    custom_fake.release_gate();
    let result = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(result, Err(RouterError::Conflict)), "{result:?}");
    let stored = keys.get(scope, second_id).await.unwrap();
    assert_eq!(stored.status, KeyStatus::Valid);
    assert_eq!(stored.revision, second_revision + 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_older_check_does_not_overwrite_a_newer_one(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&groq)]);
    enable_provider(&pool, "groq").await;
    let alice = insert_user(&pool, "alice", UserRole::Member, UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let keys = shared.keys(&pool, &registry, v1(), AddressPolicy::default());
    let good = secret("sk-overlap-1234567890abcdef");
    let id = create_key(&keys, scope, "groq", "main", Some(&good), &BTreeMap::new())
        .await
        .unwrap()
        .id;

    shared.clock.advance(time::Duration::seconds(10));
    groq.set_check_behavior(CheckBehavior::Gate);
    let older_keys = keys.clone();
    let older = tokio::spawn(async move { older_keys.check(scope, id).await });
    groq.wait_until_gate().await;

    shared.clock.advance(time::Duration::seconds(10));
    let newer = keys.check(scope, id).await.unwrap();
    assert_eq!(newer.status, KeyStatus::Valid);
    assert_eq!(newer.checked_at, Some(t0() + time::Duration::seconds(20)));

    shared.clock.advance(time::Duration::seconds(10));
    groq.set_check_behavior(CheckBehavior::AuthFailed);
    groq.release_gate();
    let result = tokio::time::timeout(Duration::from_secs(5), older)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(result, Err(RouterError::Conflict)), "{result:?}");
    assert_eq!(keys.get(scope, id).await.unwrap(), newer);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_hanging_provider_saves_the_key_as_unchecked(pool: PgPool) {
    assert!(KEY_CHECK_TIMEOUT < Duration::from_secs(30));
    let shared = Shared::new();
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&groq)]);
    enable_provider(&pool, "groq").await;
    let alice = insert_user(&pool, "alice", UserRole::Member, UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let keys = shared
        .keys(&pool, &registry, v1(), AddressPolicy::default())
        .with_check_timeout(Duration::from_millis(50));
    let good = secret("sk-hang-1234567890abcdef");
    groq.set_check_behavior(CheckBehavior::Hang);
    let created = create_key(&keys, scope, "groq", "hang", Some(&good), &BTreeMap::new())
        .await
        .unwrap();
    assert_eq!(created.status, KeyStatus::Unchecked);
    assert!(created.checked_at.is_none());
    let replacement = secret("sk-hang2-0987654321zyxwvu");
    let rotated = keys.rotate(scope, created.id, &replacement).await.unwrap();
    assert_eq!(rotated.status, KeyStatus::Unchecked);
    assert!(rotated.checked_at.is_none());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn admin_providers_sync_preserves_enabled_and_audits_toggles(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let aihorde = fake(optional_secret_with_notice());
    let registry = registry_of(vec![Arc::clone(&groq), Arc::clone(&aihorde)]);
    let admin = AdminProviders::new(
        pool.clone(),
        Arc::clone(&registry),
        Arc::clone(&shared.audit),
    );
    admin.sync().await.unwrap();
    assert_eq!(provider_enabled(&pool, "groq").await, Some(true));
    assert_eq!(provider_experimental(&pool, "groq").await, Some(false));
    assert_eq!(provider_enabled(&pool, "aihorde").await, Some(false));
    assert_eq!(provider_experimental(&pool, "aihorde").await, Some(true));

    let admin_user = insert_user(&pool, "admin", UserRole::Admin, UserStatus::Active).await;
    let admin_actor = actor(&admin_user);
    let views = admin.list(admin_actor).await.unwrap();
    let ids: Vec<&str> = views.iter().map(|view| view.id.as_str()).collect();
    assert_eq!(ids, ["aihorde", "groq"]);
    let aihorde_view = views.iter().find(|view| view.id == "aihorde").unwrap();
    assert!(!aihorde_view.enabled);
    assert!(aihorde_view.experimental);
    assert_eq!(aihorde_view.display_name, "AI Horde");

    let view = admin.set_enabled(admin_actor, "groq", false).await.unwrap();
    assert!(!view.enabled);
    assert!(!view.experimental);
    assert_eq!(audit_count(&pool, "provider_disabled").await, 1);
    assert_eq!(audit_count(&pool, "provider_enabled").await, 0);
    let (audit_actor, provider): (String, String) = sqlx::query_as(
        "SELECT actor_id::text, details->>'provider' FROM audit_log
         WHERE kind = 'provider_disabled'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audit_actor, admin_user.id.to_string());
    assert_eq!(provider, "groq");

    admin.set_enabled(admin_actor, "groq", false).await.unwrap();
    assert_eq!(audit_count(&pool, "provider_disabled").await, 1);
    admin.sync().await.unwrap();
    assert_eq!(provider_enabled(&pool, "groq").await, Some(false));
    let view = admin.set_enabled(admin_actor, "groq", true).await.unwrap();
    assert!(view.enabled);
    assert_eq!(audit_count(&pool, "provider_enabled").await, 1);
    admin.set_enabled(admin_actor, "groq", true).await.unwrap();
    assert_eq!(audit_count(&pool, "provider_enabled").await, 1);

    let member = insert_user(&pool, "member", UserRole::Member, UserStatus::Active).await;
    let member_actor = actor(&member);
    let err = admin
        .set_enabled(member_actor, "groq", false)
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::Forbidden), "{err:?}");
    let err = admin
        .set_enabled(member_actor, "no-such-provider", false)
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::Forbidden), "{err:?}");
    let err = admin.list(member_actor).await.unwrap_err();
    assert!(matches!(err, RouterError::Forbidden), "{err:?}");

    let disabled_admin =
        insert_user(&pool, "oldadmin", UserRole::Admin, UserStatus::Disabled).await;
    let disabled_actor = actor(&disabled_admin);
    let err = admin
        .set_enabled(disabled_actor, "groq", false)
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::AccountDisabled), "{err:?}");
    assert_eq!(provider_enabled(&pool, "groq").await, Some(true));

    sqlx::query("INSERT INTO providers (id, enabled, experimental) VALUES ('legacy', true, false)")
        .execute(&pool)
        .await
        .unwrap();
    let views = admin.list(admin_actor).await.unwrap();
    assert!(views.iter().all(|view| view.id != "legacy"));
    let err = admin
        .set_enabled(admin_actor, "legacy", false)
        .await
        .unwrap_err();
    assert!(matches!(err, RouterError::NotFound), "{err:?}");
    assert_eq!(provider_enabled(&pool, "legacy").await, Some(true));
}

#[test]
fn provider_errors_and_opened_credentials_redact_secrets_and_messages() {
    let credential = OpenedCredential {
        secret: Some(SecretString::from("sk_SENTINEL_SECRET_VALUE_9999")),
        config: BTreeMap::from([(
            "base_url".to_owned(),
            "https://SENTINEL_CONFIG_VALUE.example".to_owned(),
        )]),
    };
    let debug = format!("{credential:?}");
    assert!(!debug.contains("sk_SENTINEL_SECRET_VALUE_9999"));
    assert!(!debug.contains("SENTINEL_CONFIG_VALUE"));
    assert!(debug.contains("base_url"));
    assert!(debug.contains("[REDACTED]"));

    let error = ProviderError::Rejected {
        message: Content::new("SENTINEL_PROVIDER_MESSAGE_TEXT"),
    };
    let display = error.to_string();
    let debug = format!("{error:?}");
    for text in [display, debug] {
        assert!(!text.contains("SENTINEL_PROVIDER_MESSAGE_TEXT"));
    }
}

fn key_settings(json: serde_json::Value) -> axon_core::gateway::KeySettings {
    serde_json::from_value(json).unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn settings_change_without_a_check_or_a_new_revision(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&groq)]);
    enable_provider(&pool, "groq").await;
    let alice = insert_user(&pool, "alice", UserRole::Member, UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let keys = shared.keys(&pool, &registry, v1(), AddressPolicy::default());
    let cfg = BTreeMap::new();
    let good = secret("sk-valid-1234567890abcdef");
    let row = create_key(&keys, scope, "groq", "k", Some(&good), &cfg)
        .await
        .unwrap();
    let checks = groq.check_calls();

    let settings = key_settings(serde_json::json!({
        "reasoning_efforts": {" high ": null},
        "models": {"m": {"reasoning_efforts": {"low": 4096}}}
    }));
    let updated = keys
        .update(
            scope,
            row.id,
            &UpdateKeyInput {
                label: None,
                is_default: None,
                config: None,
                settings: Some(&settings),
                secret: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(updated.revision, row.revision);
    assert_eq!(updated.status, row.status);
    assert_eq!(groq.check_calls(), checks, "settings run no check");
    assert!(
        updated
            .settings
            .reasoning_efforts
            .as_ref()
            .unwrap()
            .contains_key("high")
    );
    assert_eq!(
        updated.settings.models["m"]
            .reasoning_efforts
            .as_ref()
            .unwrap()["low"],
        Some(axon_core::gateway::EffortValue::Number(4096.into()))
    );

    // Equal settings write nothing.
    let same = keys
        .update(
            scope,
            row.id,
            &UpdateKeyInput {
                label: None,
                is_default: None,
                config: None,
                settings: Some(&updated.settings),
                secret: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(same.updated_at, updated.updated_at);

    // The provider being disabled does not block a settings change.
    sqlx::query("UPDATE providers SET enabled = false WHERE id = 'groq'")
        .execute(&pool)
        .await
        .unwrap();
    let cleared = keys
        .update(
            scope,
            row.id,
            &UpdateKeyInput {
                label: None,
                is_default: None,
                config: None,
                settings: Some(&axon_core::gateway::KeySettings::default()),
                secret: None,
            },
        )
        .await
        .unwrap();
    assert!(cleared.settings.is_empty());

    // An auth_failed key keeps its status.
    sqlx::query("UPDATE providers SET enabled = true WHERE id = 'groq'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE provider_credentials SET status = 'auth_failed' WHERE id = $1")
        .bind(row.id.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    let failed = keys
        .update(
            scope,
            row.id,
            &UpdateKeyInput {
                label: None,
                is_default: None,
                config: None,
                settings: Some(&settings),
                secret: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(failed.status, KeyStatus::AuthFailed);
    assert_eq!(failed.revision, row.revision);

    // The earlier revision still rotates the secret, since settings did not raise it.
    let rotated = keys
        .rotate(scope, row.id, &secret("sk-new-1234567890abcdefgh"))
        .await
        .unwrap();
    assert_eq!(rotated.revision, row.revision + 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn concurrent_settings_and_secret_changes_by_two_team_owners_keep_both(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&groq)]);
    enable_provider(&pool, "groq").await;
    let bob = insert_user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    let alice = insert_user(&pool, "alice", UserRole::Member, UserStatus::Active).await;
    let team = create_team(&pool, "eng", bob.id).await;
    let mut conn = pool.acquire().await.unwrap();
    assert!(
        teams::add_member(&mut conn, team.id, alice.id, TeamRole::Owner)
            .await
            .unwrap()
    );
    drop(conn);
    let scope = team_scope(actor(&bob), team.id);
    let keys = shared.keys(&pool, &registry, v1(), AddressPolicy::default());
    let config = BTreeMap::new();
    let first = secret("sk-first-1234567890abcdef");
    let second = secret("sk-second-1234567890abcde");
    let row = create_key(&keys, scope, "groq", "team", Some(&first), &config)
        .await
        .unwrap();
    let before: Vec<u8> =
        sqlx::query_scalar("SELECT secret FROM provider_credentials WHERE id = $1")
            .bind(row.id.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();

    let settings = key_settings(serde_json::json!({
        "reasoning_efforts": {"high": null}
    }));
    let settings_input = UpdateKeyInput {
        label: None,
        is_default: None,
        config: None,
        settings: Some(&settings),
        secret: None,
    };
    let (settings_result, secret_result) = tokio::join!(
        keys.update(scope, row.id, &settings_input),
        keys.rotate(scope, row.id, &second),
    );
    assert!(
        settings_result.is_ok(),
        "settings change refused: {:?}",
        settings_result.err()
    );
    assert!(
        secret_result.is_ok(),
        "secret change refused or lost: {:?}",
        secret_result.err()
    );
    let stored = keys.get(scope, row.id).await.unwrap();
    assert_eq!(
        stored.revision,
        row.revision + 1,
        "only the secret change raises the revision"
    );
    assert_eq!(stored.status, KeyStatus::Valid);
    assert!(
        stored
            .settings
            .reasoning_efforts
            .as_ref()
            .is_some_and(|levels| levels.contains_key("high")),
        "the settings change was lost"
    );
    let after: Vec<u8> =
        sqlx::query_scalar("SELECT secret FROM provider_credentials WHERE id = $1")
            .bind(row.id.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_ne!(after, before, "the secret change was lost");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn settings_are_validated(pool: PgPool) {
    let shared = Shared::new();
    let custom_fake = fake(custom());
    let registry = registry_of(vec![Arc::clone(&custom_fake)]);
    enable_provider(&pool, "custom").await;
    let alice = insert_user(&pool, "alice", UserRole::Member, UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&alice));
    let keys = shared.keys(&pool, &registry, v1(), AddressPolicy::default());
    let cfg = BTreeMap::from([("base_url".to_owned(), "https://example.test/v1".to_owned())]);
    let row = create_key(
        &keys,
        scope,
        "custom",
        "c",
        Some(&secret("k-1234567890abcdefgh")),
        &cfg,
    )
    .await
    .unwrap();
    let patch = |settings: &axon_core::gateway::KeySettings| {
        let keys = &keys;
        let settings = settings.clone();
        async move {
            keys.update(
                scope,
                row.id,
                &UpdateKeyInput {
                    label: None,
                    is_default: None,
                    config: None,
                    settings: Some(&settings),
                    secret: None,
                },
            )
            .await
        }
    };
    // An own level name is accepted on any provider with a key.
    assert!(
        patch(&key_settings(
            serde_json::json!({"reasoning_efforts": {"ultra": null}})
        ))
        .await
        .is_ok()
    );
    // Duplicate names after trimming.
    assert!(matches!(
        patch(&key_settings(
            serde_json::json!({"reasoning_efforts": {"high": null, " high": null}})
        ))
        .await,
        Err(RouterError::Validation(_))
    ));
    // More than 32 levels.
    let many: serde_json::Map<String, serde_json::Value> = (0..33)
        .map(|i| (format!("l{i}"), serde_json::Value::Null))
        .collect();
    assert!(matches!(
        patch(&key_settings(
            serde_json::json!({"reasoning_efforts": many})
        ))
        .await,
        Err(RouterError::Validation(_))
    ));
    // More than 200 models.
    let models: serde_json::Map<String, serde_json::Value> = (0..201)
        .map(|i| (format!("m{i}"), serde_json::json!({})))
        .collect();
    assert!(matches!(
        patch(&key_settings(serde_json::json!({"models": models}))).await,
        Err(RouterError::Validation(_))
    ));
    // A text value outside the effort-name bounds.
    assert!(matches!(
        patch(&key_settings(
            serde_json::json!({"reasoning_efforts": {"high": ""}})
        ))
        .await,
        Err(RouterError::Validation(_))
    ));
    // A model id over 200 characters.
    let long = "m".repeat(201);
    assert!(matches!(
        patch(&key_settings(serde_json::json!({"models": {long: {}}}))).await,
        Err(RouterError::Validation(_))
    ));
}
