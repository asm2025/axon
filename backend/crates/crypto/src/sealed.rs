//! The stored form of a sealed value.

use std::fmt;

use aws_lc_rs::aead::NONCE_LEN;

use crate::{CryptoError, KeyVersion};

/// The only format this build writes and reads.
pub(crate) const FORMAT: u8 = 1;
/// The bytes the wrap's associated data covers: format and key version.
pub(crate) const HEADER_LEN: usize = 5;
/// A data key's length, in bytes.
pub(crate) const DATA_KEY_LEN: usize = 32;
/// An AES-GCM tag's length, in bytes.
pub(crate) const TAG_LEN: usize = 16;
/// A wrapped data key with its tag.
pub(crate) const WRAPPED_LEN: usize = DATA_KEY_LEN + TAG_LEN;
/// Where the value's nonce starts; everything from here on is untouched by a re-wrap.
pub(crate) const VALUE_START: usize = HEADER_LEN + NONCE_LEN + WRAPPED_LEN;
/// The length of a sealed empty value.
pub(crate) const MIN_LEN: usize = VALUE_START + NONCE_LEN + TAG_LEN;

/// A sealed value, as stored. Format version 1:
///
/// | Offset | Bytes | Field |
/// | --- | --- | --- |
/// | 0 | 1 | format version, `1` |
/// | 1 | 4 | master key version, `u32` big-endian, never 0 |
/// | 5 | 12 | nonce of the data-key wrap |
/// | 17 | 48 | wrapped data key (32) and its tag (16) |
/// | 65 | 12 | nonce of the value |
/// | 77 | n + 16 | value ciphertext and its tag |
#[derive(Clone, PartialEq, Eq)]
pub struct Sealed {
    bytes: Vec<u8>,
    key_version: KeyVersion,
}

/// The fields of a sealed blob.
pub(crate) struct Parts<'a> {
    pub(crate) header: &'a [u8; HEADER_LEN],
    pub(crate) key_version: KeyVersion,
    pub(crate) wrap_nonce: [u8; NONCE_LEN],
    pub(crate) wrapped: &'a [u8; WRAPPED_LEN],
    /// The value's nonce, ciphertext and tag.
    pub(crate) value: &'a [u8],
}

impl Sealed {
    /// Takes a blob read from storage. Checks its length, format and key version only; whether it
    /// opens is for [`Keyring::open`](crate::Keyring::open).
    ///
    /// # Errors
    ///
    /// [`CryptoError::Malformed`] when it is too short or names key version 0,
    /// [`CryptoError::UnknownFormat`] for a format other than 1.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, CryptoError> {
        let key_version = split(&bytes)?.key_version;
        Ok(Self { bytes, key_version })
    }

    /// The blob.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The blob, by value.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// The master key version that wrapped the data key.
    #[must_use]
    pub const fn key_version(&self) -> KeyVersion {
        self.key_version
    }

    /// A blob this crate has just written, with the key version it wrote.
    pub(crate) const fn new(bytes: Vec<u8>, key_version: KeyVersion) -> Self {
        Self { bytes, key_version }
    }

    /// The fields of the blob.
    pub(crate) fn parts(&self) -> Result<Parts<'_>, CryptoError> {
        split(&self.bytes)
    }
}

/// Splits a blob into its fields, never panicking on a short or odd one.
fn split(bytes: &[u8]) -> Result<Parts<'_>, CryptoError> {
    if bytes.len() < MIN_LEN {
        return Err(CryptoError::Malformed);
    }
    let (header, rest) = bytes
        .split_first_chunk::<HEADER_LEN>()
        .ok_or(CryptoError::Malformed)?;
    let (&format, version) = header.split_first().ok_or(CryptoError::Malformed)?;
    if format != FORMAT {
        return Err(CryptoError::UnknownFormat(format));
    }
    let version = version.try_into().map_err(|_| CryptoError::Malformed)?;
    let key_version = KeyVersion::new(u32::from_be_bytes(version)).ok_or(CryptoError::Malformed)?;
    let (wrap_nonce, rest) = rest
        .split_first_chunk::<NONCE_LEN>()
        .ok_or(CryptoError::Malformed)?;
    let (wrapped, value) = rest
        .split_first_chunk::<WRAPPED_LEN>()
        .ok_or(CryptoError::Malformed)?;
    Ok(Parts {
        header,
        key_version,
        wrap_nonce: *wrap_nonce,
        wrapped,
        value,
    })
}

impl fmt::Debug for Sealed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sealed")
            .field("format", &FORMAT)
            .field("key_version", &self.key_version())
            .field("len", &self.bytes.len())
            .finish()
    }
}
