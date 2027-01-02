//! The API tests: one binary with a module for each area, to keep link time down.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

mod admin;
mod admin_providers;
mod admin_teams;
mod auth;
mod basics;
mod chat_completions;
mod gateway_errors;
mod gateway_models;
mod journey;
mod keys;
mod layers;
mod limits;
mod me_tokens;
mod models;
mod openapi;
mod properties;
mod routes;
mod support;
mod teams;
