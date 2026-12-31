//! The HTTP client: the one `reqwest` factory of the workspace.

use std::time::Duration;

use tokio::time::Instant;
use tracing::{Instrument, Span, debug, debug_span, field};

use std::sync::Arc;

use crate::address::{AddressPolicy, Lookup, PolicyResolver};
use crate::rate_limit::{HostRateLimiter, SlotTimeout};
use crate::redact::prepare;
use crate::stream::deadline_after;
use crate::{
    BodyStream, BuildError, CallTimeouts, HttpError, HttpOptions, Method, Request, RequestBuilder,
    Response, StreamResponse, Url, redact_url, redirect, tls,
};

/// An HTTP client with the TLS roots, timeouts and user agent of its `HttpOptions`.
#[derive(Clone, Debug)]
pub struct HttpClient {
    client: reqwest::Client,
    default_timeout: Duration,
    rate_limiter: Option<HostRateLimiter>,
    address_policy: Option<Arc<AddressPolicy>>,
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
        Self::build(options, None, None)
    }

    fn build(
        options: &HttpOptions,
        lookup: Option<Arc<dyn Lookup>>,
        proxy: Option<reqwest::Proxy>,
    ) -> Result<Self, BuildError> {
        let rate_limiter = options
            .host_rate_limit
            .map(HostRateLimiter::new)
            .transpose()?;
        let address_policy = options.address_policy.clone().map(Arc::new);
        let config = tls::client_config(options)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "axon-http is the only reqwest factory (01)"
        )]
        let mut builder = reqwest::Client::builder();
        if !options.system_proxy {
            builder = builder.no_proxy();
        }
        if let Some(proxy) = proxy {
            builder = builder.proxy(proxy);
        }
        if let Some(policy) = &address_policy {
            let resolver = match lookup {
                Some(lookup) => PolicyResolver::new(lookup, Arc::clone(policy)),
                None => PolicyResolver::system(Arc::clone(policy)),
            };
            builder = builder.dns_resolver(Arc::new(resolver));
        }
        let client = builder
            .tls_backend_preconfigured(config)
            .connect_timeout(options.connect_timeout)
            .user_agent(&options.user_agent)
            .gzip(true)
            .redirect(redirect::same_origin_policy())
            .build()
            .map_err(|error| BuildError::Client(error.into()))?;
        Ok(Self {
            client,
            default_timeout: options.request_timeout,
            rate_limiter,
            address_policy,
        })
    }

    /// Starts a request to `url`.
    #[must_use = "a request does nothing until it is sent"]
    pub fn request(&self, method: Method, url: Url) -> RequestBuilder {
        if self.address_policy.is_some() {
            // `Client::request` moves credentials from the URL into a header, where the address
            // rule could not see them. `from_parts` keeps them in the URL for `execute` to refuse.
            return RequestBuilder::from_parts(self.client.clone(), Request::new(method, url));
        }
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
        self.apply_default_timeout(&mut request);
        let request_id = prepare(&mut request);
        let span = request_span(&request, &request_id);
        let deadline = request
            .timeout()
            .map(|timeout| deadline_after(Instant::now(), *timeout));
        self.execute(request, &span, 1, deadline).await
    }

    /// Gives `request` the default request timeout unless it has one.
    pub(crate) fn apply_default_timeout(&self, request: &mut Request) {
        if request.timeout().is_none() {
            *request.timeout_mut() = Some(self.default_timeout);
        }
    }

    /// Sends `request` with the time limits of `timeouts`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`send`](Self::send).
    pub async fn send_with_timeouts(
        &self,
        request: RequestBuilder,
        timeouts: CallTimeouts,
    ) -> Result<StreamResponse, HttpError> {
        let mut request = build(request)?;
        // `BodyStream` owns the limits of this call.
        *request.timeout_mut() = None;
        let request_id = prepare(&mut request);
        let span = request_span(&request, &request_id);
        let started = Instant::now();
        let first_chunk_deadline = timeouts
            .first_byte
            .map(|first| deadline_after(started, first));
        let total_deadline = timeouts.total.map(|total| deadline_after(started, total));
        let deadline = match (first_chunk_deadline, total_deadline) {
            (Some(first), Some(total)) => Some(first.min(total)),
            (first, total) => first.or(total),
        };
        let url = redact_url(request.url());
        let outcome = match deadline {
            Some(deadline) => {
                match tokio::time::timeout_at(
                    deadline,
                    self.execute(request, &span, 1, Some(deadline)),
                )
                .await
                {
                    Ok(outcome) => outcome,
                    Err(_) => Err(HttpError::Timeout { url, source: None }),
                }
            }
            None => self.execute(request, &span, 1, None).await,
        };
        let response = outcome?;
        let body = BodyStream::with_timeouts(
            response,
            first_chunk_deadline,
            timeouts.idle,
            total_deadline,
        );
        Ok(StreamResponse::from_body(body))
    }

    /// Sends a prepared request as attempt number `attempt` of the request `span` covers.
    pub(crate) async fn execute(
        &self,
        mut request: Request,
        span: &Span,
        attempt: u32,
        deadline: Option<Instant>,
    ) -> Result<Response, HttpError> {
        span.record("attempt", attempt);
        let url = request.url().clone();
        if let Some(policy) = &self.address_policy {
            policy
                .check_request_url(&url)
                .map_err(|reason| HttpError::AddressRefused {
                    url: redact_url(&url),
                    reason,
                })?;
        }
        if let Some(limiter) = &self.rate_limiter {
            limiter
                .acquire(&url, deadline)
                .await
                .map_err(|SlotTimeout| HttpError::Timeout {
                    url: redact_url(&url),
                    source: None,
                })?;
        }
        if let Some(deadline) = deadline
            && request.timeout().is_some()
        {
            *request.timeout_mut() = Some(deadline.saturating_duration_since(Instant::now()));
        }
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

#[cfg(test)]
impl HttpClient {
    /// Builds a client with a test lookup in place of the system resolver.
    pub(crate) fn new_with_lookup(
        options: &HttpOptions,
        lookup: Arc<dyn Lookup>,
        proxy: Option<reqwest::Proxy>,
    ) -> Result<Self, BuildError> {
        Self::build(options, Some(lookup), proxy)
    }
}
