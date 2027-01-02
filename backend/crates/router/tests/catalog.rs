//! The `LiteLLM` catalog parser, the catalog file validator, and the startup sync.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::time::Duration;

use axon_core::gateway::{ModelCapabilities, ReasoningEffort};
use axon_data::models::{self, CatalogModelInput};
use axon_router::Catalog;
use axon_router::catalog::{
    BuiltInAlias, BuiltInStep, CatalogError, CatalogFile, CatalogModel, EffortsFile, EffortsModel,
    MODELS_DEV_URL, OverrideEntry, SUPPORTED_CATALOG_PROVIDERS, parse_litellm_catalog,
    parse_models_dev_efforts, render_efforts_json, render_models_json, validate_catalog_files,
};
use serde_json::json;
use sqlx::PgPool;
use time::{Date, Month};

fn date(year: i32, month: Month, day: u8) -> Date {
    Date::from_calendar_date(year, month, day).unwrap()
}

fn pinned_date() -> Date {
    date(2026, Month::December, 31)
}

fn parse(json: &serde_json::Value) -> Result<CatalogFile, CatalogError> {
    parse_litellm_catalog(json.to_string().as_bytes(), "commit", pinned_date())
}

fn ids(file: &CatalogFile) -> Vec<(&str, &str)> {
    file.models
        .iter()
        .map(|model| (model.provider_id.as_str(), model.model_id.as_str()))
        .collect()
}

#[test]
fn parse_litellm_maps_providers_strips_prefixes_and_filters_non_chat() {
    let catalog = json!({
        "sample_spec": {"input_cost_per_token": 0},
        "groq/llama-3.3-70b-versatile": {"mode": "chat", "litellm_provider": "groq"},
        "gemini/gemini-2.5-flash": {"mode": "chat", "litellm_provider": "gemini"},
        "openrouter/anthropic/claude-sonnet-4": {"mode": "chat", "litellm_provider": "openrouter"},
        "cloudflare/@cf/meta/llama-3.3-70b-instruct-fp8-fast": {
            "mode": "chat",
            "litellm_provider": "cloudflare"
        },
        "command-a-03-2025": {"mode": "chat", "litellm_provider": "cohere_chat"},
        "deepseek-chat": {"mode": "chat", "litellm_provider": "deepseek"},
        "together-ai-up-to-4b": {"mode": "chat", "litellm_provider": "together_ai"},
        "together_ai/meta-llama/Llama-3.3-70B-Instruct-Turbo": {
            "mode": "chat",
            "litellm_provider": "together_ai"
        },
        "fireworks_ai/accounts/fireworks/models/deepseek-v3": {
            "mode": "chat",
            "litellm_provider": "fireworks_ai"
        },
        "cerebras/llama-3.3-70b": {"mode": "chat", "litellm_provider": "cerebras"},
        "deepseek/deepseek-chat": {"mode": "chat", "litellm_provider": "deepseek"},
        "mistral/mistral-large-latest": {"mode": "chat", "litellm_provider": "mistral"},
        "openai/text-embedding-3-small": {"mode": "embedding", "litellm_provider": "openai"},
        "openai/gpt-4o": {"mode": "chat", "litellm_provider": "openai"},
    });
    let file = parse(&catalog).unwrap();
    assert_eq!(file.source_commit, "commit");
    assert_eq!(file.source_date, pinned_date());
    assert_eq!(
        ids(&file),
        [
            ("cerebras", "llama-3.3-70b"),
            ("cloudflare", "@cf/meta/llama-3.3-70b-instruct-fp8-fast"),
            ("cohere", "command-a-03-2025"),
            ("deepseek", "deepseek-chat"),
            ("fireworks", "accounts/fireworks/models/deepseek-v3"),
            ("gemini", "gemini-2.5-flash"),
            ("groq", "llama-3.3-70b-versatile"),
            ("mistral", "mistral-large-latest"),
            ("openrouter", "anthropic/claude-sonnet-4"),
            ("together", "meta-llama/Llama-3.3-70B-Instruct-Turbo"),
        ]
    );
    for model in &file.models {
        assert_eq!(model.display_name, None);
    }
    let cohere = file
        .models
        .iter()
        .find(|model| model.provider_id == "cohere")
        .unwrap();
    assert_eq!(cohere.model_id, "command-a-03-2025");
}

#[test]
fn missing_litellm_flags_stay_unknown() {
    let catalog = json!({
        "groq/m": {
            "mode": "chat",
            "litellm_provider": "groq",
            "supports_function_calling": false,
            "supports_pdf_input": true,
            "max_input_tokens": 128_000,
            "max_output_tokens": 8192
        }
    });
    let file = parse(&catalog).unwrap();
    let capabilities = &file.models[0].capabilities;
    assert_eq!(capabilities.vision, None);
    assert_eq!(capabilities.json_schema, None);
    assert_eq!(capabilities.reasoning, None);
    assert_eq!(capabilities.tools, Some(false));
    assert_eq!(capabilities.documents, Some(true));
    assert_eq!(capabilities.context_window, Some(128_000));
    assert_eq!(capabilities.max_output_tokens, Some(8_192));

    let rendered = render_models_json(&file).unwrap();
    assert!(rendered.ends_with('\n'), "{rendered}");
    assert!(!rendered.contains("\"vision\""), "{rendered}");
    assert!(rendered.contains("\"tools\": false"), "{rendered}");
    assert!(
        rendered.contains("\"source_date\": \"2026-12-31\""),
        "{rendered}"
    );
    let reparsed: CatalogFile = serde_json::from_str(&rendered).unwrap();
    assert_eq!(reparsed, file);
    // Rendering the reparsed file is byte for byte the same.
    assert_eq!(render_models_json(&reparsed).unwrap(), rendered);
}

#[test]
fn parse_litellm_refuses_duplicates_and_bad_limits() {
    let duplicate = json!({
        "cohere_chat/foo": {"mode": "chat", "litellm_provider": "cohere_chat"},
        "foo": {"mode": "chat", "litellm_provider": "cohere_chat"}
    });
    let error = parse(&duplicate).unwrap_err();
    assert!(
        matches!(
            error,
            CatalogError::DuplicateModel {
                ref provider_id,
                ref model_id
            } if provider_id == "cohere" && model_id == "foo"
        ),
        "{error:?}"
    );

    for bad in [
        json!({"max_input_tokens": 0}),
        json!({"max_input_tokens": 1.5}),
        json!({"max_input_tokens": 2_147_483_648_i64}),
    ] {
        let catalog = json!({
            "groq/m": {
                "mode": "chat",
                "litellm_provider": "groq",
                "max_input_tokens": bad["max_input_tokens"]
            }
        });
        let error = parse(&catalog).unwrap_err();
        assert!(
            matches!(
                error,
                CatalogError::InvalidLimit {
                    name: "max_input_tokens",
                    ..
                }
            ),
            "{error:?}"
        );
    }
    let catalog = json!({
        "groq/m": {"mode": "chat", "litellm_provider": "groq", "max_output_tokens": 0}
    });
    assert!(matches!(
        parse(&catalog).unwrap_err(),
        CatalogError::InvalidLimit {
            name: "max_output_tokens",
            ..
        }
    ));
}

fn provider_models() -> Vec<CatalogModel> {
    let mut models: Vec<CatalogModel> = SUPPORTED_CATALOG_PROVIDERS
        .iter()
        .map(|provider_id| CatalogModel {
            provider_id: (*provider_id).to_owned(),
            model_id: "m".to_owned(),
            display_name: None,
            capabilities: ModelCapabilities::default(),
        })
        .collect();
    models.sort_by(|a, b| {
        (a.provider_id.as_str(), a.model_id.as_str())
            .cmp(&(b.provider_id.as_str(), b.model_id.as_str()))
    });
    models
}

fn models_json(extra: Vec<CatalogModel>) -> String {
    let mut models = provider_models();
    models.extend(extra);
    models.sort_by(|a, b| {
        (a.provider_id.as_str(), a.model_id.as_str())
            .cmp(&(b.provider_id.as_str(), b.model_id.as_str()))
    });
    render_models_json(&CatalogFile {
        source_commit: "commit".to_owned(),
        source_date: pinned_date(),
        models,
    })
    .unwrap()
}

fn chain(alias: &str, steps: &[(&str, &str)]) -> BuiltInAlias {
    BuiltInAlias {
        alias: alias.to_owned(),
        steps: steps
            .iter()
            .map(|&(provider_id, model_id)| BuiltInStep {
                provider_id: provider_id.to_owned(),
                model_id: model_id.to_owned(),
            })
            .collect(),
    }
}

fn full_chain(alias: &str) -> BuiltInAlias {
    let steps: Vec<(&str, &str)> = SUPPORTED_CATALOG_PROVIDERS
        .iter()
        .map(|provider| (*provider, "m"))
        .collect();
    chain(alias, &steps)
}

fn aliases_toml(aliases: &[BuiltInAlias]) -> String {
    let value = serde_json::to_value(
        aliases
            .iter()
            .map(|alias| {
                json!({
                    "alias": alias.alias,
                    "steps": alias.steps.iter().map(|step| json!({
                        "provider_id": step.provider_id,
                        "model_id": step.model_id
                    })).collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    // The alias schema is plain TOML `[[aliases]]`; render it by hand so the test does not need
    // the writer the product uses.
    let mut text = String::new();
    for alias in value.as_array().unwrap() {
        text.push_str("[[aliases]]\n");
        writeln!(text, "alias = {}", alias["alias"]).unwrap();
        text.push_str("steps = [\n");
        for step in alias["steps"].as_array().unwrap() {
            writeln!(
                text,
                "    {{ provider_id = {}, model_id = {} }},",
                step["provider_id"], step["model_id"]
            )
            .unwrap();
        }
        text.push_str("]\n\n");
    }
    text
}

fn valid_overrides() -> String {
    String::new()
}

fn valid_efforts_json() -> String {
    render_efforts_json(&EffortsFile {
        source_url: MODELS_DEV_URL.to_owned(),
        source_date: time::macros::date!(2027 - 01 - 01),
        models: Vec::new(),
    })
    .unwrap()
}

fn validate_one(
    models: &str,
    overrides: &str,
    aliases: &[BuiltInAlias],
) -> Result<Catalog, CatalogError> {
    validate_catalog_files(
        models,
        overrides,
        &aliases_toml(aliases),
        &valid_efforts_json(),
    )
}

#[test]
fn validate_catalog_files_rejects_experimental_or_missing_alias_targets() {
    let models = models_json(Vec::new());
    let valid = [full_chain("auto"), full_chain("coder")];
    assert!(validate_one(&models, &valid_overrides(), &valid).is_ok());

    // Missing `auto` or `coder`.
    assert!(validate_one(&models, &valid_overrides(), &[full_chain("coder")]).is_err());
    assert!(validate_one(&models, &valid_overrides(), &[full_chain("auto")]).is_err());

    // A chain without a step for one supported provider.
    let steps: Vec<(&str, &str)> = SUPPORTED_CATALOG_PROVIDERS
        .iter()
        .filter(|provider| **provider != "groq")
        .map(|provider| (*provider, "m"))
        .collect();
    let partial = [chain("auto", &steps), full_chain("coder")];
    assert!(validate_one(&models, &valid_overrides(), &partial).is_err());

    // Experimental, custom and ollama providers are refused in built-in aliases.
    for provider in ["kaggle", "aihorde", "custom", "ollama"] {
        let mut steps: Vec<(&str, &str)> = SUPPORTED_CATALOG_PROVIDERS
            .iter()
            .map(|p| (*p, "m"))
            .collect();
        steps.push((provider, "m"));
        let chains = [chain("auto", &steps), full_chain("coder")];
        let models_with_extra = models_json(vec![CatalogModel {
            provider_id: provider.to_owned(),
            model_id: "m".to_owned(),
            display_name: None,
            capabilities: ModelCapabilities::default(),
        }]);
        assert!(
            validate_one(&models_with_extra, &valid_overrides(), &chains).is_err(),
            "{provider}"
        );
    }

    // An unknown model target.
    let mut steps: Vec<(&str, &str)> = SUPPORTED_CATALOG_PROVIDERS
        .iter()
        .map(|p| (*p, "m"))
        .collect();
    steps.push(("groq", "missing"));
    let unknown = [chain("auto", &steps), full_chain("coder")];
    assert!(validate_one(&models, &valid_overrides(), &unknown).is_err());

    // A model id with spaces around it, which no provider would find.
    let mut steps: Vec<(&str, &str)> = SUPPORTED_CATALOG_PROVIDERS
        .iter()
        .map(|p| (*p, "m"))
        .collect();
    steps.push(("groq", " m "));
    let padded = [chain("auto", &steps), full_chain("coder")];
    assert!(validate_one(&models, &valid_overrides(), &padded).is_err());

    // Duplicate override entries and a blank display name.
    let duplicate_overrides = "[[overrides]]\nprovider_id = \"groq\"\nmodel_id = \"m\"\nvision = false\n\n[[overrides]]\nprovider_id = \"groq\"\nmodel_id = \"m\"\ntools = true\n";
    assert!(validate_one(&models, duplicate_overrides, &valid).is_err());
    let blank_name =
        "[[overrides]]\nprovider_id = \"abacus\"\nmodel_id = \"route-llm\"\ndisplay_name = \"\"\n";
    assert!(validate_one(&models, blank_name, &valid).is_err());

    // Invalid alias names.
    let mut names = vec![full_chain("auto"), full_chain("coder")];
    names.push(full_chain("Bad"));
    assert!(validate_one(&models, &valid_overrides(), &names).is_err());
    let mut slash = vec![full_chain("auto"), full_chain("coder")];
    slash.push(full_chain("a/b"));
    assert!(validate_one(&models, &valid_overrides(), &slash).is_err());
}

#[test]
fn compiled_catalog_is_valid() {
    let catalog = Catalog::compiled().unwrap();
    assert!(catalog.built_in_alias("auto").is_some());
    assert!(catalog.built_in_alias("coder").is_some());
    assert!(catalog.built_in_aliases().len() >= 2);
    for alias in ["auto", "coder"] {
        let steps = &catalog.built_in_alias(alias).unwrap().steps;
        for provider in SUPPORTED_CATALOG_PROVIDERS {
            assert!(
                steps.iter().any(|step| step.provider_id == *provider),
                "{alias} lacks {provider}"
            );
        }
    }
}

fn test_catalog(source_date: Date) -> Catalog {
    Catalog::from_parts(
        source_date,
        vec![CatalogModel {
            provider_id: "groq".to_owned(),
            model_id: "m1".to_owned(),
            display_name: Some("Compiled".to_owned()),
            capabilities: ModelCapabilities {
                vision: Some(true),
                ..ModelCapabilities::default()
            },
        }],
        vec![
            OverrideEntry {
                provider_id: "groq".to_owned(),
                model_id: "m1".to_owned(),
                vision: Some(false),
                ..OverrideEntry::default()
            },
            OverrideEntry {
                provider_id: "abacus".to_owned(),
                model_id: "route-llm".to_owned(),
                display_name: Some("RouteLLM".to_owned()),
                ..OverrideEntry::default()
            },
        ],
        Vec::new(),
        EffortsFile {
            source_url: MODELS_DEV_URL.to_owned(),
            source_date,
            models: Vec::new(),
        },
    )
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn startup_sync_never_downgrades_newer_refreshed_models_and_keeps_overrides(pool: PgPool) {
    let d1 = pinned_date();
    let d2 = date(2027, Month::January, 1);
    let refreshed = ModelCapabilities {
        vision: Some(true),
        tools: Some(true),
        ..ModelCapabilities::default()
    };
    let mut tx = pool.begin().await.unwrap();
    models::lock_catalog(&mut tx).await.unwrap();
    models::replace_compiled(
        &mut tx,
        &[CatalogModelInput {
            provider_id: "groq",
            model_id: "m1",
            display_name: Some("Refreshed"),
            capabilities: &refreshed,
            source_date: d2,
        }],
        d2,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    test_catalog(d1).sync(&pool).await.unwrap();

    let mut conn = pool.acquire().await.unwrap();
    let row = models::get(&mut conn, "groq", "m1").await.unwrap().unwrap();
    assert_eq!(row.source_date, d2);
    assert_eq!(row.display_name.as_deref(), Some("Refreshed"));
    assert_eq!(row.capabilities.vision, Some(false), "the override wins");
    assert_eq!(
        row.capabilities.tools,
        Some(true),
        "the refreshed field stays"
    );
    let added = models::get(&mut conn, "abacus", "route-llm")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(added.source_date, d1);
    assert_eq!(added.display_name.as_deref(), Some("RouteLLM"));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn concurrent_syncs_wait_for_each_other(pool: PgPool) {
    let catalog = test_catalog(pinned_date());
    let mut holder = pool.begin().await.unwrap();
    models::lock_catalog(&mut holder).await.unwrap();
    let mut waiting = Box::pin(catalog.sync(&pool));
    let early = tokio::time::timeout(Duration::from_millis(200), &mut waiting).await;
    assert!(early.is_err(), "the sync did not wait for the catalog lock");
    holder.rollback().await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .unwrap()
        .unwrap();
}

#[test]
fn litellm_reasoning_effort_levels_are_read_and_validated() {
    let date = pinned_date();
    let json = br#"{
        "groq/a": {"mode": "chat", "litellm_provider": "groq", "reasoning_effort_levels": ["low", "high"]},
        "groq/b": {"mode": "chat", "litellm_provider": "groq", "reasoning_effort_levels": []},
        "groq/c": {"mode": "chat", "litellm_provider": "groq", "reasoning_effort_levels": ["low", "turbo"]},
        "groq/d": {"mode": "chat", "litellm_provider": "groq", "reasoning_effort_levels": "high"}
    }"#;
    let error = parse_litellm_catalog(json, "c", date).unwrap_err();
    assert!(error.to_string().contains("array of strings"), "{error}");
    let json = br#"{
        "groq/a": {"mode": "chat", "litellm_provider": "groq", "reasoning_effort_levels": ["low", "high"]},
        "groq/b": {"mode": "chat", "litellm_provider": "groq", "reasoning_effort_levels": []},
        "groq/c": {"mode": "chat", "litellm_provider": "groq", "reasoning_effort_levels": ["low", "turbo"]},
        "groq/e": {"mode": "chat", "litellm_provider": "groq", "reasoning_effort_levels": ["turbo"]}
    }"#;
    let file = parse_litellm_catalog(json, "c", date).unwrap();
    let levels = |id: &str| {
        file.models
            .iter()
            .find(|model| model.model_id == id)
            .unwrap()
            .capabilities
            .reasoning_efforts
    };
    assert_eq!(
        levels("a"),
        Some(
            [ReasoningEffort::Low, ReasoningEffort::High]
                .into_iter()
                .collect()
        )
    );
    assert_eq!(levels("b"), None);
    assert_eq!(
        levels("c"),
        Some([ReasoningEffort::Low].into_iter().collect())
    );
    // Only names axon does not know: that says nothing about the levels it does know.
    assert_eq!(levels("e"), None);
    let json_out = render_models_json(&file).unwrap();
    let parsed: CatalogFile = serde_json::from_str(&json_out).unwrap();
    assert_eq!(
        parsed.models[0].capabilities.reasoning_efforts,
        Some(
            [ReasoningEffort::Low, ReasoningEffort::High]
                .into_iter()
                .collect()
        )
    );
}

#[test]
fn parse_models_dev_efforts_maps_providers_toggles_and_skips_default() {
    let date = pinned_date();
    let known: BTreeSet<(String, String)> = [
        ("deepseek", "d1"),
        ("fireworks", "f1"),
        ("together", "t1"),
        ("gemini", "g1"),
        ("cloudflare", "c1"),
        ("groq", "no-options"),
    ]
    .into_iter()
    .map(|(p, m)| (p.to_owned(), m.to_owned()))
    .collect();
    let json = br#"{
        "deepseek": {"models": {"d1": {"reasoning_options": [{"type": "effort", "values": ["low", "default", "high"]}, {"type": "toggle"}]}}},
        "fireworks-ai": {"models": {"f1": {"reasoning_options": [{"type": "toggle"}]}}},
        "togetherai": {"models": {"t1": {"reasoning_options": [{"type": "effort", "values": ["none", "low"]}, {"type": "toggle"}]}}},
        "google": {"models": {"g1": {"reasoning_options": [{"type": "effort", "values": ["minimal", "high"]}]}}},
        "cloudflare-workers-ai": {"models": {"c1": {"reasoning_options": [{"type": "budget_tokens", "min": 0}]}}},
        "groq": {"models": {"no-options": {}}}
    }"#;
    let file = parse_models_dev_efforts(json, MODELS_DEV_URL, date, &known).unwrap();
    let efforts = |provider: &str, model: &str| {
        file.models
            .iter()
            .find(|entry| entry.provider_id == provider && entry.model_id == model)
            .map(|entry| entry.efforts.clone())
    };
    assert_eq!(
        efforts("deepseek", "d1"),
        Some(vec!["none".into(), "low".into(), "high".into()])
    );
    assert_eq!(efforts("fireworks", "f1"), Some(vec!["none".into()]));
    assert_eq!(efforts("together", "t1"), Some(vec!["low".into()]));
    assert_eq!(
        efforts("gemini", "g1"),
        Some(vec!["minimal".into(), "high".into()])
    );
    assert_eq!(efforts("cloudflare", "c1"), None);
    assert_eq!(efforts("groq", "no-options"), None);
    let rendered = render_efforts_json(&file).unwrap();
    assert!(rendered.ends_with('\n'));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn sync_adds_the_extract_to_a_newer_refresh_and_overrides_keep_working(pool: PgPool) {
    let d1 = pinned_date();
    let d2 = date(2027, Month::January, 1);
    let mut tx = pool.begin().await.unwrap();
    models::lock_catalog(&mut tx).await.unwrap();
    let caps = ModelCapabilities::default();
    models::replace_compiled(
        &mut tx,
        &[CatalogModelInput {
            provider_id: "groq",
            model_id: "m1",
            display_name: Some("Refreshed"),
            capabilities: &caps,
            source_date: d2,
        }],
        d2,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let catalog = Catalog::from_parts(
        d1,
        Vec::new(),
        vec![
            OverrideEntry {
                provider_id: "groq".to_owned(),
                model_id: "m1".to_owned(),
                reasoning_efforts: Some(vec!["max".to_owned()]),
                ..OverrideEntry::default()
            },
            OverrideEntry {
                provider_id: "groq".to_owned(),
                model_id: "only".to_owned(),
                display_name: Some("Only".to_owned()),
                ..OverrideEntry::default()
            },
        ],
        Vec::new(),
        EffortsFile {
            source_url: MODELS_DEV_URL.to_owned(),
            source_date: d1,
            models: vec![
                EffortsModel {
                    provider_id: "groq".to_owned(),
                    model_id: "m1".to_owned(),
                    efforts: vec!["low".to_owned(), "high".to_owned()],
                },
                EffortsModel {
                    provider_id: "groq".to_owned(),
                    model_id: "missing".to_owned(),
                    efforts: vec!["low".to_owned()],
                },
                EffortsModel {
                    provider_id: "groq".to_owned(),
                    model_id: "only".to_owned(),
                    efforts: vec!["low".to_owned(), "high".to_owned()],
                },
            ],
        },
    );
    catalog.sync(&pool).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let row = models::get(&mut conn, "groq", "m1").await.unwrap().unwrap();
    assert_eq!(row.source_date, d2, "source_date stays");
    assert_eq!(
        row.capabilities.reasoning_efforts,
        Some([ReasoningEffort::Max].into_iter().collect())
    );
    assert!(
        models::get(&mut conn, "groq", "missing")
            .await
            .unwrap()
            .is_none()
    );
    let only = models::get(&mut conn, "groq", "only")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(only.display_name.as_deref(), Some("Only"));
    assert_eq!(
        only.capabilities.reasoning_efforts,
        Some(
            [ReasoningEffort::Low, ReasoningEffort::High]
                .into_iter()
                .collect()
        ),
        "an override-only model takes the extract's levels"
    );
}

#[test]
fn merged_models_applies_extract_efforts_to_override_only_models() {
    let catalog = Catalog::from_parts(
        pinned_date(),
        Vec::new(),
        vec![OverrideEntry {
            provider_id: "groq".to_owned(),
            model_id: "only".to_owned(),
            display_name: Some("Only".to_owned()),
            ..OverrideEntry::default()
        }],
        Vec::new(),
        EffortsFile {
            source_url: MODELS_DEV_URL.to_owned(),
            source_date: pinned_date(),
            models: vec![EffortsModel {
                provider_id: "groq".to_owned(),
                model_id: "only".to_owned(),
                efforts: vec!["low".to_owned(), "high".to_owned()],
            }],
        },
    );
    let only = catalog
        .merged_models()
        .into_iter()
        .find(|model| model.provider_id == "groq" && model.model_id == "only")
        .unwrap();
    assert_eq!(only.display_name.as_deref(), Some("Only"));
    assert_eq!(
        only.capabilities.reasoning_efforts,
        Some(
            [ReasoningEffort::Low, ReasoningEffort::High]
                .into_iter()
                .collect()
        )
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn deepseek_models_take_no_json_schema(pool: PgPool) {
    let catalog = Catalog::compiled().unwrap();
    catalog.sync(&pool).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let rows = models::list_for_enabled_providers(&mut conn).await.unwrap();
    let deepseek: Vec<_> = rows
        .into_iter()
        .filter(|row| row.provider_id == "deepseek")
        .collect();
    assert_eq!(deepseek.len(), 10);
    for row in deepseek {
        assert_eq!(
            row.capabilities.json_schema,
            Some(false),
            "{}",
            row.model_id
        );
    }
}

#[test]
fn built_in_aliases_know_their_efforts() {
    let catalog = Catalog::compiled().unwrap();
    for alias in ["auto", "coder"] {
        for step in &catalog.built_in_alias(alias).unwrap().steps {
            if [
                "cerebras",
                "deepseek",
                "fireworks",
                "groq",
                "mistral",
                "together",
            ]
            .contains(&step.provider_id.as_str())
            {
                let model = catalog.merged_models().into_iter().find(|model| {
                    model.provider_id == step.provider_id && model.model_id == step.model_id
                });
                assert!(
                    model
                        .as_ref()
                        .and_then(|m| m.capabilities.reasoning_efforts)
                        .is_some(),
                    "{alias} step {}/{} has no known efforts",
                    step.provider_id,
                    step.model_id
                );
            }
        }
    }
}
