//! The `rustls` configuration: the `aws-lc-rs` provider, the chosen roots and the extra CA files.

use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustls::crypto::CryptoProvider;
use rustls::{ClientConfig, RootCertStore};
use rustls_pki_types::CertificateDer;
use rustls_pki_types::pem::PemObject;
use rustls_platform_verifier::Verifier;
use tracing::warn;

use crate::{BuildError, HttpOptions, RootSource};

/// A certificate of an extra CA file, with that file's path for error messages.
type ExtraRoot<'a> = (&'a Path, CertificateDer<'static>);

/// The one TLS provider of the workspace. It offers post-quantum key exchange (`X25519MLKEM768`).
pub(crate) fn crypto_provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

/// A client configuration that trusts the roots of `options`, with no client certificate.
pub(crate) fn client_config(options: &HttpOptions) -> Result<ClientConfig, BuildError> {
    let provider = crypto_provider();
    let extra = extra_roots(&options.extra_ca_files)?;
    let builder = ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()?;
    let mut config = match options.roots {
        RootSource::Native => builder
            .with_root_certificates(native_roots(extra)?)
            .with_no_client_auth(),
        // Nothing is read from the machine: the store holds the extra CA files and no more, and may
        // be empty, which `NoRootCertificates` refuses for `Native` only.
        RootSource::Empty => builder
            .with_root_certificates(extra_store(extra)?)
            .with_no_client_auth(),
        RootSource::Platform => builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(platform_verifier(extra, provider)?))
            .with_no_client_auth(),
    };
    // A preconfigured backend keeps its own list: `reqwest` adds no protocol to it.
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(config)
}

fn ca_file_error(path: &Path, reason: &dyn Display) -> BuildError {
    BuildError::CaFile {
        path: path.to_path_buf(),
        reason: reason.to_string(),
    }
}

/// Every certificate of every file; a file without one, or with one that cannot be a trust anchor,
/// is an error.
fn extra_roots(files: &[PathBuf]) -> Result<Vec<ExtraRoot<'_>>, BuildError> {
    let mut roots = Vec::new();
    for path in files {
        let certificates = CertificateDer::pem_file_iter(path)
            .and_then(Iterator::collect::<Result<Vec<_>, _>>)
            .map_err(|error| ca_file_error(path, &error))?;
        if certificates.is_empty() {
            return Err(BuildError::CaFileEmpty { path: path.clone() });
        }
        // The platform verifier takes the certificates in one batch, so its error names no file.
        for certificate in &certificates {
            RootCertStore::empty()
                .add(certificate.clone())
                .map_err(|error| ca_file_error(path, &error))?;
        }
        roots.extend(
            certificates
                .into_iter()
                .map(|certificate| (path.as_path(), certificate)),
        );
    }
    Ok(roots)
}

/// A store of the extra certificates alone.
fn extra_store(extra: Vec<ExtraRoot<'_>>) -> Result<RootCertStore, BuildError> {
    let mut store = RootCertStore::empty();
    for (path, certificate) in extra {
        store
            .add(certificate)
            .map_err(|error| ca_file_error(path, &error))?;
    }
    Ok(store)
}

/// The platform store plus the extra certificates.
fn native_roots(extra: Vec<ExtraRoot<'_>>) -> Result<RootCertStore, BuildError> {
    let platform = rustls_native_certs::load_native_certs();
    for error in &platform.errors {
        warn!(%error, "cannot load part of the platform certificate store");
    }
    let mut store = RootCertStore::empty();
    let (_, ignored) = store.add_parsable_certificates(platform.certs);
    if ignored > 0 {
        warn!(ignored, "ignored unparsable platform certificates");
    }
    for (path, certificate) in extra {
        store
            .add(certificate)
            .map_err(|error| ca_file_error(path, &error))?;
    }
    if store.is_empty() {
        return Err(BuildError::NoRootCertificates);
    }
    Ok(store)
}

/// The operating system's verifier, which also trusts the extra certificates.
#[cfg(not(target_os = "android"))]
fn platform_verifier(
    extra: Vec<ExtraRoot<'_>>,
    provider: Arc<CryptoProvider>,
) -> Result<Verifier, BuildError> {
    let certificates = extra.into_iter().map(|(_, certificate)| certificate);
    Ok(Verifier::new_with_extra_roots(certificates, provider)?)
}

/// The operating system's verifier, which on Android takes no extra certificates.
#[cfg(target_os = "android")]
fn platform_verifier(
    extra: Vec<ExtraRoot<'_>>,
    provider: Arc<CryptoProvider>,
) -> Result<Verifier, BuildError> {
    match extra.into_iter().next() {
        Some((path, _)) => Err(ca_file_error(
            path,
            &"extra CA files are not supported on Android",
        )),
        None => Ok(Verifier::new(provider)?),
    }
}
