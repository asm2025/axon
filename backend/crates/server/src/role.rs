//! Which parts of the server a process runs: `AXON_ROLE`.

use std::collections::BTreeMap;
use std::fmt;

/// The name of the variable, as the messages spell it.
const VARIABLE: &str = "AXON_ROLE";

/// What a process runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The API and the worker in one process.
    All,
    /// The API only.
    Api,
    /// The periodic tasks and their health endpoints only.
    Worker,
}

/// `AXON_ROLE` holds something else than `all`, `api` or `worker`.
#[derive(Debug, thiserror::Error)]
#[error("{VARIABLE} must be all, api or worker, not {value:?}")]
pub struct RoleError {
    value: String,
}

impl Role {
    /// The role that `AXON_ROLE` in `vars` selects: `all` when it is unset or empty, otherwise
    /// exactly `all`, `api` or `worker`.
    ///
    /// # Errors
    ///
    /// [`RoleError`] for any other value.
    pub fn from_vars(vars: &BTreeMap<String, String>) -> Result<Self, RoleError> {
        match vars.get(VARIABLE).map(String::as_str) {
            None | Some("" | "all") => Ok(Self::All),
            Some("api") => Ok(Self::Api),
            Some("worker") => Ok(Self::Worker),
            Some(other) => Err(RoleError {
                value: other.to_owned(),
            }),
        }
    }

    /// The name, as `AXON_ROLE` spells it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Api => "api",
            Self::Worker => "worker",
        }
    }

    /// Whether this role serves the API.
    #[must_use]
    pub const fn runs_api(self) -> bool {
        matches!(self, Self::All | Self::Api)
    }

    /// Whether this role runs the worker and serves its health endpoints.
    #[must_use]
    pub const fn runs_worker(self) -> bool {
        matches!(self, Self::All | Self::Worker)
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(value: Option<&str>) -> BTreeMap<String, String> {
        value
            .map(|value| (VARIABLE.to_owned(), value.to_owned()))
            .into_iter()
            .collect()
    }

    #[test]
    fn unset_and_empty_are_all() {
        assert_eq!(Role::from_vars(&vars(None)).unwrap(), Role::All);
        assert_eq!(Role::from_vars(&vars(Some(""))).unwrap(), Role::All);
    }

    #[test]
    fn each_role_is_read_by_its_name() {
        for (name, role) in [
            ("all", Role::All),
            ("api", Role::Api),
            ("worker", Role::Worker),
        ] {
            assert_eq!(Role::from_vars(&vars(Some(name))).unwrap(), role);
            assert_eq!(role.to_string(), name);
        }
    }

    #[test]
    fn anything_else_names_the_variable() {
        for value in ["API", "both", " api", "worker "] {
            let error = Role::from_vars(&vars(Some(value))).unwrap_err();
            assert!(error.to_string().contains("AXON_ROLE"), "{error}");
            assert!(error.to_string().contains(value), "{error}");
        }
    }

    #[test]
    fn the_roles_run_their_parts() {
        assert!(Role::All.runs_api() && Role::All.runs_worker());
        assert!(Role::Api.runs_api() && !Role::Api.runs_worker());
        assert!(!Role::Worker.runs_api() && Role::Worker.runs_worker());
    }
}
