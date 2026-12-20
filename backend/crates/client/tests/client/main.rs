//! The client tests: one binary with a module for each area, to keep link time down.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

mod api;
mod journey;
mod session;
mod support;
