//! The versioned master keys of `crypto.keys`.

use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroU32;

use aws_lc_rs::aead::{AES_256_GCM, RandomizedNonceKey};
use axon_config::CryptoSettings;
use base64::Engine as _;
use base64::alphabet::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use secrecy::zeroize::Zeroizing;
use secrecy::{ExposeSecret, SecretString};

/// The length of a master key, in bytes.
const KEY_LEN: usize = 32;

/// Standard-alphabet base64, with or without padding.
const KEY_ENGINE: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// The version of a master key: the `N` of `v<N>`, never 0.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyVersion(NonZeroU32);

impl KeyVersion {
    /// Wraps a version read from a sealed blob; `None` for 0.
    #[must_use]
    pub(crate) const fn new(version: u32) -> Option<Self> {
        match NonZeroU32::new(version) {
            Some(version) => Some(Self(version)),
            None => None,
        }
    }

    /// The version number.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0.get()
    }
}

impl fmt::Display for KeyVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "v{}", self.0)
    }
}

impl fmt::Debug for KeyVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// The master keys: the highest version seals, every listed version opens.
pub struct Keyring {
    pub(crate) keys: BTreeMap<KeyVersion, RandomizedNonceKey>,
    pub(crate) current: KeyVersion,
}

impl Keyring {
    /// Parses `v<N>:<base64 of 32 bytes>` entries.
    ///
    /// # Errors
    ///
    /// [`KeyringError`] when the list is empty, an entry is malformed or a version is listed
    /// twice. The error names the entry's position, never its text.
    #[tracing::instrument(level = "debug", skip_all, fields(entries = entries.len()))]
    pub fn parse(entries: &[SecretString]) -> Result<Self, KeyringError> {
        let mut keys = BTreeMap::new();
        for (index, entry) in entries.iter().enumerate() {
            let (version, key) =
                parse_entry(entry.expose_secret()).map_err(|reason| KeyringError::Entry {
                    position: index + 1,
                    reason,
                })?;
            if keys.insert(version, key).is_some() {
                return Err(KeyringError::Duplicate { version });
            }
        }
        let current = *keys.keys().next_back().ok_or(KeyringError::Empty)?;
        Ok(Self { keys, current })
    }

    /// Parses `settings.keys`, as [`Keyring::parse`] does.
    ///
    /// # Errors
    ///
    /// As [`Keyring::parse`].
    pub fn from_settings(settings: &CryptoSettings) -> Result<Self, KeyringError> {
        Self::parse(&settings.keys)
    }

    /// The version that seals: the highest listed.
    #[must_use]
    pub const fn current_version(&self) -> KeyVersion {
        self.current
    }
}

impl fmt::Debug for Keyring {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Keyring")
            .field("current", &self.current)
            .field("versions", &self.keys.keys().rev().collect::<Vec<_>>())
            .finish()
    }
}

fn parse_entry(entry: &str) -> Result<(KeyVersion, RandomizedNonceKey), EntryFault> {
    let (digits, key) = entry
        .split_once(':')
        .and_then(|(version, key)| Some((version.strip_prefix('v')?, key)))
        .ok_or(EntryFault::Shape)?;
    let canonical = !digits.is_empty()
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && !digits.starts_with('0');
    let version = canonical
        .then(|| digits.parse::<u32>().ok())
        .flatten()
        .and_then(KeyVersion::new)
        .ok_or(EntryFault::Version)?;
    // Large enough for any 32-byte key, so a longer one decodes and is refused by its length.
    let mut bytes = Zeroizing::new([0u8; KEY_LEN * 2]);
    let len = KEY_ENGINE
        .decode_slice(key, bytes.as_mut_slice())
        .map_err(|_| EntryFault::Key)?;
    let bytes = bytes
        .get(..len)
        .filter(|bytes| bytes.len() == KEY_LEN)
        .ok_or(EntryFault::Key)?;
    let key = RandomizedNonceKey::new(&AES_256_GCM, bytes).map_err(|_| EntryFault::Key)?;
    Ok((version, key))
}

/// Why `crypto.keys` cannot be used. The text of an entry is never part of it.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum KeyringError {
    #[error("crypto.keys: at least one master key is required")]
    Empty,
    #[error("crypto.keys entry {position}: {reason}")]
    Entry { position: usize, reason: EntryFault },
    #[error("crypto.keys: {version} is listed more than once")]
    Duplicate { version: KeyVersion },
}

/// What is wrong with one `crypto.keys` entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EntryFault {
    #[error("must be v<N>:<base64 of 32 bytes>")]
    Shape,
    #[error("the version must be v followed by a number from 1, without leading zeros")]
    Version,
    #[error("the key must be base64 of exactly 32 bytes")]
    Key,
}
