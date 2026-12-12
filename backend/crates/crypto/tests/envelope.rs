//! Sealing, opening and re-wrapping values.

mod support;

use axon_crypto::{Aad, CryptoError, Sealed};
use secrecy::{ExposeSecret, SecretBox};
use support::{entry, keyring};
use uuid::Uuid;

const ROW: Uuid = Uuid::from_u128(0x0193_d1c4_8f2a_7c3e_9b5d_1a2b_3c4d_5e6f);
const OTHER_ROW: Uuid = Uuid::from_u128(0x0193_d1c4_8f2a_7c3e_9b5d_1a2b_3c4d_5e70);

fn aad() -> Aad {
    Aad::new("provider_credentials", "secret", ROW)
}

fn value(text: &str) -> SecretBox<[u8]> {
    SecretBox::new(text.as_bytes().into())
}

fn sealed_bytes(bytes: Vec<u8>) -> Result<Sealed, CryptoError> {
    Sealed::from_bytes(bytes)
}

#[test]
fn round_trip() {
    let keys = keyring(&[entry("v1", 1)]);
    let sealed = keys.seal(&value("sk-live-123"), &aad()).unwrap();
    assert_eq!(sealed.as_bytes().len(), 93 + 11);
    assert_eq!(sealed.as_bytes()[0], 1);
    assert_eq!(sealed.key_version(), keys.current_version());
    let opened = keys.open(&sealed, &aad()).unwrap();
    assert_eq!(opened.expose_secret(), b"sk-live-123");
}

#[test]
fn empty_value_round_trips() {
    let keys = keyring(&[entry("v1", 1)]);
    let sealed = keys.seal(&value(""), &aad()).unwrap();
    assert_eq!(sealed.as_bytes().len(), 93);
    assert_eq!(keys.open(&sealed, &aad()).unwrap().expose_secret(), b"");
}

#[test]
fn sealing_twice_gives_different_blobs() {
    let keys = keyring(&[entry("v1", 1)]);
    let first = keys.seal(&value("same"), &aad()).unwrap();
    let second = keys.seal(&value("same"), &aad()).unwrap();
    for range in [5..17, 17..65, 65..77, 77..first.as_bytes().len()] {
        assert_ne!(
            first.as_bytes()[range.clone()],
            second.as_bytes()[range.clone()],
            "{range:?}"
        );
    }
}

#[test]
fn copied_to_another_row_column_or_table_fails_to_open() {
    let keys = keyring(&[entry("v1", 1)]);
    let sealed = keys.seal(&value("sk-live-123"), &aad()).unwrap();
    for other in [
        Aad::new("provider_credentials", "secret", OTHER_ROW),
        Aad::new("provider_credentials", "other", ROW),
        Aad::new("kaggle_sessions", "secret", ROW),
        Aad::new("provider_credentialss", "ecret", ROW),
    ] {
        assert_eq!(
            keys.open(&sealed, &other).unwrap_err(),
            CryptoError::Unseal,
            "{other:?}"
        );
    }
}

#[test]
fn every_flipped_bit_fails_to_open() {
    let keys = keyring(&[entry("v1", 1)]);
    let sealed = keys.seal(&value("abcd"), &aad()).unwrap().into_bytes();
    for index in 0..sealed.len() {
        for bit in 0..8 {
            let mut bytes = sealed.clone();
            bytes[index] ^= 1 << bit;
            let result = sealed_bytes(bytes).and_then(|blob| keys.open(&blob, &aad()));
            let error = result
                .err()
                .unwrap_or_else(|| panic!("byte {index} bit {bit} opened"));
            match index {
                0 => assert!(matches!(error, CryptoError::UnknownFormat(_)), "{error:?}"),
                1..=4 => assert!(
                    matches!(
                        error,
                        CryptoError::Malformed
                            | CryptoError::UnknownKeyVersion(_)
                            | CryptoError::Unseal
                    ),
                    "{error:?}"
                ),
                _ => assert_eq!(error, CryptoError::Unseal, "byte {index} bit {bit}"),
            }
        }
    }
}

#[test]
fn relabeled_key_version_fails_to_open() {
    let keys = keyring(&[entry("v1", 1), entry("v2", 2)]);
    let mut bytes = keys
        .seal(&value("sk-live-123"), &aad())
        .unwrap()
        .into_bytes();
    bytes[1..5].copy_from_slice(&1u32.to_be_bytes());
    let relabeled = sealed_bytes(bytes).unwrap();
    assert_eq!(relabeled.key_version().get(), 1);
    assert_eq!(
        keys.open(&relabeled, &aad()).unwrap_err(),
        CryptoError::Unseal
    );
}

#[test]
fn short_or_unknown_blobs_are_refused_without_panicking() {
    let mut short = vec![0u8; 92];
    short[0] = 1;
    for bytes in [Vec::new(), vec![1], short] {
        assert_eq!(sealed_bytes(bytes).unwrap_err(), CryptoError::Malformed);
    }
    let mut zero_version = vec![0u8; 93];
    zero_version[0] = 1;
    assert_eq!(
        sealed_bytes(zero_version).unwrap_err(),
        CryptoError::Malformed
    );
    for format in [0u8, 2] {
        let mut bytes = vec![0u8; 93];
        bytes[0] = format;
        bytes[4] = 1;
        assert_eq!(
            sealed_bytes(bytes).unwrap_err(),
            CryptoError::UnknownFormat(format)
        );
    }
}

#[test]
fn unknown_key_version_is_named() {
    let sealed = keyring(&[entry("v5", 5)])
        .seal(&value("x"), &aad())
        .unwrap();
    let error = keyring(&[entry("v1", 1)])
        .open(&sealed, &aad())
        .unwrap_err();
    let CryptoError::UnknownKeyVersion(version) = error else {
        panic!("expected an unknown version, got {error:?}");
    };
    assert_eq!(version.get(), 5);
    assert!(error.to_string().contains("v5"), "{error}");
}

#[test]
fn opens_with_any_listed_version() {
    let sealed = keyring(&[entry("v1", 1)])
        .seal(&value("old"), &aad())
        .unwrap();
    let rotated = keyring(&[entry("v1", 1), entry("v2", 2)]);
    assert_eq!(
        rotated.open(&sealed, &aad()).unwrap().expose_secret(),
        b"old"
    );
    let fresh = rotated.seal(&value("new"), &aad()).unwrap();
    assert_eq!(fresh.key_version().get(), 2);
}

#[test]
fn sealed_debug_shows_only_its_shape() {
    let sealed = keyring(&[entry("v2", 2)])
        .seal(&value("abcde"), &aad())
        .unwrap();
    assert_eq!(
        format!("{sealed:?}"),
        "Sealed { format: 1, key_version: v2, len: 98 }"
    );
}
