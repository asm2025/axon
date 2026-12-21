//! RSA private-key helpers shared by the sign-in test kit and `xtask`.

use thiserror::Error;

const INTEGER: u8 = 0x02;
const OCTET_STRING: u8 = 0x04;
const SEQUENCE: u8 = 0x30;

/// Why a private key could not be read.
#[derive(Debug, Error)]
pub enum KeyError {
    /// The DER is not a PKCS#8 `PrivateKeyInfo` with nothing after it.
    #[error("not a PKCS#8 RSA private key")]
    NotPkcs8,
}

/// The PKCS#1 `RSAPrivateKey` inside a PKCS#8 `PrivateKeyInfo` (RFC 5208). `aws-lc-rs` exports
/// only the latter and `jsonwebtoken` reads only the former.
///
/// # Errors
///
/// [`KeyError::NotPkcs8`] when `der` is not a `PrivateKeyInfo`, or has bytes after it.
pub fn pkcs1_from_pkcs8(der: &[u8]) -> Result<&[u8], KeyError> {
    let (info, trailing) = element(der, SEQUENCE)?;
    if !trailing.is_empty() {
        return Err(KeyError::NotPkcs8);
    }
    let (_version, rest) = element(info, INTEGER)?;
    let (_algorithm, rest) = element(rest, SEQUENCE)?;
    let (private_key, _) = element(rest, OCTET_STRING)?;
    Ok(private_key)
}

/// The contents of the DER element of type `tag` that `input` starts with, and what follows it.
fn element(input: &[u8], tag: u8) -> Result<(&[u8], &[u8]), KeyError> {
    let [found, first, rest @ ..] = input else {
        return Err(KeyError::NotPkcs8);
    };
    if *found != tag {
        return Err(KeyError::NotPkcs8);
    }
    // Short form: the byte is the length. Long form: it counts the bytes of the length that follow;
    // a count of zero is the indefinite form, which DER does not have.
    let (length, rest) = if *first < 0x80 {
        (usize::from(*first), rest)
    } else {
        let count = usize::from(*first & 0x7f);
        if count == 0 || count > size_of::<usize>() {
            return Err(KeyError::NotPkcs8);
        }
        let (bytes, rest) = rest.split_at_checked(count).ok_or(KeyError::NotPkcs8)?;
        let length = bytes
            .iter()
            .fold(0, |length, byte| length << 8 | usize::from(*byte));
        (length, rest)
    };
    rest.split_at_checked(length).ok_or(KeyError::NotPkcs8)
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
                matches!(pkcs1_from_pkcs8(input), Err(KeyError::NotPkcs8)),
                "{:?}",
                &input[..input.len().min(12)]
            );
        }
    }
}
