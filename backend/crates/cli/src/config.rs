//! The CLI's own small config file, its paths, and server URL resolution.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use axon_client::Url;
use emixcrypto::{HashAlgorithm as _, Sha256Hash};
use etcetera::BaseStrategy as _;
use toml_edit::{DocumentMut, Item};

use crate::error::CliError;

/// The directories the CLI keeps its config, locks and insecure session files in.
#[derive(Clone, Debug)]
pub struct CliPaths {
    root: PathBuf,
}

impl CliPaths {
    /// The platform's config root for axon: the OS data folder on macOS and the OS config folder
    /// everywhere else, joined with `axon`.
    ///
    /// # Errors
    ///
    /// Returns [`CliError::Other`] when the home directory cannot be located.
    pub fn from_env() -> Result<Self, CliError> {
        let strategy = etcetera::base_strategy::choose_native_strategy()
            .map_err(|_| CliError::Other(anyhow::anyhow!("cannot locate the home directory")))?;
        let base = if cfg!(target_os = "macos") {
            strategy.data_dir()
        } else {
            strategy.config_dir()
        };
        Ok(Self::with_root(base.join("axon")))
    }

    /// Paths rooted at `root`, for tests and for callers that already know the directory.
    #[must_use]
    pub fn with_root(root: PathBuf) -> Self {
        Self { root }
    }

    /// The root directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The CLI's config file.
    #[must_use]
    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.toml")
    }

    /// The refresh lock file of the server with `server_hash`.
    #[must_use]
    pub fn lock_file(&self, server_hash: &str) -> PathBuf {
        self.root.join("locks").join(format!("{server_hash}.lock"))
    }

    /// The owner-only session file of the server with `server_hash`.
    #[must_use]
    pub fn insecure_session_file(&self, server_hash: &str) -> PathBuf {
        self.root
            .join("sessions")
            .join(format!("{server_hash}.json"))
    }
}

/// The color preference of the CLI's human output.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorPreference {
    /// Color only when standard output is a terminal.
    #[default]
    Auto,
    /// Always color human output.
    Always,
    /// Never color human output.
    Never,
}

/// What the CLI's `config.toml` holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CliConfig {
    /// The server URL, when one is configured.
    pub server: Option<String>,
    /// The color preference of human output.
    pub color: ColorPreference,
}

impl CliConfig {
    /// Reads `config.toml`. A missing file is the default configuration.
    ///
    /// # Errors
    ///
    /// Returns [`CliError::Usage`] for invalid TOML, an unknown `output.color` value or a key of
    /// the wrong type, and [`CliError::Io`] when the file cannot be read.
    pub fn load(paths: &CliPaths) -> Result<Self, CliError> {
        let path = paths.config_file();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(CliError::Io(error)),
        };
        let document = text
            .parse::<DocumentMut>()
            .map_err(|_| invalid_config("config.toml is not valid TOML"))?;
        let server = match document.get("server") {
            None => None,
            Some(item) => Some(
                item.as_str()
                    .ok_or_else(|| invalid_config("server in config.toml must be a string"))?
                    .to_owned(),
            ),
        };
        let color = match document.get("output") {
            None => ColorPreference::Auto,
            Some(output) => {
                let table = output
                    .as_table_like()
                    .ok_or_else(|| invalid_config("output in config.toml must be a table"))?;
                match table.get("color") {
                    None => ColorPreference::Auto,
                    Some(color) => match color.as_str() {
                        Some("auto") => ColorPreference::Auto,
                        Some("always") => ColorPreference::Always,
                        Some("never") => ColorPreference::Never,
                        _ => {
                            return Err(invalid_config(
                                "output.color in config.toml must be auto, always, or never",
                            ));
                        }
                    },
                }
            }
        };
        Ok(Self { server, color })
    }

    /// Writes `canonical_url` as `server` in `config.toml`, keeping existing comments and the
    /// `[output]` table. The file is written atomically; the root directory is created owner-only
    /// on Unix. No secret is ever written.
    ///
    /// # Errors
    ///
    /// Returns [`CliError::Usage`] when the existing file is not valid TOML, and [`CliError::Io`]
    /// when the file cannot be written.
    pub fn save_server(paths: &CliPaths, canonical_url: &str) -> Result<(), CliError> {
        let path = paths.config_file();
        let mut document = match fs::read_to_string(&path) {
            Ok(text) => text
                .parse::<DocumentMut>()
                .map_err(|_| invalid_config("config.toml is not valid TOML"))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => DocumentMut::new(),
            Err(error) => return Err(CliError::Io(error)),
        };
        set_server(&mut document, canonical_url);
        write_private_atomic(&path, document.to_string().as_bytes()).map_err(CliError::Io)
    }

    /// Reads `config.toml` on a blocking thread.
    ///
    /// # Errors
    ///
    /// The errors of [`CliConfig::load`], and [`CliError::Other`] when the blocking task fails.
    pub async fn load_async(paths: &CliPaths) -> Result<Self, CliError> {
        let paths = paths.clone();
        tokio::task::spawn_blocking(move || Self::load(&paths))
            .await
            .map_err(|_| CliError::Other(anyhow::anyhow!("the config read task failed")))?
    }

    /// Writes `canonical_url` to `config.toml` on a blocking thread.
    ///
    /// # Errors
    ///
    /// The errors of [`CliConfig::save_server`], and [`CliError::Other`] when the blocking task
    /// fails.
    pub async fn save_server_async(paths: &CliPaths, canonical_url: &str) -> Result<(), CliError> {
        let paths = paths.clone();
        let canonical_url = canonical_url.to_owned();
        tokio::task::spawn_blocking(move || Self::save_server(&paths, &canonical_url))
            .await
            .map_err(|_| CliError::Other(anyhow::anyhow!("the config write task failed")))?
    }
}

fn set_server(document: &mut DocumentMut, canonical_url: &str) {
    if let Some(item) = document.get_mut("server")
        && let Some(value) = item.as_value_mut()
    {
        let decor = value.decor().clone();
        *value = toml_edit::Value::from(canonical_url);
        *value.decor_mut() = decor;
        return;
    }
    document
        .as_table_mut()
        .insert("server", Item::Value(toml_edit::Value::from(canonical_url)));
}

fn invalid_config(message: &str) -> CliError {
    CliError::Usage(message.to_owned())
}

/// Parses and checks a server URL. Invalid or insecure URLs are usage errors.
///
/// # Errors
///
/// Returns [`CliError::Usage`] when `raw` is not a URL or fails the client's
/// [`check_url`](axon_client::check_url) rule.
pub fn canonical_server_url(raw: &str) -> Result<Url, CliError> {
    let mut url =
        Url::parse(raw).map_err(|_| CliError::Usage("the server URL is not valid".to_owned()))?;
    axon_client::check_url(&url).map_err(|_| {
        CliError::Usage(
            "the server URL must use https, or http on a loopback host, with no credentials, query or fragment"
                .to_owned(),
        )
    })?;
    let trimmed = url.path().trim_end_matches('/').to_owned();
    if !trimmed.is_empty() && trimmed != url.path() {
        url.set_path(&trimmed);
    }
    Ok(url)
}

/// `url` in the canonical text form used for config, keys and account names: the URL without a
/// trailing slash on its path.
#[must_use]
pub fn canonical_url_string(url: &Url) -> String {
    url.as_str().trim_end_matches('/').to_owned()
}

/// The lowercase hex SHA-256 of [`canonical_url_string`] of `url`.
#[must_use]
pub fn server_key(url: &Url) -> String {
    let canonical = canonical_url_string(url);
    // `Sha256Hash` over a byte slice has no failure path; an error would be unreachable.
    Sha256Hash::new()
        .compute_hash_string(&canonical)
        .unwrap_or_default()
}

/// Resolves the server URL with the precedence `--server` flag, non-empty `AXON_SERVER`, then
/// `server` in `config.toml`.
///
/// # Errors
///
/// Returns [`CliError::Usage`] when no source is set or the chosen URL is invalid or insecure.
pub fn resolve_server_url(
    flag: Option<&str>,
    env_server: Option<&str>,
    config: &CliConfig,
) -> Result<Url, CliError> {
    if let Some(raw) = flag {
        return canonical_server_url(raw);
    }
    if let Some(raw) = env_server.filter(|value| !value.is_empty()) {
        return canonical_server_url(raw);
    }
    if let Some(raw) = config.server.as_deref() {
        return canonical_server_url(raw);
    }
    Err(CliError::Usage(
        "no server URL: pass --server, set AXON_SERVER, or set server in config.toml".to_owned(),
    ))
}

/// Creates `path` and its parents with owner-only permissions on Unix, and tightens an existing
/// directory to `0700` on Unix.
pub(crate) fn ensure_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};

        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
        let metadata = fs::metadata(path)?;
        if !metadata.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the private path is not a directory",
            ));
        }
        if metadata.permissions().mode() & 0o777 != 0o700 {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(path)
    }
}

/// Writes `bytes` to `path` atomically through an exclusively created temporary file in the same
/// directory, with owner-only permissions on Unix.
pub(crate) fn write_private_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "the private file has no parent directory",
        )
    })?;
    ensure_private_dir(parent)?;
    let file_name = path.file_name().and_then(OsStr::to_str).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "the private file has no name")
    })?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    for attempt in 0..16_u32 {
        let temp = parent.join(format!(
            ".{file_name}.{}.{attempt}.{nonce}.tmp",
            std::process::id()
        ));
        match open_private_temp(&temp) {
            Ok(mut file) => {
                let outcome = file
                    .write_all(bytes)
                    .and_then(|()| file.sync_all())
                    .inspect_err(|_| {
                        let _ = fs::remove_file(&temp);
                    })
                    .and_then(|()| {
                        drop(file);
                        fs::rename(&temp, path).inspect_err(|_| {
                            let _ = fs::remove_file(&temp);
                        })
                    });
                return outcome;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "cannot create a temporary file",
    ))
}

/// The temporary files an interrupted [`write_private_atomic`] of `path` left behind.
pub(crate) fn private_temps(path: &Path) -> io::Result<Vec<PathBuf>> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name().and_then(OsStr::to_str))
    else {
        return Ok(Vec::new());
    };
    let entries = match fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let prefix = format!(".{name}.");
    let mut temps = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension() == Some(OsStr::new("tmp"))
            && entry
                .file_name()
                .to_str()
                .is_some_and(|found| found.starts_with(&prefix))
        {
            temps.push(path);
        }
    }
    Ok(temps)
}

fn open_private_temp(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;

        options.mode(0o600);
    }
    options.open(path)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::fs;

    use tempfile::tempdir;

    use super::{
        CliConfig, CliPaths, ColorPreference, canonical_server_url, resolve_server_url, server_key,
    };
    use crate::error::{CliError, ExitStatus};

    fn usage(error: &CliError) -> bool {
        matches!(error, CliError::Usage(_)) && error.exit_status() == ExitStatus::Usage
    }

    #[test]
    fn server_url_precedence_prefers_flag_then_env_then_config() {
        let config = CliConfig {
            server: Some("https://config.example".to_owned()),
            color: ColorPreference::Auto,
        };

        let resolved = resolve_server_url(
            Some("https://flag.example"),
            Some("https://env.example"),
            &config,
        )
        .unwrap();
        assert_eq!(resolved.host_str(), Some("flag.example"));

        let resolved = resolve_server_url(None, Some("https://env.example"), &config).unwrap();
        assert_eq!(resolved.host_str(), Some("env.example"));

        let resolved = resolve_server_url(None, Some(""), &config).unwrap();
        assert_eq!(resolved.host_str(), Some("config.example"));

        let resolved = resolve_server_url(None, None, &config).unwrap();
        assert_eq!(resolved.host_str(), Some("config.example"));

        let empty_config = CliConfig::default();
        let error = resolve_server_url(None, Some(""), &empty_config).unwrap_err();
        assert!(usage(&error));
        let error = resolve_server_url(None, None, &empty_config).unwrap_err();
        assert!(usage(&error));
    }

    #[test]
    fn insecure_url_from_any_source_is_usage_error() {
        let bad_urls = [
            "http://example.com",
            "http://localhost.example.com",
            "https://user:pw@host",
            "https://host?q=1",
            "https://host#f",
        ];

        for raw in bad_urls {
            assert!(usage(
                &resolve_server_url(Some(raw), None, &CliConfig::default()).unwrap_err()
            ));
            assert!(usage(
                &resolve_server_url(None, Some(raw), &CliConfig::default()).unwrap_err()
            ));

            let config = CliConfig {
                server: Some(raw.to_owned()),
                color: ColorPreference::Auto,
            };
            assert!(usage(&resolve_server_url(None, None, &config).unwrap_err()));
            assert!(usage(&canonical_server_url(raw).unwrap_err()));
        }
    }

    #[test]
    fn canonical_url_and_key_match_across_slash_and_case_variants() {
        let upper = canonical_server_url("https://AXONGW.LOCAL:44410/").unwrap();
        let lower = canonical_server_url("https://axongw.local:44410").unwrap();
        assert_eq!(server_key(&upper), server_key(&lower));
        assert_eq!(server_key(&upper).len(), 64);
        assert!(
            server_key(&upper)
                .chars()
                .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
        );

        let without = canonical_server_url("https://host/axon").unwrap();
        let with = canonical_server_url("https://host/axon/").unwrap();
        assert_eq!(server_key(&without), server_key(&with));

        let first = canonical_server_url("https://host:44410").unwrap();
        let second = canonical_server_url("https://host:44411").unwrap();
        assert_ne!(server_key(&first), server_key(&second));
    }

    #[test]
    fn config_round_trip_preserves_comments_and_color_preference() {
        let dir = tempdir().unwrap();
        let paths = CliPaths::with_root(dir.path().to_path_buf());
        fs::write(
            paths.config_file(),
            "# my comment\n[output]\ncolor = \"never\"\n",
        )
        .unwrap();

        CliConfig::save_server(&paths, "https://axongw.local:44410").unwrap();

        let text = fs::read_to_string(paths.config_file()).unwrap();
        assert!(text.contains("# my comment"), "{text}");
        let loaded = CliConfig::load(&paths).unwrap();
        assert_eq!(loaded.server.as_deref(), Some("https://axongw.local:44410"));
        assert_eq!(loaded.color, ColorPreference::Never);
    }

    #[test]
    fn missing_config_file_returns_default() {
        let dir = tempdir().unwrap();
        let paths = CliPaths::with_root(dir.path().to_path_buf());
        assert_eq!(CliConfig::load(&paths).unwrap(), CliConfig::default());
    }

    #[test]
    fn invalid_color_value_is_usage_error() {
        let dir = tempdir().unwrap();
        let paths = CliPaths::with_root(dir.path().to_path_buf());
        fs::write(paths.config_file(), "[output]\ncolor = \"rainbow\"\n").unwrap();
        assert!(usage(&CliConfig::load(&paths).unwrap_err()));

        fs::write(paths.config_file(), "server = [").unwrap();
        assert!(usage(&CliConfig::load(&paths).unwrap_err()));
    }

    #[test]
    fn output_may_be_an_inline_table_or_a_dotted_key() {
        let dir = tempdir().unwrap();
        let paths = CliPaths::with_root(dir.path().to_path_buf());
        for text in [
            "output = { color = \"never\" }\n",
            "output.color = \"never\"\n",
        ] {
            fs::write(paths.config_file(), text).unwrap();
            assert_eq!(
                CliConfig::load(&paths).unwrap().color,
                ColorPreference::Never,
                "{text}"
            );
        }

        fs::write(paths.config_file(), "output = \"never\"\n").unwrap();
        assert!(usage(&CliConfig::load(&paths).unwrap_err()));
    }

    #[tokio::test]
    async fn async_config_load_and_save_match_the_sync_forms() {
        let dir = tempdir().unwrap();
        let paths = CliPaths::with_root(dir.path().to_path_buf());
        CliConfig::save_server_async(&paths, "https://axongw.local:44410")
            .await
            .unwrap();
        let loaded = CliConfig::load_async(&paths).await.unwrap();
        assert_eq!(loaded.server.as_deref(), Some("https://axongw.local:44410"));
    }

    #[test]
    fn config_root_follows_the_platform_variable() {
        let paths = CliPaths::from_env().unwrap();
        assert_eq!(paths.root().file_name(), Some(OsStr::new("axon")));
        assert_eq!(paths.config_file(), paths.root().join("config.toml"));
        assert_eq!(
            paths.lock_file("abc"),
            paths.root().join("locks").join("abc.lock")
        );
        assert_eq!(
            paths.insecure_session_file("abc"),
            paths.root().join("sessions").join("abc.json")
        );
        #[cfg(target_os = "macos")]
        assert!(
            paths
                .root()
                .to_string_lossy()
                .contains("Library/Application Support"),
            "{}",
            paths.root().display()
        );
    }
}
