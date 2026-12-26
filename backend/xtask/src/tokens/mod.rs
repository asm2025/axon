//! The `tokens` task: generates design token artifacts and verifies shared assets.

mod assets;
mod css;
mod dart;
pub(crate) mod schema;

use std::fs;
use std::path::Path;

use anyhow::{Context as _, Result};

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct TokensOptions {
    pub check: bool,
}

pub(crate) fn parse_args(args: &[&str]) -> Result<TokensOptions, String> {
    let mut options = TokensOptions::default();
    for arg in args {
        match *arg {
            "--check" => {
                if options.check {
                    return Err("duplicate option '--check'".to_owned());
                }
                options.check = true;
            }
            raw if raw.starts_with('-') => return Err(format!("unknown option '{raw}'")),
            raw => return Err(format!("unexpected argument '{raw}'")),
        }
    }
    Ok(options)
}

pub(crate) fn run(root: &Path, options: &TokensOptions) -> Result<bool> {
    let tokens = schema::load(root)?;
    let check = options.check;
    let mut ok = true;

    merge(
        css::render(&tokens)
            .and_then(|rendered| emit_text(root, "web/src/styles/tokens.css", &rendered, check)),
        &mut ok,
    );
    merge(
        dart::render(&tokens).and_then(|rendered| {
            emit_text(root, "app/lib/ui/theme/tokens.g.dart", &rendered, check)
        }),
        &mut ok,
    );
    merge(assets::sync_woff2(root, &tokens, check), &mut ok);
    merge(assets::sync_logos(root, check), &mut ok);
    merge(assets::verify_flutter_ttfs(root, &tokens), &mut ok);
    merge(Ok(assets::verify_app_icon(root)), &mut ok);
    Ok(ok)
}

fn merge(outcome: Result<bool>, ok: &mut bool) {
    match outcome {
        Ok(true) => {}
        Ok(false) => *ok = false,
        Err(error) => {
            eprintln!("error: {error:#}");
            *ok = false;
        }
    }
}

fn emit_text(root: &Path, relative: &str, contents: &str, check: bool) -> Result<bool> {
    let path = root.join(relative);
    if check {
        let Ok(committed) = fs::read_to_string(&path) else {
            eprintln!("{relative} is missing or unreadable; run cargo xtask tokens");
            return Ok(false);
        };
        if committed == contents {
            return Ok(true);
        }
        eprintln!("{relative} is stale; run cargo xtask tokens");
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    fs::write(&path, contents).with_context(|| format!("cannot write {}", path.display()))?;
    Ok(true)
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::fs;
    use std::path::{Path, PathBuf};

    pub(crate) fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn copy_dir_all(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_dir_all(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    pub(crate) fn seed_design_system(root: &Path) {
        let source = repo_root().join("docs/design/system");
        let target = root.join("docs/design/system");
        fs::create_dir_all(target.join("assets")).unwrap();
        fs::copy(source.join("tokens.json"), target.join("tokens.json")).unwrap();
        copy_dir_all(&source.join("fonts"), &target.join("fonts"));
        copy_dir_all(&source.join("assets/Logos"), &target.join("assets/Logos"));
    }

    pub(crate) fn seed_flutter_assets(root: &Path) {
        let source = repo_root().join("app/assets");
        let target = root.join("app/assets");
        copy_dir_all(&source.join("fonts"), &target.join("fonts"));
        copy_dir_all(&source.join("icon"), &target.join("icon"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn parse_args_accepts_check_and_rejects_bad_args() {
        assert_eq!(parse_args(&[]).unwrap(), TokensOptions::default());
        assert_eq!(
            parse_args(&["--check"]).unwrap(),
            TokensOptions { check: true }
        );
        for args in [
            &["--bogus"][..],
            &["--check", "--check"][..],
            &["extra"][..],
        ] {
            assert!(parse_args(args).is_err(), "expected error for {args:?}");
        }
    }

    #[test]
    fn end_to_end_generate_and_check_round_trip() {
        let root = TempDir::new().unwrap();
        test_support::seed_design_system(root.path());
        test_support::seed_flutter_assets(root.path());
        let generate = TokensOptions { check: false };
        assert!(run(root.path(), &generate).unwrap());

        let css_path = root.path().join("web/src/styles/tokens.css");
        let dart_path = root.path().join("app/lib/ui/theme/tokens.g.dart");
        assert!(css_path.is_file());
        assert!(dart_path.is_file());

        let check = TokensOptions { check: true };
        assert!(run(root.path(), &check).unwrap());

        let css = fs::read_to_string(&css_path).unwrap();
        fs::write(&css_path, "/* hand edit */\n").unwrap();
        assert!(!run(root.path(), &check).unwrap());
        assert_eq!(fs::read_to_string(&css_path).unwrap(), "/* hand edit */\n");
        fs::write(&css_path, &css).unwrap();

        let dart = fs::read_to_string(&dart_path).unwrap();
        fs::write(&dart_path, "// hand edit\n").unwrap();
        assert!(!run(root.path(), &check).unwrap());
        assert_eq!(fs::read_to_string(&dart_path).unwrap(), "// hand edit\n");
        fs::write(&dart_path, &dart).unwrap();
        assert!(run(root.path(), &check).unwrap());
    }
}
