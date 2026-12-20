//! Outbound HTTP: the one place that builds HTTP clients.

mod body;
mod client;
mod error;
mod options;
mod redact;
mod redirect;
mod retry;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
mod tls;

pub use body::{MAX_BODY_BYTES, read_bytes, read_json, read_text};
pub use client::HttpClient;
pub use error::{BuildError, ErrorClass, HttpError, HttpSource, error_for_status, retry_after};
pub use options::{HttpOptions, RootSource};
pub use redact::{RedactedUrl, redact_url};
pub use reqwest::{Body, Method, Request, RequestBuilder, Response, StatusCode, Url, header};
pub use retry::RetryPolicy;

#[cfg(test)]
mod client_tests;
#[cfg(test)]
mod tls_tests;
