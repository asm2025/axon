//! The HTTP listeners: a bound socket served by `axum-server`, with TLS when `server.tls` asks.

use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use axon_config::TlsSettings;
use axum::Router;
use axum_server::tls_rustls::RustlsConfig;
use axum_server::{Control, Handle};
use rustls::ServerConfig;
use rustls::crypto::aws_lc_rs;
use rustls_pki_types::pem::PemObject as _;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinError;
use tokio_util::sync::CancellationToken;
use tracing::error;

use crate::task::Task;

/// How long a client has to send the headers of a request, and the first request of a connection.
const REQUEST_HEAD_TIMEOUT: Duration = Duration::from_secs(30);

/// The largest HTTP/2 header list accepted, in bytes: the size of the body limit of `/api/v1`.
/// (HTTP/1 headers stay under hyper's default read buffer of 8 KiB + 4,096 × 100 bytes.)
const MAX_HTTP2_HEADER_LIST_BYTES: u32 = 65_536;

/// The `rustls` configuration of `server.tls`: the `aws-lc-rs` provider (no process-wide one is
/// installed), TLS 1.2 and 1.3, ALPN `h2` and `http/1.1`.
///
/// # Errors
///
/// When a path is not set, a file cannot be read or holds no certificate or key, or the key does
/// not fit the certificate. The messages name the path, never the content.
pub(crate) fn tls_config(tls: &TlsSettings) -> anyhow::Result<RustlsConfig> {
    let cert_path = tls
        .cert_path
        .as_ref()
        .context("server.tls.cert_path is not set")?
        .resolved();
    let key_path = tls
        .key_path
        .as_ref()
        .context("server.tls.key_path is not set")?
        .resolved();
    let certificates = CertificateDer::pem_file_iter(&cert_path)
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .with_context(|| format!("cannot read the certificate {}", cert_path.display()))?;
    if certificates.is_empty() {
        anyhow::bail!("{} holds no PEM certificate", cert_path.display());
    }
    let key = PrivateKeyDer::from_pem_file(&key_path)
        .with_context(|| format!("cannot read the private key {}", key_path.display()))?;
    let mut config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .context("cannot set up TLS")?
        .with_no_client_auth()
        .with_single_cert(certificates, key)
        .with_context(|| {
            format!(
                "the private key {} does not fit the certificate {}",
                key_path.display(),
                cert_path.display()
            )
        })?;
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(RustlsConfig::from_config(Arc::new(config)))
}

/// Where a listener reports that it ended before the shutdown, so that the process can end instead
/// of running on without it.
pub(crate) type Failures = UnboundedSender<anyhow::Error>;

/// What every listener of one server shares: how it is told to stop, and where it reports an end
/// that nobody asked for.
pub(crate) struct Lifecycle {
    /// Canceled when the shutdown begins. It also stops the worker loops from claiming.
    pub(crate) stop: CancellationToken,
    /// Stops the HTTP listeners.
    pub(crate) control: Control,
    /// Where a listener reports that it ended while `stop` was not canceled.
    pub(crate) failures: Failures,
}

impl Lifecycle {
    /// A lifecycle that nothing has stopped, and the receiver of its failures.
    pub(crate) fn new() -> (Self, UnboundedReceiver<anyhow::Error>) {
        let (failures, heard) = unbounded_channel();
        let lifecycle = Self {
            stop: CancellationToken::new(),
            control: Control::new(),
            failures,
        };
        (lifecycle, heard)
    }
}

/// What a listener's task does when `serve` has ended, however it did: while `stop` is not
/// canceled, nothing asked the listener to end, so that is a failure whether it returned an error
/// (`axum-server` does not for an accept error, which it retries), returned `Ok`, or panicked, and
/// it is logged and reported to `failures`. After the shutdown has begun the end is the plan.
fn finished(
    name: &'static str,
    outcome: Result<std::io::Result<()>, JoinError>,
    stop: &CancellationToken,
    failures: &Failures,
) {
    let error = match outcome {
        Ok(Ok(())) if stop.is_cancelled() => return,
        Ok(Ok(())) => anyhow::anyhow!("the {name} listener ended before the shutdown"),
        Ok(Err(error)) => anyhow::Error::new(error).context(format!("the {name} listener failed")),
        // A panic of the serving task, or its abort. The payload is not read: it is not ours to log.
        Err(error) if error.is_panic() => anyhow::anyhow!("the {name} listener panicked"),
        Err(_) => anyhow::anyhow!("the {name} listener was aborted"),
    };
    error!(listener = name, error = %format!("{error:#}"), "the listener stopped");
    // The receiver is gone once the server is being dropped, and then nobody waits.
    failures.send(error).ok();
}

/// Serves on its own task and reports how that task ended, a panic included, to `failures`. The
/// task is aborted when the returned one is, as [`Task`] says.
fn watched<F>(
    name: &'static str,
    serving: F,
    stop: &CancellationToken,
    failures: &Failures,
) -> Task<()>
where
    F: Future<Output = std::io::Result<()>> + Send + 'static,
{
    let (stop, failures) = (stop.clone(), failures.clone());
    Task::spawn(async move {
        let mut serving = Task::spawn(serving);
        let outcome = (&mut serving.0).await;
        finished(name, outcome, &stop, &failures);
    })
}

/// A listener that is serving.
pub(crate) struct Listener {
    /// The address it is bound to (the port that was asked for, or the one the system chose).
    pub(crate) addr: SocketAddr,
    pub(crate) task: Task<()>,
}

impl Listener {
    /// Binds `bind` at once, so that a port in use fails the boot, and serves `router` on it from a
    /// task: with TLS when `tls` is given. Every connection carries its peer address
    /// (`ConnectInfo<SocketAddr>`), which the client IP and the rate limits read. The `control` of
    /// `lifecycle` stops this listener with the others that share it. A listener that ends while
    /// its `stop` is not canceled, whatever the cause, reports it to its `failures`.
    ///
    /// # Errors
    ///
    /// When the address cannot be bound.
    pub(crate) fn serve(
        name: &'static str,
        router: Router,
        bind: SocketAddr,
        tls: Option<RustlsConfig>,
        lifecycle: &Lifecycle,
    ) -> anyhow::Result<Self> {
        Self::serve_with(name, router, bind, tls, lifecycle, REQUEST_HEAD_TIMEOUT)
    }

    /// [`Listener::serve`] with `head_timeout` for the headers of a request; a test names a short one
    /// instead of waiting [`REQUEST_HEAD_TIMEOUT`].
    fn serve_with(
        name: &'static str,
        router: Router,
        bind: SocketAddr,
        tls: Option<RustlsConfig>,
        lifecycle: &Lifecycle,
        head_timeout: Duration,
    ) -> anyhow::Result<Self> {
        let Lifecycle {
            stop,
            control,
            failures,
        } = lifecycle;
        let socket = TcpListener::bind(bind)
            .with_context(|| format!("cannot listen on {bind} for the {name}"))?;
        let addr = socket
            .local_addr()
            .context("cannot read the bound address")?;
        let handle = Handle::<SocketAddr>::with_control(control.clone());
        let service = router.into_make_service_with_connect_info::<SocketAddr>();
        let task = if let Some(config) = tls {
            let server = axum_server::from_tcp_rustls(socket, config)
                .with_context(|| format!("cannot serve the {name} over TLS"))?
                .handle(handle);
            let server = harden(server, head_timeout);
            watched(name, server.serve(service), stop, failures)
        } else {
            let server = axum_server::from_tcp(socket)
                .with_context(|| format!("cannot serve the {name}"))?
                .handle(handle);
            let server = harden(server, head_timeout);
            watched(name, server.serve(service), stop, failures)
        };
        Ok(Self { addr, task })
    }
}

/// Bounds what a connection can send before a handler runs: how long a client may take to send the
/// request head, and the size of an HTTP/2 header list. `axum-server` disables hyper's 30-second
/// header read timeout by default, and h2 allows 16 MiB of header list by default.
fn harden<A: axum_server::Address, Acc>(
    mut server: axum_server::Server<A, Acc>,
    head_timeout: Duration,
) -> axum_server::Server<A, Acc> {
    server
        .http_builder()
        .http1()
        .header_read_timeout(Some(head_timeout));
    server
        .http_builder()
        .http2()
        .max_header_list_size(MAX_HTTP2_HEADER_LIST_BYTES);
    server.first_request_timeout(Some(head_timeout))
}

#[cfg(test)]
mod tests {
    use std::io::{self, Read as _, Write as _};
    use std::net::TcpStream;
    use std::time::Duration;

    use axum::routing::get;
    use serde_json::json;
    use tokio::sync::mpsc::unbounded_channel;
    use tokio::task::JoinHandle;

    use super::*;

    #[tokio::test]
    async fn slow_request_headers_are_closed_after_the_head_timeout() {
        let (lifecycle, _heard) = Lifecycle::new();
        let router = Router::new().route("/", get(|| async { "ok" }));
        let bind = SocketAddr::from(([127, 0, 0, 1], 0));
        let listener = Listener::serve_with(
            "API",
            router,
            bind,
            None,
            &lifecycle,
            Duration::from_millis(100),
        )
        .unwrap();
        let addr = listener.addr;

        let closed = tokio::task::spawn_blocking(move || {
            let mut stream = TcpStream::connect(addr).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            stream
                .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n")
                .unwrap();
            let mut buf = [0_u8; 64];
            match stream.read(&mut buf) {
                Ok(0) => true,
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::ConnectionReset
                            | io::ErrorKind::BrokenPipe
                            | io::ErrorKind::UnexpectedEof
                    ) =>
                {
                    true
                }
                _ => false,
            }
        })
        .await
        .unwrap();

        assert!(closed, "the server did not close a slow header read");
        lifecycle.stop.cancel();
        lifecycle.control.shutdown();
    }

    #[tokio::test]
    async fn an_idle_connection_is_closed_after_the_head_timeout() {
        let (lifecycle, _heard) = Lifecycle::new();
        let router = Router::new().route("/", get(|| async { "ok" }));
        let bind = SocketAddr::from(([127, 0, 0, 1], 0));
        let listener = Listener::serve_with(
            "API",
            router,
            bind,
            None,
            &lifecycle,
            Duration::from_millis(100),
        )
        .unwrap();
        let addr = listener.addr;

        let closed = tokio::task::spawn_blocking(move || {
            let mut stream = TcpStream::connect(addr).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut buf = [0_u8; 1];
            match stream.read(&mut buf) {
                Ok(0) => true,
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::ConnectionReset
                            | io::ErrorKind::BrokenPipe
                            | io::ErrorKind::UnexpectedEof
                    ) =>
                {
                    true
                }
                _ => false,
            }
        })
        .await
        .unwrap();

        assert!(closed, "the server kept an idle connection open");
        lifecycle.stop.cancel();
        lifecycle.control.shutdown();
    }

    #[tokio::test]
    async fn oversized_http1_headers_are_refused() {
        let (lifecycle, _heard) = Lifecycle::new();
        let router = Router::new().route("/", get(|| async { "ok" }));
        let bind = SocketAddr::from(([127, 0, 0, 1], 0));
        let listener = Listener::serve_with(
            "API",
            router,
            bind,
            None,
            &lifecycle,
            Duration::from_secs(5),
        )
        .unwrap();
        let addr = listener.addr;

        // The server answers 431 and closes while the client is still writing, so the client reads
        // on its own thread: a write cut short by the close must not hide the answer.
        let (response, end) = tokio::task::spawn_blocking(move || {
            let mut stream = TcpStream::connect(addr).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut writer = stream.try_clone().unwrap();
            let sender = std::thread::spawn(move || {
                let mut request = b"GET / HTTP/1.1\r\nHost: localhost\r\nX-Big: ".to_vec();
                request.extend(std::iter::repeat_n(b'a', 512 * 1024));
                request.extend_from_slice(b"\r\n\r\n");
                // The server may close before the whole request is written.
                let _ = writer.write_all(&request);
            });
            let mut response = Vec::new();
            let end = stream
                .read_to_end(&mut response)
                .map_err(|error| error.kind());
            sender.join().unwrap();
            (String::from_utf8_lossy(&response).into_owned(), end)
        })
        .await
        .unwrap();

        assert!(
            !matches!(
                end,
                Err(io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock)
            ),
            "the server neither answered nor closed: {response:?}"
        );
        assert!(
            response.starts_with("HTTP/1.1 431"),
            "an oversized header was not refused with 431: {response:?} ({end:?})"
        );
        lifecycle.stop.cancel();
        lifecycle.control.shutdown();
    }

    #[test]
    fn tls_config_uses_aws_lc_rs_and_tls_12_and_13() {
        let dir = tempfile::tempdir().unwrap();
        let generated = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
        let cert_path = dir.path().join("cert.pem");
        let key_path = dir.path().join("key.pem");
        std::fs::write(&cert_path, generated.cert.pem()).unwrap();
        std::fs::write(&key_path, generated.signing_key.serialize_pem()).unwrap();
        let tls: TlsSettings = serde_json::from_value(json!({
            "enabled": true,
            "cert_path": [null, cert_path.to_str().unwrap()],
            "key_path": [null, key_path.to_str().unwrap()],
        }))
        .unwrap();

        let config = tls_config(&tls).unwrap();
        let inner = config.get_inner();

        let used: Vec<_> = inner
            .crypto_provider()
            .cipher_suites
            .iter()
            .map(rustls::SupportedCipherSuite::suite)
            .collect();
        let expected: Vec<_> = aws_lc_rs::default_provider()
            .cipher_suites
            .iter()
            .map(rustls::SupportedCipherSuite::suite)
            .collect();
        assert_eq!(used, expected);
        assert_eq!(inner.alpn_protocols, [b"h2".to_vec(), b"http/1.1".to_vec()]);
        let printed = format!("{inner:?}");
        assert!(printed.contains("TLSv1_3"), "{printed}");
        assert!(printed.contains("TLSv1_2"), "{printed}");
    }

    async fn ended(handle: JoinHandle<io::Result<()>>) -> Result<io::Result<()>, JoinError> {
        handle.await
    }

    #[tokio::test]
    async fn an_end_before_the_shutdown_is_a_failure_whatever_the_cause() {
        let (failures, mut heard) = unbounded_channel();
        let running = CancellationToken::new();

        let refused = io::Error::new(io::ErrorKind::ConnectionAborted, "accept failed");
        finished("API", Ok(Err(refused)), &running, &failures);
        let error = heard.try_recv().unwrap();
        assert_eq!(error.to_string(), "the API listener failed");
        assert!(format!("{error:#}").contains("accept failed"), "{error:#}");

        finished("API", Ok(Ok(())), &running, &failures);
        let error = heard.try_recv().unwrap();
        assert_eq!(
            error.to_string(),
            "the API listener ended before the shutdown"
        );

        let panicked = ended(tokio::spawn(async {
            std::panic::resume_unwind(Box::new("payload that is not logged"))
        }))
        .await;
        finished("worker", panicked, &running, &failures);
        let error = heard.try_recv().unwrap();
        assert_eq!(error.to_string(), "the worker listener panicked");
        assert!(!format!("{error:#}").contains("payload"), "{error:#}");

        let aborted = tokio::spawn(std::future::pending());
        aborted.abort();
        finished("worker", ended(aborted).await, &running, &failures);
        let error = heard.try_recv().unwrap();
        assert_eq!(error.to_string(), "the worker listener was aborted");
    }

    #[test]
    fn an_end_after_the_shutdown_began_is_not_a_failure() {
        let (failures, mut heard) = unbounded_channel();
        let stopped = CancellationToken::new();
        stopped.cancel();

        finished("API", Ok(Ok(())), &stopped, &failures);

        assert!(
            heard.try_recv().is_err(),
            "an end on purpose is not a failure"
        );
    }

    /// A real listener that stops without the shutdown, which stands for the task ending on its own.
    #[tokio::test]
    async fn a_real_listener_that_ends_early_is_reported_and_one_that_is_stopped_is_not() {
        let (lifecycle, mut heard) = Lifecycle::new();
        let router = Router::new().route("/", get(|| async { "ok" }));
        let bind = SocketAddr::from(([127, 0, 0, 1], 0));

        let listener = Listener::serve("API", router.clone(), bind, None, &lifecycle).unwrap();
        lifecycle.control.shutdown();
        let error = tokio::time::timeout(Duration::from_secs(5), heard.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            error.to_string(),
            "the API listener ended before the shutdown"
        );
        drop(listener);

        // The same stop, after the shutdown was asked for: nothing is reported.
        let lifecycle = Lifecycle {
            control: Control::new(),
            ..lifecycle
        };
        let listener = Listener::serve("API", router, bind, None, &lifecycle).unwrap();
        lifecycle.stop.cancel();
        lifecycle.control.shutdown();
        let mut task = listener.task;
        tokio::time::timeout(Duration::from_secs(5), &mut task.0)
            .await
            .unwrap()
            .unwrap();
        assert!(
            heard.try_recv().is_err(),
            "a stopped listener is not a failure"
        );
    }
}
