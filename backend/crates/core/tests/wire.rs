//! Wire types: unknown enum values, secrets, timestamps and the pairing with the domain enums.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::str::FromStr;

use axon_core::wire::{
    self, AdminProvider, AuditKind, AuthMode, CreateKeyRequest, CreateRouteRequest, CreatedToken,
    ErrorCode, KeyStatus, Model, ModelCapabilities, Problem, ProblemAttempt, ProviderKey,
    RotateKeyRequest, Route, RouteStep, RouteStepInput, Secret, Token, UnknownValue,
    UpdateAdminProviderRequest, UpdateKeyRequest, UpdateRouteRequest, User, UserRole, UserStatus,
};
use axon_core::{
    GatewayTokenId, ProviderCredentialId, RouteId, RouteStepId, SequentialIdGenerator, UserId,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use time::{Date, Month, OffsetDateTime};

/// The 23 audit kinds of contracts 02 and 05, in order.
const AUDIT_KINDS: [&str; 23] = [
    "user_provisioned",
    "bootstrap_admin_granted",
    "user_approved",
    "user_disabled",
    "user_enabled",
    "role_changed",
    "user_deleted",
    "gateway_token_created",
    "gateway_token_revoked",
    "team_created",
    "team_renamed",
    "team_deleted",
    "team_invite_created",
    "team_invite_revoked",
    "team_member_joined",
    "team_member_removed",
    "team_member_left",
    "team_role_changed",
    "provider_key_created",
    "provider_key_rotated",
    "provider_key_deleted",
    "provider_enabled",
    "provider_disabled",
];

fn at(hour: u8) -> OffsetDateTime {
    Date::from_calendar_date(2026, Month::December, 13)
        .unwrap()
        .with_hms(hour, 0, 0)
        .unwrap()
        .assume_utc()
}

fn parse<T: DeserializeOwned>(text: &str) -> T {
    serde_json::from_str(&format!("\"{text}\"")).unwrap()
}

fn spelled<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap()
}

/// Every wire enum reads an unrecognized string as `Unknown` and refuses to write `Unknown`.
fn check_unknown<T>(unknown: &T)
where
    T: Serialize + DeserializeOwned + PartialEq + Debug,
{
    assert_eq!(&parse::<T>("not_a_known_value"), unknown);
    assert!(serde_json::to_string(unknown).is_err());
}

#[test]
fn unknown_enum_values_read_as_unknown() {
    assert_eq!(parse::<UserRole>("auditor"), UserRole::Unknown);
    assert_eq!(parse::<UserStatus>("archived"), UserStatus::Unknown);
    assert_eq!(parse::<AuditKind>("future_kind"), AuditKind::Unknown);
    assert_eq!(parse::<ErrorCode>("teapot"), ErrorCode::Unknown);
    assert_eq!(parse::<wire::TeamRole>("guest"), wire::TeamRole::Unknown);
    assert_eq!(parse::<AuthMode>("passkey"), AuthMode::Unknown);
    assert_eq!(parse::<KeyStatus>("stale"), KeyStatus::Unknown);
}

#[test]
fn unknown_is_never_written() {
    check_unknown(&UserRole::Unknown);
    check_unknown(&UserStatus::Unknown);
    check_unknown(&wire::TeamRole::Unknown);
    check_unknown(&AuthMode::Unknown);
    check_unknown(&AuditKind::Unknown);
    check_unknown(&ErrorCode::Unknown);
    check_unknown(&KeyStatus::Unknown);
}

#[test]
fn known_values_round_trip() {
    fn check<T: Serialize + DeserializeOwned + PartialEq + Debug>(values: &[T]) {
        for value in values {
            let text = serde_json::to_string(value).unwrap();
            assert_eq!(&serde_json::from_str::<T>(&text).unwrap(), value, "{text}");
        }
    }
    check(&[UserRole::Admin, UserRole::Member]);
    check(&[
        UserStatus::Pending,
        UserStatus::Active,
        UserStatus::Disabled,
    ]);
    check(&[wire::TeamRole::Owner, wire::TeamRole::Member]);
    check(&[AuthMode::Oidc, AuthMode::ApiKey]);
    check(&[
        KeyStatus::Valid,
        KeyStatus::AuthFailed,
        KeyStatus::Unchecked,
    ]);
    let kinds: Vec<AuditKind> = AUDIT_KINDS.iter().map(|name| parse(name)).collect();
    assert!(kinds.iter().all(|kind| *kind != AuditKind::Unknown));
    check(&kinds);
    check(&[
        ErrorCode::BadRequest,
        ErrorCode::Unauthenticated,
        ErrorCode::AccountPending,
        ErrorCode::AccountDisabled,
        ErrorCode::Forbidden,
        ErrorCode::GatewayTokenNotAllowed,
        ErrorCode::HeaderNotAllowed,
        ErrorCode::NotFound,
        ErrorCode::MethodNotAllowed,
        ErrorCode::Conflict,
        ErrorCode::LastAdmin,
        ErrorCode::LastTeamOwner,
        ErrorCode::SoleTeamOwner,
        ErrorCode::TokenLimitReached,
        ErrorCode::PayloadTooLarge,
        ErrorCode::UnsupportedMediaType,
        ErrorCode::ValidationFailed,
        ErrorCode::InviteInvalid,
        ErrorCode::RateLimited,
        ErrorCode::Internal,
        ErrorCode::ServiceUnavailable,
        ErrorCode::RequestTimeout,
        ErrorCode::ProviderAuthFailed,
        ErrorCode::ProviderFailed,
        ErrorCode::ProviderTimeout,
        ErrorCode::UnsupportedParameter,
        ErrorCode::ContextLengthExceeded,
        ErrorCode::ProviderRejected,
        ErrorCode::ModelNotFound,
        ErrorCode::CapabilityUnsupported,
        ErrorCode::QuotaExceeded,
        ErrorCode::NoCapableProvider,
    ]);
    assert_eq!(spelled(&UserRole::Admin), "\"admin\"");
    assert_eq!(spelled(&AuthMode::ApiKey), "\"api_key\"");
    assert_eq!(spelled(&ErrorCode::LastTeamOwner), "\"last_team_owner\"");
    assert_eq!(
        spelled(&ErrorCode::ProviderAuthFailed),
        "\"provider_auth_failed\""
    );
    assert_eq!(spelled(&ErrorCode::ProviderFailed), "\"provider_failed\"");
    assert_eq!(spelled(&ErrorCode::ProviderTimeout), "\"provider_timeout\"");
    for (code, name) in [
        (ErrorCode::UnsupportedParameter, "unsupported_parameter"),
        (ErrorCode::ContextLengthExceeded, "context_length_exceeded"),
        (ErrorCode::ProviderRejected, "provider_rejected"),
        (ErrorCode::ModelNotFound, "model_not_found"),
        (ErrorCode::CapabilityUnsupported, "capability_unsupported"),
        (ErrorCode::QuotaExceeded, "quota_exceeded"),
        (ErrorCode::NoCapableProvider, "no_capable_provider"),
    ] {
        assert_eq!(spelled(&code), format!("\"{name}\""));
    }
}

#[test]
fn problem_structured_gateway_fields_round_trip_and_omit_when_none() {
    let problem = Problem {
        kind: "urn:axon:problem:capability_unsupported".into(),
        title: "Capability unsupported".into(),
        status: 422,
        code: ErrorCode::CapabilityUnsupported,
        request_id: Some("req-1".into()),
        detail: Some("missing".into()),
        teams: None,
        capability: Some("web_search".into()),
        resets_at: Some(at(12)),
        attempts: Some(vec![ProblemAttempt {
            provider_id: "groq".into(),
            model_id: "m".into(),
            tried: true,
            reason: "rate_limited".into(),
        }]),
    };
    let json = serde_json::to_string(&problem).unwrap();
    let back: Problem = serde_json::from_str(&json).unwrap();
    assert_eq!(back, problem);
    let value = serde_json::to_value(&problem).unwrap();
    assert_eq!(value["capability"], "web_search");
    assert_eq!(value["resets_at"], "2026-12-13T12:00:00Z");
    assert_eq!(
        value["attempts"][0],
        serde_json::json!({
            "provider_id": "groq",
            "model_id": "m",
            "tried": true,
            "reason": "rate_limited"
        })
    );

    let minimal = Problem {
        kind: "urn:axon:problem:internal".into(),
        title: "Internal error".into(),
        status: 500,
        code: ErrorCode::Internal,
        request_id: None,
        detail: None,
        teams: None,
        capability: None,
        resets_at: None,
        attempts: None,
    };
    let value = serde_json::to_value(&minimal).unwrap();
    assert!(value.get("capability").is_none(), "{value}");
    assert!(value.get("resets_at").is_none(), "{value}");
    assert!(value.get("attempts").is_none(), "{value}");
    let back: Problem = serde_json::from_value(value).unwrap();
    assert_eq!(back, minimal);
}

#[test]
fn model_types_round_trip_and_unknown_capabilities_are_null() {
    let capabilities = ModelCapabilities {
        vision: Some(true),
        documents: None,
        tools: Some(false),
        json_schema: None,
        reasoning: Some(true),
        reasoning_efforts: None,
        context_window: Some(128_000),
        max_output_tokens: Some(8_192),
    };
    let json = serde_json::to_value(&capabilities).unwrap();
    assert!(json["documents"].is_null(), "{json}");
    assert!(json["json_schema"].is_null(), "{json}");
    assert_eq!(
        serde_json::from_value::<ModelCapabilities>(json).unwrap(),
        capabilities
    );

    let model = Model {
        provider_id: "groq".into(),
        model_id: "llama-3.3-70b-versatile".into(),
        display_name: Some("Llama 3.3".into()),
        capabilities: Some(capabilities),
    };
    let json = serde_json::to_string(&model).unwrap();
    assert_eq!(serde_json::from_str::<Model>(&json).unwrap(), model);

    let minimal: Model = serde_json::from_str(r#"{"provider_id":"groq","model_id":"m"}"#).unwrap();
    assert_eq!(minimal.display_name, None);
    assert_eq!(minimal.capabilities, None);
}

#[test]
fn route_types_round_trip_saved_and_built_in() {
    let ids = SequentialIdGenerator::new();
    let route_id = RouteId::generate(&ids);
    let step_id = RouteStepId::generate(&ids);
    let credential_id = ProviderCredentialId::generate(&ids);
    let saved = Route {
        id: Some(route_id),
        alias: "fast".into(),
        built_in: false,
        steps: vec![RouteStep {
            id: Some(step_id),
            position: 0,
            provider_id: "groq".into(),
            model_id: "m".into(),
            credential_id: Some(credential_id),
        }],
        created_at: Some(at(10)),
        updated_at: Some(at(11)),
    };
    let json = serde_json::to_string(&saved).unwrap();
    assert_eq!(serde_json::from_str::<Route>(&json).unwrap(), saved);

    let built_in = Route {
        id: None,
        alias: "auto".into(),
        built_in: true,
        steps: vec![RouteStep {
            id: None,
            position: 0,
            provider_id: "groq".into(),
            model_id: "m".into(),
            credential_id: None,
        }],
        created_at: None,
        updated_at: None,
    };
    let value = serde_json::to_value(&built_in).unwrap();
    assert_eq!(value["id"], serde_json::Value::Null);
    assert_eq!(value["created_at"], serde_json::Value::Null);
    assert_eq!(value["updated_at"], serde_json::Value::Null);
    assert_eq!(value["steps"][0]["id"], serde_json::Value::Null);
    assert_eq!(value["steps"][0]["credential_id"], serde_json::Value::Null);
    assert_eq!(serde_json::from_value::<Route>(value).unwrap(), built_in);

    let create = CreateRouteRequest {
        alias: "fast".into(),
        steps: vec![RouteStepInput {
            provider_id: "groq".into(),
            model_id: "m".into(),
            credential_id: Some(credential_id),
        }],
    };
    let json = serde_json::to_string(&create).unwrap();
    assert_eq!(
        serde_json::from_str::<CreateRouteRequest>(&json).unwrap(),
        create
    );
    let input: RouteStepInput =
        serde_json::from_str(r#"{"provider_id":"groq","model_id":"m"}"#).unwrap();
    assert_eq!(input.credential_id, None);

    let update = UpdateRouteRequest {
        alias: Some("faster".into()),
        steps: Some(vec![RouteStepInput {
            provider_id: "gemini".into(),
            model_id: "m2".into(),
            credential_id: None,
        }]),
    };
    let json = serde_json::to_string(&update).unwrap();
    assert_eq!(
        serde_json::from_str::<UpdateRouteRequest>(&json).unwrap(),
        update
    );
    let empty: UpdateRouteRequest = serde_json::from_str("{}").unwrap();
    assert_eq!(empty.alias, None);
    assert_eq!(empty.steps, None);
}

#[test]
fn request_values_convert_or_refuse_unknown() {
    assert_eq!(
        axon_core::UserRole::try_from(UserRole::Member),
        Ok(axon_core::UserRole::Member)
    );
    assert_eq!(
        axon_core::UserRole::try_from(UserRole::Unknown),
        Err(UnknownValue)
    );
    assert_eq!(
        axon_core::UserStatus::try_from(UserStatus::Unknown),
        Err(UnknownValue)
    );
    assert_eq!(
        axon_core::TeamRole::try_from(wire::TeamRole::Unknown),
        Err(UnknownValue)
    );
    assert_eq!(
        axon_core::AuditKind::try_from(AuditKind::Unknown),
        Err(UnknownValue)
    );
    assert_eq!(
        axon_core::KeyStatus::try_from(KeyStatus::Unknown),
        Err(UnknownValue)
    );
}

fn pair<D, W>(names: &[&str])
where
    D: FromStr + TryFrom<W> + Copy + PartialEq + Debug,
    D::Err: Debug,
    <D as TryFrom<W>>::Error: Debug,
    W: From<D> + Serialize + DeserializeOwned,
{
    for name in names {
        let domain: D = name.parse().unwrap();
        assert_eq!(spelled(&W::from(domain)), format!("\"{name}\""));
        let back = D::try_from(parse::<W>(name)).unwrap();
        assert_eq!(back, domain, "{name}");
    }
}

#[test]
fn wire_enums_spell_like_the_domain_enums() {
    pair::<axon_core::UserRole, UserRole>(&["admin", "member"]);
    pair::<axon_core::UserStatus, UserStatus>(&["pending", "active", "disabled"]);
    pair::<axon_core::TeamRole, wire::TeamRole>(&["owner", "member"]);
    pair::<axon_core::KeyStatus, KeyStatus>(&["valid", "auth_failed", "unchecked"]);
    pair::<axon_core::AuditKind, AuditKind>(&AUDIT_KINDS);
}

#[test]
fn secrets_are_redacted_in_debug() {
    let ids = SequentialIdGenerator::new();
    let created = CreatedToken {
        token: Token {
            id: GatewayTokenId::generate(&ids),
            name: "laptop".into(),
            prefix: "axk_ab".into(),
            team_id: None,
            team_name: None,
            expires_at: None,
            last_used_at: None,
            created_at: at(10),
        },
        secret: Secret::new("axk_SECRET0123456789".into()),
    };
    let debug = format!("{created:?}");
    assert!(!debug.contains("SECRET"), "{debug}");
    assert!(debug.contains("Secret([REDACTED])"), "{debug}");
    let json = serde_json::to_value(&created).unwrap();
    assert_eq!(json["secret"], "axk_SECRET0123456789");
    assert_eq!(created.secret.expose(), "axk_SECRET0123456789");
}

fn provider_key() -> ProviderKey {
    let ids = SequentialIdGenerator::new();
    ProviderKey {
        id: ProviderCredentialId::generate(&ids),
        provider_id: "custom".into(),
        label: "local".into(),
        has_secret: true,
        hint: Some("abcd...wxyz".into()),
        config: Some(BTreeMap::from([(
            "base_url".into(),
            "https://example.test/secret-path".into(),
        )])),
        settings: None,
        status: KeyStatus::Valid,
        is_default: true,
        checked_at: Some(at(9)),
        rotated_at: Some(at(8)),
        notice_accepted_at: Some(at(7)),
        route_names: vec!["chat".into()],
        created_at: at(10),
        updated_at: at(11),
    }
}

#[test]
fn provider_key_debug_redacts_hint_and_timestamps_are_rfc3339() {
    let key = provider_key();
    let debug = format!("{key:?}");
    assert!(!debug.contains("abcd...wxyz"), "{debug}");
    assert!(debug.contains("[REDACTED]"), "{debug}");

    let json = serde_json::to_value(&key).unwrap();
    assert_eq!(json["hint"], "abcd...wxyz");
    assert_eq!(json["created_at"], "2026-12-13T10:00:00Z");
    assert_eq!(json["updated_at"], "2026-12-13T11:00:00Z");
    assert_eq!(json["checked_at"], "2026-12-13T09:00:00Z");
    assert_eq!(serde_json::from_value::<ProviderKey>(json).unwrap(), key);
}

#[test]
fn provider_key_debug_hides_config_values() {
    let key = provider_key();
    let debug = format!("{key:?}");
    assert!(
        !debug.contains("https://example.test/secret-path"),
        "{debug}"
    );
    assert!(debug.contains("base_url"), "{debug}");

    let json = serde_json::to_value(&key).unwrap();
    assert_eq!(
        json["config"]["base_url"],
        "https://example.test/secret-path"
    );
}

#[test]
fn create_key_request_debug_hides_secret_and_config_values() {
    let request = CreateKeyRequest {
        provider_id: "custom".into(),
        label: "local".into(),
        secret: Some(Secret::new("sk-SECRET-value".into())),
        config: BTreeMap::from([
            (
                "base_url".into(),
                "https://user:pw-SENTINEL@model.example".into(),
            ),
            ("account_id".into(), "account-SENTINEL".into()),
        ]),
        settings: None,
        accept_notice: false,
    };
    let debug = format!("{request:?}");
    assert!(!debug.contains("SECRET"), "{debug}");
    assert!(!debug.contains("SENTINEL"), "{debug}");
    assert!(debug.contains("base_url"), "{debug}");
    assert!(debug.contains("account_id"), "{debug}");
    assert!(debug.contains("Secret([REDACTED])"), "{debug}");

    let json = serde_json::to_value(&request).unwrap();
    assert_eq!(json["secret"], "sk-SECRET-value");
    assert_eq!(
        json["config"]["base_url"],
        "https://user:pw-SENTINEL@model.example"
    );

    let defaults: CreateKeyRequest =
        serde_json::from_str(r#"{"provider_id":"groq","label":"work"}"#).unwrap();
    assert_eq!(defaults.secret, None);
    assert!(defaults.config.is_empty());
    assert!(!defaults.accept_notice);
}

#[test]
fn update_key_request_debug_hides_secret_and_config_values() {
    let request = UpdateKeyRequest {
        label: Some("new".into()),
        is_default: Some(true),
        config: Some(BTreeMap::from([(
            "base_url".into(),
            "https://user:pw-SENTINEL@model.example".into(),
        )])),
        secret: Some(Secret::new("sk-SECRET-value".into())),
        settings: None,
    };
    let debug = format!("{request:?}");
    assert!(!debug.contains("SECRET"), "{debug}");
    assert!(!debug.contains("SENTINEL"), "{debug}");
    assert!(debug.contains("base_url"), "{debug}");
    assert!(debug.contains("Secret([REDACTED])"), "{debug}");

    let defaults: UpdateKeyRequest = serde_json::from_str("{}").unwrap();
    assert_eq!(defaults.label, None);
    assert_eq!(defaults.is_default, None);
    assert_eq!(defaults.config, None);
    assert_eq!(defaults.secret, None);
}

#[test]
fn rotate_key_request_debug_hides_secret() {
    let request = RotateKeyRequest {
        secret: Secret::new("sk-SECRET-value".into()),
    };
    let debug = format!("{request:?}");
    assert!(!debug.contains("SECRET"), "{debug}");
    assert!(debug.contains("Secret([REDACTED])"), "{debug}");
}

#[test]
fn admin_provider_request_round_trips() {
    let provider = AdminProvider {
        id: "groq".into(),
        display_name: "Groq".into(),
        enabled: true,
        experimental: false,
    };
    let json = serde_json::to_string(&provider).unwrap();
    assert_eq!(
        serde_json::from_str::<AdminProvider>(&json).unwrap(),
        provider
    );
    let update = UpdateAdminProviderRequest { enabled: false };
    let json = serde_json::to_string(&update).unwrap();
    assert_eq!(
        serde_json::from_str::<UpdateAdminProviderRequest>(&json).unwrap(),
        update
    );
}

#[test]
fn timestamps_are_rfc3339() {
    let ids = SequentialIdGenerator::new();
    let token = Token {
        id: GatewayTokenId::generate(&ids),
        name: "laptop".into(),
        prefix: "axk_ab".into(),
        team_id: None,
        team_name: None,
        expires_at: None,
        last_used_at: None,
        created_at: at(10),
    };
    let json = serde_json::to_string(&token).unwrap();
    assert!(
        json.contains("\"created_at\":\"2026-12-13T10:00:00Z\""),
        "{json}"
    );
    assert_eq!(serde_json::from_str::<Token>(&json).unwrap(), token);
}

#[test]
fn responses_ignore_unknown_fields() {
    let id = UserId::generate(&SequentialIdGenerator::new());
    let json = format!(
        r#"{{"id":"{id}","display_name":"Ada","email":null,"email_verified":true,"role":"member","status":"active","last_seen_at":null,"created_at":"2026-12-13T10:00:00Z","nickname":"ada"}}"#
    );
    let user: User = serde_json::from_str(&json).unwrap();
    assert_eq!(user.id, id);
    assert_eq!(user.role, UserRole::Member);
}

#[cfg(feature = "openapi")]
#[test]
fn schemas_leave_unknown_out() {
    use utoipa::PartialSchema;

    for schema in [
        serde_json::to_string(&UserRole::schema()).unwrap(),
        serde_json::to_string(&AuditKind::schema()).unwrap(),
        serde_json::to_string(&ErrorCode::schema()).unwrap(),
    ] {
        assert!(!schema.contains("unknown"), "{schema}");
        assert!(schema.contains("enum"), "{schema}");
    }
    let role = serde_json::to_string(&UserRole::schema()).unwrap();
    assert!(role.contains("admin") && role.contains("member"), "{role}");
}

#[cfg(feature = "openapi")]
#[test]
fn schemas_spell_ids_secrets_and_timestamps_as_strings() {
    use utoipa::PartialSchema;

    fn property<'a>(schema: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
        schema
            .get("properties")
            .and_then(|properties| properties.get(name))
            .unwrap()
    }

    // Ids and secrets are named components, referenced by the structs that hold them.
    let token = serde_json::to_value(Token::schema()).unwrap();
    let id_ref = property(&token, "id").to_string();
    assert!(id_ref.contains("schemas/GatewayTokenId"), "{id_ref}");
    let id = serde_json::to_value(GatewayTokenId::schema()).unwrap();
    assert_eq!(id["type"], "string", "{id}");
    assert_eq!(id["format"], "uuid", "{id}");

    let created = property(&token, "created_at");
    assert_eq!(created["type"], "string", "{created}");
    assert_eq!(created["format"], "date-time", "{created}");
    // An optional timestamp is `string | null`; its string arm must be a date-time.
    let expires = property(&token, "expires_at").to_string();
    assert!(
        expires.contains("string") && expires.contains("date-time"),
        "{expires}"
    );

    let created_token = serde_json::to_value(CreatedToken::schema()).unwrap();
    let secret_ref = property(&created_token, "secret").to_string();
    assert!(secret_ref.contains("schemas/Secret"), "{secret_ref}");
    let secret = serde_json::to_value(Secret::schema()).unwrap();
    assert_eq!(secret["type"], "string", "{secret}");
    assert!(secret.get("format").is_none(), "{secret}");
}

#[cfg(feature = "openapi")]
#[test]
fn key_schemas_are_present_and_omit_unknown() {
    use utoipa::PartialSchema;

    let status = serde_json::to_string(&KeyStatus::schema()).unwrap();
    assert!(!status.contains("unknown"), "{status}");
    assert!(
        status.contains("valid") && status.contains("auth_failed") && status.contains("unchecked"),
        "{status}"
    );

    let key = serde_json::to_value(ProviderKey::schema()).unwrap();
    for field in [
        "id",
        "provider_id",
        "label",
        "has_secret",
        "hint",
        "config",
        "settings",
        "status",
        "is_default",
        "checked_at",
        "rotated_at",
        "notice_accepted_at",
        "route_names",
        "created_at",
        "updated_at",
    ] {
        assert!(
            key["properties"].get(field).is_some(),
            "missing {field} in {key}"
        );
    }

    let admin = serde_json::to_value(AdminProvider::schema()).unwrap();
    for field in ["id", "display_name", "enabled", "experimental"] {
        assert!(
            admin["properties"].get(field).is_some(),
            "missing {field} in {admin}"
        );
    }
}

#[cfg(feature = "openapi")]
#[test]
fn effort_dictionaries_name_the_types_of_their_values() {
    use axon_core::wire::{EffortSetting, KeySettings, ModelSettings};
    use utoipa::PartialSchema;

    let value = serde_json::to_value(EffortSetting::schema()).unwrap();
    let types: Vec<&str> = value["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["type"].as_str().unwrap())
        .collect();
    assert_eq!(types, ["string", "number", "boolean", "null"]);
    for schema in [
        serde_json::to_value(KeySettings::schema()).unwrap(),
        serde_json::to_value(ModelSettings::schema()).unwrap(),
    ] {
        let values = &schema["properties"]["reasoning_efforts"]["additionalProperties"];
        assert_eq!(
            values["$ref"], "#/components/schemas/EffortSetting",
            "{schema}"
        );
    }
}

#[test]
fn key_settings_round_trip_validate_and_redact() {
    use axon_core::gateway::{EffortValue, KeySettings as GatewayKeySettings};
    use axon_core::wire::{KeySettings, ModelSettings};
    let json = serde_json::json!({
        "reasoning_efforts": { "low": null, "high": null },
        "models": {
            "qwen3-32b": { "reasoning_efforts": { "none": false, "high": 8192, "ultra": null } }
        }
    });
    let settings: KeySettings = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(serde_json::to_value(&settings).unwrap(), json);
    assert_eq!(settings.reasoning_efforts.as_ref().unwrap()["low"], None);
    assert_eq!(
        settings.models["qwen3-32b"]
            .reasoning_efforts
            .as_ref()
            .unwrap()["high"],
        Some(EffortValue::Number(8192.into()))
    );

    // Unknown fields, objects and arrays as values are refused.
    for bad in [
        serde_json::json!({"unknown": true}),
        serde_json::json!({"reasoning_efforts": {"low": {"x": 1}}}),
        serde_json::json!({"reasoning_efforts": {"low": [1]}}),
    ] {
        assert!(serde_json::from_value::<KeySettings>(bad).is_err());
    }
    // An owner's own level name is accepted.
    let own: KeySettings =
        serde_json::from_value(serde_json::json!({"reasoning_efforts": {"ultra": null}})).unwrap();
    assert!(own.reasoning_efforts.unwrap().contains_key("ultra"));

    // The two key requests can leave settings out.
    let create: CreateKeyRequest =
        serde_json::from_str(r#"{"provider_id":"groq","label":"k"}"#).unwrap();
    assert!(create.settings.is_none());
    let update: UpdateKeyRequest = serde_json::from_str("{}").unwrap();
    assert!(update.settings.is_none());

    // Debug shows no value.
    let debug = format!("{settings:?}");
    assert!(!debug.contains("8192"), "{debug}");
    let key = provider_key();
    let mut key = key;
    key.settings = Some(KeySettings {
        reasoning_efforts: Some(BTreeMap::from([(
            "high".into(),
            Some(EffortValue::Text("SECRET_SETTING".into())),
        )])),
        models: BTreeMap::from([(
            "m".into(),
            ModelSettings {
                reasoning_efforts: None,
            },
        )]),
    });
    let debug = format!("{key:?}");
    assert!(!debug.contains("SECRET_SETTING"), "{debug}");
    let _ = GatewayKeySettings::default();

    // The catalog's levels round-trip through capabilities.
    let caps = ModelCapabilities {
        reasoning_efforts: Some(vec!["low".into(), "high".into()]),
        ..ModelCapabilities::default()
    };
    let back: axon_core::gateway::ModelCapabilities = caps.clone().into();
    let back_wire: ModelCapabilities = back.into();
    assert_eq!(
        back_wire.reasoning_efforts,
        Some(vec!["low".into(), "high".into()])
    );
}

#[test]
fn key_settings_wire_model_settings_accepts_own_model_ids() {
    let settings: axon_core::wire::ModelSettings =
        serde_json::from_str(r#"{"reasoning_efforts":{"ultra":null}}"#).unwrap();
    assert!(settings.reasoning_efforts.unwrap().contains_key("ultra"));
}
