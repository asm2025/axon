//! The signing keys of the test issuer.

use aws_lc_rs::encoding::{AsDer, Pkcs8V1Der};
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair as _};
use jsonwebtoken::jwk::Jwk;
use jsonwebtoken::{Algorithm, EncodingKey};

use super::TestkitError;

const INTEGER: u8 = 0x02;
const OCTET_STRING: u8 = 0x04;
const SEQUENCE: u8 = 0x30;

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
        let encoding = EncodingKey::from_rsa_der(pkcs1_from_pkcs8(pkcs8.as_ref())?);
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

/// The PKCS#1 `RSAPrivateKey` inside a PKCS#8 `PrivateKeyInfo` (RFC 5208). `aws-lc-rs` exports
/// only the latter and `jsonwebtoken` reads only the former.
///
/// # Errors
///
/// [`TestkitError::Key`] when `der` is not a `PrivateKeyInfo`, or has bytes after it.
pub(crate) fn pkcs1_from_pkcs8(der: &[u8]) -> Result<&[u8], TestkitError> {
    let (info, trailing) = element(der, SEQUENCE)?;
    if !trailing.is_empty() {
        return Err(TestkitError::Key);
    }
    let (_version, rest) = element(info, INTEGER)?;
    let (_algorithm, rest) = element(rest, SEQUENCE)?;
    let (private_key, _) = element(rest, OCTET_STRING)?;
    Ok(private_key)
}

/// The contents of the DER element of type `tag` that `input` starts with, and what follows it.
fn element(input: &[u8], tag: u8) -> Result<(&[u8], &[u8]), TestkitError> {
    let [found, first, rest @ ..] = input else {
        return Err(TestkitError::Key);
    };
    if *found != tag {
        return Err(TestkitError::Key);
    }
    // Short form: the byte is the length. Long form: it counts the bytes of the length that follow;
    // a count of zero is the indefinite form, which DER does not have.
    let (length, rest) = if *first < 0x80 {
        (usize::from(*first), rest)
    } else {
        let count = usize::from(*first & 0x7f);
        if count == 0 || count > size_of::<usize>() {
            return Err(TestkitError::Key);
        }
        let (bytes, rest) = rest.split_at_checked(count).ok_or(TestkitError::Key)?;
        let length = bytes
            .iter()
            .fold(0, |length, byte| length << 8 | usize::from(*byte));
        (length, rest)
    };
    rest.split_at_checked(length).ok_or(TestkitError::Key)
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::encoding::{AsDer, Pkcs8V1Der};
    use aws_lc_rs::rsa::{KeyPair, KeySize};
    use jsonwebtoken::jwk::Jwk;
    use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
    use serde_json::{Value, json};

    use super::*;

    fn pkcs8() -> Vec<u8> {
        let pair = KeyPair::generate(KeySize::Rsa2048).unwrap();
        let der = AsDer::<Pkcs8V1Der>::as_der(&pair).unwrap();
        der.as_ref().to_vec()
    }

    #[test]
    fn pkcs1_from_pkcs8_gives_a_signing_key() {
        let der = pkcs8();
        let key = EncodingKey::from_rsa_der(pkcs1_from_pkcs8(&der).unwrap());
        let jwk = Jwk::from_encoding_key(&key, Algorithm::RS256).unwrap();
        let claims = json!({ "sub": "alice", "exp": 1 });

        let token = encode(&Header::new(Algorithm::RS256), &claims, &key).unwrap();

        let mut validation = Validation::new(Algorithm::RS256);
        validation.validate_exp = false;
        let decoding = DecodingKey::from_jwk(&jwk).unwrap();
        let data = decode::<Value>(&token, &decoding, &validation).unwrap();
        assert_eq!(data.claims, claims);
    }

    #[test]
    fn pkcs1_from_pkcs8_refuses_bad_input() {
        let der = pkcs8();
        let mut wrong_tag = der.clone();
        wrong_tag[0] = 0x31;
        let mut trailing = der.clone();
        trailing.push(0);
        let huge_length = [0x30, 0x88, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
        let inputs: [&[u8]; 10] = [
            &[],
            &[0x30],
            &der[..der.len() / 2],
            &wrong_tag,
            // Bytes after the outer element.
            &trailing,
            // A length past the end, short and long form.
            &[0x30, 0x05, 0x02],
            &huge_length,
            // Indefinite, and longer than any length can be.
            &[0x30, 0x80, 0x00, 0x00],
            &[0x30, 0x89, 1, 0, 0, 0, 0, 0, 0, 0, 0],
            // Long form with its length bytes missing.
            &[0x30, 0x82, 0x01],
        ];

        for input in inputs {
            assert!(
                matches!(pkcs1_from_pkcs8(input), Err(TestkitError::Key)),
                "{:?}",
                &input[..input.len().min(12)]
            );
        }
    }
}
