//! The `catalog` task: syncs the pinned `LiteLLM` catalog into `backend/catalog/models.json` and
//! checks the committed catalog files offline.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use axon_http::{
    HttpClient, HttpOptions, Method, RootSource, Url, error_for_status, read_bytes_limit,
};
use axon_router::catalog::{
    CatalogFile, EFFORTS_FILE, EffortsFile, MODELS_DEV_URL, known_model_keys,
    parse_litellm_catalog, parse_models_dev_efforts, render_efforts_json, render_models_json,
    validate_catalog_files,
};
use time::Date;

/// The pinned commit of BerriAI/litellm.
pub(crate) const SOURCE_COMMIT: &str = "0cce67700a04c6fd7991bbde3dbf41c3ace597dd";
/// The date of the pinned commit.
pub(crate) const SOURCE_DATE: Date = time::macros::date!(2026 - 12 - 31);

/// The options of `cargo xtask catalog`.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct CatalogOptions {
    pub check: bool,
    pub efforts: bool,
    pub source: Option<PathBuf>,
}

pub(crate) fn parse_args(args: &[&str]) -> Result<CatalogOptions, String> {
    let mut options = CatalogOptions::default();
    let mut index = 0;
    while index < args.len() {
        let raw = args[index];
        index += 1;
        let (flag, inline) = raw
            .split_once('=')
            .map_or((raw, None), |(flag, value)| (flag, Some(value)));
        match flag {
            "--check" => {
                if inline.is_some() {
                    return Err("the option '--check' takes no value".to_owned());
                }
                if options.check {
                    return Err("duplicate option '--check'".to_owned());
                }
                options.check = true;
            }
            "--efforts" => {
                if inline.is_some() {
                    return Err("the option '--efforts' takes no value".to_owned());
                }
                if options.efforts {
                    return Err("duplicate option '--efforts'".to_owned());
                }
                options.efforts = true;
            }
            "--source" => {
                if options.source.is_some() {
                    return Err("duplicate option '--source'".to_owned());
                }
                let value = if let Some(value) = inline {
                    value.to_owned()
                } else {
                    let Some(next) = args.get(index) else {
                        return Err("missing value for --source".to_owned());
                    };
                    if next.starts_with("--") {
                        return Err("missing value for --source".to_owned());
                    }
                    index += 1;
                    (*next).to_owned()
                };
                if value.is_empty() {
                    return Err("missing value for --source".to_owned());
                }
                options.source = Some(PathBuf::from(value));
            }
            raw if raw.starts_with('-') => return Err(format!("unknown option '{raw}'")),
            raw => return Err(format!("unexpected argument '{raw}'")),
        }
    }
    if options.check && options.efforts {
        return Err("--efforts cannot be combined with --check".to_owned());
    }
    Ok(options)
}

/// Writes or checks the committed catalog files under `root`.
pub(crate) fn run(root: &Path, options: &CatalogOptions) -> Result<bool> {
    let dir = root.join("backend/catalog");
    if options.check {
        return Ok(check(&dir));
    }
    if options.efforts {
        let bytes = if let Some(source) = &options.source {
            fs::read(source).with_context(|| format!("cannot read {}", source.display()))?
        } else {
            let http = http_client()?;
            let url = Url::parse(MODELS_DEV_URL).context("the models.dev URL is invalid")?;
            let runtime = runtime()?;
            runtime.block_on(fetch_named(&http, url, "models.dev"))?
        };
        write_efforts(&dir, &bytes)?;
        return Ok(true);
    }
    let bytes = if let Some(source) = &options.source {
        fs::read(source).with_context(|| format!("cannot read {}", source.display()))?
    } else {
        let http = http_client()?;
        let url = Url::parse(&format!(
            "https://raw.githubusercontent.com/BerriAI/litellm/{SOURCE_COMMIT}/model_prices_and_context_window.json"
        ))
        .context("the pinned catalog URL is invalid")?;
        let runtime = runtime()?;
        runtime.block_on(fetch_named(&http, url, "LiteLLM catalog"))?
    };
    write_models(&dir, &bytes)?;
    if !check(&dir) {
        bail!("the written catalog does not pass its check");
    }
    Ok(true)
}

fn http_client() -> Result<HttpClient> {
    let http_options = HttpOptions {
        request_timeout: Duration::from_mins(5),
        ..HttpOptions::new(RootSource::Native, "axon-xtask")
    };
    HttpClient::new(&http_options).context("cannot build the HTTP client")
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("cannot start the Tokio runtime")
}

/// Writes the models.dev extract, keeping the models of the committed catalog and overrides.
pub(crate) fn write_efforts(dir: &Path, bytes: &[u8]) -> Result<()> {
    let models_json = fs::read_to_string(dir.join("models.json"))
        .context("cannot read models.json before writing the efforts extract")?;
    let overrides_toml = fs::read_to_string(dir.join("overrides.toml"))
        .with_context(|| format!("cannot read {}", dir.join("overrides.toml").display()))?;
    let known =
        known_model_keys(&models_json, &overrides_toml).context("the catalog files are invalid")?;
    let date = time::OffsetDateTime::now_utc().date();
    let efforts = parse_models_dev_efforts(bytes, MODELS_DEV_URL, date, &known)
        .context("the models.dev catalog is invalid")?;
    let rendered = render_efforts_json(&efforts).context("cannot render reasoning_efforts.json")?;
    fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let path = dir.join(EFFORTS_FILE);
    fs::write(&path, rendered).with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}

/// Downloads the catalog from `url`.
#[cfg(test)]
pub(crate) async fn fetch(http: &HttpClient, url: Url) -> Result<Vec<u8>> {
    fetch_named(http, url, "LiteLLM catalog").await
}

/// Downloads the catalog from `url`, naming the source in its errors.
pub(crate) async fn fetch_named(http: &HttpClient, url: Url, source: &str) -> Result<Vec<u8>> {
    let response = http
        .send(http.request(Method::GET, url))
        .await
        .with_context(|| format!("cannot reach the {source}"))?;
    let response = error_for_status(response)
        .with_context(|| format!("the {source} answered with an error"))?;
    read_bytes_limit(response, 16 * 1024 * 1024)
        .await
        .with_context(|| format!("cannot read the {source}"))
}

/// Parses the `LiteLLM` bytes and writes the canonical `models.json` into `dir`.
pub(crate) fn write_models(dir: &Path, bytes: &[u8]) -> Result<()> {
    let file = parse_litellm_catalog(bytes, SOURCE_COMMIT, SOURCE_DATE)
        .context("the LiteLLM catalog is invalid")?;
    let rendered = render_models_json(&file).context("cannot render models.json")?;
    fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let path = dir.join("models.json");
    fs::write(&path, rendered).with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}

/// Checks the three committed files offline. Prints what is wrong and returns `false` when they
/// fail.
fn check(dir: &Path) -> bool {
    let (Ok(models_json), Ok(overrides), Ok(aliases), Ok(efforts_json)) = (
        fs::read_to_string(dir.join("models.json")),
        fs::read_to_string(dir.join("overrides.toml")),
        fs::read_to_string(dir.join("aliases.toml")),
        fs::read_to_string(dir.join(EFFORTS_FILE)),
    ) else {
        eprintln!(
            "error: the catalog files are missing or unreadable in {}",
            dir.display()
        );
        return false;
    };
    if let Err(error) = validate_catalog_files(&models_json, &overrides, &aliases, &efforts_json) {
        eprintln!("error: the model catalog is invalid: {error}");
        return false;
    }
    let file: CatalogFile = match serde_json::from_str(&models_json) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("error: models.json is invalid: {error}");
            return false;
        }
    };
    if file.source_commit != SOURCE_COMMIT || file.source_date != SOURCE_DATE {
        eprintln!("error: models.json is not the pinned catalog");
        return false;
    }
    let Ok(efforts): Result<EffortsFile, _> = serde_json::from_str(&efforts_json) else {
        eprintln!("error: reasoning_efforts.json is invalid");
        return false;
    };
    match render_efforts_json(&efforts) {
        Ok(canonical) if canonical == efforts_json => {}
        Ok(_) => {
            eprintln!("error: reasoning_efforts.json is not in its canonical form");
            return false;
        }
        Err(error) => {
            eprintln!("error: cannot render reasoning_efforts.json: {error}");
            return false;
        }
    }
    match render_models_json(&file) {
        Ok(canonical) if canonical == models_json => true,
        Ok(_) => {
            eprintln!("error: models.json is not in its canonical form");
            false
        }
        Err(error) => {
            eprintln!("error: cannot render models.json: {error}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;
    use std::fs;
    use std::path::{Path, PathBuf};

    use axon_http::{HttpClient, HttpOptions, RootSource, Url};
    use axon_router::catalog::{parse_litellm_catalog, render_models_json};
    use tempfile::TempDir;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    const FIXTURE: &str = r#"{
        "groq/m": {"mode": "chat", "litellm_provider": "groq"},
        "gemini/m": {"mode": "chat", "litellm_provider": "gemini"},
        "openrouter/m": {"mode": "chat", "litellm_provider": "openrouter"},
        "cloudflare/m": {"mode": "chat", "litellm_provider": "cloudflare"},
        "deepseek/m": {"mode": "chat", "litellm_provider": "deepseek"},
        "mistral/m": {"mode": "chat", "litellm_provider": "mistral"},
        "cerebras/m": {"mode": "chat", "litellm_provider": "cerebras"},
        "together_ai/m": {"mode": "chat", "litellm_provider": "together_ai"},
        "fireworks_ai/m": {"mode": "chat", "litellm_provider": "fireworks_ai"},
        "m": {"mode": "chat", "litellm_provider": "cohere_chat"}
    }"#;

    const OVERRIDES: &str = r#"[[overrides]]
provider_id = "abacus"
model_id = "route-llm"
display_name = "RouteLLM"
"#;

    fn chains() -> String {
        let mut steps = String::new();
        for provider in [
            "cerebras",
            "cloudflare",
            "cohere",
            "deepseek",
            "fireworks",
            "gemini",
            "groq",
            "mistral",
            "openrouter",
            "together",
        ] {
            writeln!(
                steps,
                "    {{ provider_id = \"{provider}\", model_id = \"m\" }},"
            )
            .unwrap();
        }
        steps.push_str("    { provider_id = \"abacus\", model_id = \"route-llm\" },\n");
        format!(
            "[[aliases]]\nalias = \"auto\"\nsteps = [\n{steps}]\n\n[[aliases]]\nalias = \"coder\"\nsteps = [\n{steps}]\n"
        )
    }

    fn catalog_dir(root: &Path) -> PathBuf {
        let dir = root.join("backend/catalog");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_valid_dir(root: &Path) {
        let dir = catalog_dir(root);
        fs::write(dir.join("overrides.toml"), OVERRIDES).unwrap();
        fs::write(dir.join("aliases.toml"), chains()).unwrap();
        let file = parse_litellm_catalog(FIXTURE.as_bytes(), SOURCE_COMMIT, SOURCE_DATE).unwrap();
        fs::write(dir.join("models.json"), render_models_json(&file).unwrap()).unwrap();
        fs::write(dir.join("reasoning_efforts.json"), valid_efforts()).unwrap();
    }

    fn valid_efforts() -> String {
        render_efforts_json(&EffortsFile {
            source_url: MODELS_DEV_URL.to_owned(),
            source_date: SOURCE_DATE,
            models: Vec::new(),
        })
        .unwrap()
    }

    #[test]
    fn parse_args_accepts_check_and_source_and_rejects_unknown() {
        let defaults = parse_args(&[]).unwrap();
        assert!(!defaults.check);
        assert_eq!(defaults.source, None);

        let check = parse_args(&["--check"]).unwrap();
        assert!(check.check);
        assert_eq!(check.source, None);

        let source = parse_args(&["--source", "file.json"]).unwrap();
        assert!(!source.check);
        assert_eq!(source.source, Some(PathBuf::from("file.json")));

        let equals = parse_args(&["--source=file.json", "--check"]).unwrap();
        assert!(equals.check);
        assert_eq!(equals.source, Some(PathBuf::from("file.json")));

        for bad in [
            &["--bogus"][..],
            &["--source"][..],
            &["file.json"][..],
            &["--check", "--check"][..],
            &["--source", "a", "--source", "b"][..],
            &["--efforts", "--check"][..],
            &["--efforts", "--efforts"][..],
            &["--efforts=yes"][..],
        ] {
            assert!(parse_args(bad).is_err(), "{bad:?}");
        }
        let efforts = parse_args(&["--efforts", "--source", "dev.json"]).unwrap();
        assert!(efforts.efforts);
        assert!(!efforts.check);
        assert_eq!(efforts.source, Some(PathBuf::from("dev.json")));
        assert!(parse_args(&["--efforts", "--check"]).is_err());
    }

    #[tokio::test]
    async fn catalog_sync_from_wiremock_writes_valid_models_json_and_check_passes() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/model_prices_and_context_window.json"))
            .respond_with(ResponseTemplate::new(200).set_body_string(FIXTURE))
            .mount(&server)
            .await;
        let url = Url::parse(&format!(
            "{}/model_prices_and_context_window.json",
            server.uri()
        ))
        .unwrap();
        let http =
            HttpClient::new(&HttpOptions::new(RootSource::Empty, "axon-xtask-test")).unwrap();
        let bytes = fetch(&http, url).await.unwrap();

        let root = TempDir::new().unwrap();
        let dir = catalog_dir(root.path());
        fs::write(dir.join("overrides.toml"), OVERRIDES).unwrap();
        fs::write(dir.join("aliases.toml"), chains()).unwrap();
        fs::write(dir.join("reasoning_efforts.json"), valid_efforts()).unwrap();
        write_models(&dir, &bytes).unwrap();

        let options = CatalogOptions {
            check: true,
            efforts: false,
            source: None,
        };
        assert!(run(root.path(), &options).unwrap());
    }

    #[test]
    fn catalog_check_fails_on_stale_or_invalid_files() {
        let root = TempDir::new().unwrap();
        write_valid_dir(root.path());
        let dir = catalog_dir(root.path());
        let options = CatalogOptions {
            check: true,
            efforts: false,
            source: None,
        };
        assert!(run(root.path(), &options).unwrap());

        // Reordered or reformatted models.json.
        let valid = fs::read_to_string(dir.join("models.json")).unwrap();
        let value: serde_json::Value = serde_json::from_str(&valid).unwrap();
        let compact = serde_json::to_string(&value).unwrap();
        fs::write(dir.join("models.json"), &compact).unwrap();
        assert!(!run(root.path(), &options).unwrap());
        fs::write(dir.join("models.json"), &valid).unwrap();

        // Another commit than the pinned one.
        let other =
            parse_litellm_catalog(FIXTURE.as_bytes(), "another-commit", SOURCE_DATE).unwrap();
        fs::write(dir.join("models.json"), render_models_json(&other).unwrap()).unwrap();
        assert!(!run(root.path(), &options).unwrap());
        fs::write(dir.join("models.json"), &valid).unwrap();

        // An invalid alias step.
        fs::write(
            dir.join("aliases.toml"),
            chains().replace("route-llm", "missing"),
        )
        .unwrap();
        assert!(!run(root.path(), &options).unwrap());
    }
    #[test]
    fn catalog_efforts_from_source_writes_only_extract() {
        let root = TempDir::new().unwrap();
        write_valid_dir(root.path());
        let dir = catalog_dir(root.path());
        let models_before = fs::read_to_string(dir.join("models.json")).unwrap();
        let source = root.path().join("models_dev.json");
        fs::write(
            &source,
            r#"{"groq": {"models": {"m": {"reasoning_options": [{"type": "effort", "values": ["low", "high"]}]}}}}"#,
        )
        .unwrap();
        let options = CatalogOptions {
            check: false,
            efforts: true,
            source: Some(source),
        };
        assert!(run(root.path(), &options).unwrap());
        assert_eq!(
            fs::read_to_string(dir.join("models.json")).unwrap(),
            models_before
        );
        let extract = fs::read_to_string(dir.join("reasoning_efforts.json")).unwrap();
        assert!(extract.contains("\"model_id\": \"m\""), "{extract}");
        assert!(extract.contains("\"low\""), "{extract}");
    }

    #[test]
    fn catalog_check_fails_on_broken_extract_and_plain_run_keeps_it() {
        let root = TempDir::new().unwrap();
        write_valid_dir(root.path());
        let dir = catalog_dir(root.path());
        let source = root.path().join("litellm.json");
        fs::write(&source, FIXTURE).unwrap();
        let extract_before = fs::read_to_string(dir.join("reasoning_efforts.json")).unwrap();
        let plain = CatalogOptions {
            check: false,
            efforts: false,
            source: Some(source),
        };
        assert!(run(root.path(), &plain).unwrap());
        assert_eq!(
            fs::read_to_string(dir.join("reasoning_efforts.json")).unwrap(),
            extract_before
        );
        fs::write(dir.join("reasoning_efforts.json"), "{\"bogus\": true}").unwrap();
        let check = CatalogOptions {
            check: true,
            efforts: false,
            source: None,
        };
        assert!(!run(root.path(), &check).unwrap());
    }
}
