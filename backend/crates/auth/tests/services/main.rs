//! The service and identity tests: one binary with a module for each area, to keep link time down.

#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

mod api_key;
mod cache_listener;
mod identity;
mod ownerless;
mod redaction;
mod support;
mod teams;
mod tokens;
mod users;
