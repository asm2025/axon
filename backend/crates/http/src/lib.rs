//! Outbound HTTP: the one place that builds HTTP clients.

mod client;
mod options;
mod tls;

pub use client::{BuildError, HttpClient};
pub use options::{HttpOptions, RootSource};
pub use reqwest::{Body, Method, Request, RequestBuilder, Response, StatusCode, Url, header};

#[cfg(test)]
mod tls_tests;
