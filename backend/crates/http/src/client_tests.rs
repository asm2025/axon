//! Sending requests to local mock servers.

use std::net::TcpListener;
use std::time::{Duration, Instant, SystemTime};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener as AsyncTcpListener;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::testkit::{
    bridge_log_records, capture_logs, capture_logs_at, mock_server, test_client, test_options,
};
use crate::{
    Body, ErrorClass, HttpClient, HttpError, MAX_BODY_BYTES, Method, Response, RetryPolicy,
    StatusCode, Url, error_for_status, read_bytes, read_bytes_limit, read_json, read_json_limit,
    read_text, read_text_limit, redact_url,
};

fn url(server: &MockServer, path: &str) -> Url {
    Url::parse(&format!("{}{path}", server.uri())).unwrap()
}

async fn get(client: &HttpClient, url: Url) -> Result<Response, HttpError> {
    client.send(client.request(Method::GET, url)).await
}

async fn mount(server: &MockServer, at: &str, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(at))
        .respond_with(response)
        .mount(server)
        .await;
}

async fn get_with_retry(client: &HttpClient, url: Url) -> Result<Response, HttpError> {
    let request = client.request(Method::GET, url);
    client.send_with_retry(request, &quick_policy()).await
}

/// Three attempts with delays of a few milliseconds, and `Retry-After` honored up to 5 s.
fn quick_policy() -> RetryPolicy {
    RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(1),
        max_delay: Duration::from_secs(5),
    }
}

async fn request_count(server: &MockServer) -> usize {
    server.received_requests().await.unwrap().len()
}

/// A URL nothing listens on, and a client that waits long enough to see the connection refused.
fn refused() -> (HttpClient, Url) {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    // Windows retries a refused connection for about 2 s, the connect timeout of `test_options`.
    let mut options = test_options();
    options.connect_timeout = Duration::from_secs(10);
    options.request_timeout = Duration::from_secs(20);
    let client = HttpClient::new(&options).unwrap();
    let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
    (client, url)
}

fn redirect_to(location: &str) -> ResponseTemplate {
    ResponseTemplate::new(302).insert_header("location", location)
}

#[tokio::test]
async fn send_returns_every_status_as_a_response() {
    let (server, client) = mock_server().await.unwrap();
    mount(&server, "/missing", ResponseTemplate::new(404)).await;
    mount(
        &server,
        "/busy",
        ResponseTemplate::new(429).insert_header("retry-after", "7"),
    )
    .await;

    let response = get(&client, url(&server, "/missing")).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let error = error_for_status(response).unwrap_err();
    assert!(
        matches!(error, HttpError::Status { status, .. } if status == StatusCode::NOT_FOUND),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        format!("{}/missing answered 404 Not Found", server.uri())
    );

    let response = get(&client, url(&server, "/busy")).await.unwrap();
    let error = error_for_status(response).unwrap_err();
    assert_eq!(
        error.class(),
        ErrorClass::RateLimited {
            retry_after: Some(Duration::from_secs(7))
        }
    );
}

#[tokio::test]
async fn an_unbuildable_request_is_invalid_and_permanent() {
    let client = test_client().unwrap();
    let request = client
        .request(Method::GET, Url::parse("http://127.0.0.1/").unwrap())
        .header("x-bad", "SENTINEL\n");
    let error = client.send(request).await.unwrap_err();
    assert!(
        matches!(error, HttpError::InvalidRequest { .. }),
        "{error:?}"
    );
    assert_eq!(error.class(), ErrorClass::Permanent);
    assert!(
        !format!("{error} {error:?}").contains("SENTINEL"),
        "{error:?}"
    );
}

#[tokio::test]
async fn timeout_is_transient_and_names_only_the_redacted_url() {
    let server = MockServer::start().await;
    let slow = ResponseTemplate::new(200).set_delay(Duration::from_secs(2));
    mount(&server, "/slow", slow).await;
    let mut options = test_options();
    options.request_timeout = Duration::from_millis(200);
    let client = HttpClient::new(&options).unwrap();

    let error = get(&client, url(&server, "/slow?access_token=SENTINEL"))
        .await
        .unwrap_err();
    assert!(matches!(error, HttpError::Timeout { .. }), "{error:?}");
    assert_eq!(error.class(), ErrorClass::Transient);
    let message = error.to_string();
    assert!(message.contains("access_token=[REDACTED]"), "{message}");
    assert!(!message.contains("SENTINEL"), "{message}");
    let debug = format!("{error:?}");
    assert!(!debug.contains("SENTINEL"), "{debug}");
}

#[tokio::test]
async fn connection_refused_is_transient() {
    let (client, url) = refused();
    let error = get(&client, url).await.unwrap_err();
    assert!(matches!(error, HttpError::Connect { .. }), "{error:?}");
    assert_eq!(error.class(), ErrorClass::Transient);
}

#[tokio::test]
async fn request_id_user_agent_and_gzip_are_sent() {
    let (server, client) = mock_server().await.unwrap();
    mount(&server, "/", ResponseTemplate::new(200)).await;

    get(&client, url(&server, "/")).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let headers = &requests[0].headers;
    assert!(headers.contains_key("x-request-id"), "{headers:?}");
    assert_eq!(headers["user-agent"], "axon-test");
    let encodings = headers["accept-encoding"].to_str().unwrap();
    assert!(encodings.contains("gzip"), "{encodings}");
}

#[tokio::test]
async fn cookies_are_never_stored() {
    let (server, client) = mock_server().await.unwrap();
    let response = ResponseTemplate::new(200).insert_header("set-cookie", "s=1");
    mount(&server, "/", response).await;

    get(&client, url(&server, "/")).await.unwrap();
    get(&client, url(&server, "/")).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    assert!(!requests[1].headers.contains_key("cookie"));
}

#[tokio::test]
async fn cross_origin_redirect_is_returned_not_followed() {
    let (first, client) = mock_server().await.unwrap();
    let second = MockServer::start().await;
    mount(&first, "/", redirect_to(&format!("{}/there", second.uri()))).await;
    mount(&second, "/there", ResponseTemplate::new(200)).await;

    let response = get(&client, url(&first, "/")).await.unwrap();

    assert_eq!(response.status(), StatusCode::FOUND);
    assert!(second.received_requests().await.unwrap().is_empty());
    assert!(error_for_status(response).is_ok());
}

#[tokio::test]
async fn same_origin_redirects_are_followed_up_to_five_hops() {
    let (server, client) = mock_server().await.unwrap();
    mount(&server, "/r1", redirect_to("/r2")).await;
    mount(&server, "/r2", redirect_to("/ok")).await;
    mount(&server, "/ok", ResponseTemplate::new(200)).await;
    // `/h1` to `/h7`: six redirects from `/h1`, five from `/h2`.
    for hop in 1..=6 {
        let next = format!("/h{}", hop + 1);
        mount(&server, &format!("/h{hop}"), redirect_to(&next)).await;
    }
    mount(&server, "/h7", ResponseTemplate::new(200)).await;

    let response = get(&client, url(&server, "/r1")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.url().path(), "/ok");

    let response = get(&client, url(&server, "/h2")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.url().path(), "/h7");

    let response = get(&client, url(&server, "/h1")).await.unwrap();
    assert_eq!(response.status(), StatusCode::FOUND);
    assert_eq!(response.url().path(), "/h6");
}

/// A server that reads each request, writes `reply`, keeps the connection for `hold` and closes it.
/// The URL carries a secret query parameter, which no error may repeat.
async fn raw_server(reply: &'static [u8], hold: Duration) -> Url {
    let listener = AsyncTcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                // Reading the request first makes the close a clean one, not a reset.
                let mut request = Vec::new();
                let mut chunk = [0; 1024];
                while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                    match stream.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(read) => request.extend_from_slice(&chunk[..read]),
                    }
                }
                stream.write_all(reply).await.unwrap();
                tokio::time::sleep(hold).await;
            });
        }
    });
    Url::parse(&format!("http://127.0.0.1:{port}/?token=SENTINEL")).unwrap()
}

/// The error of each read helper for a response from `url`.
async fn read_errors(client: &HttpClient, url: &Url) -> [HttpError; 3] {
    let respond = || async { get(client, url.clone()).await.unwrap() };
    [
        read_bytes(respond().await).await.unwrap_err(),
        read_text(respond().await).await.unwrap_err(),
        read_json::<u32>(respond().await).await.unwrap_err(),
    ]
}

fn assert_names_only_the_redacted_url(error: &HttpError) {
    let message = error.to_string();
    assert!(message.contains("token=[REDACTED]"), "{message}");
    assert!(!message.contains("SENTINEL"), "{message}");
    let debug = format!("{error:?}");
    assert!(!debug.contains("SENTINEL"), "{debug}");
}

#[tokio::test]
async fn the_read_helpers_return_the_body() {
    let (server, client) = mock_server().await.unwrap();
    mount(
        &server,
        "/",
        ResponseTemplate::new(200).set_body_string("[1,2]"),
    )
    .await;
    let respond = || async { get(&client, url(&server, "/")).await.unwrap() };

    assert_eq!(read_bytes(respond().await).await.unwrap(), b"[1,2]");
    assert_eq!(read_text(respond().await).await.unwrap(), "[1,2]");
    assert_eq!(
        read_json::<Vec<u32>>(respond().await).await.unwrap(),
        [1, 2]
    );
}

#[tokio::test]
async fn a_body_that_does_not_decode_is_permanent_and_never_quoted() {
    // A decoder's message quotes the value it did not expect, which in a token response is a token.
    let reply = b"HTTP/1.1 200 OK\r\ncontent-length: 15\r\n\r\n\"SENTINEL-BODY\"";
    let url = raw_server(reply, Duration::ZERO).await;
    let client = test_client().unwrap();

    let response = get(&client, url).await.unwrap();
    let error = read_json::<u32>(response).await.unwrap_err();

    assert!(
        matches!(
            error,
            HttpError::Decode {
                line: 1,
                column: 15,
                ..
            }
        ),
        "{error:?}"
    );
    assert!(std::error::Error::source(&error).is_none(), "{error:?}");
    assert_eq!(error.class(), ErrorClass::Permanent);
    assert_names_only_the_redacted_url(&error);
}

#[tokio::test]
async fn a_body_over_the_limit_is_permanent_and_never_quoted() {
    let (server, client) = mock_server().await.unwrap();
    let body = vec![b'x'; MAX_BODY_BYTES + 1];
    mount(
        &server,
        "/",
        ResponseTemplate::new(200).set_body_raw(body, "application/json"),
    )
    .await;

    let response = get(&client, url(&server, "/?token=SENTINEL"))
        .await
        .unwrap();
    let error = read_json::<u32>(response).await.unwrap_err();

    assert!(
        matches!(error, HttpError::TooLarge { limit, .. } if limit == MAX_BODY_BYTES),
        "{error:?}"
    );
    assert_eq!(error.class(), ErrorClass::Permanent);
    assert!(std::error::Error::source(&error).is_none(), "{error:?}");
    assert_names_only_the_redacted_url(&error);
}

#[tokio::test]
async fn read_text_shares_the_body_limit() {
    let (server, client) = mock_server().await.unwrap();
    let body = vec![b'x'; MAX_BODY_BYTES + 1];
    mount(
        &server,
        "/",
        ResponseTemplate::new(200).set_body_raw(body, "text/plain"),
    )
    .await;

    let response = get(&client, url(&server, "/?token=SENTINEL"))
        .await
        .unwrap();
    let error = read_text(response).await.unwrap_err();

    assert!(
        matches!(error, HttpError::TooLarge { limit, .. } if limit == MAX_BODY_BYTES),
        "{error:?}"
    );
    assert_eq!(error.class(), ErrorClass::Permanent);
    assert_names_only_the_redacted_url(&error);
}

#[tokio::test]
async fn read_text_honors_the_content_type_charset() {
    let (server, client) = mock_server().await.unwrap();
    mount(
        &server,
        "/",
        ResponseTemplate::new(200).set_body_raw(b"caf\xe9", "text/plain; charset=iso-8859-1"),
    )
    .await;

    let text = read_text(get(&client, url(&server, "/")).await.unwrap())
        .await
        .unwrap();

    assert_eq!(text, "café");
}

#[tokio::test]
async fn a_chunked_body_over_the_limit_is_refused() {
    let payload = vec![b'x'; MAX_BODY_BYTES + 1];
    let mut reply = format!(
        "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n{:x}\r\n",
        payload.len()
    )
    .into_bytes();
    reply.extend_from_slice(&payload);
    reply.extend_from_slice(b"\r\n0\r\n\r\n");
    let reply: &'static [u8] = Box::leak(reply.into_boxed_slice());
    let url = raw_server(reply, Duration::ZERO).await;
    let client = test_client().unwrap();

    let error = read_bytes(get(&client, url).await.unwrap())
        .await
        .unwrap_err();

    assert!(
        matches!(error, HttpError::TooLarge { limit, .. } if limit == MAX_BODY_BYTES),
        "{error:?}"
    );
    assert_eq!(error.class(), ErrorClass::Permanent);
    assert_names_only_the_redacted_url(&error);
}

#[tokio::test]
async fn a_body_cut_short_is_transient() {
    let reply = b"HTTP/1.1 200 OK\r\ncontent-length: 10\r\n\r\n12";
    let url = raw_server(reply, Duration::ZERO).await;

    for error in read_errors(&test_client().unwrap(), &url).await {
        assert!(matches!(error, HttpError::Request { .. }), "{error:?}");
        assert_eq!(error.class(), ErrorClass::Transient, "{error:?}");
        assert_names_only_the_redacted_url(&error);
    }
}

#[tokio::test]
async fn a_body_that_stalls_times_out() {
    let reply = b"HTTP/1.1 200 OK\r\ncontent-length: 10\r\n\r\n12";
    let url = raw_server(reply, Duration::from_secs(5)).await;
    let mut options = test_options();
    options.request_timeout = Duration::from_millis(500);
    let client = HttpClient::new(&options).unwrap();

    for error in read_errors(&client, &url).await {
        assert!(matches!(error, HttpError::Timeout { .. }), "{error:?}");
        assert_eq!(error.class(), ErrorClass::Transient);
        assert_names_only_the_redacted_url(&error);
    }
}

#[tokio::test]
async fn a_connection_closed_without_a_response_is_a_transient_request_error() {
    let url = raw_server(b"", Duration::ZERO).await;

    let error = get(&test_client().unwrap(), url).await.unwrap_err();

    assert!(matches!(error, HttpError::Request { .. }), "{error:?}");
    assert_eq!(error.class(), ErrorClass::Transient);
    assert_names_only_the_redacted_url(&error);
}

#[tokio::test]
async fn credentials_never_reach_the_logs() {
    bridge_log_records();
    let (logs, _guard) = capture_logs();
    let (server, client) = mock_server().await.unwrap();
    mount(&server, "/", ResponseTemplate::new(200)).await;

    let request = client
        .request(Method::GET, url(&server, "/?token=SENTINEL-C"))
        .header("authorization", "Bearer SENTINEL-A")
        .header("x-api-key", "SENTINEL-B");
    client.send(request).await.unwrap();

    let output = logs.text();
    assert!(output.contains("http.request"), "{output}");
    // A record of `log`.
    assert!(output.contains("reqwest::connect"), "{output}");
    for line in output.lines().filter(|line| line.contains("http.request{")) {
        assert_eq!(line.matches("attempt=").count(), 1, "{line}");
    }
    assert!(output.contains("token=[REDACTED]"), "{output}");
    assert!(!output.contains("SENTINEL"), "{output}");
}

#[tokio::test]
async fn retries_a_transient_status_then_succeeds() {
    bridge_log_records();
    let (logs, _guard) = capture_logs();
    let (server, client) = mock_server().await.unwrap();
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .mount(&server)
        .await;
    mount(&server, "/", ResponseTemplate::new(200)).await;

    let response = get_with_retry(&client, url(&server, "/")).await.unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 3);
    let id = &requests[0].headers["x-request-id"];
    for request in &requests {
        assert_eq!(&request.headers["x-request-id"], id);
    }
    let output = logs.text();
    let retries: Vec<_> = output
        .lines()
        .filter(|line| line.contains("WARN") && line.contains("retrying"))
        .collect();
    assert_eq!(retries.len(), 2, "{output}");
    for (line, attempt) in retries.iter().zip(1..) {
        assert!(line.contains("http.request{"), "{line}");
        assert!(line.contains("status=503"), "{line}");
        assert!(line.contains("delay="), "{line}");
        assert!(
            line.contains(&format!("retrying attempt={attempt}")),
            "{line}"
        );
    }
    let last = output
        .lines()
        .rfind(|line| line.contains("http.request{"))
        .unwrap();
    assert!(last.contains("attempt=3"), "{last}");
}

#[tokio::test]
async fn returns_the_last_response_when_attempts_run_out() {
    let (server, client) = mock_server().await.unwrap();
    mount(&server, "/", ResponseTemplate::new(500)).await;

    let response = get_with_retry(&client, url(&server, "/")).await.unwrap();

    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(request_count(&server).await, 3);
}

#[tokio::test]
async fn does_not_retry_a_permanent_status() {
    let (server, client) = mock_server().await.unwrap();
    mount(&server, "/", ResponseTemplate::new(404)).await;

    let response = get_with_retry(&client, url(&server, "/")).await.unwrap();

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(request_count(&server).await, 1);
}

#[tokio::test]
async fn honors_retry_after_on_429() {
    let (server, client) = mock_server().await.unwrap();
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "1"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    mount(&server, "/", ResponseTemplate::new(200)).await;
    let started = Instant::now();

    let response = get_with_retry(&client, url(&server, "/")).await.unwrap();

    assert!(started.elapsed() >= Duration::from_secs(1));
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(request_count(&server).await, 2);
}

#[tokio::test]
async fn retry_gives_up_when_retry_after_exceeds_max_delay() {
    let tomorrow = SystemTime::now() + Duration::from_hours(24);
    for retry_after in ["3600".to_owned(), httpdate::fmt_http_date(tomorrow)] {
        let (server, client) = mock_server().await.unwrap();
        let busy = ResponseTemplate::new(429).insert_header("retry-after", retry_after.as_str());
        mount(&server, "/", busy).await;
        let started = Instant::now();

        let response = get_with_retry(&client, url(&server, "/")).await.unwrap();

        assert!(started.elapsed() < Duration::from_secs(1), "{retry_after}");
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(request_count(&server).await, 1, "{retry_after}");
    }
}

#[tokio::test]
async fn retries_connection_errors_then_reports_them() {
    // The request's span is a `debug` one, so the warnings carry what identifies the request.
    bridge_log_records();
    let (logs, _guard) = capture_logs_at(tracing::Level::INFO);
    let (client, mut url) = refused();
    url.set_query(Some("token=SENTINEL"));

    let error = get_with_retry(&client, url.clone()).await.unwrap_err();

    assert!(matches!(error, HttpError::Connect { .. }), "{error:?}");
    let output = logs.text();
    let retries: Vec<_> = output
        .lines()
        .filter(|line| line.contains("WARN") && line.contains("retrying"))
        .collect();
    assert_eq!(retries.len(), 2, "{output}");
    let named = format!("url={}", redact_url(&url));
    for line in retries {
        assert!(line.contains("class=Transient"), "{line}");
        assert!(line.contains(&named), "{line}");
        assert!(line.contains("request_id="), "{line}");
    }
    assert!(!output.contains("SENTINEL"), "{output}");
}

#[tokio::test]
async fn a_retry_warning_names_the_request_when_its_span_is_filtered_out() {
    bridge_log_records();
    let (logs, _guard) = capture_logs_at(tracing::Level::INFO);
    let (server, client) = mock_server().await.unwrap();
    mount(&server, "/", ResponseTemplate::new(503)).await;

    get_with_retry(&client, url(&server, "/?token=SENTINEL"))
        .await
        .unwrap();

    let requests = server.received_requests().await.unwrap();
    let id = requests[0].headers["x-request-id"].to_str().unwrap();
    let named = format!("url={}/?token=[REDACTED] request_id={id}", server.uri());
    let output = logs.text();
    assert!(!output.contains("http.request"), "{output}");
    assert_eq!(output.matches(&named).count(), 2, "{output}");
    assert!(!output.contains("SENTINEL"), "{output}");
}

#[tokio::test]
async fn refuses_to_retry_a_non_idempotent_method() {
    let (server, client) = mock_server().await.unwrap();
    for refused in [Method::POST, Method::PATCH] {
        let request = client.request(refused.clone(), url(&server, "/"));

        let error = client
            .send_with_retry(request, &quick_policy())
            .await
            .unwrap_err();

        assert!(
            matches!(&error, HttpError::RetryNotAllowed { method } if *method == refused),
            "{error:?}"
        );
    }
    assert_eq!(request_count(&server).await, 0);
}

#[tokio::test]
async fn a_body_that_cannot_be_cloned_is_sent_once() {
    let (server, client) = mock_server().await.unwrap();
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let request = client
        .request(Method::PUT, url(&server, "/"))
        .body(Body::wrap("streamed".to_owned()));

    let response = client
        .send_with_retry(request, &quick_policy())
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].body, b"streamed");
}

#[tokio::test]
async fn zero_max_attempts_sends_once() {
    let (server, client) = mock_server().await.unwrap();
    mount(&server, "/", ResponseTemplate::new(503)).await;
    let request = client.request(Method::GET, url(&server, "/"));
    let policy = RetryPolicy {
        max_attempts: 0,
        ..quick_policy()
    };

    let response = client.send_with_retry(request, &policy).await.unwrap();

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(request_count(&server).await, 1);
}

#[tokio::test]
async fn body_limit_variants_accept_larger_and_reject_smaller_caps() {
    let (server, client) = mock_server().await.unwrap();
    let big = vec![b'x'; 3 * 512 * 1024];
    mount(
        &server,
        "/big",
        ResponseTemplate::new(200).set_body_raw(big.clone(), "application/octet-stream"),
    )
    .await;
    let response = get(&client, url(&server, "/big")).await.unwrap();
    let error = read_bytes(response).await.unwrap_err();
    assert!(
        matches!(error, HttpError::TooLarge { limit, .. } if limit == MAX_BODY_BYTES),
        "{error:?}"
    );
    let response = get(&client, url(&server, "/big")).await.unwrap();
    let body = read_bytes_limit(response, 2 * 1024 * 1024).await.unwrap();
    assert_eq!(body.len(), big.len());

    let text = "x".repeat(100);
    mount(
        &server,
        "/text",
        ResponseTemplate::new(200).set_body_string(text.clone()),
    )
    .await;
    let response = get(&client, url(&server, "/text?token=SENTINEL"))
        .await
        .unwrap();
    let error = read_text_limit(response, 50).await.unwrap_err();
    assert!(
        matches!(error, HttpError::TooLarge { limit: 50, .. }),
        "{error:?}"
    );
    assert_eq!(error.class(), ErrorClass::Permanent);
    assert_names_only_the_redacted_url(&error);

    let json = serde_json::json!({ "value": "y".repeat(91) }).to_string();
    assert!(json.len() > 50);
    mount(
        &server,
        "/json",
        ResponseTemplate::new(200).set_body_raw(json, "application/json"),
    )
    .await;
    let response = get(&client, url(&server, "/json?token=SENTINEL"))
        .await
        .unwrap();
    let error = read_json_limit::<serde_json::Value>(response, 50)
        .await
        .unwrap_err();
    assert!(
        matches!(error, HttpError::TooLarge { limit: 50, .. }),
        "{error:?}"
    );
    assert_eq!(error.class(), ErrorClass::Permanent);
    assert_names_only_the_redacted_url(&error);
}

#[tokio::test]
async fn a_huge_request_timeout_is_no_limit() {
    let server = MockServer::start().await;
    mount(&server, "/", ResponseTemplate::new(200)).await;
    let mut options = test_options();
    options.request_timeout = Duration::MAX;
    let client = HttpClient::new(&options).unwrap();
    let response = get(&client, url(&server, "/")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = get_with_retry(&client, url(&server, "/")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}
