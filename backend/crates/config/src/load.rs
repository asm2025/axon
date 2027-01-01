//! Merging the six layers into `Settings`, and naming the key and the layer of what is wrong.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use figment::error::Kind;
use figment::providers::{Format, Toml};
use figment::{Figment, Metadata, Profile, Provider, Source};

use crate::settings::INVALID_URL;
use crate::sources::{self, Layer};
use crate::validate::validate;
use crate::{BuildProfile, ConfigError, ConfigIssue, Environment, Settings};

/// The settings whose values a message must never repeat.
pub(crate) const SECRET_KEYS: &[&str] = &[
    "database.username",
    "database.password",
    "database.url",
    "auth.api_key",
    "crypto.keys",
];

/// A configuration that loaded.
#[derive(Debug)]
pub struct LoadedConfig {
    pub environment: Environment,
    pub settings: Settings,
    /// What the operator should be told once logging is up.
    pub warnings: Vec<String>,
}

/// The configuration that the variables `vars` select, from these layers, each overriding the ones
/// before it: `default.toml`, `<env>.toml`, `local.toml` (development only), the secrets file, the
/// `AXON__` variables and their `__FILE` variants. A list replaces the list of an earlier layer.
///
/// The TOML files are read from `AXON_CONFIG_DIR`, by default `backend/config` of the source tree
/// the binary was built from. A `default.toml` that cannot be opened there asks for the variable.
///
/// # Errors
///
/// Returns `ConfigError` when `AXON_ENV` does not select an environment, when a file that is named
/// or required cannot be read or parsed, and `ConfigError::Invalid` when a variable or a value is
/// wrong or the settings break a rule. No error holds a secret value or the text of a line.
pub fn load(
    vars: &BTreeMap<String, String>,
    build: BuildProfile,
) -> Result<LoadedConfig, ConfigError> {
    let value = |name: &str| {
        vars.get(name)
            .map(String::as_str)
            .filter(|value| !value.is_empty())
    };
    let environment = Environment::resolve(value("AXON_ENV"), build)?;
    let config_dir = value("AXON_CONFIG_DIR");
    let dir = config_dir.map_or_else(source_config_dir, PathBuf::from);
    let mut warnings = Vec::new();
    let mut issues = Vec::new();

    let mut figment = Figment::new()
        .merge(default_layer(&dir, config_dir.is_some())?)
        .merge(toml_layer(dir.join(format!("{environment}.toml")))?);
    let local = dir.join("local.toml");
    // A file whose existence cannot be told is read, so that the failure is reported.
    if local.try_exists().unwrap_or(true) {
        if environment.is_development() {
            figment = figment.merge(toml_layer(local)?);
        } else {
            warnings.push("local.toml is ignored outside development".to_owned());
        }
    }
    if let Some(path) = value("AXON_SECRETS_FILE") {
        figment = figment.merge(sources::secrets_file(path, &mut issues)?);
    }
    figment = figment.merge(sources::variables(vars, &mut issues));
    figment = figment.merge(sources::value_files(vars, &mut issues)?);
    if !issues.is_empty() {
        return Err(ConfigError::Invalid(issues));
    }

    let settings: Settings = figment.extract_lossy().map_err(|errors| {
        ConfigError::Invalid(
            errors
                .into_iter()
                .map(|error| issue(&figment, &error))
                .collect(),
        )
    })?;
    let issues: Vec<ConfigIssue> = validate(&settings, environment, &mut warnings)
        .into_iter()
        .map(|(key, message)| broken_rule(&figment, &key, message))
        .collect();
    if !issues.is_empty() {
        return Err(ConfigError::Invalid(issues));
    }
    Ok(LoadedConfig {
        environment,
        settings,
        warnings,
    })
}

/// `backend/config` of the source tree this crate was built in.
fn source_config_dir() -> PathBuf {
    // This crate is `backend/crates/config`.
    let backend = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2);
    backend.map_or_else(|| PathBuf::from("config"), |backend| backend.join("config"))
}

/// The layer of `default.toml` in `dir`, which `AXON_CONFIG_DIR` named or not. A deployed binary
/// has no source tree, so a file that cannot be opened in the unnamed one asks for the variable.
fn default_layer(dir: &Path, named: bool) -> Result<Layer, ConfigError> {
    let path = dir.join("default.toml");
    if !named && let Err(error) = fs::File::open(&path) {
        return Err(ConfigError::ConfigFile {
            reason: format!("{error}; set AXON_CONFIG_DIR"),
            path,
        });
    }
    toml_layer(path)
}

/// The layer of the TOML file at `path`, which must exist. It is parsed here, once, so that a
/// syntax error cannot reach a message with the line it quotes.
fn toml_layer(path: PathBuf) -> Result<Layer, ConfigError> {
    // `figment` reports an unreadable file as it does a syntax error.
    if let Err(error) = fs::File::open(&path) {
        return Err(ConfigError::ConfigFile {
            reason: error.to_string(),
            path,
        });
    }
    let file = Toml::file_exact(&path);
    match file.data() {
        Ok(data) => Ok(Layer {
            metadata: file.metadata(),
            data,
        }),
        Err(error) => Err(ConfigError::ConfigFile {
            reason: toml_reason(&error),
            path,
        }),
    }
}

/// `figment` carries the whole report of the TOML parser, which quotes the offending line. Only the
/// first line of it, which names the position, is safe to repeat.
fn toml_reason(error: &figment::Error) -> String {
    let position = match &error.kind {
        Kind::Message(report) => report
            .lines()
            .next()
            .filter(|line| line.starts_with("TOML parse error at ")),
        _ => None,
    };
    position.unwrap_or("is not valid TOML").to_owned()
}

fn issue(figment: &Figment, error: &figment::Error) -> ConfigIssue {
    let mut path = error.path.clone();
    // `serde` reports a missing field against its table. The path of an unknown one already ends
    // with it.
    if let Kind::MissingField(field) = &error.kind {
        path.push(field.to_string());
    }
    let key = path.join(".");
    let layer = if error.missing() {
        "not set".to_owned()
    } else {
        // The error's own metadata is that of the enclosing table, which the first layer set.
        let metadata = figment.find_metadata(&key).or(error.metadata.as_ref());
        layer_name(metadata, &path)
    };
    ConfigIssue {
        message: message(&key, &error.kind),
        key,
        layer,
    }
}

/// The issue for a rule that the value at `key` breaks.
fn broken_rule(figment: &Figment, key: &str, message: String) -> ConfigIssue {
    let layer = figment.find_metadata(key).map_or_else(
        || "not set".to_owned(),
        |metadata| {
            let path: Vec<String> = key.split('.').map(str::to_owned).collect();
            layer_name(Some(metadata), &path)
        },
    );
    ConfigIssue {
        key: key.to_owned(),
        layer,
        message,
    }
}

/// A file by its path; any other layer by its name and the variables that set `path`.
fn layer_name(metadata: Option<&Metadata>, path: &[String]) -> String {
    let Some(metadata) = metadata else {
        return "an unknown layer".to_owned();
    };
    if let Some(file) = metadata.source.as_ref().and_then(Source::file_path) {
        return file.display().to_string();
    }
    format!(
        "{} {}",
        metadata.name,
        metadata.interpolate(&Profile::Default, path)
    )
}

/// What is wrong, without the value: `figment`'s own text prints it for a wrong type or value.
fn message(key: &str, kind: &Kind) -> String {
    match kind {
        Kind::InvalidType(_, expected) => format!("invalid type, expected {expected}"),
        Kind::InvalidValue(_, expected) => format!("invalid value, expected {expected}"),
        Kind::InvalidLength(_, expected) => format!("invalid length, expected {expected}"),
        Kind::UnknownVariant(_, expected) => {
            format!(
                "unknown variant, expected one of `{}`",
                expected.join("`, `")
            )
        }
        // A deserializer of another crate may repeat its input.
        Kind::Message(text) if text != INVALID_URL && is_secret(key) => "is not valid".to_owned(),
        other => other.to_string(),
    }
}

/// Whether `key` is one of `SECRET_KEYS` or lies under one.
fn is_secret(key: &str) -> bool {
    SECRET_KEYS.iter().any(|secret| {
        key.strip_prefix(secret)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    })
}

#[cfg(test)]
mod tests {
    use std::path::Component;

    use super::*;

    #[test]
    fn the_default_config_dir_is_that_of_the_source_tree() {
        let dir = source_config_dir();
        assert!(dir.ends_with("backend/config"), "{}", dir.display());
        assert!(
            !dir.components().any(|part| part == Component::ParentDir),
            "{}",
            dir.display()
        );
        assert!(dir.join("default.toml").is_file(), "{}", dir.display());
    }

    #[test]
    fn a_missing_default_toml_asks_for_the_config_dir_when_it_is_not_named() {
        let dir = Path::new("no-such-directory");
        for (named, asks) in [(false, true), (true, false)] {
            let error = default_layer(dir, named).err().unwrap();
            assert!(
                matches!(&error, ConfigError::ConfigFile { path, .. } if path.ends_with("default.toml")),
                "{error:?}"
            );
            assert_eq!(
                error.to_string().ends_with("; set AXON_CONFIG_DIR"),
                asks,
                "{error}"
            );
        }
    }
}
