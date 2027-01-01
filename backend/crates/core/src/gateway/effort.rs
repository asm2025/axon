//! Reasoning effort levels, the effort levels a model takes, provider effort values, and the
//! effort a router chooses for one step.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::str::FromStr;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// One of the seven reasoning effort levels axon knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReasoningEffort {
    None,
    Minimal,
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

impl ReasoningEffort {
    /// All seven levels, from the least to the most reasoning.
    pub const ALL: [Self; 7] = [
        Self::None,
        Self::Minimal,
        Self::Low,
        Self::Medium,
        Self::High,
        Self::XHigh,
        Self::Max,
    ];

    /// The `snake_case` name of the level.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Minimal => "minimal",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh => "xhigh",
            Self::Max => "max",
        }
    }

    /// Parses a level name, accepting only the seven known names.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|level| level.as_str() == name)
    }

    const fn index(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Minimal => 1,
            Self::Low => 2,
            Self::Medium => 3,
            Self::High => 4,
            Self::XHigh => 5,
            Self::Max => 6,
        }
    }
}

impl FromStr for ReasoningEffort {
    type Err = ();

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::parse(name).ok_or(())
    }
}

/// A set of reasoning effort levels, stored as a bit set so `ModelCapabilities` stays `Copy`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ReasoningEfforts(u8);

impl ReasoningEfforts {
    /// No level is taken.
    pub const EMPTY: Self = Self(0);

    /// The bit of `level`.
    const fn bit(level: ReasoningEffort) -> u8 {
        1 << level.index()
    }

    /// Whether `level` is in the set.
    #[must_use]
    pub const fn contains(self, level: ReasoningEffort) -> bool {
        self.0 & Self::bit(level) != 0
    }

    /// The levels of the set, in order.
    pub fn iter(self) -> impl Iterator<Item = ReasoningEffort> {
        ReasoningEffort::ALL
            .into_iter()
            .filter(move |level| self.contains(*level))
    }

    /// The highest level in the set that is below `level`, if any.
    fn below(self, level: ReasoningEffort) -> Option<ReasoningEffort> {
        self.iter()
            .filter(|candidate| *candidate != ReasoningEffort::None && *candidate < level)
            .last()
    }

    /// The lowest level in the set that reasons, if any.
    fn lowest_reasoning(self) -> Option<ReasoningEffort> {
        self.iter().find(|level| *level != ReasoningEffort::None)
    }

    /// Chooses the level to send for `level`, following axon's four rules:
    ///
    /// 1. a level the set takes goes out unchanged;
    /// 2. `none` without an equivalent is dropped, and a level that reasons is never replaced by
    ///    `none`;
    /// 3. `medium` becomes `high` when the model has `high`;
    /// 4. any other level becomes the next lower one, or the lowest one that reasons when there is
    ///    none below. Without any, it is dropped.
    #[must_use]
    pub fn choose(self, level: ReasoningEffort) -> Option<ReasoningEffort> {
        if self.contains(level) {
            return Some(level);
        }
        if level == ReasoningEffort::None {
            return None;
        }
        self.lowest_reasoning()?;
        if level == ReasoningEffort::Medium && self.contains(ReasoningEffort::High) {
            return Some(ReasoningEffort::High);
        }
        self.below(level).or_else(|| self.lowest_reasoning())
    }
}

impl FromIterator<ReasoningEffort> for ReasoningEfforts {
    fn from_iter<T: IntoIterator<Item = ReasoningEffort>>(iter: T) -> Self {
        let mut bits = 0_u8;
        for level in iter {
            bits |= Self::bit(level);
        }
        Self(bits)
    }
}

/// A value a provider accepts in `reasoning_effort`, when it is not a standard level name.
#[derive(Clone, PartialEq, Eq)]
pub enum EffortValue {
    Text(String),
    Number(serde_json::Number),
    Bool(bool),
}

impl fmt::Debug for EffortValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(_) => f.write_str("Text([REDACTED])"),
            Self::Number(_) => f.write_str("Number([REDACTED])"),
            Self::Bool(_) => f.write_str("Bool([REDACTED])"),
        }
    }
}

impl Serialize for EffortValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Text(text) => serializer.serialize_str(text),
            Self::Number(number) => number.serialize(serializer),
            Self::Bool(value) => serializer.serialize_bool(*value),
        }
    }
}

impl<'de> Deserialize<'de> for EffortValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct EffortValueVisitor;

        impl Visitor<'_> for EffortValueVisitor {
            type Value = EffortValue;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a text, a number or a boolean")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(EffortValue::Text(value.to_owned()))
            }

            fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
                Ok(EffortValue::Text(value))
            }

            fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
                Ok(EffortValue::Bool(value))
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
                Ok(EffortValue::Number(value.into()))
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
                Ok(EffortValue::Number(value.into()))
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
                serde_json::Number::from_f64(value)
                    .map(EffortValue::Number)
                    .ok_or_else(|| E::custom("the number is not finite"))
            }
        }

        deserializer.deserialize_any(EffortValueVisitor)
    }
}

impl EffortValue {
    /// The value of `json` when it is a text, a number or a boolean within effort bounds.
    #[must_use]
    pub fn from_json(json: &serde_json::Value) -> Option<Self> {
        match json {
            serde_json::Value::String(text) => {
                valid_effort_name(text).then(|| Self::Text(text.clone()))
            }
            serde_json::Value::Number(number) => Some(Self::Number(number.clone())),
            serde_json::Value::Bool(value) => Some(Self::Bool(*value)),
            _ => None,
        }
    }
}

/// Whether `name` is 1 to 64 characters after trimming, without control characters.
#[must_use]
pub fn valid_effort_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && trimmed.chars().count() <= 64
        && !trimmed.chars().any(char::is_control)
        && trimmed == name
}

/// The effort a request asked for: one of the seven levels, or any other accepted value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequestedEffort {
    Level(ReasoningEffort),
    Other(EffortValue),
}

impl RequestedEffort {
    /// Reads `json` as a requested effort. `None` for an object, an array or a text that breaks
    /// the effort-name bounds.
    #[must_use]
    pub fn from_json(json: &serde_json::Value) -> Option<Self> {
        match json {
            serde_json::Value::String(text) => {
                if let Some(level) = ReasoningEffort::parse(text) {
                    Some(Self::Level(level))
                } else {
                    valid_effort_name(text).then(|| Self::Other(EffortValue::Text(text.clone())))
                }
            }
            serde_json::Value::Number(number) => {
                Some(Self::Other(EffortValue::Number(number.clone())))
            }
            serde_json::Value::Bool(value) => Some(Self::Other(EffortValue::Bool(*value))),
            _ => None,
        }
    }
}

/// What a provider should send in the `reasoning_effort` field of a call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EffortChoice {
    /// Nothing was asked.
    Unset,
    /// A level the model takes.
    Level(ReasoningEffort),
    /// A value to send as it is.
    Value(EffortValue),
    /// The setting is dropped, and listed as `reasoning_effort` when requested.
    Dropped,
    /// The model's levels are unknown; the provider decides with its own table.
    Unknown(ReasoningEffort),
}

/// The effort levels a key defines for a provider or one model: level name to value. A `None`
/// value sends the name itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EffortMap(pub BTreeMap<String, Option<EffortValue>>);

impl Deref for EffortMap {
    type Target = BTreeMap<String, Option<EffortValue>>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for EffortMap {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl EffortMap {
    /// The value to send for `requested`: the entry of that name, else the one that the four
    /// rules choose among the standard levels the map defines. An entry without a value sends its
    /// name.
    #[must_use]
    pub fn resolve(&self, requested: &RequestedEffort) -> Option<EffortValue> {
        match requested {
            RequestedEffort::Level(level) => {
                if let Some(value) = self.0.get(level.as_str()) {
                    return Some(
                        value
                            .clone()
                            .unwrap_or_else(|| EffortValue::Text(level.as_str().to_owned())),
                    );
                }
                let defined: ReasoningEfforts = self
                    .0
                    .keys()
                    .filter_map(|name| ReasoningEffort::parse(name))
                    .collect();
                let chosen = defined.choose(*level)?;
                Some(
                    self.0
                        .get(chosen.as_str())
                        .cloned()
                        .flatten()
                        .unwrap_or_else(|| EffortValue::Text(chosen.as_str().to_owned())),
                )
            }
            RequestedEffort::Other(EffortValue::Text(name)) => self.0.get(name).map(|value| {
                value
                    .clone()
                    .unwrap_or_else(|| EffortValue::Text(name.clone()))
            }),
            RequestedEffort::Other(_) => None,
        }
    }
}

/// The settings of one model on a key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelSettings {
    /// The effort levels defined for this model.
    #[serde(default)]
    pub reasoning_efforts: Option<EffortMap>,
}

/// The settings an owner can give a provider key. They are no credential: a change records no
/// audit event, raises no revision and asks no provider.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeySettings {
    /// The effort levels defined for every model of the provider.
    #[serde(default)]
    pub reasoning_efforts: Option<EffortMap>,
    /// Per-model settings, keyed by model id.
    #[serde(default)]
    pub models: BTreeMap<String, ModelSettings>,
}

impl KeySettings {
    /// Whether no setting is present.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.reasoning_efforts.is_none() && self.models.is_empty()
    }

    /// The dictionary in effect for `model_id`: the model's, else the provider's.
    #[must_use]
    pub fn efforts_for(&self, model_id: &str) -> Option<&EffortMap> {
        self.models
            .get(model_id)
            .and_then(|model| model.reasoning_efforts.as_ref())
            .or(self.reasoning_efforts.as_ref())
    }
}
