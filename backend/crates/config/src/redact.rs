//! What the dump writes in place of a secret. A `SecretString` has no `Serialize` of its own, so
//! every secret field names one of these.

use secrecy::SecretString;
use serde::{Serialize, Serializer};

const REDACTED: &str = "[REDACTED]";

pub(crate) fn secret<S: Serializer>(_: &SecretString, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(REDACTED)
}

/// An absent secret is written as absent, so the dump shows that it is not set.
#[expect(
    clippy::ref_option,
    reason = "`serialize_with` passes the field by reference"
)]
pub(crate) fn optional_secret<S: Serializer>(
    value: &Option<SecretString>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    value.as_ref().map(|_| REDACTED).serialize(serializer)
}

/// One placeholder per secret, so the dump shows how many there are.
pub(crate) fn secrets<S: Serializer>(
    values: &[SecretString],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(values.iter().map(|_| REDACTED))
}
