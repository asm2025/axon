//! The HTTP listeners: a bound socket served by `axum-server`, with TLS when `server.tls` asks.

use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;

use anyhow::Context as _;
use axon_config::TlsSettings;
use axum::Router;
use axum_server::tls_rustls::RustlsConfig;
use axum_server::{Control, Handle};
use rustls::ServerConfig;
use rustls::crypto::aws_lc_rs;
use rustls_pki_types::pem::PemObject as _;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinHandle;
use tracing::error;

/// A spawned task that is aborted when this is dropped, so that a boot that fails halfway, or a
/// shutdown that gives up, leaves nothing running.
pub(crate) struct Task<T>(pub(crate) JoinHandle<T>);

impl<T> Task<T> {
    pub(crate) fn spawn<F>(future: F) -> Self
    where
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        Self(tokio::spawn(future))
    }
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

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
        .with_safe_default_protocol_versions()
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

/// Where a listener reports that it stopped serving because of an error, so that the process can
/// end instead of running on without it.
pub(crate) type Failures = UnboundedSender<anyhow::Error>;

/// What a listener's task does when `serve` returns: an error is logged and reported to `failures`.
/// A listener that is stopped on purpose returns `Ok`, which reports nothing.
fn finished(name: &'static str, outcome: std::io::Result<()>, failures: &Failures) {
    if let Err(error) = outcome {
        error!(listener = name, %error, "the listener failed");
        // The receiver is gone once the server is being dropped, and then nobody waits.
        failures
            .send(anyhow::Error::new(error).context(format!("the {name} listener failed")))
            .ok();
    }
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
    /// (`ConnectInfo<SocketAddr>`), which the client IP and the rate limits read. `control` stops
    /// this listener with the others that share it. A listener that fails after it started reports
    /// the error to `failures`.
    ///
    /// # Errors
    ///
    /// When the address cannot be bound.
    pub(crate) fn serve(
        name: &'static str,
        router: Router,
        bind: SocketAddr,
        tls: Option<RustlsConfig>,
        control: &Control,
        failures: &Failures,
    ) -> anyhow::Result<Self> {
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
            let failures = failures.clone();
            Task::spawn(async move {
                finished(name, server.serve(service).await, &failures);
            })
        } else {
            let server = axum_server::from_tcp(socket)
                .with_context(|| format!("cannot serve the {name}"))?
                .handle(handle);
            let failures = failures.clone();
            Task::spawn(async move {
                finished(name, server.serve(service).await, &failures);
            })
        };
        Ok(Self { addr, task })
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use tokio::sync::mpsc::unbounded_channel;

    use super::*;

    #[test]
    fn a_listener_that_fails_reports_it_and_one_that_ends_does_not() {
        let (failures, mut heard) = unbounded_channel();

        finished("API", Ok(()), &failures);
        assert!(heard.try_recv().is_err(), "a clean end is not a failure");

        let refused = io::Error::new(io::ErrorKind::ConnectionAborted, "accept failed");
        finished("API", Err(refused), &failures);
        let error = heard.try_recv().unwrap();
        assert_eq!(error.to_string(), "the API listener failed");
        assert!(format!("{error:#}").contains("accept failed"), "{error:#}");
    }
}
