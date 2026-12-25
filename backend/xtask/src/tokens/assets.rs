//! Syncs shared web/Flutter assets and verifies the Flutter TTF and app icon checksums.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use emixcrypto::{HashAlgorithm as _, Sha256Hash};

use super::schema::{Tokens, required_ttf_files};

pub(crate) fn sha256_hex(bytes: &[u8]) -> Result<String> {
    let digest = Sha256Hash::new().compute_hash_bytes(bytes)?;
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        write!(hex, "{byte:02x}")?;
    }
    Ok(hex)
}

pub(crate) fn sync_woff2(root: &Path, tokens: &Tokens, check: bool) -> Result<bool> {
    let source_root = root.join("docs/design/system");
    let target = root.join("web/src/assets/fonts");
    let mut expected = BTreeMap::new();
    for font in &tokens.typography.fonts {
        let source_path = source_root.join(&font.file);
        let bytes = fs::read(&source_path)
            .with_context(|| format!("cannot read {}", source_path.display()))?;
        let name = Path::new(&font.file)
            .file_name()
            .and_then(OsStr::to_str)
            .with_context(|| format!("font file '{}' has no file name", font.file))?
            .to_owned();
        if expected.insert(name.clone(), bytes).is_some() {
            bail!("duplicate WOFF2 file name '{name}'");
        }
    }
    sync_directory(&target, &expected, is_woff2, "web/src/assets/fonts", check)
}

pub(crate) fn sync_logos(root: &Path, check: bool) -> Result<bool> {
    let source = root.join("docs/design/system/assets/Logos");
    let entries = fs::read_dir(&source)
        .with_context(|| format!("cannot read directory {}", source.display()))?;
    let mut expected = BTreeMap::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("cannot read {}", source.display()))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !is_svg(name) {
            continue;
        }
        let path = entry.path();
        let bytes = fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
        expected.insert(name.to_owned(), bytes);
    }
    if expected.is_empty() {
        bail!("no SVG logos found in {}", source.display());
    }
    let assets_ok = sync_directory(&root.join("assets"), &expected, is_svg, "assets", check)?;
    let web_expected: BTreeMap<String, Vec<u8>> = expected
        .iter()
        .filter(|(name, _)| is_axon_svg(name))
        .map(|(name, bytes)| (name.clone(), bytes.clone()))
        .collect();
    let web_ok = sync_directory(
        &root.join("web/public"),
        &web_expected,
        is_axon_svg,
        "web/public",
        check,
    )?;
    Ok(assets_ok && web_ok)
}

pub(crate) fn verify_flutter_ttfs(root: &Path, tokens: &Tokens) -> Result<bool> {
    let required = required_ttf_files(tokens)?;
    let dir = root.join("app/assets/fonts");
    let sums_path = dir.join("SHA256SUMS");
    let mut ok = true;

    let Ok(raw) = fs::read_to_string(&sums_path) else {
        eprintln!("app/assets/fonts/SHA256SUMS is missing or unreadable");
        return Ok(false);
    };
    let (manifest, errors) = parse_sums(&raw);
    for (line, message) in errors {
        eprintln!("app/assets/fonts/SHA256SUMS line {line}: {message}");
        ok = false;
    }

    for name in &required {
        if !manifest.contains_key(name) {
            eprintln!("app/assets/fonts/SHA256SUMS is missing required font {name}");
            ok = false;
        }
    }
    for name in manifest.keys() {
        if !required.contains(name) {
            eprintln!("app/assets/fonts/SHA256SUMS lists unexpected font {name}");
            ok = false;
        }
    }

    let mut on_disk = BTreeSet::new();
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries {
            let entry = entry.with_context(|| format!("cannot read {}", dir.display()))?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if is_ttf(name) {
                on_disk.insert(name.to_owned());
            }
        }
        for name in &required {
            if !on_disk.contains(name) {
                eprintln!("app/assets/fonts/{name} is missing");
                ok = false;
            }
        }
        for name in &on_disk {
            if !required.contains(name) {
                eprintln!("app/assets/fonts/{name} is not a required font");
                ok = false;
            }
        }
    } else {
        eprintln!("app/assets/fonts is missing or unreadable");
        ok = false;
    }

    for name in &required {
        let Some(expected_hash) = manifest.get(name) else {
            continue;
        };
        let path = dir.join(name);
        let Ok(bytes) = fs::read(&path) else {
            // A font that is not there at all is already reported above.
            if on_disk.contains(name) {
                eprintln!("app/assets/fonts/{name} is unreadable");
            }
            ok = false;
            continue;
        };
        let actual = sha256_hex(&bytes)?;
        if actual != *expected_hash {
            eprintln!("app/assets/fonts/{name} does not match SHA256SUMS");
            ok = false;
        }
    }
    Ok(ok)
}

pub(crate) fn verify_app_icon(root: &Path) -> bool {
    let icon_dir = root.join("app/assets/icon");
    let svg_path = root.join("docs/design/system/assets/Logos/axon-app-icon.svg");
    let png_path = icon_dir.join("axon-app-icon.png");
    let svg_ok = verify_hashed_file(
        &svg_path,
        &icon_dir.join("axon-app-icon.svg.sha256"),
        "axon-app-icon.svg",
    );
    let png_ok = verify_hashed_file(
        &png_path,
        &icon_dir.join("axon-app-icon.png.sha256"),
        "axon-app-icon.png",
    );
    let header_ok = check_png_header(&png_path);
    svg_ok && png_ok && header_ok
}

fn verify_hashed_file(source_path: &Path, checksum_path: &Path, expected_name: &str) -> bool {
    let Ok(bytes) = fs::read(source_path) else {
        eprintln!("{} is missing or unreadable", source_path.display());
        return false;
    };
    let Ok(text) = fs::read_to_string(checksum_path) else {
        eprintln!("{} is missing or unreadable", checksum_path.display());
        return false;
    };
    let Ok(actual) = sha256_hex(&bytes) else {
        eprintln!("cannot hash {}", source_path.display());
        return false;
    };
    match parse_single_checksum(&text, expected_name) {
        Ok(recorded) => {
            if recorded == actual {
                true
            } else {
                eprintln!(
                    "{} does not match {}",
                    source_path.display(),
                    checksum_path.display()
                );
                false
            }
        }
        Err(message) => {
            eprintln!("{}: {message}", checksum_path.display());
            false
        }
    }
}

fn check_png_header(path: &Path) -> bool {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    const IEND: [u8; 12] = [0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82];
    let Ok(bytes) = fs::read(path) else {
        eprintln!("{} is missing or unreadable", path.display());
        return false;
    };
    if bytes.len() < SIGNATURE.len() || bytes[..8] != SIGNATURE {
        eprintln!("{} is not a PNG file", path.display());
        return false;
    }
    if bytes.len() < 45 {
        eprintln!("{} is truncated", path.display());
        return false;
    }
    if bytes[8..12] != 13u32.to_be_bytes() || &bytes[12..16] != b"IHDR" {
        eprintln!("{} does not start with an IHDR chunk", path.display());
        return false;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if width != 1024 || height != 1024 {
        eprintln!(
            "{} must be 1024x1024 pixels, got {width}x{height}",
            path.display()
        );
        return false;
    }
    if bytes[24] != 8 || bytes[25] != 6 {
        eprintln!(
            "{} must be an 8-bit RGBA PNG, got bit depth {} and color type {}",
            path.display(),
            bytes[24],
            bytes[25]
        );
        return false;
    }
    if !bytes.ends_with(&IEND) {
        eprintln!("{} is missing its IEND chunk", path.display());
        return false;
    }
    true
}

fn parse_sums(raw: &str) -> (BTreeMap<String, String>, Vec<(usize, String)>) {
    let mut manifest = BTreeMap::new();
    let mut errors = Vec::new();
    let Some(body) = raw.strip_suffix('\n') else {
        errors.push((0, "missing trailing newline".to_owned()));
        return (manifest, errors);
    };
    if body.is_empty() {
        errors.push((0, "file is empty".to_owned()));
        return (manifest, errors);
    }
    let mut seen = BTreeSet::new();
    for (index, line) in body.split('\n').enumerate() {
        match parse_sums_line(line) {
            Ok((hash, name)) => {
                if seen.insert(name.clone()) {
                    manifest.insert(name, hash);
                } else {
                    errors.push((index + 1, format!("duplicate entry for {name}")));
                }
            }
            Err(message) => errors.push((index + 1, message)),
        }
    }
    (manifest, errors)
}

fn parse_sums_line(line: &str) -> std::result::Result<(String, String), String> {
    let (hash, name) = parse_digest_record(line)?;
    if !has_extension(&name, "ttf") {
        return Err("file name does not end in .ttf".to_owned());
    }
    Ok((hash, name))
}

fn parse_digest_record(line: &str) -> std::result::Result<(String, String), String> {
    let bytes = line.as_bytes();
    if bytes.len() < 67 {
        return Err("expected '<64 lowercase hex>  <file>'".to_owned());
    }
    if !bytes[..64]
        .iter()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte))
    {
        return Err("digest is not 64 lowercase hex characters".to_owned());
    }
    if &bytes[64..66] != b"  " {
        return Err("expected two spaces between digest and file name".to_owned());
    }
    let name = &line[66..];
    if name.is_empty() || name.contains('/') || name.contains('\\') {
        return Err("file name is empty or contains a path separator".to_owned());
    }
    Ok((line[..64].to_owned(), name.to_owned()))
}

fn parse_single_checksum(text: &str, expected_name: &str) -> std::result::Result<String, String> {
    let Some(body) = text.strip_suffix('\n') else {
        return Err("missing trailing newline".to_owned());
    };
    if body.contains('\n') {
        return Err("expected exactly one line".to_owned());
    }
    let (hash, name) = parse_digest_record(body)?;
    if name != expected_name {
        return Err(format!(
            "expected file name '{expected_name}', got '{name}'"
        ));
    }
    Ok(hash)
}

fn sync_directory(
    dir: &Path,
    expected: &BTreeMap<String, Vec<u8>>,
    managed: impl Fn(&str) -> bool,
    label: &str,
    check: bool,
) -> Result<bool> {
    if check {
        return check_directory(dir, expected, managed, label);
    }
    fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    // Stale files go first: on a case-insensitive file system, writing a name that differs from an
    // old one only in case keeps the old name, and removing that name would delete the new file.
    let entries = fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))?;
    for entry in entries {
        let entry = entry.with_context(|| format!("cannot read {}", dir.display()))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if managed(name) && !expected.contains_key(name) {
            let path = entry.path();
            fs::remove_file(&path).with_context(|| format!("cannot remove {}", path.display()))?;
        }
    }
    for (name, bytes) in expected {
        let path = dir.join(name);
        fs::write(&path, bytes).with_context(|| format!("cannot write {}", path.display()))?;
    }
    Ok(true)
}

fn check_directory(
    dir: &Path,
    expected: &BTreeMap<String, Vec<u8>>,
    managed: impl Fn(&str) -> bool,
    label: &str,
) -> Result<bool> {
    let Ok(entries) = fs::read_dir(dir) else {
        eprintln!("{label} is missing or unreadable; run cargo xtask tokens");
        return Ok(false);
    };
    let mut actual = BTreeMap::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("cannot read {}", dir.display()))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !managed(name) {
            continue;
        }
        let path = entry.path();
        let bytes = fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
        actual.insert(name.to_owned(), bytes);
    }
    let mut ok = true;
    for (name, expected_bytes) in expected {
        match actual.get(name) {
            None => {
                eprintln!("{label}/{name} is missing; run cargo xtask tokens");
                ok = false;
            }
            Some(actual_bytes) if actual_bytes != expected_bytes => {
                eprintln!("{label}/{name} is stale; run cargo xtask tokens");
                ok = false;
            }
            Some(_) => {}
        }
    }
    for name in actual.keys() {
        if !expected.contains_key(name) {
            eprintln!("{label}/{name} is unexpected; run cargo xtask tokens");
            ok = false;
        }
    }
    Ok(ok)
}

fn has_extension(name: &str, extension: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|found| found.eq_ignore_ascii_case(extension))
}

fn is_woff2(name: &str) -> bool {
    has_extension(name, "woff2")
}

fn is_svg(name: &str) -> bool {
    has_extension(name, "svg")
}

fn is_axon_svg(name: &str) -> bool {
    name.starts_with("axon-") && has_extension(name, "svg")
}

fn is_ttf(name: &str) -> bool {
    has_extension(name, "ttf")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::{schema, test_support};
    use std::fs;
    use tempfile::TempDir;

    fn png_bytes(width: u32, height: u32, magic_valid: bool) -> Vec<u8> {
        let mut bytes = Vec::new();
        if magic_valid {
            bytes.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        } else {
            bytes.extend_from_slice(b"notapng!");
        }
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes.extend_from_slice(&[0x12, 0x34, 0x56, 0x78]);
        bytes.extend_from_slice(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82]);
        bytes
    }

    fn write_icon(root: &Path, svg: &[u8], png: &[u8]) {
        let logos = root.join("docs/design/system/assets/Logos");
        let icon_dir = root.join("app/assets/icon");
        fs::create_dir_all(&logos).unwrap();
        fs::create_dir_all(&icon_dir).unwrap();
        fs::write(logos.join("axon-app-icon.svg"), svg).unwrap();
        fs::write(icon_dir.join("axon-app-icon.png"), png).unwrap();
        let svg_hash = sha256_hex(svg).unwrap();
        let png_hash = sha256_hex(png).unwrap();
        fs::write(
            icon_dir.join("axon-app-icon.svg.sha256"),
            format!("{svg_hash}  axon-app-icon.svg\n"),
        )
        .unwrap();
        fs::write(
            icon_dir.join("axon-app-icon.png.sha256"),
            format!("{png_hash}  axon-app-icon.png\n"),
        )
        .unwrap();
    }

    #[test]
    fn syncs_woff2_and_svgs_while_preserving_other_web_public_files() {
        let root = TempDir::new().unwrap();
        test_support::seed_design_system(root.path());
        let public = root.path().join("web/public");
        fs::create_dir_all(&public).unwrap();
        fs::write(public.join("config.json"), "{}").unwrap();
        fs::write(public.join("theme-init.js"), "// init").unwrap();
        fs::write(public.join("axon-old.svg"), "<svg/>").unwrap();
        let assets = root.path().join("assets");
        fs::create_dir_all(&assets).unwrap();
        fs::write(assets.join("old.svg"), "<svg/>").unwrap();
        let tokens = schema::load(root.path()).unwrap();

        assert!(sync_woff2(root.path(), &tokens, false).unwrap());
        assert!(sync_logos(root.path(), false).unwrap());

        assert!(
            root.path()
                .join("web/src/assets/fonts/BricolageGrotesque-Variable.woff2")
                .is_file()
        );
        assert!(root.path().join("web/public/axon-mark.svg").is_file());
        assert!(root.path().join("assets/axon-mark.svg").is_file());
        assert_eq!(
            fs::read_to_string(public.join("config.json")).unwrap(),
            "{}"
        );
        assert_eq!(
            fs::read_to_string(public.join("theme-init.js")).unwrap(),
            "// init"
        );
        assert!(!public.join("axon-old.svg").exists());
        assert!(!assets.join("old.svg").exists());

        assert!(sync_woff2(root.path(), &tokens, true).unwrap());
        assert!(sync_logos(root.path(), true).unwrap());

        fs::write(public.join("axon-extra.svg"), "<svg/>").unwrap();
        assert!(!sync_logos(root.path(), true).unwrap());
        assert!(sync_logos(root.path(), false).unwrap());
        fs::remove_file(public.join("axon-mark.svg")).unwrap();
        assert!(!sync_logos(root.path(), true).unwrap());
        assert!(sync_logos(root.path(), false).unwrap());
        fs::remove_file(assets.join("axon-mark.svg")).unwrap();
        assert!(!sync_logos(root.path(), true).unwrap());
        assert!(sync_logos(root.path(), false).unwrap());

        fs::write(public.join("axon-mark.svg"), "<svg>edited</svg>").unwrap();
        assert!(!sync_logos(root.path(), true).unwrap());
        assert!(sync_logos(root.path(), false).unwrap());

        fs::write(assets.join("axon-mark.svg"), "<svg>edited</svg>").unwrap();
        assert!(!sync_logos(root.path(), true).unwrap());
        assert!(sync_logos(root.path(), false).unwrap());

        fs::write(
            root.path()
                .join("web/src/assets/fonts/Onest-Variable.woff2"),
            b"edited",
        )
        .unwrap();
        assert!(!sync_woff2(root.path(), &tokens, true).unwrap());
    }

    #[test]
    fn sync_keeps_a_file_renamed_only_in_case() {
        let root = TempDir::new().unwrap();
        fs::write(root.path().join("Onest.woff2"), b"old").unwrap();
        let expected = BTreeMap::from([("onest.woff2".to_owned(), b"new".to_vec())]);

        assert!(sync_directory(root.path(), &expected, is_woff2, "fonts", false).unwrap());

        assert!(sync_directory(root.path(), &expected, is_woff2, "fonts", true).unwrap());
    }

    #[test]
    fn unreadable_required_ttf_fails_verification() {
        let root = TempDir::new().unwrap();
        test_support::seed_design_system(root.path());
        test_support::seed_flutter_assets(root.path());
        let tokens = schema::load(root.path()).unwrap();
        let ttf_path = root.path().join("app/assets/fonts/Onest-Regular.ttf");
        fs::remove_file(&ttf_path).unwrap();
        fs::create_dir(&ttf_path).unwrap();

        assert!(!verify_flutter_ttfs(root.path(), &tokens).unwrap());
    }

    #[test]
    fn ttf_checksum_verification_catches_drift_and_tampering() {
        let root = TempDir::new().unwrap();
        test_support::seed_design_system(root.path());
        test_support::seed_flutter_assets(root.path());
        let tokens = schema::load(root.path()).unwrap();
        let fonts_dir = root.path().join("app/assets/fonts");
        let sums_path = fonts_dir.join("SHA256SUMS");

        assert!(verify_flutter_ttfs(root.path(), &tokens).unwrap());

        let ttf_path = fonts_dir.join("Onest-Regular.ttf");
        let original = fs::read(&ttf_path).unwrap();
        let mut flipped = original.clone();
        let last = flipped.len() - 1;
        flipped[last] ^= 0xFF;
        fs::write(&ttf_path, &flipped).unwrap();
        assert!(!verify_flutter_ttfs(root.path(), &tokens).unwrap());
        fs::write(&ttf_path, &original).unwrap();

        let original_sums = fs::read_to_string(&sums_path).unwrap();
        let mut missing_line: String = original_sums
            .lines()
            .filter(|line| !line.contains("Onest-Regular.ttf"))
            .collect::<Vec<_>>()
            .join("\n");
        missing_line.push('\n');
        fs::write(&sums_path, &missing_line).unwrap();
        assert!(!verify_flutter_ttfs(root.path(), &tokens).unwrap());

        let fake = "0".repeat(64);
        let extra_line = format!("{original_sums}{fake}  Extra-Regular.ttf\n");
        fs::write(&sums_path, &extra_line).unwrap();
        assert!(!verify_flutter_ttfs(root.path(), &tokens).unwrap());

        fs::write(&sums_path, &original_sums).unwrap();
        fs::write(fonts_dir.join("Extra-Regular.ttf"), b"extra").unwrap();
        assert!(!verify_flutter_ttfs(root.path(), &tokens).unwrap());
        fs::remove_file(fonts_dir.join("Extra-Regular.ttf")).unwrap();

        fs::remove_file(&ttf_path).unwrap();
        assert!(!verify_flutter_ttfs(root.path(), &tokens).unwrap());
        fs::write(&ttf_path, &original).unwrap();

        fs::remove_file(&sums_path).unwrap();
        assert!(!verify_flutter_ttfs(root.path(), &tokens).unwrap());
        let malformed = original_sums.replacen("  ", " ", 1);
        fs::write(&sums_path, &malformed).unwrap();
        assert!(!verify_flutter_ttfs(root.path(), &tokens).unwrap());
        let first_line = original_sums.lines().next().unwrap();
        let duplicate = format!("{original_sums}{first_line}\n");
        fs::write(&sums_path, &duplicate).unwrap();
        assert!(!verify_flutter_ttfs(root.path(), &tokens).unwrap());
        fs::write(&sums_path, &original_sums).unwrap();

        let mut changed = schema::load(root.path()).unwrap();
        for group in &mut changed.typography.groups {
            for style in &mut group.styles {
                if style.name == "body" {
                    style.font_weight = 300;
                }
            }
        }
        assert!(
            schema::required_ttf_files(&changed)
                .unwrap()
                .contains("Onest-Light.ttf")
        );
        assert!(!verify_flutter_ttfs(root.path(), &changed).unwrap());
    }

    #[test]
    fn app_icon_verification_checks_both_hashes_and_png_dimensions() {
        let root = TempDir::new().unwrap();
        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>";
        let png = png_bytes(1024, 1024, true);
        write_icon(root.path(), svg, &png);
        assert!(verify_app_icon(root.path()));

        fs::write(
            root.path()
                .join("docs/design/system/assets/Logos/axon-app-icon.svg"),
            b"<svg>changed</svg>",
        )
        .unwrap();
        assert!(!verify_app_icon(root.path()));

        write_icon(root.path(), svg, &png);
        fs::remove_file(root.path().join("app/assets/icon/axon-app-icon.png")).unwrap();
        assert!(!verify_app_icon(root.path()));

        write_icon(root.path(), svg, &png_bytes(512, 512, true));
        assert!(!verify_app_icon(root.path()));

        write_icon(root.path(), svg, &png_bytes(1024, 1024, false));
        assert!(!verify_app_icon(root.path()));

        let mut rgb = png_bytes(1024, 1024, true);
        rgb[25] = 2;
        write_icon(root.path(), svg, &rgb);
        assert!(!verify_app_icon(root.path()));

        write_icon(root.path(), svg, &png[..33]);
        assert!(!verify_app_icon(root.path()));

        write_icon(root.path(), svg, &png);
        fs::remove_file(root.path().join("app/assets/icon/axon-app-icon.svg.sha256")).unwrap();
        assert!(!verify_app_icon(root.path()));

        let mut appended = png.clone();
        appended.push(0);
        write_icon(root.path(), svg, &png);
        fs::write(
            root.path().join("app/assets/icon/axon-app-icon.png"),
            &appended,
        )
        .unwrap();
        assert!(!verify_app_icon(root.path()));
    }
}
