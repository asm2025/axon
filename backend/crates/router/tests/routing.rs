//! The routing engine: model names, the skip table, fallback, capabilities, health, time limits
//! and streaming boundaries.

#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axon_core::gateway::{
    Content, ContentPart, EffortChoice, EffortValue, FinishReason, GatewayRequest, HostedTool,
    ImageDetail, JsonContent, MediaSource, Message, MessageRole, ModelCapabilities,
    ProviderCapabilities, ReasoningEffort, ReasoningEfforts, ReasoningSettings, RequestedEffort,
    ResponseFormat, SamplingSettings, StreamEvent, ToolChoice, ToolDefinition,
};
use axon_core::{
    Actor, Clock as _, IdGenerator, KeyStatus, ManualClock, OwnerId, OwnerScope,
    ProviderCredentialId, RouteId, RouteStepId, SequentialIdGenerator, SystemIdGenerator, TeamId,
    UserId, UserRole, UserStatus,
};
use axon_crypto::Keyring;
use axon_data::audit::AuditLog;
use axon_data::credentials::CredentialRow;
use axon_data::routes::{self as routes_repo, NewRouteStep, RouteWriteOutcome};
use axon_data::teams::{self, TeamRow};
use axon_data::users::{self, NewUser, Profile, UserRow};
use axon_keys::{CreateStoredKey, KeyStore};
use axon_router::testkit::{
    CallOutcome, CallStep, FakeProvider, FakeSessions, api_key, custom, personal_only,
};
use axon_router::{
    AttemptReason, Catalog, CircuitBreaker, GatewayRouter, KeyIdentity, MAX_COLLECTED_BYTES,
    ModelCatalog, ProviderDescriptor, ProviderError, ProviderRegistry, RateLimitTracker,
    RouteError, RouteResult, Routes, RoutingOptions, format_attempts_header,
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

    fn clock(&self) -> Arc<dyn axon_core::Clock> {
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

    fn router(
        &self,
        pool: &PgPool,
        store: &KeyStore,
        registry: &Arc<ProviderRegistry>,
        options: RoutingOptions,
    ) -> GatewayRouter {
        self.router_with_health(pool, store, registry, options).0
    }

    fn router_with_health(
        &self,
        pool: &PgPool,
        store: &KeyStore,
        registry: &Arc<ProviderRegistry>,
        options: RoutingOptions,
    ) -> (GatewayRouter, CircuitBreaker, RateLimitTracker) {
        let catalog = Arc::new(Catalog::compiled().unwrap());
        let models = ModelCatalog::new(
            pool.clone(),
            Arc::clone(registry),
            store.clone(),
            self.clock(),
        )
        .with_list_timeout(Duration::from_millis(200));
        let circuits = CircuitBreaker::new(self.clock());
        let limits = RateLimitTracker::new(self.clock());
        let router = GatewayRouter::new(
            pool.clone(),
            store.clone(),
            Arc::clone(registry),
            catalog,
            models,
            circuits.clone(),
            limits.clone(),
            options,
        );
        (router, circuits, limits)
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

fn descriptor(mut base: ProviderDescriptor, id: &'static str) -> ProviderDescriptor {
    base.id = id;
    base
}

fn provider_capabilities(remote_media: bool, hosted: &[&str]) -> ProviderCapabilities {
    ProviderCapabilities {
        remote_media,
        hosted_tools: hosted.iter().map(|name| (*name).to_owned()).collect(),
        freeform_tools: true,
        tool_namespaces: true,
        mid_conversation_instructions: true,
        native_format: None,
        any_effort_value: false,
    }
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

async fn disable_provider(pool: &PgPool, id: &str) {
    sqlx::query(
        "INSERT INTO providers (id, enabled, experimental) VALUES ($1, false, false)
         ON CONFLICT (id) DO UPDATE SET enabled = false",
    )
    .bind(id)
    .execute(pool)
    .await
    .unwrap();
}

async fn insert_user(pool: &PgPool, name: &str) -> UserRow {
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
        status: UserStatus::Active,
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
    store: &KeyStore,
    scope: OwnerScope,
    provider_id: &str,
    label: &str,
    status: KeyStatus,
) -> CredentialRow {
    let secret = SecretString::from("sk-test-1234567890abcdefgh");
    let config = BTreeMap::new();
    store
        .create(
            scope,
            &CreateStoredKey {
                provider_id,
                label,
                secret: Some(&secret),
                config: &config,
                status,
                checked_at: None,
                notice_accepted_at: None,
                settings: &axon_core::gateway::KeySettings::default(),
            },
        )
        .await
        .unwrap()
}

async fn seed_model(
    pool: &PgPool,
    provider_id: &str,
    model_id: &str,
    capabilities: ModelCapabilities,
) {
    let to_db = |value: Option<u32>| value.map(|v| i32::try_from(v).unwrap());
    let efforts = capabilities.reasoning_efforts.map(|efforts| {
        efforts
            .iter()
            .map(ReasoningEffort::as_str)
            .collect::<Vec<_>>()
            .join(",")
    });
    sqlx::query(
        "INSERT INTO models
             (provider_id, model_id, vision, documents, tools, json_schema, reasoning,
              reasoning_efforts, context_window, max_output_tokens, source_date)
         VALUES ($1, $2, $3, $4, $5, $6, $7,
                 CASE WHEN $8::text IS NULL THEN NULL ELSE string_to_array($8, ',') END,
                 $9, $10, '2026-12-31')",
    )
    .bind(provider_id)
    .bind(model_id)
    .bind(capabilities.vision)
    .bind(capabilities.documents)
    .bind(capabilities.tools)
    .bind(capabilities.json_schema)
    .bind(capabilities.reasoning)
    .bind(efforts)
    .bind(to_db(capabilities.context_window))
    .bind(to_db(capabilities.max_output_tokens))
    .execute(pool)
    .await
    .unwrap();
}

async fn fresh_scope(pool: &PgPool, name: &str) -> OwnerScope {
    let user = insert_user(pool, name).await;
    OwnerScope::personal(actor(&user))
}

fn identity_of(key: &CredentialRow) -> KeyIdentity {
    KeyIdentity::Credential {
        id: key.id,
        revision: key.revision,
    }
}

async fn corrupt_secret(pool: &PgPool, id: ProviderCredentialId) {
    sqlx::query("UPDATE provider_credentials SET secret = $2 WHERE id = $1")
        .bind(id.as_uuid())
        .bind(vec![0_u8; 8])
        .execute(pool)
        .await
        .unwrap();
}

async fn saved_route(
    pool: &PgPool,
    owner: OwnerId,
    alias: &str,
    steps: &[(&str, &str)],
    actor: UserId,
) {
    let mut tx = pool.begin().await.unwrap();
    let ids = SystemIdGenerator;
    let new_steps: Vec<NewRouteStep<'_>> = steps
        .iter()
        .map(|&(provider_id, model_id)| NewRouteStep {
            id: RouteStepId::generate(&ids),
            provider_id,
            model_id,
            credential_id: None,
        })
        .collect();
    let outcome = routes_repo::create(
        &mut tx,
        RouteId::generate(&ids),
        owner,
        alias,
        &new_steps,
        actor,
    )
    .await
    .unwrap();
    assert!(
        matches!(outcome, RouteWriteOutcome::Saved(_)),
        "{outcome:?}"
    );
    tx.commit().await.unwrap();
}

fn default_options() -> RoutingOptions {
    RoutingOptions {
        first_byte_timeout: Duration::from_secs(30),
        provider_first_byte_timeouts: BTreeMap::new(),
        first_answer_timeout: Duration::from_secs(30),
        idle_timeout: Duration::from_secs(30),
        total_timeout: Duration::from_secs(30),
        max_collected_bytes: MAX_COLLECTED_BYTES,
    }
}

fn request(model: &str) -> GatewayRequest {
    GatewayRequest {
        model: model.to_owned(),
        instructions: Vec::new(),
        messages: Vec::new(),
        tools: Vec::new(),
        tool_choice: ToolChoice::Auto,
        parallel_tool_calls: None,
        response_format: ResponseFormat::Text,
        sampling: SamplingSettings {
            temperature: None,
            top_p: None,
            top_k: None,
            frequency_penalty: None,
            presence_penalty: None,
            stop: Vec::new(),
            seed: None,
        },
        max_output_tokens: None,
        reasoning: None,
        stream: false,
        include_usage: false,
        source_format: None,
        extra_fields: BTreeMap::new(),
    }
}

fn with_text(mut request: GatewayRequest, text: &str) -> GatewayRequest {
    request.messages = vec![Message {
        role: MessageRole::User,
        parts: vec![ContentPart::Text {
            text: Content::new(text),
            cache_control: None,
            opaque: None,
        }],
    }];
    request
}

fn with_url_image(mut request: GatewayRequest) -> GatewayRequest {
    request.messages = vec![Message {
        role: MessageRole::User,
        parts: vec![ContentPart::Image {
            source: MediaSource::Url {
                url: Content::new("https://img.example/a.png"),
            },
            detail: Some(ImageDetail::Auto),
            cache_control: None,
            opaque: None,
        }],
    }];
    request
}

fn with_base64_image(mut request: GatewayRequest) -> GatewayRequest {
    request.messages = vec![Message {
        role: MessageRole::User,
        parts: vec![ContentPart::Image {
            source: MediaSource::Base64 {
                media_type: "image/png".into(),
                data: Content::new("AAAA"),
            },
            detail: Some(ImageDetail::Auto),
            cache_control: None,
            opaque: None,
        }],
    }];
    request
}

fn with_function_tool(mut request: GatewayRequest) -> GatewayRequest {
    request.tools = vec![ToolDefinition::Function(axon_core::gateway::FunctionTool {
        name: "read".into(),
        namespace: None,
        description: None,
        parameters: JsonContent::new(serde_json::json!({"type": "object"})),
        strict: None,
        deferred: false,
        cache_control: None,
    })];
    request
}

fn with_hosted_tool(mut request: GatewayRequest, name: &str) -> GatewayRequest {
    request.tools = vec![ToolDefinition::Hosted(HostedTool {
        name: name.to_owned(),
        config: JsonContent::new(serde_json::json!({})),
        cache_control: None,
    })];
    request
}

fn ok_outcome(text: &str) -> CallOutcome {
    CallOutcome::events(vec![
        Ok(StreamEvent::Start {
            id: None,
            model: None,
        }),
        Ok(StreamEvent::TextDelta {
            text: Content::new(text),
            opaque: None,
        }),
        Ok(StreamEvent::Finish {
            reason: FinishReason::Stop,
        }),
    ])
}

async fn drain(mut stream: axon_router::ProviderStream) -> Vec<Result<StreamEvent, ProviderError>> {
    let mut items = Vec::new();
    while let Some(item) = stream.next().await {
        items.push(item);
    }
    items
}

fn response_text(result: RouteResult) -> String {
    match result {
        RouteResult::Collected(collected) => collected
            .response
            .parts
            .iter()
            .filter_map(|part| match part {
                ContentPart::Text { text, .. } => Some(text.as_str().to_owned()),
                _ => None,
            })
            .collect(),
        RouteResult::Streamed(_) => panic!("expected a collected answer"),
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn model_name_resolution_concrete_with_slashes_saved_alias_built_in_and_unknown(
    pool: PgPool,
) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake(descriptor(api_key(), "gemini"));
    let openrouter = fake(descriptor(api_key(), "openrouter"));
    let registry = registry_of(vec![
        Arc::clone(&groq),
        Arc::clone(&gemini),
        Arc::clone(&openrouter),
    ]);
    for id in ["groq", "gemini", "openrouter"] {
        enable_provider(&pool, id).await;
    }
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    let store = shared.store(&pool);
    create_key(&store, scope, "groq", "groq", KeyStatus::Valid).await;
    create_key(&store, scope, "openrouter", "or", KeyStatus::Valid).await;
    groq.set_call_outcome(ok_outcome("groq"));
    gemini.set_call_outcome(ok_outcome("gemini"));
    openrouter.set_call_outcome(ok_outcome("openrouter"));
    let router = shared.router(&pool, &store, &registry, default_options());
    let catalog = Arc::new(Catalog::compiled().unwrap());
    let routes = Routes::new(
        pool.clone(),
        store.clone(),
        Arc::clone(&registry),
        Arc::clone(&shared.ids),
        catalog,
    );

    // A concrete model splits at the first slash, keeping inner slashes.
    let result = router
        .route(scope, &with_text(request("openrouter/vendor/model"), "hi"))
        .await
        .unwrap();
    assert_eq!(response_text(result), "openrouter");
    assert_eq!(
        openrouter.recorded_calls().last().unwrap().model,
        "vendor/model"
    );

    // Saved alias beats built-in.
    routes
        .create(
            scope,
            "auto",
            &[axon_router::RouteStepDraft {
                provider_id: "groq".into(),
                model_id: "saved-model".into(),
                credential_id: None,
            }],
        )
        .await
        .unwrap();
    let result = router
        .route(scope, &with_text(request("auto"), "hi"))
        .await
        .unwrap();
    assert_eq!(response_text(result), "groq");
    assert_eq!(groq.recorded_calls().last().unwrap().model, "saved-model");

    // Deleting the saved override restores the built-in alias, reduced to usable providers.
    let listed = routes.list(scope).await.unwrap();
    let auto = listed.iter().find(|route| route.alias == "auto").unwrap();
    routes.delete(scope, auto.id.unwrap()).await.unwrap();
    let result = router
        .route(scope, &with_text(request("auto"), "hi"))
        .await
        .unwrap();
    assert_eq!(response_text(result), "groq");
    assert_eq!(
        groq.recorded_calls().last().unwrap().model,
        "qwen/qwen3.8-27b"
    );
    assert!(gemini.recorded_calls().is_empty(), "gemini has no key");

    // Unknown aliases and malformed names are 404.
    let calls_before = groq.recorded_calls().len();
    for bad in ["", "nope", "groq/", "/model"] {
        let error = router
            .route(scope, &with_text(request(bad), "hi"))
            .await
            .err()
            .unwrap();
        assert!(
            matches!(error, RouteError::ModelNotFound),
            "{bad}: {error:?}"
        );
    }
    assert_eq!(groq.recorded_calls().len(), calls_before);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn skip_table_all_nine_rows_concrete_and_alias(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake({
        let mut descriptor = descriptor(api_key(), "gemini");
        descriptor.capabilities = provider_capabilities(true, &["web_search"]);
        descriptor
    });
    let kaggle = fake(personal_only());
    let registry = registry_of(vec![
        Arc::clone(&groq),
        Arc::clone(&gemini),
        Arc::clone(&kaggle),
    ]);
    for id in ["groq", "gemini", "kaggle"] {
        enable_provider(&pool, id).await;
    }
    groq.set_call_outcome(ok_outcome("groq"));
    gemini.set_call_outcome(ok_outcome("gemini"));
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());

    // Row 1: unknown provider.
    let u1 = insert_user(&pool, "u1").await;
    let s1 = OwnerScope::personal(actor(&u1));
    create_key(&store, s1, "groq", "g", KeyStatus::Valid).await;
    let error = router
        .route(s1, &with_text(request("ghost/m"), "hi"))
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::ModelNotFound));
    saved_route(
        &pool,
        s1.owner(),
        "r1",
        &[("ghost", "m"), ("groq", "m2")],
        u1.id,
    )
    .await;
    let result = router
        .route(s1, &with_text(request("r1"), "hi"))
        .await
        .unwrap();
    let RouteResult::Collected(collected) = result else {
        panic!("expected collected");
    };
    assert_eq!(collected.provider_id, "groq");
    assert_eq!(collected.attempts[0].reason, AttemptReason::UnknownProvider);
    assert!(!collected.attempts[0].tried);

    // Row 2: personal-only provider on a team.
    let u2 = insert_user(&pool, "u2").await;
    let t2 = create_team(&pool, "T2", u2.id).await;
    let ts2 = team_scope(actor(&u2), t2.id);
    create_key(&store, ts2, "kaggle", "k", KeyStatus::Valid).await;
    create_key(&store, ts2, "groq", "g", KeyStatus::Valid).await;
    let error = router
        .route(ts2, &with_text(request("kaggle/m"), "hi"))
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::Forbidden), "{error:?}");
    saved_route(
        &pool,
        ts2.owner(),
        "r2",
        &[("groq", "m2"), ("kaggle", "m")],
        u2.id,
    )
    .await;
    groq.push_call_outcome(CallOutcome::Error(ProviderError::Transient {
        status: Some(503),
        retry_after: None,
    }));
    let error = router
        .route(ts2, &with_text(request("r2"), "hi"))
        .await
        .err()
        .unwrap();
    let RouteError::NoCapableProvider { attempts, .. } = error else {
        panic!("expected no capable provider");
    };
    assert!(
        attempts
            .iter()
            .any(|attempt| { attempt.reason == AttemptReason::PersonalOnly && !attempt.tried })
    );

    // Row 3: provider disabled.
    let u3 = insert_user(&pool, "u3").await;
    let s3 = OwnerScope::personal(actor(&u3));
    create_key(&store, s3, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, s3, "gemini", "gm", KeyStatus::Valid).await;
    disable_provider(&pool, "groq").await;
    let RouteError::NoCapableProvider {
        attempts,
        retry_after,
        should_retry,
    } = router
        .route(s3, &with_text(request("groq/m"), "hi"))
        .await
        .err()
        .unwrap()
    else {
        panic!("expected no capable provider");
    };
    assert_eq!(attempts[0].reason, AttemptReason::ProviderDisabled);
    assert!(!should_retry && retry_after.is_none());
    saved_route(
        &pool,
        s3.owner(),
        "r3",
        &[("groq", "m"), ("gemini", "m2")],
        u3.id,
    )
    .await;
    let RouteResult::Collected(collected) = router
        .route(s3, &with_text(request("r3"), "hi"))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    assert_eq!(collected.provider_id, "gemini");
    assert_eq!(
        collected.attempts[0].reason,
        AttemptReason::ProviderDisabled
    );
    enable_provider(&pool, "groq").await;

    // Row 4: no key saved.
    let u4 = insert_user(&pool, "u4").await;
    let s4 = OwnerScope::personal(actor(&u4));
    create_key(&store, s4, "groq", "g", KeyStatus::Valid).await;
    let RouteError::NoCapableProvider {
        attempts,
        retry_after,
        should_retry,
    } = router
        .route(s4, &with_text(request("gemini/m"), "hi"))
        .await
        .err()
        .unwrap()
    else {
        panic!("expected no capable provider");
    };
    assert_eq!(attempts[0].reason, AttemptReason::NoKey);
    assert!(!should_retry && retry_after.is_none());
    saved_route(
        &pool,
        s4.owner(),
        "r4",
        &[("gemini", "m"), ("groq", "m2")],
        u4.id,
    )
    .await;
    let RouteResult::Collected(collected) = router
        .route(s4, &with_text(request("r4"), "hi"))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    assert_eq!(collected.provider_id, "groq");
    assert_eq!(collected.attempts[0].reason, AttemptReason::NoKey);

    // Row 5: the key is auth_failed.
    let u5 = insert_user(&pool, "u5").await;
    let s5 = OwnerScope::personal(actor(&u5));
    create_key(&store, s5, "groq", "g", KeyStatus::AuthFailed).await;
    create_key(&store, s5, "gemini", "gm", KeyStatus::Valid).await;
    let error = router
        .route(s5, &with_text(request("groq/m"), "hi"))
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::ProviderAuthFailed));
    saved_route(
        &pool,
        s5.owner(),
        "r5",
        &[("groq", "m"), ("gemini", "m2")],
        u5.id,
    )
    .await;
    let RouteResult::Collected(collected) = router
        .route(s5, &with_text(request("r5"), "hi"))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    assert_eq!(collected.provider_id, "gemini");
    assert_eq!(
        collected.attempts[0].reason,
        AttemptReason::KeyAuthFailed { status: None }
    );

    // Row 6: a capability is missing (the provider lacks remote media).
    let u6 = insert_user(&pool, "u6").await;
    let s6 = OwnerScope::personal(actor(&u6));
    create_key(&store, s6, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, s6, "gemini", "gm", KeyStatus::Valid).await;
    let error = router
        .route(s6, &with_url_image(request("groq/m")))
        .await
        .err()
        .unwrap();
    assert!(matches!(
        error,
        RouteError::CapabilityUnsupported {
            capability: axon_core::gateway::MissingCapability::RemoteMedia
        }
    ));
    saved_route(
        &pool,
        s6.owner(),
        "r6",
        &[("groq", "m"), ("gemini", "m2")],
        u6.id,
    )
    .await;
    let RouteResult::Collected(collected) = router
        .route(s6, &with_url_image(request("r6")))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    assert_eq!(collected.provider_id, "gemini");
    assert_eq!(
        collected.attempts[0].reason,
        AttemptReason::CapabilityUnsupported(axon_core::gateway::MissingCapability::RemoteMedia)
    );

    // Row 7: Kaggle has no active session.
    let u7 = insert_user(&pool, "u7").await;
    let s7 = OwnerScope::personal(actor(&u7));
    create_key(&store, s7, "kaggle", "k", KeyStatus::Valid).await;
    create_key(&store, s7, "groq", "g", KeyStatus::Valid).await;
    let RouteError::NoCapableProvider {
        attempts,
        retry_after,
        should_retry,
    } = router
        .route(s7, &with_text(request("kaggle/m"), "hi"))
        .await
        .err()
        .unwrap()
    else {
        panic!("expected no capable provider");
    };
    assert_eq!(attempts[0].reason, AttemptReason::NoActiveSession);
    assert!(!should_retry && retry_after.is_none());
    saved_route(
        &pool,
        s7.owner(),
        "r7",
        &[("groq", "m2"), ("kaggle", "m")],
        u7.id,
    )
    .await;
    groq.push_call_outcome(CallOutcome::Error(ProviderError::Transient {
        status: Some(503),
        retry_after: None,
    }));
    let error = router
        .route(s7, &with_text(request("r7"), "hi"))
        .await
        .err()
        .unwrap();
    let RouteError::NoCapableProvider { attempts, .. } = error else {
        panic!("expected no capable provider");
    };
    assert!(
        attempts
            .iter()
            .any(|attempt| { attempt.reason == AttemptReason::NoActiveSession && !attempt.tried })
    );

    // Row 8: the circuit is open.
    let u8 = insert_user(&pool, "u8").await;
    let s8 = OwnerScope::personal(actor(&u8));
    create_key(&store, s8, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, s8, "gemini", "gm", KeyStatus::Valid).await;
    for _ in 0..5 {
        groq.push_call_outcome(CallOutcome::Error(ProviderError::Transient {
            status: Some(500),
            retry_after: None,
        }));
        let error = router
            .route(s8, &with_text(request("groq/m8"), "hi"))
            .await
            .err()
            .unwrap();
        assert!(matches!(error, RouteError::ProviderFailed));
    }
    let RouteError::NoCapableProvider {
        attempts,
        retry_after,
        should_retry,
    } = router
        .route(s8, &with_text(request("groq/m8"), "hi"))
        .await
        .err()
        .unwrap()
    else {
        panic!("expected no capable provider");
    };
    assert_eq!(attempts[0].reason, AttemptReason::CircuitOpen);
    assert!(should_retry && retry_after.unwrap() > Duration::ZERO);
    saved_route(
        &pool,
        s8.owner(),
        "r8",
        &[("groq", "m8"), ("gemini", "m2")],
        u8.id,
    )
    .await;
    let RouteResult::Collected(collected) = router
        .route(s8, &with_text(request("r8"), "hi"))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    assert_eq!(collected.provider_id, "gemini");
    assert_eq!(collected.attempts[0].reason, AttemptReason::CircuitOpen);

    // Row 9: the rate-limit window is used up.
    let u9 = insert_user(&pool, "u9").await;
    let s9 = OwnerScope::personal(actor(&u9));
    create_key(&store, s9, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, s9, "gemini", "gm", KeyStatus::Valid).await;
    let reset = shared.clock.now() + time::Duration::seconds(60);
    groq.push_call_outcome(CallOutcome::Stream {
        steps: vec![CallStep::Event(Ok(StreamEvent::Finish {
            reason: FinishReason::Stop,
        }))],
        rate_limit: Some(axon_router::RateLimitWindow {
            remaining_requests: Some(0),
            reset_requests_at: Some(reset),
            ..axon_router::RateLimitWindow::default()
        }),
        dropped_params: Vec::new(),
    });
    router
        .route(s9, &with_text(request("groq/m9"), "hi"))
        .await
        .unwrap();
    let error = router
        .route(s9, &with_text(request("groq/m9"), "hi"))
        .await
        .err()
        .unwrap();
    let RouteError::RateLimited { retry_after } = error else {
        panic!("expected rate limited, got {error:?}");
    };
    assert!(retry_after.unwrap() > Duration::ZERO);
    saved_route(
        &pool,
        s9.owner(),
        "r9",
        &[("groq", "m9"), ("gemini", "m2")],
        u9.id,
    )
    .await;
    let groq_calls = groq.recorded_calls().len();
    let RouteResult::Collected(collected) = router
        .route(s9, &with_text(request("r9"), "hi"))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    assert_eq!(collected.provider_id, "gemini");
    assert_eq!(collected.attempts[0].reason, AttemptReason::RateLimited);
    assert!(collected.attempts[0].retry_after.is_some());
    assert_eq!(groq.recorded_calls().len(), groq_calls);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn skip_table_precedence_picks_first_matching_reason(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake(descriptor(api_key(), "gemini"));
    let bare = fake({
        let mut descriptor = descriptor(api_key(), "bare");
        descriptor.capabilities = provider_capabilities(false, &[]);
        descriptor
    });
    let kaggle = fake(personal_only());
    let sessions = Arc::new(FakeSessions::new());
    let registry = registry_of(vec![
        Arc::clone(&groq),
        Arc::clone(&gemini),
        Arc::clone(&bare),
        Arc::clone(&kaggle),
    ]);
    for id in ["groq", "gemini", "bare", "kaggle"] {
        enable_provider(&pool, id).await;
    }
    groq.set_call_outcome(ok_outcome("groq"));
    gemini.set_call_outcome(ok_outcome("gemini"));
    let store = shared.store(&pool);
    let (router, circuits, limits) =
        shared.router_with_health(&pool, &store, &registry, default_options());
    let router = router.with_sessions(sessions.clone());

    let ada = insert_user(&pool, "ada").await;
    let team = create_team(&pool, "Team", ada.id).await;

    // Unknown vs personal-only (row 1 wins on a team).
    let error = router
        .route(
            team_scope(actor(&ada), team.id),
            &with_text(request("ghost/m"), "hi"),
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::ModelNotFound));

    // Personal-only vs disabled (row 2 wins).
    disable_provider(&pool, "kaggle").await;
    let error = router
        .route(
            team_scope(actor(&ada), team.id),
            &with_text(request("kaggle/m"), "hi"),
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::Forbidden), "{error:?}");
    enable_provider(&pool, "kaggle").await;

    // Disabled vs no key (row 3 wins).
    let dan = insert_user(&pool, "dan").await;
    let ds = OwnerScope::personal(actor(&dan));
    create_key(&store, ds, "groq", "g", KeyStatus::Valid).await;
    disable_provider(&pool, "groq").await;
    let RouteError::NoCapableProvider { attempts, .. } = router
        .route(ds, &with_text(request("groq/m"), "hi"))
        .await
        .err()
        .unwrap()
    else {
        panic!("expected no capable provider");
    };
    assert_eq!(attempts[0].reason, AttemptReason::ProviderDisabled);
    enable_provider(&pool, "groq").await;

    // No key vs missing capability (row 4 wins).
    let eve = insert_user(&pool, "eve").await;
    let es = OwnerScope::personal(actor(&eve));
    let error = router
        .route(es, &with_url_image(request("bare/m")))
        .await
        .err()
        .unwrap();
    assert!(
        matches!(
            &error,
            RouteError::NoCapableProvider { attempts, should_retry, .. }
                if matches!(attempts[0].reason, AttemptReason::NoKey) && !should_retry
        ),
        "{error:?}"
    );

    // Auth failed vs missing capability (row 5 wins).
    let fay = insert_user(&pool, "fay").await;
    let fs = OwnerScope::personal(actor(&fay));
    create_key(&store, fs, "bare", "b", KeyStatus::AuthFailed).await;
    create_key(&store, fs, "groq", "g", KeyStatus::Valid).await;
    let error = router
        .route(fs, &with_url_image(request("bare/m")))
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::ProviderAuthFailed));

    // Missing capability vs no active session (row 6 wins).
    let gus = insert_user(&pool, "gus").await;
    let gs = OwnerScope::personal(actor(&gus));
    create_key(&store, gs, "kaggle", "k", KeyStatus::Valid).await;
    let error = router
        .route(gs, &with_url_image(request("kaggle/m")))
        .await
        .err()
        .unwrap();
    assert!(matches!(
        error,
        RouteError::CapabilityUnsupported {
            capability: axon_core::gateway::MissingCapability::RemoteMedia
        }
    ));

    // No active session vs open circuit (row 7 wins).
    let kaggle_key = store
        .list(gs)
        .await
        .unwrap()
        .into_iter()
        .find(|row| row.provider_id == "kaggle")
        .unwrap();
    let kaggle_identity = identity_of(&kaggle_key);
    for _ in 0..5 {
        circuits
            .admit(&kaggle_identity, "m")
            .unwrap()
            .transient_failure();
    }
    let error = router
        .route(gs, &with_text(request("kaggle/m"), "hi"))
        .await
        .err()
        .unwrap();
    let RouteError::NoCapableProvider { attempts, .. } = error else {
        panic!("expected no capable provider");
    };
    assert_eq!(attempts[0].reason, AttemptReason::NoActiveSession);

    // Open circuit vs used-up window (row 8 wins).
    let hal = insert_user(&pool, "hal").await;
    let hscope = OwnerScope::personal(actor(&hal));
    let key = create_key(&store, hscope, "groq", "g", KeyStatus::Valid).await;
    let identity = identity_of(&key);
    for _ in 0..5 {
        circuits.admit(&identity, "m").unwrap().transient_failure();
    }
    limits.record_window(
        identity,
        axon_router::RateLimitWindow {
            remaining_requests: Some(0),
            reset_requests_at: Some(shared.clock.now() + time::Duration::seconds(60)),
            ..axon_router::RateLimitWindow::default()
        },
    );
    let error = router
        .route(hscope, &with_text(request("groq/m"), "hi"))
        .await
        .err()
        .unwrap();
    let RouteError::NoCapableProvider {
        attempts,
        retry_after,
        should_retry,
    } = error
    else {
        panic!("expected no capable provider");
    };
    assert_eq!(attempts[0].reason, AttemptReason::CircuitOpen);
    assert!(should_retry);
    assert!(retry_after.unwrap() <= Duration::from_secs(30));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn alias_shared_missing_capability_vs_no_capable_provider_retry_rules(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake({
        let mut descriptor = api_key();
        descriptor.capabilities = provider_capabilities(false, &[]);
        descriptor
    });
    let gemini = fake({
        let mut descriptor = descriptor(api_key(), "gemini");
        descriptor.capabilities = provider_capabilities(false, &[]);
        descriptor
    });
    let registry = registry_of(vec![Arc::clone(&groq), Arc::clone(&gemini)]);
    for id in ["groq", "gemini"] {
        enable_provider(&pool, id).await;
    }
    groq.set_call_outcome(ok_outcome("groq"));
    gemini.set_call_outcome(ok_outcome("gemini"));
    let store = shared.store(&pool);
    let (router, circuits, limits) =
        shared.router_with_health(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    let groq_key = create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    let gemini_key = create_key(&store, scope, "gemini", "gm", KeyStatus::Valid).await;

    // Every step lacks the hosted tool -> CapabilityUnsupported names it.
    saved_route(
        &pool,
        scope.owner(),
        "hosted",
        &[("groq", "h1"), ("gemini", "h2")],
        ada.id,
    )
    .await;
    let error = router
        .route(
            scope,
            &with_hosted_tool(with_text(request("hosted"), "hi"), "web_search"),
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(
        error,
        RouteError::CapabilityUnsupported {
            capability: axon_core::gateway::MissingCapability::HostedTool(ref name)
        } if name == "web_search"
    ));

    // Step 1 lacks Vision and web_search; step 2 lacks web_search -> shared web_search.
    seed_model(
        &pool,
        "groq",
        "v1",
        ModelCapabilities {
            vision: Some(false),
            ..ModelCapabilities::default()
        },
    )
    .await;
    saved_route(
        &pool,
        scope.owner(),
        "shared-vision",
        &[("groq", "v1"), ("gemini", "h2")],
        ada.id,
    )
    .await;
    let error = router
        .route(
            scope,
            &with_hosted_tool(with_url_image(request("shared-vision")), "web_search"),
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(
        error,
        RouteError::CapabilityUnsupported {
            capability: axon_core::gateway::MissingCapability::HostedTool(ref name)
        } if name == "web_search"
    ));

    // Step 1 lacks Vision+Tools, step 2 lacks Tools -> shared Tools, not Vision.
    seed_model(
        &pool,
        "groq",
        "vt",
        ModelCapabilities {
            vision: Some(false),
            tools: Some(false),
            ..ModelCapabilities::default()
        },
    )
    .await;
    seed_model(
        &pool,
        "gemini",
        "t",
        ModelCapabilities {
            tools: Some(false),
            ..ModelCapabilities::default()
        },
    )
    .await;
    saved_route(
        &pool,
        scope.owner(),
        "shared-tools",
        &[("groq", "vt"), ("gemini", "t")],
        ada.id,
    )
    .await;
    let error = router
        .route(
            scope,
            &with_function_tool(with_base64_image(request("shared-tools"))),
        )
        .await
        .err()
        .unwrap();
    assert!(
        matches!(
            error,
            RouteError::CapabilityUnsupported {
                capability: axon_core::gateway::MissingCapability::Tools
            }
        ),
        "{error:?}"
    );

    // Different missing capabilities -> NoCapableProvider without retry.
    seed_model(
        &pool,
        "gemini",
        "tools-off",
        ModelCapabilities {
            tools: Some(false),
            ..ModelCapabilities::default()
        },
    )
    .await;
    saved_route(
        &pool,
        scope.owner(),
        "different",
        &[("groq", "v1"), ("gemini", "tools-off")],
        ada.id,
    )
    .await;
    let error = router
        .route(
            scope,
            &with_function_tool(with_base64_image(request("different"))),
        )
        .await
        .err()
        .unwrap();
    let RouteError::NoCapableProvider {
        retry_after,
        should_retry,
        ..
    } = error
    else {
        panic!("expected no capable provider, got {error:?}");
    };
    assert!(!should_retry && retry_after.is_none());

    // Capability missing vs open circuit -> retry with the circuit's wait.
    let gemini_identity = identity_of(&gemini_key);
    for _ in 0..5 {
        circuits
            .admit(&gemini_identity, "c1")
            .unwrap()
            .transient_failure();
    }
    shared.clock.advance(time::Duration::seconds(5));
    saved_route(
        &pool,
        scope.owner(),
        "mixed",
        &[("groq", "v1"), ("gemini", "c1")],
        ada.id,
    )
    .await;
    let error = router
        .route(scope, &with_base64_image(request("mixed")))
        .await
        .err()
        .unwrap();
    let RouteError::NoCapableProvider {
        retry_after,
        should_retry,
        ..
    } = error
    else {
        panic!("expected no capable provider");
    };
    assert!(should_retry);
    assert_eq!(retry_after, Some(Duration::from_secs(25)));

    // Rate-limited (10 s) vs circuit open (25 s) -> the shortest known wait.
    let groq_identity = identity_of(&groq_key);
    limits.record_window(
        groq_identity,
        axon_router::RateLimitWindow {
            remaining_requests: Some(0),
            reset_requests_at: Some(shared.clock.now() + time::Duration::seconds(10)),
            ..axon_router::RateLimitWindow::default()
        },
    );
    saved_route(
        &pool,
        scope.owner(),
        "mixed2",
        &[("groq", "r1"), ("gemini", "c1")],
        ada.id,
    )
    .await;
    let error = router
        .route(scope, &with_text(request("mixed2"), "hi"))
        .await
        .err()
        .unwrap();
    let RouteError::NoCapableProvider {
        retry_after,
        should_retry,
        ..
    } = error
    else {
        panic!("expected no capable provider");
    };
    assert!(should_retry);
    assert_eq!(retry_after, Some(Duration::from_secs(10)));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn unknown_catalog_model_passes_through_but_still_checks_provider_capabilities(pool: PgPool) {
    let shared = Shared::new();
    let custom = fake(custom());
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&custom), Arc::clone(&groq)]);
    for id in ["custom", "groq"] {
        enable_provider(&pool, id).await;
    }
    custom.set_call_outcome(ok_outcome("custom"));
    groq.set_call_outcome(ok_outcome("groq"));
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    create_key(&store, scope, "custom", "c", KeyStatus::Valid).await;
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;

    // Unknown model on custom passes vision and tools through.
    let result = router
        .route(
            scope,
            &with_function_tool(with_base64_image(request("custom/unknown"))),
        )
        .await
        .unwrap();
    assert_eq!(response_text(result), "custom");

    // But provider capabilities are still checked.
    let error = router
        .route(
            scope,
            &with_hosted_tool(with_text(request("custom/unknown"), "hi"), "web_search"),
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(
        error,
        RouteError::CapabilityUnsupported {
            capability: axon_core::gateway::MissingCapability::HostedTool(_)
        }
    ));

    // A known model whose flags are all unknown passes on concrete and as an alias step.
    seed_model(&pool, "groq", "all-unknown", ModelCapabilities::default()).await;
    let result = router
        .route(
            scope,
            &with_function_tool(with_base64_image(request("groq/all-unknown"))),
        )
        .await
        .unwrap();
    assert_eq!(response_text(result), "groq");
    saved_route(
        &pool,
        scope.owner(),
        "known-alias",
        &[("groq", "all-unknown")],
        ada.id,
    )
    .await;
    let result = router
        .route(
            scope,
            &with_function_tool(with_base64_image(request("known-alias"))),
        )
        .await
        .unwrap();
    assert_eq!(response_text(result), "groq");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn alias_without_steps_is_no_capable_provider(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&groq)]);
    enable_provider(&pool, "groq").await;
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;

    saved_route(&pool, scope.owner(), "empty", &[], ada.id).await;
    saved_route(&pool, scope.owner(), "auto", &[], ada.id).await;
    for alias in ["empty", "auto"] {
        let error = router
            .route(scope, &with_text(request(alias), "hi"))
            .await
            .err()
            .unwrap();
        let RouteError::NoCapableProvider {
            attempts,
            retry_after,
            should_retry,
        } = error
        else {
            panic!("expected no capable provider for {alias}");
        };
        assert_eq!(attempts.len(), 0, "{alias}");
        assert!(retry_after.is_none(), "{alias}");
        assert!(!should_retry, "{alias}");
    }

    // A built-in alias reduced to nothing.
    let bob = insert_user(&pool, "bob").await;
    let bscope = OwnerScope::personal(actor(&bob));
    let error = router
        .route(bscope, &with_text(request("coder"), "hi"))
        .await
        .err()
        .unwrap();
    let RouteError::NoCapableProvider {
        attempts,
        retry_after,
        should_retry,
    } = error
    else {
        panic!("expected no capable provider");
    };
    assert_eq!(attempts.len(), 0);
    assert!(retry_after.is_none());
    assert!(!should_retry);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn context_window_skips_alias_step_but_concrete_model_passes_to_provider(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake(descriptor(api_key(), "gemini"));
    let registry = registry_of(vec![Arc::clone(&groq), Arc::clone(&gemini)]);
    for id in ["groq", "gemini"] {
        enable_provider(&pool, id).await;
    }
    groq.set_call_outcome(ok_outcome("groq"));
    gemini.set_call_outcome(ok_outcome("gemini"));
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, scope, "gemini", "gm", KeyStatus::Valid).await;
    seed_model(
        &pool,
        "groq",
        "small",
        ModelCapabilities {
            context_window: Some(10),
            ..ModelCapabilities::default()
        },
    )
    .await;
    seed_model(
        &pool,
        "gemini",
        "large",
        ModelCapabilities {
            context_window: Some(100_000),
            ..ModelCapabilities::default()
        },
    )
    .await;
    saved_route(
        &pool,
        scope.owner(),
        "long",
        &[("groq", "small"), ("gemini", "large")],
        ada.id,
    )
    .await;
    let long_text = "x".repeat(400);
    let RouteResult::Collected(collected) = router
        .route(scope, &with_text(request("long"), &long_text))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    assert_eq!(collected.provider_id, "gemini");
    assert_eq!(collected.attempts[0].reason, AttemptReason::ContextTooSmall);
    assert_eq!(groq.recorded_calls().len(), 0);

    // A concrete model is never skipped on context window.
    let result = router
        .route(scope, &with_text(request("groq/small"), &long_text))
        .await
        .unwrap();
    assert_eq!(response_text(result), "groq");
    assert_eq!(groq.recorded_calls().len(), 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn fallback_table_all_call_outcomes_concrete_and_alias(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake(descriptor(api_key(), "gemini"));
    let cerebras = fake(descriptor(api_key(), "cerebras"));
    let registry = registry_of(vec![
        Arc::clone(&groq),
        Arc::clone(&gemini),
        Arc::clone(&cerebras),
    ]);
    for id in ["groq", "gemini", "cerebras"] {
        enable_provider(&pool, id).await;
    }
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, scope, "gemini", "gm", KeyStatus::Valid).await;
    create_key(&store, scope, "cerebras", "c", KeyStatus::Valid).await;

    // Two tried failures and a skipped step before the serving step: only tried steps show.
    saved_route(
        &pool,
        scope.owner(),
        "chain",
        &[
            ("ghost", "m0"),
            ("groq", "m1"),
            ("gemini", "m2"),
            ("cerebras", "m3"),
        ],
        ada.id,
    )
    .await;
    groq.push_call_outcome(CallOutcome::Error(ProviderError::RateLimited {
        retry_after: Some(Duration::from_secs(5)),
        rate_limit: None,
    }));
    gemini.push_call_outcome(CallOutcome::Error(ProviderError::Timeout));
    cerebras.set_call_outcome(ok_outcome("ok"));
    let RouteResult::Collected(collected) = router
        .route(scope, &with_text(request("chain"), "hi"))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    assert_eq!(collected.provider_id, "cerebras");
    assert_eq!(
        format_attempts_header(&collected.attempts).as_deref(),
        Some("groq/m1;429,gemini/m2;timeout")
    );
    assert_eq!(collected.attempts.iter().filter(|a| a.tried).count(), 2);

    let cases: Vec<(ProviderError, AttemptReason, Option<&str>, RouteError, bool)> = vec![
        (
            ProviderError::RateLimited {
                retry_after: Some(Duration::from_secs(5)),
                rate_limit: None,
            },
            AttemptReason::RateLimited,
            Some("429"),
            RouteError::RateLimited {
                retry_after: Some(Duration::from_secs(5)),
            },
            true,
        ),
        (
            ProviderError::Transient {
                status: Some(503),
                retry_after: None,
            },
            AttemptReason::ProviderFailed { status: Some(503) },
            Some("503"),
            RouteError::ProviderFailed,
            true,
        ),
        (
            ProviderError::Transient {
                status: None,
                retry_after: None,
            },
            AttemptReason::ProviderFailed { status: None },
            Some("connect"),
            RouteError::ProviderFailed,
            true,
        ),
        (
            ProviderError::Timeout,
            AttemptReason::ProviderTimeout,
            Some("timeout"),
            RouteError::ProviderTimeout,
            true,
        ),
        (
            ProviderError::ModelNotFound,
            AttemptReason::ModelNotFound,
            Some("404"),
            RouteError::ModelNotFound,
            true,
        ),
        (
            ProviderError::AuthFailed { status: 403 },
            AttemptReason::KeyAuthFailed { status: Some(403) },
            Some("403"),
            RouteError::ProviderAuthFailed,
            true,
        ),
        (
            ProviderError::Rejected {
                message: Content::new("the provider rejected the request"),
            },
            AttemptReason::ProviderFailed { status: None },
            None,
            RouteError::ProviderRejected {
                message: Content::new("the provider rejected the request"),
            },
            false,
        ),
        (
            ProviderError::ContextLengthExceeded,
            AttemptReason::ProviderFailed { status: None },
            None,
            RouteError::ContextLengthExceeded,
            false,
        ),
    ];
    let mut index = 0_u32;
    for (provider_error, expected_reason, header, expected_concrete, falls_back) in cases {
        index += 1;
        let user = insert_user(&pool, &format!("case-user-{index}")).await;
        let case_scope = OwnerScope::personal(actor(&user));
        create_key(&store, case_scope, "groq", "g", KeyStatus::Valid).await;
        create_key(&store, case_scope, "gemini", "gm", KeyStatus::Valid).await;
        let alias = format!("case-{index}");
        let step1 = format!("m{index}");
        saved_route(
            &pool,
            case_scope.owner(),
            &alias,
            &[("groq", &step1), ("gemini", "backup")],
            user.id,
        )
        .await;
        groq.push_call_outcome(CallOutcome::Error(provider_error.clone()));
        gemini.push_call_outcome(ok_outcome("fallback"));

        let before_groq = groq.recorded_calls().len();
        let before_gemini = gemini.recorded_calls().len();
        let result = router
            .route(case_scope, &with_text(request(&alias), "hi"))
            .await;
        if falls_back {
            let RouteResult::Collected(collected) = result.unwrap() else {
                panic!("expected collected");
            };
            assert_eq!(collected.provider_id, "gemini");
            let attempt = &collected.attempts[0];
            assert_eq!(
                attempt.reason, expected_reason,
                "case {index}: {:?}",
                collected.attempts
            );
            assert!(attempt.tried);
            if let Some(token) = header {
                assert_eq!(
                    attempt.header_token(),
                    Some(format!("groq/{step1};{token}")),
                    "case {index}"
                );
            }
        } else {
            let error = result.err().unwrap();
            assert_eq!(
                std::mem::discriminant(&error),
                std::mem::discriminant(&expected_concrete),
                "case {index}"
            );
            assert_eq!(gemini.recorded_calls().len(), before_gemini, "case {index}");
        }
        assert_eq!(groq.recorded_calls().len(), before_groq + 1, "case {index}");

        // Concrete model gets its own answer, with a fresh key.
        let concrete_user = insert_user(&pool, &format!("concrete-user-{index}")).await;
        let concrete_scope = OwnerScope::personal(actor(&concrete_user));
        create_key(&store, concrete_scope, "groq", "g", KeyStatus::Valid).await;
        let concrete = format!("groq/m{index}c");
        groq.push_call_outcome(CallOutcome::Error(provider_error));
        let error = router
            .route(concrete_scope, &with_text(request(&concrete), "hi"))
            .await
            .err()
            .unwrap();
        assert_eq!(
            std::mem::discriminant(&error),
            std::mem::discriminant(&expected_concrete),
            "concrete case {index}: {error:?}"
        );
    }

    // StreamEvent::Error, an early end and UnknownToolCall on a concrete model are ProviderFailed.
    let u = insert_user(&pool, "u").await;
    let s = OwnerScope::personal(actor(&u));
    create_key(&store, s, "groq", "g2", KeyStatus::Valid).await;
    let stream_errors = [
        CallOutcome::events(vec![
            Ok(StreamEvent::Start {
                id: None,
                model: None,
            }),
            Ok(StreamEvent::Error {
                code: "server_error".into(),
                message: Content::new("internal"),
            }),
        ]),
        CallOutcome::events(vec![Ok(StreamEvent::Start {
            id: None,
            model: None,
        })]),
        CallOutcome::events(vec![
            Ok(StreamEvent::ToolCallDelta {
                index: 0,
                arguments_delta: Content::new("{}"),
            }),
            Ok(StreamEvent::Finish {
                reason: FinishReason::Stop,
            }),
        ]),
    ];
    for outcome in stream_errors {
        groq.push_call_outcome(outcome);
        let error = router
            .route(s, &with_text(request("groq/stream-bad"), "hi"))
            .await
            .err()
            .unwrap();
        assert!(matches!(error, RouteError::ProviderFailed), "{error:?}");
    }
    for _ in 0..2 {
        groq.push_call_outcome(CallOutcome::events(vec![Ok(StreamEvent::Error {
            code: "server_error".into(),
            message: Content::new("internal"),
        })]));
        let error = router
            .route(s, &with_text(request("groq/stream-bad"), "hi"))
            .await
            .err()
            .unwrap();
        assert!(matches!(error, RouteError::ProviderFailed));
    }
    // Five transient failures opened the circuit.
    let error = router
        .route(s, &with_text(request("groq/stream-bad"), "hi"))
        .await
        .err()
        .unwrap();
    assert!(
        matches!(error, RouteError::NoCapableProvider { ref attempts, should_retry: true, .. }
            if matches!(attempts[0].reason, AttemptReason::CircuitOpen)),
        "{error:?}"
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn skipped_steps_open_no_secret(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake({
        let mut descriptor = descriptor(api_key(), "gemini");
        descriptor.capabilities = provider_capabilities(true, &["web_search"]);
        descriptor
    });
    let kaggle = fake(personal_only());
    let registry = registry_of(vec![
        Arc::clone(&groq),
        Arc::clone(&gemini),
        Arc::clone(&kaggle),
    ]);
    for id in ["groq", "gemini", "kaggle"] {
        enable_provider(&pool, id).await;
    }
    groq.set_call_outcome(ok_outcome("groq"));
    gemini.set_call_outcome(ok_outcome("gemini"));
    let store = shared.store(&pool);
    let (router, circuits, limits) =
        shared.router_with_health(&pool, &store, &registry, default_options());

    // Row 6: missing capability skips before the secret is opened.
    let cap_scope = fresh_scope(&pool, "cap").await;
    let cap_key = create_key(&store, cap_scope, "groq", "cap", KeyStatus::Valid).await;
    corrupt_secret(&pool, cap_key.id).await;
    let error = router
        .route(cap_scope, &with_url_image(request("groq/m")))
        .await
        .err()
        .unwrap();
    assert!(matches!(
        error,
        RouteError::CapabilityUnsupported {
            capability: axon_core::gateway::MissingCapability::RemoteMedia
        }
    ));

    // Row 5: auth_failed skips before the secret is opened.
    let auth_scope = fresh_scope(&pool, "auth").await;
    create_key(&store, auth_scope, "groq", "auth", KeyStatus::AuthFailed).await;
    let error = router
        .route(auth_scope, &with_text(request("groq/m-auth"), "hi"))
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::ProviderAuthFailed), "{error:?}");

    // Row 7: no active session skips before the secret is opened.
    let session_scope = fresh_scope(&pool, "session").await;
    let session_key =
        create_key(&store, session_scope, "kaggle", "session", KeyStatus::Valid).await;
    corrupt_secret(&pool, session_key.id).await;
    let error = router
        .route(session_scope, &with_text(request("kaggle/m"), "hi"))
        .await
        .err()
        .unwrap();
    assert!(
        matches!(error, RouteError::NoCapableProvider { .. }),
        "{error:?}"
    );

    // Row 8: open circuit skips before the secret is opened.
    let circuit_scope = fresh_scope(&pool, "circuit").await;
    let circuit_key = create_key(&store, circuit_scope, "groq", "circuit", KeyStatus::Valid).await;
    corrupt_secret(&pool, circuit_key.id).await;
    let identity = identity_of(&circuit_key);
    for _ in 0..5 {
        circuits
            .admit(&identity, "m-circuit")
            .unwrap()
            .transient_failure();
    }
    let error = router
        .route(circuit_scope, &with_text(request("groq/m-circuit"), "hi"))
        .await
        .err()
        .unwrap();
    let RouteError::NoCapableProvider { attempts, .. } = error else {
        panic!("expected no capable provider");
    };
    assert_eq!(attempts[0].reason, AttemptReason::CircuitOpen);

    // Row 9: used-up rate window skips before the secret is opened.
    let rate_scope = fresh_scope(&pool, "rate").await;
    let rate_key = create_key(&store, rate_scope, "groq", "rate", KeyStatus::Valid).await;
    corrupt_secret(&pool, rate_key.id).await;
    let identity = identity_of(&rate_key);
    limits.record_window(
        identity,
        axon_router::RateLimitWindow {
            remaining_requests: Some(0),
            reset_requests_at: Some(shared.clock.now() + time::Duration::seconds(60)),
            ..axon_router::RateLimitWindow::default()
        },
    );
    let error = router
        .route(rate_scope, &with_text(request("groq/m-rate"), "hi"))
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::RateLimited { .. }), "{error:?}");

    // A step that is not skipped ends as Internal and never calls the provider.
    let open_scope = fresh_scope(&pool, "open").await;
    let open_key = create_key(&store, open_scope, "groq", "open", KeyStatus::Valid).await;
    corrupt_secret(&pool, open_key.id).await;
    let calls_before = groq.recorded_calls().len();
    let error = router
        .route(open_scope, &with_text(request("groq/m-open"), "hi"))
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::Internal(_)), "{error:?}");
    assert_eq!(groq.recorded_calls().len(), calls_before);

    // A trial permit whose step is skipped for its rate-limit window gives the slot back.
    let trial_scope = fresh_scope(&pool, "trial").await;
    let trial_key = create_key(&store, trial_scope, "groq", "trial", KeyStatus::Valid).await;
    let identity = identity_of(&trial_key);
    for _ in 0..5 {
        circuits
            .admit(&identity, "m-trial")
            .unwrap()
            .transient_failure();
    }
    shared.clock.advance(time::Duration::seconds(30));
    limits.record_window(
        identity,
        axon_router::RateLimitWindow {
            remaining_requests: Some(0),
            reset_requests_at: Some(shared.clock.now() + time::Duration::seconds(5)),
            ..axon_router::RateLimitWindow::default()
        },
    );
    let error = router
        .route(trial_scope, &with_text(request("groq/m-trial"), "hi"))
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::RateLimited { .. }), "{error:?}");
    shared.clock.advance(time::Duration::seconds(6));
    groq.push_call_outcome(ok_outcome("trial-ok"));
    let result = router
        .route(trial_scope, &with_text(request("groq/m-trial"), "hi"))
        .await
        .unwrap();
    assert_eq!(response_text(result), "trial-ok");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn auth_failed_marks_unrotated_key_and_leaves_rotated_key_alone(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake(descriptor(api_key(), "gemini"));
    let registry = registry_of(vec![Arc::clone(&groq), Arc::clone(&gemini)]);
    for id in ["groq", "gemini"] {
        enable_provider(&pool, id).await;
    }
    gemini.set_call_outcome(ok_outcome("gemini"));
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    let key = create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, scope, "gemini", "gm", KeyStatus::Valid).await;

    groq.push_call_outcome(CallOutcome::Error(ProviderError::AuthFailed {
        status: 401,
    }));
    let error = router
        .route(scope, &with_text(request("groq/m"), "hi"))
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::ProviderAuthFailed));
    assert_eq!(
        store.get(scope, key.id).await.unwrap().status,
        KeyStatus::AuthFailed
    );
    let calls = groq.recorded_calls().len();
    let error = router
        .route(scope, &with_text(request("groq/m"), "hi"))
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::ProviderAuthFailed));
    assert_eq!(groq.recorded_calls().len(), calls);

    // On an alias the marked key is skipped and the next step serves.
    saved_route(
        &pool,
        scope.owner(),
        "auth-alias",
        &[("groq", "m"), ("gemini", "m2")],
        ada.id,
    )
    .await;
    let RouteResult::Collected(collected) = router
        .route(scope, &with_text(request("auth-alias"), "hi"))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    assert_eq!(collected.provider_id, "gemini");
    assert_eq!(
        collected.attempts[0].reason,
        AttemptReason::KeyAuthFailed { status: None }
    );

    // A concurrent rotation before AuthFailed returns keeps the new revision valid.
    let bob = insert_user(&pool, "bob").await;
    let bscope = OwnerScope::personal(actor(&bob));
    let rotating = create_key(&store, bscope, "groq", "r", KeyStatus::Valid).await;
    groq.push_call_outcome(CallOutcome::Stream {
        steps: vec![
            CallStep::Gate,
            CallStep::Event(Err(ProviderError::AuthFailed { status: 403 })),
        ],
        rate_limit: None,
        dropped_params: Vec::new(),
    });
    let router_for_task = router.clone();
    let handle = tokio::spawn(async move {
        router_for_task
            .route(bscope, &with_text(request("groq/m-rot"), "hi"))
            .await
    });
    groq.wait_until_call_gate().await;
    store
        .rotate(
            bscope,
            rotating.id,
            rotating.revision,
            &SecretString::from("sk-new-1234567890abcdefgh"),
            KeyStatus::Valid,
            None,
        )
        .await
        .unwrap();
    groq.release_call_gate();
    let outcome = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(outcome, Err(RouteError::ProviderAuthFailed)));
    assert_eq!(
        store.get(bscope, rotating.id).await.unwrap().status,
        KeyStatus::Valid
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn streaming_fallback_stops_at_first_content_chunk(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake(descriptor(api_key(), "gemini"));
    let registry = registry_of(vec![Arc::clone(&groq), Arc::clone(&gemini)]);
    for id in ["groq", "gemini"] {
        enable_provider(&pool, id).await;
    }
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, scope, "gemini", "gm", KeyStatus::Valid).await;
    let mut request_stream = with_text(request("stream-alias"), "hi");
    request_stream.stream = true;
    saved_route(
        &pool,
        scope.owner(),
        "stream-alias",
        &[("groq", "m1"), ("gemini", "m2")],
        ada.id,
    )
    .await;

    // Start + StreamEvent::Error before content falls back and records ;error.
    groq.push_call_outcome(CallOutcome::events(vec![
        Ok(StreamEvent::Start {
            id: None,
            model: None,
        }),
        Ok(StreamEvent::Error {
            code: "server_error".into(),
            message: Content::new("internal"),
        }),
    ]));
    gemini.push_call_outcome(CallOutcome::events(vec![
        Ok(StreamEvent::Start {
            id: None,
            model: None,
        }),
        Ok(StreamEvent::TextDelta {
            text: Content::new("ok"),
            opaque: None,
        }),
        Ok(StreamEvent::Finish {
            reason: FinishReason::Stop,
        }),
    ]));
    let RouteResult::Streamed(streamed) = router.route(scope, &request_stream).await.unwrap()
    else {
        panic!("expected streamed");
    };
    assert_eq!(streamed.provider_id, "gemini");
    assert_eq!(
        format_attempts_header(&streamed.attempts).as_deref(),
        Some("groq/m1;error")
    );
    let events = drain(streamed.stream).await;
    assert!(
        events
            .iter()
            .any(|item| matches!(item, Ok(StreamEvent::TextDelta { .. })))
    );

    // After the first content the step is final and never falls back.
    for commit_event in [
        Ok(StreamEvent::TextDelta {
            text: Content::new("hi"),
            opaque: None,
        }),
        Ok(StreamEvent::ReasoningDelta {
            text: Content::new("thought"),
            redacted: false,
            opaque: None,
        }),
        Ok(StreamEvent::ToolCallStart {
            index: 0,
            id: "call".into(),
            name: "read".into(),
            namespace: None,
            kind: axon_core::gateway::ToolCallStartKind::Function,
            opaque: None,
        }),
    ] {
        let gemini_calls = gemini.recorded_calls().len();
        groq.push_call_outcome(CallOutcome::events(vec![
            Ok(StreamEvent::Start {
                id: None,
                model: None,
            }),
            commit_event,
            Err(ProviderError::Transient {
                status: Some(502),
                retry_after: None,
            }),
        ]));
        let RouteResult::Streamed(streamed) = router.route(scope, &request_stream).await.unwrap()
        else {
            panic!("expected streamed");
        };
        assert_eq!(streamed.provider_id, "groq");
        assert_eq!(gemini.recorded_calls().len(), gemini_calls);
        let events = drain(streamed.stream).await;
        assert!(events.contains(&Err(ProviderError::Transient {
            status: Some(502),
            retry_after: None,
        })));
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn non_streaming_falls_back_on_mid_stream_failure(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake(descriptor(api_key(), "gemini"));
    let registry = registry_of(vec![Arc::clone(&groq), Arc::clone(&gemini)]);
    for id in ["groq", "gemini"] {
        enable_provider(&pool, id).await;
    }
    let store = shared.store(&pool);
    let mut options = default_options();
    let router = shared.router(&pool, &store, &registry, options.clone());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, scope, "gemini", "gm", KeyStatus::Valid).await;
    saved_route(
        &pool,
        scope.owner(),
        "mid",
        &[("groq", "m1"), ("gemini", "m2")],
        ada.id,
    )
    .await;
    groq.push_call_outcome(CallOutcome::events(vec![
        Ok(StreamEvent::Start {
            id: None,
            model: None,
        }),
        Ok(StreamEvent::TextDelta {
            text: Content::new("partial"),
            opaque: None,
        }),
        Err(ProviderError::Transient {
            status: Some(502),
            retry_after: None,
        }),
    ]));
    gemini.push_call_outcome(ok_outcome("full"));
    let RouteResult::Collected(collected) = router
        .route(scope, &with_text(request("mid"), "hi"))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    assert_eq!(collected.provider_id, "gemini");
    assert_eq!(
        collected
            .response
            .parts
            .iter()
            .filter_map(|part| match part {
                ContentPart::Text { text, .. } => Some(text.as_str().to_owned()),
                _ => None,
            })
            .collect::<String>(),
        "full"
    );
    assert_eq!(
        format_attempts_header(&collected.attempts).as_deref(),
        Some("groq/m1;502")
    );

    // An answer over the bound is AnswerTooLarge, never falls back and counts no failure.
    options.max_collected_bytes = 600;
    let router = shared.router(&pool, &store, &registry, options);
    let gemini_calls = gemini.recorded_calls().len();
    for _ in 0..5 {
        groq.push_call_outcome(CallOutcome::events(vec![
            Ok(StreamEvent::Start {
                id: None,
                model: None,
            }),
            Ok(StreamEvent::TextDelta {
                text: Content::new("x".repeat(500)),
                opaque: None,
            }),
            Ok(StreamEvent::Finish {
                reason: FinishReason::Stop,
            }),
        ]));
        let error = router
            .route(scope, &with_text(request("mid"), "hi"))
            .await
            .err()
            .unwrap();
        assert!(matches!(error, RouteError::AnswerTooLarge), "{error:?}");
    }
    assert_eq!(gemini.recorded_calls().len(), gemini_calls);
    groq.push_call_outcome(ok_outcome("after"));
    let result = router
        .route(scope, &with_text(request("mid"), "hi"))
        .await
        .unwrap();
    assert_eq!(response_text(result), "after");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn kaggle_steps_always_run_last_regardless_of_position(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let kaggle = fake(personal_only());
    let sessions = Arc::new(FakeSessions::new());
    let registry = registry_of(vec![Arc::clone(&groq), Arc::clone(&kaggle)]);
    for id in ["groq", "kaggle"] {
        enable_provider(&pool, id).await;
    }
    let store = shared.store(&pool);
    let router = shared
        .router(&pool, &store, &registry, default_options())
        .with_sessions(sessions.clone());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, scope, "kaggle", "k", KeyStatus::Valid).await;
    sessions.set(scope.owner(), "kaggle", true);
    groq.set_call_outcome(ok_outcome("groq"));
    kaggle.set_call_outcome(ok_outcome("kaggle"));
    saved_route(
        &pool,
        scope.owner(),
        "kg",
        &[("kaggle", "km"), ("groq", "gm")],
        ada.id,
    )
    .await;

    let RouteResult::Collected(collected) = router
        .route(scope, &with_text(request("kg"), "hi"))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    assert_eq!(collected.provider_id, "groq");
    assert_eq!(groq.recorded_calls().len(), 1);
    assert_eq!(kaggle.recorded_calls().len(), 0);

    groq.push_call_outcome(CallOutcome::Error(ProviderError::Transient {
        status: Some(503),
        retry_after: None,
    }));
    let RouteResult::Collected(collected) = router
        .route(scope, &with_text(request("kg"), "hi"))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    assert_eq!(collected.provider_id, "kaggle");
    assert_eq!(groq.recorded_calls().len(), 2);
    assert_eq!(kaggle.recorded_calls().len(), 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn step_and_aggregate_timeouts_stop_fallback_on_deadline(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake(descriptor(api_key(), "gemini"));
    let registry = registry_of(vec![Arc::clone(&groq), Arc::clone(&gemini)]);
    for id in ["groq", "gemini"] {
        enable_provider(&pool, id).await;
    }
    let store = shared.store(&pool);
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, scope, "gemini", "gm", KeyStatus::Valid).await;
    saved_route(
        &pool,
        scope.owner(),
        "hang",
        &[("groq", "m1"), ("gemini", "m2")],
        ada.id,
    )
    .await;
    gemini.set_call_outcome(ok_outcome("gemini"));

    let mut options = default_options();
    options.first_byte_timeout = Duration::from_millis(100);
    let (router, circuits, _limits) = shared.router_with_health(&pool, &store, &registry, options);
    groq.push_call_outcome(CallOutcome::hang());
    let RouteResult::Collected(collected) = router
        .route(scope, &with_text(request("hang"), "hi"))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    assert_eq!(collected.provider_id, "gemini");
    assert_eq!(collected.attempts[0].reason, AttemptReason::ProviderTimeout);
    assert_eq!(
        format_attempts_header(&collected.attempts).as_deref(),
        Some("groq/m1;timeout")
    );
    let _ = circuits;

    // first_answer_timeout ends the search across hanging steps: no failure on the circuit.
    let mut options = default_options();
    options.first_byte_timeout = Duration::from_secs(30);
    options.first_answer_timeout = Duration::from_millis(300);
    let (router, circuits, _limits) = shared.router_with_health(&pool, &store, &registry, options);
    saved_route(
        &pool,
        scope.owner(),
        "hang2",
        &[("groq", "m3"), ("gemini", "m4")],
        ada.id,
    )
    .await;
    groq.push_call_outcome(CallOutcome::hang());
    let gemini_calls = gemini.recorded_calls().len();
    let error = router
        .route(scope, &with_text(request("hang2"), "hi"))
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::ProviderTimeout), "{error:?}");
    assert_eq!(gemini.recorded_calls().len(), gemini_calls);
    assert_eq!(
        circuits.entry_count(),
        0,
        "cut-short step counts no failure"
    );

    // A provider's own first_byte_timeout replaces the general one for its steps only.
    let mut options = default_options();
    options.first_byte_timeout = Duration::from_millis(100);
    options
        .provider_first_byte_timeouts
        .insert("groq".to_owned(), Duration::from_millis(300));
    let router = shared.router(&pool, &store, &registry, options);
    groq.push_call_outcome(CallOutcome::hang());
    let started = tokio::time::Instant::now();
    let result = router
        .route(scope, &with_text(request("hang"), "hi"))
        .await
        .unwrap();
    assert!(started.elapsed() >= Duration::from_millis(250));
    assert_eq!(response_text(result), "gemini");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn late_failure_starts_no_other_step(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake(descriptor(api_key(), "gemini"));
    let registry = registry_of(vec![Arc::clone(&groq), Arc::clone(&gemini)]);
    for id in ["groq", "gemini"] {
        enable_provider(&pool, id).await;
    }
    let store = shared.store(&pool);
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, scope, "gemini", "gm", KeyStatus::Valid).await;
    gemini.set_call_outcome(ok_outcome("gemini"));
    let mut options = default_options();
    options.first_answer_timeout = Duration::from_millis(300);
    options.idle_timeout = Duration::from_secs(30);
    let router = shared.router(&pool, &store, &registry, options);

    let gated_failure = CallOutcome::Stream {
        steps: vec![
            CallStep::Event(Ok(StreamEvent::TextDelta {
                text: Content::new("hi"),
                opaque: None,
            })),
            CallStep::Gate,
            CallStep::Event(Err(ProviderError::Transient {
                status: Some(500),
                retry_after: None,
            })),
        ],
        rate_limit: None,
        dropped_params: Vec::new(),
    };

    // Alias with a step left: ProviderTimeout, step 2 not called.
    saved_route(
        &pool,
        scope.owner(),
        "late",
        &[("groq", "m1"), ("gemini", "m2")],
        ada.id,
    )
    .await;
    groq.push_call_outcome(gated_failure.clone());
    let router_task = router.clone();
    let handle = tokio::spawn(async move {
        router_task
            .route(scope, &with_text(request("late"), "hi"))
            .await
    });
    groq.wait_until_call_gate().await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    groq.release_call_gate();
    let outcome = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .unwrap()
        .unwrap();
    let Err(error) = outcome else {
        panic!("expected an error");
    };
    assert!(matches!(error, RouteError::ProviderTimeout), "{error:?}");
    assert_eq!(gemini.recorded_calls().len(), 0);

    // As the last step of an alias: NoCapableProvider.
    saved_route(&pool, scope.owner(), "late-last", &[("groq", "m3")], ada.id).await;
    groq.push_call_outcome(gated_failure.clone());
    let router_task = router.clone();
    let handle = tokio::spawn(async move {
        router_task
            .route(scope, &with_text(request("late-last"), "hi"))
            .await
    });
    groq.wait_until_call_gate().await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    groq.release_call_gate();
    let error = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .unwrap()
        .unwrap()
        .err()
        .unwrap();
    assert!(
        matches!(
            error,
            RouteError::NoCapableProvider {
                should_retry: true,
                ..
            }
        ),
        "{error:?}"
    );

    // On a concrete model: its own failure.
    groq.push_call_outcome(gated_failure);
    let router_task = router.clone();
    let handle = tokio::spawn(async move {
        router_task
            .route(scope, &with_text(request("groq/m-concrete"), "hi"))
            .await
    });
    groq.wait_until_call_gate().await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    groq.release_call_gate();
    let error = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .unwrap()
        .unwrap()
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::ProviderFailed), "{error:?}");

    // Silence that ends at idle_timeout before first_answer_timeout falls back.
    let mut options = default_options();
    options.idle_timeout = Duration::from_millis(100);
    options.first_answer_timeout = Duration::from_secs(30);
    let router = shared.router(&pool, &store, &registry, options);
    groq.push_call_outcome(CallOutcome::Stream {
        steps: vec![
            CallStep::Event(Ok(StreamEvent::TextDelta {
                text: Content::new("hi"),
                opaque: None,
            })),
            CallStep::Hang,
        ],
        rate_limit: None,
        dropped_params: Vec::new(),
    });
    let result = router
        .route(scope, &with_text(request("late"), "hi"))
        .await
        .unwrap();
    assert_eq!(response_text(result), "gemini");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn circuit_and_rate_limit_integration_with_manual_clock(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake(descriptor(api_key(), "gemini"));
    let registry = registry_of(vec![Arc::clone(&groq), Arc::clone(&gemini)]);
    for id in ["groq", "gemini"] {
        enable_provider(&pool, id).await;
    }
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, scope, "gemini", "gm", KeyStatus::Valid).await;
    gemini.set_call_outcome(ok_outcome("gemini"));
    saved_route(
        &pool,
        scope.owner(),
        "health",
        &[("groq", "m"), ("gemini", "m2")],
        ada.id,
    )
    .await;

    for _ in 0..5 {
        groq.push_call_outcome(CallOutcome::Error(ProviderError::Transient {
            status: Some(503),
            retry_after: None,
        }));
        let _ = router
            .route(scope, &with_text(request("health"), "hi"))
            .await;
    }
    let groq_calls = groq.recorded_calls().len();
    let RouteResult::Collected(collected) = router
        .route(scope, &with_text(request("health"), "hi"))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    assert_eq!(collected.provider_id, "gemini");
    assert_eq!(collected.attempts[0].reason, AttemptReason::CircuitOpen);
    assert_eq!(groq.recorded_calls().len(), groq_calls);
    let gemini_calls = gemini.recorded_calls().len();

    // Advancing 30 s sends a trial to step 1 and closes the circuit on success.
    shared.clock.advance(time::Duration::seconds(30));
    groq.push_call_outcome(ok_outcome("trial"));
    let RouteResult::Collected(collected) = router
        .route(scope, &with_text(request("health"), "hi"))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    assert_eq!(collected.provider_id, "groq");
    assert_eq!(groq.recorded_calls().len(), groq_calls + 1);
    assert_eq!(gemini.recorded_calls().len(), gemini_calls);

    // ProviderCall.rate_limit with remaining_requests = 0 skips the step until the reset.
    let reset = shared.clock.now() + time::Duration::seconds(60);
    groq.push_call_outcome(CallOutcome::Stream {
        steps: vec![CallStep::Event(Ok(StreamEvent::Finish {
            reason: FinishReason::Stop,
        }))],
        rate_limit: Some(axon_router::RateLimitWindow {
            remaining_requests: Some(0),
            reset_requests_at: Some(reset),
            ..axon_router::RateLimitWindow::default()
        }),
        dropped_params: Vec::new(),
    });
    let result = router
        .route(scope, &with_text(request("groq/m9"), "hi"))
        .await
        .unwrap();
    assert!(matches!(result, RouteResult::Collected(_)));
    let calls = groq.recorded_calls().len();
    let error = router
        .route(scope, &with_text(request("groq/m9"), "hi"))
        .await
        .err()
        .unwrap();
    assert!(matches!(
        error,
        RouteError::RateLimited {
            retry_after: Some(_)
        }
    ));
    assert_eq!(groq.recorded_calls().len(), calls);
    shared.clock.advance(time::Duration::seconds(60));
    groq.push_call_outcome(ok_outcome("reset"));
    let result = router
        .route(scope, &with_text(request("groq/m9"), "hi"))
        .await
        .unwrap();
    assert_eq!(response_text(result), "reset");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn owner_isolation_personal_never_uses_team_key_and_vice_versa(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&groq)]);
    enable_provider(&pool, "groq").await;
    groq.set_call_outcome(ok_outcome("groq"));
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let team = create_team(&pool, "Team", ada.id).await;
    let personal = OwnerScope::personal(actor(&ada));
    let ada_team_scope = team_scope(actor(&ada), team.id);

    create_key(&store, personal, "groq", "personal", KeyStatus::AuthFailed).await;
    create_key(&store, ada_team_scope, "groq", "team", KeyStatus::Valid).await;
    // The personal key is auth_failed, the team key is valid: a team call serves.
    let RouteResult::Collected(_) = router
        .route(ada_team_scope, &with_text(request("groq/m"), "hi"))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    let error = router
        .route(personal, &with_text(request("groq/m"), "hi"))
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::ProviderAuthFailed));

    // Routes belong to their owner.
    saved_route(
        &pool,
        personal.owner(),
        "personal-alias",
        &[("groq", "m")],
        ada.id,
    )
    .await;
    assert!(matches!(
        router
            .route(ada_team_scope, &with_text(request("personal-alias"), "hi"))
            .await,
        Err(RouteError::ModelNotFound)
    ));
    saved_route(
        &pool,
        ada_team_scope.owner(),
        "team-alias",
        &[("groq", "m")],
        ada.id,
    )
    .await;
    assert!(matches!(
        router
            .route(personal, &with_text(request("team-alias"), "hi"))
            .await,
        Err(RouteError::ModelNotFound)
    ));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn route_error_redacts_provider_rejected_message(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&groq)]);
    enable_provider(&pool, "groq").await;
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    groq.push_call_outcome(CallOutcome::Error(ProviderError::Rejected {
        message: Content::new("SENTINEL provider message"),
    }));
    let error = router
        .route(scope, &with_text(request("groq/m"), "hi"))
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::ProviderRejected { .. }));
    for text in [format!("{error}"), format!("{error:?}")] {
        assert!(!text.contains("SENTINEL"), "{text}");
    }
}

fn start_event() -> StreamEvent {
    StreamEvent::Start {
        id: None,
        model: None,
    }
}

fn text_event(text: &str) -> StreamEvent {
    StreamEvent::TextDelta {
        text: Content::new(text),
        opaque: None,
    }
}

fn finish_event() -> StreamEvent {
    StreamEvent::Finish {
        reason: FinishReason::Stop,
    }
}

fn script(steps: Vec<CallStep>) -> CallOutcome {
    CallOutcome::Stream {
        steps,
        rate_limit: None,
        dropped_params: Vec::new(),
    }
}

fn event(event: StreamEvent) -> CallStep {
    CallStep::Event(Ok(event))
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn stream_error_before_content_falls_back_at_once(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake(descriptor(api_key(), "gemini"));
    let registry = registry_of(vec![Arc::clone(&groq), Arc::clone(&gemini)]);
    for id in ["groq", "gemini"] {
        enable_provider(&pool, id).await;
    }
    let store = shared.store(&pool);
    let mut options = default_options();
    options.first_byte_timeout = Duration::from_millis(500);
    let router = shared.router(&pool, &store, &registry, options);
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, scope, "gemini", "gm", KeyStatus::Valid).await;
    gemini.set_call_outcome(ok_outcome("ok"));
    saved_route(
        &pool,
        scope.owner(),
        "broken",
        &[("groq", "m1"), ("gemini", "m2")],
        ada.id,
    )
    .await;
    let mut streamed_request = with_text(request("broken"), "hi");
    streamed_request.stream = true;

    // Neither a `Finish` nor silence after the error hides it.
    for after_error in [event(finish_event()), CallStep::Hang] {
        groq.push_call_outcome(script(vec![
            event(start_event()),
            event(StreamEvent::Error {
                code: "server_error".into(),
                message: Content::new("internal"),
            }),
            after_error,
        ]));
        let RouteResult::Streamed(streamed) = router.route(scope, &streamed_request).await.unwrap()
        else {
            panic!("expected streamed");
        };
        assert_eq!(streamed.provider_id, "gemini");
        assert_eq!(
            format_attempts_header(&streamed.attempts).as_deref(),
            Some("groq/m1;error")
        );
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn slow_reader_is_not_a_provider_timeout(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&groq)]);
    enable_provider(&pool, "groq").await;
    let store = shared.store(&pool);
    let mut options = default_options();
    options.idle_timeout = Duration::from_millis(100);
    let router = shared.router(&pool, &store, &registry, options);
    let scope = fresh_scope(&pool, "ada").await;
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    groq.push_call_outcome(script(vec![
        event(start_event()),
        event(text_event("a")),
        event(text_event("b")),
        event(finish_event()),
    ]));
    let mut streamed_request = with_text(request("groq/m"), "hi");
    streamed_request.stream = true;
    let RouteResult::Streamed(mut streamed) = router.route(scope, &streamed_request).await.unwrap()
    else {
        panic!("expected streamed");
    };
    let mut events = Vec::new();
    while let Some(item) = streamed.stream.next().await {
        events.push(item);
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(
        events,
        vec![
            Ok(start_event()),
            Ok(text_event("a")),
            Ok(text_event("b")),
            Ok(finish_event()),
        ]
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn collected_answer_keeps_the_usage_after_finish(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&groq)]);
    enable_provider(&pool, "groq").await;
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let scope = fresh_scope(&pool, "ada").await;
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    let usage = axon_core::gateway::TokenUsage {
        input_tokens: 10,
        output_tokens: 5,
        cached_input_tokens: 0,
        cache_creation_input_tokens: 0,
        reasoning_tokens: None,
        estimated: false,
    };
    groq.push_call_outcome(script(vec![
        event(start_event()),
        event(text_event("hi")),
        event(finish_event()),
        event(StreamEvent::Usage(usage.clone())),
    ]));
    let RouteResult::Collected(collected) = router
        .route(scope, &with_text(request("groq/m"), "hi"))
        .await
        .unwrap()
    else {
        panic!("expected collected");
    };
    assert_eq!(collected.response.usage, Some(usage));

    // The answer is complete at its `Finish`: a failure after it takes nothing away.
    groq.push_call_outcome(script(vec![
        event(text_event("hi")),
        event(finish_event()),
        CallStep::Event(Err(ProviderError::Timeout)),
    ]));
    let result = router
        .route(scope, &with_text(request("groq/m"), "hi"))
        .await
        .unwrap();
    assert_eq!(response_text(result), "hi");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn rotating_a_key_leaves_its_old_health_behind(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&groq)]);
    enable_provider(&pool, "groq").await;
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let scope = fresh_scope(&pool, "ada").await;
    let key = create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    let call = with_text(request("groq/m"), "hi");

    groq.push_call_outcome(CallOutcome::Error(ProviderError::RateLimited {
        retry_after: Some(Duration::from_hours(5)),
        rate_limit: None,
    }));
    router.route(scope, &call).await.err().unwrap();
    let error = router.route(scope, &call).await.err().unwrap();
    assert!(matches!(error, RouteError::RateLimited { .. }), "{error:?}");
    let key = rotate(&store, scope, &key).await;
    groq.push_call_outcome(ok_outcome("new account"));
    assert_eq!(
        response_text(router.route(scope, &call).await.unwrap()),
        "new account"
    );

    for _ in 0..5 {
        groq.push_call_outcome(CallOutcome::Error(ProviderError::Transient {
            status: Some(503),
            retry_after: None,
        }));
        router.route(scope, &call).await.err().unwrap();
    }
    let calls = groq.recorded_calls().len();
    router.route(scope, &call).await.err().unwrap();
    assert_eq!(groq.recorded_calls().len(), calls, "the circuit is open");
    rotate(&store, scope, &key).await;
    groq.push_call_outcome(ok_outcome("closed"));
    assert_eq!(
        response_text(router.route(scope, &call).await.unwrap()),
        "closed"
    );
}

async fn rotate(store: &KeyStore, scope: OwnerScope, key: &CredentialRow) -> CredentialRow {
    let secret = SecretString::from("sk-test-zyxwvutsrqponmlk");
    store
        .rotate(scope, key.id, key.revision, &secret, KeyStatus::Valid, None)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn collected_trial_closes_the_circuit_at_its_first_content(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&groq)]);
    enable_provider(&pool, "groq").await;
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let scope = fresh_scope(&pool, "ada").await;
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    let call = with_text(request("groq/m"), "hi");
    let transient = || ProviderError::Transient {
        status: Some(503),
        retry_after: None,
    };
    for _ in 0..5 {
        groq.push_call_outcome(CallOutcome::Error(transient()));
        router.route(scope, &call).await.err().unwrap();
    }
    shared.clock.advance(time::Duration::seconds(30));

    // While the trial still generates its answer, other calls run.
    groq.push_call_outcome(script(vec![
        event(text_event("long")),
        CallStep::Gate,
        CallStep::Event(Err(transient())),
    ]));
    groq.push_call_outcome(ok_outcome("meanwhile"));
    let (trial, ()) = tokio::join!(router.route(scope, &call), async {
        groq.wait_until_call_gate().await;
        let meanwhile = router.route(scope, &call).await;
        groq.release_call_gate();
        assert_eq!(response_text(meanwhile.unwrap()), "meanwhile");
    });
    let error = trial.err().unwrap();
    assert!(matches!(error, RouteError::ProviderFailed), "{error:?}");

    // The trial's later failure is the first of a new count: four more open the circuit.
    for _ in 0..4 {
        groq.push_call_outcome(CallOutcome::Error(transient()));
        let error = router.route(scope, &call).await.err().unwrap();
        assert!(matches!(error, RouteError::ProviderFailed), "{error:?}");
    }
    let error = router.route(scope, &call).await.err().unwrap();
    assert!(
        matches!(error, RouteError::NoCapableProvider { .. }),
        "{error:?}"
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn rate_limit_without_retry_after_reports_the_wait_of_its_window(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&groq)]);
    enable_provider(&pool, "groq").await;
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    saved_route(&pool, scope.owner(), "limited", &[("groq", "m")], ada.id).await;
    groq.push_call_outcome(CallOutcome::Error(ProviderError::RateLimited {
        retry_after: None,
        rate_limit: Some(axon_router::RateLimitWindow {
            remaining_requests: Some(0),
            reset_requests_at: Some(shared.clock.now() + time::Duration::seconds(60)),
            ..axon_router::RateLimitWindow::default()
        }),
    }));
    let error = router
        .route(scope, &with_text(request("limited"), "hi"))
        .await
        .err()
        .unwrap();
    let RouteError::NoCapableProvider { retry_after, .. } = error else {
        panic!("expected no capable provider: {error:?}");
    };
    assert_eq!(retry_after, Some(Duration::from_secs(60)));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn route_recorded_propagates_dropped_params_ttft_and_steps_tried(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake(descriptor(api_key(), "gemini"));
    let registry = registry_of(vec![Arc::clone(&groq), Arc::clone(&gemini)]);
    enable_provider(&pool, "groq").await;
    enable_provider(&pool, "gemini").await;
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, scope, "gemini", "ge", KeyStatus::Valid).await;

    // Streamed: dropped_params are sorted and deduplicated, and ttft is recorded.
    groq.push_call_outcome(CallOutcome::Stream {
        steps: vec![
            CallStep::Sleep(Duration::from_millis(20)),
            CallStep::Event(Ok(StreamEvent::Start {
                id: None,
                model: None,
            })),
            CallStep::Event(Ok(StreamEvent::TextDelta {
                text: Content::new("hi"),
                opaque: None,
            })),
            CallStep::Event(Ok(StreamEvent::Finish {
                reason: FinishReason::Stop,
            })),
        ],
        rate_limit: None,
        dropped_params: vec!["b".into(), "a".into(), "b".into()],
    });
    let progress = axon_router::RouteProgress::default();
    let mut stream_request = with_text(request("groq/m"), "hi");
    stream_request.stream = true;
    let result = router
        .route_recorded(scope, &stream_request, &progress)
        .await
        .unwrap();
    let RouteResult::Streamed(streamed) = result else {
        panic!("expected a stream");
    };
    assert_eq!(streamed.dropped_params, ["a", "b"]);
    assert!(
        streamed.ttft >= Duration::from_millis(15),
        "{:?}",
        streamed.ttft
    );
    assert_eq!(progress.steps_tried(), 1);
    drain(streamed.stream).await;

    // Collected: dropped_params and ttft are propagated too.
    groq.push_call_outcome(
        CallOutcome::events(vec![
            Ok(StreamEvent::Start {
                id: None,
                model: None,
            }),
            Ok(StreamEvent::TextDelta {
                text: Content::new("answer"),
                opaque: None,
            }),
            Ok(StreamEvent::Finish {
                reason: FinishReason::Stop,
            }),
        ])
        .with_dropped_params(vec!["z".into(), "y".into(), "z".into()]),
    );
    let progress = axon_router::RouteProgress::default();
    let result = router
        .route_recorded(scope, &with_text(request("groq/m"), "hi"), &progress)
        .await
        .unwrap();
    let RouteResult::Collected(collected) = result else {
        panic!("expected a collected answer");
    };
    assert_eq!(collected.dropped_params, ["y", "z"]);
    assert!(collected.ttft.is_some());
    assert_eq!(progress.steps_tried(), 1);
    assert_eq!(response_text(RouteResult::Collected(collected)), "answer");

    // A skipped step tries nothing.
    let skipped = OwnerScope::personal(actor(&insert_user(&pool, "bob").await));
    let progress = axon_router::RouteProgress::default();
    assert!(
        router
            .route_recorded(skipped, &with_text(request("groq/m"), "hi"), &progress)
            .await
            .is_err()
    );
    assert_eq!(progress.steps_tried(), 0);

    // An alias that tries two failing steps counts both.
    saved_route(
        &pool,
        scope.owner(),
        "two",
        &[("groq", "m"), ("gemini", "m")],
        ada.id,
    )
    .await;
    groq.push_call_outcome(CallOutcome::Error(ProviderError::Transient {
        status: Some(500),
        retry_after: None,
    }));
    gemini.push_call_outcome(CallOutcome::Error(ProviderError::Transient {
        status: Some(500),
        retry_after: None,
    }));
    let progress = axon_router::RouteProgress::default();
    assert!(
        router
            .route_recorded(scope, &with_text(request("two"), "hi"), &progress)
            .await
            .is_err()
    );
    assert_eq!(progress.steps_tried(), 2);

    // Dropping the future while the first step hangs still counts it.
    groq.push_call_outcome(CallOutcome::hang());
    let progress = axon_router::RouteProgress::default();
    let hang_request = with_text(request("groq/m"), "hi");
    {
        let pending = router.route_recorded(scope, &hang_request, &progress);
        tokio::pin!(pending);
        let _ = tokio::time::timeout(Duration::from_millis(100), &mut pending).await;
    }
    assert_eq!(progress.steps_tried(), 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_rejected_message_never_holds_the_key_of_the_call(pool: PgPool) {
    let shared = Shared::new();
    let custom = fake(custom());
    let registry = registry_of(vec![Arc::clone(&custom)]);
    enable_provider(&pool, "custom").await;
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    let secret_text = SecretString::from("opaque-key-without-prefix-9f3".to_owned());
    let config = BTreeMap::from([("base_url".to_owned(), "https://example.test".to_owned())]);
    let key = store
        .create(
            scope,
            &CreateStoredKey {
                provider_id: "custom",
                label: "c",
                secret: Some(&secret_text),
                config: &config,
                status: KeyStatus::Valid,
                checked_at: None,
                notice_accepted_at: None,
                settings: &axon_core::gateway::KeySettings::default(),
            },
        )
        .await
        .unwrap();
    assert_eq!(key.provider_id, "custom");
    let leaks = |text: &str| {
        assert!(!text.contains("opaque-key-without-prefix-9f3"), "{text}");
        assert!(text.contains("[REDACTED]"), "{text}");
        assert!(text.contains("tail"), "{text}");
    };

    // From `call` itself.
    custom.push_call_outcome(CallOutcome::Error(ProviderError::Rejected {
        message: Content::new("before opaque-key-without-prefix-9f3 tail"),
    }));
    let error = router
        .route(scope, &with_text(request("custom/m"), "hi"))
        .await
        .err()
        .unwrap();
    let RouteError::ProviderRejected { message } = error else {
        panic!("expected rejected");
    };
    leaks(message.as_str());

    // Before the first content of a stream.
    custom.push_call_outcome(CallOutcome::events(vec![Err(ProviderError::Rejected {
        message: Content::new("pre opaque-key-without-prefix-9f3 tail"),
    })]));
    let error = router
        .route_recorded(
            scope,
            &{
                let mut r = with_text(request("custom/m"), "hi");
                r.stream = true;
                r
            },
            &axon_router::RouteProgress::default(),
        )
        .await
        .err()
        .unwrap();
    let RouteError::ProviderRejected { message } = error else {
        panic!("expected rejected");
    };
    leaks(message.as_str());

    // In the middle of a stream, after content started.
    custom.push_call_outcome(CallOutcome::events(vec![
        Ok(StreamEvent::Start {
            id: None,
            model: None,
        }),
        Ok(StreamEvent::TextDelta {
            text: Content::new("hi"),
            opaque: None,
        }),
        Err(ProviderError::Rejected {
            message: Content::new("mid opaque-key-without-prefix-9f3 tail"),
        }),
    ]));
    let result = router
        .route_recorded(
            scope,
            &{
                let mut r = with_text(request("custom/m"), "hi");
                r.stream = true;
                r
            },
            &axon_router::RouteProgress::default(),
        )
        .await
        .unwrap();
    let RouteResult::Streamed(streamed) = result else {
        panic!("expected a stream");
    };
    let items = drain(streamed.stream).await;
    let error = items
        .into_iter()
        .find_map(Result::err)
        .expect("a stream error");
    let ProviderError::Rejected { message } = error else {
        panic!("expected rejected");
    };
    leaks(message.as_str());

    // In the middle of a collected answer.
    custom.push_call_outcome(CallOutcome::events(vec![
        Ok(StreamEvent::TextDelta {
            text: Content::new("hi"),
            opaque: None,
        }),
        Err(ProviderError::Rejected {
            message: Content::new("collected opaque-key-without-prefix-9f3 tail"),
        }),
    ]));
    let error = router
        .route(scope, &with_text(request("custom/m"), "hi"))
        .await
        .err()
        .unwrap();
    let RouteError::ProviderRejected { message } = error else {
        panic!("expected rejected");
    };
    leaks(message.as_str());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_answer_too_large_for_the_provider_crate_ends_the_call(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake(descriptor(api_key(), "gemini"));
    let registry = registry_of(vec![Arc::clone(&groq), Arc::clone(&gemini)]);
    enable_provider(&pool, "groq").await;
    enable_provider(&pool, "gemini").await;
    let store = shared.store(&pool);
    let (router, _circuits, _limits) =
        shared.router_with_health(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, scope, "gemini", "ge", KeyStatus::Valid).await;
    saved_route(
        &pool,
        scope.owner(),
        "big",
        &[("groq", "m"), ("gemini", "m")],
        ada.id,
    )
    .await;
    groq.push_call_outcome(CallOutcome::Error(ProviderError::AnswerTooLarge));
    let error = router
        .route(scope, &with_text(request("big"), "hi"))
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::AnswerTooLarge));
    assert_eq!(gemini.recorded_calls().len(), 0);
    // The circuit saw an answer, not a failure: a second call reaches groq again.
    assert_eq!(groq.recorded_calls().len(), 1);
}

#[test]
fn attempt_reasons_have_stable_wire_values() {
    use axon_core::gateway::MissingCapability;
    assert_eq!(AttemptReason::UnknownProvider.as_str(), "unknown_provider");
    assert_eq!(AttemptReason::PersonalOnly.as_str(), "personal_only");
    assert_eq!(
        AttemptReason::ProviderDisabled.as_str(),
        "provider_disabled"
    );
    assert_eq!(AttemptReason::NoKey.as_str(), "no_key");
    assert_eq!(
        AttemptReason::KeyAuthFailed { status: Some(401) }.as_str(),
        "key_auth_failed"
    );
    assert_eq!(
        AttemptReason::CapabilityUnsupported(MissingCapability::Vision).as_str(),
        "capability_unsupported"
    );
    assert_eq!(AttemptReason::ContextTooSmall.as_str(), "context_too_small");
    assert_eq!(AttemptReason::NoActiveSession.as_str(), "no_active_session");
    assert_eq!(AttemptReason::CircuitOpen.as_str(), "circuit_open");
    assert_eq!(AttemptReason::RateLimited.as_str(), "rate_limited");
    assert_eq!(AttemptReason::ModelNotFound.as_str(), "model_not_found");
    assert_eq!(
        AttemptReason::ProviderFailed { status: None }.as_str(),
        "provider_failed"
    );
    assert_eq!(AttemptReason::ProviderTimeout.as_str(), "provider_timeout");
    assert_eq!(AttemptReason::StreamError.as_str(), "stream_error");
}

#[test]
fn attempt_headers_encode_unsafe_ids() {
    let attempt = axon_router::StepAttempt {
        provider_id: "groq".into(),
        model_id: "é a,b;c".into(),
        tried: true,
        reason: AttemptReason::RateLimited,
        retry_after: None,
    };
    assert_eq!(
        attempt.header_token().as_deref(),
        Some("groq/%C3%A9%20a%2Cb%3Bc;429")
    );
    assert_eq!(axon_router::header_text("plain"), "plain");
    assert_eq!(axon_router::header_text("100%"), "100%25");
}

fn with_effort(mut req: GatewayRequest, effort: RequestedEffort) -> GatewayRequest {
    req.reasoning = Some(ReasoningSettings {
        effort: Some(effort),
        budget_tokens: None,
        required: false,
    });
    req
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn each_step_gets_the_levels_of_its_own_model(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake(descriptor(api_key(), "gemini"));
    let registry = registry_of(vec![Arc::clone(&groq), Arc::clone(&gemini)]);
    enable_provider(&pool, "groq").await;
    enable_provider(&pool, "gemini").await;
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    create_key(&store, scope, "gemini", "ge", KeyStatus::Valid).await;
    let levels: ReasoningEfforts = [ReasoningEffort::Low, ReasoningEffort::High]
        .into_iter()
        .collect();
    seed_model(
        &pool,
        "gemini",
        "m2",
        ModelCapabilities {
            reasoning: Some(true),
            reasoning_efforts: Some(levels),
            ..ModelCapabilities::default()
        },
    )
    .await;
    seed_model(
        &pool,
        "groq",
        "off",
        ModelCapabilities {
            reasoning: Some(false),
            ..ModelCapabilities::default()
        },
    )
    .await;
    saved_route(
        &pool,
        scope.owner(),
        "alias",
        &[("groq", "unknown"), ("gemini", "m2")],
        ada.id,
    )
    .await;
    groq.push_call_outcome(CallOutcome::Error(ProviderError::Transient {
        status: Some(500),
        retry_after: None,
    }));
    gemini.push_call_outcome(ok_outcome("ok"));
    let result = router
        .route_recorded(
            scope,
            &with_effort(
                with_text(request("alias"), "hi"),
                RequestedEffort::Level(ReasoningEffort::High),
            ),
            &axon_router::RouteProgress::default(),
        )
        .await
        .unwrap();
    let _ = response_text(result);
    assert_eq!(
        groq.recorded_calls()[0].effort,
        EffortChoice::Unknown(ReasoningEffort::High)
    );
    assert_eq!(
        gemini.recorded_calls()[0].effort,
        EffortChoice::Level(ReasoningEffort::High)
    );

    // A model whose reasoning is false drops the level.
    groq.push_call_outcome(ok_outcome("ok"));
    router
        .route(
            scope,
            &with_effort(
                with_text(request("groq/off"), "hi"),
                RequestedEffort::Level(ReasoningEffort::High),
            ),
        )
        .await
        .unwrap();
    assert_eq!(
        groq.recorded_calls().last().unwrap().effort,
        EffortChoice::Dropped
    );

    // Without an effort, the choice is Unset.
    groq.push_call_outcome(ok_outcome("ok"));
    router
        .route(scope, &with_text(request("groq/off"), "hi"))
        .await
        .unwrap();
    assert_eq!(
        groq.recorded_calls().last().unwrap().effort,
        EffortChoice::Unset
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_unknown_effort_value_reaches_custom_only(pool: PgPool) {
    let shared = Shared::new();
    let custom = fake(custom());
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&custom), Arc::clone(&groq)]);
    enable_provider(&pool, "custom").await;
    enable_provider(&pool, "groq").await;
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    let custom_secret = SecretString::from("k".to_owned());
    let config = BTreeMap::from([("base_url".to_owned(), "https://example.test".to_owned())]);
    store
        .create(
            scope,
            &CreateStoredKey {
                provider_id: "custom",
                label: "c",
                secret: Some(&custom_secret),
                config: &config,
                status: KeyStatus::Valid,
                checked_at: None,
                notice_accepted_at: None,
                settings: &axon_core::gateway::KeySettings::default(),
            },
        )
        .await
        .unwrap();
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    let ultra = RequestedEffort::Other(EffortValue::Text("ultra".into()));

    custom.push_call_outcome(ok_outcome("ok"));
    router
        .route(
            scope,
            &with_effort(with_text(request("custom/m"), "hi"), ultra.clone()),
        )
        .await
        .unwrap();
    assert_eq!(
        custom.recorded_calls().last().unwrap().effort,
        EffortChoice::Value(EffortValue::Text("ultra".into()))
    );

    let calls = groq.recorded_calls().len();
    let progress = axon_router::RouteProgress::default();
    let error = router
        .route_recorded(
            scope,
            &with_effort(with_text(request("groq/m"), "hi"), ultra.clone()),
            &progress,
        )
        .await
        .err()
        .unwrap();
    assert!(matches!(error, RouteError::InvalidEffort));
    assert_eq!(groq.recorded_calls().len(), calls);
    assert_eq!(progress.steps_tried(), 0);

    saved_route(
        &pool,
        scope.owner(),
        "mixed",
        &[("groq", "m"), ("custom", "m")],
        ada.id,
    )
    .await;
    groq.push_call_outcome(CallOutcome::Error(ProviderError::Transient {
        status: Some(500),
        retry_after: None,
    }));
    custom.push_call_outcome(ok_outcome("from custom"));
    let result = router
        .route(
            scope,
            &with_effort(with_text(request("mixed"), "hi"), ultra),
        )
        .await
        .unwrap();
    assert_eq!(response_text(result), "from custom");
    assert_eq!(
        groq.recorded_calls().last().unwrap().effort,
        EffortChoice::Dropped
    );
    assert_eq!(
        custom.recorded_calls().last().unwrap().effort,
        EffortChoice::Value(EffortValue::Text("ultra".into()))
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn key_settings_choose_the_value_of_each_step(pool: PgPool) {
    let shared = Shared::new();
    let custom = fake(axon_router::testkit::custom());
    let groq = fake(api_key());
    let registry = registry_of(vec![Arc::clone(&custom), Arc::clone(&groq)]);
    enable_provider(&pool, "custom").await;
    enable_provider(&pool, "groq").await;
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    let key_secret = SecretString::from("k".to_owned());
    let config = BTreeMap::from([("base_url".to_owned(), "https://example.test".to_owned())]);
    let custom_key = store
        .create(
            scope,
            &CreateStoredKey {
                provider_id: "custom",
                label: "c",
                secret: Some(&key_secret),
                config: &config,
                settings: &axon_core::gateway::KeySettings::default(),
                status: KeyStatus::Valid,
                checked_at: None,
                notice_accepted_at: None,
            },
        )
        .await
        .unwrap();
    create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;

    let settings: axon_core::gateway::KeySettings = serde_json::from_value(serde_json::json!({
        "reasoning_efforts": {"high": "provider-high", "low": 11},
        "models": {
            "m": {"reasoning_efforts": {"high": 8192, "low": true, "ultra": "ultra-value"}}
        }
    }))
    .unwrap();
    store
        .update(
            scope,
            custom_key.id,
            &axon_keys::UpdateStoredKey {
                label: None,
                is_default: None,
                config: None,
                settings: Some(&settings),
                secret: None,
                status: None,
                checked_at: None,
                expected_revision: None,
            },
        )
        .await
        .unwrap();

    // The model dictionary wins: exact name, own name, and an undefined standard level chosen by the rules.
    custom.push_call_outcome(ok_outcome("ok"));
    router
        .route(
            scope,
            &with_effort(
                with_text(request("custom/m"), "hi"),
                RequestedEffort::Level(ReasoningEffort::High),
            ),
        )
        .await
        .unwrap();
    assert_eq!(
        custom.recorded_calls().last().unwrap().effort,
        EffortChoice::Value(EffortValue::Number(8192.into()))
    );
    custom.push_call_outcome(ok_outcome("ok"));
    router
        .route(
            scope,
            &with_effort(
                with_text(request("custom/m"), "hi"),
                RequestedEffort::Level(ReasoningEffort::Medium),
            ),
        )
        .await
        .unwrap();
    assert_eq!(
        custom.recorded_calls().last().unwrap().effort,
        EffortChoice::Value(EffortValue::Number(8192.into()))
    );
    custom.push_call_outcome(ok_outcome("ok"));
    router
        .route(
            scope,
            &with_effort(
                with_text(request("custom/m"), "hi"),
                RequestedEffort::Other(EffortValue::Text("ultra".into())),
            ),
        )
        .await
        .unwrap();
    assert_eq!(
        custom.recorded_calls().last().unwrap().effort,
        EffortChoice::Value(EffortValue::Text("ultra-value".into()))
    );

    // Another model uses the provider dictionary; none does not define it and stays dropped.
    custom.push_call_outcome(ok_outcome("ok"));
    router
        .route(
            scope,
            &with_effort(
                with_text(request("custom/other"), "hi"),
                RequestedEffort::Level(ReasoningEffort::High),
            ),
        )
        .await
        .unwrap();
    assert_eq!(
        custom.recorded_calls().last().unwrap().effort,
        EffortChoice::Value(EffortValue::Text("provider-high".into()))
    );

    // A value unknown to axon reaches custom as it came, is InvalidEffort on groq's concrete model,
    // and dropped on groq's alias step.
    custom.push_call_outcome(ok_outcome("ok"));
    router
        .route(
            scope,
            &with_effort(
                with_text(request("custom/other"), "hi"),
                RequestedEffort::Other(EffortValue::Bool(true)),
            ),
        )
        .await
        .unwrap();
    assert_eq!(
        custom.recorded_calls().last().unwrap().effort,
        EffortChoice::Value(EffortValue::Bool(true))
    );
    let progress = axon_router::RouteProgress::default();
    assert!(matches!(
        router
            .route_recorded(
                scope,
                &with_effort(
                    with_text(request("groq/m"), "hi"),
                    RequestedEffort::Other(EffortValue::Bool(true))
                ),
                &progress
            )
            .await,
        Err(RouteError::InvalidEffort)
    ));
    assert_eq!(progress.steps_tried(), 0);
    saved_route(
        &pool,
        scope.owner(),
        "mixed",
        &[("groq", "m"), ("custom", "other")],
        ada.id,
    )
    .await;
    groq.push_call_outcome(CallOutcome::Error(ProviderError::Transient {
        status: Some(500),
        retry_after: None,
    }));
    custom.push_call_outcome(ok_outcome("ok"));
    router
        .route(
            scope,
            &with_effort(
                with_text(request("mixed"), "hi"),
                RequestedEffort::Other(EffortValue::Bool(true)),
            ),
        )
        .await
        .unwrap();
    assert_eq!(
        groq.recorded_calls().last().unwrap().effort,
        EffortChoice::Dropped
    );
}

/// The settings `json` on the key `id`.
async fn set_settings(
    store: &KeyStore,
    scope: OwnerScope,
    id: axon_core::ProviderCredentialId,
    json: serde_json::Value,
) {
    let settings: axon_core::gateway::KeySettings = serde_json::from_value(json).unwrap();
    store
        .update(
            scope,
            id,
            &axon_keys::UpdateStoredKey {
                label: None,
                is_default: None,
                config: None,
                settings: Some(&settings),
                secret: None,
                status: None,
                checked_at: None,
                expected_revision: None,
            },
        )
        .await
        .unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn key_settings_apply_to_every_provider_and_give_way_to_the_catalog(pool: PgPool) {
    let shared = Shared::new();
    let groq = fake(api_key());
    let gemini = fake(descriptor(api_key(), "gemini"));
    let registry = registry_of(vec![Arc::clone(&groq), Arc::clone(&gemini)]);
    enable_provider(&pool, "groq").await;
    enable_provider(&pool, "gemini").await;
    let store = shared.store(&pool);
    let router = shared.router(&pool, &store, &registry, default_options());
    let ada = insert_user(&pool, "ada").await;
    let scope = OwnerScope::personal(actor(&ada));
    let groq_key = create_key(&store, scope, "groq", "g", KeyStatus::Valid).await;
    let gemini_key = create_key(&store, scope, "gemini", "ge", KeyStatus::Valid).await;
    seed_model(
        &pool,
        "groq",
        "m",
        ModelCapabilities {
            reasoning: Some(true),
            reasoning_efforts: Some(
                [ReasoningEffort::Low, ReasoningEffort::High]
                    .into_iter()
                    .collect(),
            ),
            ..ModelCapabilities::default()
        },
    )
    .await;

    let level = RequestedEffort::Level;
    let own = |name: &str| RequestedEffort::Other(EffortValue::Text(name.into()));
    let text = |value: &str| EffortChoice::Value(EffortValue::Text(value.into()));
    let provider_levels = serde_json::json!({"high": "provider-high", "low": null, "ultra": 9});
    let cases = [
        // The dictionary of the model, then the one of the provider.
        (
            serde_json::json!({
                "reasoning_efforts": provider_levels,
                "models": {"m": {"reasoning_efforts": {"high": true}}}
            }),
            level(ReasoningEffort::High),
            Some(EffortChoice::Value(EffortValue::Bool(true))),
        ),
        (
            serde_json::json!({"reasoning_efforts": provider_levels}),
            level(ReasoningEffort::High),
            Some(text("provider-high")),
        ),
        // No value means the name; a level that is not defined becomes a defined one.
        (
            serde_json::json!({"reasoning_efforts": provider_levels}),
            level(ReasoningEffort::Low),
            Some(text("low")),
        ),
        (
            serde_json::json!({"reasoning_efforts": provider_levels}),
            level(ReasoningEffort::Minimal),
            Some(text("low")),
        ),
        // `none` is never replaced, and neither own names nor an empty dictionary take a level.
        (
            serde_json::json!({"reasoning_efforts": provider_levels}),
            level(ReasoningEffort::None),
            Some(EffortChoice::Dropped),
        ),
        (
            serde_json::json!({"reasoning_efforts": {"ultra": 9, "turbo": null}}),
            level(ReasoningEffort::Medium),
            Some(EffortChoice::Dropped),
        ),
        (
            serde_json::json!({"reasoning_efforts": {}}),
            level(ReasoningEffort::High),
            Some(EffortChoice::Dropped),
        ),
        // An own name works on a provider other than `custom`, and only with an entry.
        (
            serde_json::json!({"reasoning_efforts": provider_levels}),
            own("ultra"),
            Some(EffortChoice::Value(EffortValue::Number(9.into()))),
        ),
        (
            serde_json::json!({
                "reasoning_efforts": provider_levels,
                "models": {"m": {"reasoning_efforts": {"high": true}}}
            }),
            own("ultra"),
            None,
        ),
        // Without a dictionary the catalog decides again.
        (
            serde_json::json!({}),
            level(ReasoningEffort::Medium),
            Some(EffortChoice::Level(ReasoningEffort::High)),
        ),
        (serde_json::json!({}), own("ultra"), None),
    ];
    for (settings, requested, expected) in cases {
        let case = format!("{settings} {expected:?}");
        set_settings(&store, scope, groq_key.id, settings).await;
        let calls = groq.recorded_calls().len();
        if expected.is_some() {
            groq.push_call_outcome(ok_outcome("ok"));
        }
        let result = router
            .route(
                scope,
                &with_effort(with_text(request("groq/m"), "hi"), requested),
            )
            .await;
        if let Some(expected) = expected {
            assert!(result.is_ok(), "{case}");
            assert_eq!(
                groq.recorded_calls().last().unwrap().effort,
                expected,
                "{case}"
            );
        } else {
            assert!(matches!(result, Err(RouteError::InvalidEffort)), "{case}");
            assert_eq!(groq.recorded_calls().len(), calls, "{case}");
        }
    }

    // An alias with two keys: each step gets the value of its own key.
    for (id, value) in [(groq_key.id, "of groq"), (gemini_key.id, "of gemini")] {
        let settings = serde_json::json!({"reasoning_efforts": {"high": value}});
        set_settings(&store, scope, id, settings).await;
    }
    saved_route(
        &pool,
        scope.owner(),
        "both",
        &[("groq", "m"), ("gemini", "m")],
        ada.id,
    )
    .await;
    groq.push_call_outcome(CallOutcome::Error(ProviderError::Transient {
        status: Some(500),
        retry_after: None,
    }));
    gemini.push_call_outcome(ok_outcome("ok"));
    router
        .route(
            scope,
            &with_effort(
                with_text(request("both"), "hi"),
                level(ReasoningEffort::High),
            ),
        )
        .await
        .unwrap();
    for (provider, value) in [(&groq, "of groq"), (&gemini, "of gemini")] {
        assert_eq!(
            provider.recorded_calls().last().unwrap().effort,
            text(value)
        );
    }
}
