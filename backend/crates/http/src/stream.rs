//! Streamed response bodies and per-call time limits.

use std::fmt;
use std::time::{Duration, SystemTime};

use bytes::Bytes;
use serde::de::DeserializeOwned;
use tokio::time::Instant;

use crate::body::{decode_json, encoding_of, next_raw_chunk};
use crate::redact::RedactedUrl;
use crate::{HttpError, Response, SseStream, StatusCode, Url, header, redact_url, retry_after};

/// Stands in for a time limit too long to add to an `Instant`; far enough to never pass.
const FAR_FUTURE: Duration = Duration::from_hours(30 * 365 * 24);

/// The end of `limit`, counted from `start`.
pub(crate) fn deadline_after(start: Instant, limit: Duration) -> Instant {
    start
        .checked_add(limit)
        .unwrap_or_else(|| start + FAR_FUTURE)
}

/// Time limits of a call with streamed timeouts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CallTimeouts {
    /// The longest wait until the first body chunk, from sending the request; it covers the
    /// response headers too.
    pub first_byte: Option<Duration>,
    /// The longest wait between body chunks, after the first one.
    pub idle: Option<Duration>,
    /// The longest time of the whole call, from sending the request to the last chunk.
    pub total: Option<Duration>,
}

/// A response whose body is read with the time limits of its call.
pub struct StreamResponse {
    body: BodyStream,
}

impl fmt::Debug for StreamResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamResponse")
            .field("status", &self.body.response.status())
            .field("url", &self.body.url)
            .finish()
    }
}

impl StreamResponse {
    pub(crate) fn from_body(body: BodyStream) -> Self {
        Self { body }
    }

    #[must_use]
    pub fn status(&self) -> StatusCode {
        self.body.response.status()
    }

    #[must_use]
    pub fn headers(&self) -> &header::HeaderMap {
        self.body.response.headers()
    }

    #[must_use]
    pub fn url(&self) -> &Url {
        self.body.response.url()
    }

    #[must_use]
    pub fn retry_after(&self, now: SystemTime) -> Option<Duration> {
        retry_after(&self.body.response, now)
    }

    /// Turns a 4xx or 5xx response into `HttpError::Status`; any other response is returned as it
    /// is, with its call timeouts intact.
    ///
    /// # Errors
    ///
    /// Returns `HttpError::Status` for a status of 400 or above.
    pub fn error_for_status(self) -> Result<Self, HttpError> {
        let status = self.body.response.status();
        if status.as_u16() < 400 {
            return Ok(self);
        }
        Err(HttpError::Status {
            url: self.body.url,
            status,
            retry_after: retry_after(&self.body.response, SystemTime::now()),
        })
    }

    #[must_use]
    pub fn into_body_stream(self) -> BodyStream {
        self.body
    }

    /// Turns the body into an SSE stream with an event cap of `max_event_bytes`.
    #[must_use]
    pub fn into_sse(self, max_event_bytes: usize) -> SseStream {
        SseStream::new(self.body, max_event_bytes)
    }

    /// The whole body, at most `max_bytes`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`read_bytes_limit`](crate::read_bytes_limit).
    pub async fn read_bytes(self, max_bytes: usize) -> Result<Vec<u8>, HttpError> {
        self.body.read_to_end(max_bytes).await
    }

    /// The whole body as text, at most `max_bytes`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`read_bytes`](Self::read_bytes).
    pub async fn read_text(self, max_bytes: usize) -> Result<String, HttpError> {
        let encoding = encoding_of(self.body.response.headers());
        let body = self.read_bytes(max_bytes).await?;
        let (text, _, _) = encoding.decode(&body);
        Ok(text.into_owned())
    }

    /// The body decoded from JSON, at most `max_bytes`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`read_bytes`](Self::read_bytes), and `HttpError::Decode`.
    pub async fn read_json<T: DeserializeOwned>(self, max_bytes: usize) -> Result<T, HttpError> {
        let url = self.body.url.clone();
        let body = self.read_bytes(max_bytes).await?;
        decode_json(&body, url)
    }
}

/// A response body read chunk by chunk.
pub struct BodyStream {
    response: Response,
    url: RedactedUrl,
    first_chunk_deadline: Option<Instant>,
    idle: Option<Duration>,
    total_deadline: Option<Instant>,
    started: bool,
    done: bool,
}

impl BodyStream {
    /// A body without limits of its own: the timeout of the request still applies.
    #[must_use]
    pub fn new(response: Response) -> Self {
        let url = redact_url(response.url());
        Self {
            response,
            url,
            first_chunk_deadline: None,
            idle: None,
            total_deadline: None,
            started: false,
            done: false,
        }
    }

    pub(crate) fn with_timeouts(
        response: Response,
        first_chunk_deadline: Option<Instant>,
        idle: Option<Duration>,
        total_deadline: Option<Instant>,
    ) -> Self {
        let url = redact_url(response.url());
        Self {
            response,
            url,
            first_chunk_deadline,
            idle,
            total_deadline,
            started: false,
            done: false,
        }
    }

    #[must_use]
    pub fn url(&self) -> &RedactedUrl {
        &self.url
    }

    /// The next body chunk, or `None` at the end of the body.
    pub async fn next_chunk(&mut self) -> Option<Result<Bytes, HttpError>> {
        if self.done {
            return None;
        }
        let now = Instant::now();
        if self.total_deadline.is_some_and(|deadline| now >= deadline) {
            self.done = true;
            return Some(Err(self.timeout()));
        }
        let wait_limit = if self.started {
            self.idle.map(|idle| deadline_after(now, idle))
        } else {
            self.first_chunk_deadline
                .or_else(|| self.idle.map(|idle| deadline_after(now, idle)))
        };
        let deadline = match (wait_limit, self.total_deadline) {
            (Some(wait), Some(total)) => Some(wait.min(total)),
            (wait, total) => wait.or(total),
        };
        let outcome = match deadline {
            Some(deadline) => {
                tokio::time::timeout_at(deadline, next_raw_chunk(&mut self.response, &self.url))
                    .await
            }
            None => Ok(next_raw_chunk(&mut self.response, &self.url).await),
        };
        match outcome {
            Err(_elapsed) => {
                self.done = true;
                Some(Err(self.timeout()))
            }
            Ok(Ok(Some(chunk))) => {
                self.started = true;
                Some(Ok(chunk))
            }
            Ok(Ok(None)) => {
                self.done = true;
                None
            }
            Ok(Err(error)) => {
                self.done = true;
                Some(Err(error))
            }
        }
    }

    fn timeout(&self) -> HttpError {
        HttpError::Timeout {
            url: self.url.clone(),
            source: None,
        }
    }

    /// The whole body, at most `max_bytes`.
    pub(crate) async fn read_to_end(mut self, max_bytes: usize) -> Result<Vec<u8>, HttpError> {
        let limit = u64::try_from(max_bytes).unwrap_or(u64::MAX);
        if self
            .response
            .content_length()
            .is_some_and(|length| length > limit)
        {
            return Err(HttpError::TooLarge {
                url: self.url,
                limit: max_bytes,
            });
        }
        let mut body = Vec::new();
        while let Some(chunk) = self.next_chunk().await {
            let chunk = chunk?;
            if body.len().saturating_add(chunk.len()) > max_bytes {
                return Err(HttpError::TooLarge {
                    url: self.url,
                    limit: max_bytes,
                });
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;

    use std::time::{Duration, Instant};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;
    use crate::testkit::{test_client, test_options};
    use crate::{ErrorClass, HttpClient, Method};

    async fn raw_server<F, Fut>(handler: F) -> Url
    where
        F: FnOnce(tokio::net::TcpStream) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((stream, _)) = listener.accept().await {
                handler(stream).await;
            }
        });
        Url::parse(&format!("http://127.0.0.1:{port}/?token=SENTINEL")).unwrap()
    }

    async fn read_request(stream: &mut tokio::net::TcpStream) {
        let mut request = Vec::new();
        let mut chunk = [0u8; 1024];
        while !request.windows(4).any(|end| end == b"\r\n\r\n") {
            match stream.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(read) => request.extend_from_slice(&chunk[..read]),
            }
        }
    }

    fn chunked_header() -> &'static [u8] {
        b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n"
    }

    async fn write_chunk(stream: &mut tokio::net::TcpStream, data: &[u8]) {
        use tokio::io::AsyncWriteExt;
        let header = format!("{:x}\r\n", data.len());
        stream.write_all(header.as_bytes()).await.unwrap();
        stream.write_all(data).await.unwrap();
        stream.write_all(b"\r\n").await.unwrap();
        stream.flush().await.unwrap();
    }

    fn assert_redacted_timeout(error: &HttpError) {
        assert!(matches!(error, HttpError::Timeout { .. }), "{error:?}");
        assert_eq!(error.class(), ErrorClass::Transient);
        let message = error.to_string();
        assert!(message.contains("token=[REDACTED]"), "{message}");
        assert!(!message.contains("SENTINEL"), "{message}");
        let debug = format!("{error:?}");
        assert!(!debug.contains("SENTINEL"), "{debug}");
    }

    #[tokio::test]
    async fn stream_outlives_default_request_timeout_within_total() {
        let url = raw_server(|mut stream| async move {
            read_request(&mut stream).await;
            stream.write_all(chunked_header()).await.unwrap();
            for chunk in [b"c0".as_slice(), b"c1", b"c2", b"c3"] {
                write_chunk(&mut stream, chunk).await;
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
            stream.write_all(b"0\r\n\r\n").await.unwrap();
            stream.flush().await.unwrap();
        })
        .await;
        let mut options = test_options();
        options.request_timeout = Duration::from_millis(150);
        let client = HttpClient::new(&options).unwrap();
        let request = client.request(Method::GET, url);
        let timeouts = CallTimeouts {
            first_byte: Some(Duration::from_millis(500)),
            idle: Some(Duration::from_millis(300)),
            total: Some(Duration::from_secs(2)),
        };
        let response = client.send_with_timeouts(request, timeouts).await.unwrap();
        let mut body = response.into_body_stream();
        let mut chunks = Vec::new();
        while let Some(chunk) = body.next_chunk().await {
            chunks.push(chunk.unwrap().to_vec());
        }
        assert_eq!(
            chunks,
            vec![
                b"c0".to_vec(),
                b"c1".to_vec(),
                b"c2".to_vec(),
                b"c3".to_vec()
            ]
        );
    }

    #[tokio::test]
    async fn stream_first_byte_timeout_fires_before_headers() {
        let url = raw_server(|mut stream| async move {
            read_request(&mut stream).await;
            tokio::time::sleep(Duration::from_secs(5)).await;
        })
        .await;
        let client = test_client().unwrap();
        let request = client.request(Method::GET, url);
        let started = Instant::now();
        let timeouts = CallTimeouts {
            first_byte: Some(Duration::from_millis(150)),
            ..Default::default()
        };
        let Err(error) = client.send_with_timeouts(request, timeouts).await else {
            panic!("the response arrived");
        };
        assert_redacted_timeout(&error);
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    async fn headers_only_server() -> Url {
        raw_server(|mut stream| async move {
            read_request(&mut stream).await;
            stream.write_all(chunked_header()).await.unwrap();
            stream.flush().await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
        })
        .await
    }

    #[tokio::test]
    async fn stream_first_byte_timeout_covers_the_first_chunk() {
        let client = test_client().unwrap();

        let url = headers_only_server().await;
        let request = client.request(Method::GET, url);
        let timeouts = CallTimeouts {
            first_byte: Some(Duration::from_millis(150)),
            idle: Some(Duration::from_secs(5)),
            total: None,
        };
        let response = client.send_with_timeouts(request, timeouts).await.unwrap();
        let mut body = response.into_body_stream();
        let started = Instant::now();
        let chunk = body.next_chunk().await;
        assert!(
            matches!(chunk, Some(Err(HttpError::Timeout { .. }))),
            "{chunk:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(1));

        let url = headers_only_server().await;
        let request = client.request(Method::GET, url);
        let timeouts = CallTimeouts {
            first_byte: None,
            idle: Some(Duration::from_millis(150)),
            total: None,
        };
        let response = client.send_with_timeouts(request, timeouts).await.unwrap();
        let mut body = response.into_body_stream();
        let started = Instant::now();
        let chunk = body.next_chunk().await;
        assert!(
            matches!(chunk, Some(Err(HttpError::Timeout { .. }))),
            "{chunk:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[tokio::test]
    async fn call_timeouts_replace_a_timeout_set_on_the_request() {
        let url = raw_server(|mut stream| async move {
            read_request(&mut stream).await;
            stream.write_all(chunked_header()).await.unwrap();
            for chunk in [b"c0".as_slice(), b"c1", b"c2", b"c3"] {
                write_chunk(&mut stream, chunk).await;
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
            stream.write_all(b"0\r\n\r\n").await.unwrap();
            stream.flush().await.unwrap();
        })
        .await;
        let client = test_client().unwrap();
        let request = client
            .request(Method::GET, url)
            .timeout(Duration::from_millis(100));
        let timeouts = CallTimeouts {
            total: Some(Duration::from_secs(2)),
            ..Default::default()
        };
        let response = client.send_with_timeouts(request, timeouts).await.unwrap();
        let mut body = response.into_body_stream();
        let mut count = 0;
        while let Some(chunk) = body.next_chunk().await {
            chunk.unwrap();
            count += 1;
        }
        assert_eq!(count, 4);
    }

    #[tokio::test]
    async fn stream_idle_timeout_fires_on_stall() {
        let url = raw_server(|mut stream| async move {
            read_request(&mut stream).await;
            stream.write_all(chunked_header()).await.unwrap();
            write_chunk(&mut stream, b"first").await;
            tokio::time::sleep(Duration::from_secs(5)).await;
        })
        .await;
        let client = test_client().unwrap();
        let request = client.request(Method::GET, url);
        let timeouts = CallTimeouts {
            first_byte: Some(Duration::from_millis(500)),
            idle: Some(Duration::from_millis(150)),
            total: None,
        };
        let response = client.send_with_timeouts(request, timeouts).await.unwrap();
        let mut body = response.into_body_stream();
        let first = body.next_chunk().await.unwrap().unwrap();
        assert_eq!(first.as_ref(), b"first");
        let started = Instant::now();
        let chunk = body.next_chunk().await;
        assert!(
            matches!(chunk, Some(Err(HttpError::Timeout { .. }))),
            "{chunk:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[tokio::test]
    async fn huge_call_timeouts_are_no_limits() {
        let url = raw_server(|mut stream| async move {
            read_request(&mut stream).await;
            stream.write_all(chunked_header()).await.unwrap();
            stream.flush().await.unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            write_chunk(&mut stream, b"first").await;
            stream.write_all(b"0\r\n\r\n").await.unwrap();
        })
        .await;
        let client = test_client().unwrap();
        // The short `idle` must not replace a `first_byte` too long to compute a deadline from.
        let timeouts = CallTimeouts {
            first_byte: Some(Duration::MAX),
            idle: Some(Duration::from_millis(150)),
            total: Some(Duration::MAX),
        };
        let request = client.request(Method::GET, url);
        let response = client.send_with_timeouts(request, timeouts).await.unwrap();
        assert_eq!(response.read_bytes(16).await.unwrap(), b"first");

        let url = raw_server(|mut stream| async move {
            read_request(&mut stream).await;
            stream.write_all(chunked_header()).await.unwrap();
            write_chunk(&mut stream, b"first").await;
            stream.write_all(b"0\r\n\r\n").await.unwrap();
        })
        .await;
        let timeouts = CallTimeouts {
            idle: Some(Duration::MAX),
            ..Default::default()
        };
        let request = client.request(Method::GET, url);
        let response = client.send_with_timeouts(request, timeouts).await.unwrap();
        assert_eq!(response.read_bytes(16).await.unwrap(), b"first");
    }

    #[tokio::test]
    async fn stream_total_timeout_fires_even_when_chunks_keep_arriving() {
        let url = raw_server(|mut stream| async move {
            read_request(&mut stream).await;
            stream.write_all(chunked_header()).await.unwrap();
            loop {
                write_chunk(&mut stream, b"x").await;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await;
        let client = test_client().unwrap();
        let request = client.request(Method::GET, url);
        let timeouts = CallTimeouts {
            first_byte: Some(Duration::from_millis(500)),
            idle: Some(Duration::from_millis(200)),
            total: Some(Duration::from_millis(250)),
        };
        let response = client.send_with_timeouts(request, timeouts).await.unwrap();
        let mut body = response.into_body_stream();
        let started = Instant::now();
        let mut saw_chunks = 0;
        let error = loop {
            match body.next_chunk().await {
                Some(Ok(_)) => saw_chunks += 1,
                Some(Err(error)) => break error,
                None => panic!("the stream ended without a timeout"),
            }
        };
        assert_redacted_timeout(&error);
        assert!(saw_chunks >= 1);
        assert!(started.elapsed() >= Duration::from_millis(200));
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[tokio::test]
    async fn stream_response_buffered_readers_enforce_limit_and_timeout() {
        let url = raw_server(|mut stream| async move {
            read_request(&mut stream).await;
            stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 20\r\n\r\n01234567890123456789")
                .await
                .unwrap();
            stream.flush().await.unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
        })
        .await;
        let client = test_client().unwrap();
        let request = client.request(Method::GET, url.clone());
        let response = client
            .send_with_timeouts(request, CallTimeouts::default())
            .await
            .unwrap();
        let error = response.read_bytes(10).await.unwrap_err();
        assert!(
            matches!(error, HttpError::TooLarge { limit: 10, .. }),
            "{error:?}"
        );

        let url = raw_server(|mut stream| async move {
            read_request(&mut stream).await;
            stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 20\r\n\r\n0")
                .await
                .unwrap();
            stream.flush().await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
        })
        .await;
        let request = client.request(Method::GET, url);
        let timeouts = CallTimeouts {
            idle: Some(Duration::from_millis(150)),
            ..Default::default()
        };
        let response = client.send_with_timeouts(request, timeouts).await.unwrap();
        let started = Instant::now();
        let error = response.read_bytes(20).await.unwrap_err();
        assert!(matches!(error, HttpError::Timeout { .. }), "{error:?}");
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[tokio::test]
    async fn dropping_body_stream_cancels_upstream() {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let url = raw_server(move |mut stream| async move {
            read_request(&mut stream).await;
            stream.write_all(chunked_header()).await.unwrap();
            write_chunk(&mut stream, b"first").await;
            let mut buf = [0u8; 64];
            let closed = tokio::time::timeout(Duration::from_secs(2), async {
                loop {
                    match stream.read(&mut buf).await {
                        Ok(0) | Err(_) => break true,
                        Ok(_) => {}
                    }
                }
            })
            .await
            .unwrap_or(false);
            let _ = tx.send(closed);
        })
        .await;
        let client = test_client().unwrap();
        let request = client.request(Method::GET, url);
        let response = client
            .send_with_timeouts(request, CallTimeouts::default())
            .await
            .unwrap();
        let mut body = response.into_body_stream();
        let first = body.next_chunk().await.unwrap().unwrap();
        assert_eq!(first.as_ref(), b"first");
        drop(body);
        let closed = tokio::time::timeout(Duration::from_secs(1), rx)
            .await
            .unwrap()
            .unwrap();
        assert!(closed);
    }

    #[tokio::test]
    async fn error_for_status_keeps_call_timeouts() {
        let url = headers_only_server().await;
        let client = test_client().unwrap();
        let request = client.request(Method::GET, url);
        let timeouts = CallTimeouts {
            first_byte: Some(Duration::from_millis(150)),
            idle: Some(Duration::from_secs(5)),
            total: None,
        };
        let response = client.send_with_timeouts(request, timeouts).await.unwrap();
        let response = response.error_for_status().unwrap();
        let mut body = response.into_body_stream();
        let started = Instant::now();
        let chunk = body.next_chunk().await;
        assert!(
            matches!(chunk, Some(Err(HttpError::Timeout { .. }))),
            "{chunk:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(1));
    }
}
