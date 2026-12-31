//! The environment-like layers: the secrets file, the `AXON__` variables and their `__FILE`
//! variants.
//!
//! `dotenvy` substitutes `$NAME` and `${NAME}` in the values of the secrets file, reading the
//! process environment. Vault values are base62 and base64 and never hold `$`, and Docker's
//! `env_file:` interpolates the same way, so the two readings of one file agree. Tests write no `$`
//! into a secrets file, so they do not depend on the process environment.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use figment::value::{Dict, Map, Value};
use figment::{Metadata, Profile, Provider};

use crate::{ConfigError, ConfigIssue};

/// The settings whose variables hold a comma-separated list.
pub(crate) const LIST_KEYS: &[&str] = &[
    "auth.oidc.audiences",
    "auth.oidc.scopes",
    "auth.oidc.algorithms",
    "server.cors.allowed_origins",
    "server.trusted_proxies",
    "http.extra_ca_files",
    "gateway.allowed_private_hosts",
    "crypto.keys",
];

const PREFIX: &str = "AXON__";
const FILE_SUFFIX: &str = "__FILE";

/// One layer of the configuration: its values and where they came from.
pub(crate) struct Layer {
    pub(crate) metadata: Metadata,
    pub(crate) data: Map<Profile, Dict>,
}

impl Provider for Layer {
    fn metadata(&self) -> Metadata {
        self.metadata.clone()
    }

    fn data(&self) -> Result<Map<Profile, Dict>, figment::Error> {
        Ok(self.data.clone())
    }
}

/// One variable of an environment-like layer.
struct Variable {
    /// The name as written.
    name: String,
    /// The name without `AXON__` and, for a `__FILE` variant, without that suffix.
    setting: String,
    value: String,
}

/// The layer of the secrets file at `path`, which is never loaded into the process environment.
pub(crate) fn secrets_file(
    path: &str,
    issues: &mut Vec<ConfigIssue>,
) -> Result<Layer, ConfigError> {
    let path = PathBuf::from(path);
    let contents = fs::read_to_string(&path).map_err(|error| secrets_read_error(&path, &error))?;
    // `dotenvy`'s iterator takes a byte order mark for the start of the first name.
    let contents = without_bom(&contents);
    let entries = dotenvy::from_read_iter(contents.as_bytes())
        .collect::<Result<BTreeMap<String, String>, _>>()
        .map_err(|error| secrets_error(&path, contents, error))?;
    let label = format!("secrets file {}", path.display());
    let mut variables = Vec::new();
    for (name, value) in entries {
        let Some(setting) = name.strip_prefix(PREFIX) else {
            continue;
        };
        if name.ends_with(FILE_SUFFIX) {
            issues.push(ConfigIssue {
                key: name.clone(),
                layer: format!("{label} {name}"),
                message: "__FILE variants are read from the environment only".to_owned(),
            });
            continue;
        }
        variables.push(Variable {
            setting: setting.to_owned(),
            name,
            value,
        });
    }
    let source = Some(label.clone());
    Ok(layer(label, source, "", variables, issues))
}

/// The layer of the `AXON__` variables that are not `__FILE` variants.
pub(crate) fn variables(vars: &BTreeMap<String, String>, issues: &mut Vec<ConfigIssue>) -> Layer {
    let variables = vars
        .iter()
        .filter(|(name, _)| !name.ends_with(FILE_SUFFIX))
        .filter_map(|(name, value)| {
            Some(Variable {
                name: name.clone(),
                setting: name.strip_prefix(PREFIX)?.to_owned(),
                value: value.clone(),
            })
        })
        .collect();
    layer(
        "environment variable".to_owned(),
        None,
        "",
        variables,
        issues,
    )
}

/// The layer of the `AXON__…__FILE` variables, each read from the file it names. An empty one is
/// unset.
pub(crate) fn value_files(
    vars: &BTreeMap<String, String>,
    issues: &mut Vec<ConfigIssue>,
) -> Result<Layer, ConfigError> {
    let mut variables = Vec::new();
    for (name, path) in vars {
        let Some(setting) = name.strip_prefix(PREFIX) else {
            continue;
        };
        if !name.ends_with(FILE_SUFFIX) || path.is_empty() {
            continue;
        }
        let contents = fs::read_to_string(path).map_err(|source| ConfigError::ValueFile {
            variable: name.clone(),
            path: PathBuf::from(path),
            source,
        })?;
        let mut value = without_bom(&contents).to_owned();
        if value.ends_with('\n') {
            value.pop();
            if value.ends_with('\r') {
                value.pop();
            }
        }
        variables.push(Variable {
            name: name.clone(),
            setting: setting
                .strip_suffix(FILE_SUFFIX)
                .unwrap_or_default()
                .to_owned(),
            value,
        });
    }
    Ok(layer(
        "file named by environment variable".to_owned(),
        None,
        FILE_SUFFIX,
        variables,
        issues,
    ))
}

/// Nests `variables` by the levels of their names. `suffix` ends every variable name of the layer.
fn layer(
    label: String,
    source: Option<String>,
    suffix: &'static str,
    variables: Vec<Variable>,
    issues: &mut Vec<ConfigIssue>,
) -> Layer {
    let mut dict = Dict::new();
    // The path and the written name of every variable in `dict`.
    let mut written = Vec::new();
    for Variable {
        name,
        setting,
        value,
    } in variables
    {
        let mut issue = |key: &str, message: &str| {
            issues.push(ConfigIssue {
                key: key.to_owned(),
                layer: format!("{label} {name}"),
                message: message.to_owned(),
            });
        };
        let path: Vec<String> = setting.split("__").map(str::to_ascii_lowercase).collect();
        // A `.` would read as one more level in the key of an issue.
        if path
            .iter()
            .any(|level| level.is_empty() || level.contains('.'))
        {
            issue(&name, "malformed variable name");
            continue;
        }
        let key = path.join(".");
        let value = if LIST_KEYS.contains(&key.as_str()) {
            let Some(list) = list(&value) else {
                issue(&key, "empty list entry");
                continue;
            };
            list
        } else if value.is_empty() {
            continue;
        } else {
            Value::from(value)
        };
        if !insert(&mut dict, &path, value) {
            issue(&name, "conflicts with a value for a whole section");
            continue;
        }
        written.push((path, name));
    }

    let mut metadata = Metadata::named(label)
        .interpolater(move |_: &Profile, keys: &[&str]| names_of(&written, keys, suffix));
    if let Some(source) = source {
        metadata = metadata.source(source);
    }
    Layer {
        metadata,
        data: Profile::Default.collect(dict),
    }
}

/// The names, as written, of the variables that set `keys` or something under it: an error stops at
/// the first unknown or wrong level, so a name cannot be rebuilt from its key. When no variable
/// matches, the name is rebuilt all the same.
fn names_of(written: &[(Vec<String>, String)], mut keys: &[&str], suffix: &str) -> String {
    loop {
        let names: Vec<&str> = written
            .iter()
            .filter(|(path, _)| {
                path.len() >= keys.len() && path.iter().zip(keys).all(|(level, key)| level == key)
            })
            .map(|(_, name)| name.as_str())
            .collect();
        if !names.is_empty() {
            return names.join(", ");
        }
        // The index of a list entry is not part of a name: a list is one variable.
        match keys.split_last() {
            Some((last, shorter)) if last.parse::<usize>().is_ok() => keys = shorter,
            _ => break,
        }
    }
    format!("{PREFIX}{}{suffix}", keys.join("__").to_ascii_uppercase())
}

/// The entries of a comma-separated value, or `None` when one of several is empty.
fn list(value: &str) -> Option<Value> {
    if value.is_empty() {
        return Some(Value::from(Vec::<Value>::new()));
    }
    value
        .split(',')
        .map(str::trim)
        .map(|entry| (!entry.is_empty()).then(|| Value::from(entry)))
        .collect::<Option<Vec<Value>>>()
        .map(Value::from)
}

/// Puts `value` at `path`. `false` when one name stands for both a value and a section.
fn insert(dict: &mut Dict, path: &[String], value: Value) -> bool {
    match path {
        [] => false,
        [leaf] => !matches!(dict.insert(leaf.clone(), value), Some(Value::Dict(..))),
        [head, rest @ ..] => {
            let section = dict
                .entry(head.clone())
                .or_insert_with(|| Value::from(Dict::new()));
            match section {
                Value::Dict(_, inner) => insert(inner, rest, value),
                _ => false,
            }
        }
    }
}

/// `contents` without the byte order mark that Windows editors put in front of UTF-8 text.
fn without_bom(contents: &str) -> &str {
    contents.strip_prefix('\u{feff}').unwrap_or(contents)
}

/// The error for a secrets file that cannot be read.
fn secrets_read_error(path: &Path, error: &io::Error) -> ConfigError {
    let path = path.to_path_buf();
    if error.kind() == io::ErrorKind::NotFound {
        ConfigError::SecretsFileMissing { path }
    } else {
        ConfigError::SecretsFile {
            path,
            reason: error.to_string(),
        }
    }
}

/// The error for the `contents` of a secrets file that `dotenvy` rejects. Its own error holds the
/// text of the line, so it is dropped here.
fn secrets_error(path: &Path, contents: &str, error: dotenvy::Error) -> ConfigError {
    let path = path.to_path_buf();
    match error {
        dotenvy::Error::LineParse(text, _) => ConfigError::SecretsFileSyntax {
            line: error_line(contents, &text),
            path,
        },
        _ => ConfigError::SecretsFile {
            path,
            reason: "cannot be parsed".to_owned(),
        },
    }
}

/// The number of the line of `contents` that `text`, from a `dotenvy` parse error, comes from, or
/// of the last line when none does.
fn error_line(contents: &str, text: &str) -> usize {
    let wanted = text.lines().next().unwrap_or_default().trim();
    contents
        .lines()
        .position(|line| comes_from(wanted, line.trim()))
        .map_or_else(|| contents.lines().count(), |index| index + 1)
}

/// Whether `text` is `line`, or its value, either of them without a trailing comment. `dotenvy`
/// reports the value alone when the value is at fault.
fn comes_from(text: &str, line: &str) -> bool {
    !text.is_empty()
        && line.match_indices(text).any(|(start, _)| {
            let before = line[..start].trim_end();
            let after = line[start + text.len()..].trim_start();
            (before.is_empty() || before.ends_with('='))
                && (after.is_empty() || after.starts_with('#'))
        })
}
