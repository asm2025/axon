//! The model catalog repository.

use axon_core::gateway::ModelCapabilities;
use axon_data::models::{self, CatalogModelInput, ModelOverrideInput};
use sqlx::PgPool;
use time::{Date, Month};

fn date(year: i32, month: Month, day: u8) -> Date {
    Date::from_calendar_date(year, month, day).unwrap()
}

async fn providers(pool: &PgPool) {
    sqlx::query(
        "INSERT INTO providers (id, enabled, experimental)
         VALUES ('groq', true, false), ('gemini', false, false)",
    )
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn models_replace_compiled_never_downgrades_newer_source_date_and_overrides_apply(
    pool: PgPool,
) {
    providers(&pool).await;
    let d1 = date(2026, Month::December, 31);
    let d2 = date(2027, Month::January, 1);
    let empty = ModelCapabilities::default();
    let compiled_caps = ModelCapabilities {
        vision: Some(true),
        context_window: Some(128_000),
        ..ModelCapabilities::default()
    };

    let mut tx = pool.begin().await.unwrap();
    assert_eq!(models::max_source_date(&mut tx).await.unwrap(), None);
    models::lock_catalog(&mut tx).await.unwrap();
    let inputs = [
        CatalogModelInput {
            provider_id: "groq",
            model_id: "m1",
            display_name: Some("M1"),
            capabilities: &compiled_caps,
            source_date: d1,
        },
        CatalogModelInput {
            provider_id: "gemini",
            model_id: "hidden",
            display_name: None,
            capabilities: &empty,
            source_date: d1,
        },
        CatalogModelInput {
            provider_id: "openrouter",
            model_id: "x/y",
            display_name: None,
            capabilities: &empty,
            source_date: d1,
        },
    ];
    models::replace_compiled(&mut tx, &inputs, d1)
        .await
        .unwrap();
    assert_eq!(models::max_source_date(&mut tx).await.unwrap(), Some(d1));

    let listed = models::list_for_enabled_providers(&mut tx).await.unwrap();
    let ids: Vec<(&str, &str)> = listed
        .iter()
        .map(|row| (row.provider_id.as_str(), row.model_id.as_str()))
        .collect();
    assert_eq!(ids, [("groq", "m1"), ("openrouter", "x/y")]);

    let row = models::get(&mut tx, "groq", "m1").await.unwrap().unwrap();
    assert_eq!(row.capabilities, compiled_caps);
    assert_eq!(row.capabilities.documents, None, "unknown stays unknown");
    assert_eq!(row.capabilities.tools, None, "unknown stays unknown");
    assert_eq!(row.capabilities.reasoning, None, "unknown stays unknown");
    assert_eq!(row.source_date, d1);

    // A newer refresh wrote fresher data for one model.
    let newer_caps = ModelCapabilities {
        vision: Some(true),
        tools: Some(true),
        ..ModelCapabilities::default()
    };
    let newer = [CatalogModelInput {
        provider_id: "groq",
        model_id: "m1",
        display_name: Some("Newer"),
        capabilities: &newer_caps,
        source_date: d2,
    }];
    models::replace_compiled(&mut tx, &newer, d2).await.unwrap();
    assert_eq!(models::max_source_date(&mut tx).await.unwrap(), Some(d2));

    // An older compiled catalog never downgrades it.
    let older_caps = ModelCapabilities {
        vision: Some(false),
        ..ModelCapabilities::default()
    };
    let older = [CatalogModelInput {
        provider_id: "groq",
        model_id: "m1",
        display_name: Some("Older"),
        capabilities: &older_caps,
        source_date: d1,
    }];
    models::replace_compiled(&mut tx, &older, d1).await.unwrap();
    let row = models::get(&mut tx, "groq", "m1").await.unwrap().unwrap();
    assert_eq!(row.source_date, d2);
    assert_eq!(row.display_name.as_deref(), Some("Newer"));
    assert_eq!(row.capabilities, newer_caps);

    // Overrides win on matching rows and keep the newer date; an unknown flag can be set.
    let overrides = [
        ModelOverrideInput {
            provider_id: "groq",
            model_id: "m1",
            display_name: None,
            vision: Some(false),
            documents: Some(false),
            tools: None,
            json_schema: None,
            reasoning: None,
            reasoning_efforts: None,
            context_window: Some(200_000),
            max_output_tokens: None,
        },
        ModelOverrideInput {
            provider_id: "abacus",
            model_id: "route-llm",
            display_name: Some("RouteLLM"),
            vision: None,
            documents: None,
            tools: None,
            json_schema: None,
            reasoning: None,
            reasoning_efforts: None,
            context_window: None,
            max_output_tokens: None,
        },
    ];
    models::apply_overrides(&mut tx, &overrides, d1)
        .await
        .unwrap();
    let row = models::get(&mut tx, "groq", "m1").await.unwrap().unwrap();
    assert_eq!(row.source_date, d2, "the override keeps the newer date");
    assert_eq!(row.display_name.as_deref(), Some("Newer"));
    assert_eq!(row.capabilities.vision, Some(false), "the override wins");
    assert_eq!(row.capabilities.documents, Some(false));
    assert_eq!(row.capabilities.tools, Some(true), "a known field stays");
    assert_eq!(row.capabilities.context_window, Some(200_000));
    assert_eq!(row.capabilities.json_schema, None);
    assert_eq!(row.capabilities.reasoning, None);
    assert_eq!(row.capabilities.max_output_tokens, None);

    let inserted = models::get(&mut tx, "abacus", "route-llm")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(inserted.source_date, d1);
    assert_eq!(inserted.display_name.as_deref(), Some("RouteLLM"));
    assert_eq!(inserted.capabilities, ModelCapabilities::default());
    tx.commit().await.unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn models_replace_compiled_removes_dropped_models_of_the_same_date(pool: PgPool) {
    let d = date(2026, Month::December, 31);
    let caps = ModelCapabilities::default();
    let both = [
        CatalogModelInput {
            provider_id: "groq",
            model_id: "a",
            display_name: None,
            capabilities: &caps,
            source_date: d,
        },
        CatalogModelInput {
            provider_id: "groq",
            model_id: "b",
            display_name: None,
            capabilities: &caps,
            source_date: d,
        },
    ];
    let mut tx = pool.begin().await.unwrap();
    models::lock_catalog(&mut tx).await.unwrap();
    models::replace_compiled(&mut tx, &both, d).await.unwrap();
    assert!(models::get(&mut tx, "groq", "b").await.unwrap().is_some());

    let only_a = [CatalogModelInput {
        provider_id: "groq",
        model_id: "a",
        display_name: None,
        capabilities: &caps,
        source_date: d,
    }];
    models::replace_compiled(&mut tx, &only_a, d).await.unwrap();
    assert!(models::get(&mut tx, "groq", "a").await.unwrap().is_some());
    assert!(models::get(&mut tx, "groq", "b").await.unwrap().is_none());
    tx.commit().await.unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn reasoning_efforts_round_trip_and_refuse_unknown_levels(pool: PgPool) {
    use axon_core::gateway::{ReasoningEffort, ReasoningEfforts};
    providers(&pool).await;
    let d1 = date(2026, Month::December, 31);
    let some: ReasoningEfforts = [ReasoningEffort::Low, ReasoningEffort::High]
        .into_iter()
        .collect();
    let none = ModelCapabilities {
        reasoning_efforts: Some(some),
        ..ModelCapabilities::default()
    };
    let empty = ModelCapabilities {
        reasoning_efforts: Some(ReasoningEfforts::EMPTY),
        ..ModelCapabilities::default()
    };
    let unknown = ModelCapabilities::default();
    let mut tx = pool.begin().await.unwrap();
    let inputs = [
        CatalogModelInput {
            provider_id: "groq",
            model_id: "some",
            display_name: None,
            capabilities: &none,
            source_date: d1,
        },
        CatalogModelInput {
            provider_id: "groq",
            model_id: "empty",
            display_name: None,
            capabilities: &empty,
            source_date: d1,
        },
        CatalogModelInput {
            provider_id: "groq",
            model_id: "unknown",
            display_name: None,
            capabilities: &unknown,
            source_date: d1,
        },
    ];
    models::replace_compiled(&mut tx, &inputs, d1)
        .await
        .unwrap();
    assert_eq!(
        models::get(&mut tx, "groq", "some")
            .await
            .unwrap()
            .unwrap()
            .capabilities
            .reasoning_efforts,
        Some(some)
    );
    assert_eq!(
        models::get(&mut tx, "groq", "empty")
            .await
            .unwrap()
            .unwrap()
            .capabilities
            .reasoning_efforts,
        Some(ReasoningEfforts::EMPTY)
    );
    assert_eq!(
        models::get(&mut tx, "groq", "unknown")
            .await
            .unwrap()
            .unwrap()
            .capabilities
            .reasoning_efforts,
        None
    );

    // An override without levels keeps the stored ones; one with levels replaces them.
    let keep = [ModelOverrideInput {
        provider_id: "groq",
        model_id: "some",
        display_name: None,
        vision: Some(true),
        documents: None,
        tools: None,
        json_schema: None,
        reasoning: None,
        reasoning_efforts: None,
        context_window: None,
        max_output_tokens: None,
    }];
    models::apply_overrides(&mut tx, &keep, d1).await.unwrap();
    assert_eq!(
        models::get(&mut tx, "groq", "some")
            .await
            .unwrap()
            .unwrap()
            .capabilities
            .reasoning_efforts,
        Some(some)
    );
    let replace = [ReasoningEffort::Max];
    let changed = [ModelOverrideInput {
        provider_id: "groq",
        model_id: "some",
        display_name: None,
        vision: None,
        documents: None,
        tools: None,
        json_schema: None,
        reasoning: None,
        reasoning_efforts: Some(&replace),
        context_window: None,
        max_output_tokens: None,
    }];
    models::apply_overrides(&mut tx, &changed, d1)
        .await
        .unwrap();
    let levels: ReasoningEfforts = [ReasoningEffort::Max].into_iter().collect();
    assert_eq!(
        models::get(&mut tx, "groq", "some")
            .await
            .unwrap()
            .unwrap()
            .capabilities
            .reasoning_efforts,
        Some(levels)
    );

    // apply_efforts changes only existing rows.
    let extract = [ReasoningEffort::Minimal];
    models::apply_efforts(
        &mut tx,
        &[
            models::ModelEffortsInput {
                provider_id: "groq",
                model_id: "empty",
                efforts: &extract,
            },
            models::ModelEffortsInput {
                provider_id: "groq",
                model_id: "missing",
                efforts: &extract,
            },
        ],
    )
    .await
    .unwrap();
    let empty_levels: ReasoningEfforts = [ReasoningEffort::Minimal].into_iter().collect();
    assert_eq!(
        models::get(&mut tx, "groq", "empty")
            .await
            .unwrap()
            .unwrap()
            .capabilities
            .reasoning_efforts,
        Some(empty_levels)
    );
    assert!(
        models::get(&mut tx, "groq", "missing")
            .await
            .unwrap()
            .is_none()
    );

    // The database refuses an unknown level.
    let refused = sqlx::query(
        "UPDATE models SET reasoning_efforts = ARRAY['turbo'] WHERE model_id = 'unknown'",
    )
    .execute(&mut *tx)
    .await
    .unwrap_err();
    assert_eq!(
        refused.as_database_error().unwrap().constraint(),
        Some("models_reasoning_efforts_check")
    );
}
