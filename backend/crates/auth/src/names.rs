//! The names a user gives to things of theirs: gateway tokens and teams.

use crate::ServiceError;

/// The longest name, in characters.
const MAX_NAME_CHARS: usize = 100;

/// `name` trimmed, if it is 1 to 100 characters with no control character.
pub(crate) fn clean_name(name: &str) -> Result<&str, ServiceError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ServiceError::Validation("the name must not be blank"));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(ServiceError::Validation("the name is too long"));
    }
    if name.chars().any(char::is_control) {
        return Err(ServiceError::Validation(
            "the name must not hold control characters",
        ));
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
        for bad in ["", "   ", "\t", "a\nb", "a\u{7f}", &"x".repeat(101)] {
            assert!(
                matches!(clean_name(bad), Err(ServiceError::Validation(_))),
                "{bad:?}"
            );
        }
    }
}
