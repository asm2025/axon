//! The signing keys of the test issuer.

use aws_lc_rs::encoding::{AsDer, Pkcs8V1Der};
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair as _};
use jsonwebtoken::jwk::Jwk;
use jsonwebtoken::{Algorithm, EncodingKey};

use super::TestkitError;
use crate::keys::pkcs1_from_pkcs8;

/// A private key, and its public half as the JWKS lists it.
pub(crate) struct SigningKey {
    pub(crate) kid: String,
    pub(crate) alg: Algorithm,
    pub(crate) encoding: EncodingKey,
    pub(crate) jwk: Jwk,
}

impl SigningKey {
    /// A fresh RS256 key.
    pub(crate) fn rsa(kid: String) -> Result<Self, TestkitError> {
        let pair = KeyPair::generate(KeySize::Rsa2048).map_err(|_| TestkitError::Key)?;
        let pkcs8 = AsDer::<Pkcs8V1Der>::as_der(&pair).map_err(|_| TestkitError::Key)?;
        let encoding = EncodingKey::from_rsa_der(
            pkcs1_from_pkcs8(pkcs8.as_ref()).map_err(|_| TestkitError::Key)?,
        );
        Self::new(kid, Algorithm::RS256, encoding)
    }

    /// A fresh ES256 key.
    pub(crate) fn ec(kid: String) -> Result<Self, TestkitError> {
        let pkcs8 = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_FIXED_SIGNING)
            .and_then(|pair| pair.to_pkcs8v1())
            .map_err(|_| TestkitError::Key)?;
        let encoding = EncodingKey::from_ec_der(pkcs8.as_ref());
        Self::new(kid, Algorithm::ES256, encoding)
    }

    fn new(kid: String, alg: Algorithm, encoding: EncodingKey) -> Result<Self, TestkitError> {
        let mut jwk = Jwk::from_encoding_key(&encoding, alg).map_err(|_| TestkitError::Key)?;
        jwk.common.key_id = Some(kid.clone());
        Ok(Self {
            kid,
            alg,
            encoding,
            jwk,
        })
    }

    /// The DER of an RSA key's public half, as a PKCS#1 `RSAPublicKey`.
    pub(crate) fn rsa_public_der(&self) -> Result<Vec<u8>, TestkitError> {
        let pair = KeyPair::from_der(self.encoding.as_bytes()).map_err(|_| TestkitError::Key)?;
        Ok(pair.public_key().as_ref().to_vec())
    }
}
