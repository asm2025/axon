//! Wire types: unknown enum values, secrets, timestamps and the pairing with the domain enums.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::fmt::Debug;
use std::str::FromStr;

use axon_core::wire::{
    self, AuditKind, AuthMode, CreatedToken, ErrorCode, Secret, Token, UnknownValue, User,
    UserRole, UserStatus,
};
use axon_core::{GatewayTokenId, SequentialIdGenerator, UserId};
use serde::Serialize;
use serde::de::DeserializeOwned;
use time::{Date, Month, OffsetDateTime};

/// The 18 audit kinds of contract 02, in order.
const AUDIT_KINDS: [&str; 18] = [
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
}

#[test]
fn unknown_is_never_written() {
    check_unknown(&UserRole::Unknown);
    check_unknown(&UserStatus::Unknown);
    check_unknown(&wire::TeamRole::Unknown);
    check_unknown(&AuthMode::Unknown);
    check_unknown(&AuditKind::Unknown);
    check_unknown(&ErrorCode::Unknown);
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
    ]);
    assert_eq!(spelled(&UserRole::Admin), "\"admin\"");
    assert_eq!(spelled(&AuthMode::ApiKey), "\"api_key\"");
    assert_eq!(spelled(&ErrorCode::LastTeamOwner), "\"last_team_owner\"");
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
