//! The rules the merged settings must meet. Every rule runs, so one start names every fault. A
//! message is fixed text and at most a path: it never repeats a value that could hold a secret.

use std::borrow::Cow;
use std::time::Duration;

use axon_http::redact_url;
use secrecy::ExposeSecret;
use url::Url;

use crate::{AuthMode, ConfigPath, Environment, LogFormat, Settings};

/// The shortest wait between two loads of the identity provider's keys; zero would not wait at all.
const MIN_JWKS_REFRESH_INTERVAL: Duration = Duration::from_mins(1);

/// The fewest connections the pool needs: the one the user-change listener holds for the life of
/// the process, one spare while it replaces a connection that went silent, and one for requests.
const MIN_MAX_CONNECTIONS: u32 = 3;

/// What is wrong: the key and the message.
pub(crate) type Fault = (Cow<'static, str>, String);

/// The faults of `settings` in `environment`. What is worth a warning goes into `warnings`.
pub(crate) fn validate(
    settings: &Settings,
    environment: Environment,
    warnings: &mut Vec<String>,
) -> Vec<Fault> {
    let mut faults = Vec::new();
    database(&settings.database.url, &mut faults);
    if settings.database.max_connections.get() < MIN_MAX_CONNECTIONS {
        faults.push(fault(
            "database.max_connections",
            "must be at least 3: the user-change listener holds one connection for good, \
             and requests need the rest",
        ));
    }
    http_urls(settings, &mut faults);
    gateway(settings, &mut faults);
    if settings.worker.secrets_rewrap.is_zero() {
        faults.push(fault("worker.secrets_rewrap", "must be greater than 0s"));
    }
    if settings.crypto.keys.is_empty() {
        faults.push(fault("crypto.keys", "at least one master key is required"));
    }
    match settings.auth.mode {
        AuthMode::Oidc => oidc(settings, environment, &mut faults),
        AuthMode::ApiKey => api_key(settings, &mut faults, warnings),
    }
    let bootstrap = &settings.auth.bootstrap;
    if bootstrap.admin_email.is_some() && bootstrap.admin_subject.is_some() {
        faults.push(fault(
            "auth.bootstrap.admin_subject",
            "admin_email and admin_subject are mutually exclusive",
        ));
    }
    if !environment.is_development() {
        deployed(settings, &mut faults);
    }
    files(settings, environment, &mut faults);
    cors(&settings.server.cors.allowed_origins, &mut faults);
    // Several entries of one list can have the same fault.
    faults.dedup();
    faults
}

fn fault(key: impl Into<Cow<'static, str>>, message: impl Into<String>) -> Fault {
    (key.into(), message.into())
}

/// The time limits of the gateway and each provider's own first-byte limit.
fn gateway(settings: &Settings, faults: &mut Vec<Fault>) {
    let gateway = &settings.gateway;
    for (key, duration) in [
        ("gateway.first_byte_timeout", gateway.first_byte_timeout),
        ("gateway.first_answer_timeout", gateway.first_answer_timeout),
        ("gateway.idle_timeout", gateway.idle_timeout),
        ("gateway.total_timeout", gateway.total_timeout),
    ] {
        if duration.is_zero() {
            faults.push(fault(key, "must be greater than 0s"));
        }
    }
    // With equal limits the search for a step always ends first, and a step it cuts short counts no
    // failure, so the circuit of a hanging provider would never open.
    if gateway.first_byte_timeout >= gateway.first_answer_timeout {
        faults.push(fault(
            "gateway.first_byte_timeout",
            "must be less than gateway.first_answer_timeout",
        ));
    }
    if gateway.first_answer_timeout > gateway.total_timeout {
        faults.push(fault(
            "gateway.first_answer_timeout",
            "must not be greater than gateway.total_timeout",
        ));
    }
    if gateway.max_body_bytes == 0 {
        faults.push(fault("gateway.max_body_bytes", "must be greater than 0"));
    }
    for (id, provider) in &settings.providers {
        let Some(limit) = provider.first_byte_timeout else {
            continue;
        };
        let key = format!("providers.{id}.first_byte_timeout");
        if limit.is_zero() {
            faults.push(fault(key.clone(), "must be greater than 0s"));
        }
        if limit >= gateway.first_answer_timeout {
            faults.push(fault(key, "must be less than gateway.first_answer_timeout"));
        }
    }
}

fn database(url: &Url, faults: &mut Vec<Fault>) {
    // A URL without an authority, such as `postgres:user:password@host`, hides its credentials in
    // its path.
    if !matches!(url.scheme(), "postgres" | "postgresql") || url.cannot_be_a_base() {
        faults.push(fault("database.url", "must be a postgres:// URL"));
    }
    // `sqlx` reads `user` from the query string too. The secrets it reads there, `password` and
    // `sslpassword`, are names `redact_url` knows, so `holds_secret` finds them.
    let user_in_query = url
        .query_pairs()
        .any(|(name, _)| name.eq_ignore_ascii_case("user"));
    // An unencoded `/`, `?` or `#` in a password ends the authority early, and the rest of it,
    // with the `@` and the host, reads as path, query or fragment.
    let spilled = [Some(url.path()), url.query(), url.fragment()]
        .into_iter()
        .flatten()
        .any(|part| part.contains('@'));
    if holds_secret(url) || user_in_query || spilled {
        faults.push(fault(
            "database.url",
            "must not carry credentials; set database.username and database.password",
        ));
    }
}

/// The URLs the server gives out or calls. The dump and `Debug` print them as they are, so none
/// may hold a secret.
fn http_urls(settings: &Settings, faults: &mut Vec<Fault>) {
    let server = &settings.server;
    let oidc = &settings.auth.oidc;
    for (key, url) in [
        ("server.public_url", &server.public_url),
        ("server.web_url", &server.web_url),
        ("auth.oidc.issuer", &oidc.issuer),
        ("auth.oidc.account_url", &oidc.account_url),
    ] {
        let Some(url) = url else {
            continue;
        };
        if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
            faults.push(fault(key, "must be an http or https URL"));
        }
        if holds_secret(url) {
            faults.push(fault(key, "must not carry credentials or tokens"));
        }
    }
}

/// Whether `url` has userinfo or a token in its query, which is what `redact_url` replaces. It
/// drops the fragment too, so that is looked at on its own: with `@` or `=` it may hold either.
fn holds_secret(url: &Url) -> bool {
    let without_fragment = url.as_str().split('#').next().unwrap_or_default();
    redact_url(url).to_string() != without_fragment
        || url
            .fragment()
            .is_some_and(|fragment| fragment.contains(['@', '=']))
}

fn oidc(settings: &Settings, environment: Environment, faults: &mut Vec<Fault>) {
    let oidc = &settings.auth.oidc;
    match &oidc.issuer {
        None => faults.push(fault("auth.oidc.issuer", "is required in oidc mode")),
        Some(issuer) if issuer.scheme() != "https" && !environment.is_development() => {
            faults.push(fault(
                "auth.oidc.issuer",
                "must use https outside development",
            ));
        }
        Some(_) => {}
    }
    if oidc.jwks_refresh_interval < MIN_JWKS_REFRESH_INTERVAL {
        faults.push(fault(
            "auth.oidc.jwks_refresh_interval",
            "must be at least 1m",
        ));
    }
    // The development stack's audiences and client ids are written by a task, not by hand.
    let hint = if environment.is_development() {
        "; run `cargo xtask zitadel-bootstrap` to write them to backend/config/local.toml"
    } else {
        ""
    };
    if oidc.audiences.is_empty() {
        faults.push(fault(
            "auth.oidc.audiences",
            format!("at least one audience is required{hint}"),
        ));
    }
    if [
        &oidc.web_client_id,
        &oidc.app_client_id,
        &oidc.cli_client_id,
    ]
    .iter()
    .all(|id| id.is_none())
    {
        faults.push(fault(
            "auth.oidc.web_client_id",
            format!(
                "at least one of web_client_id, app_client_id and cli_client_id is required{hint}"
            ),
        ));
    }
}

fn api_key(settings: &Settings, faults: &mut Vec<Fault>, warnings: &mut Vec<String>) {
    let shaped = settings
        .auth
        .api_key
        .as_ref()
        .and_then(|key| key.expose_secret().strip_prefix("axk_"))
        .is_some_and(|rest| rest.len() == 43 && rest.bytes().all(|b| b.is_ascii_alphanumeric()));
    if !shaped {
        faults.push(fault(
            "auth.api_key",
            "must be axk_ followed by 43 base62 characters",
        ));
    }
    if settings.auth.oidc.issuer.is_some() {
        warnings.push("auth.oidc is ignored in api_key mode".to_owned());
    }
}

/// The rules of `qa` and `production`.
fn deployed(settings: &Settings, faults: &mut Vec<Fault>) {
    let server = &settings.server;
    for (key, url) in [
        ("server.public_url", &server.public_url),
        ("server.web_url", &server.web_url),
    ] {
        if url.is_none() {
            faults.push(fault(key, "is required outside development"));
        }
    }
    if settings.log.format == LogFormat::Pretty {
        faults.push(fault("log.format", "pretty logs are for development only"));
    }
}

/// The files the settings name. The TLS ones are looked at only when TLS is on, so a container
/// that turns it off may inherit paths that do not exist inside it.
fn files(settings: &Settings, environment: Environment, faults: &mut Vec<Fault>) {
    // In development they are the certificate and the CA that a script creates.
    let hint = if environment.is_development() {
        "; run `cert` to create the development certificate"
    } else {
        ""
    };
    let tls = &settings.server.tls;
    if tls.enabled {
        for (key, path) in [
            ("server.tls.cert_path", &tls.cert_path),
            ("server.tls.key_path", &tls.key_path),
        ] {
            match path {
                Some(path) => file(key, path, hint, faults),
                None => faults.push(fault(key, "is required when server.tls.enabled is true")),
            }
        }
    }
    for path in &settings.http.extra_ca_files {
        file("http.extra_ca_files", path, hint, faults);
    }
}

/// `hint` says how to create a file that is missing.
fn file(key: &'static str, path: &ConfigPath, hint: &str, faults: &mut Vec<Fault>) {
    let resolved = path.resolved();
    // Outside a TOML file there is no directory a relative path could be relative to.
    if !path.from_file() && !resolved.is_absolute() {
        faults.push(fault(
            key,
            "must be an absolute path when set outside a TOML file",
        ));
    } else if !resolved.is_file() {
        faults.push(fault(
            key,
            format!("names {}, which does not exist{hint}", resolved.display()),
        ));
    }
}

/// An origin is compared with the `Origin` header as text, so only its serialized form can match.
fn cors(origins: &[String], faults: &mut Vec<Fault>) {
    let is_origin = |value: &String| {
        Url::parse(value).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https") && url.origin().ascii_serialization() == *value
        })
    };
    if !origins.iter().all(is_origin) {
        faults.push(fault(
            "server.cors.allowed_origins",
            "must be an origin such as https://app.example.com",
        ));
    }
}
