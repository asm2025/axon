//! The server's integration tests: one binary with a module for each area, to keep link time down.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

mod serve;
mod support;
mod worker;
