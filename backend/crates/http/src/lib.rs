//! Outbound HTTP: the one place that builds HTTP clients.

mod address;
mod body;
mod client;
mod error;
mod options;
mod rate_limit;
mod redact;
mod redirect;
mod retry;
mod sse;
mod stream;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
mod tls;

pub use address::{
    AddressPolicy, AddressRefusal, AllowedHost, ParseAllowedHostError, is_public_ip,
};
pub use body::{
    MAX_BODY_BYTES, read_bytes, read_bytes_limit, read_json, read_json_limit, read_text,
    read_text_limit,
};
pub use bytes::Bytes;
pub use client::HttpClient;
pub use error::{BuildError, ErrorClass, HttpError, HttpSource, error_for_status, retry_after};
pub use options::{HttpOptions, RootSource};
pub use rate_limit::HostRateLimit;
pub use redact::{RedactedUrl, redact_url};
pub use reqwest::{Body, Method, Request, RequestBuilder, Response, StatusCode, Url, header};
pub use retry::RetryPolicy;
pub use sse::{DEFAULT_MAX_SSE_EVENT_BYTES, SseError, SseEvent, SseEvents, SseParser, SseStream};
pub use stream::{BodyStream, CallTimeouts, StreamResponse};

#[cfg(test)]
mod client_tests;
#[cfg(test)]
mod tls_tests;
