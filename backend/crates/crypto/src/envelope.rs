//! Envelope encryption: a fresh data key per value, wrapped under a master key.

use aws_lc_rs::aead::{AES_256_GCM, Aad as AeadAad, NONCE_LEN, Nonce, RandomizedNonceKey};
use aws_lc_rs::rand;
use secrecy::zeroize::Zeroizing;
use secrecy::{ExposeSecret, SecretBox};

use crate::sealed::{DATA_KEY_LEN, FORMAT, HEADER_LEN, Parts, WRAPPED_LEN};
use crate::{Aad, KeyVersion, Keyring, Sealed};

impl Keyring {
    /// Seals `value` for the place `aad` names, under the current master key.
    ///
    /// # Errors
    ///
    /// [`CryptoError::Random`] when the OS random source fails, [`CryptoError::Seal`] when
    /// encryption does.
    #[tracing::instrument(level = "debug", skip_all, fields(table = aad.table(), column = aad.column()))]
    pub fn seal(&self, value: &SecretBox<[u8]>, aad: &Aad) -> Result<Sealed, CryptoError> {
        let mut data_key = Zeroizing::new([0u8; DATA_KEY_LEN]);
        rand::fill(data_key.as_mut_slice()).map_err(|_| CryptoError::Random)?;
        let data = RandomizedNonceKey::new(&AES_256_GCM, data_key.as_slice())
            .map_err(|_| CryptoError::Seal)?;
        let mut blob = self.wrap(&data_key)?;
        let mut ciphertext = Zeroizing::new(Vec::with_capacity(value.expose_secret().len() + 16));
        ciphertext.extend_from_slice(value.expose_secret());
        let nonce = data
            .seal_in_place_append_tag(AeadAad::from(value_aad(aad)), &mut *ciphertext)
            .map_err(|_| CryptoError::Seal)?;
        blob.extend_from_slice(nonce.as_ref());
        blob.extend_from_slice(&ciphertext);
        Ok(Sealed::new(blob, self.current))
    }

    /// Opens `sealed`, which must have been sealed for the place `aad` names.
    ///
    /// # Errors
    ///
    /// [`CryptoError::UnknownKeyVersion`] when its master key is not listed,
    /// [`CryptoError::Unseal`] when it was changed, belongs to another place or was sealed with
    /// another key.
    #[tracing::instrument(level = "debug", skip_all, fields(table = aad.table(), column = aad.column()))]
    pub fn open(&self, sealed: &Sealed, aad: &Aad) -> Result<SecretBox<[u8]>, CryptoError> {
        let parts = sealed.parts()?;
        let data_key = self.unwrap(&parts)?;
        let data = RandomizedNonceKey::new(&AES_256_GCM, data_key.as_slice())
            .map_err(|_| CryptoError::Unseal)?;
        let (nonce, ciphertext) = parts
            .value
            .split_first_chunk::<NONCE_LEN>()
            .ok_or(CryptoError::Malformed)?;
        let mut buffer = Zeroizing::new(ciphertext.to_vec());
        let plain = data
            .open_in_place(
                Nonce::assume_unique_for_key(*nonce),
                AeadAad::from(value_aad(aad)),
                buffer.as_mut_slice(),
            )
            .map_err(|_| CryptoError::Unseal)?;
        // A copy of exactly the plaintext; the buffer, tag included, is zeroed on drop.
        Ok(SecretBox::new(Box::from(&*plain)))
    }

    /// Wraps the data key of `sealed` again under the current master key, with a fresh nonce,
    /// copying the value's nonce and ciphertext unchanged. A blob already on the current version
    /// is re-wrapped all the same; a re-wrap task compares [`Sealed::key_version`] with
    /// [`Keyring::current_version`] to skip it.
    ///
    /// # Errors
    ///
    /// [`CryptoError::UnknownKeyVersion`] when the blob's master key is not listed,
    /// [`CryptoError::Unseal`] when its wrapped data key was changed, and the errors of sealing.
    #[tracing::instrument(level = "debug", skip_all, fields(from = %sealed.key_version(), to = %self.current))]
    pub fn rewrap(&self, sealed: &Sealed) -> Result<Sealed, CryptoError> {
        let parts = sealed.parts()?;
        let data_key = self.unwrap(&parts)?;
        let mut blob = self.wrap(&data_key)?;
        blob.extend_from_slice(parts.value);
        Ok(Sealed::new(blob, self.current))
    }

    /// The header and wrapped data key of a new blob under the current master key.
    pub(crate) fn wrap(&self, data_key: &[u8; DATA_KEY_LEN]) -> Result<Vec<u8>, CryptoError> {
        let master = self
            .keys
            .get(&self.current)
            .ok_or(CryptoError::UnknownKeyVersion(self.current))?;
        let mut header = [0u8; HEADER_LEN];
        header[0] = FORMAT;
        header[1..].copy_from_slice(&self.current.get().to_be_bytes());
        let mut wrapped = Zeroizing::new(Vec::with_capacity(WRAPPED_LEN));
        wrapped.extend_from_slice(data_key);
        let nonce = master
            .seal_in_place_append_tag(AeadAad::from(header), &mut *wrapped)
            .map_err(|_| CryptoError::Seal)?;
        let mut blob = Vec::with_capacity(HEADER_LEN + NONCE_LEN + WRAPPED_LEN);
        blob.extend_from_slice(&header);
        blob.extend_from_slice(nonce.as_ref());
        blob.extend_from_slice(&wrapped);
        Ok(blob)
    }

    /// The data key of a blob, unwrapped with the master key its header names.
    pub(crate) fn unwrap(
        &self,
        parts: &Parts<'_>,
    ) -> Result<Zeroizing<[u8; DATA_KEY_LEN]>, CryptoError> {
        let master = self
            .keys
            .get(&parts.key_version)
            .ok_or(CryptoError::UnknownKeyVersion(parts.key_version))?;
        let mut buffer = Zeroizing::new(*parts.wrapped);
        let key = master
            .open_in_place(
                Nonce::assume_unique_for_key(parts.wrap_nonce),
                AeadAad::from(parts.header),
                buffer.as_mut_slice(),
            )
            .map_err(|_| CryptoError::Unseal)?;
        let mut data_key = Zeroizing::new([0u8; DATA_KEY_LEN]);
        data_key.copy_from_slice(key);
        Ok(data_key)
    }
}

/// The value's associated data: the format version, then the place.
fn value_aad(aad: &Aad) -> Vec<u8> {
    let mut out = vec![FORMAT];
    aad.encode_into(&mut out);
    out
}

/// Why a value cannot be sealed, opened or re-wrapped. Never holds key or value bytes.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CryptoError {
    #[error("the sealed value is malformed")]
    Malformed,
    #[error("the sealed value has format version {0}, which this build cannot read")]
    UnknownFormat(u8),
    #[error("the sealed value needs master key {0}, which crypto.keys does not list")]
    UnknownKeyVersion(KeyVersion),
    #[error(
        "the sealed value does not open: it was changed, belongs to another row, or was sealed with another key"
    )]
    Unseal,
    #[error("the operating system's random source failed")]
    Random,
    #[error("sealing failed")]
    Seal,
}
