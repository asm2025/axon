//! Parsing the versioned master keys of `crypto.keys`.

mod support;

use axon_config::CryptoSettings;
use axon_crypto::{EntryFault, Keyring, KeyringError};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use secrecy::SecretString;
use support::{entry, keyring};

#[expect(
    clippy::unwrap_used,
    reason = "test helper, outside a `#[test]` function"
)]
fn fault_of(text: &str) -> KeyringError {
    Keyring::parse(&[SecretString::from(text.to_owned())]).unwrap_err()
}

fn key_text(len: usize) -> String {
    STANDARD.encode(vec![7u8; len])
}

#[test]
fn highest_version_is_current_whatever_the_order() {
    let keys = keyring(&[entry("v1", 1), entry("v3", 3), entry("v2", 2)]);
    assert_eq!(keys.current_version().get(), 3);
}

#[test]
fn empty_list_is_refused() {
    assert_eq!(Keyring::parse(&[]).unwrap_err(), KeyringError::Empty);
}

#[test]
fn entry_shapes_are_checked() {
    let key = key_text(32);
    for shape in [
        format!("1:{key}"),
        format!("v1{key}"),
        format!("x1:{key}"),
        format!(" v1:{key}"),
    ] {
        assert_eq!(
            fault_of(&shape),
            KeyringError::Entry {
                position: 1,
                reason: EntryFault::Shape
            },
            "{shape}"
        );
    }
    for version in ["v0", "v01", "v+1", "v", "v1 ", "v4294967296"] {
        assert_eq!(
            fault_of(&format!("{version}:{key}")),
            KeyringError::Entry {
                position: 1,
                reason: EntryFault::Version
            },
            "{version}"
        );
    }
    for bad_key in [
        key_text(31),
        key_text(33),
        "not base64!".to_owned(),
        format!("{key} "),
    ] {
        assert_eq!(
            fault_of(&format!("v1:{bad_key}")),
            KeyringError::Entry {
                position: 1,
                reason: EntryFault::Key
            },
            "{bad_key}"
        );
    }
    let second = Keyring::parse(&[entry("v1", 1), SecretString::from("v2:short".to_owned())]);
    assert_eq!(
        second.unwrap_err(),
        KeyringError::Entry {
            position: 2,
            reason: EntryFault::Key
        }
    );
}

#[test]
fn unpadded_and_padded_keys_both_parse() {
    let bytes = [9u8; 32];
    for text in [STANDARD.encode(bytes), STANDARD_NO_PAD.encode(bytes)] {
        let keys = keyring(&[SecretString::from(format!("v1:{text}"))]);
        assert_eq!(keys.current_version().get(), 1);
    }
}

#[test]
fn duplicate_versions_are_refused() {
    let error = Keyring::parse(&[entry("v2", 2), entry("v1", 1), entry("v2", 3)]).unwrap_err();
    let KeyringError::Duplicate { version } = error else {
        panic!("expected a duplicate, got {error:?}");
    };
    assert_eq!(version.get(), 2);
    assert_eq!(
        error.to_string(),
        "crypto.keys: v2 is listed more than once"
    );
}

#[test]
fn entry_errors_never_echo_the_entry() {
    let error = fault_of("v1:c2VjcmV0LXRleHQtdGhhdC1tdXN0LW5vdC1sZWFr!");
    for text in [error.to_string(), format!("{error:?}")] {
        assert!(!text.contains("c2VjcmV0"), "{text}");
        assert!(!text.contains('!'), "{text}");
    }
    assert_eq!(
        error.to_string(),
        "crypto.keys entry 1: the key must be base64 of exactly 32 bytes"
    );
    assert!(std::error::Error::source(&error).is_none());
}

#[test]
fn debug_lists_versions_only() {
    let keys = keyring(&[entry("v1", 1), entry("v2", 2)]);
    assert_eq!(
        format!("{keys:?}"),
        "Keyring { current: v2, versions: [v2, v1] }"
    );
}

#[test]
fn from_settings_reads_crypto_keys() {
    let settings = CryptoSettings {
        keys: vec![entry("v7", 1)],
    };
    assert_eq!(
        Keyring::from_settings(&settings)
            .unwrap()
            .current_version()
            .get(),
        7
    );
}

#[test]
fn keyring_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Keyring>();
}

#[test]
fn same_key_under_two_versions_is_refused() {
    let error = Keyring::parse(&[entry("v1", 1), entry("v3", 3), entry("v2", 1)]).unwrap_err();
    let KeyringError::SameKey { first, second } = error else {
        panic!("expected the same key twice, got {error:?}");
    };
    assert_eq!((first.get(), second.get()), (1, 2));
    assert_eq!(
        error.to_string(),
        "crypto.keys: v1 and v2 hold the same key"
    );
}
