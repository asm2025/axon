//! Sending requests to local mock servers.

use std::io;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::testkit::{mock_server, test_client, test_options};
use crate::{
    ErrorClass, HttpClient, HttpError, Method, Response, StatusCode, Url, error_for_status,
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

/// What the subscriber of `credentials_never_reach_the_logs` writes.
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl io::Write for Logs {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// `set_default` covers this thread only, which the current-thread runtime runs everything on.
#[tokio::test]
async fn credentials_never_reach_the_logs() {
    // While only one scoped subscriber is registered, `tracing` takes a callsite's interest from the
    // thread that reaches it first, so a parallel test could switch it off. A second dispatcher makes
    // it ask every registered one.
    let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let (server, client) = mock_server().await.unwrap();
    mount(&server, "/", ResponseTemplate::new(200)).await;

    let request = client
        .request(Method::GET, url(&server, "/?token=SENTINEL-C"))
        .header("authorization", "Bearer SENTINEL-A")
        .header("x-api-key", "SENTINEL-B");
    client.send(request).await.unwrap();

    let output = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(output.contains("http.request"), "{output}");
    assert!(output.contains("token=[REDACTED]"), "{output}");
    assert!(!output.contains("SENTINEL"), "{output}");
}
