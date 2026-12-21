//! Updates `backend/config/local.toml` without disturbing what the developer wrote around the keys
//! `zitadel-bootstrap` owns.

use std::fs;
use std::path::Path;

use anyhow::{Context as _, Result, anyhow};
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, TableLike, Value};

use crate::zitadel::BootstrapResult;

/// The name the error uses for the file, whatever path the caller chose.
const LOCAL_TOML: &str = "backend/config/local.toml";
const ADMIN_EMAIL: &str = "admin@axon.local";

/// Step 0 of the I4 plan found that Zitadel v4.22.1 already puts the project id in the access
/// token's `aud` without the project-audience scope, so no `scopes` key is written.
const WRITE_SCOPES: bool = false;

/// Reads `path` when it exists and checks that it parses, so an unreadable file is reported before
/// any Zitadel call. A missing file is `None`.
///
/// # Errors
///
/// Returns an error naming [`LOCAL_TOML`] when the file is not valid TOML, and the read error when
/// the file exists but cannot be read.
pub(crate) fn read_local_toml(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => {
            parse_document(&text)?;
            Ok(Some(text))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("cannot read {}", path.display())),
    }
}

/// Renders `local.toml` from `existing`, setting only the keys `result` owns.
///
/// # Errors
///
/// Returns an error naming [`LOCAL_TOML`] when `existing` is not valid TOML or one of its tables
/// has the wrong shape.
pub(crate) fn render_local_toml(
    existing: Option<&str>,
    result: &BootstrapResult,
) -> Result<String> {
    let mut doc = match existing {
        Some(text) => parse_document(text)?,
        None => DocumentMut::new(),
    };
    let (auth, auth_inline) = ensure_table(&mut doc, "auth", true)?;
    {
        let (oidc, _) = ensure_subtable(auth, auth_inline, "oidc")?;
        set_string(oidc, "issuer", &result.issuer);
        set_string_array(oidc, "audiences", &[result.project_id.as_str()]);
        set_string(oidc, "web_client_id", &result.web_client_id);
        set_string(oidc, "app_client_id", &result.app_client_id);
        set_string(oidc, "cli_client_id", &result.cli_client_id);
        if WRITE_SCOPES {
            let audience_scope =
                format!("urn:zitadel:iam:org:project:id:{}:aud", result.project_id);
            let scopes = [
                "openid",
                "profile",
                "email",
                "offline_access",
                audience_scope.as_str(),
            ];
            set_string_array(oidc, "scopes", &scopes);
        }
    }
    let has_bootstrap = auth.contains_key("bootstrap");
    if !has_bootstrap {
        if auth_inline {
            let mut bootstrap = InlineTable::new();
            set_string(&mut bootstrap, "admin_email", ADMIN_EMAIL);
            auth.insert("bootstrap", Item::Value(Value::InlineTable(bootstrap)));
        } else {
            let mut bootstrap = Table::new();
            set_string(&mut bootstrap, "admin_email", ADMIN_EMAIL);
            auth.insert("bootstrap", Item::Table(bootstrap));
        }
    }
    let mut text = doc.to_string();
    text = text.replace("\r\n", "\n").replace('\r', "\n");
    while text.ends_with('\n') {
        text.pop();
    }
    text.push('\n');
    Ok(text)
}

/// Writes the rendered document to `path`.
///
/// # Errors
///
/// Returns the errors of [`render_local_toml`], and the write error when the file cannot be
/// written.
pub(crate) fn write_local_toml(
    path: &Path,
    existing: Option<&str>,
    result: &BootstrapResult,
) -> Result<()> {
    let rendered = render_local_toml(existing, result)?;
    fs::write(path, rendered).with_context(|| format!("cannot write {}", path.display()))
}

/// Reads, checks and updates `path` in one step. Used where a caller does not need the existing
/// text before the HTTP work; an unparsable file is left exactly as it was.
///
/// # Errors
///
/// Returns the errors of [`read_local_toml`] and [`write_local_toml`].
#[cfg(test)]
pub(crate) fn update_local_toml_file(path: &Path, result: &BootstrapResult) -> Result<()> {
    let existing = read_local_toml(path)?;
    write_local_toml(path, existing.as_deref(), result)
}

fn parse_document(text: &str) -> Result<DocumentMut> {
    text.parse::<DocumentMut>()
        .map_err(|_| anyhow!("{LOCAL_TOML} is not valid TOML"))
}

fn ensure_table<'a>(
    doc: &'a mut DocumentMut,
    key: &str,
    implicit: bool,
) -> Result<(&'a mut dyn TableLike, bool)> {
    if !doc.as_table().contains_key(key) {
        let mut table = Table::new();
        table.set_implicit(implicit);
        doc.as_table_mut().insert(key, Item::Table(table));
    }
    let item = doc
        .get_mut(key)
        .ok_or_else(|| anyhow!("{LOCAL_TOML} has a non-table '{key}' entry"))?;
    match item {
        Item::Table(table) => Ok((table, false)),
        Item::Value(Value::InlineTable(table)) => Ok((table, true)),
        _ => Err(anyhow!("{LOCAL_TOML} has a non-table '{key}' entry")),
    }
}

fn ensure_subtable<'a>(
    parent: &'a mut dyn TableLike,
    parent_inline: bool,
    key: &str,
) -> Result<(&'a mut dyn TableLike, bool)> {
    if !parent.contains_key(key) {
        let item = if parent_inline {
            Item::Value(Value::InlineTable(InlineTable::new()))
        } else {
            Item::Table(Table::new())
        };
        parent.insert(key, item);
    }
    let item = parent
        .get_mut(key)
        .ok_or_else(|| anyhow!("{LOCAL_TOML} has a non-table '{key}' entry"))?;
    match item {
        Item::Table(table) => Ok((table, false)),
        Item::Value(Value::InlineTable(table)) => Ok((table, true)),
        _ => Err(anyhow!("{LOCAL_TOML} has a non-table '{key}' entry")),
    }
}

fn with_old_decor(table: &dyn TableLike, key: &str, mut new: Value) -> Value {
    if let Some(old) = table.get(key).and_then(Item::as_value) {
        *new.decor_mut() = old.decor().clone();
    }
    new
}

fn set_string(table: &mut dyn TableLike, key: &str, text: &str) {
    let value = with_old_decor(table, key, Value::from(text));
    table.insert(key, Item::Value(value));
}

fn set_string_array(table: &mut dyn TableLike, key: &str, values: &[&str]) {
    let mut array = Array::new();
    for value in values {
        array.push(Value::from(*value));
    }
    let value = with_old_decor(table, key, Value::Array(array));
    table.insert(key, Item::Value(value));
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axon_config::BuildProfile;
    use tempfile::TempDir;
    use toml_edit::DocumentMut;
    use url::Url;

    use super::*;
    use crate::zitadel::CreatedFlags;

    fn result() -> BootstrapResult {
        BootstrapResult {
            issuer: "https://axon.local:44400".to_owned(),
            project_id: "p1".to_owned(),
            web_client_id: "web1".to_owned(),
            app_client_id: "app1".to_owned(),
            cli_client_id: "cli1".to_owned(),
            created_flags: CreatedFlags::default(),
        }
    }

    fn parse(text: &str) -> DocumentMut {
        text.parse().unwrap()
    }

    #[test]
    fn writes_fresh_file_with_oidc_and_bootstrap() {
        let out = render_local_toml(None, &result()).unwrap();
        assert!(!out.contains('\r'));
        assert!(out.ends_with('\n'));
        assert!(!out.ends_with("\n\n"));
        let doc = parse(&out);
        let oidc = &doc["auth"]["oidc"];
        assert_eq!(oidc["issuer"].as_str(), Some("https://axon.local:44400"));
        let audiences: Vec<&str> = oidc["audiences"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect();
        assert_eq!(audiences, ["p1"]);
        assert_eq!(oidc["web_client_id"].as_str(), Some("web1"));
        assert_eq!(oidc["app_client_id"].as_str(), Some("app1"));
        assert_eq!(oidc["cli_client_id"].as_str(), Some("cli1"));
        assert!(oidc.get("scopes").is_none());
        assert_eq!(
            doc["auth"]["bootstrap"]["admin_email"].as_str(),
            Some("admin@axon.local")
        );
    }

    #[test]
    fn rerun_preserves_custom_bootstrap_admin_subject() {
        let existing = "[auth.bootstrap]\nadmin_subject = \"sub-123\"\n\n[auth.oidc]\nissuer = \"https://old\"\n";
        let out = render_local_toml(Some(existing), &result()).unwrap();
        let doc = parse(&out);
        assert_eq!(
            doc["auth"]["bootstrap"]["admin_subject"].as_str(),
            Some("sub-123")
        );
        assert!(doc["auth"]["bootstrap"].get("admin_email").is_none());
        assert_eq!(
            doc["auth"]["oidc"]["issuer"].as_str(),
            Some("https://axon.local:44400")
        );
        assert_eq!(doc["auth"]["oidc"]["web_client_id"].as_str(), Some("web1"));
        assert_eq!(doc["auth"]["oidc"]["app_client_id"].as_str(), Some("app1"));
        assert_eq!(doc["auth"]["oidc"]["cli_client_id"].as_str(), Some("cli1"));
    }

    #[test]
    fn rerun_preserves_empty_bootstrap_table_and_unrelated_sections() {
        let existing = "[auth.bootstrap]\n\n[log]\nlevel = \"trace\"\n";
        let out = render_local_toml(Some(existing), &result()).unwrap();
        assert!(out.contains("[auth.bootstrap]"));
        let doc = parse(&out);
        assert!(doc["auth"]["bootstrap"].get("admin_email").is_none());
        assert_eq!(doc["log"]["level"].as_str(), Some("trace"));
        assert_eq!(
            doc["auth"]["oidc"]["issuer"].as_str(),
            Some("https://axon.local:44400")
        );
    }

    #[test]
    fn rerun_keeps_other_oidc_keys_and_comments() {
        let existing = "\
# keep this comment
[auth.oidc]
issuer = \"https://old\"
userinfo = \"always\"
leeway = \"90s\" # keep inline comment

[auth.oidc.claims]
email = \"mail\"
";
        let out = render_local_toml(Some(existing), &result()).unwrap();
        assert!(out.contains("# keep this comment"), "{out}");
        assert!(out.contains("# keep inline comment"), "{out}");
        let doc = parse(&out);
        assert_eq!(doc["auth"]["oidc"]["userinfo"].as_str(), Some("always"));
        assert_eq!(doc["auth"]["oidc"]["leeway"].as_str(), Some("90s"));
        assert_eq!(
            doc["auth"]["oidc"]["claims"]["email"].as_str(),
            Some("mail")
        );
        assert_eq!(
            doc["auth"]["oidc"]["issuer"].as_str(),
            Some("https://axon.local:44400")
        );
        assert_eq!(
            doc["auth"]["oidc"]["audiences"].as_array().unwrap().len(),
            1
        );
    }

    #[test]
    fn bootstrap_detected_in_every_spelling() {
        let cases = [
            "[ auth . bootstrap ]\n",
            "[auth.\"bootstrap\"]\n",
            "[auth]\nbootstrap.admin_subject = \"x\"\n",
        ];
        for existing in cases {
            let out = render_local_toml(Some(existing), &result()).unwrap();
            assert!(!out.contains("admin_email"), "{existing:?} -> {out}");
            if existing.contains("admin_subject") {
                assert!(out.contains("admin_subject = \"x\""), "{out}");
            }
        }
    }

    #[test]
    fn inline_tables_are_preserved() {
        let existing = "auth = { oidc = { issuer = \"https://old\", leeway = \"90s\" }, bootstrap = { admin_subject = \"sub-1\" } }\n";
        let out = render_local_toml(Some(existing), &result()).unwrap();
        let doc = parse(&out);
        assert_eq!(
            doc["auth"]["bootstrap"]["admin_subject"].as_str(),
            Some("sub-1")
        );
        assert!(doc["auth"]["bootstrap"].get("admin_email").is_none());
        assert_eq!(
            doc["auth"]["oidc"]["issuer"].as_str(),
            Some("https://axon.local:44400")
        );
        assert_eq!(doc["auth"]["oidc"]["leeway"].as_str(), Some("90s"));
        assert_eq!(doc["auth"]["oidc"]["web_client_id"].as_str(), Some("web1"));

        let existing = "[auth]\noidc = { issuer = \"https://old\" }\nbootstrap = { admin_subject = \"sub-2\" }\n";
        let out = render_local_toml(Some(existing), &result()).unwrap();
        let doc = parse(&out);
        assert_eq!(
            doc["auth"]["bootstrap"]["admin_subject"].as_str(),
            Some("sub-2")
        );
        assert_eq!(
            doc["auth"]["oidc"]["issuer"].as_str(),
            Some("https://axon.local:44400")
        );

        let existing = "auth = { oidc = { issuer = \"https://old\" } }\n";
        let out = render_local_toml(Some(existing), &result()).unwrap();
        let doc = parse(&out);
        assert_eq!(
            doc["auth"]["bootstrap"]["admin_email"].as_str(),
            Some("admin@axon.local")
        );
        assert_eq!(
            doc["auth"]["oidc"]["issuer"].as_str(),
            Some("https://axon.local:44400")
        );
    }

    #[test]
    fn unparsable_local_toml_is_an_error() {
        let error = render_local_toml(Some("[auth.oidc"), &result()).unwrap_err();
        assert!(
            format!("{error:#}").contains("backend/config/local.toml"),
            "{error:#}"
        );
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("local.toml");
        fs::write(&path, "[auth.oidc").unwrap();
        let before = fs::read(&path).unwrap();
        let error = update_local_toml_file(&path, &result()).unwrap_err();
        assert!(
            format!("{error:#}").contains("backend/config/local.toml"),
            "{error:#}"
        );
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn generated_local_toml_validates_with_axon_config() {
        let root = TempDir::new().unwrap();
        let config = root.path().join("backend/config");
        fs::create_dir_all(&config).unwrap();
        let committed = Path::new(env!("CARGO_MANIFEST_DIR")).join("../config");
        for name in ["default.toml", "development.toml"] {
            fs::copy(committed.join(name), config.join(name)).unwrap();
        }
        let certs = root.path().join("docker/shared/nginx/certs");
        fs::create_dir_all(&certs).unwrap();
        for name in ["axon.local.crt", "axon.local.key", "axon-dev-ca.crt"] {
            fs::write(certs.join(name), "dummy").unwrap();
        }
        let local = config.join("local.toml");
        let rendered = render_local_toml(None, &result()).unwrap();
        fs::write(&local, rendered).unwrap();

        let mut vars = BTreeMap::new();
        for (name, value) in [
            ("AXON_ENV", "development"),
            ("AXON__DATABASE__USERNAME", "axon"),
            ("AXON__DATABASE__PASSWORD", "test-password"),
            (
                "AXON__CRYPTO__KEYS",
                "v1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
            ),
        ] {
            vars.insert(name.to_owned(), value.to_owned());
        }
        vars.insert(
            "AXON_CONFIG_DIR".to_owned(),
            config.to_str().unwrap().to_owned(),
        );

        let loaded = axon_config::load(&vars, BuildProfile::Debug).unwrap();
        let settings = loaded.settings;
        assert_eq!(
            settings.auth.oidc.issuer.as_ref().map(Url::as_str),
            Some("https://axon.local:44400/")
        );
        assert_eq!(settings.auth.oidc.audiences, ["p1"]);
        assert_eq!(settings.auth.oidc.web_client_id.as_deref(), Some("web1"));
        assert_eq!(settings.auth.oidc.app_client_id.as_deref(), Some("app1"));
        assert_eq!(settings.auth.oidc.cli_client_id.as_deref(), Some("cli1"));
        assert_eq!(
            settings.auth.oidc.scopes,
            ["openid", "profile", "email", "offline_access"]
        );
        assert_eq!(
            settings.auth.bootstrap.admin_email.as_deref(),
            Some("admin@axon.local")
        );
    }
}
