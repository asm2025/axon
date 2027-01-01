//! The names a user gives to things of theirs: gateway tokens, teams and provider keys.

/// The longest name, in characters.
const MAX_NAME_CHARS: usize = 100;

/// The longest alias, in characters.
const MAX_ALIAS_CHARS: usize = 100;

/// The longest model id, in characters.
const MAX_MODEL_ID_CHARS: usize = 200;

/// Why a name was refused. It holds fixed text and never echoes the name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{reason}")]
pub struct NameError {
    reason: &'static str,
}

impl NameError {
    /// The fixed message for the refusal.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        self.reason
    }
}

/// `name` trimmed, if it is 1 to 100 characters with no control character.
///
/// # Errors
///
/// [`NameError`] when it is blank, too long or holds a control character.
pub fn clean_name(name: &str) -> Result<&str, NameError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(NameError {
            reason: "the name must not be blank",
        });
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(NameError {
            reason: "the name is too long",
        });
    }
    if name.chars().any(char::is_control) {
        return Err(NameError {
            reason: "the name must not hold control characters",
        });
    }
    Ok(name)
}

/// `alias` as is, if it is 1 to 100 characters of `[a-z0-9._-]` starting with a letter or digit.
///
/// # Errors
///
/// [`NameError`] when it is empty, too long or holds a character outside the grammar.
pub fn clean_alias(alias: &str) -> Result<&str, NameError> {
    if alias.is_empty() {
        return Err(NameError {
            reason: "the alias must not be blank",
        });
    }
    if alias.len() > MAX_ALIAS_CHARS {
        return Err(NameError {
            reason: "the alias is too long",
        });
    }
    let mut chars = alias.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let rest_ok =
        chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    if !first_ok || !rest_ok {
        return Err(NameError {
            reason: "the alias must be 1 to 100 lowercase ASCII letters, digits, dots, underscores \
                 or hyphens, starting with a letter or digit",
        });
    }
    Ok(alias)
}

/// `model_id` trimmed, if it is 1 to 200 characters with no control character.
///
/// # Errors
///
/// [`NameError`] when it is blank, too long or holds a control character.
pub fn clean_model_id(model_id: &str) -> Result<&str, NameError> {
    let model_id = model_id.trim();
    if model_id.is_empty() {
        return Err(NameError {
            reason: "the model id must not be blank",
        });
    }
    if model_id.chars().count() > MAX_MODEL_ID_CHARS {
        return Err(NameError {
            reason: "the model id is too long",
        });
    }
    if model_id.chars().any(char::is_control) {
        return Err(NameError {
            reason: "the model id must not hold control characters",
        });
    }
    Ok(model_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_trimmed_and_bounded() {
        assert_eq!(clean_name("  team ci  ").unwrap(), "team ci");
        assert_eq!(clean_name(&"é".repeat(100)).unwrap().chars().count(), 100);
        assert_eq!(
            clean_name("").unwrap_err().reason(),
            "the name must not be blank"
        );
        assert_eq!(
            clean_name("   ").unwrap_err().reason(),
            "the name must not be blank"
        );
        assert_eq!(
            clean_name(&"x".repeat(101)).unwrap_err().reason(),
            "the name is too long"
        );
        assert_eq!(
            clean_name("a\nb").unwrap_err().reason(),
            "the name must not hold control characters"
        );
        for bad in ["", "   ", "\t", "a\nb", "a\u{7f}", &"x".repeat(101)] {
            assert!(clean_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn clean_alias_enforces_grammar() {
        for good in [
            "a",
            "auto",
            "claude-sonnet-5-6",
            "my_route.v1",
            &"x".repeat(100),
        ] {
            assert_eq!(clean_alias(good).unwrap(), good);
        }
        for bad in [
            "",
            " auto",
            "Auto",
            ".leading",
            "-leading",
            "_leading",
            "groq/llama",
            "a b",
            &"x".repeat(101),
        ] {
            assert!(clean_alias(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn clean_model_id_trims_and_bounds() {
        assert_eq!(clean_model_id("  groq/llama  ").unwrap(), "groq/llama");
        assert_eq!(
            clean_model_id("vendor/model:free").unwrap(),
            "vendor/model:free"
        );
        assert_eq!(clean_model_id(&"x".repeat(200)).unwrap().len(), 200);
        for bad in ["", "   ", "a\nb", "a\u{7f}b", &"x".repeat(201)] {
            assert!(clean_model_id(bad).is_err(), "{bad:?}");
        }
    }
}
