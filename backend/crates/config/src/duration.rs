//! Durations as the configuration writes them, such as `30s` or `1h 30m`, for
//! `#[serde(with = "crate::duration")]`.

use std::time::Duration;

use serde::{Deserialize, Deserializer, Serializer, de, ser};

/// What is said about a text that is not a duration. It never repeats the text.
const INVALID: &str = "invalid duration: expected whole numbers with a unit of ms, s, m, h or d, \
    such as 30s, 5m or 1h 30m";

const NOT_WHOLE_MILLISECONDS: &str = "a duration must be a whole number of milliseconds";

/// The units larger than a millisecond with their length in seconds, largest first.
const UNITS: [(&str, u64); 4] = [("d", 86_400), ("h", 3_600), ("m", 60), ("s", 1)];

/// Writes `duration` in the largest unit that divides it exactly; zero is `0s`.
///
/// # Errors
///
/// Fails when `duration` is not a whole number of milliseconds.
pub(crate) fn serialize<S: Serializer>(
    duration: &Duration,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    if !duration.subsec_nanos().is_multiple_of(1_000_000) {
        return Err(ser::Error::custom(NOT_WHOLE_MILLISECONDS));
    }
    let text = if duration.is_zero() {
        "0s".to_owned()
    } else {
        UNITS
            .iter()
            .find(|(_, seconds)| {
                duration.subsec_nanos() == 0 && duration.as_secs().is_multiple_of(*seconds)
            })
            .map_or_else(
                || format!("{}ms", duration.as_millis()),
                |(unit, seconds)| format!("{}{unit}", duration.as_secs() / seconds),
            )
    };
    serializer.serialize_str(&text)
}

/// Reads one or more `<digits><unit>` groups, separated by nothing or one space, and adds them.
///
/// # Errors
///
/// Fails, without repeating the text, when it is not of that form or the sum is more than
/// `u64::MAX` milliseconds, the most [`serialize`] can write and this can read back.
pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Duration, D::Error> {
    parse(&String::deserialize(deserializer)?).ok_or_else(|| de::Error::custom(INVALID))
}

fn parse(mut text: &str) -> Option<Duration> {
    let mut total = Duration::ZERO;
    loop {
        let (number, rest) = split_run(text, |c| c.is_ascii_digit());
        let (unit, rest) = split_run(rest, |c| c.is_ascii_alphabetic());
        total = total.checked_add(group(number.parse().ok()?, unit)?)?;
        if rest.is_empty() {
            return u64::try_from(total.as_millis()).is_ok().then_some(total);
        }
        text = rest.strip_prefix(' ').unwrap_or(rest);
    }
}

/// The leading characters of `text` that `belongs` accepts, and what follows them.
fn split_run(text: &str, belongs: impl Fn(char) -> bool) -> (&str, &str) {
    let end = text.find(|c| !belongs(c)).unwrap_or(text.len());
    text.split_at(end)
}

fn group(number: u64, unit: &str) -> Option<Duration> {
    if unit == "ms" {
        return Some(Duration::from_millis(number));
    }
    let (_, seconds) = UNITS.iter().find(|(name, _)| *name == unit)?;
    number.checked_mul(*seconds).map(Duration::from_secs)
}

/// An optional duration, for `#[serde(default, with = "crate::duration::option")]`.
pub mod option {
    use std::time::Duration;

    use serde::{Deserialize, Deserializer, Serializer, de};

    use super::{INVALID, parse, serialize as write};

    /// Writes `duration`, or `null` when it is `None`.
    ///
    /// # Errors
    ///
    /// Fails when `duration` is not a whole number of milliseconds.
    #[expect(
        clippy::ref_option,
        reason = "serde `with` passes a reference to the field"
    )]
    pub fn serialize<S: Serializer>(
        duration: &Option<Duration>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match duration {
            Some(duration) => write(duration, serializer),
            None => serializer.serialize_none(),
        }
    }

    /// Reads a duration text, or `null` when it is `None`.
    ///
    /// # Errors
    ///
    /// Fails, without repeating the text, when it is not a duration.
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Duration>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .map(|text| parse(&text).ok_or_else(|| de::Error::custom(INVALID)))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde::de::value::{Error, StrDeserializer};
    use serde_json::value::Serializer;

    use super::{deserialize, serialize};

    const MESSAGE: &str = "invalid duration: expected whole numbers with a unit of ms, s, m, h or d, \
        such as 30s, 5m or 1h 30m";

    fn parse(text: &str) -> Result<Duration, Error> {
        deserialize(StrDeserializer::<Error>::new(text))
    }

    fn written(duration: Duration) -> Result<serde_json::Value, serde_json::Error> {
        serialize(&duration, Serializer)
    }

    #[test]
    fn parses_every_unit_and_combinations() {
        for (text, expected) in [
            ("0s", Duration::ZERO),
            ("1500ms", Duration::from_millis(1_500)),
            ("30s", Duration::from_secs(30)),
            ("5m", Duration::from_mins(5)),
            ("1h", Duration::from_hours(1)),
            ("365d", Duration::from_hours(365 * 24)),
            ("1h30m", Duration::from_mins(90)),
            ("1h 30m", Duration::from_mins(90)),
            ("1d 2h 3m 4s 5ms", Duration::from_millis(93_784_005)),
        ] {
            assert_eq!(parse(text).unwrap(), expected, "{text:?}");
        }
    }

    #[test]
    fn refuses_malformed_values() {
        for text in [
            "",
            " 30s",
            "30s ",
            "30",
            "s",
            "30 s",
            "1h  30m",
            "-5s",
            "1.5h",
            "30S",
            "5w",
            "99999999999999999999d",
            // Each number fits, but the product and the sum do not.
            "18446744073709551615d",
            "18446744073709551615s 1s",
            // The sum fits a `Duration`, but not the milliseconds it is written in.
            "18446744073709551615s 1ms",
            "18446744073709551615ms 1ms",
        ] {
            let error = parse(text).expect_err(text);
            assert_eq!(error.to_string(), MESSAGE, "{text:?}");
        }
    }

    #[test]
    fn the_longest_duration_it_reads_it_also_writes() {
        let longest = Duration::from_millis(u64::MAX);
        let text = written(longest).unwrap();

        assert_eq!(text, "18446744073709551615ms");
        assert_eq!(parse(text.as_str().unwrap()).unwrap(), longest);
    }

    #[test]
    fn serializes_in_the_largest_exact_unit() {
        for (duration, expected) in [
            (Duration::from_secs(30), "30s"),
            (Duration::from_mins(5), "5m"),
            (Duration::from_hours(365 * 24), "365d"),
            (Duration::from_millis(1_500), "1500ms"),
            (Duration::ZERO, "0s"),
            (Duration::from_mins(90), "90m"),
        ] {
            assert_eq!(written(duration).unwrap(), expected);
        }
        written(Duration::from_micros(1_500)).unwrap_err();
    }

    #[test]
    fn optional_durations_round_trip() {
        #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
        struct Wrapped {
            #[serde(default, with = "crate::duration::option")]
            wait: Option<Duration>,
        }

        let absent: Wrapped = serde_json::from_str("{}").unwrap();
        assert_eq!(absent.wait, None);
        let null: Wrapped = serde_json::from_str(r#"{"wait":null}"#).unwrap();
        assert_eq!(null.wait, None);
        assert_eq!(serde_json::to_string(&null).unwrap(), r#"{"wait":null}"#);
        let some: Wrapped = serde_json::from_str(r#"{"wait":"90s"}"#).unwrap();
        assert_eq!(some.wait, Some(Duration::from_secs(90)));
        assert_eq!(serde_json::to_string(&some).unwrap(), r#"{"wait":"90s"}"#);
        let bad = serde_json::from_str::<Wrapped>(r#"{"wait":"nope"}"#).unwrap_err();
        assert!(bad.to_string().contains(MESSAGE), "{bad}");
    }
}
