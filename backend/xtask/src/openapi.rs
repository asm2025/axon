//! The `openapi` task: writes or checks `backend/openapi.json` and the TypeScript API types.

use std::ffi::OsStr;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use anyhow::{Context as _, Result, bail};
use serde_json::Value;

const OPENAPI_PATH: &str = "backend/openapi.json";
const SCHEMA_PATH: &str = "web/src/api/schema.d.ts";
const INSTALL_GUIDANCE: &str =
    "web/node_modules/openapi-typescript is missing; run ./js.sh install (or pass --rust-only)";

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct OpenApiOptions {
    pub check: bool,
    pub rust_only: bool,
}

pub(crate) fn parse_args(args: &[&str]) -> Result<OpenApiOptions, String> {
    let mut options = OpenApiOptions::default();
    for arg in args {
        match *arg {
            "--check" => {
                if options.check {
                    return Err("duplicate option '--check'".to_owned());
                }
                options.check = true;
            }
            "--rust-only" => {
                if options.rust_only {
                    return Err("duplicate option '--rust-only'".to_owned());
                }
                options.rust_only = true;
            }
            raw if raw.starts_with('-') => return Err(format!("unknown option '{raw}'")),
            raw => return Err(format!("unexpected argument '{raw}'")),
        }
    }
    Ok(options)
}

/// Runs `run_with` with the real `openapi-typescript`, started through `node_bin`.
pub(crate) fn run(root: &Path, options: &OpenApiOptions, node_bin: &OsStr) -> Result<bool> {
    let web_dir = root.join("web");
    run_with(root, options, |openapi_json| {
        render_typescript(&web_dir, openapi_json, node_bin)
    })
}

/// Takes the document and returns the raw TypeScript. Never called with `rust_only`.
fn run_with(
    root: &Path,
    options: &OpenApiOptions,
    render_ts: impl FnOnce(&str) -> Result<String>,
) -> Result<bool> {
    let expected_json = render_openapi_json()?;
    let expected_ts = if options.rust_only {
        None
    } else {
        let raw = render_ts(&expected_json)?;
        Some(normalize(&raw))
    };
    let mut current = true;

    let openapi_path = root.join(OPENAPI_PATH);
    if options.check {
        if !check_file(&openapi_path, &expected_json, OPENAPI_PATH) {
            current = false;
        }
    } else {
        write_file(&openapi_path, &expected_json)?;
    }

    if let Some(expected_ts) = expected_ts {
        let schema_path = root.join(SCHEMA_PATH);
        if options.check {
            if !check_file(&schema_path, &expected_ts, SCHEMA_PATH) {
                current = false;
            }
        } else {
            write_file(&schema_path, &expected_ts)?;
        }
    }
    Ok(current)
}

fn render_openapi_json() -> Result<String> {
    let mut rendered = serde_json::to_string_pretty(&axon_api::document())
        .context("cannot serialize the OpenAPI document")?;
    rendered.push('\n');
    Ok(rendered)
}

fn resolve_openapi_ts_bin(web_dir: &Path) -> Result<PathBuf> {
    let package_dir = web_dir.join("node_modules/openapi-typescript");
    let Ok(raw) = fs::read_to_string(package_dir.join("package.json")) else {
        bail!("{INSTALL_GUIDANCE}");
    };
    let Ok(manifest) = serde_json::from_str::<Value>(&raw) else {
        bail!("{INSTALL_GUIDANCE}");
    };
    let bin = match manifest.get("bin") {
        Some(Value::String(path)) => Some(path.as_str()),
        Some(Value::Object(entries)) => entries.get("openapi-typescript").and_then(Value::as_str),
        _ => None,
    };
    let Some(bin) = bin else {
        bail!("{INSTALL_GUIDANCE}");
    };
    let cli = package_dir.join(bin);
    if !cli.is_file() {
        bail!("{INSTALL_GUIDANCE}");
    }
    Ok(cli)
}

fn render_typescript(web_dir: &Path, openapi_json: &str, node_bin: &OsStr) -> Result<String> {
    let cli = resolve_openapi_ts_bin(web_dir)?;
    // The document goes through stdin because the CLI reads a path argument as a URL and
    // percent-encodes it, so a path with a non-ASCII character is not found.
    let mut child = Command::new(node_bin)
        .arg(&cli)
        .current_dir(web_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| {
            format!(
                "cannot start node ({}); install Node.js and run ./js.sh install, or pass --rust-only",
                node_bin.to_string_lossy()
            )
        })?;
    let stdin = child.stdin.take();
    // Written on its own thread, so a child that writes before it has read everything cannot block.
    let (written, output) = thread::scope(|scope| {
        let writer = scope.spawn(move || match stdin {
            Some(mut stdin) => stdin.write_all(openapi_json.as_bytes()),
            None => Ok(()),
        });
        let output = child.wait_with_output();
        (writer.join(), output)
    });
    let output = output.context("cannot read the output of openapi-typescript")?;
    // Checked before the write, because a CLI that fails early also breaks the pipe.
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("openapi-typescript failed: {}", stderr.trim());
    }
    written
        .map_err(|_| anyhow::anyhow!("the thread that writes to openapi-typescript panicked"))?
        .context("cannot send the OpenAPI document to openapi-typescript")?;
    String::from_utf8(output.stdout).context("openapi-typescript wrote invalid UTF-8")
}

fn normalize(text: &str) -> String {
    let mut normalized = text.replace("\r\n", "\n");
    while normalized.ends_with('\n') {
        normalized.pop();
    }
    normalized.push('\n');
    normalized
}

fn check_file(path: &Path, expected: &str, label: &str) -> bool {
    let Ok(committed) = fs::read_to_string(path) else {
        eprintln!("{label} is missing or unreadable; run cargo xtask openapi");
        return false;
    };
    if committed == expected {
        return true;
    }
    eprintln!("{label} is stale; run cargo xtask openapi");
    false
}

fn write_file(path: &Path, contents: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    fs::write(path, contents).with_context(|| format!("cannot write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    use tempfile::TempDir;

    const STUB_TS: &str = "/** generated */\r\nexport interface paths {}\r\n";

    fn render_stub_ts(openapi_json: &str) -> Result<String> {
        serde_json::from_str::<serde_json::Value>(openapi_json)
            .map_err(|error| anyhow::anyhow!("input is not valid JSON: {error}"))?;
        Ok(STUB_TS.to_owned())
    }

    #[test]
    fn parse_args_accepts_flags_in_any_order() {
        assert_eq!(parse_args(&[]).unwrap(), OpenApiOptions::default());
        assert_eq!(
            parse_args(&["--check"]).unwrap(),
            OpenApiOptions {
                check: true,
                rust_only: false,
            }
        );
        assert_eq!(
            parse_args(&["--rust-only"]).unwrap(),
            OpenApiOptions {
                check: false,
                rust_only: true,
            }
        );
        assert_eq!(
            parse_args(&["--check", "--rust-only"]).unwrap(),
            OpenApiOptions {
                check: true,
                rust_only: true,
            }
        );
        assert_eq!(
            parse_args(&["--rust-only", "--check"]).unwrap(),
            OpenApiOptions {
                check: true,
                rust_only: true,
            }
        );
    }

    #[test]
    fn parse_args_rejects_unknown_duplicate_and_positional() {
        for args in [
            &["--bogus"][..],
            &["--check", "--check"][..],
            &["--rust-only", "--rust-only"][..],
            &["extra"][..],
        ] {
            assert!(parse_args(args).is_err(), "expected error for {args:?}");
        }
    }

    #[test]
    fn rust_only_writes_and_checks_without_node() {
        let root = TempDir::new().unwrap();
        let node = OsStr::new("axon-no-such-node");
        let write = OpenApiOptions {
            check: false,
            rust_only: true,
        };
        assert!(run(root.path(), &write, node).unwrap());
        let path = root.path().join("backend/openapi.json");
        let written = fs::read_to_string(&path).unwrap();
        assert_ne!(written, "");
        assert!(written.ends_with('\n'));
        assert!(!written.contains('\r'));
        let check = OpenApiOptions {
            check: true,
            rust_only: true,
        };
        assert!(run(root.path(), &check, node).unwrap());
        fs::write(&path, "{}\n").unwrap();
        assert!(!run(root.path(), &check, node).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{}\n");
    }

    #[test]
    fn missing_node_modules_fails_with_guidance() {
        let root = TempDir::new().unwrap();
        let error = run(root.path(), &OpenApiOptions::default(), OsStr::new("node")).unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("./js.sh install"), "{message}");
        assert!(message.contains("--rust-only"), "{message}");
        assert!(!root.path().join("backend/openapi.json").exists());
    }

    #[test]
    fn missing_node_binary_fails_with_guidance() {
        let root = TempDir::new().unwrap();
        let package = root.path().join("web/node_modules/openapi-typescript");
        fs::create_dir_all(package.join("bin")).unwrap();
        fs::write(package.join("package.json"), r#"{"bin":"bin/cli.js"}"#).unwrap();
        fs::write(package.join("bin/cli.js"), "").unwrap();
        let error = run(
            root.path(),
            &OpenApiOptions::default(),
            OsStr::new("axon-no-such-node"),
        )
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("node"), "{message}");
        assert!(message.contains("--rust-only"), "{message}");
        assert!(!root.path().join("backend/openapi.json").exists());
    }

    /// Seeds a stand-in for Node and the CLI that copies stdin to stdout, and fails when it gets an
    /// argument after the CLI path. Returns the program to start.
    fn seed_echo_generator(root: &Path) -> PathBuf {
        let package = root.join("web/node_modules/openapi-typescript");
        fs::create_dir_all(package.join("bin")).unwrap();
        fs::write(package.join("package.json"), r#"{"bin":"bin/cli.js"}"#).unwrap();
        fs::write(package.join("bin/cli.js"), "[ $# -eq 0 ] && exec cat\n").unwrap();
        if cfg!(windows) {
            let program = root.join("node.cmd");
            fs::write(
                &program,
                "@echo off\r\nif not \"%~2\"==\"\" exit /b 1\r\nfindstr \"^\"\r\n",
            )
            .unwrap();
            program
        } else {
            PathBuf::from("sh")
        }
    }

    /// The CLI reads a path argument as a URL and percent-encodes it, so a temporary folder with a
    /// non-ASCII name would break it.
    #[test]
    fn typescript_generator_reads_the_document_from_stdin() {
        let root = TempDir::new().unwrap();
        let node = seed_echo_generator(root.path());
        assert!(run(root.path(), &OpenApiOptions::default(), node.as_os_str()).unwrap());
        let openapi = fs::read_to_string(root.path().join("backend/openapi.json")).unwrap();
        let schema = fs::read_to_string(root.path().join("web/src/api/schema.d.ts")).unwrap();
        assert!(schema == openapi, "the generator did not get the document");
    }

    #[test]
    fn typescript_step_normalizes_crlf_and_detects_staleness() {
        let root = TempDir::new().unwrap();
        let write = OpenApiOptions {
            check: false,
            rust_only: false,
        };
        assert!(run_with(root.path(), &write, render_stub_ts).unwrap());
        let schema_path = root.path().join("web/src/api/schema.d.ts");
        let written = fs::read_to_string(&schema_path).unwrap();
        assert_eq!(written, "/** generated */\nexport interface paths {}\n");
        assert!(!written.contains('\r'));
        let check = OpenApiOptions {
            check: true,
            rust_only: false,
        };
        assert!(run_with(root.path(), &check, render_stub_ts).unwrap());
        fs::write(&schema_path, "// hand edit\n").unwrap();
        assert!(!run_with(root.path(), &check, render_stub_ts).unwrap());
        assert_eq!(fs::read_to_string(&schema_path).unwrap(), "// hand edit\n");
    }

    #[test]
    fn check_leaves_stale_openapi_json_untouched_and_fails() {
        let root = TempDir::new().unwrap();
        let write = OpenApiOptions::default();
        assert!(run_with(root.path(), &write, render_stub_ts).unwrap());
        let check = OpenApiOptions {
            check: true,
            rust_only: false,
        };
        let openapi_path = root.path().join("backend/openapi.json");
        fs::write(&openapi_path, "{}\n").unwrap();
        assert!(!run_with(root.path(), &check, render_stub_ts).unwrap());
        assert_eq!(fs::read_to_string(&openapi_path).unwrap(), "{}\n");
    }
}
