//! TLS against a local server whose certificate a test CA signed.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose,
};
use rustls::ServerConfig;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use crate::tls::crypto_provider;
use crate::{
    BuildError, ErrorClass, HttpClient, HttpError, HttpOptions, Method, RootSource, StatusCode,
    Url, read_text,
};

const RESPONSE: &[u8] = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok";
const DAY: Duration = Duration::from_hours(24);

struct TestServer {
    url: Url,
    ca_file: PathBuf,
    /// Holds `ca_file` until the test ends.
    _dir: TempDir,
}

/// Parameters named `common_name`, valid from one day ago to 30 days ahead: macOS's verifier
/// refuses a server certificate valid for more than 825 days, and `rcgen`'s default is longer.
fn params(common_name: &str, subject_alt_names: &[&str]) -> CertificateParams {
    let names: Vec<String> = subject_alt_names.iter().map(ToString::to_string).collect();
    let mut params = CertificateParams::new(names).unwrap();
    params
        .distinguished_name
        .push(DnType::CommonName, common_name);
    params.not_before = (SystemTime::now() - DAY).into();
    params.not_after = (SystemTime::now() + 30 * DAY).into();
    params
}

/// Serves `localhost` over TLS with a leaf certificate signed by a fresh CA.
async fn serve_tls() -> TestServer {
    let mut ca_params = params("axon test CA", &[]);
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let ca = CertifiedIssuer::self_signed(ca_params, KeyPair::generate().unwrap()).unwrap();

    let mut leaf_params = params("localhost", &["localhost", "127.0.0.1"]);
    leaf_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let leaf_key = KeyPair::generate().unwrap();
    let leaf = leaf_params.signed_by(&leaf_key, &ca).unwrap();

    let dir = TempDir::new().unwrap();
    let ca_file = dir.path().join("ca.pem");
    std::fs::write(&ca_file, ca.pem()).unwrap();

    let config = ServerConfig::builder_with_provider(crypto_provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![leaf.der().clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der())),
        )
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                // A client that refuses the certificate ends the handshake here.
                let Ok(mut tls) = acceptor.accept(stream).await else {
                    return;
                };
                let mut request = Vec::new();
                let mut chunk = [0; 1024];
                while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                    match tls.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(read) => request.extend_from_slice(&chunk[..read]),
                    }
                }
                tls.write_all(RESPONSE).await.unwrap();
                // The client has the whole body by now and may already have closed.
                let _ = tls.shutdown().await;
            });
        }
    });

    TestServer {
        url: Url::parse(&format!("https://localhost:{port}/")).unwrap(),
        ca_file,
        _dir: dir,
    }
}

fn options(roots: RootSource, extra_ca_files: Vec<PathBuf>) -> HttpOptions {
    HttpOptions {
        extra_ca_files,
        ..HttpOptions::new(roots, "axon-test")
    }
}

async fn assert_reaches_a_server_signed_by_the_extra_ca(roots: RootSource) {
    let server = serve_tls().await;
    let client = HttpClient::new(&options(roots, vec![server.ca_file.clone()])).unwrap();
    let request = client.request(Method::GET, server.url.clone());
    let response = client.send(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(read_text(response).await.unwrap(), "ok");
}

#[tokio::test]
async fn native_roots_with_extra_ca_reach_a_server_it_signed() {
    assert_reaches_a_server_signed_by_the_extra_ca(RootSource::Native).await;
}

#[tokio::test]
async fn platform_roots_with_extra_ca_reach_a_server_it_signed() {
    assert_reaches_a_server_signed_by_the_extra_ca(RootSource::Platform).await;
}

#[tokio::test]
async fn empty_roots_with_extra_ca_reach_a_server_it_signed() {
    assert_reaches_a_server_signed_by_the_extra_ca(RootSource::Empty).await;
}

/// The client of a probe that only speaks plain `http` reads no platform store, so it builds where
/// there is none, and it reaches a plain `http` server all the same.
#[tokio::test]
async fn plain_http_only_reaches_a_plain_http_server() {
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_string("ok"))
        .mount(&server)
        .await;
    let options = HttpOptions::new(RootSource::Native, "axon-test").plain_http_only();
    let client = HttpClient::new(&options).unwrap();

    let url = Url::parse(&server.uri()).unwrap();
    let response = client.send(client.request(Method::GET, url)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn server_signed_by_an_unknown_ca_is_refused() {
    let server = serve_tls().await;
    for roots in [RootSource::Native, RootSource::Platform, RootSource::Empty] {
        let client = HttpClient::new(&options(roots, Vec::new())).unwrap();
        let request = client.request(Method::GET, server.url.clone());
        let error = client.send(request).await.unwrap_err();
        assert!(
            matches!(error, HttpError::Connect { .. }),
            "{roots:?}: {error:?}"
        );
        // Sending again meets the same certificate.
        assert_eq!(error.class(), ErrorClass::Permanent, "{roots:?}: {error:?}");
        // The certificate is what failed, not the connection to the server.
        assert!(
            format!("{error:?}").contains("InvalidCertificate"),
            "{roots:?}: {error:?}"
        );
    }
}

#[test]
fn missing_extra_ca_file_names_its_path() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("missing.pem");
    let error = HttpClient::new(&options(RootSource::Native, vec![path.clone()])).unwrap_err();
    assert!(matches!(error, BuildError::CaFile { .. }), "{error:?}");
    assert!(
        error.to_string().contains(&path.display().to_string()),
        "{error}"
    );
}

#[test]
fn an_extra_ca_certificate_with_bad_der_names_its_path() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("bad-der.pem");
    // A well-formed PEM block around the bytes of `hello`.
    let pem = "-----BEGIN CERTIFICATE-----\naGVsbG8=\n-----END CERTIFICATE-----\n";
    std::fs::write(&path, pem).unwrap();
    for roots in [RootSource::Native, RootSource::Platform, RootSource::Empty] {
        let error = HttpClient::new(&options(roots, vec![path.clone()])).unwrap_err();
        assert!(
            matches!(&error, BuildError::CaFile { path: named, .. } if *named == path),
            "{roots:?}: {error:?}"
        );
    }
}

#[test]
fn extra_ca_file_without_a_certificate_is_refused() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("not-a-certificate.pem");
    std::fs::write(&path, "not a certificate").unwrap();
    let error = HttpClient::new(&options(RootSource::Native, vec![path])).unwrap_err();
    assert!(matches!(error, BuildError::CaFileEmpty { .. }), "{error:?}");
}

#[test]
fn the_provider_offers_post_quantum_key_exchange() {
    let offered = crypto_provider()
        .kx_groups
        .iter()
        .any(|group| group.name() == rustls::NamedGroup::X25519MLKEM768);
    assert!(offered, "X25519MLKEM768 is not offered");
}
