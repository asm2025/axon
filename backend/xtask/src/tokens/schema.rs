//! Typed model of `docs/design/system/tokens.json` and its unit conversions.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

pub(crate) const TOKENS_PATH: &str = "docs/design/system/tokens.json";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tokens {
    #[expect(
        dead_code,
        reason = "present in tokens.json and validated by deserialization"
    )]
    pub(crate) name: String,
    #[expect(
        dead_code,
        reason = "present in tokens.json and validated by deserialization"
    )]
    pub(crate) version: u32,
    pub(crate) color: ColorSection,
    #[serde(rename = "type")]
    pub(crate) typography: TypeSection,
    pub(crate) spacing: SpacingSection,
    pub(crate) radius: RadiusSection,
    pub(crate) shadow: ShadowSection,
    pub(crate) layout: LayoutSection,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ColorSection {
    #[expect(
        dead_code,
        reason = "present in tokens.json and validated by deserialization"
    )]
    pub(crate) note: Option<String>,
    #[expect(
        dead_code,
        reason = "present in tokens.json and validated by deserialization"
    )]
    pub(crate) themes: Vec<Theme>,
    pub(crate) tokens: Vec<ColorToken>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Theme {
    #[expect(
        dead_code,
        reason = "present in tokens.json and validated by deserialization"
    )]
    pub(crate) id: String,
    #[expect(
        dead_code,
        reason = "present in tokens.json and validated by deserialization"
    )]
    pub(crate) name: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ColorToken {
    pub(crate) name: String,
    pub(crate) value: ColorValue,
    pub(crate) usage: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ColorValue {
    Themed { dark: String, light: String },
    Single(String),
}

impl<'de> Deserialize<'de> for ColorValue {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;

        let value = serde_json::Value::deserialize(deserializer)?;
        match value {
            serde_json::Value::String(single) => Ok(Self::Single(single)),
            serde_json::Value::Object(mut map) => {
                if let Some(key) = map.keys().find(|key| *key != "dark" && *key != "light") {
                    return Err(D::Error::unknown_field(key, &["dark", "light"]));
                }
                let dark = map.remove("dark");
                let light = map.remove("light");
                match (dark, light) {
                    (
                        Some(serde_json::Value::String(dark)),
                        Some(serde_json::Value::String(light)),
                    ) => Ok(Self::Themed { dark, light }),
                    _ => Err(D::Error::custom(
                        "a color value must be a hex string or an object with dark and light hex strings",
                    )),
                }
            }
            other => Err(D::Error::custom(format!("invalid color value: {other}"))),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TypeSection {
    pub(crate) fonts: Vec<FontFile>,
    pub(crate) families: Families,
    pub(crate) groups: Vec<TypeGroup>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FontFile {
    pub(crate) family: String,
    pub(crate) file: String,
    pub(crate) weight: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Families {
    pub(crate) display: String,
    pub(crate) sans: String,
    pub(crate) mono: String,
}

impl Families {
    pub(crate) fn get(&self, key: &str) -> Option<&str> {
        match key {
            "display" => Some(&self.display),
            "sans" => Some(&self.sans),
            "mono" => Some(&self.mono),
            _ => None,
        }
    }

    pub(crate) fn entries(&self) -> [(&'static str, &str); 3] {
        [
            ("display", &self.display),
            ("sans", &self.sans),
            ("mono", &self.mono),
        ]
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TypeGroup {
    pub(crate) name: String,
    pub(crate) family: String,
    pub(crate) styles: Vec<TypeStyle>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TypeStyle {
    pub(crate) name: String,
    pub(crate) font_size: String,
    pub(crate) line_height: String,
    pub(crate) font_weight: u32,
    pub(crate) letter_spacing: Option<String>,
    pub(crate) optical_size: Option<u32>,
    #[expect(
        dead_code,
        reason = "present in tokens.json and validated by deserialization"
    )]
    pub(crate) sample: Option<String>,
    pub(crate) usage: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SpacingSection {
    #[expect(
        dead_code,
        reason = "present in tokens.json and validated by deserialization"
    )]
    pub(crate) note: Option<String>,
    pub(crate) tokens: Vec<ScaleToken>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RadiusSection {
    #[expect(
        dead_code,
        reason = "present in tokens.json and validated by deserialization"
    )]
    pub(crate) note: Option<String>,
    pub(crate) tokens: Vec<ScaleToken>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ScaleToken {
    pub(crate) name: String,
    pub(crate) value: String,
    pub(crate) usage: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ShadowSection {
    #[expect(
        dead_code,
        reason = "present in tokens.json and validated by deserialization"
    )]
    pub(crate) note: Option<String>,
    pub(crate) tokens: Vec<ShadowToken>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ShadowToken {
    pub(crate) name: String,
    pub(crate) value: ShadowValue,
    pub(crate) usage: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ShadowValue {
    pub(crate) dark: String,
    pub(crate) light: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LayoutSection {
    #[expect(
        dead_code,
        reason = "present in tokens.json and validated by deserialization"
    )]
    pub(crate) note: Option<String>,
    pub(crate) tokens: Vec<ScaleToken>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ColorPair {
    pub(crate) dark: String,
    pub(crate) light: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShadowSpec {
    pub(crate) offset_x: f64,
    pub(crate) offset_y: f64,
    pub(crate) blur: f64,
    pub(crate) red: u8,
    pub(crate) green: u8,
    pub(crate) blue: u8,
    pub(crate) alpha: u8,
}

pub(crate) fn load(root: &Path) -> Result<Tokens> {
    let path = root.join(TOKENS_PATH);
    let raw =
        fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
    parse(&raw)
}

pub(crate) fn parse(json: &str) -> Result<Tokens> {
    let tokens: Tokens =
        serde_json::from_str(json).context("cannot parse docs/design/system/tokens.json")?;
    ensure_unique(
        "color token",
        tokens.color.tokens.iter().map(|token| token.name.as_str()),
    )?;
    ensure_unique(
        "shadow token",
        tokens.shadow.tokens.iter().map(|token| token.name.as_str()),
    )?;
    ensure_unique(
        "spacing token",
        tokens
            .spacing
            .tokens
            .iter()
            .map(|token| token.name.as_str()),
    )?;
    ensure_unique(
        "radius token",
        tokens.radius.tokens.iter().map(|token| token.name.as_str()),
    )?;
    ensure_unique(
        "layout token",
        tokens.layout.tokens.iter().map(|token| token.name.as_str()),
    )?;
    ensure_unique(
        "font",
        tokens
            .typography
            .fonts
            .iter()
            .map(|font| font.family.as_str()),
    )?;
    ensure_unique(
        "type style",
        tokens
            .typography
            .groups
            .iter()
            .flat_map(|group| group.styles.iter().map(|style| style.name.as_str())),
    )?;
    for token in &tokens.color.tokens {
        resolve_color(&tokens, &token.name)?;
    }
    Ok(tokens)
}

fn ensure_unique<'a>(kind: &str, names: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for name in names {
        if !seen.insert(name) {
            bail!("duplicate {kind} '{name}'");
        }
    }
    Ok(())
}

pub(crate) fn resolve_color(tokens: &Tokens, name: &str) -> Result<ColorPair> {
    let mut stack = Vec::new();
    resolve_named(tokens, name, &mut stack)
}

fn resolve_named(tokens: &Tokens, name: &str, stack: &mut Vec<String>) -> Result<ColorPair> {
    if stack.iter().any(|seen| seen == name) {
        let mut chain = stack.clone();
        chain.push(name.to_owned());
        bail!("color alias cycle: {}", chain.join(" -> "));
    }
    let token = tokens
        .color
        .tokens
        .iter()
        .find(|token| token.name == name)
        .with_context(|| format!("unknown color token '{name}'"))?;
    stack.push(name.to_owned());
    let resolved = match &token.value {
        ColorValue::Themed { dark, light } => {
            validate_hex(dark)?;
            validate_hex(light)?;
            Ok(ColorPair {
                dark: dark.clone(),
                light: light.clone(),
            })
        }
        ColorValue::Single(value) => {
            if let Some(alias) = alias_name(value) {
                resolve_named(tokens, &alias, stack)
                    .with_context(|| format!("cannot resolve alias '{alias}' in token '{name}'"))
            } else {
                validate_hex(value)?;
                Ok(ColorPair {
                    dark: value.clone(),
                    light: value.clone(),
                })
            }
        }
    };
    stack.pop();
    resolved
}

fn alias_name(value: &str) -> Option<String> {
    let inner = value.strip_prefix('{')?.strip_suffix('}')?;
    (!inner.is_empty()).then(|| inner.to_owned())
}

fn validate_hex(value: &str) -> Result<()> {
    let valid = value.len() == 7
        && value.starts_with('#')
        && value[1..].chars().all(|ch| ch.is_ascii_hexdigit());
    if !valid {
        bail!("invalid hex color '{value}'");
    }
    Ok(())
}

pub(crate) fn color_alias(tokens: &Tokens, name: &str) -> Option<String> {
    let token = tokens
        .color
        .tokens
        .iter()
        .find(|token| token.name == name)?;
    match &token.value {
        ColorValue::Single(value) => alias_name(value),
        ColorValue::Themed { .. } => None,
    }
}

pub(crate) fn required_ttf_files(tokens: &Tokens) -> Result<BTreeSet<String>> {
    let mut required = BTreeSet::new();
    for group in &tokens.typography.groups {
        let css = tokens
            .typography
            .families
            .get(&group.family)
            .with_context(|| {
                format!(
                    "unknown type family '{}' in group '{}'",
                    group.family, group.name
                )
            })?;
        let stack = parse_families(css);
        let primary = stack.first().with_context(|| {
            format!(
                "type family '{}' in group '{}' is empty",
                group.family, group.name
            )
        })?;
        if !tokens
            .typography
            .fonts
            .iter()
            .any(|font| font.family == *primary)
        {
            bail!(
                "primary type family '{primary}' in group '{}' is not listed in type.fonts",
                group.name
            );
        }
        let compact: String = primary.chars().filter(|ch| !ch.is_whitespace()).collect();
        for style in &group.styles {
            let weight = round_flutter_weight(style.font_weight)?;
            let weight_name = flutter_weight_name(weight)?;
            required.insert(format!("{compact}-{weight_name}.ttf"));
        }
    }
    Ok(required)
}

pub(crate) fn round_flutter_weight(weight: u32) -> Result<u16> {
    if !(100..=999).contains(&weight) {
        bail!("font weight {weight} is outside 100..=999");
    }
    u16::try_from((weight / 100) * 100).context("rounded font weight does not fit in u16")
}

pub(crate) fn flutter_weight_name(weight: u16) -> Result<&'static str> {
    match weight {
        100 => Ok("Thin"),
        200 => Ok("ExtraLight"),
        300 => Ok("Light"),
        400 => Ok("Regular"),
        500 => Ok("Medium"),
        600 => Ok("SemiBold"),
        700 => Ok("Bold"),
        800 => Ok("ExtraBold"),
        900 => Ok("Black"),
        _ => bail!("no standard font weight name for {weight}"),
    }
}

pub(crate) fn parse_px(value: &str) -> Result<f64> {
    let number = value
        .trim()
        .strip_suffix("px")
        .with_context(|| format!("expected a px value, got '{value}'"))?;
    number
        .trim()
        .parse::<f64>()
        .with_context(|| format!("invalid px value '{value}'"))
}

fn parse_shadow_length(value: &str) -> Result<f64> {
    if value == "0" {
        return Ok(0.0);
    }
    parse_px(value)
}

pub(crate) fn parse_em(value: &str) -> Result<f64> {
    let number = value
        .trim()
        .strip_suffix("em")
        .with_context(|| format!("expected an em value, got '{value}'"))?;
    number
        .trim()
        .parse::<f64>()
        .with_context(|| format!("invalid em value '{value}'"))
}

pub(crate) fn parse_shadow(value: &str) -> Result<ShadowSpec> {
    let trimmed = value.trim();
    let open = trimmed
        .find("rgba(")
        .with_context(|| format!("shadow '{value}' has no rgba() color"))?;
    let offsets = trimmed[..open].split_whitespace().collect::<Vec<_>>();
    if offsets.len() != 3 {
        bail!("shadow '{value}' must have three pixel lengths before rgba()");
    }
    let offset_x = parse_shadow_length(offsets[0])?;
    let offset_y = parse_shadow_length(offsets[1])?;
    let blur_radius = parse_shadow_length(offsets[2])?;
    let close = trimmed[open..]
        .find(')')
        .with_context(|| format!("shadow '{value}' has an unclosed rgba()"))?;
    let color = &trimmed[open + "rgba(".len()..open + close];
    if !trimmed[open + close + 1..].trim().is_empty() {
        bail!("shadow '{value}' has trailing content after rgba()");
    }
    let components = color.split(',').map(str::trim).collect::<Vec<_>>();
    if components.len() != 4 {
        bail!("shadow '{value}' must have four rgba components");
    }
    let channel = |text: &str| -> Result<u8> {
        let parsed = text
            .parse::<u8>()
            .with_context(|| format!("invalid shadow channel '{text}' in '{value}'"))?;
        Ok(parsed)
    };
    let red_channel = channel(components[0])?;
    let green_channel = channel(components[1])?;
    let blue_channel = channel(components[2])?;
    let alpha_value = components[3]
        .parse::<f64>()
        .with_context(|| format!("invalid shadow alpha '{}' in '{value}'", components[3]))?;
    if !(0.0..=1.0).contains(&alpha_value) {
        bail!("shadow alpha {alpha_value} in '{value}' is outside 0..=1");
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "alpha is validated to 0..=1, so alpha * 255 rounds into 0..=255"
    )]
    let alpha = (alpha_value * 255.0).round() as u8;
    Ok(ShadowSpec {
        offset_x,
        offset_y,
        blur: blur_radius,
        red: red_channel,
        green: green_channel,
        blue: blue_channel,
        alpha,
    })
}

pub(crate) fn parse_families(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            part.strip_prefix('"')
                .and_then(|inner| inner.strip_suffix('"'))
                .or_else(|| {
                    part.strip_prefix('\'')
                        .and_then(|inner| inner.strip_suffix('\''))
                })
                .unwrap_or(part)
                .to_owned()
        })
        .collect()
}

pub(crate) fn format_number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        let rounded = (value * 1000.0).round() / 1000.0;
        format!("{rounded}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn real_tokens_json() -> String {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        fs::read_to_string(root.join(TOKENS_PATH)).unwrap()
    }

    #[test]
    fn parses_real_design_system_tokens_json() {
        let tokens = parse(&real_tokens_json()).unwrap();
        assert_eq!(tokens.color.tokens.len(), 17);
        assert_eq!(tokens.shadow.tokens.len(), 1);
        assert_eq!(tokens.spacing.tokens.len(), 8);
        assert_eq!(tokens.radius.tokens.len(), 5);
        assert_eq!(tokens.layout.tokens.len(), 6);
        assert_eq!(tokens.typography.fonts.len(), 3);
        let style_count: usize = tokens
            .typography
            .groups
            .iter()
            .map(|group| group.styles.len())
            .sum();
        assert_eq!(style_count, 14);

        let ink_logo = resolve_color(&tokens, "ink-logo").unwrap();
        assert_eq!(ink_logo.dark, "#f4eff1");
        assert_eq!(ink_logo.light, "#1d1a1c");
        let focus = resolve_color(&tokens, "focus").unwrap();
        assert_eq!(focus.dark, "#ff5a26");
        assert_eq!(focus.light, "#c43a0b");
        let signal = resolve_color(&tokens, "signal").unwrap();
        assert_eq!(signal.dark, "#f04f1c");
        assert_eq!(signal.light, "#f04f1c");

        let required = required_ttf_files(&tokens).unwrap();
        let expected: BTreeSet<String> = [
            "BricolageGrotesque-Bold.ttf",
            "BricolageGrotesque-SemiBold.ttf",
            "JetBrainsMono-Medium.ttf",
            "JetBrainsMono-Regular.ttf",
            "JetBrainsMono-SemiBold.ttf",
            "Onest-Medium.ttf",
            "Onest-Regular.ttf",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert_eq!(required, expected);
    }

    #[test]
    fn rejects_an_unknown_field() {
        let json = real_tokens_json();
        let bad_color = json.replacen(
            "\"name\": \"ground\",",
            "\"name\": \"ground\",\n                \"bogus\": true,",
            1,
        );
        let error = parse(&bad_color).unwrap_err();
        assert!(format!("{error:#}").contains("bogus"), "{error:#}");

        let bad_style = json.replacen(
            "\"name\": \"display-xl\",",
            "\"name\": \"display-xl\",\n                        \"bogus\": true,",
            1,
        );
        let error = parse(&bad_style).unwrap_err();
        assert!(format!("{error:#}").contains("bogus"), "{error:#}");
    }

    #[test]
    fn rejects_unknown_and_cyclic_color_aliases() {
        let json = real_tokens_json();
        let unknown = json.replacen("\"value\": \"{ink}\"", "\"value\": \"{nope}\"", 1);
        let error = parse(&unknown).unwrap_err();
        assert!(format!("{error:#}").contains("nope"), "{error:#}");

        let cyclic = json
            .replacen("\"value\": \"{ink}\"", "\"value\": \"{focus}\"", 1)
            .replacen("\"value\": \"{accent}\"", "\"value\": \"{ink-logo}\"", 1);
        let error = parse(&cyclic).unwrap_err();
        assert!(format!("{error:#}").contains("cycle"), "{error:#}");
    }

    #[test]
    fn rejects_duplicate_token_and_style_names() {
        let json = real_tokens_json();
        let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let duplicate_color = value["color"]["tokens"][0].clone();
        value["color"]["tokens"]
            .as_array_mut()
            .unwrap()
            .push(duplicate_color);
        let error = parse(&value.to_string()).unwrap_err();
        assert!(format!("{error:#}").contains("ground"), "{error:#}");

        let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let duplicate_style = value["type"]["groups"][0]["styles"][0].clone();
        value["type"]["groups"][0]["styles"]
            .as_array_mut()
            .unwrap()
            .push(duplicate_style);
        let error = parse(&value.to_string()).unwrap_err();
        assert!(format!("{error:#}").contains("display-xl"), "{error:#}");
    }

    #[test]
    fn rounds_flutter_weights_down_and_rejects_out_of_range() {
        assert_eq!(round_flutter_weight(550).unwrap(), 500);
        assert_eq!(round_flutter_weight(650).unwrap(), 600);
        assert_eq!(round_flutter_weight(400).unwrap(), 400);
        assert_eq!(round_flutter_weight(700).unwrap(), 700);
        assert!(round_flutter_weight(50).is_err());
        assert!(round_flutter_weight(1000).is_err());
    }
}
