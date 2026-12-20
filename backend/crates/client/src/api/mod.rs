//! The typed API: one method on [`Session`](crate::Session) for each `/api/v1` operation.
//!
//! Each method builds a request from the `axon_core::wire` types, sends it through the session and
//! decodes the `axon_core::wire` answer. Query parameters use the wire field names; an absent field
//! is left out, pages and sizes are written as decimal, enum values in their wire spelling, user
//! ids as their hyphenated UUID text and times as RFC 3339.

mod account;
mod admin;
mod teams;
mod tokens;

use serde::Serialize;
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::client::Call;
use crate::error::ClientError;

/// The wire spelling of `value`, or [`ClientError::Encode`] when it cannot be written (such as a
/// wire enum that holds `Unknown`).
fn enum_value<T: Serialize>(value: &T) -> Result<String, ClientError> {
    match serde_json::to_value(value).map_err(|_| ClientError::Encode)? {
        Value::String(text) => Ok(text),
        _ => Err(ClientError::Encode),
    }
}

/// `value` as RFC 3339, or [`ClientError::Encode`] when it cannot be formatted.
fn timestamp(value: OffsetDateTime) -> Result<String, ClientError> {
    value.format(&Rfc3339).map_err(|_| ClientError::Encode)
}

/// Adds `value` as query parameter `name` when it is `Some`.
fn optional(call: Call, name: &'static str, value: Option<String>) -> Call {
    match value {
        Some(value) => call.query(name, value),
        None => call,
    }
}
