//! The repository tests: one binary with a module for each, to keep link time down.

#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

mod audit;
mod credentials;
mod invites;
mod models;
mod providers;
mod routes;
mod schema;
mod support;
mod teams;
mod tokens;
mod usage_events;
mod user_changes;
mod users;
mod worker_tasks;
