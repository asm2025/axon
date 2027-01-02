//! `Routes`, `ModelCatalog`, the built-in aliases and the per-key model cache.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axon_core::gateway::ModelCapabilities;
use axon_core::{
    Actor, Clock, IdGenerator, KeyStatus, ManualClock, OwnerScope, ProviderCredentialId,
    SequentialIdGenerator, SystemIdGenerator, TeamId, TeamRole, UserId, UserRole, UserStatus,
};
use axon_crypto::Keyring;
use axon_data::audit::AuditLog;
use axon_data::credentials::CredentialRow;
use axon_data::teams::TeamRow;
use axon_data::users::{NewUser, Profile, UserRow};
use axon_data::{teams, users};
use axon_keys::{CreateStoredKey, KeyStore};
use axon_router::testkit::{FakeProvider, ListModelsBehavior, api_key, keyless, personal_only};
use axon_router::{
    Catalog, ModelCatalog, ProviderDescriptor, ProviderError, ProviderModel, ProviderRegistry,
    RouteStepDraft, RouterError, Routes,
};
use secrecy::SecretString;
use sqlx::PgPool;
use time::OffsetDateTime;

const K1: &str = "v1:ERERERERERERERERERERERERERERERERERERERERERE=";

fn t0() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap()
}

fn keyring() -> Keyring {
    Keyring::parse(&[SecretString::from(K1.to_owned())]).unwrap()
}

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

    fn store(&self, pool: &PgPool) -> KeyStore {
        KeyStore::new(
            pool.clone(),
            Arc::new(keyring()),
            Arc::clone(&self.ids),
            self.clock(),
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

fn fake(descriptor: ProviderDescriptor) -> Arc<FakeProvider> {
    Arc::new(FakeProvider::new(descriptor))
}

fn descriptor_with_id(mut descriptor: ProviderDescriptor, id: &'static str) -> ProviderDescriptor {
    descriptor.id = id;
    descriptor
}

fn registry_of(providers: Vec<Arc<FakeProvider>>) -> Arc<ProviderRegistry> {
    let mut registry = ProviderRegistry::new();
    for provider in providers {
        registry.register(provider).unwrap();
    }
    Arc::new(registry)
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
    sqlx::query(
        "INSERT INTO providers (id, enabled, experimental) VALUES ($1, $2, false)
         ON CONFLICT (id) DO UPDATE SET enabled = $2",
    )
    .bind(id)
    .bind(enabled)
    .execute(pool)
    .await
    .unwrap();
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

async fn add_member(pool: &PgPool, team: TeamId, user: UserId, role: TeamRole) {
    let mut conn = pool.acquire().await.unwrap();
    assert!(
        teams::add_member(&mut conn, team, user, role)
            .await
            .unwrap()
    );
}

async fn create_store_key(
    store: &KeyStore,
    scope: OwnerScope,
    provider_id: &str,
    label: &str,
    secret: Option<&SecretString>,
) -> CredentialRow {
    let config = BTreeMap::new();
    store
        .create(
            scope,
            &CreateStoredKey {
                provider_id,
                label,
                secret,
                config: &config,
                status: KeyStatus::Valid,
                checked_at: None,
                notice_accepted_at: None,
                settings: &axon_core::gateway::KeySettings::default(),
            },
        )
        .await
        .unwrap()
}

fn secret(text: &str) -> SecretString {
    SecretString::from(text.to_owned())
}

fn draft(provider_id: &str, model_id: &str) -> RouteStepDraft {
    RouteStepDraft {
        provider_id: provider_id.to_owned(),
        model_id: model_id.to_owned(),
        credential_id: None,
    }
}

fn draft_with_key(
    provider_id: &str,
    model_id: &str,
    credential_id: ProviderCredentialId,
) -> RouteStepDraft {
    RouteStepDraft {
        provider_id: provider_id.to_owned(),
        model_id: model_id.to_owned(),
        credential_id: Some(credential_id),
    }
}

async fn seed_model(
    pool: &PgPool,
    provider_id: &str,
    model_id: &str,
    vision: Option<bool>,
    documents: Option<bool>,
    tools: Option<bool>,
) {
    sqlx::query(
        "INSERT INTO models
             (provider_id, model_id, display_name, vision, documents, tools, json_schema,
              reasoning, context_window, max_output_tokens, source_date)
         VALUES ($1, $2, 'Catalog Model', $3, $4, $5, NULL, NULL, 128000, 4096, '2026-12-31')",
    )
    .bind(provider_id)
    .bind(model_id)
    .bind(vision)
    .bind(documents)
    .bind(tools)
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn routes_crud_built_in_override_and_restore(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini_fake = fake(descriptor_with_id(api_key(), "gemini"));
    let ollama = fake(keyless());
    let kaggle = fake(personal_only());
    let registry = registry_of(vec![
        Arc::clone(&groq),
        Arc::clone(&gemini_fake),
        Arc::clone(&ollama),
        Arc::clone(&kaggle),
    ]);
    for id in ["groq", "gemini", "ollama", "kaggle"] {
        enable_provider(&pool, id).await;
    }
    let ada = insert_user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = insert_user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    let team = create_team(&pool, "Team", ada.id).await;
    add_member(&pool, team.id, bob.id, TeamRole::Member).await;
    let store = shared.store(&pool);
    let ada_scope = OwnerScope::personal(actor(&ada));
    let bob_scope = OwnerScope::personal(actor(&bob));
    let ada_team_scope = team_scope(actor(&ada), team.id);
    let member_scope = team_scope(actor(&bob), team.id);
    let ada_key = create_store_key(
        &store,
        ada_scope,
        "groq",
        "main",
        Some(&secret("sk-ada-1234567890abcdef")),
    )
    .await;
    create_store_key(
        &store,
        bob_scope,
        "groq",
        "main",
        Some(&secret("sk-bob-1234567890abcdef")),
    )
    .await;
    let catalog = Arc::new(Catalog::compiled().unwrap());
    let routes = Routes::new(
        pool.clone(),
        store.clone(),
        Arc::clone(&registry),
        Arc::clone(&shared.ids),
        Arc::clone(&catalog),
    );

    // Built-in aliases reduce to the owner's usable providers: groq has a key; gemini has none,
    // kaggle is personal-only, ollama has no step in the compiled aliases.
    let listed = routes.list(ada_scope).await.unwrap();
    let aliases: Vec<&str> = listed.iter().map(|route| route.alias.as_str()).collect();
    assert_eq!(aliases, ["auto", "coder"]);
    for route in &listed {
        assert!(route.built_in);
        assert_eq!(route.id, None);
        assert_eq!(route.created_at, None);
        assert_eq!(route.updated_at, None);
        assert_eq!(route.steps.len(), 1);
        assert_eq!(route.steps[0].provider_id, "groq");
        assert_eq!(route.steps[0].id, None);
        assert_eq!(route.steps[0].position, 0);
        assert_eq!(route.steps[0].credential_id, None);
    }

    // Saved routes sort by alias among the built-ins they do not override.
    let beta = routes
        .create(ada_scope, "beta", &[draft("gemini", "g1")])
        .await
        .unwrap();
    assert!(!beta.built_in);
    assert!(beta.id.is_some());
    assert!(beta.created_at.is_some());
    assert!(beta.updated_at.is_some());
    assert_eq!(beta.steps.len(), 1);
    assert_eq!(beta.steps[0].position, 0);
    routes
        .create(ada_scope, "a-first", &[draft("gemini", "g2")])
        .await
        .unwrap();
    let listed = routes.list(ada_scope).await.unwrap();
    let aliases: Vec<&str> = listed.iter().map(|route| route.alias.as_str()).collect();
    assert_eq!(aliases, ["a-first", "auto", "beta", "coder"]);

    // Creating a route named like a built-in alias overrides it.
    let override_auto = routes
        .create(ada_scope, "auto", &[draft("gemini", "custom")])
        .await
        .unwrap();
    assert!(!override_auto.built_in);
    assert!(override_auto.id.is_some());
    let listed = routes.list(ada_scope).await.unwrap();
    let auto = listed.iter().find(|route| route.alias == "auto").unwrap();
    assert!(!auto.built_in);
    assert_eq!(auto.id, override_auto.id);
    assert_eq!(auto.steps.len(), 1);
    assert_eq!(auto.steps[0].model_id, "custom");
    assert_eq!(
        listed.iter().filter(|route| route.alias == "auto").count(),
        1
    );

    let fetched = routes
        .get(ada_scope, override_auto.id.unwrap())
        .await
        .unwrap();
    assert_eq!(fetched, override_auto);
    routes
        .delete(ada_scope, override_auto.id.unwrap())
        .await
        .unwrap();
    let listed = routes.list(ada_scope).await.unwrap();
    let auto = listed.iter().find(|route| route.alias == "auto").unwrap();
    assert!(auto.built_in);
    assert_eq!(auto.id, None);
    assert!(matches!(
        routes.get(ada_scope, override_auto.id.unwrap()).await,
        Err(RouterError::NotFound)
    ));

    // A duplicate alias is a conflict.
    assert!(matches!(
        routes
            .create(ada_scope, "beta", &[draft("gemini", "g3")])
            .await,
        Err(RouterError::Conflict)
    ));

    // An empty patch, empty steps and more than 50 steps are refused.
    assert!(matches!(
        routes.update(ada_scope, beta.id.unwrap(), None, None).await,
        Err(RouterError::Validation(_))
    ));
    assert!(matches!(
        routes
            .update(ada_scope, beta.id.unwrap(), None, Some(&[]))
            .await,
        Err(RouterError::Validation(_))
    ));
    assert!(matches!(
        routes.create(ada_scope, "empty", &[]).await,
        Err(RouterError::Validation(_))
    ));
    let many: Vec<RouteStepDraft> = (0..51).map(|_| draft("gemini", "m")).collect();
    assert!(matches!(
        routes.create(ada_scope, "many", &many).await,
        Err(RouterError::Validation(_))
    ));

    // A personal-only provider is forbidden for a team.
    assert!(matches!(
        routes
            .create(ada_team_scope, "team-route", &[draft("kaggle", "k1")])
            .await,
        Err(RouterError::Forbidden)
    ));
    // A keyless provider takes no credential id.
    let fake_credential: ProviderCredentialId =
        "00000000-0000-7000-8000-000000000099".parse().unwrap();
    assert!(matches!(
        routes
            .create(
                ada_scope,
                "keyless-key",
                &[draft_with_key("ollama", "m", fake_credential)]
            )
            .await,
        Err(RouterError::Validation(_))
    ));
    // A foreign key is refused without leaking whether it exists.
    let bob_key = store.list(bob_scope).await.unwrap().remove(0);
    let foreign = routes
        .create(
            ada_scope,
            "foreign",
            &[draft_with_key("groq", "m", bob_key.id)],
        )
        .await;
    assert!(matches!(foreign, Err(RouterError::Validation(_))));
    let gemini_key = create_store_key(
        &store,
        ada_scope,
        "gemini",
        "gemini",
        Some(&secret("sk-gemini-1234567890abcdef")),
    )
    .await;
    assert!(matches!(
        routes
            .create(
                ada_scope,
                "wrong-provider",
                &[draft_with_key("groq", "m", gemini_key.id)]
            )
            .await,
        Err(RouterError::Validation(_))
    ));
    // The owner's own key for the right provider is accepted.
    let with_key = routes
        .create(
            ada_scope,
            "with-key",
            &[draft_with_key("groq", "m", ada_key.id)],
        )
        .await
        .unwrap();
    assert_eq!(with_key.steps[0].credential_id, Some(ada_key.id));

    // Team members cannot write routes.
    assert!(matches!(
        routes
            .create(member_scope, "member-route", &[draft("groq", "m")])
            .await,
        Err(RouterError::Forbidden)
    ));
    assert!(matches!(
        routes
            .update(member_scope, beta.id.unwrap(), Some("renamed"), None)
            .await,
        Err(RouterError::Forbidden)
    ));
    assert!(matches!(
        routes.delete(member_scope, beta.id.unwrap()).await,
        Err(RouterError::Forbidden)
    ));
    // A team owner writes routes.
    let team_route = routes
        .create(ada_team_scope, "team-route", &[draft("groq", "family")])
        .await
        .unwrap();
    assert_eq!(team_route.alias, "team-route");

    // A demoted owner waiting on the team lock is refused.
    let mut held = pool.begin().await.unwrap();
    assert!(teams::lock(&mut held, team.id).await.unwrap());
    assert!(
        teams::set_member_role(&mut held, team.id, ada.id, TeamRole::Member)
            .await
            .unwrap()
    );
    let task_routes = routes.clone();
    let handle = tokio::spawn(async move {
        task_routes
            .create(ada_team_scope, "after-demotion", &[draft("groq", "m")])
            .await
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !handle.is_finished(),
        "the route write did not wait for the demotion"
    );
    held.commit().await.unwrap();
    let outcome = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(outcome, Err(RouterError::Forbidden)),
        "{outcome:?}"
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn routes_without_steps_stay_listed(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&groq)]);
    enable_provider(&pool, "groq").await;
    let ada = insert_user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = insert_user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    let store = shared.store(&pool);
    let ada_scope = OwnerScope::personal(actor(&ada));
    let bob_scope = OwnerScope::personal(actor(&bob));
    let catalog = Arc::new(Catalog::compiled().unwrap());
    let routes = Routes::new(
        pool.clone(),
        store.clone(),
        Arc::clone(&registry),
        Arc::clone(&shared.ids),
        catalog,
    );

    let key = create_store_key(
        &store,
        ada_scope,
        "groq",
        "only",
        Some(&secret("sk-only-1234567890abcdef")),
    )
    .await;
    let created = routes
        .create(ada_scope, "chat", &[draft_with_key("groq", "m", key.id)])
        .await
        .unwrap();
    assert_eq!(created.steps.len(), 1);
    store.delete(ada_scope, key.id).await.unwrap();

    // Deleting the key took the route's last step, but the route stays listed.
    let left = routes.get(ada_scope, created.id.unwrap()).await.unwrap();
    assert_eq!(left.alias, "chat");
    assert_eq!(left.steps.len(), 0);
    // Its alias can still be changed without sending steps; `steps: []` stays 422.
    let renamed = routes
        .update(ada_scope, created.id.unwrap(), Some("renamed"), None)
        .await
        .unwrap();
    assert_eq!(renamed.alias, "renamed");
    assert_eq!(renamed.steps.len(), 0);
    assert!(matches!(
        routes
            .update(ada_scope, created.id.unwrap(), None, Some(&[]))
            .await,
        Err(RouterError::Validation(_))
    ));

    // A built-in alias of an owner with no key at all reduces to nothing and is still listed.
    let listed = routes.list(bob_scope).await.unwrap();
    let auto = listed.iter().find(|route| route.alias == "auto").unwrap();
    assert!(auto.built_in);
    assert_eq!(auto.steps.len(), 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn key_model_cache_invalidates_on_revision_change_and_marks_auth_failed(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&groq)]);
    enable_provider(&pool, "groq").await;
    let ada = insert_user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let scope = OwnerScope::personal(actor(&ada));
    let store = shared.store(&pool);
    let key = create_store_key(
        &store,
        scope,
        "groq",
        "main",
        Some(&secret("sk-model-1234567890abcdef")),
    )
    .await;
    seed_model(&pool, "groq", "m1", Some(false), Some(true), Some(false)).await;
    let provider_models = || {
        vec![
            ProviderModel {
                id: "m1".to_owned(),
                display_name: Some("Provider M1".to_owned()),
                capabilities: Some(ModelCapabilities {
                    vision: None,
                    documents: None,
                    tools: Some(true),
                    json_schema: None,
                    reasoning: None,
                    context_window: None,
                    max_output_tokens: None,
                    reasoning_efforts: None,
                }),
            },
            ProviderModel {
                id: "m2".to_owned(),
                display_name: None,
                capabilities: None,
            },
        ]
    };
    groq.set_list_models_behavior(ListModelsBehavior::Ok(provider_models()));
    let catalog = ModelCatalog::new(
        pool.clone(),
        Arc::clone(&registry),
        store.clone(),
        shared.clock(),
    );

    let listed = catalog.list_for_key(scope, key.id).await.unwrap();
    assert_eq!(groq.list_models_calls(), 1);
    assert_eq!(
        listed
            .iter()
            .map(|model| model.model_id.as_str())
            .collect::<Vec<_>>(),
        ["m1", "m2"]
    );
    let m1 = &listed[0];
    assert_eq!(m1.display_name.as_deref(), Some("Provider M1"));
    assert_eq!(
        m1.capabilities,
        Some(ModelCapabilities {
            vision: Some(false),
            documents: Some(true),
            tools: Some(true),
            json_schema: None,
            reasoning: None,
            context_window: Some(128_000),
            max_output_tokens: Some(4_096),
            reasoning_efforts: None,
        })
    );
    assert_eq!(listed[1].capabilities, None);

    // Cached for 5 minutes, then refreshed.
    catalog.list_for_key(scope, key.id).await.unwrap();
    assert_eq!(groq.list_models_calls(), 1);
    shared.clock.advance(time::Duration::minutes(5));
    catalog.list_for_key(scope, key.id).await.unwrap();
    assert_eq!(groq.list_models_calls(), 2);

    // Rotation changes the revision and invalidates the cache at once.
    let row = store.get(scope, key.id).await.unwrap();
    let rotated = store
        .rotate(
            scope,
            key.id,
            row.revision,
            &secret("sk-rotated-1234567890abcdef"),
            KeyStatus::Valid,
            None,
        )
        .await
        .unwrap();
    catalog.list_for_key(scope, key.id).await.unwrap();
    assert_eq!(groq.list_models_calls(), 3);

    // Two concurrent misses share one provider call.
    let row = store
        .rotate(
            scope,
            key.id,
            rotated.revision,
            &secret("sk-again-1234567890abcdef"),
            KeyStatus::Valid,
            None,
        )
        .await
        .unwrap();
    groq.set_list_models_behavior(ListModelsBehavior::Gate);
    let calls_before = groq.list_models_calls();
    let catalog_for_first = catalog.clone();
    let first = tokio::spawn(async move { catalog_for_first.list_for_key(scope, key.id).await });
    groq.wait_until_list_models_gate().await;
    let catalog_for_second = catalog.clone();
    let second = tokio::spawn(async move { catalog_for_second.list_for_key(scope, key.id).await });
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        groq.list_models_calls(),
        calls_before + 1,
        "two concurrent misses made two provider calls"
    );
    assert!(!second.is_finished());
    // Dropping the leader lets a waiting caller take over.
    first.abort();
    let _ = first.await;
    let outcome = tokio::time::timeout(Duration::from_secs(5), second)
        .await
        .unwrap()
        .unwrap();
    assert!(outcome.is_ok(), "{outcome:?}");
    assert_eq!(groq.list_models_calls(), calls_before + 2);

    // A key marked `auth_failed` after its models were cached answers at once without a call.
    let row = store
        .rotate(
            scope,
            key.id,
            row.revision,
            &secret("sk-cached-1234567890abcdef"),
            KeyStatus::Valid,
            None,
        )
        .await
        .unwrap();
    groq.set_list_models_behavior(ListModelsBehavior::Ok(provider_models()));
    catalog.list_for_key(scope, key.id).await.unwrap();
    let cached_calls = groq.list_models_calls();
    assert!(
        store
            .mark_auth_failed(scope, key.id, row.revision)
            .await
            .unwrap()
    );
    assert!(matches!(
        catalog.list_for_key(scope, key.id).await,
        Err(RouterError::ProviderAuthFailed)
    ));
    assert_eq!(groq.list_models_calls(), cached_calls);

    // `list_models` returning `AuthFailed` marks the unrotated key and answers 502's code.
    let second_key = create_store_key(
        &store,
        scope,
        "groq",
        "second",
        Some(&secret("sk-second-1234567890abcdef")),
    )
    .await;
    groq.set_list_models_behavior(ListModelsBehavior::Err(ProviderError::AuthFailed {
        status: 401,
    }));
    assert!(matches!(
        catalog.list_for_key(scope, second_key.id).await,
        Err(RouterError::ProviderAuthFailed)
    ));
    assert_eq!(
        store.get(scope, second_key.id).await.unwrap().status,
        KeyStatus::AuthFailed
    );
    let calls = groq.list_models_calls();
    assert!(matches!(
        catalog.list_for_key(scope, second_key.id).await,
        Err(RouterError::ProviderAuthFailed)
    ));
    assert_eq!(groq.list_models_calls(), calls);

    // Other provider errors map to their router errors.
    let fourth_key = create_store_key(
        &store,
        scope,
        "groq",
        "fourth",
        Some(&secret("sk-fourth-1234567890abcdef")),
    )
    .await;
    groq.set_list_models_behavior(ListModelsBehavior::Err(ProviderError::RateLimited {
        retry_after: Some(Duration::from_secs(7)),
        rate_limit: None,
    }));
    match catalog.list_for_key(scope, fourth_key.id).await {
        Err(RouterError::RateLimited { retry_after }) => {
            assert_eq!(retry_after, Some(Duration::from_secs(7)));
        }
        other => panic!("expected RateLimited, got {other:?}"),
    }
    groq.set_list_models_behavior(ListModelsBehavior::Err(ProviderError::Timeout));
    assert!(matches!(
        catalog.list_for_key(scope, fourth_key.id).await,
        Err(RouterError::ProviderTimeout)
    ));
    groq.set_list_models_behavior(ListModelsBehavior::Err(ProviderError::Transient {
        status: Some(503),
        retry_after: None,
    }));
    assert!(matches!(
        catalog.list_for_key(scope, fourth_key.id).await,
        Err(RouterError::ProviderFailed)
    ));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn list_catalog_includes_enabled_ollama_and_degrades_when_ollama_fails(pool: PgPool) {
    let shared = Shared::new();
    let ollama = fake(keyless());
    let registry = registry_of(vec![Arc::clone(&ollama)]);
    enable_provider(&pool, "ollama").await;
    enable_provider(&pool, "mistral").await;
    enable_provider(&pool, "together").await;
    set_provider_enabled(&pool, "groq", false).await;
    seed_model(&pool, "mistral", "m1", None, None, None).await;
    seed_model(&pool, "together", "t1", None, None, None).await;
    seed_model(&pool, "groq", "hidden", None, None, None).await;
    seed_model(&pool, "ollama", "dup", Some(true), None, None).await;
    let store = shared.store(&pool);
    let ollama_models = || {
        vec![
            ProviderModel {
                id: "dup".to_owned(),
                display_name: Some("Dup from Ollama".to_owned()),
                capabilities: Some(ModelCapabilities {
                    vision: None,
                    tools: Some(true),
                    ..ModelCapabilities::default()
                }),
            },
            ProviderModel {
                id: "only-ollama".to_owned(),
                display_name: Some("Only Ollama".to_owned()),
                capabilities: None,
            },
        ]
    };
    ollama.set_list_models_behavior(ListModelsBehavior::Ok(ollama_models()));
    let catalog = ModelCatalog::new(
        pool.clone(),
        Arc::clone(&registry),
        store.clone(),
        shared.clock(),
    )
    .with_list_timeout(Duration::from_millis(100));

    let listed = catalog.list_catalog().await.unwrap();
    let ids: Vec<(&str, &str)> = listed
        .iter()
        .map(|model| (model.provider_id.as_str(), model.model_id.as_str()))
        .collect();
    assert_eq!(
        ids,
        [
            ("mistral", "m1"),
            ("ollama", "dup"),
            ("ollama", "only-ollama"),
            ("together", "t1"),
        ]
    );
    let dup = &listed[1];
    assert_eq!(dup.display_name.as_deref(), Some("Dup from Ollama"));
    assert_eq!(
        dup.capabilities,
        Some(ModelCapabilities {
            vision: Some(true),
            tools: Some(true),
            context_window: Some(128_000),
            max_output_tokens: Some(4_096),
            ..ModelCapabilities::default()
        })
    );
    assert_eq!(listed[2].capabilities, None);
    assert_eq!(ollama.list_models_calls(), 1);

    // lookup_capabilities reads the catalog and the Ollama slot without calling the provider.
    assert_eq!(
        catalog
            .lookup_capabilities("ollama", "only-ollama")
            .await
            .unwrap(),
        Some(ModelCapabilities::default())
    );
    assert_eq!(
        catalog
            .lookup_capabilities("ollama", "unknown")
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        catalog.lookup_capabilities("mistral", "m1").await.unwrap(),
        Some(ModelCapabilities {
            context_window: Some(128_000),
            max_output_tokens: Some(4_096),
            ..ModelCapabilities::default()
        })
    );
    assert_eq!(ollama.list_models_calls(), 1);

    // A fresh catalog degrades when Ollama errors: DB models stay, Ollama is asked once per 30 s.
    ollama.set_list_models_behavior(ListModelsBehavior::Err(ProviderError::Transient {
        status: None,
        retry_after: None,
    }));
    let calls = ollama.list_models_calls();
    let failing = ModelCatalog::new(
        pool.clone(),
        Arc::clone(&registry),
        store.clone(),
        shared.clock(),
    )
    .with_list_timeout(Duration::from_millis(100));
    let listed = failing.list_catalog().await.unwrap();
    let ids: Vec<(&str, &str)> = listed
        .iter()
        .map(|model| (model.provider_id.as_str(), model.model_id.as_str()))
        .collect();
    assert_eq!(
        ids,
        [("mistral", "m1"), ("ollama", "dup"), ("together", "t1")]
    );
    assert_eq!(ollama.list_models_calls(), calls + 1);
    shared.clock.advance(time::Duration::seconds(5));
    failing.list_catalog().await.unwrap();
    assert_eq!(ollama.list_models_calls(), calls + 1);
    shared.clock.advance(time::Duration::seconds(30));
    failing.list_catalog().await.unwrap();
    assert_eq!(ollama.list_models_calls(), calls + 2);

    // A hanging Ollama times out at the list limit and still answers the DB models.
    ollama.set_list_models_behavior(ListModelsBehavior::Hang);
    shared.clock.advance(time::Duration::seconds(30));
    let hanging = ModelCatalog::new(
        pool.clone(),
        Arc::clone(&registry),
        store.clone(),
        shared.clock(),
    )
    .with_list_timeout(Duration::from_millis(100));
    let calls = ollama.list_models_calls();
    let listed = tokio::time::timeout(Duration::from_secs(5), hanging.list_catalog())
        .await
        .unwrap()
        .unwrap();
    let ids: Vec<(&str, &str)> = listed
        .iter()
        .map(|model| (model.provider_id.as_str(), model.model_id.as_str()))
        .collect();
    assert_eq!(
        ids,
        [("mistral", "m1"), ("ollama", "dup"), ("together", "t1")]
    );
    assert_eq!(ollama.list_models_calls(), calls + 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn concurrent_ollama_misses_share_one_listing(pool: PgPool) {
    let shared = Shared::new();
    let ollama = fake(keyless());
    let registry = registry_of(vec![Arc::clone(&ollama)]);
    enable_provider(&pool, "ollama").await;
    let store = shared.store(&pool);
    let catalog = ModelCatalog::new(pool.clone(), registry, store, shared.clock());

    ollama.set_list_models_behavior(ListModelsBehavior::Gate);
    let release = async {
        ollama.wait_until_list_models_gate().await;
        // Gives the other callers time to reach the running listing.
        tokio::time::sleep(Duration::from_millis(200)).await;
        // A slow listing is as fresh as the moment it answered.
        shared.clock.advance(time::Duration::minutes(4));
        ollama.release_list_models_gate();
    };
    let (first, second, third, ()) = tokio::join!(
        catalog.list_catalog(),
        catalog.list_catalog(),
        catalog.list_catalog(),
        release
    );
    for listed in [first, second, third] {
        listed.unwrap();
    }
    assert_eq!(ollama.list_models_calls(), 1);
    shared.clock.advance(time::Duration::minutes(4));
    catalog.list_catalog().await.unwrap();
    assert_eq!(ollama.list_models_calls(), 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn canceled_ollama_listing_leaves_the_next_caller_free(pool: PgPool) {
    let shared = Shared::new();
    let ollama = fake(keyless());
    let registry = registry_of(vec![Arc::clone(&ollama)]);
    enable_provider(&pool, "ollama").await;
    let store = shared.store(&pool);
    let catalog = ModelCatalog::new(pool.clone(), registry, store, shared.clock());
    ollama.set_list_models_behavior(ListModelsBehavior::Gate);
    tokio::select! {
        _ = catalog.list_catalog() => panic!("the listing is held"),
        () = ollama.wait_until_list_models_gate() => {}
    }
    tokio::time::timeout(Duration::from_secs(5), catalog.list_catalog())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ollama.list_models_calls(), 2);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn list_for_gateway_returns_owner_aliases_and_usable_provider_models(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let custom_fake = fake(axon_router::testkit::custom());
    let kaggle = fake(personal_only());
    let registry = registry_of(vec![
        Arc::clone(&groq),
        Arc::clone(&custom_fake),
        Arc::clone(&kaggle),
    ]);
    enable_provider(&pool, "groq").await;
    enable_provider(&pool, "custom").await;
    enable_provider(&pool, "kaggle").await;
    set_provider_enabled(&pool, "together", false).await;
    seed_model(&pool, "groq", "m1", None, None, None).await;
    seed_model(&pool, "together", "hidden", None, None, None).await;
    let store = shared.store(&pool);
    let ada = insert_user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = insert_user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    let team = create_team(&pool, "Team", ada.id).await;
    add_member(&pool, team.id, bob.id, TeamRole::Member).await;
    let personal = OwnerScope::personal(actor(&ada));
    let team_scope = team_scope(actor(&ada), team.id);
    create_store_key(&store, personal, "groq", "personal", Some(&secret("sk-1"))).await;
    create_store_key(&store, team_scope, "groq", "team", Some(&secret("sk-2"))).await;
    create_store_key(&store, team_scope, "kaggle", "team", None).await;

    let catalog = Arc::new(Catalog::compiled().unwrap());
    let routes = Routes::new(
        pool.clone(),
        store.clone(),
        Arc::clone(&registry),
        shared.ids.clone(),
        Arc::clone(&catalog),
    );
    routes
        .create(personal, "mine", &[draft("groq", "m1")])
        .await
        .unwrap();
    routes
        .create(team_scope, "ours", &[draft("groq", "m1")])
        .await
        .unwrap();

    // Custom hangs: the list still answers within about 2 s, and is remembered for 30 s.
    let custom_secret = secret("sk-custom");
    let custom_config =
        BTreeMap::from([("base_url".to_owned(), "https://custom.test/v1".to_owned())]);
    store
        .create(
            personal,
            &CreateStoredKey {
                provider_id: "custom",
                label: "custom",
                secret: Some(&custom_secret),
                config: &custom_config,
                status: KeyStatus::Valid,
                checked_at: None,
                notice_accepted_at: None,
                settings: &axon_core::gateway::KeySettings::default(),
            },
        )
        .await
        .unwrap();
    custom_fake.set_list_models_behavior(ListModelsBehavior::Hang);
    let catalog_service = ModelCatalog::new(
        pool.clone(),
        Arc::clone(&registry),
        store.clone(),
        shared.clock(),
    )
    .with_list_timeout(Duration::from_millis(100));

    let started = std::time::Instant::now();
    let listed = catalog_service
        .list_for_gateway(personal, &routes)
        .await
        .unwrap();
    let elapsed = started.elapsed();
    assert!(elapsed >= Duration::from_millis(80), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(4), "{elapsed:?}");
    let ids: Vec<String> = listed.iter().map(|entry| entry.id.clone()).collect();
    assert!(
        ids.windows(2)
            .any(|w| w[0].starts_with("auto") || w[0].starts_with("mine"))
    );
    assert!(ids.contains(&"mine".to_owned()), "{ids:?}");
    assert!(ids.contains(&"groq/m1".to_owned()), "{ids:?}");
    assert!(!ids.iter().any(|id| id.starts_with("together/")), "{ids:?}");
    assert!(!ids.iter().any(|id| id.starts_with("custom/")), "{ids:?}");
    let mine = listed.iter().find(|entry| entry.id == "mine").unwrap();
    assert!(mine.is_alias);
    assert_eq!(mine.owned_by, "axon");
    let concrete = listed.iter().find(|entry| entry.id == "groq/m1").unwrap();
    assert!(!concrete.is_alias);
    assert_eq!(concrete.owned_by, "groq");

    // Second call within 30 s does not wait for custom again.
    let calls = custom_fake.list_models_calls();
    let started = std::time::Instant::now();
    let again = catalog_service
        .list_for_gateway(personal, &routes)
        .await
        .unwrap();
    assert!(started.elapsed() < Duration::from_millis(80));
    assert_eq!(again.len(), listed.len());
    assert_eq!(custom_fake.list_models_calls(), calls);

    // Team scope sees the team's saved route, not the personal one, and no personal-only provider.
    let team_listed = catalog_service
        .list_for_gateway(team_scope, &routes)
        .await
        .unwrap();
    let team_ids: Vec<&str> = team_listed.iter().map(|entry| entry.id.as_str()).collect();
    assert!(team_ids.contains(&"ours"), "{team_ids:?}");
    assert!(!team_ids.contains(&"mine"), "{team_ids:?}");
    assert!(
        !team_ids.iter().any(|id| id.starts_with("kaggle/")),
        "{team_ids:?}"
    );
    assert!(team_ids.contains(&"groq/m1"), "{team_ids:?}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_list_that_works_again_ends_the_hold_of_a_custom_key(pool: PgPool) {
    let shared = Shared::new();
    let custom_fake = fake(axon_router::testkit::custom());
    let registry = registry_of(vec![Arc::clone(&custom_fake)]);
    enable_provider(&pool, "custom").await;
    let store = shared.store(&pool);
    let ada = insert_user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let personal = OwnerScope::personal(actor(&ada));
    let key = create_store_key(&store, personal, "custom", "custom", None).await;
    let routes = Routes::new(
        pool.clone(),
        store.clone(),
        Arc::clone(&registry),
        shared.ids.clone(),
        Arc::new(Catalog::compiled().unwrap()),
    );
    let catalog = ModelCatalog::new(
        pool.clone(),
        Arc::clone(&registry),
        store.clone(),
        shared.clock(),
    );

    custom_fake.set_list_models_behavior(ListModelsBehavior::Err(ProviderError::Timeout));
    let listed = catalog.list_for_gateway(personal, &routes).await.unwrap();
    assert!(!listed.iter().any(|entry| entry.owned_by == "custom"));

    // The same key lists its models elsewhere before the 30 s are over.
    custom_fake.set_list_models_behavior(ListModelsBehavior::Ok(vec![ProviderModel {
        id: "m".to_owned(),
        display_name: None,
        capabilities: None,
    }]));
    catalog.list_for_key(personal, key.id).await.unwrap();
    let listed = catalog.list_for_gateway(personal, &routes).await.unwrap();
    assert!(listed.iter().any(|entry| entry.id == "custom/m"));
}
