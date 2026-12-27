#![cfg(any(test, feature = "loopback"))]

//! A one-shot loopback HTTP receiver for the authorization and post-logout redirects of the
//! browser sign-in flows (RFC 6749 section 4.1.2 and RP-Initiated Logout). It binds `127.0.0.1` on
//! an ephemeral port, serves only the expected path, checks the sign-in's `state` before accepting
//! an authorization callback, and never reflects request data into its static HTML answers.

use std::collections::BTreeMap;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use secrecy::SecretString;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use url::Url;

use crate::error::{ClientError, LoopbackError, OAuthError};
use crate::oidc::PkcePending;

/// The largest request the receiver reads.
const MAX_REQUEST_BYTES: usize = 16 * 1024;

/// How long a single connection may take to send its request.
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(5);

/// The pause after a failed accept, so an error that persists does not spin until the timeout.
const ACCEPT_RETRY_DELAY: Duration = Duration::from_millis(50);

const PAGE_OK: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Sign-in complete</title></head><body><p>You can close this window and return to the application.</p></body></html>";
const PAGE_BAD_REQUEST: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Invalid request</title></head><body><p>This sign-in response is not valid.</p></body></html>";
const PAGE_NOT_FOUND: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Not found</title></head><body><p>Not found.</p></body></html>";
const PAGE_METHOD_NOT_ALLOWED: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Method not allowed</title></head><body><p>Method not allowed.</p></body></html>";
const PAGE_TOO_LARGE: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Request too large</title></head><body><p>The request is too large.</p></body></html>";

/// A one-shot HTTP receiver for one OAuth callback path on `127.0.0.1`.
#[derive(Debug)]
pub struct LoopbackReceiver {
    listener: TcpListener,
    redirect_uri: Url,
    expected_path: String,
}

/// The authorization callback the provider redirected with.
pub struct AuthorizationCallback {
    /// The authorization code to exchange.
    pub code: SecretString,
    /// The state the provider returned; it matched the pending sign-in's.
    pub state: SecretString,
}

impl fmt::Debug for AuthorizationCallback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthorizationCallback")
            .field("code", &"[REDACTED]")
            .field("state", &"[REDACTED]")
            .finish()
    }
}

/// The post-logout redirect the provider sent back.
pub struct LogoutCallback {
    /// The state the provider returned, when it returned one.
    pub state: Option<SecretString>,
}

impl fmt::Debug for LogoutCallback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LogoutCallback")
            .field("state", &self.state.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

impl LoopbackReceiver {
    /// Binds `127.0.0.1` on an ephemeral port for `expected_path`, which must start with `/` and
    /// contain no query, fragment, whitespace or control characters.
    ///
    /// # Errors
    ///
    /// Returns [`LoopbackError::InvalidPath`] for a path that is not a plain path and
    /// [`LoopbackError::Bind`] when the listener cannot bind.
    pub async fn bind(expected_path: &str) -> Result<Self, ClientError> {
        if !is_plain_path(expected_path) {
            return Err(LoopbackError::InvalidPath.into());
        }
        let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let listener = TcpListener::bind(address)
            .await
            .map_err(|_| LoopbackError::Bind)?;
        let bound = listener.local_addr().map_err(|_| LoopbackError::Bind)?;
        let redirect_uri = Url::parse(&format!("http://127.0.0.1:{}{expected_path}", bound.port()))
            .map_err(|_| LoopbackError::InvalidPath)?;
        Ok(Self {
            listener,
            redirect_uri,
            expected_path: expected_path.to_owned(),
        })
    }

    /// The redirect URI the provider should send the browser to.
    #[must_use]
    pub fn redirect_uri(&self) -> &Url {
        &self.redirect_uri
    }

    /// Waits for the authorization callback of `pending` until `timeout` elapses. A callback whose
    /// `state` is missing or does not match gets a static `400` and the receiver keeps waiting.
    /// With the matching state, an `error` parameter returns [`ClientError::OAuth`], a `code`
    /// returns the callback, and neither returns [`LoopbackError::MissingParameter`] for `code`.
    ///
    /// # Errors
    ///
    /// Returns [`LoopbackError::Timeout`] when no matching callback arrives in time, and the
    /// errors of the matching callback: [`ClientError::OAuth`] or
    /// [`LoopbackError::MissingParameter`].
    pub async fn wait_authorization(
        self,
        pending: &PkcePending,
        timeout: Duration,
    ) -> Result<AuthorizationCallback, ClientError> {
        let expectation = Expectation::Authorization(Arc::new(pending.clone()));
        match self.wait(expectation, timeout).await? {
            Matched::Authorization(callback) => Ok(callback),
            Matched::Logout(_) => Err(LoopbackError::Io.into()),
        }
    }

    /// Waits for the post-logout redirect until `timeout` elapses and returns its optional
    /// `state`.
    ///
    /// # Errors
    ///
    /// Returns [`LoopbackError::Timeout`] when no callback arrives in time.
    pub async fn wait_logout(self, timeout: Duration) -> Result<LogoutCallback, ClientError> {
        match self.wait(Expectation::Logout, timeout).await? {
            Matched::Logout(callback) => Ok(callback),
            Matched::Authorization(_) => Err(LoopbackError::Io.into()),
        }
    }

    async fn wait(
        self,
        expectation: Expectation,
        timeout: Duration,
    ) -> Result<Matched, ClientError> {
        let Self {
            listener,
            expected_path,
            ..
        } = self;
        let listener = Arc::new(listener);
        let accept = move || {
            let listener = Arc::clone(&listener);
            async move { listener.accept().await.map(|(stream, _)| stream) }
        };
        wait_for_match(accept, expected_path, expectation, timeout).await
    }
}

/// Serves the connections `accept` yields, each in its own task, until one of them matches
/// `expectation` or `timeout` elapses.
async fn wait_for_match<A, F, S>(
    mut accept: A,
    expected_path: String,
    expectation: Expectation,
    timeout: Duration,
) -> Result<Matched, ClientError>
where
    A: FnMut() -> F + Send + 'static,
    F: Future<Output = std::io::Result<S>> + Send,
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (tx, mut rx) = mpsc::channel::<Result<Matched, ClientError>>(8);
    // A `JoinSet` rather than a bare spawn: dropping this future, when the caller cancels the
    // sign-in, also stops the accept loop and closes the port.
    let mut acceptor = JoinSet::new();
    acceptor.spawn(async move {
        let mut tasks: JoinSet<()> = JoinSet::new();
        loop {
            // A peer that resets its connection before it is accepted fails that accept only.
            let Ok(stream) = accept().await else {
                tokio::time::sleep(ACCEPT_RETRY_DELAY).await;
                continue;
            };
            let tx = tx.clone();
            let expected_path = expected_path.clone();
            let expectation = expectation.clone();
            tasks.spawn(async move {
                handle_connection(stream, &expected_path, expectation, tx).await;
            });
            while tasks.try_join_next().is_some() {}
        }
    });
    let accepted = tokio::time::timeout(timeout, rx.recv()).await;
    match accepted {
        Ok(Some(event)) => event,
        Ok(None) => Err(LoopbackError::Io.into()),
        Err(_) => Err(LoopbackError::Timeout.into()),
    }
}

#[derive(Clone)]
enum Expectation {
    Authorization(Arc<PkcePending>),
    Logout,
}

enum Matched {
    Authorization(AuthorizationCallback),
    Logout(LogoutCallback),
}

enum ReadOutcome {
    Empty,
    Complete(Vec<u8>),
    TooLarge,
    Failed,
}

/// Answers one connection. A matching callback is reported after its response was attempted, and
/// also when the browser was gone by then: it does not send the redirect again.
async fn handle_connection<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    expected_path: &str,
    expectation: Expectation,
    tx: mpsc::Sender<Result<Matched, ClientError>>,
) {
    let bytes = match read_request(&mut stream).await {
        ReadOutcome::Complete(bytes) => bytes,
        ReadOutcome::Empty | ReadOutcome::Failed => return,
        ReadOutcome::TooLarge => {
            let _ = write_response(&mut stream, 431, PAGE_TOO_LARGE).await;
            return;
        }
    };
    let (method, target) = match parse_request_line(&bytes) {
        Ok(line) => line,
        Err(status) => {
            let _ = write_response(&mut stream, status, PAGE_BAD_REQUEST).await;
            return;
        }
    };
    if method != "GET" {
        let _ = write_response(&mut stream, 405, PAGE_METHOD_NOT_ALLOWED).await;
        return;
    }
    let Ok(url) = Url::parse(&format!("http://127.0.0.1{target}")) else {
        let _ = write_response(&mut stream, 400, PAGE_BAD_REQUEST).await;
        return;
    };
    if url.path() != expected_path {
        let _ = write_response(&mut stream, 404, PAGE_NOT_FOUND).await;
        return;
    }
    let params: BTreeMap<String, String> = url
        .query_pairs()
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect();

    match expectation {
        Expectation::Authorization(pending) => {
            let Some(returned_state) = params.get("state") else {
                let _ = write_response(&mut stream, 400, PAGE_BAD_REQUEST).await;
                return;
            };
            if !pending.matches_state(returned_state) {
                let _ = write_response(&mut stream, 400, PAGE_BAD_REQUEST).await;
                return;
            }
            if let Some(code) = params.get("error") {
                let _ = write_response(&mut stream, 200, PAGE_OK).await;
                let error = ClientError::OAuth(OAuthError {
                    code: code.clone(),
                    description: params.get("error_description").cloned(),
                });
                let _ = tx.send(Err(error)).await;
                return;
            }
            let Some(code) = params.get("code") else {
                let _ = write_response(&mut stream, 400, PAGE_BAD_REQUEST).await;
                let _ = tx
                    .send(Err(LoopbackError::MissingParameter { name: "code" }.into()))
                    .await;
                return;
            };
            let _ = write_response(&mut stream, 200, PAGE_OK).await;
            let callback = AuthorizationCallback {
                code: SecretString::from(code.clone()),
                state: SecretString::from(returned_state.clone()),
            };
            let _ = tx.send(Ok(Matched::Authorization(callback))).await;
        }
        Expectation::Logout => {
            let _ = write_response(&mut stream, 200, PAGE_OK).await;
            let callback = LogoutCallback {
                state: params
                    .get("state")
                    .map(|state| SecretString::from(state.clone())),
            };
            let _ = tx.send(Ok(Matched::Logout(callback))).await;
        }
    }
}

async fn read_request<S: AsyncRead + Unpin>(stream: &mut S) -> ReadOutcome {
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 1024];
    let result = tokio::time::timeout(CONNECTION_TIMEOUT, async {
        loop {
            match stream.read(&mut chunk).await {
                Ok(0) => {
                    return if buf.is_empty() {
                        ReadOutcome::Empty
                    } else {
                        ReadOutcome::Complete(buf)
                    };
                }
                Ok(count) => {
                    buf.extend_from_slice(&chunk[..count]);
                    if buf.len() > MAX_REQUEST_BYTES {
                        return ReadOutcome::TooLarge;
                    }
                    if buf.windows(4).any(|window| window == b"\r\n\r\n") {
                        return ReadOutcome::Complete(buf);
                    }
                }
                Err(_) => return ReadOutcome::Failed,
            }
        }
    })
    .await;
    match result {
        Ok(outcome) => outcome,
        Err(_) => ReadOutcome::Failed,
    }
}

fn parse_request_line(bytes: &[u8]) -> Result<(String, String), u16> {
    let Some(end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") else {
        return Err(400);
    };
    let head = std::str::from_utf8(&bytes[..end]).map_err(|_| 400_u16)?;
    let line = head.split("\r\n").next().ok_or(400_u16)?;
    let mut parts = line.split(' ');
    let method = parts
        .next()
        .filter(|part| !part.is_empty())
        .ok_or(400_u16)?;
    let target = parts
        .next()
        .filter(|part| !part.is_empty())
        .ok_or(400_u16)?;
    let version = parts
        .next()
        .filter(|part| !part.is_empty())
        .ok_or(400_u16)?;
    if parts.next().is_some() || !matches!(version, "HTTP/1.0" | "HTTP/1.1") {
        return Err(400);
    }
    if !target.starts_with('/') || target.contains('#') {
        return Err(400);
    }
    Ok((method.to_owned(), target.to_owned()))
}

fn is_plain_path(path: &str) -> bool {
    path.starts_with('/')
        && !path
            .chars()
            .any(|ch| ch == '?' || ch == '#' || ch.is_whitespace() || ch.is_control())
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        431 => "Request Header Fields Too Large",
        _ => "Error",
    }
}

async fn write_response<S: AsyncWrite + Unpin>(
    stream: &mut S,
    status: u16,
    body: &'static str,
) -> std::io::Result<()> {
    let response = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Security-Policy: default-src 'none'\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        reason(status),
        body.len()
    );
    stream.write_all(response.as_bytes()).await?;
    stream.flush().await?;
    let _ = stream.shutdown().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use axon_api::testkit::TestIssuer;
    use axon_http::testkit::test_client;
    use axon_http::{Method, StatusCode, Url};
    use secrecy::{ExposeSecret, SecretString};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::sync::mpsc;

    use super::{
        AuthorizationCallback, Expectation, LogoutCallback, LoopbackReceiver, Matched,
        handle_connection, wait_for_match,
    };
    use crate::error::{ClientError, LoopbackError, OAuthError};
    use crate::oidc::PkcePending;
    use crate::oidc::test_support;

    fn address(redirect: &Url) -> SocketAddr {
        SocketAddr::new(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            redirect.port().expect("a port"),
        )
    }

    fn query_params(url: &Url) -> BTreeMap<String, String> {
        url.query_pairs()
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect()
    }

    fn get_request(target: &str) -> String {
        format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
    }

    async fn send_request(redirect: &Url, request: &str) -> String {
        let mut stream = TcpStream::connect(address(redirect)).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        stream.flush().await.unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        response
    }

    async fn authorization_setup(
        issuer: &TestIssuer,
        path: &str,
    ) -> (LoopbackReceiver, Url, PkcePending, String, String) {
        let oidc = test_support::client_for(&issuer.issuer()).await;
        let receiver = LoopbackReceiver::bind(path).await.unwrap();
        let redirect = receiver.redirect_uri().clone();
        let start = oidc.pkce(&redirect).unwrap();
        let params = query_params(&start.url);
        let state = params["state"].clone();
        let challenge = params["code_challenge"].clone();
        let code =
            issuer.authorization_code("alice", "axon-test-cli", redirect.as_str(), &challenge);
        (receiver, redirect, start.pending, state, code)
    }

    #[tokio::test]
    async fn bind_rejects_invalid_paths() {
        for path in ["", "auth/callback", "/auth/callback?x=1", "/auth#frag"] {
            let error = LoopbackReceiver::bind(path).await.unwrap_err();
            assert!(
                matches!(error, ClientError::Loopback(LoopbackError::InvalidPath)),
                "{path:?}: {error:?}"
            );
        }
    }

    #[tokio::test]
    async fn receives_pkce_callback_and_exchanges_with_test_issuer() {
        let issuer = TestIssuer::start().await.unwrap();
        let (receiver, redirect, pending, state, code) =
            authorization_setup(&issuer, "/auth/callback").await;
        assert_eq!(redirect.host_str(), Some("127.0.0.1"));
        assert_eq!(redirect.path(), "/auth/callback");
        let request = get_request(&format!("/auth/callback?code={code}&state={state}"));

        let (waited, response) = tokio::join!(
            receiver.wait_authorization(&pending, Duration::from_secs(5)),
            send_request(&redirect, &request),
        );

        let callback = waited.unwrap();
        assert_eq!(callback.code.expose_secret(), code.as_str());
        assert_eq!(callback.state.expose_secret(), state.as_str());
        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
        assert!(
            response.contains("Content-Security-Policy: default-src 'none'"),
            "{response}"
        );
        let tokens = pending
            .exchange(
                callback.code.expose_secret(),
                callback.state.expose_secret(),
            )
            .await
            .unwrap();
        assert_eq!(tokens.issuer, issuer.issuer());
        assert!(tokens.refresh_token.is_some());
    }

    #[tokio::test]
    async fn receives_oauth_error_redirect() {
        let issuer = TestIssuer::start().await.unwrap();
        let (receiver, redirect, pending, state, _code) =
            authorization_setup(&issuer, "/auth/callback").await;
        let request = get_request(&format!(
            "/auth/callback?error=access_denied&error_description=canceled&state={state}"
        ));

        let (waited, response) = tokio::join!(
            receiver.wait_authorization(&pending, Duration::from_secs(5)),
            send_request(&redirect, &request),
        );

        let error = waited.unwrap_err();
        assert!(
            matches!(
                &error,
                ClientError::OAuth(OAuthError { code, description })
                    if code == "access_denied" && description.as_deref() == Some("canceled")
            ),
            "{error:?}"
        );
        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
        assert!(
            response.contains("Content-Security-Policy: default-src 'none'"),
            "{response}"
        );
    }

    #[tokio::test]
    async fn callback_with_a_foreign_state_does_not_end_the_sign_in() {
        let issuer = TestIssuer::start().await.unwrap();
        let (receiver, redirect, pending, state, code) =
            authorization_setup(&issuer, "/auth/callback").await;

        let (waited, responses) = tokio::join!(
            receiver.wait_authorization(&pending, Duration::from_secs(5)),
            async {
                let missing = send_request(
                    &redirect,
                    &get_request("/auth/callback?error=access_denied"),
                )
                .await;
                let wrong_error = send_request(
                    &redirect,
                    &get_request("/auth/callback?error=access_denied&state=wrong"),
                )
                .await;
                let wrong_code = send_request(
                    &redirect,
                    &get_request("/auth/callback?code=forged&state=wrong"),
                )
                .await;
                let real = send_request(
                    &redirect,
                    &get_request(&format!("/auth/callback?code={code}&state={state}")),
                )
                .await;
                (missing, wrong_error, wrong_code, real)
            },
        );

        for response in [&responses.0, &responses.1, &responses.2] {
            assert!(response.starts_with("HTTP/1.1 400"), "{response}");
        }
        assert!(
            responses.3.starts_with("HTTP/1.1 200 OK"),
            "{}",
            responses.3
        );
        let callback = waited.unwrap();
        assert_eq!(callback.code.expose_secret(), code.as_str());
        assert_eq!(callback.state.expose_secret(), state.as_str());
    }

    #[tokio::test]
    async fn receives_post_logout_redirect_from_test_issuer() {
        let issuer = TestIssuer::start().await.unwrap();
        let oidc = test_support::client_for(&issuer.issuer()).await;
        let receiver = LoopbackReceiver::bind("/auth/logout").await.unwrap();
        let redirect = receiver.redirect_uri().clone();
        let end_session = oidc
            .end_session(&redirect)
            .unwrap()
            .expect("an end-session URL");
        let client = test_client().unwrap();
        let response = client
            .send(client.request(Method::GET, end_session.url.clone()))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FOUND);
        let location = response
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let location_url = Url::parse(&location).unwrap();
        assert_eq!(location_url.path(), "/auth/logout");
        let target = format!(
            "{}{}",
            location_url.path(),
            match location_url.query() {
                Some(query) => format!("?{query}"),
                None => String::new(),
            }
        );

        let request = get_request(&target);
        let (waited, response) = tokio::join!(
            receiver.wait_logout(Duration::from_secs(5)),
            send_request(&redirect, &request),
        );

        let callback = waited.unwrap();
        let returned = callback.state.expect("a state");
        assert!(end_session.verify_state(returned.expose_secret()).is_ok());
        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");

        let receiver = LoopbackReceiver::bind("/auth/logout").await.unwrap();
        let redirect = receiver.redirect_uri().clone();
        let request = get_request("/auth/logout");
        let (waited, response) = tokio::join!(
            receiver.wait_logout(Duration::from_secs(5)),
            send_request(&redirect, &request),
        );
        assert!(waited.unwrap().state.is_none());
        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    }

    #[tokio::test]
    async fn ignores_favicon_and_empty_preconnect_before_callback() {
        let issuer = TestIssuer::start().await.unwrap();
        let (receiver, redirect, pending, state, code) =
            authorization_setup(&issuer, "/auth/callback").await;

        let (waited, responses) = tokio::join!(
            receiver.wait_authorization(&pending, Duration::from_secs(5)),
            async {
                let empty = TcpStream::connect(address(&redirect)).await.unwrap();
                drop(empty);
                tokio::time::sleep(Duration::from_millis(20)).await;
                let favicon = send_request(&redirect, &get_request("/favicon.ico")).await;
                let post = send_request(
                    &redirect,
                    "POST /auth/callback HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
                )
                .await;
                let real = send_request(
                    &redirect,
                    &get_request(&format!("/auth/callback?code={code}&state={state}")),
                )
                .await;
                (favicon, post, real)
            },
        );

        assert!(responses.0.starts_with("HTTP/1.1 404"), "{}", responses.0);
        assert!(responses.1.starts_with("HTTP/1.1 405"), "{}", responses.1);
        assert!(
            responses.2.starts_with("HTTP/1.1 200 OK"),
            "{}",
            responses.2
        );
        assert_eq!(waited.unwrap().code.expose_secret(), code.as_str());
    }

    #[tokio::test]
    async fn idle_open_preconnect_does_not_delay_the_callback() {
        let issuer = TestIssuer::start().await.unwrap();
        let (receiver, redirect, pending, state, code) =
            authorization_setup(&issuer, "/auth/callback").await;

        let (waited, (response, elapsed, idle)) = tokio::join!(
            receiver.wait_authorization(&pending, Duration::from_secs(5)),
            async {
                let mut idle = Vec::new();
                for _ in 0..3 {
                    idle.push(TcpStream::connect(address(&redirect)).await.unwrap());
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
                let started = Instant::now();
                let response = send_request(
                    &redirect,
                    &get_request(&format!("/auth/callback?code={code}&state={state}")),
                )
                .await;
                let elapsed = started.elapsed();
                (response, elapsed, idle)
            },
        );

        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
        assert!(elapsed < Duration::from_secs(1), "took {elapsed:?}");
        assert_eq!(waited.unwrap().code.expose_secret(), code.as_str());
        drop(idle);
    }

    #[tokio::test]
    async fn oversized_request_is_rejected_without_stopping_listener() {
        let issuer = TestIssuer::start().await.unwrap();
        let (receiver, redirect, pending, state, code) =
            authorization_setup(&issuer, "/auth/callback").await;
        let oversized = format!(
            "GET /auth/callback HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Big: {}\r\n\r\n",
            "a".repeat(17_000)
        );

        let (waited, (large, real)) = tokio::join!(
            receiver.wait_authorization(&pending, Duration::from_secs(5)),
            async {
                let large = send_request(&redirect, &oversized).await;
                let real = send_request(
                    &redirect,
                    &get_request(&format!("/auth/callback?code={code}&state={state}")),
                )
                .await;
                (large, real)
            },
        );

        assert!(large.starts_with("HTTP/1.1 431"), "{large}");
        assert!(real.starts_with("HTTP/1.1 200 OK"), "{real}");
        assert_eq!(waited.unwrap().code.expose_secret(), code.as_str());
    }

    #[tokio::test]
    async fn html_response_never_reflects_query_params() {
        let issuer = TestIssuer::start().await.unwrap();
        let (receiver, redirect, pending, state, _code) =
            authorization_setup(&issuer, "/auth/callback").await;
        let query = "/auth/callback?error=<script>alert(1)</script>&error_description=<b>x</b>";

        let (waited, (first, second)) = tokio::join!(
            receiver.wait_authorization(&pending, Duration::from_secs(5)),
            async {
                let first = send_request(&redirect, &get_request(query)).await;
                let second =
                    send_request(&redirect, &get_request(&format!("{query}&state={state}"))).await;
                (first, second)
            },
        );

        assert!(first.starts_with("HTTP/1.1 400"), "{first}");
        assert!(second.starts_with("HTTP/1.1 200 OK"), "{second}");
        for response in [&first, &second] {
            assert!(!response.contains("<script>"), "{response}");
            assert!(!response.contains("<b>x</b>"), "{response}");
        }
        assert!(matches!(waited, Err(ClientError::OAuth(_))), "{waited:?}");
    }

    #[tokio::test]
    async fn times_out_when_no_callback_arrives() {
        let issuer = TestIssuer::start().await.unwrap();
        let oidc = test_support::client_for(&issuer.issuer()).await;
        let receiver = LoopbackReceiver::bind("/auth/callback").await.unwrap();
        let pending = oidc.pkce(receiver.redirect_uri()).unwrap().pending;

        let error = receiver
            .wait_authorization(&pending, Duration::from_millis(50))
            .await
            .unwrap_err();

        assert!(
            matches!(error, ClientError::Loopback(LoopbackError::Timeout)),
            "{error:?}"
        );
    }

    #[test]
    fn callback_debug_hides_code_and_state() {
        let callback = AuthorizationCallback {
            code: SecretString::from("code-secret"),
            state: SecretString::from("state-secret"),
        };
        let debug = format!("{callback:?}");
        assert!(debug.contains("AuthorizationCallback"), "{debug}");
        assert!(!debug.contains("code-secret"), "{debug}");
        assert!(!debug.contains("state-secret"), "{debug}");

        let logout = LogoutCallback {
            state: Some(SecretString::from("logout-secret")),
        };
        let debug = format!("{logout:?}");
        assert!(debug.contains("LogoutCallback"), "{debug}");
        assert!(!debug.contains("logout-secret"), "{debug}");
    }

    /// Runs one request over a connection whose peer is gone before the response is written, and
    /// returns what the receiver was told.
    async fn report_when_the_response_cannot_be_written(
        request: String,
        expectation: Expectation,
    ) -> Option<Result<Matched, ClientError>> {
        let (closed, peer) = tokio::io::duplex(64);
        drop(peer);
        let stream = tokio::io::join(std::io::Cursor::new(request.into_bytes()), closed);
        let (tx, mut rx) = mpsc::channel(8);
        handle_connection(stream, "/auth/callback", expectation, tx).await;
        rx.recv().await
    }

    #[tokio::test]
    async fn callback_counts_when_the_browser_leaves_before_the_response() {
        let issuer = TestIssuer::start().await.unwrap();
        let (_receiver, _redirect, pending, state, code) =
            authorization_setup(&issuer, "/auth/callback").await;
        let pending = Arc::new(pending);

        let reported = report_when_the_response_cannot_be_written(
            get_request(&format!("/auth/callback?code={code}&state={state}")),
            Expectation::Authorization(Arc::clone(&pending)),
        )
        .await;
        let Some(Ok(Matched::Authorization(callback))) = reported else {
            panic!("the authorization code was dropped");
        };
        assert_eq!(callback.code.expose_secret(), code.as_str());

        let reported = report_when_the_response_cannot_be_written(
            get_request(&format!("/auth/callback?error=access_denied&state={state}")),
            Expectation::Authorization(pending),
        )
        .await;
        assert!(
            matches!(reported, Some(Err(ClientError::OAuth(_)))),
            "the authorization error was dropped"
        );

        let reported = report_when_the_response_cannot_be_written(
            get_request("/auth/callback?state=abc"),
            Expectation::Logout,
        )
        .await;
        assert!(
            matches!(reported, Some(Ok(Matched::Logout(_)))),
            "the logout redirect was dropped"
        );
    }

    #[tokio::test]
    async fn failed_accept_does_not_end_the_wait() {
        let request = get_request("/auth/callback?state=abc");
        let mut attempts = 0;
        let accept = move || {
            attempts += 1;
            let attempt = attempts;
            let request = request.clone();
            async move {
                match attempt {
                    1 => Err(std::io::Error::from(std::io::ErrorKind::ConnectionAborted)),
                    2 => Ok(tokio::io::join(
                        std::io::Cursor::new(request.into_bytes()),
                        tokio::io::sink(),
                    )),
                    _ => std::future::pending().await,
                }
            }
        };

        let matched = wait_for_match(
            accept,
            "/auth/callback".to_owned(),
            Expectation::Logout,
            Duration::from_secs(5),
        )
        .await;

        assert!(
            matches!(matched, Ok(Matched::Logout(_))),
            "{:?}",
            matched.err()
        );
    }

    #[tokio::test]
    async fn canceled_wait_closes_the_port() {
        let receiver = LoopbackReceiver::bind("/auth/logout").await.unwrap();
        let address = address(receiver.redirect_uri());

        let waited = tokio::time::timeout(
            Duration::from_millis(50),
            receiver.wait_logout(Duration::from_secs(60)),
        )
        .await;
        assert!(waited.is_err(), "the wait ended by itself");

        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            while tokio::net::TcpListener::bind(address).await.is_err() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        assert!(
            closed.is_ok(),
            "the port stayed open after the wait was dropped"
        );
    }
}
