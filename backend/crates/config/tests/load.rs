//! The six configuration layers, as `load` merges them. Every variable is passed in a map, so
//! nothing here reads the process environment.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::Duration;

use axon_config::{ConfigError, Environment, LogFormat};
use common::{
    assert_never_prints, base_vars, config_dir, copy_committed, deployed_vars, failure, issue_for,
    issues, loaded, path_of, set, write,
};
use figment::Figment;
use figment::providers::{Format, Toml};
use secrecy::ExposeSecret;
use tempfile::TempDir;

#[test]
fn layers_override_in_order() {
    let dir = config_dir();
    write(&dir, "local.toml", "[log]\nlevel = \"warn\"\n");
    let secrets = write(&dir, "secrets.env", "AXON__LOG__LEVEL=error\n");
    let value = write(&dir, "level", "off\n");
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON_SECRETS_FILE", &secrets);
    set(&mut vars, "AXON__LOG__LEVEL", "trace");
    set(&mut vars, "AXON__LOG__LEVEL__FILE", &value);

    assert_eq!(loaded(&vars).settings.log.level, "off");
    vars.remove("AXON__LOG__LEVEL__FILE");
    assert_eq!(loaded(&vars).settings.log.level, "trace");
    vars.remove("AXON__LOG__LEVEL");
    assert_eq!(loaded(&vars).settings.log.level, "error");
    vars.remove("AXON_SECRETS_FILE");
    assert_eq!(loaded(&vars).settings.log.level, "warn");
    fs::remove_file(dir.path().join("local.toml")).unwrap();
    assert_eq!(loaded(&vars).settings.log.level, "debug");

    let development = fs::read_to_string(dir.path().join("development.toml")).unwrap();
    assert!(development.contains("level = \"debug\""));
    write(
        &dir,
        "development.toml",
        &development.replace("level = \"debug\"", ""),
    );
    assert_eq!(loaded(&vars).settings.log.level, "info");
}

#[test]
fn local_toml_applies_only_in_development() {
    let dir = config_dir();
    let vars = deployed_vars(&dir, "qa");
    assert_eq!(loaded(&vars).warnings, Vec::<String>::new());

    write(&dir, "local.toml", "[log]\nlevel = \"warn\"\n");
    let config = loaded(&vars);
    assert_eq!(config.environment, Environment::Qa);
    assert_eq!(config.settings.log.level, "info");
    assert_eq!(
        config.warnings,
        ["local.toml is ignored outside development"]
    );

    let config = loaded(&base_vars(&dir));
    assert_eq!(config.settings.log.level, "warn");
    assert_eq!(config.warnings, Vec::<String>::new());
}

#[test]
fn committed_files_deserialize_in_every_environment() {
    let dir = config_dir();

    let development = loaded(&base_vars(&dir));
    assert_eq!(development.environment, Environment::Development);
    let settings = development.settings;
    assert_eq!(settings.server.api_bind.to_string(), "127.0.0.1:44410");
    assert_eq!(settings.server.worker_bind.to_string(), "127.0.0.1:44411");
    assert_eq!(
        settings.auth.oidc.issuer.unwrap().as_str(),
        "https://axongw.local:44400/"
    );
    assert_eq!(settings.auth.bootstrap.admin_email, None);
    assert_eq!(settings.auth.bootstrap.admin_subject, None);
    assert_eq!(settings.log.format, LogFormat::Pretty);

    let qa = loaded(&deployed_vars(&dir, "qa")).settings;
    assert_eq!(qa.server.api_bind.to_string(), "0.0.0.0:8080");
    assert_eq!(qa.server.worker_bind.to_string(), "0.0.0.0:8081");
    assert_eq!(qa.log.format, LogFormat::Json);

    let production = loaded(&deployed_vars(&dir, "production"));
    assert_eq!(production.environment, Environment::Production);
    assert_eq!(production.settings.log.level, "info");
}

#[test]
fn gateway_and_worker_defaults() {
    let dir = config_dir();
    let settings = loaded(&base_vars(&dir)).settings;
    assert_eq!(settings.gateway.allowed_private_hosts, Vec::new());
    assert!(!settings.gateway.use_system_proxy);
    assert_eq!(settings.gateway.max_body_bytes, 33_554_432);
    assert_eq!(settings.gateway.max_concurrent_calls.get(), 32);
    assert_eq!(settings.worker.secrets_rewrap, Duration::from_hours(1));
}

#[test]
fn gateway_time_limits_and_provider_overrides() {
    let dir = config_dir();
    let settings = loaded(&base_vars(&dir)).settings;
    assert_eq!(settings.gateway.first_byte_timeout, Duration::from_mins(1));
    assert_eq!(
        settings.gateway.first_answer_timeout,
        Duration::from_mins(4)
    );
    assert_eq!(settings.gateway.idle_timeout, Duration::from_mins(2));
    assert_eq!(settings.gateway.total_timeout, Duration::from_mins(15));
    assert!(settings.providers.is_empty());

    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__GATEWAY__FIRST_BYTE_TIMEOUT", "30s");
    set(&mut vars, "AXON__GATEWAY__FIRST_ANSWER_TIMEOUT", "2m");
    set(&mut vars, "AXON__GATEWAY__IDLE_TIMEOUT", "45s");
    set(&mut vars, "AXON__GATEWAY__TOTAL_TIMEOUT", "10m");
    set(
        &mut vars,
        "AXON__PROVIDERS__GROQ__FIRST_BYTE_TIMEOUT",
        "90s",
    );
    let settings = loaded(&vars).settings;
    assert_eq!(settings.gateway.first_byte_timeout, Duration::from_secs(30));
    assert_eq!(
        settings.gateway.first_answer_timeout,
        Duration::from_mins(2)
    );
    assert_eq!(settings.gateway.idle_timeout, Duration::from_secs(45));
    assert_eq!(settings.gateway.total_timeout, Duration::from_mins(10));
    assert_eq!(settings.providers.len(), 1);
    assert_eq!(
        settings.providers["groq"].first_byte_timeout,
        Some(Duration::from_secs(90))
    );

    write(&dir, "local.toml", "[providers.groq]\n");
    let settings = loaded(&base_vars(&dir)).settings;
    assert_eq!(settings.providers["groq"].first_byte_timeout, None);
}

#[test]
fn allowed_private_hosts_parse_as_a_list() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(
        &mut vars,
        "AXON__GATEWAY__ALLOWED_PRIVATE_HOSTS",
        "model.lan:11434,10.0.0.0/8",
    );
    let hosts: Vec<String> = loaded(&vars)
        .settings
        .gateway
        .allowed_private_hosts
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(hosts, ["model.lan:11434", "10.0.0.0/8"]);
}

#[test]
fn an_invalid_allowed_private_host_is_refused() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__GATEWAY__ALLOWED_PRIVATE_HOSTS", "*.lan");
    let found = issues(&failure(&vars));
    let issue = found
        .iter()
        .find(|issue| issue.key.starts_with("gateway.allowed_private_hosts"))
        .unwrap_or_else(|| panic!("no gateway issue in {found:?}"));
    assert!(
        issue.layer.contains("AXON__GATEWAY__ALLOWED_PRIVATE_HOSTS"),
        "{}",
        issue.layer
    );
    assert!(issue.message.contains("wildcard"), "{}", issue.message);
}

#[test]
fn env_lists_split_on_commas_and_trim() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__AUTH__OIDC__AUDIENCES", " a , b ");
    set(&mut vars, "AXON__AUTH__OIDC__SCOPES", "");
    set(&mut vars, "AXON__CRYPTO__KEYS", "v2:AAAA+/==,v1:BBBB");
    let settings = loaded(&vars).settings;
    assert_eq!(settings.auth.oidc.audiences, ["a", "b"]);
    assert_eq!(settings.auth.oidc.scopes, Vec::<String>::new());
    let keys: Vec<&str> = settings
        .crypto
        .keys
        .iter()
        .map(ExposeSecret::expose_secret)
        .collect();
    assert_eq!(keys, ["v2:AAAA+/==", "v1:BBBB"]);

    set(&mut vars, "AXON__AUTH__OIDC__AUDIENCES", "a,,b");
    let (issue, _) = issue_for(&vars, "auth.oidc.audiences");
    assert_eq!(issue.message, "empty list entry");
    assert!(issue.layer.contains("AXON__AUTH__OIDC__AUDIENCES"));
}

#[test]
fn empty_env_scalar_counts_as_unset() {
    let dir = config_dir();
    write(
        &dir,
        "local.toml",
        "[auth.bootstrap]\nadmin_email = \"admin@axongw.dev\"\n",
    );
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__AUTH__OIDC__ISSUER", "");
    set(&mut vars, "AXON__AUTH__BOOTSTRAP__ADMIN_EMAIL", "");
    let auth = loaded(&vars).settings.auth;
    assert_eq!(
        auth.oidc.issuer.unwrap().as_str(),
        "https://axongw.local:44400/"
    );
    assert_eq!(
        auth.bootstrap.admin_email.as_deref(),
        Some("admin@axongw.dev")
    );
}

#[test]
fn file_variant_trims_one_newline_and_wins() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__LOG__LEVEL", "error");
    for contents in ["trace\n", "trace\r\n"] {
        let path = write(&dir, "level", contents);
        set(&mut vars, "AXON__LOG__LEVEL__FILE", &path);
        assert_eq!(loaded(&vars).settings.log.level, "trace", "{contents:?}");
    }

    let path = write(&dir, "subject", "x\n\n");
    set(
        &mut vars,
        "AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT__FILE",
        &path,
    );
    assert_eq!(
        loaded(&vars)
            .settings
            .auth
            .bootstrap
            .admin_subject
            .as_deref(),
        Some("x\n")
    );
}

#[test]
fn missing_value_file_names_variable_and_path() {
    let dir = config_dir();
    let path = path_of(&dir, "absent");
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__LOG__LEVEL__FILE", &path);
    let error = failure(&vars);
    assert!(matches!(error, ConfigError::ValueFile { .. }), "{error:?}");
    let text = error.to_string();
    assert!(text.contains("AXON__LOG__LEVEL__FILE"), "{text}");
    assert!(text.contains(&path), "{text}");
}

#[test]
fn secrets_file_missing_names_the_variable_and_vault_unpack() {
    let dir = config_dir();
    let path = path_of(&dir, "axon.env");
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON_SECRETS_FILE", &path);
    let error = failure(&vars);
    assert!(
        matches!(error, ConfigError::SecretsFileMissing { .. }),
        "{error:?}"
    );
    let text = error.to_string();
    for needle in ["AXON_SECRETS_FILE", path.as_str(), "vault unpack"] {
        assert!(text.contains(needle), "{text}");
    }
}

#[test]
fn secrets_file_syntax_error_names_the_line_not_its_text() {
    let dir = config_dir();
    let path = write(
        &dir,
        "axon.env",
        "AXON__LOG__LEVEL=info\nBROKEN LINE sentinel-SECRET\nAXON__AUDIT__RETENTION=1d\n",
    );
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON_SECRETS_FILE", &path);
    let error = failure(&vars);
    assert!(
        matches!(error, ConfigError::SecretsFileSyntax { line: 2, .. }),
        "{error:?}"
    );
    assert_never_prints(&error, "sentinel-SECRET");
}

/// `dotenvy` reports only the value of a bad value, cuts a trailing comment off the line and spans
/// several lines for an open quote.
#[test]
fn secrets_file_syntax_error_finds_the_line_from_a_part_of_it() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    for (contents, expected) in [
        ("A=1\nB=sentinel two\nC=3\n", 2),
        ("A=1\nB=sentinel two # note\nC=3\n", 2),
        ("A=1\nBROKEN sentinel # note\nC=3\n", 2),
        ("A=1\r\n\r\nB=\"sentinel\" two\r\n", 3),
        ("A=1\nB=\"sentinel\nC=3\n", 2),
    ] {
        let path = write(&dir, "axon.env", contents);
        set(&mut vars, "AXON_SECRETS_FILE", &path);
        let error = failure(&vars);
        assert!(
            matches!(error, ConfigError::SecretsFileSyntax { line, .. } if line == expected),
            "{contents:?} gave {error:?}"
        );
        assert_never_prints(&error, "sentinel");
    }
}

#[test]
fn secrets_file_refuses_file_variants() {
    let dir = config_dir();
    let path = write(&dir, "axon.env", "AXON__LOG__LEVEL__FILE=level\n");
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON_SECRETS_FILE", &path);
    let (issue, _) = issue_for(&vars, "AXON__LOG__LEVEL__FILE");
    assert_eq!(
        issue.message,
        "__FILE variants are read from the environment only"
    );
    assert!(issue.layer.contains("axon.env"), "{}", issue.layer);
}

/// A secret set under the wrong key, such as a mode, is not a variant of it.
#[test]
fn an_unknown_variant_never_echoes_the_value() {
    let dir = config_dir();
    for (variable, key, expected) in [
        ("AXON__AUTH__MODE", "auth.mode", "`oidc`, `api_key`"),
        ("AXON__LOG__FORMAT", "log.format", "`pretty`, `json`"),
    ] {
        let mut vars = base_vars(&dir);
        set(&mut vars, variable, "pw-SENTINEL");
        let (issue, error) = issue_for(&vars, key);
        assert_eq!(
            issue.message,
            format!("unknown variant, expected one of {expected}")
        );
        assert_eq!(issue.layer, format!("environment variable {variable}"));
        assert_never_prints(&error, "pw-SENTINEL");
    }
}

/// Windows editors put a byte order mark in front of UTF-8 text.
#[test]
fn a_byte_order_mark_is_not_part_of_a_file() {
    let dir = config_dir();
    let secrets = write(&dir, "axon.env", "\u{feff}AXON__LOG__LEVEL=error\n");
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON_SECRETS_FILE", &secrets);
    assert_eq!(loaded(&vars).settings.log.level, "error");

    let value = write(&dir, "level", "\u{feff}off\r\n");
    set(&mut vars, "AXON__LOG__LEVEL__FILE", &value);
    assert_eq!(loaded(&vars).settings.log.level, "off");

    write(&dir, "axon.env", "\u{feff}BROKEN sentinel-SECRET\nA=1\n");
    let error = failure(&vars);
    assert!(
        matches!(error, ConfigError::SecretsFileSyntax { line: 1, .. }),
        "{error:?}"
    );
    assert_never_prints(&error, "sentinel-SECRET");
}

#[test]
fn an_unreadable_secrets_file_is_named_as_one() {
    let dir = config_dir();
    let binary = dir.path().join("binary.env");
    fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
    let directory = dir.path().join("directory.env");
    fs::create_dir(&directory).unwrap();
    for path in [binary, directory] {
        let mut vars = base_vars(&dir);
        set(&mut vars, "AXON_SECRETS_FILE", path.to_str().unwrap());
        let error = failure(&vars);
        assert!(
            matches!(&error, ConfigError::SecretsFile { path: named, .. } if *named == path),
            "{error:?}"
        );
        let prefix = format!("secrets file {}: ", path.display());
        assert!(error.to_string().starts_with(&prefix), "{error}");
    }
}

#[test]
fn unknown_keys_name_their_own_layer() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__DATABASE__PASWORD", "x");
    let (issue, _) = issue_for(&vars, "database.pasword");
    assert!(
        issue.layer.contains("AXON__DATABASE__PASWORD"),
        "{}",
        issue.layer
    );

    vars.remove("AXON__DATABASE__PASWORD");
    write(&dir, "local.toml", "[log]\ncolor = true\n");
    let (issue, _) = issue_for(&vars, "log.color");
    assert!(issue.layer.contains("local.toml"), "{}", issue.layer);
}

#[test]
fn invalid_values_name_key_and_layer() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__SERVER__API_BIND", "nope");
    let (issue, _) = issue_for(&vars, "server.api_bind");
    assert!(
        issue.layer.contains("AXON__SERVER__API_BIND"),
        "{}",
        issue.layer
    );

    vars.remove("AXON__SERVER__API_BIND");
    write(&dir, "local.toml", "[database]\nmax_connections = 0\n");
    let (issue, _) = issue_for(&vars, "database.max_connections");
    assert!(issue.layer.contains("local.toml"), "{}", issue.layer);
}

#[test]
fn missing_default_toml_is_an_error() {
    let dir = TempDir::new().unwrap();
    let error = failure(&base_vars(&dir));
    let ConfigError::ConfigFile { path, .. } = &error else {
        panic!("expected `ConfigFile`, got {error:?}");
    };
    assert_eq!(path, &dir.path().join("default.toml"));
    assert!(error.to_string().contains("default.toml"));
}

#[test]
fn toml_syntax_error_never_echoes_the_line() {
    let dir = config_dir();
    write(
        &dir,
        "local.toml",
        "[database]\npassword = \"sentinel-SECRET\n",
    );
    let error = failure(&base_vars(&dir));
    assert!(matches!(error, ConfigError::ConfigFile { .. }), "{error:?}");
    let text = error.to_string();
    assert!(text.contains("local.toml"), "{text}");
    assert!(text.contains("line 2"), "{text}");
    assert_never_prints(&error, "sentinel-SECRET");
}

#[test]
fn missing_keys_are_reported_as_not_set() {
    let dir = config_dir();
    let mut vars = deployed_vars(&dir, "qa");
    vars.remove("AXON__DATABASE__URL");
    let (issue, error) = issue_for(&vars, "database.url");
    assert_eq!(issue.layer, "not set");
    assert!(!error.to_string().contains("default.toml"), "{error}");
}

#[test]
fn unparsable_url_never_echoes_its_text() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(
        &mut vars,
        "AXON__DATABASE__URL",
        "postgres://u:pw-SENTINEL/x@h/db",
    );
    let (issue, error) = issue_for(&vars, "database.url");
    assert!(
        issue.layer.contains("AXON__DATABASE__URL"),
        "{}",
        issue.layer
    );
    assert_eq!(issue.message, "is not a valid URL");
    assert_never_prints(&error, "pw-SENTINEL");
}

#[test]
fn wrong_type_secret_never_echoes_it() {
    let dir = config_dir();
    write(&dir, "local.toml", "[database]\npassword = 987654321\n");
    let mut vars = base_vars(&dir);
    vars.remove("AXON__DATABASE__PASSWORD");
    let (issue, error) = issue_for(&vars, "database.password");
    assert!(issue.layer.contains("local.toml"), "{}", issue.layer);
    assert!(
        issue.message.starts_with("invalid type"),
        "{}",
        issue.message
    );
    assert_never_prints(&error, "987654321");
}

#[test]
fn relative_paths_resolve_against_the_file_that_sets_them() {
    let root = TempDir::new().unwrap();
    // As deep as in the source tree, so that the committed `../../docker/…` paths stay inside it.
    let dir = root.path().join("backend/config");
    copy_committed(&dir);
    let certificates = root.path().join("docker/shared/nginx/certs");
    fs::create_dir_all(&certificates).unwrap();
    fs::write(certificates.join("axon-dev-ca.crt"), "certificate").unwrap();
    let mut vars = base_vars(&root);
    set(&mut vars, "AXON_CONFIG_DIR", dir.to_str().unwrap());
    vars.remove("AXON__HTTP__EXTRA_CA_FILES");
    let settings = loaded(&vars).settings;
    let certificate = settings.server.tls.cert_path.unwrap();
    assert!(certificate.from_file());
    assert_eq!(
        certificate.resolved(),
        dir.join("../../docker/shared/nginx/certs/axongw.local.crt")
    );
    assert_eq!(
        settings.http.extra_ca_files[0].resolved(),
        dir.join("../../docker/shared/nginx/certs/axon-dev-ca.crt")
    );

    let absolute = write(&root, "ca.crt", "certificate");
    set(&mut vars, "AXON__HTTP__EXTRA_CA_FILES", &absolute);
    let settings = loaded(&vars).settings;
    let authority = &settings.http.extra_ca_files[0];
    assert!(!authority.from_file());
    assert_eq!(authority.resolved(), Path::new(&absolute));

    // A variable's relative path is taken as written, against no directory, and so is refused.
    set(&mut vars, "AXON__HTTP__EXTRA_CA_FILES", "certs/ca.crt");
    let (issue, _) = issue_for(&vars, "http.extra_ca_files");
    assert_eq!(
        issue.message,
        "must be an absolute path when set outside a TOML file"
    );
}

#[test]
fn trusted_proxies_take_a_cidr_or_a_bare_address() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(
        &mut vars,
        "AXON__SERVER__TRUSTED_PROXIES",
        "10.0.0.0/8,172.31.0.10,::1",
    );
    let proxies: Vec<String> = loaded(&vars)
        .settings
        .server
        .trusted_proxies
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(proxies, ["10.0.0.0/8", "172.31.0.10/32", "::1/128"]);

    set(&mut vars, "AXON__SERVER__TRUSTED_PROXIES", "10.0.0.0/33");
    let (issue, _) = issue_for(&vars, "server.trusted_proxies.0");
    assert!(
        issue.layer.ends_with("AXON__SERVER__TRUSTED_PROXIES"),
        "{}",
        issue.layer
    );
}

#[test]
fn empty_name_segments_are_malformed() {
    let dir = config_dir();
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__LOG__", "x");
    let (issue, _) = issue_for(&vars, "AXON__LOG__");
    assert_eq!(issue.message, "malformed variable name");

    vars.remove("AXON__LOG__");
    // A `.` would read as one more level in the key of an issue.
    set(&mut vars, "AXON__LOG.LEVEL", "x");
    let (issue, _) = issue_for(&vars, "AXON__LOG.LEVEL");
    assert_eq!(issue.message, "malformed variable name");
    assert_eq!(issue.layer, "environment variable AXON__LOG.LEVEL");

    vars.remove("AXON__LOG.LEVEL");
    set(&mut vars, "AXON__LOG", "x");
    set(&mut vars, "AXON__LOG__LEVEL", "info");
    let (issue, _) = issue_for(&vars, "AXON__LOG__LEVEL");
    assert_eq!(issue.message, "conflicts with a value for a whole section");
}

/// The key of an error stops at the first unknown or wrong level, so the variable is not rebuilt
/// from it.
#[test]
fn a_misspelled_variable_is_named_as_it_was_set() {
    let dir = config_dir();
    for (name, key) in [
        ("AXON__DATABSE__PASSWORD", "databse"),
        ("AXON__AUTH__OIDCC__ISSUER", "auth.oidcc"),
        ("AXON__LOG__LEVEL__EXTRA", "log.level"),
        ("AXON__database__pasword", "database.pasword"),
        ("AXON__DATABASE__1", "database.1"),
    ] {
        let mut vars = base_vars(&dir);
        set(&mut vars, name, "x");
        let (issue, _) = issue_for(&vars, key);
        assert_eq!(issue.layer, format!("environment variable {name}"));
    }

    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__DATABSE__PASSWORD", "x");
    set(&mut vars, "AXON__DATABSE__USERNAME", "x");
    set(&mut vars, "AXON__DATABSE__URL", "");
    let (issue, _) = issue_for(&vars, "databse");
    assert_eq!(
        issue.layer,
        "environment variable AXON__DATABSE__PASSWORD, AXON__DATABSE__USERNAME"
    );
}

#[test]
fn a_misspelled_file_variant_is_named_as_it_was_set() {
    let dir = config_dir();
    let path = write(&dir, "value", "x\n");
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON__DATABSE__PASSWORD__FILE", &path);
    let (issue, _) = issue_for(&vars, "databse");
    assert_eq!(
        issue.layer,
        "file named by environment variable AXON__DATABSE__PASSWORD__FILE"
    );
}

#[test]
fn a_misspelled_secrets_file_entry_is_named_as_it_was_written() {
    let dir = config_dir();
    let path = write(&dir, "axon.env", "AXON__DATABSE__PASSWORD=x\n");
    let mut vars = base_vars(&dir);
    set(&mut vars, "AXON_SECRETS_FILE", &path);
    let (issue, _) = issue_for(&vars, "databse");
    assert_eq!(
        issue.layer,
        format!("secrets file {path} AXON__DATABSE__PASSWORD")
    );
}

#[test]
fn deploy_env_examples_are_complete() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    for env_name in ["qa", "production"] {
        let dir = config_dir();
        let example_path = repo_root
            .join("deploy/env")
            .join(format!("{env_name}.env.example"));
        let base = base_vars(&dir);
        let mut vars = common::Vars::new();
        for item in dotenvy::from_path_iter(&example_path).unwrap() {
            let (key, value) = item.unwrap();
            vars.insert(key, value);
        }
        vars.remove("AXON_SECRETS_FILE");
        set(&mut vars, "AXON_CONFIG_DIR", dir.path().to_str().unwrap());
        for key in [
            "AXON__DATABASE__USERNAME",
            "AXON__DATABASE__PASSWORD",
            "AXON__CRYPTO__KEYS",
        ] {
            set(&mut vars, key, base.get(key).unwrap());
        }

        let err = failure(&vars);
        let mut issue_keys: Vec<String> = common::issues(&err)
            .into_iter()
            .map(|issue| issue.key)
            .collect();
        issue_keys.sort();
        assert_eq!(
            issue_keys,
            [
                "auth.oidc.audiences",
                "auth.oidc.issuer",
                "auth.oidc.web_client_id",
                "server.public_url",
                "server.web_url",
            ],
            "{env_name}: unexpected issues for unmodified example"
        );

        let mut oidc_vars = vars.clone();
        set(
            &mut oidc_vars,
            "AXON__SERVER__PUBLIC_URL",
            "https://api.example.com",
        );
        set(
            &mut oidc_vars,
            "AXON__SERVER__WEB_URL",
            "https://app.example.com",
        );
        set(
            &mut oidc_vars,
            "AXON__AUTH__OIDC__ISSUER",
            "https://id.example.com",
        );
        set(&mut oidc_vars, "AXON__AUTH__OIDC__AUDIENCES", "axon-api");
        set(
            &mut oidc_vars,
            "AXON__AUTH__OIDC__WEB_CLIENT_ID",
            "axon-web",
        );
        let settings = loaded(&oidc_vars).settings;
        assert!(settings.server.api_bind.ip().is_loopback(), "{env_name}");
        assert!(settings.server.worker_bind.ip().is_loopback(), "{env_name}");
        let proxies: Vec<String> = settings
            .server
            .trusted_proxies
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(proxies, ["127.0.0.1/32"], "{env_name}");

        let mut api_key_vars = vars;
        set(&mut api_key_vars, "AXON__AUTH__MODE", "api_key");
        set(
            &mut api_key_vars,
            "AXON__AUTH__API_KEY",
            "axk_0123456789abcdefghijklmnopqrstuvwxyzABCDEFG",
        );
        set(
            &mut api_key_vars,
            "AXON__SERVER__PUBLIC_URL",
            "https://api.example.com",
        );
        set(
            &mut api_key_vars,
            "AXON__SERVER__WEB_URL",
            "https://app.example.com",
        );
        let _ = loaded(&api_key_vars);
    }
}

/// Adds the variable and the value of every setting under `value`: a table is a level, anything
/// else a setting.
fn variables(value: &serde_json::Value, name: &str, into: &mut BTreeMap<String, String>) {
    match value {
        serde_json::Value::Object(table) => {
            for (key, value) in table {
                variables(
                    value,
                    &format!("{name}__{}", key.to_ascii_uppercase()),
                    into,
                );
            }
        }
        value => {
            into.insert(name.to_owned(), spelled(value));
        }
    }
}

/// A value as `docs/configuration.md` writes it in the Default column.
fn spelled(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Array(list) if !list.is_empty() => {
            list.iter().map(spelled).collect::<Vec<_>>().join(", ")
        }
        other => other.to_string(),
    }
}

#[test]
fn configuration_md_lists_every_setting_and_default() {
    let settings = loaded(&base_vars(&config_dir())).settings;
    let mut expected = BTreeMap::new();
    variables(&settings.redacted(), "AXON", &mut expected);
    let default_toml = concat!(env!("CARGO_MANIFEST_DIR"), "/../../config/default.toml");
    let default_toml: serde_json::Value = Figment::from(Toml::file_exact(default_toml))
        .extract()
        .unwrap();
    let mut defaults = BTreeMap::new();
    variables(&default_toml, "AXON", &mut defaults);

    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../docs/configuration.md"
    );
    let text = fs::read_to_string(path).unwrap();
    // The key, the variable and the default are the first three cells of a row.
    let rows: Vec<(String, String, String)> = text
        .lines()
        .filter_map(|line| {
            let mut cells = line
                .strip_prefix('|')?
                .split('|')
                .map(|cell| cell.trim().trim_matches('`'));
            let (key, variable, default) = (cells.next()?, cells.next()?, cells.next()?);
            variable
                .starts_with("AXON__")
                .then(|| (key.to_owned(), variable.to_owned(), default.to_owned()))
        })
        .collect();
    for (key, variable, default) in &rows {
        let spelled = format!("AXON__{}", key.replace('.', "__").to_ascii_uppercase());
        assert_eq!(&spelled, variable, "the row of {key}");
        let expected = defaults.get(variable).map_or("none", String::as_str);
        assert_eq!(default, expected, "the default of {key}");
    }
    let documented: BTreeSet<String> = rows.into_iter().map(|(_, variable, _)| variable).collect();
    let expected: BTreeSet<String> = expected.into_keys().collect();
    assert_eq!(documented, expected);
}

/// nginx must let axon refuse a body or end a call itself, so that the client gets axon's error
/// and not nginx's HTML page.
#[test]
fn nginx_allows_more_than_the_gateway_limits() {
    let conf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docker/shared/nginx/app.conf");
    let conf = fs::read_to_string(conf).unwrap();
    let (_, block) = conf.split_once("location /v1/ {").unwrap();
    let (block, _) = block.split_once('}').unwrap();
    let number = |directive: &str, unit: &str| -> u64 {
        block
            .lines()
            .find_map(|line| line.trim().strip_prefix(directive)?.strip_suffix(';'))
            .and_then(|value| value.trim().strip_suffix(unit)?.parse().ok())
            .unwrap_or_else(|| panic!("location /v1/ needs `{directive} <number>{unit};`"))
    };
    let body_bytes = number("client_max_body_size", "m") * 1024 * 1024;
    let read_timeout = Duration::from_secs(number("proxy_read_timeout", "s"));

    let dir = config_dir();
    let gateway = loaded(&base_vars(&dir)).settings.gateway;
    assert!(body_bytes > u64::try_from(gateway.max_body_bytes).unwrap());
    assert!(read_timeout > gateway.total_timeout);
    // 120 s is the `body_read_timeout` of `axon-api`, which is no setting.
    assert!(number("client_body_timeout", "s") > 120);
    // Otherwise nginx keeps a slow body to itself, and axon can neither time it out nor refuse it.
    assert!(
        block
            .lines()
            .any(|line| line.trim() == "proxy_request_buffering off;")
    );
}
