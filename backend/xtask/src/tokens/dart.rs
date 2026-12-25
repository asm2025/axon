//! Emits `app/lib/ui/theme/tokens.g.dart` from the parsed design tokens.

use std::fmt::Write as _;

use anyhow::{Context as _, Result, bail};

use super::schema::{
    ShadowSpec, Tokens, format_number, parse_em, parse_families, parse_px, parse_shadow,
    resolve_color, round_flutter_weight,
};

pub(crate) const HEADER: &str = "// Generated from docs/design/system/tokens.json — do not edit.";

const CSS_ONLY_FAMILIES: [&str; 5] = [
    "system-ui",
    "-apple-system",
    "ui-monospace",
    "sans-serif",
    "monospace",
];

pub(crate) fn render(tokens: &Tokens) -> Result<String> {
    let mut out = String::new();
    writeln!(out, "{HEADER}")?;
    writeln!(out)?;
    writeln!(out, "import 'package:material_ui/material_ui.dart';")?;
    writeln!(out)?;
    render_theme_extension(&mut out, tokens)?;
    writeln!(out)?;
    render_spacing(&mut out, tokens)?;
    writeln!(out)?;
    render_radius(&mut out, tokens)?;
    writeln!(out)?;
    render_layout(&mut out, tokens)?;
    writeln!(out)?;
    render_fonts(&mut out, tokens)?;
    writeln!(out)?;
    render_typography(&mut out, tokens)?;
    Ok(out)
}

fn render_theme_extension(out: &mut String, tokens: &Tokens) -> Result<()> {
    let colors = tokens
        .color
        .tokens
        .iter()
        .map(|token| {
            let pair = resolve_color(tokens, &token.name)?;
            let field = camel_case(&token.name);
            Ok((field, pair.dark, pair.light))
        })
        .collect::<Result<Vec<_>>>()?;
    let shadows = tokens
        .shadow
        .tokens
        .iter()
        .map(|token| {
            let field = camel_case(&token.name);
            let dark = parse_shadow(&token.value.dark)?;
            let light = parse_shadow(&token.value.light)?;
            Ok((field, dark, light))
        })
        .collect::<Result<Vec<_>>>()?;

    writeln!(
        out,
        "class AxonThemeTokens extends ThemeExtension<AxonThemeTokens> {{"
    )?;
    writeln!(out, "  const AxonThemeTokens({{")?;
    for (field, _, _) in &colors {
        writeln!(out, "    required this.{field},")?;
    }
    for (field, _, _) in &shadows {
        writeln!(out, "    required this.{field},")?;
    }
    writeln!(out, "  }});")?;
    writeln!(out)?;
    for (field, _, _) in &colors {
        writeln!(out, "  final Color {field};")?;
    }
    for (field, _, _) in &shadows {
        writeln!(out, "  final BoxShadow {field};")?;
    }
    writeln!(out)?;

    render_theme_constructors(out, &colors, &shadows)?;
    render_copy_with(out, &colors, &shadows)?;
    render_lerp(out, &colors, &shadows)?;
    writeln!(out, "}}")?;
    Ok(())
}

fn render_theme_constructors(
    out: &mut String,
    colors: &[(String, String, String)],
    shadows: &[(String, ShadowSpec, ShadowSpec)],
) -> Result<()> {
    writeln!(
        out,
        "  static const AxonThemeTokens dark = AxonThemeTokens("
    )?;
    for (field, dark, _) in colors {
        writeln!(out, "    {field}: Color({}),", argb_literal(dark)?)?;
    }
    for (field, dark, _) in shadows {
        push_shadow(out, field, *dark, 4)?;
    }
    writeln!(out, "  );")?;
    writeln!(out)?;

    writeln!(
        out,
        "  static const AxonThemeTokens light = AxonThemeTokens("
    )?;
    for (field, _, light) in colors {
        writeln!(out, "    {field}: Color({}),", argb_literal(light)?)?;
    }
    for (field, _, light) in shadows {
        push_shadow(out, field, *light, 4)?;
    }
    writeln!(out, "  );")?;
    writeln!(out)?;
    Ok(())
}

fn render_copy_with(
    out: &mut String,
    colors: &[(String, String, String)],
    shadows: &[(String, ShadowSpec, ShadowSpec)],
) -> Result<()> {
    writeln!(out, "  @override")?;
    writeln!(out, "  AxonThemeTokens copyWith({{")?;
    for (field, _, _) in colors {
        writeln!(out, "    Color? {field},")?;
    }
    for (field, _, _) in shadows {
        writeln!(out, "    BoxShadow? {field},")?;
    }
    writeln!(out, "  }}) {{")?;
    writeln!(out, "    return AxonThemeTokens(")?;
    for (field, _, _) in colors {
        writeln!(out, "      {field}: {field} ?? this.{field},")?;
    }
    for (field, _, _) in shadows {
        writeln!(out, "      {field}: {field} ?? this.{field},")?;
    }
    writeln!(out, "    );")?;
    writeln!(out, "  }}")?;
    writeln!(out)?;
    Ok(())
}

fn render_lerp(
    out: &mut String,
    colors: &[(String, String, String)],
    shadows: &[(String, ShadowSpec, ShadowSpec)],
) -> Result<()> {
    writeln!(out, "  @override")?;
    writeln!(out, "  AxonThemeTokens lerp(")?;
    writeln!(out, "    covariant ThemeExtension<AxonThemeTokens>? other,")?;
    writeln!(out, "    double t,")?;
    writeln!(out, "  ) {{")?;
    writeln!(out, "    if (other is! AxonThemeTokens) {{")?;
    writeln!(out, "      return this;")?;
    writeln!(out, "    }}")?;
    writeln!(out, "    return AxonThemeTokens(")?;
    for (field, _, _) in colors {
        writeln!(
            out,
            "      {field}: Color.lerp({field}, other.{field}, t)!,"
        )?;
    }
    for (field, _, _) in shadows {
        writeln!(
            out,
            "      {field}: BoxShadow.lerp({field}, other.{field}, t)!,"
        )?;
    }
    writeln!(out, "    );")?;
    writeln!(out, "  }}")?;
    Ok(())
}

fn push_shadow(out: &mut String, field: &str, shadow: ShadowSpec, indent: usize) -> Result<()> {
    let padding = " ".repeat(indent);
    let inner = " ".repeat(indent + 2);
    let color = format!(
        "0x{:02X}{:02X}{:02X}{:02X}",
        shadow.alpha, shadow.red, shadow.green, shadow.blue
    );
    writeln!(out, "{padding}{field}: BoxShadow(")?;
    writeln!(out, "{inner}color: Color({color}),")?;
    writeln!(
        out,
        "{inner}offset: Offset({}, {}),",
        format_number(shadow.offset_x),
        format_number(shadow.offset_y)
    )?;
    writeln!(out, "{inner}blurRadius: {},", format_number(shadow.blur))?;
    writeln!(out, "{padding}),")?;
    Ok(())
}

fn render_spacing(out: &mut String, tokens: &Tokens) -> Result<()> {
    writeln!(out, "abstract final class AxonSpacing {{")?;
    for token in &tokens.spacing.tokens {
        let field = camel_case(&token.name);
        let value = parse_px(&token.value)?;
        writeln!(
            out,
            "  static const double {field} = {};",
            format_number(value)
        )?;
    }
    writeln!(out, "}}")?;
    Ok(())
}

fn render_radius(out: &mut String, tokens: &Tokens) -> Result<()> {
    writeln!(out, "abstract final class AxonRadius {{")?;
    for token in &tokens.radius.tokens {
        let field = camel_case(token.name.strip_prefix("radius-").unwrap_or(&token.name));
        let value = parse_px(&token.value)?;
        writeln!(
            out,
            "  static const double {field} = {};",
            format_number(value)
        )?;
    }
    writeln!(out, "}}")?;
    Ok(())
}

fn render_layout(out: &mut String, tokens: &Tokens) -> Result<()> {
    writeln!(out, "abstract final class AxonLayout {{")?;
    for token in &tokens.layout.tokens {
        let field = camel_case(&token.name);
        let value = parse_px(&token.value)?;
        writeln!(
            out,
            "  static const double {field} = {};",
            format_number(value)
        )?;
    }
    writeln!(out, "}}")?;
    Ok(())
}

fn render_fonts(out: &mut String, tokens: &Tokens) -> Result<()> {
    writeln!(out, "abstract final class AxonFonts {{")?;
    for (key, _) in tokens.typography.families.entries() {
        let (primary, fallback) = font_stack(tokens, key)?;
        writeln!(out, "  static const String {key} = '{primary}';")?;
        writeln!(
            out,
            "  static const List<String> {key}Fallback = [{}];",
            fallback.join(", ")
        )?;
    }
    writeln!(out, "}}")?;
    Ok(())
}

/// The escaped primary family of a `type.families` entry, and its fallbacks as Dart string literals
/// without the CSS-only keywords, which name no font in Flutter.
fn font_stack(tokens: &Tokens, key: &str) -> Result<(String, Vec<String>)> {
    let css = tokens
        .typography
        .families
        .get(key)
        .with_context(|| format!("unknown type family '{key}'"))?;
    let stack = parse_families(css);
    let primary = stack
        .first()
        .with_context(|| format!("type family '{key}' is empty"))?;
    let fallback = stack
        .iter()
        .skip(1)
        .filter(|family| !CSS_ONLY_FAMILIES.contains(&family.as_str()))
        .map(|family| format!("'{}'", escape_dart(family)))
        .collect();
    Ok((escape_dart(primary), fallback))
}

fn render_typography(out: &mut String, tokens: &Tokens) -> Result<()> {
    writeln!(out, "abstract final class AxonTypography {{")?;
    for group in &tokens.typography.groups {
        let (primary, fallback) = font_stack(tokens, &group.family)?;
        for style in &group.styles {
            let field = camel_case(&style.name);
            let size = parse_px(&style.font_size)?;
            let line = parse_px(&style.line_height)?;
            let weight = round_flutter_weight(style.font_weight)?;
            let letter_spacing = match &style.letter_spacing {
                Some(raw) => format_number(parse_em(raw)? * size),
                None => "0".to_owned(),
            };
            writeln!(out, "  static const TextStyle {field} = TextStyle(")?;
            writeln!(out, "    fontFamily: '{primary}',")?;
            if !fallback.is_empty() {
                writeln!(out, "    fontFamilyFallback: [{}],", fallback.join(", "))?;
            }
            writeln!(out, "    fontSize: {},", format_number(size))?;
            writeln!(
                out,
                "    height: {} / {},",
                format_number(line),
                format_number(size)
            )?;
            writeln!(out, "    fontWeight: FontWeight.w{weight},")?;
            writeln!(out, "    letterSpacing: {letter_spacing},")?;
            writeln!(out, "  );")?;
        }
    }
    writeln!(out, "}}")?;
    Ok(())
}

fn argb_literal(hex: &str) -> Result<String> {
    let digits = hex
        .strip_prefix('#')
        .with_context(|| format!("color '{hex}' is not #RRGGBB"))?;
    if digits.len() != 6 || !digits.chars().all(|ch| ch.is_ascii_hexdigit()) {
        bail!("color '{hex}' is not #RRGGBB");
    }
    Ok(format!("0xFF{}", digits.to_ascii_uppercase()))
}

fn camel_case(name: &str) -> String {
    let mut result = String::new();
    for (index, part) in name.split('-').enumerate() {
        if index == 0 {
            result.push_str(part);
        } else {
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                result.extend(first.to_uppercase());
                result.push_str(chars.as_str());
            }
        }
    }
    result
}

fn escape_dart(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\'', "\\'")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::schema;

    fn real_tokens() -> Tokens {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        schema::load(&root).unwrap()
    }

    fn style_block<'a>(dart: &'a str, name: &str) -> &'a str {
        let needle = format!("TextStyle {name} = TextStyle(");
        let start = dart.find(&needle).unwrap();
        let end = dart[start..].find(");").unwrap();
        &dart[start..=start + end]
    }

    #[test]
    fn renders_dart_theme_extension_and_rounded_weights() {
        let tokens = real_tokens();
        let rendered = render(&tokens).unwrap();
        assert!(
            rendered.starts_with(HEADER),
            "{}",
            &rendered[..80.min(rendered.len())]
        );
        assert!(!rendered.contains('\r'));
        assert!(rendered.ends_with('\n'));
        assert!(rendered.contains("class AxonThemeTokens extends ThemeExtension<AxonThemeTokens>"));
        assert!(rendered.contains("import 'package:material_ui/material_ui.dart';"));
        assert!(!rendered.contains("opticalSize"));
        assert!(!rendered.contains("FontVariation"));
        assert!(!rendered.contains("package:flutter/material.dart"));

        let dark_section = rendered
            .split("static const AxonThemeTokens dark")
            .nth(1)
            .unwrap();
        let light_section = rendered
            .split("static const AxonThemeTokens light")
            .nth(1)
            .unwrap();
        assert!(
            dark_section.contains("inkLogo: Color(0xFFF4EFF1)"),
            "{dark_section}"
        );
        assert!(
            light_section.contains("inkLogo: Color(0xFF1D1A1C)"),
            "{light_section}"
        );
        assert!(
            dark_section.contains("focus: Color(0xFFFF5A26)"),
            "{dark_section}"
        );
        assert!(
            light_section.contains("focus: Color(0xFFC43A0B)"),
            "{light_section}"
        );
        assert!(dark_section.contains("Color(0x80000000)"), "{dark_section}");
        assert!(
            dark_section.contains("offset: Offset(0, 12)"),
            "{dark_section}"
        );
        assert!(dark_section.contains("blurRadius: 32"), "{dark_section}");
        assert!(
            light_section.contains("Color(0x1F1D1A1C)"),
            "{light_section}"
        );

        let body_strong = style_block(&rendered, "bodyStrong");
        assert!(body_strong.contains("FontWeight.w500"), "{body_strong}");
        let heading2 = style_block(&rendered, "heading2");
        assert!(heading2.contains("FontWeight.w600"), "{heading2}");
        let heading3 = style_block(&rendered, "heading3");
        assert!(heading3.contains("FontWeight.w600"), "{heading3}");

        let display_xl = style_block(&rendered, "displayXl");
        assert!(display_xl.contains("height: 60 / 56"), "{display_xl}");
        assert!(display_xl.contains("letterSpacing: -1.68"), "{display_xl}");
        assert!(
            display_xl.contains("fontFamilyFallback: ['Onest']"),
            "{display_xl}"
        );
        let body = style_block(&rendered, "body");
        assert!(body.contains("fontFamilyFallback: ['Segoe UI']"), "{body}");
        let code = style_block(&rendered, "code");
        assert!(
            code.contains("fontFamilyFallback: ['SF Mono', 'Menlo', 'Consolas']"),
            "{code}"
        );

        for class_name in [
            "AxonSpacing",
            "AxonRadius",
            "AxonLayout",
            "AxonFonts",
            "AxonTypography",
        ] {
            assert!(
                rendered.contains(&format!("abstract final class {class_name}")),
                "missing {class_name}"
            );
        }
    }

    #[test]
    fn font_constants_hold_one_family_and_its_fallbacks() {
        let rendered = render(&real_tokens()).unwrap();
        let fonts = rendered
            .split("abstract final class AxonFonts {\n")
            .nth(1)
            .and_then(|rest| rest.split("}\n").next())
            .unwrap();
        assert_eq!(
            fonts,
            "  static const String display = 'Bricolage Grotesque';
  static const List<String> displayFallback = ['Onest'];
  static const String sans = 'Onest';
  static const List<String> sansFallback = ['Segoe UI'];
  static const String mono = 'JetBrains Mono';
  static const List<String> monoFallback = ['SF Mono', 'Menlo', 'Consolas'];
"
        );
    }

    #[test]
    fn rejects_malformed_layout_token() {
        let mut tokens = real_tokens();
        tokens.layout.tokens[0].value = "bogus".to_owned();
        assert!(render(&tokens).is_err());
    }
}
