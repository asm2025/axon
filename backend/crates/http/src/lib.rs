//! Outbound HTTP: the one place that builds HTTP clients.

mod client;
mod error;
mod options;
mod redact;
mod redirect;
mod retry;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
mod tls;

pub use client::HttpClient;
pub use error::{BuildError, ErrorClass, HttpError, error_for_status};
pub use options::{HttpOptions, RootSource};
pub use redact::{RedactedUrl, redact_url};
pub use reqwest::{Body, Method, Request, RequestBuilder, Response, StatusCode, Url, header};
pub use retry::RetryPolicy;

#[cfg(test)]
mod client_tests;
#[cfg(test)]
mod tls_tests;
