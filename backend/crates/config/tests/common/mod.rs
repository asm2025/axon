//! The config directory, the variables and the assertions that the integration tests share.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use axon_config::{BuildProfile, ConfigError, ConfigIssue, LoadedConfig, load};
use tempfile::TempDir;

pub type Vars = BTreeMap<String, String>;

const COMMITTED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../config");

/// Copies the committed files into the directory `into`, creating it first.
pub fn copy_committed(into: &Path) {
    fs::create_dir_all(into).unwrap();
    for name in [
        "default.toml",
        "development.toml",
        "qa.toml",
        "production.toml",
    ] {
        fs::copy(Path::new(COMMITTED).join(name), into.join(name)).unwrap();
    }
}

/// A config directory holding copies of the committed files.
pub fn config_dir() -> TempDir {
    let dir = TempDir::new().unwrap();
    copy_committed(dir.path());
    dir
}

pub fn path_of(dir: &TempDir, name: &str) -> String {
    dir.path().join(name).to_str().unwrap().to_owned()
}

/// Writes a file into `dir` and returns its path.
pub fn write(dir: &TempDir, name: &str, contents: &str) -> String {
    let path = path_of(dir, name);
    fs::write(&path, contents).unwrap();
    path
}

pub fn set(vars: &mut Vars, name: &str, value: &str) {
    vars.insert(name.to_owned(), value.to_owned());
}

/// The variables with which the committed files make a complete development configuration.
pub fn base_vars(dir: &TempDir) -> Vars {
    let mut vars = Vars::new();
    for (name, value) in [
        ("AXON_ENV", "development"),
        ("AXON__DATABASE__USERNAME", "axon"),
        ("AXON__DATABASE__PASSWORD", "test-password"),
        (
            "AXON__CRYPTO__KEYS",
            "v1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        ),
        ("AXON__SERVER__TLS__ENABLED", "false"),
        ("AXON__HTTP__EXTRA_CA_FILES", ""),
        ("AXON__AUTH__OIDC__AUDIENCES", "axon-api"),
        ("AXON__AUTH__OIDC__WEB_CLIENT_ID", "axon-web"),
    ] {
        set(&mut vars, name, value);
    }
    set(&mut vars, "AXON_CONFIG_DIR", dir.path().to_str().unwrap());
    vars
}

/// `base_vars` plus what a `qa` or `production` deployment sets itself.
pub fn deployed_vars(dir: &TempDir, environment: &str) -> Vars {
    let mut vars = base_vars(dir);
    for (name, value) in [
        ("AXON_ENV", environment),
        ("AXON__SERVER__PUBLIC_URL", "https://api.example.com"),
        ("AXON__SERVER__WEB_URL", "https://app.example.com"),
        ("AXON__DATABASE__URL", "postgres://db.example.com:5432/axon"),
        ("AXON__AUTH__OIDC__ISSUER", "https://id.example.com"),
    ] {
        set(&mut vars, name, value);
    }
    vars
}

pub fn loaded(vars: &Vars) -> LoadedConfig {
    load(vars, BuildProfile::Debug).unwrap()
}

pub fn failure(vars: &Vars) -> ConfigError {
    load(vars, BuildProfile::Debug).unwrap_err()
}

/// Every issue of `error`, which must be `Invalid`.
pub fn issues(error: &ConfigError) -> Vec<ConfigIssue> {
    let ConfigError::Invalid(issues) = error else {
        panic!("expected `Invalid`, got {error:?}");
    };
    issues.clone()
}

/// The issue for `key`, with the whole error it came in.
pub fn issue_for(vars: &Vars, key: &str) -> (ConfigIssue, ConfigError) {
    let error = failure(vars);
    let issues = issues(&error);
    let issue = issues
        .iter()
        .find(|issue| issue.key == key)
        .unwrap_or_else(|| panic!("no issue for {key} in {issues:?}"))
        .clone();
    (issue, error)
}

pub fn assert_never_prints(error: &ConfigError, sentinel: &str) {
    for text in [error.to_string(), format!("{error:?}")] {
        assert!(!text.contains(sentinel), "{text}");
    }
}
