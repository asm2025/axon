//! The HTTP client: the one `reqwest` factory of the workspace.

use std::time::Instant;

use tracing::{Instrument, Span, debug, debug_span, field};

use crate::redact::prepare;
use crate::{
    BuildError, HttpError, HttpOptions, Method, Request, RequestBuilder, Response, Url, redact_url,
    redirect, tls,
};

/// An HTTP client with the TLS roots, timeouts and user agent of its `HttpOptions`.
#[derive(Clone, Debug)]
pub struct HttpClient {
    client: reqwest::Client,
}

impl HttpClient {
    /// Builds a client. This reads the extra CA files and, for `RootSource::Native`, the platform
    /// certificate store.
    ///
    /// # Errors
    ///
    /// Returns a `BuildError` when a CA file cannot be used, when there is no trusted root, or when
    /// TLS or the client cannot be set up.
    pub fn new(options: &HttpOptions) -> Result<Self, BuildError> {
        let config = tls::client_config(options)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "axon-http is the only reqwest factory (01)"
        )]
        let mut builder = reqwest::Client::builder();
        if !options.system_proxy {
            builder = builder.no_proxy();
        }
        let client = builder
            .tls_backend_preconfigured(config)
            .connect_timeout(options.connect_timeout)
            .timeout(options.request_timeout)
            .user_agent(&options.user_agent)
            .gzip(true)
            .redirect(redirect::same_origin_policy())
            .build()
            .map_err(|error| BuildError::Client(error.into()))?;
        Ok(Self { client })
    }

    /// Starts a request to `url`.
    #[must_use = "a request does nothing until it is sent"]
    pub fn request(&self, method: Method, url: Url) -> RequestBuilder {
        self.client.request(method, url)
    }

    /// Sends `request` once, with an `x-request-id`, and returns the response whatever its status;
    /// `error_for_status` turns 4xx and 5xx into an error.
    ///
    /// # Errors
    ///
    /// Returns `HttpError::InvalidRequest` when the request cannot be built, and
    /// `HttpError::Timeout`, `Connect` or `Request` when no response arrives.
    pub async fn send(&self, request: RequestBuilder) -> Result<Response, HttpError> {
        let mut request = build(request)?;
        let request_id = prepare(&mut request);
        let span = request_span(&request, &request_id);
        self.execute(request, &span, 1).await
    }

    /// Sends a prepared request as attempt number `attempt` of the request `span` covers.
    pub(crate) async fn execute(
        &self,
        request: Request,
        span: &Span,
        attempt: u32,
    ) -> Result<Response, HttpError> {
        span.record("attempt", attempt);
        let url = request.url().clone();
        let started = Instant::now();
        #[expect(
            clippy::disallowed_methods,
            reason = "the one place a request is sent, with its errors redacted"
        )]
        let sent = self.client.execute(request);
        match sent.instrument(span.clone()).await {
            Ok(response) => {
                let status = response.status().as_u16();
                let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                span.record("status", status);
                debug!(parent: span, status, elapsed_ms, "response received");
                Ok(response)
            }
            Err(error) => Err(HttpError::transport(redact_url(&url), error)),
        }
    }
}

/// The request `builder` describes.
pub(crate) fn build(builder: RequestBuilder) -> Result<Request, HttpError> {
    builder.build().map_err(|error| HttpError::InvalidRequest {
        source: error.without_url().into(),
    })
}

/// The span one request runs in, over all its attempts.
pub(crate) fn request_span(request: &Request, request_id: &str) -> Span {
    debug_span!(
        "http.request",
        method = %request.method(),
        url = %redact_url(request.url()),
        request_id = %request_id,
        attempt = field::Empty,
        status = field::Empty,
    )
}
