//! The hint shown for a stored secret: its first and last few characters, when it is long enough.

use secrecy::{ExposeSecret, SecretString};

/// The shortest secret that gets a hint, in characters. Shorter secrets give too much away.
pub const MIN_HINT_CHARS: usize = 20;

/// The hint of `secret`: its first four and last four characters around `...`, or `None` when the
/// secret has fewer than [`MIN_HINT_CHARS`] characters.
#[must_use]
pub fn compute_hint(secret: &SecretString) -> Option<String> {
    let chars: Vec<char> = secret.expose_secret().chars().collect();
    let len = chars.len();
    if len < MIN_HINT_CHARS {
        return None;
    }
    let head: String = chars.iter().take(4).collect();
    let tail: String = chars.iter().skip(len - 4).collect();
    Some(format!("{head}...{tail}"))
}
