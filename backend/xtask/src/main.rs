//! `cargo xtask <task>`: the repository's own tasks.
//!
//! - `openapi` writes the `OpenAPI` document of the API to `backend/openapi.json`; with `--check`
//!   it only compares, and exits 1 when the committed file is stale, missing or unreadable.
//! - `zitadel-bootstrap` creates the development Zitadel project, OIDC applications and member
//!   user idempotently, then writes their ids into `backend/config/local.toml`.

mod local_toml;
mod zitadel;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::{env, fs};

use anyhow::{Context as _, Result, bail};
use axon_http::{HttpClient, HttpOptions, RootSource};
use time::OffsetDateTime;
use url::Url;

const USAGE: &str = "usage: cargo xtask openapi [--check]\n       cargo xtask zitadel-bootstrap [--issuer <url>] [--key <path>] [--ca <path>] [--output <path>]";
const DEFAULT_ISSUER: &str = "https://axon.local:44400";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["openapi"] => report(openapi(false)),
        ["openapi", "--check"] => report(openapi(true)),
        rest if rest.first() == Some(&"zitadel-bootstrap") => match parse_bootstrap(&rest[1..]) {
            Ok(options) => report(run_bootstrap_command(options)),
            Err(message) => {
                eprintln!("error: {message}");
                eprintln!("{USAGE}");
                ExitCode::from(2)
            }
        },
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// Prints what went wrong, if anything, and turns the outcome into the exit code.
fn report(outcome: Result<bool>) -> ExitCode {
    match outcome {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

/// `backend/`.
fn backend_dir() -> Result<PathBuf> {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .context("the xtask manifest has no parent directory")
}

/// `backend/openapi.json`, next to the workspace manifest.
fn spec_path() -> Result<PathBuf> {
    Ok(backend_dir()?.join("openapi.json"))
}

/// Writes the document, or with `check` compares it with the file. `Ok(false)` is a stale file.
fn openapi(check: bool) -> Result<bool> {
    let mut expected = serde_json::to_string_pretty(&axon_api::document())
        .context("cannot serialize the OpenAPI document")?;
    expected.push('\n');
    let path = spec_path()?;
    if check {
        let Ok(committed) = fs::read_to_string(&path) else {
            eprintln!("backend/openapi.json is missing or unreadable; run cargo xtask openapi");
            return Ok(false);
        };
        if committed == expected {
            return Ok(true);
        }
        eprintln!("backend/openapi.json is stale; run cargo xtask openapi");
        return Ok(false);
    }
    fs::write(&path, expected).with_context(|| format!("cannot write {}", path.display()))?;
    Ok(true)
}

#[derive(Debug, Default)]
struct BootstrapOptions {
    issuer: Option<String>,
    key: Option<PathBuf>,
    ca: Option<PathBuf>,
    output: Option<PathBuf>,
}

fn parse_bootstrap(args: &[&str]) -> Result<BootstrapOptions, String> {
    let mut options = BootstrapOptions::default();
    let mut index = 0;
    while index < args.len() {
        let raw = args[index];
        index += 1;
        if !raw.starts_with("--") {
            return Err(format!("unexpected argument '{raw}'"));
        }
        let (flag, inline) = raw
            .split_once('=')
            .map_or((raw, None), |(flag, value)| (flag, Some(value)));
        match flag {
            "--issuer" | "--key" | "--ca" | "--output" => {}
            _ => return Err(format!("unknown option '{flag}'")),
        }
        let value = if let Some(value) = inline {
            value.to_owned()
        } else {
            let Some(next) = args.get(index) else {
                return Err(format!("missing value for {flag}"));
            };
            if next.starts_with("--") {
                return Err(format!("missing value for {flag}"));
            }
            index += 1;
            (*next).to_owned()
        };
        match flag {
            "--issuer" => options.issuer = Some(value),
            "--key" => options.key = Some(PathBuf::from(value)),
            "--ca" => options.ca = Some(PathBuf::from(value)),
            "--output" => options.output = Some(PathBuf::from(value)),
            _ => {}
        }
    }
    Ok(options)
}

fn run_bootstrap_command(options: BootstrapOptions) -> Result<bool> {
    let backend = backend_dir()?;
    let root = backend
        .parent()
        .context("the backend directory has no parent directory")?
        .to_path_buf();
    let issuer_text = options.issuer.unwrap_or_else(|| DEFAULT_ISSUER.to_owned());
    let issuer = Url::parse(&issuer_text).context("the issuer is not a URL")?;
    let key_path = options
        .key
        .unwrap_or_else(|| root.join("docker/zitadel/machinekey/axon-bootstrap.json"));
    let ca_path = if let Some(path) = options.ca {
        if !path.is_file() {
            bail!("CA file not found: {}", path.display());
        }
        Some(path)
    } else {
        let default = root.join("docker/shared/nginx/certs/axon-dev-ca.crt");
        default.is_file().then_some(default)
    };
    let output_path = options
        .output
        .unwrap_or_else(|| backend.join("config/local.toml"));

    let key = zitadel::MachineKey::read(&key_path)?;
    let existing = local_toml::read_local_toml(&output_path)?;
    let mut http_options = HttpOptions::new(RootSource::Native, "axon-xtask");
    if let Some(ca_path) = ca_path {
        http_options.extra_ca_files.push(ca_path);
    }
    let http = HttpClient::new(&http_options).context("cannot build the HTTP client")?;
    let now = OffsetDateTime::now_utc();
    let result = {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .context("cannot start the Tokio runtime")?;
        runtime.block_on(zitadel::run_bootstrap(&http, &issuer, &key, now))?
    };
    local_toml::write_local_toml(&output_path, existing.as_deref(), &result)?;
    let status = |created| if created { "created" } else { "existing" };
    let flags = result.created_flags;
    println!(
        "zitadel-bootstrap: project axon ({}), axon-web ({}), axon-app ({}), axon-cli ({}), member@axon.local ({}); wrote {}",
        status(flags.project),
        status(flags.web),
        status(flags.app),
        status(flags.cli),
        status(flags.member),
        output_path.display()
    );
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_bootstrap_reads_flags_and_equals_forms() {
        let parsed = parse_bootstrap(&[
            "--issuer",
            "https://id.test",
            "--key=key.json",
            "--ca",
            "ca.crt",
            "--output",
            "out.toml",
        ])
        .unwrap();
        assert_eq!(parsed.issuer.as_deref(), Some("https://id.test"));
        assert_eq!(parsed.key, Some(PathBuf::from("key.json")));
        assert_eq!(parsed.ca, Some(PathBuf::from("ca.crt")));
        assert_eq!(parsed.output, Some(PathBuf::from("out.toml")));

        let defaults = parse_bootstrap(&[]).unwrap();
        assert!(defaults.issuer.is_none());
        assert!(defaults.key.is_none());
        assert!(defaults.ca.is_none());
        assert!(defaults.output.is_none());
    }

    #[test]
    fn parse_bootstrap_rejects_unknown_and_missing_values() {
        assert_eq!(
            parse_bootstrap(&["--bogus"]).unwrap_err(),
            "unknown option '--bogus'"
        );
        assert_eq!(
            parse_bootstrap(&["--issuer"]).unwrap_err(),
            "missing value for --issuer"
        );
        assert_eq!(
            parse_bootstrap(&["--issuer", "--key", "x"]).unwrap_err(),
            "missing value for --issuer"
        );
        assert_eq!(
            parse_bootstrap(&["extra"]).unwrap_err(),
            "unexpected argument 'extra'"
        );
    }

    #[test]
    fn invalid_issuer_and_missing_explicit_ca_fail() {
        let error = run_bootstrap_command(BootstrapOptions {
            issuer: Some("not a url".to_owned()),
            ..BootstrapOptions::default()
        })
        .unwrap_err();
        assert!(format!("{error:#}").contains("not a URL"), "{error:#}");

        let missing = std::env::temp_dir().join("axon-no-such-ca-file.crt");
        let _ = std::fs::remove_file(&missing);
        let error = run_bootstrap_command(BootstrapOptions {
            ca: Some(missing),
            ..BootstrapOptions::default()
        })
        .unwrap_err();
        assert!(
            format!("{error:#}").contains("CA file not found"),
            "{error:#}"
        );
    }
}
