//! The names a user gives to things of theirs: gateway tokens, teams and provider keys.

/// The longest name, in characters.
const MAX_NAME_CHARS: usize = 100;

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
}
