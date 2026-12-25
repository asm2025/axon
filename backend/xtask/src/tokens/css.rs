//! Emits `web/src/styles/tokens.css` from the parsed design tokens.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context as _, Result, bail};

use super::schema::{ColorValue, Tokens, color_alias, parse_shadow, resolve_color};

pub(crate) const HEADER: &str =
    "/* Generated from docs/design/system/tokens.json — do not edit. */";

pub(crate) fn render(tokens: &Tokens) -> Result<String> {
    let mut out = String::new();
    writeln!(out, "{HEADER}")?;
    render_colors(&mut out, tokens)?;
    render_root(&mut out, tokens)?;
    render_classes(&mut out, tokens)?;
    render_font_faces(&mut out, tokens)?;
    Ok(out)
}

fn render_colors(out: &mut String, tokens: &Tokens) -> Result<()> {
    writeln!(out, ":root,\n[data-theme=\"dark\"] {{")?;
    for token in &tokens.color.tokens {
        let pair = resolve_color(tokens, &token.name)?;
        let value = match (&token.value, color_alias(tokens, &token.name)) {
            (_, Some(alias)) => format!("var(--{alias})"),
            (ColorValue::Single(single), None) => single.clone(),
            (ColorValue::Themed { .. }, None) => pair.dark,
        };
        push_token(out, &token.name, &value, token.usage.as_deref())?;
    }
    for shadow in &tokens.shadow.tokens {
        let value = shadow_css(&shadow.value.dark)?;
        push_token(out, &shadow.name, &value, shadow.usage.as_deref())?;
    }
    writeln!(out, "}}")?;

    writeln!(out, "[data-theme=\"light\"] {{")?;
    for token in &tokens.color.tokens {
        let value = if let Some(alias) = color_alias(tokens, &token.name) {
            format!("var(--{alias})")
        } else {
            match &token.value {
                ColorValue::Single(_) => continue,
                ColorValue::Themed { .. } => resolve_color(tokens, &token.name)?.light,
            }
        };
        writeln!(out, "  --{}: {};", token.name, value)?;
    }
    for shadow in &tokens.shadow.tokens {
        let value = shadow_css(&shadow.value.light)?;
        writeln!(out, "  --{}: {};", shadow.name, value)?;
    }
    writeln!(out, "}}")?;
    Ok(())
}

fn render_root(out: &mut String, tokens: &Tokens) -> Result<()> {
    writeln!(out, ":root {{")?;
    for token in tokens
        .spacing
        .tokens
        .iter()
        .chain(tokens.radius.tokens.iter())
        .chain(tokens.layout.tokens.iter())
    {
        push_token(out, &token.name, &token.value, token.usage.as_deref())?;
    }
    for (key, value) in tokens.typography.families.entries() {
        writeln!(out, "  --font-{key}: {value};")?;
    }
    for group in &tokens.typography.groups {
        for style in &group.styles {
            let shorthand = format!(
                "{} {}/{} var(--font-{})",
                style.font_weight, style.font_size, style.line_height, group.family
            );
            push_token(
                out,
                &format!("text-{}", style.name),
                &shorthand,
                style.usage.as_deref(),
            )?;
        }
    }
    writeln!(out, "}}")?;
    Ok(())
}

fn render_classes(out: &mut String, tokens: &Tokens) -> Result<()> {
    for group in &tokens.typography.groups {
        for style in &group.styles {
            writeln!(out, ".{} {{", style.name)?;
            writeln!(out, "  font-family: var(--font-{});", group.family)?;
            writeln!(out, "  font-size: {};", style.font_size)?;
            writeln!(out, "  line-height: {};", style.line_height)?;
            writeln!(out, "  font-weight: {};", style.font_weight)?;
            let letter_spacing = style.letter_spacing.as_deref().unwrap_or("0");
            writeln!(out, "  letter-spacing: {letter_spacing};")?;
            if let Some(optical_size) = style.optical_size {
                writeln!(out, "  font-variation-settings: \"opsz\" {optical_size};")?;
            }
            writeln!(out, "}}")?;
        }
    }
    Ok(())
}

fn render_font_faces(out: &mut String, tokens: &Tokens) -> Result<()> {
    for font in &tokens.typography.fonts {
        let basename = Path::new(&font.file)
            .file_name()
            .and_then(|name| name.to_str())
            .with_context(|| format!("font file '{}' has no file name", font.file))?;
        writeln!(out, "@font-face {{")?;
        writeln!(out, "  font-family: \"{}\";", font.family)?;
        writeln!(
            out,
            "  src: url(\"../assets/fonts/{basename}\") format(\"woff2\");"
        )?;
        writeln!(out, "  font-weight: {};", font.weight)?;
        writeln!(out, "  font-style: normal;")?;
        writeln!(out, "  font-display: swap;")?;
        writeln!(out, "}}")?;
    }
    Ok(())
}

fn push_token(out: &mut String, name: &str, value: &str, usage: Option<&str>) -> Result<()> {
    write!(out, "  --{name}: {value};")?;
    if let Some(usage) = usage {
        write!(out, " /* {usage} */")?;
    }
    writeln!(out)?;
    Ok(())
}

fn shadow_css(raw: &str) -> Result<String> {
    parse_shadow(raw)?;
    let trimmed = raw.trim();
    let Some(open) = trimmed.find("rgba(") else {
        bail!("shadow '{raw}' has no rgba() color");
    };
    let Some(close) = trimmed[open..].find(')') else {
        bail!("shadow '{raw}' has an unclosed rgba()");
    };
    let offsets = trimmed[..open]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let components = trimmed[open + "rgba(".len()..open + close]
        .split(',')
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(", ");
    Ok(format!("{offsets} rgba({components})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::schema;

    fn real_tokens() -> Tokens {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        schema::load(&root).unwrap()
    }

    fn block<'a>(css: &'a str, selector: &str) -> &'a str {
        let start = css.find(selector).unwrap();
        let end = css[start..].find('}').unwrap();
        &css[start..=start + end]
    }

    #[test]
    fn renders_css_tokens_classes_and_font_faces() {
        let tokens = real_tokens();
        let css = render(&tokens).unwrap();
        assert!(css.starts_with(HEADER), "{}", &css[..80.min(css.len())]);
        assert!(!css.contains('\r'));
        assert!(css.ends_with('\n'));

        let dark = block(&css, ":root,\n[data-theme=\"dark\"] {");
        assert!(dark.contains("--ground: #121012;"), "{dark}");
        let light = block(&css, "[data-theme=\"light\"] {");
        assert!(light.contains("--ground: #f6f3f1;"), "{light}");
        assert!(css.contains("--ink-logo: var(--ink);"));
        assert!(css.contains("--focus: var(--accent);"));
        assert!(css.contains("--signal: #f04f1c;"));

        let display_xl = block(&css, ".display-xl {");
        assert!(
            display_xl.contains("font-variation-settings: \"opsz\" 96;"),
            "{display_xl}"
        );
        let body = block(&css, ".body {");
        assert!(!body.contains("font-variation-settings"), "{body}");
        assert!(
            css.contains(
                "url(\"../assets/fonts/BricolageGrotesque-Variable.woff2\") format(\"woff2\")"
            ),
            "{css}"
        );
    }
}
