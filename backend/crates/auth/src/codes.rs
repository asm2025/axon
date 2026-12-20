//! Gateway tokens and invite codes: how they are drawn, hashed and recognized. Only the hash of one
//! is stored.

use std::fmt;

use aws_lc_rs::rand;
use emixcrypto::{HashAlgorithm, Sha256Hash};
use secrecy::zeroize::Zeroizing;
use secrecy::{ExposeSecret, SecretString};

/// What every gateway token starts with.
pub const GATEWAY_TOKEN_PREFIX: &str = "axk_";
/// The random characters of a gateway token, after its prefix.
pub const GATEWAY_TOKEN_CHARS: usize = 43;
/// What every invite code starts with.
pub const INVITE_CODE_PREFIX: &str = "axi_";
/// The random characters of an invite code, after its prefix.
pub const INVITE_CODE_CHARS: usize = 33;
/// How much of a gateway token is kept to tell it apart in a list: `axk_` plus 8 characters.
pub const VISIBLE_PREFIX_LEN: usize = 12;

const ALPHABET: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
/// Bytes from here up are dropped: 248 is four times 62, so every character is as likely.
const REJECT_FROM: u8 = 248;

/// Why a gateway token or an invite code could not be made or hashed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CodeError {
    #[error("cannot read random bytes")]
    Random,
    #[error("cannot hash a secret")]
    Hash,
}

/// A new gateway token: the token, to be shown once, and what is stored of it.
pub struct GeneratedToken {
    pub token: SecretString,
    /// The first [`VISIBLE_PREFIX_LEN`] characters of the token.
    pub prefix: String,
    /// [`hash_secret`] of the whole token.
    pub hash: [u8; 32],
}

impl fmt::Debug for GeneratedToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GeneratedToken")
            .field("prefix", &self.prefix)
            .finish_non_exhaustive()
    }
}

/// Makes a gateway token.
///
/// # Errors
///
/// [`CodeError`] when the random bytes cannot be read or the token cannot be hashed.
pub fn generate_gateway_token() -> Result<GeneratedToken, CodeError> {
    let (token, hash) = generate(GATEWAY_TOKEN_PREFIX, GATEWAY_TOKEN_CHARS)?;
    let prefix = token
        .expose_secret()
        .chars()
        .take(VISIBLE_PREFIX_LEN)
        .collect();
    Ok(GeneratedToken {
        token,
        prefix,
        hash,
    })
}

/// Makes an invite code and its hash.
///
/// # Errors
///
/// [`CodeError`] when the random bytes cannot be read or the code cannot be hashed.
pub fn generate_invite_code() -> Result<(SecretString, [u8; 32]), CodeError> {
    generate(INVITE_CODE_PREFIX, INVITE_CODE_CHARS)
}

/// The SHA-256 of `text`, the form in which a token or a code is stored and looked up.
///
/// # Errors
///
/// [`CodeError::Hash`] when the hash cannot be computed.
pub fn hash_secret(text: &str) -> Result<[u8; 32], CodeError> {
    Sha256Hash::new()
        .compute_hash_bytes(text.as_bytes())
        .map_err(|_| CodeError::Hash)?
        .try_into()
        .map_err(|_| CodeError::Hash)
}

/// Whether `text` looks like a gateway token. It says nothing about whether the token exists.
#[must_use]
pub fn has_gateway_shape(text: &str) -> bool {
    has_shape(text, GATEWAY_TOKEN_PREFIX, GATEWAY_TOKEN_CHARS)
}

/// Whether `text` looks like an invite code. It says nothing about whether the code exists.
#[must_use]
pub fn has_invite_shape(text: &str) -> bool {
    has_shape(text, INVITE_CODE_PREFIX, INVITE_CODE_CHARS)
}

fn has_shape(text: &str, prefix: &str, chars: usize) -> bool {
    text.strip_prefix(prefix).is_some_and(|body| {
        body.len() == chars && body.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}

/// `prefix` followed by `chars` random characters, and the hash of the whole.
fn generate(prefix: &str, chars: usize) -> Result<(SecretString, [u8; 32]), CodeError> {
    // Every plain copy of the secret is zeroized when it is dropped; `with_capacity` is exact, so
    // none is left behind by a reallocation.
    let body = base62(random, chars)?;
    let mut text = Zeroizing::new(String::with_capacity(prefix.len() + chars));
    text.push_str(prefix);
    text.push_str(&body);
    let hash = hash_secret(&text)?;
    Ok((SecretString::from(text.as_str()), hash))
}

fn random(buffer: &mut [u8]) -> Result<(), CodeError> {
    rand::fill(buffer).map_err(|_| CodeError::Random)
}

/// Draws `len` base62 characters from the bytes of `fill`, by rejection sampling. The text is
/// zeroized when dropped, as are the bytes `fill` wrote.
pub(crate) fn base62(
    mut fill: impl FnMut(&mut [u8]) -> Result<(), CodeError>,
    len: usize,
) -> Result<Zeroizing<String>, CodeError> {
    let mut text = Zeroizing::new(String::with_capacity(len));
    let mut buffer = Zeroizing::new([0_u8; 64]);
    while text.len() < len {
        fill(&mut *buffer)?;
        let missing = len - text.len();
        text.extend(
            buffer
                .iter()
                .filter(|&&byte| byte < REJECT_FROM)
                .take(missing)
                .map(|&byte| char::from(ALPHABET[usize::from(byte % 62)])),
        );
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fmt::Write as _;

    use proptest::prelude::*;
    use secrecy::ExposeSecret;

    use super::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

        #[test]
        fn gateway_shape_is_exact(s in prop_oneof![
            ".{0,16384}",
            "axk_[A-Za-z0-9]{0,60}",
            "axk_.{43}",
        ]) {
            let bytes = s.as_bytes();
            let expected = bytes.len() == 47
                && bytes.starts_with(b"axk_")
                && bytes[4..].iter().all(u8::is_ascii_alphanumeric);
            prop_assert_eq!(has_gateway_shape(&s), expected, "{:?}", s);
        }

        #[test]
        fn invite_shape_is_exact(s in prop_oneof![
            ".{0,16384}",
            "axi_[A-Za-z0-9]{0,50}",
            "axi_.{33}",
        ]) {
            let bytes = s.as_bytes();
            let expected = bytes.len() == 37
                && bytes.starts_with(b"axi_")
                && bytes[4..].iter().all(u8::is_ascii_alphanumeric);
            prop_assert_eq!(has_invite_shape(&s), expected, "{:?}", s);
        }

        #[test]
        fn hash_secret_accepts_any_text(s in ".{0,16384}") {
            let first = hash_secret(&s);
            let second = hash_secret(&s);
            prop_assert!(first.is_ok(), "{:?}", s);
            prop_assert_eq!(first, second);
        }
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().fold(String::new(), |mut text, byte| {
            write!(text, "{byte:02x}").unwrap();
            text
        })
    }

    #[test]
    fn gateway_tokens_have_the_exact_shape() {
        let mut seen = HashSet::new();
        for _ in 0..1_000 {
            let generated = generate_gateway_token().unwrap();
            let token = generated.token.expose_secret();

            assert!(has_gateway_shape(token));
            assert_eq!(token.len(), 47);
            assert_eq!(generated.prefix, token[..12]);
            assert_eq!(generated.hash, hash_secret(token).unwrap());
            assert!(seen.insert(token.to_owned()));
        }
    }

    #[test]
    fn invite_codes_have_the_exact_shape() {
        let (code, hash) = generate_invite_code().unwrap();
        let code = code.expose_secret();

        assert!(code.starts_with("axi_"));
        assert_eq!(code.len(), 37);
        assert!(code[4..].bytes().all(|byte| byte.is_ascii_alphanumeric()));
        assert!(has_invite_shape(code));
        assert_eq!(hash, hash_secret(code).unwrap());
    }

    #[test]
    fn base62_rejects_high_bytes() {
        let mut bytes = [247, 248, 255, 0, 61, 62].into_iter().cycle();
        let text = base62(
            |buffer| {
                buffer.fill_with(|| bytes.next().unwrap_or_default());
                Ok(())
            },
            4,
        )
        .unwrap();

        assert_eq!(text.as_str(), "z0z0");
    }

    #[test]
    fn base62_draws_again_until_it_has_enough() {
        let mut draws = 0;
        let text = base62(
            |buffer| {
                draws += 1;
                buffer.fill(if draws == 1 { 255 } else { 10 });
                Ok(())
            },
            100,
        )
        .unwrap();

        assert_eq!(text.as_str(), "A".repeat(100));
        assert_eq!(draws, 3);
        assert_eq!(
            base62(|_| Err(CodeError::Random), 1),
            Err(CodeError::Random)
        );
    }

    #[test]
    fn shape_check_refuses_near_misses() {
        let token = |body: &str| format!("axk_{body}");
        assert!(has_gateway_shape(&token(&"a".repeat(43))));
        for near in [
            token(&"a".repeat(42)),
            token(&"a".repeat(44)),
            format!("AXK_{}", "a".repeat(43)),
            token(&format!("{}-", "a".repeat(42))),
            // Arabic-Indic digits: 43 characters, then 43 bytes.
            token(&format!("{}\u{661}", "a".repeat(42))),
            token(&format!("{}\u{661}", "a".repeat(41))),
            "a".repeat(47),
            String::new(),
        ] {
            assert!(!has_gateway_shape(&near), "{near:?}");
        }

        let code = |body: &str| format!("axi_{body}");
        assert!(has_invite_shape(&code(&"a".repeat(33))));
        for near in [
            code(&"a".repeat(32)),
            code(&"a".repeat(34)),
            token(&"a".repeat(33)),
        ] {
            assert!(!has_invite_shape(&near), "{near:?}");
        }
    }

    #[test]
    fn generated_token_debug_shows_only_the_prefix() {
        let generated = generate_gateway_token().unwrap();

        assert_eq!(
            format!("{generated:?}"),
            format!("GeneratedToken {{ prefix: {:?}, .. }}", generated.prefix)
        );
    }

    #[test]
    fn hash_secret_is_sha256() {
        // The "abc" test vector of FIPS 180-2.
        assert_eq!(
            hex(&hash_secret("abc").unwrap()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
