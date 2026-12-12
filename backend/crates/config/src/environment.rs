//! Which environment the process runs in, and the variables it was started with.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;

use crate::ConfigError;

/// The environment the process runs in, selected by `AXON_ENV`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Environment {
    Development,
    Qa,
    Production,
}

impl Environment {
    /// The environment named by `value`, the content of `AXON_ENV`. Only the exact lowercase names
    /// count. An unset or empty value means `Development` in a `Debug` build.
    ///
    /// # Errors
    ///
    /// Returns `ConfigError::EnvironmentRequired` for an unset or empty value in a `Release` build,
    /// and `ConfigError::InvalidEnvironment` for any other value that is not an environment name.
    pub fn resolve(value: Option<&str>, build: BuildProfile) -> Result<Self, ConfigError> {
        match value {
            Some("development") => Ok(Self::Development),
            Some("qa") => Ok(Self::Qa),
            Some("production") => Ok(Self::Production),
            None | Some("") => match build {
                BuildProfile::Debug => Ok(Self::Development),
                BuildProfile::Release => Err(ConfigError::EnvironmentRequired),
            },
            Some(other) => Err(ConfigError::InvalidEnvironment {
                value: other.to_owned(),
            }),
        }
    }

    /// The name, as `AXON_ENV` spells it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Development => "development",
            Self::Qa => "qa",
            Self::Production => "production",
        }
    }

    /// Whether this is `Development`.
    #[must_use]
    pub const fn is_development(self) -> bool {
        matches!(self, Self::Development)
    }
}

impl fmt::Display for Environment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How the binary was built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildProfile {
    Debug,
    Release,
}

impl BuildProfile {
    /// The profile of this build: `Debug` when debug assertions are on.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(debug_assertions) {
            Self::Debug
        } else {
            Self::Release
        }
    }
}

/// The name `load` looks up: Windows matches the names of variables ignoring case, so there a name
/// that starts with `AXON_` in any case is taken in upper case.
#[cfg(windows)]
fn canonical_name(mut name: String) -> String {
    let ours = name
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("AXON_"));
    if ours {
        name.make_ascii_uppercase();
    }
    name
}

/// The name `load` looks up: the name as it is, because it is case-sensitive here.
#[cfg(not(windows))]
fn canonical_name(name: String) -> String {
    name
}

/// The variables of `vars` that are valid Unicode. A pair with a key that is not is skipped, and so
/// is a value that is not, unless its key starts with `AXON_`. On Windows, a key that starts with
/// `AXON_` in any case is upper-cased (ASCII).
///
/// # Errors
///
/// Returns `ConfigError::NonUnicode` for a value that is not valid Unicode under an `AXON_` key.
pub fn env_from_os(
    vars: impl IntoIterator<Item = (OsString, OsString)>,
) -> Result<BTreeMap<String, String>, ConfigError> {
    let mut env = BTreeMap::new();
    for (key, value) in vars {
        let Ok(key) = key.into_string().map(canonical_name) else {
            continue;
        };
        match value.into_string() {
            Ok(value) => {
                env.insert(key, value);
            }
            Err(_) if key.starts_with("AXON_") => {
                return Err(ConfigError::NonUnicode { variable: key });
            }
            Err(_) => {}
        }
    }
    Ok(env)
}

/// The variables of this process, filtered by `env_from_os`. Nothing else in `axon-config` reads
/// the process environment.
///
/// # Errors
///
/// Returns `ConfigError::NonUnicode` for a value that is not valid Unicode under an `AXON_` key.
pub fn process_env() -> Result<BTreeMap<String, String>, ConfigError> {
    env_from_os(std::env::vars_os())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::ffi::OsString;

    use super::*;

    /// A string the platform allows in the environment that is not valid Unicode.
    #[cfg(windows)]
    pub(crate) fn non_unicode() -> OsString {
        use std::os::windows::ffi::OsStringExt;

        OsString::from_wide(&[0xD800])
    }

    /// A string the platform allows in the environment that is not valid Unicode.
    #[cfg(unix)]
    pub(crate) fn non_unicode() -> OsString {
        use std::os::unix::ffi::OsStringExt;

        OsString::from_vec(vec![0xff])
    }

    #[test]
    fn environment_parses_exact_names() {
        for (name, environment) in [
            ("development", Environment::Development),
            ("qa", Environment::Qa),
            ("production", Environment::Production),
        ] {
            for build in [BuildProfile::Debug, BuildProfile::Release] {
                let resolved = Environment::resolve(Some(name), build).unwrap();
                assert_eq!(resolved, environment);
                assert_eq!(resolved.to_string(), name);
            }
        }
        for name in ["Production", "prod", " qa"] {
            let result = Environment::resolve(Some(name), BuildProfile::Debug);
            assert!(
                matches!(&result, Err(ConfigError::InvalidEnvironment { value }) if value == name),
                "{name:?} gave {result:?}"
            );
        }
    }

    #[test]
    fn unset_environment_defaults_to_development_only_in_debug_builds() {
        for value in [None, Some("")] {
            assert_eq!(
                Environment::resolve(value, BuildProfile::Debug).unwrap(),
                Environment::Development
            );
            let result = Environment::resolve(value, BuildProfile::Release);
            assert!(
                matches!(result, Err(ConfigError::EnvironmentRequired)),
                "{value:?} gave {result:?}"
            );
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_build_with_debug_assertions_is_a_debug_build() {
        assert_eq!(BuildProfile::current(), BuildProfile::Debug);
    }

    #[test]
    fn only_development_is_development() {
        assert!(Environment::Development.is_development());
        assert!(!Environment::Qa.is_development());
        assert!(!Environment::Production.is_development());
    }

    /// The names `env_from_os` keeps for the keys of `pairs`.
    fn names(pairs: &[&str]) -> Vec<String> {
        let vars = pairs
            .iter()
            .map(|key| (OsString::from(key), OsString::from("x")));
        env_from_os(vars).unwrap().into_keys().collect()
    }

    #[cfg(windows)]
    #[test]
    fn windows_takes_an_axon_name_in_any_case() {
        assert_eq!(
            names(&["axon__log__level", "Axon_Env", "Path", "axonx"]),
            ["AXON_ENV", "AXON__LOG__LEVEL", "Path", "axonx"]
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn a_name_keeps_its_case() {
        assert_eq!(
            names(&["axon__log__level", "Axon_Env"]),
            ["Axon_Env", "axon__log__level"]
        );
    }

    #[test]
    fn non_unicode_values_fail_only_under_the_axon_prefix() {
        let pair = |key: &str, value: &str| (OsString::from(key), OsString::from(value));

        let result = env_from_os([(OsString::from("AXON__LOG__LEVEL"), non_unicode())]);
        assert!(
            matches!(
                &result,
                Err(ConfigError::NonUnicode { variable }) if variable == "AXON__LOG__LEVEL"
            ),
            "{result:?}"
        );

        let env = env_from_os([
            pair("AXON_ENV", "qa"),
            (OsString::from("PATHEXT_TEST"), non_unicode()),
            (non_unicode(), OsString::from("skipped with its key")),
            pair("HOME", "/home/axon"),
        ])
        .unwrap();
        let kept: Vec<(&str, &str)> = env
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        assert_eq!(kept, [("AXON_ENV", "qa"), ("HOME", "/home/axon")]);
    }
}
