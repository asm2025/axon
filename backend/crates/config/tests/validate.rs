//! The rules `load` checks on the merged settings, and what the settings give out: the redacted
//! dump, the CORS origins and the HTTP options. Every variable is passed in a map.

mod common;

use std::fs;
use std::time::Duration;

use axon_config::{AddressPolicy, AllowedHost, AuthMode, ConfigError};
use axon_http::RootSource;
use common::{
    assert_never_prints, base_vars, config_dir, copy_committed, deployed_vars, failure, issue_for,
    issues, loaded, path_of, set, write,
};
use tempfile::TempDir;
use url::Url;

const CREDENTIALS: &str = "must not carry credentials; set database.username and database.password";
const KEY_SHAPE: &str = "must be axk_ followed by 43 base62 characters";
const SECRET_IN_URL: &str = "must not carry credentials or tokens";
const NOT_HTTP: &str = "must be an http or https URL";
/// The URLs the server gives out or calls, which the dump shows, and their variables.
const HTTP_URLS: [(&str, &str); 4] = [
    ("server.public_url", "AXON__SERVER__PUBLIC_URL"),
    ("server.web_url", "AXON__SERVER__WEB_URL"),
    ("auth.oidc.issuer", "AXON__AUTH__OIDC__ISSUER"),
    ("auth.oidc.account_url", "AXON__AUTH__OIDC__ACCOUNT_URL"),
];
const HINT: &str =
    "; run `cargo xtask zitadel-bootstrap` to write them to backend/config/local.toml";
const CERT_HINT: &str = "; run `cert` to create the development certificate";
const BAD_DURATION: &str = "invalid duration: expected whole numbers with a unit of ms, s, m, h or d, \
    such as 30s, 5m or 1h 30m";

#[test]
fn database_url_with_credentials_is_refused_without_echoing_them() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    for url in [
        "postgres://u:pw-SENTINEL@h/db",
        "postgres://u@h/db",
        "postgres://:pw-SENTINEL@h/db",
        "postgres://h/db?password=pw-SENTINEL",
        "postgres://h/db?user=pw-SENTINEL",
        "postgres://h/db?sslmode=require&pass%77ord=pw-SENTINEL",
        "postgres://h/db?us%65r=pw-SENTINEL",
        "postgres://h/db?PASSWORD=pw-SENTINEL",
        "postgres://h/db?sslpassword=pw-SENTINEL",
        "postgres://h/db?SSL%50assword=pw-SENTINEL",
        "postgres://h/db?access_token=pw-SENTINEL",
        "postgres://h/db?sslmode=require&token=pw-SENTINEL",
        "postgres://h/db?client_secret=pw-SENTINEL",
        "postgres://h/db#access_token=pw-SENTINEL",
        // An unencoded `/`, `?` or `#` in a password ends the authority early.
        "postgres://u:12/pw-SENTINEL@h/db",
        "postgres://u:12?pw-SENTINEL@h/db",
        "postgres://u:12#pw-SENTINEL@h/db",
    ] {
        set(&mut vars, "AXON__DATABASE__URL", url);
        let (issue, error) = issue_for(&vars, "database.url");
        assert_eq!(issue.message, CREDENTIALS, "{url}");
        assert_eq!(issue.layer, "environment variable AXON__DATABASE__URL");
        for sentinel in ["pw-SENTINEL", "u:"] {
            assert!(!error.to_string().contains(sentinel), "{error}");
        }
        assert_never_prints(&error, "pw-SENTINEL");
    }

    for url in ["mysql://h/db", "postgres:u:pw-SENTINEL@h/db"] {
        set(&mut vars, "AXON__DATABASE__URL", url);
        let (issue, error) = issue_for(&vars, "database.url");
        assert_eq!(issue.message, "must be a postgres:// URL", "{url}");
        assert_never_prints(&error, "pw-SENTINEL");
    }

    for url in [
        "postgres://h/db?sslmode=require&sslkey=/etc/axon/client.key",
        "postgresql://h:5432/db",
    ] {
        set(&mut vars, "AXON__DATABASE__URL", url);
        assert_eq!(loaded(&vars).settings.database.url.as_str(), url);
    }
}

#[test]
fn http_urls_with_credentials_or_tokens_are_refused_without_echoing_them() {
    let dir = config_dir();
    for (key, variable) in HTTP_URLS {
        let mut vars = deployed_vars(&dir, "qa");
        for url in [
            "https://u:pw-SENTINEL@h.example",
            "https://pw-SENTINEL@h.example",
            "https://:pw-SENTINEL@h.example",
            "https://h.example/?access_token=pw-SENTINEL",
            "https://h.example/?a=1&Client%5Fsecret=pw-SENTINEL",
            "https://h.example/?token=pw-SENTINEL#profile",
            "https://h.example/#access_token=pw-SENTINEL",
            "https://h.example/#pw-SENTINEL@h",
        ] {
            set(&mut vars, variable, url);
            let (issue, error) = issue_for(&vars, key);
            assert_eq!(issue.message, SECRET_IN_URL, "{key} {url}");
            assert_eq!(issue.layer, format!("environment variable {variable}"));
            assert_never_prints(&error, "pw-SENTINEL");
        }
        for url in [
            "https://h.example/p?tenant=a#profile",
            "https://h.example/#/security",
        ] {
            set(&mut vars, variable, url);
            loaded(&vars);
        }
    }
}

#[test]
fn http_urls_need_an_http_scheme_and_a_host() {
    let dir = config_dir();
    for (key, variable) in HTTP_URLS {
        let mut vars = base_vars(&dir);
        for url in [
            "localhost:3000",
            "ftp://h.example",
            "ws://h.example",
            "file:///srv/axon",
            "mailto:axon@h.example",
            // The synthetic `api_key` user's issuer, which no real provider may claim.
            "axon:api_key",
        ] {
            set(&mut vars, variable, url);
            let (issue, _) = issue_for(&vars, key);
            assert_eq!(issue.message, NOT_HTTP, "{key} {url}");
            assert_eq!(issue.layer, format!("environment variable {variable}"));
        }
        set(&mut vars, variable, "http://localhost:3000");
        loaded(&vars);
    }

    let mut vars = deployed_vars(&dir, "qa");
    set(&mut vars, "AXON__SERVER__WEB_URL", "localhost:3000");
    let (issue, _) = issue_for(&vars, "server.web_url");
    assert_eq!(issue.message, NOT_HTTP);

    // The dump shows the issuer in `api_key` mode too.
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__AUTH__MODE", "api_key");
    set(
        &mut vars,
        "AXON__AUTH__API_KEY",
        &format!("axk_{}", "a".repeat(43)),
    );
    set(
        &mut vars,
        "AXON__AUTH__OIDC__ISSUER",
        "https://u:pw@h.example",
    );
    let (issue, _) = issue_for(&vars, "auth.oidc.issuer");
    assert_eq!(issue.message, SECRET_IN_URL);
}

#[test]
fn a_bad_duration_names_its_key_without_echoing_the_value() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(
        &mut vars,
        "AXON__SERVER__SHUTDOWN_TIMEOUT",
        "30 SENTINEL-soon",
    );
    let (issue, error) = issue_for(&vars, "server.shutdown_timeout");
    assert_eq!(issue.message, BAD_DURATION);
    assert_eq!(
        issue.layer,
        "environment variable AXON__SERVER__SHUTDOWN_TIMEOUT"
    );
    assert_never_prints(&error, "SENTINEL");
}

#[test]
fn oidc_mode_requires_issuer_audience_and_client() {
    let dir = config_dir();

    let mut vars = deployed_vars(&dir, "qa");
    vars.remove("AXON__AUTH__OIDC__ISSUER");
    let (issue, _) = issue_for(&vars, "auth.oidc.issuer");
    assert_eq!(issue.message, "is required in oidc mode");
    assert_eq!(issue.layer, "not set");

    let mut vars = base_vars(&dir);
    vars.remove("AXON__AUTH__OIDC__AUDIENCES");
    let (issue, _) = issue_for(&vars, "auth.oidc.audiences");
    assert_eq!(
        issue.message,
        format!("at least one audience is required{HINT}")
    );
    assert!(issue.layer.ends_with("default.toml"), "{}", issue.layer);

    let mut vars = base_vars(&dir);
    vars.remove("AXON__AUTH__OIDC__WEB_CLIENT_ID");
    let (issue, _) = issue_for(&vars, "auth.oidc.web_client_id");
    let clients = "at least one of web_client_id, app_client_id and cli_client_id is required";
    assert_eq!(issue.message, format!("{clients}{HINT}"));
    assert_eq!(issue.layer, "not set");
    for name in [
        "AXON__AUTH__OIDC__APP_CLIENT_ID",
        "AXON__AUTH__OIDC__CLI_CLIENT_ID",
    ] {
        let mut vars = vars.clone();
        set(&mut vars, name, "axon-client");
        loaded(&vars);
    }

    let mut vars = deployed_vars(&dir, "qa");
    vars.remove("AXON__AUTH__OIDC__AUDIENCES");
    vars.remove("AXON__AUTH__OIDC__WEB_CLIENT_ID");
    let messages: Vec<String> = issues(&failure(&vars))
        .into_iter()
        .map(|i| i.message)
        .collect();
    assert_eq!(messages, ["at least one audience is required", clients]);

    let mut vars = deployed_vars(&dir, "qa");
    set(
        &mut vars,
        "AXON__AUTH__OIDC__ISSUER",
        "http://id.example.com",
    );
    let (issue, _) = issue_for(&vars, "auth.oidc.issuer");
    assert_eq!(issue.message, "must use https outside development");

    let mut vars = base_vars(&dir);
    set(
        &mut vars,
        "AXON__AUTH__OIDC__ISSUER",
        "http://localhost:8080",
    );
    loaded(&vars);
}

#[test]
fn the_jwks_refresh_interval_is_at_least_a_minute() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    let variable = "AXON__AUTH__OIDC__JWKS_REFRESH_INTERVAL";
    for short in ["0s", "1ms", "59s", "59999ms"] {
        set(&mut vars, variable, short);
        let (issue, _) = issue_for(&vars, "auth.oidc.jwks_refresh_interval");
        assert_eq!(issue.message, "must be at least 1m", "{short}");
    }

    for long_enough in ["1m", "60s", "1h"] {
        set(&mut vars, variable, long_enough);
        loaded(&vars);
    }
}

#[test]
fn api_key_mode_checks_the_key_shape_without_echoing_it() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__AUTH__MODE", "api_key");
    let (issue, _) = issue_for(&vars, "auth.api_key");
    assert_eq!(issue.message, KEY_SHAPE);
    assert_eq!(issue.layer, "not set");

    let body = "Sentinel0123456789abcdefghijklmnopqrstuvwxy";
    assert_eq!(body.len(), 43);
    for key in [
        format!("axk_{}", &body[..42]),
        format!("axk_{}-", &body[..42]),
        format!("axk_{body}z"),
        format!("axk-{body}"),
        body.to_owned(),
    ] {
        set(&mut vars, "AXON__AUTH__API_KEY", &key);
        let (issue, error) = issue_for(&vars, "auth.api_key");
        assert_eq!(issue.message, KEY_SHAPE, "{key}");
        assert_eq!(issue.layer, "environment variable AXON__AUTH__API_KEY");
        assert_never_prints(&error, "Sentinel");
    }

    set(&mut vars, "AXON__AUTH__API_KEY", &format!("axk_{body}"));
    let config = loaded(&vars);
    assert_eq!(config.settings.auth.mode, AuthMode::ApiKey);
    assert_eq!(config.warnings, ["auth.oidc is ignored in api_key mode"]);

    let mut vars = deployed_vars(&dir, "qa");
    set(&mut vars, "AXON__AUTH__MODE", "api_key");
    set(&mut vars, "AXON__AUTH__API_KEY", &format!("axk_{body}"));
    for name in [
        "AXON__AUTH__OIDC__ISSUER",
        "AXON__AUTH__OIDC__AUDIENCES",
        "AXON__AUTH__OIDC__WEB_CLIENT_ID",
    ] {
        vars.remove(name);
    }
    assert_eq!(loaded(&vars).warnings, Vec::<String>::new());
}

#[test]
fn bootstrap_rules_are_mutually_exclusive() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT", "subject");
    loaded(&vars);

    set(
        &mut vars,
        "AXON__AUTH__BOOTSTRAP__ADMIN_EMAIL",
        "admin@axongw.dev",
    );
    let (issue, _) = issue_for(&vars, "auth.bootstrap.admin_subject");
    assert_eq!(
        issue.message,
        "admin_email and admin_subject are mutually exclusive"
    );
    assert_eq!(
        issue.layer,
        "environment variable AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT"
    );

    write(
        &dir,
        "local.toml",
        "[auth.bootstrap]\nadmin_email = \"admin@axongw.dev\"\n",
    );
    loaded(&base_vars(&dir));
}

#[test]
fn qa_and_production_refuse_pretty_logs_and_require_urls() {
    let dir = config_dir();
    for environment in ["qa", "production"] {
        let mut vars = deployed_vars(&dir, environment);
        set(&mut vars, "AXON__LOG__FORMAT", "pretty");
        vars.remove("AXON__SERVER__PUBLIC_URL");
        vars.remove("AXON__SERVER__WEB_URL");
        let found: Vec<(String, String)> = issues(&failure(&vars))
            .into_iter()
            .map(|issue| (issue.key, issue.message))
            .collect();
        let required = "is required outside development";
        assert_eq!(
            found,
            [
                ("server.public_url", required),
                ("server.web_url", required),
                ("log.format", "pretty logs are for development only"),
            ]
            .map(|(key, message)| (key.to_owned(), message.to_owned())),
            "{environment}"
        );
    }
}

#[test]
fn the_pool_must_hold_the_listener_and_a_spare() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    for too_few in ["1", "2"] {
        set(&mut vars, "AXON__DATABASE__MAX_CONNECTIONS", too_few);
        let (issue, _) = issue_for(&vars, "database.max_connections");
        assert!(
            issue.message.starts_with("must be at least 3"),
            "{}",
            issue.message
        );
        assert_eq!(
            issue.layer,
            "environment variable AXON__DATABASE__MAX_CONNECTIONS"
        );
    }

    set(&mut vars, "AXON__DATABASE__MAX_CONNECTIONS", "3");
    assert_eq!(loaded(&vars).settings.database.max_connections.get(), 3);
}

#[test]
fn crypto_keys_are_required() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__CRYPTO__KEYS", "");
    let (issue, _) = issue_for(&vars, "crypto.keys");
    assert_eq!(issue.message, "at least one master key is required");
    assert_eq!(issue.layer, "environment variable AXON__CRYPTO__KEYS");

    vars.remove("AXON__CRYPTO__KEYS");
    let (issue, _) = issue_for(&vars, "crypto.keys");
    assert_eq!(issue.layer, "not set");
}

#[test]
fn tls_paths_are_checked_only_when_enabled() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    let tls = loaded(&vars).settings.server.tls;
    assert!(!tls.cert_path.unwrap().resolved().exists());

    set(&mut vars, "AXON__SERVER__TLS__CERT_PATH", "relative.crt");
    loaded(&vars);

    let absent = path_of(&dir, "absent.crt");
    set(&mut vars, "AXON__SERVER__TLS__ENABLED", "true");
    set(&mut vars, "AXON__SERVER__TLS__CERT_PATH", &absent);
    let (issue, _) = issue_for(&vars, "server.tls.cert_path");
    assert_eq!(
        issue.message,
        format!("names {absent}, which does not exist{CERT_HINT}")
    );
    assert_eq!(
        issue.layer,
        "environment variable AXON__SERVER__TLS__CERT_PATH"
    );
    let (issue, _) = issue_for(&vars, "server.tls.key_path");
    assert!(issue.layer.ends_with("development.toml"), "{}", issue.layer);
    assert!(issue.message.ends_with(CERT_HINT), "{}", issue.message);

    let mut vars = deployed_vars(&dir, "qa");
    set(&mut vars, "AXON__SERVER__TLS__ENABLED", "true");
    for key in ["server.tls.cert_path", "server.tls.key_path"] {
        let (issue, _) = issue_for(&vars, key);
        assert_eq!(issue.message, "is required when server.tls.enabled is true");
        assert_eq!(issue.layer, "not set");
    }

    // The development certificate is of no use to a deployment.
    set(&mut vars, "AXON__SERVER__TLS__CERT_PATH", &absent);
    let (issue, _) = issue_for(&vars, "server.tls.cert_path");
    assert_eq!(
        issue.message,
        format!("names {absent}, which does not exist")
    );
}

#[test]
fn relative_toml_paths_resolve_against_their_file() {
    // The config directory is one level down, so that `../certs` stays inside the temporary one.
    let root = TempDir::new().unwrap();
    copy_committed(&root.path().join("config"));
    fs::create_dir(root.path().join("certs")).unwrap();
    let mut vars = base_vars(&root);
    set(&mut vars, "AXON_CONFIG_DIR", &path_of(&root, "config"));
    vars.remove("AXON__SERVER__TLS__ENABLED");
    write(&root, "certs/a.crt", "certificate");
    write(&root, "certs/a.key", "key");
    write(
        &root,
        "config/local.toml",
        "[server.tls]\ncert_path = \"../certs/a.crt\"\nkey_path = \"../certs/a.key\"\n",
    );
    let tls = loaded(&vars).settings.server.tls;
    assert!(tls.enabled);
    assert_eq!(
        tls.cert_path.unwrap().resolved(),
        root.path().join("config").join("../certs/a.crt")
    );

    set(&mut vars, "AXON__SERVER__TLS__CERT_PATH", "certs/a.crt");
    let (issue, _) = issue_for(&vars, "server.tls.cert_path");
    assert_eq!(
        issue.message,
        "must be an absolute path when set outside a TOML file"
    );
    assert_eq!(
        issue.layer,
        "environment variable AXON__SERVER__TLS__CERT_PATH"
    );
    let keys: Vec<String> = issues(&failure(&vars))
        .into_iter()
        .map(|issue| issue.key)
        .collect();
    assert_eq!(keys, ["server.tls.cert_path"]);

    set(
        &mut vars,
        "AXON__SERVER__TLS__CERT_PATH",
        &path_of(&root, "certs/a.crt"),
    );
    loaded(&vars);
}

#[test]
fn extra_ca_files_must_exist() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    let present = write(&dir, "ca.crt", "certificate");
    let absent = path_of(&dir, "absent.crt");
    set(
        &mut vars,
        "AXON__HTTP__EXTRA_CA_FILES",
        &format!("{present},{absent}"),
    );
    let found = issues(&failure(&vars));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].key, "http.extra_ca_files");
    assert_eq!(
        found[0].message,
        format!("names {absent}, which does not exist{CERT_HINT}")
    );
    assert_eq!(
        found[0].layer,
        "environment variable AXON__HTTP__EXTRA_CA_FILES"
    );

    set(&mut vars, "AXON__HTTP__EXTRA_CA_FILES", "a.crt,b.crt");
    let found = issues(&failure(&vars));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0].message,
        "must be an absolute path when set outside a TOML file"
    );

    vars.remove("AXON__HTTP__EXTRA_CA_FILES");
    let (issue, _) = issue_for(&vars, "http.extra_ca_files");
    assert!(issue.layer.ends_with("development.toml"), "{}", issue.layer);
}

#[test]
fn cors_origins_must_be_origins_and_default_to_web_url() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    for value in [
        "https://a.example/path",
        "https://a.example/",
        "https://a.example:443",
        "https://u:pw@a.example",
        "ftp://a.example",
        "a.example",
        "*",
        "null",
    ] {
        set(&mut vars, "AXON__SERVER__CORS__ALLOWED_ORIGINS", value);
        let (issue, _) = issue_for(&vars, "server.cors.allowed_origins");
        assert_eq!(
            issue.message, "must be an origin such as https://app.example.com",
            "{value}"
        );
        assert_eq!(
            issue.layer,
            "environment variable AXON__SERVER__CORS__ALLOWED_ORIGINS"
        );
    }

    vars.remove("AXON__SERVER__CORS__ALLOWED_ORIGINS");
    assert_eq!(
        loaded(&vars).settings.cors_origins(),
        ["https://axongw.local:44415"]
    );

    set(
        &mut vars,
        "AXON__SERVER__CORS__ALLOWED_ORIGINS",
        "https://a.example,http://localhost:3000",
    );
    assert_eq!(
        loaded(&vars).settings.cors_origins(),
        ["https://a.example", "http://localhost:3000"]
    );

    vars.remove("AXON__SERVER__CORS__ALLOWED_ORIGINS");
    set(
        &mut vars,
        "AXON__SERVER__WEB_URL",
        "https://app.example.com:8443/base",
    );
    assert_eq!(
        loaded(&vars).settings.cors_origins(),
        ["https://app.example.com:8443"]
    );

    let mut settings = loaded(&vars).settings;
    settings.server.web_url = None;
    assert_eq!(settings.cors_origins(), Vec::<String>::new());
    // A URL with no origin of its own would otherwise allow the origin `null`. `load` refuses
    // one, but the field is public.
    settings.server.web_url = Some(Url::parse("localhost:3000").unwrap());
    assert_eq!(settings.cors_origins(), Vec::<String>::new());
}

#[test]
fn trusted_proxies_accept_cidrs_and_bare_addresses() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(
        &mut vars,
        "AXON__SERVER__TRUSTED_PROXIES",
        "10.0.0.0/8, 172.31.0.10, ::1",
    );
    let proxies = loaded(&vars).settings.server.trusted_proxies;
    let networks: Vec<(String, bool)> = proxies
        .iter()
        .map(|net| (net.to_string(), net.prefix_len() == net.max_prefix_len()))
        .collect();
    assert_eq!(
        networks,
        [
            ("10.0.0.0/8", false),
            ("172.31.0.10/32", true),
            ("::1/128", true),
        ]
        .map(|(net, host)| (net.to_owned(), host))
    );

    set(&mut vars, "AXON__SERVER__TRUSTED_PROXIES", "nope");
    let (issue, _) = issue_for(&vars, "server.trusted_proxies.0");
    assert_eq!(
        issue.layer,
        "environment variable AXON__SERVER__TRUSTED_PROXIES"
    );
}

#[test]
fn every_issue_is_reported_together() {
    let dir = config_dir();
    let mut vars = deployed_vars(&dir, "qa");
    set(
        &mut vars,
        "AXON__AUTH__OIDC__ISSUER",
        "http://id.example.com",
    );
    vars.remove("AXON__SERVER__WEB_URL");
    let error = failure(&vars);
    assert!(
        matches!(&error, ConfigError::Invalid(issues) if issues.len() == 2),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "invalid configuration:\n  \
         auth.oidc.issuer: must use https outside development \
         (from environment variable AXON__AUTH__OIDC__ISSUER)\n  \
         server.web_url: is required outside development (from not set)"
    );
}

#[test]
fn redacted_dump_and_debug_hide_every_secret() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    let dump = loaded(&vars).settings.redacted();
    assert!(dump["auth"]["api_key"].is_null(), "{dump}");

    for (name, value) in [
        ("AXON__DATABASE__USERNAME", "SENTINEL-username"),
        ("AXON__DATABASE__PASSWORD", "SENTINEL-password"),
        ("AXON__CRYPTO__KEYS", "v2:SENTINEL-two,v1:SENTINEL-one"),
        ("AXON__AUTH__MODE", "api_key"),
        (
            "AXON__AUTH__API_KEY",
            "axk_SENTINEL00000000000000000000000000000000000",
        ),
    ] {
        set(&mut vars, name, value);
    }
    let config = loaded(&vars);
    let dump = config.settings.redacted();
    let text = dump.to_string();
    assert!(!text.contains("SENTINEL"), "{text}");
    assert_eq!(dump["database"]["username"], "[REDACTED]");
    assert_eq!(dump["database"]["password"], "[REDACTED]");
    assert_eq!(dump["auth"]["api_key"], "[REDACTED]");
    assert_eq!(
        dump["crypto"]["keys"].to_string(),
        r#"["[REDACTED]","[REDACTED]"]"#
    );
    // The rest of the settings is there to be read.
    assert_eq!(dump["database"]["url"], "postgres://localhost:5433/axon");
    assert_eq!(dump["server"]["api_bind"], "127.0.0.1:44410");
    assert_eq!(dump["server"]["shutdown_timeout"], "30s");

    for debug in [format!("{:?}", config.settings), format!("{config:?}")] {
        assert!(!debug.contains("SENTINEL"), "{debug}");
    }
}

#[test]
fn gateway_settings_serialize_in_the_redacted_dump() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(
        &mut vars,
        "AXON__GATEWAY__ALLOWED_PRIVATE_HOSTS",
        "model.lan:11434,10.0.0.0/8",
    );
    set(&mut vars, "AXON__GATEWAY__USE_SYSTEM_PROXY", "true");
    let dump = loaded(&vars).settings.redacted();
    assert_eq!(
        dump["gateway"]["allowed_private_hosts"],
        serde_json::json!(["model.lan:11434", "10.0.0.0/8"])
    );
    assert_eq!(dump["gateway"]["use_system_proxy"], true);

    let defaults = loaded(&base_vars(&config_dir())).settings.redacted();
    assert_eq!(
        defaults["gateway"]["allowed_private_hosts"],
        serde_json::json!([])
    );
    assert_eq!(defaults["gateway"]["use_system_proxy"], false);
    assert_eq!(defaults["worker"]["secrets_rewrap"], "1h");
}

#[test]
fn provider_http_options_use_the_address_rule_and_system_proxy_setting() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    let settings = loaded(&vars).settings;
    let options = settings.http.to_provider_options(&settings.gateway);
    assert_eq!(
        options.address_policy,
        Some(AddressPolicy::new(Vec::<AllowedHost>::new()))
    );
    assert!(!options.system_proxy);

    set(
        &mut vars,
        "AXON__GATEWAY__ALLOWED_PRIVATE_HOSTS",
        "model.lan:11434,10.0.0.0/8",
    );
    set(&mut vars, "AXON__GATEWAY__USE_SYSTEM_PROXY", "true");
    let settings = loaded(&vars).settings;
    let options = settings.http.to_provider_options(&settings.gateway);
    assert_eq!(
        options.address_policy,
        Some(AddressPolicy::new(vec![
            "model.lan:11434".parse().unwrap(),
            "10.0.0.0/8".parse().unwrap(),
        ]))
    );
    assert!(options.system_proxy);
}

#[test]
fn gateway_time_limits_must_be_positive() {
    let dir = config_dir();
    for (variable, key) in [
        (
            "AXON__GATEWAY__FIRST_BYTE_TIMEOUT",
            "gateway.first_byte_timeout",
        ),
        (
            "AXON__GATEWAY__FIRST_ANSWER_TIMEOUT",
            "gateway.first_answer_timeout",
        ),
        ("AXON__GATEWAY__IDLE_TIMEOUT", "gateway.idle_timeout"),
        ("AXON__GATEWAY__TOTAL_TIMEOUT", "gateway.total_timeout"),
        (
            "AXON__PROVIDERS__GROQ__FIRST_BYTE_TIMEOUT",
            "providers.groq.first_byte_timeout",
        ),
    ] {
        let mut vars = base_vars(&dir);
        set(&mut vars, variable, "0s");
        let found = issues(&failure(&vars));
        let issue = found
            .iter()
            .find(|issue| issue.key == key)
            .unwrap_or_else(|| panic!("no issue for {key} in {found:?}"));
        assert_eq!(issue.message, "must be greater than 0s", "{variable}");
    }
}

#[test]
fn gateway_limits_must_be_positive() {
    let dir = config_dir();
    for (variable, key) in [
        ("AXON__GATEWAY__MAX_BODY_BYTES", "gateway.max_body_bytes"),
        (
            "AXON__GATEWAY__MAX_CONCURRENT_CALLS",
            "gateway.max_concurrent_calls",
        ),
    ] {
        let mut vars = base_vars(&dir);
        set(&mut vars, variable, "0");
        let found = issues(&failure(&vars));
        let issue = found
            .iter()
            .find(|issue| issue.key == key)
            .unwrap_or_else(|| panic!("no issue for {key} in {found:?}"));
        assert!(!issue.message.is_empty(), "{variable}");
        assert!(issue.layer.contains(variable), "{}", issue.layer);
        if variable == "AXON__GATEWAY__MAX_BODY_BYTES" {
            assert_eq!(issue.message, "must be greater than 0", "{variable}");
        }
    }
}

#[test]
fn gateway_time_limits_must_be_ordered() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__GATEWAY__FIRST_ANSWER_TIMEOUT", "10s");
    let (issue, _) = issue_for(&vars, "gateway.first_byte_timeout");
    assert!(
        issue.message.contains("first_answer_timeout"),
        "{}",
        issue.message
    );

    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__GATEWAY__TOTAL_TIMEOUT", "100s");
    let (issue, _) = issue_for(&vars, "gateway.first_answer_timeout");
    assert!(issue.message.contains("total_timeout"), "{}", issue.message);

    // A provider's own limit is checked against the gateway's answer limit under its exact key.
    let mut vars = base_vars(&dir);
    set(
        &mut vars,
        "AXON__PROVIDERS__GROQ__FIRST_BYTE_TIMEOUT",
        "90s",
    );
    set(
        &mut vars,
        "AXON__PROVIDERS__GEMINI__FIRST_BYTE_TIMEOUT",
        "300s",
    );
    let found = issues(&failure(&vars));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].key, "providers.gemini.first_byte_timeout");
    assert_eq!(
        found[0].layer,
        "environment variable AXON__PROVIDERS__GEMINI__FIRST_BYTE_TIMEOUT"
    );
    assert!(
        found[0].message.contains("first_answer_timeout"),
        "{}",
        found[0].message
    );
    assert!(!found[0].layer.contains("GROQ"), "{}", found[0].layer);
}

#[test]
fn secrets_rewrap_interval_must_not_be_zero() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__WORKER__SECRETS_REWRAP", "0s");
    let (issue, _) = issue_for(&vars, "worker.secrets_rewrap");
    assert_eq!(
        issue.layer,
        "environment variable AXON__WORKER__SECRETS_REWRAP"
    );
    assert_eq!(issue.message, "must be greater than 0s");

    set(&mut vars, "AXON__WORKER__SECRETS_REWRAP", "1s");
    loaded(&vars);
}

#[test]
fn http_settings_map_to_options() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    vars.remove("AXON__HTTP__EXTRA_CA_FILES");
    write(&dir, "ca.crt", "certificate");
    write(
        &dir,
        "local.toml",
        "[http]\nconnect_timeout = \"3s\"\nrequest_timeout = \"7s\"\nextra_ca_files = [\"ca.crt\"]\n",
    );
    let options = loaded(&vars).settings.http.to_options();
    assert_eq!(options.roots, RootSource::Native);
    assert_eq!(options.connect_timeout, Duration::from_secs(3));
    assert_eq!(options.request_timeout, Duration::from_secs(7));
    assert_eq!(
        options.user_agent,
        concat!("axon/", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(options.extra_ca_files, [dir.path().join("ca.crt")]);

    set(&mut vars, "AXON__HTTP__USER_AGENT", "probe/1");
    assert_eq!(
        loaded(&vars).settings.http.to_options().user_agent,
        "probe/1"
    );
}

#[test]
fn first_byte_limit_must_be_less_than_the_answer_limit() {
    // With equal limits the search always ends first, so a hanging provider never counts a failure.
    let dir = config_dir();
    for (variable, value, key) in [
        (
            "AXON__GATEWAY__FIRST_BYTE_TIMEOUT",
            "4m",
            "gateway.first_byte_timeout",
        ),
        (
            "AXON__PROVIDERS__GROQ__FIRST_BYTE_TIMEOUT",
            "4m",
            "providers.groq.first_byte_timeout",
        ),
    ] {
        let mut vars = base_vars(&dir);
        set(&mut vars, variable, value);
        let (issue, _) = issue_for(&vars, key);
        assert_eq!(
            issue.message, "must be less than gateway.first_answer_timeout",
            "{variable}"
        );
    }
}
