//! Sealing, opening and re-wrapping values.

mod support;

use std::io;
use std::sync::{Arc, Mutex, OnceLock};

use axon_crypto::{Aad, CryptoError, Keyring, Sealed};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use secrecy::{ExposeSecret, SecretBox};
use support::{entry, keyring};
use tracing_subscriber::fmt::format::FmtSpan;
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
fn current_header_matches_sealed_prefix() {
    for (keys, version) in [
        (keyring(&[entry("v1", 1)]), 1u32),
        (keyring(&[entry("v2", 2)]), 2u32),
    ] {
        let sealed = keys.seal(&value("sk-live-123"), &aad()).unwrap();
        let header = keys.current_header();
        assert_eq!(&header[..], &sealed.as_bytes()[..5]);
        assert_eq!(header[0], 1);
        assert_eq!(&header[1..], &version.to_be_bytes());
    }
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

#[test]
fn rewrap_keeps_the_value_bytes() {
    let sealed = keyring(&[entry("v1", 1)])
        .seal(&value("sk-live-123"), &aad())
        .unwrap();
    let rewrapped = keyring(&[entry("v1", 1), entry("v2", 2)])
        .rewrap(&sealed)
        .unwrap();
    assert_eq!(rewrapped.key_version().get(), 2);
    assert_eq!(rewrapped.as_bytes()[65..], sealed.as_bytes()[65..]);
    assert_ne!(rewrapped.as_bytes()[5..65], sealed.as_bytes()[5..65]);
}

#[test]
fn rewrap_then_dropping_the_old_key_keeps_values_readable() {
    let sealed = keyring(&[entry("v1", 1)])
        .seal(&value("sk-live-123"), &aad())
        .unwrap();
    let rewrapped = keyring(&[entry("v1", 1), entry("v2", 2)])
        .rewrap(&sealed)
        .unwrap();
    let opened = keyring(&[entry("v2", 2)]).open(&rewrapped, &aad()).unwrap();
    assert_eq!(opened.expose_secret(), b"sk-live-123");
}

#[test]
fn rewrap_or_open_without_its_version_names_it() {
    let sealed = keyring(&[entry("v1", 1)])
        .seal(&value("x"), &aad())
        .unwrap();
    let keys = keyring(&[entry("v2", 2)]);
    for error in [
        keys.rewrap(&sealed).unwrap_err(),
        keys.open(&sealed, &aad()).unwrap_err(),
    ] {
        let CryptoError::UnknownKeyVersion(version) = error else {
            panic!("expected an unknown version, got {error:?}");
        };
        assert_eq!(version.get(), 1);
    }
}

#[test]
fn rewrap_refuses_a_tampered_wrap() {
    let keys = keyring(&[entry("v1", 1), entry("v2", 2)]);
    let mut bytes = keys.seal(&value("x"), &aad()).unwrap().into_bytes();
    bytes[40] ^= 0x10;
    let tampered = Sealed::from_bytes(bytes).unwrap();
    assert_eq!(keys.rewrap(&tampered).unwrap_err(), CryptoError::Unseal);
}

/// A writer the subscriber shares with the test.
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl io::Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut logs = self.0.lock().map_err(|_| io::Error::other("poisoned"))?;
        logs.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A dispatcher that is registered for the life of the process, and never enabled.
///
/// While only one dispatcher is registered, `tracing` works out the interest of a callsite that a
/// thread reaches for the first time from that thread's own subscriber alone. A test thread
/// without a subscriber would then cache `never` for a span or an event that another thread's
/// capture wants. With this one registered next to the capture's own there are always two.
static ALWAYS_REGISTERED: OnceLock<tracing::Dispatch> = OnceLock::new();

#[test]
fn no_key_or_value_reaches_debug_errors_or_logs() {
    ALWAYS_REGISTERED
        .get_or_init(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::new()));
    let logs = Logs::default();
    let writer = logs.clone();
    // No colors: `axon-server` enables the `ansi` feature, which turns them on by default in a build
    // that has both, and escape codes split the text the test looks for.
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .with_span_events(FmtSpan::CLOSE)
        .with_writer(move || writer.clone())
        .finish();
    let guard = tracing::subscriber::set_default(subscriber);

    let master = [0x5au8; 32];
    let master_text = STANDARD.encode(master);
    let keys = Keyring::parse(&[format!("v1:{master_text}").into()]).unwrap();
    let rotated = Keyring::parse(&[format!("v1:{master_text}").into(), entry("v2", 2)]).unwrap();
    let sealed = keys.seal(&value("sk-live-123"), &aad()).unwrap();
    let opened = keys.open(&sealed, &aad()).unwrap();
    let rewrapped = rotated.rewrap(&sealed).unwrap();
    let error = keys
        .open(
            &sealed,
            &Aad::new("provider_credentials", "secret", OTHER_ROW),
        )
        .unwrap_err();
    drop(guard);

    let output = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(output.contains("provider_credentials"), "{output}");
    let master_hex = "5a".repeat(32);
    // The `Debug` of the bytes: `[115, 107, 45, …]` and `[90, 90, …]`.
    let value_bytes = format!("{:?}", b"sk-live-123".as_slice());
    let master_bytes = format!("{:?}", &master[..4]);
    let master_bytes = master_bytes.trim_end_matches(']');
    let printed = [
        output,
        format!("{keys:?}"),
        format!("{rotated:?}"),
        format!("{sealed:?}"),
        format!("{rewrapped:?}"),
        format!("{error:?}"),
        error.to_string(),
        format!("{opened:?}"),
    ];
    for text in printed {
        for secret in [
            "sk-live-123",
            master_text.as_str(),
            master_hex.as_str(),
            value_bytes.trim_end_matches(']'),
            master_bytes,
        ] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
    }
}
