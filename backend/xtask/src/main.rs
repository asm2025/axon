//! `cargo xtask <task>`: the repository's own tasks.
//!
//! - `openapi` writes the `OpenAPI` document of the API to `backend/openapi.json`; with `--check`
//!   it only compares, and exits 1 when the committed file is stale, missing or unreadable.

use std::path::PathBuf;
use std::process::ExitCode;
use std::{env, fs};

use anyhow::{Context as _, Result};

const USAGE: &str = "usage: cargo xtask openapi [--check]";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["openapi"] => report(openapi(false)),
        ["openapi", "--check"] => report(openapi(true)),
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

/// `backend/openapi.json`, next to the workspace manifest.
fn spec_path() -> Result<PathBuf> {
    let backend = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("the xtask manifest has no parent directory")?
        .to_path_buf();
    Ok(backend.join("openapi.json"))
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
