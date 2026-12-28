//! The two-entry session codec: primary entry first, access entry second, with a hash binding.

use emixcrypto::{HashAlgorithm as _, Sha256Hash};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::EntryError;
use crate::store::{StoreError, StoredSession};

#[derive(Serialize)]
struct ApiKeyPrimary<'a> {
    v: u8,
    k: &'static str,
    t: &'a str,
}

#[derive(Serialize)]
struct OidcPrimary<'a> {
    v: u8,
    k: &'static str,
    i: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    t: Option<&'a str>,
    a: &'a str,
}

#[derive(Serialize)]
struct AccessWrite<'a> {
    v: u8,
    i: &'a str,
    t: &'a str,
    e: Option<i64>,
}

#[derive(Deserialize)]
struct PrimaryRaw {
    v: u64,
    k: String,
    #[serde(default)]
    i: Option<String>,
    #[serde(default)]
    t: Option<String>,
    #[serde(default)]
    a: Option<String>,
}

#[derive(Deserialize)]
struct AccessRaw {
    v: u64,
    i: String,
    t: String,
    #[serde(default)]
    e: Option<i64>,
}

pub(super) enum Primary {
    ApiKey {
        key: SecretString,
    },
    Oidc {
        issuer: String,
        refresh_token: Option<SecretString>,
        expected_hash: String,
    },
}

pub(super) struct Access {
    issuer: String,
    token: SecretString,
    expires_at: Option<OffsetDateTime>,
}

pub(super) fn parse_primary(bytes: &[u8]) -> Result<Primary, StoreError> {
    let primary: PrimaryRaw = serde_json::from_slice(bytes).map_err(|error| {
        entry_error(EntryError::Decode {
            line: error.line(),
            column: error.column(),
        })
    })?;
    if primary.v != 1 {
        return Err(entry_error(EntryError::Version(primary.v)));
    }
    match primary.k.as_str() {
        "api_key" => {
            let key = primary
                .t
                .ok_or_else(|| entry_error(EntryError::Incomplete))?;
            Ok(Primary::ApiKey {
                key: SecretString::from(key),
            })
        }
        "oidc" => {
            let issuer = primary
                .i
                .ok_or_else(|| entry_error(EntryError::Incomplete))?;
            let expected_hash = primary
                .a
                .ok_or_else(|| entry_error(EntryError::Incomplete))?;
            let refresh_token = primary.t.map(SecretString::from);
            Ok(Primary::Oidc {
                issuer,
                refresh_token,
                expected_hash,
            })
        }
        _ => Err(entry_error(EntryError::Kind)),
    }
}

pub(super) fn parse_access(bytes: &[u8]) -> Result<Access, StoreError> {
    let access: AccessRaw = serde_json::from_slice(bytes).map_err(|error| {
        entry_error(EntryError::Decode {
            line: error.line(),
            column: error.column(),
        })
    })?;
    if access.v != 1 {
        return Err(entry_error(EntryError::Version(access.v)));
    }
    let expires_at = access
        .e
        .map(OffsetDateTime::from_unix_timestamp)
        .transpose()
        .map_err(|_| entry_error(EntryError::Expiry))?;
    Ok(Access {
        issuer: access.i,
        token: SecretString::from(access.t),
        expires_at,
    })
}

pub(super) fn complete_oidc(
    issuer: String,
    refresh_token: Option<SecretString>,
    expected_hash: &str,
    access: Option<Access>,
) -> Result<Option<StoredSession>, StoreError> {
    let Some(access) = access else {
        return Ok(recovered(issuer, refresh_token));
    };
    if normalize_issuer(&access.issuer) != normalize_issuer(&issuer) {
        return Ok(None);
    }
    let actual_hash = sha256_hex(access.token.expose_secret())?;
    if actual_hash != expected_hash {
        return Ok(recovered(issuer, refresh_token));
    }
    Ok(Some(StoredSession::Oidc {
        issuer,
        access_token: access.token,
        expires_at: access.expires_at,
        refresh_token,
    }))
}

pub(super) fn encode_api_key(key: &SecretString) -> Result<Vec<u8>, StoreError> {
    serde_json::to_vec(&ApiKeyPrimary {
        v: 1,
        k: "api_key",
        t: key.expose_secret(),
    })
    .map_err(|_| entry_error(EntryError::Encode))
}

pub(super) fn encode_oidc(
    issuer: &str,
    access_token: &SecretString,
    expires_at: Option<OffsetDateTime>,
    refresh_token: Option<&SecretString>,
) -> Result<(Vec<u8>, Vec<u8>), StoreError> {
    let hash = sha256_hex(access_token.expose_secret())?;
    let primary = serde_json::to_vec(&OidcPrimary {
        v: 1,
        k: "oidc",
        i: issuer,
        t: refresh_token.map(ExposeSecret::expose_secret),
        a: &hash,
    })
    .map_err(|_| entry_error(EntryError::Encode))?;
    let access = serde_json::to_vec(&AccessWrite {
        v: 1,
        i: issuer,
        t: access_token.expose_secret(),
        e: expires_at.map(OffsetDateTime::unix_timestamp),
    })
    .map_err(|_| entry_error(EntryError::Encode))?;
    Ok((primary, access))
}

fn normalize_issuer(issuer: &str) -> &str {
    issuer.strip_suffix('/').unwrap_or(issuer)
}

fn sha256_hex(text: &str) -> Result<String, StoreError> {
    Sha256Hash::new()
        .compute_hash_string(text)
        .map_err(|_| entry_error(EntryError::Hash))
}

fn recovered(issuer: String, refresh_token: Option<SecretString>) -> Option<StoredSession> {
    let refresh_token = refresh_token?;
    Some(StoredSession::Oidc {
        issuer,
        access_token: SecretString::from(""),
        expires_at: Some(OffsetDateTime::UNIX_EPOCH),
        refresh_token: Some(refresh_token),
    })
}

fn entry_error(error: EntryError) -> StoreError {
    StoreError::new(error)
}
