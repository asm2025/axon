//! The CLI integration tests: commands against an in-process API and the test issuer.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]
#![expect(
    clippy::result_large_err,
    reason = "CliError::Client carries axon-client's ClientError, with the full API problem document"
)]

mod commands;
mod support;
