//! Authenticates to the development Zitadel with its machine key, creates the project, OIDC
//! applications and member user the Axon clients sign in with, and brands its login, idempotently.

mod branding;

use std::fmt;
use std::fs;
use std::path::Path;

use anyhow::{Context as _, Result, anyhow, bail};
use axon_auth::keys::pkcs1_from_pkcs8;
use axon_http::header::CONTENT_TYPE;
use axon_http::{
    HttpClient, Method, Response, StatusCode, Url, error_for_status, read_json, read_text,
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use secrecy::{ExposeSecret as _, SecretString};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use time::OffsetDateTime;

pub(crate) use branding::Branding;

/// The machine key Zitadel's first-instance setup wrote, with the private key redacted in `Debug`.
pub(crate) struct MachineKey {
    user_id: String,
    key_id: String,
    key: SecretString,
}

impl fmt::Debug for MachineKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MachineKey")
            .field("user_id", &self.user_id)
            .field("key_id", &self.key_id)
            .field("key", &"[REDACTED]")
            .finish()
    }
}

impl MachineKey {
    pub(crate) fn read(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path)
            .with_context(|| format!("cannot read the machine key at {}", path.display()))?;
        let file: MachineKeyFile = serde_json::from_str(&text)
            .context("the machine key file is not the JSON Zitadel writes")?;
        Ok(Self {
            user_id: file.user_id,
            key_id: file.key_id,
            key: file.key,
        })
    }
}

#[derive(Deserialize)]
struct MachineKeyFile {
    #[serde(rename = "userId")]
    user_id: String,
    #[serde(rename = "keyId")]
    key_id: String,
    #[serde(deserialize_with = "deserialize_secret")]
    key: SecretString,
}

fn deserialize_secret<'de, D>(deserializer: D) -> Result<SecretString, D::Error>
where
    D: Deserializer<'de>,
{
    String::deserialize(deserializer).map(SecretString::from)
}

/// Signs the RS256 JWT profile assertion Zitadel's JWT-bearer grant expects.
pub(crate) fn sign_jwt_assertion(
    key: &MachineKey,
    issuer: &Url,
    now: OffsetDateTime,
) -> Result<SecretString> {
    let encoding = pem_to_encoding_key(&key.key)?;
    let audience = normalized_issuer(issuer);
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some(key.key_id.clone());
    let issued_at = now.unix_timestamp();
    let expires_at = issued_at
        .checked_add(300)
        .ok_or_else(|| anyhow!("the assertion expiry does not fit a timestamp"))?;
    let claims = AssertionClaims {
        iss: &key.user_id,
        sub: &key.user_id,
        aud: &audience,
        iat: issued_at,
        exp: expires_at,
    };
    let token = jsonwebtoken::encode(&header, &claims, &encoding)
        .context("cannot sign the machine key assertion")?;
    Ok(SecretString::from(token))
}

#[derive(Serialize)]
struct AssertionClaims<'a> {
    iss: &'a str,
    sub: &'a str,
    aud: &'a str,
    iat: i64,
    exp: i64,
}

fn pem_to_encoding_key(pem: &SecretString) -> Result<EncodingKey> {
    let text = pem.expose_secret();
    let mut label = None;
    let mut body = String::new();
    let mut in_body = false;
    let mut ended = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if !in_body
            && let Some(rest) = line.strip_prefix("-----BEGIN ")
            && let Some(name) = rest.strip_suffix("-----")
        {
            label = Some(name.to_owned());
            in_body = true;
            continue;
        }
        if in_body
            && let Some(rest) = line.strip_prefix("-----END ")
            && let Some(name) = rest.strip_suffix("-----")
        {
            if label.as_deref() != Some(name) {
                bail!("the private key PEM end line does not match its begin line");
            }
            ended = true;
            break;
        }
        if in_body {
            body.push_str(line);
        }
    }
    let label = label.ok_or_else(|| anyhow!("the private key is not a PEM block"))?;
    if !ended {
        bail!("the private key PEM has no end line");
    }
    match label.as_str() {
        "RSA PRIVATE KEY" => {
            let der = decode_pem_body(&body)?;
            Ok(EncodingKey::from_rsa_der(&der))
        }
        "PRIVATE KEY" => {
            let der = decode_pem_body(&body)?;
            let pkcs1 = pkcs1_from_pkcs8(&der)
                .map_err(|_| anyhow!("the private key is not a PKCS#8 RSA key"))?;
            Ok(EncodingKey::from_rsa_der(pkcs1))
        }
        other => bail!("unsupported PEM label '{other}'"),
    }
}

fn decode_pem_body(body: &str) -> Result<Vec<u8>> {
    STANDARD
        .decode(body.as_bytes())
        .map_err(|_| anyhow!("the private key PEM body is not valid base64"))
}

fn normalized_issuer(issuer: &Url) -> String {
    issuer.as_str().trim_end_matches('/').to_owned()
}

fn endpoint(base: &Url, path: &str) -> Result<Url> {
    let root = base.as_str().trim_end_matches('/');
    Url::parse(&format!("{root}/{}", path.trim_start_matches('/')))
        .context("cannot build a Zitadel API URL")
}

/// Whether a 400 answer only says, with `marker`, that an update changes nothing.
async fn is_unchanged(response: Response, marker: &str) -> bool {
    let text = read_text(response).await.unwrap_or_default();
    serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|body| body["message"].as_str().map(str::to_owned))
        .is_some_and(|message| message.contains(marker))
}

/// A Zitadel API client authenticated with the machine-user access token. `Debug` never prints the
/// bearer token.
pub(crate) struct ZitadelClient {
    http: HttpClient,
    base_url: Url,
    token: SecretString,
}

impl fmt::Debug for ZitadelClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ZitadelClient")
            .field("http", &self.http)
            .field("base_url", &self.base_url.as_str())
            .field("token", &"[REDACTED]")
            .finish()
    }
}

impl ZitadelClient {
    pub(crate) async fn authenticate(
        http: HttpClient,
        issuer: &Url,
        key: &MachineKey,
        now: OffsetDateTime,
    ) -> Result<Self> {
        let assertion = sign_jwt_assertion(key, issuer, now)?;
        let body = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer")
            .append_pair("scope", "openid urn:zitadel:iam:org:project:id:zitadel:aud")
            .append_pair("assertion", assertion.expose_secret())
            .finish();
        let token_url = endpoint(issuer, "oauth/v2/token")?;
        let request = http
            .request(Method::POST, token_url)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body);
        let response = http
            .send(request)
            .await
            .context("cannot reach Zitadel's token endpoint")?;
        let response =
            error_for_status(response).context("Zitadel refused the machine key assertion")?;
        let token: TokenResponse = read_json(response)
            .await
            .context("Zitadel's token response is not JSON")?;
        Ok(Self {
            http,
            base_url: issuer.clone(),
            token: token.access_token,
        })
    }

    async fn send_raw<B: Serialize>(
        &self,
        method: Method,
        path: &str,
        body: &B,
    ) -> Result<Response> {
        let url = endpoint(&self.base_url, path)?;
        let request = self
            .http
            .request(method, url)
            .bearer_auth(self.token.expose_secret())
            .json(body);
        self.http
            .send(request)
            .await
            .context("cannot reach the Zitadel API")
    }

    async fn send_json<B: Serialize, T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &B,
    ) -> Result<T> {
        let response = self.send_raw(method, path, body).await?;
        let response = error_for_status(response).context("Zitadel API answered with an error")?;
        read_json(response)
            .await
            .context("Zitadel API response is not the JSON expected")
    }

    async fn find_or_create_project(&self, name: &str) -> Result<(String, bool)> {
        let search = ProjectSearchRequest {
            queries: vec![ProjectQuery {
                name_query: NameQuery {
                    name,
                    method: "TEXT_QUERY_METHOD_EQUALS",
                },
            }],
        };
        let found: ProjectSearchResponse = self
            .send_json(Method::POST, "management/v1/projects/_search", &search)
            .await?;
        if let Some(entry) = found.result.into_iter().next() {
            return Ok((entry.id, false));
        }
        let created: CreateProjectResponse = self
            .send_json(
                Method::POST,
                "management/v1/projects",
                &CreateProjectRequest { name },
            )
            .await?;
        Ok((created.id, true))
    }

    async fn ensure_oidc_app(
        &self,
        project_id: &str,
        spec: &AppSpec<'_>,
    ) -> Result<(String, bool)> {
        let search_path = format!("management/v1/projects/{project_id}/apps/_search");
        let found: AppSearchResponse = self
            .send_json(Method::POST, &search_path, &serde_json::json!({}))
            .await?;
        if let Some(app) = found.result.into_iter().find(|app| app.name == spec.name) {
            let config = app
                .oidc_config
                .ok_or_else(|| anyhow!("Zitadel app '{}' has no OIDC configuration", spec.name))?;
            let update = AppUpdateRequest {
                redirect_uris: spec.redirect_uris,
                post_logout_redirect_uris: spec.post_logout_redirect_uris,
                response_types: spec.response_types,
                grant_types: spec.grant_types,
                app_type: spec.app_type,
                auth_method_type: spec.auth_method_type,
                dev_mode: spec.dev_mode,
                access_token_type: spec.access_token_type,
            };
            let update_path = format!(
                "management/v1/projects/{project_id}/apps/{}/oidc_config",
                app.id
            );
            let response = self.send_raw(Method::PUT, &update_path, &update).await?;
            let status = response.status();
            if status.is_success() {
                let _: serde_json::Value = read_json(response)
                    .await
                    .context("Zitadel API response is not the JSON expected")?;
            } else if status != StatusCode::BAD_REQUEST
                || !is_unchanged(response, "No changes").await
            {
                bail!(
                    "Zitadel API answered {} when updating app '{}'",
                    status.as_u16(),
                    spec.name
                );
            }
            return Ok((config.client_id, false));
        }
        let create = AppCreateRequest {
            name: spec.name,
            redirect_uris: spec.redirect_uris,
            post_logout_redirect_uris: spec.post_logout_redirect_uris,
            response_types: spec.response_types,
            grant_types: spec.grant_types,
            app_type: spec.app_type,
            auth_method_type: spec.auth_method_type,
            version: "OIDC_VERSION_1_0",
            dev_mode: spec.dev_mode,
            access_token_type: spec.access_token_type,
        };
        let create_path = format!("management/v1/projects/{project_id}/apps/oidc");
        let created: CreateAppResponse =
            self.send_json(Method::POST, &create_path, &create).await?;
        let _ = created.app_id;
        Ok((created.client_id, true))
    }

    async fn ensure_member(&self, email: &str) -> Result<bool> {
        let search = UserSearchRequest {
            queries: vec![UserQuery {
                email_query: EmailQuery {
                    email_address: email,
                    method: "TEXT_QUERY_METHOD_EQUALS",
                },
            }],
        };
        let found: UserSearchResponse = self
            .send_json(Method::POST, "management/v1/users/_search", &search)
            .await?;
        if let Some(entry) = found.result.into_iter().next() {
            let _ = entry.id;
            return Ok(false);
        }
        let import = ImportHumanUserRequest {
            user_name: email,
            profile: HumanProfile {
                first_name: "Axon",
                last_name: "Member",
                display_name: "Axon Member",
                preferred_language: "en",
            },
            email: HumanEmail {
                email,
                is_email_verified: true,
            },
            password: "AxonDevMember1!",
            password_change_required: false,
        };
        let response = self
            .send_raw(Method::POST, "management/v1/users/human/_import", &import)
            .await?;
        if response.status() == StatusCode::CONFLICT {
            return Ok(false);
        }
        let _ = error_for_status(response).context("Zitadel refused to create the member user")?;
        Ok(true)
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    #[serde(deserialize_with = "deserialize_secret")]
    access_token: SecretString,
}

#[derive(Serialize)]
struct ProjectSearchRequest<'a> {
    queries: Vec<ProjectQuery<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectQuery<'a> {
    name_query: NameQuery<'a>,
}

#[derive(Serialize)]
struct NameQuery<'a> {
    name: &'a str,
    method: &'a str,
}

#[derive(Deserialize)]
struct ProjectSearchResponse {
    #[serde(default)]
    result: Vec<ProjectEntry>,
}

#[derive(Deserialize)]
struct ProjectEntry {
    id: String,
}

#[derive(Serialize)]
struct CreateProjectRequest<'a> {
    name: &'a str,
}

#[derive(Deserialize)]
struct CreateProjectResponse {
    id: String,
}

#[derive(Deserialize)]
struct AppSearchResponse {
    #[serde(default)]
    result: Vec<AppEntry>,
}

#[derive(Deserialize)]
struct AppEntry {
    id: String,
    name: String,
    #[serde(rename = "oidcConfig")]
    oidc_config: Option<OidcConfigEntry>,
}

#[derive(Deserialize)]
struct OidcConfigEntry {
    #[serde(rename = "clientId")]
    client_id: String,
}

struct AppSpec<'a> {
    name: &'a str,
    redirect_uris: &'a [&'a str],
    post_logout_redirect_uris: &'a [&'a str],
    response_types: &'a [&'a str],
    grant_types: &'a [&'a str],
    app_type: &'a str,
    auth_method_type: &'a str,
    dev_mode: bool,
    access_token_type: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppCreateRequest<'a> {
    name: &'a str,
    redirect_uris: &'a [&'a str],
    post_logout_redirect_uris: &'a [&'a str],
    response_types: &'a [&'a str],
    grant_types: &'a [&'a str],
    app_type: &'a str,
    auth_method_type: &'a str,
    version: &'a str,
    dev_mode: bool,
    access_token_type: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppUpdateRequest<'a> {
    redirect_uris: &'a [&'a str],
    post_logout_redirect_uris: &'a [&'a str],
    response_types: &'a [&'a str],
    grant_types: &'a [&'a str],
    app_type: &'a str,
    auth_method_type: &'a str,
    dev_mode: bool,
    access_token_type: &'a str,
}

#[derive(Deserialize)]
struct CreateAppResponse {
    #[serde(rename = "appId")]
    app_id: String,
    #[serde(rename = "clientId")]
    client_id: String,
}

#[derive(Serialize)]
struct UserSearchRequest<'a> {
    queries: Vec<UserQuery<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UserQuery<'a> {
    email_query: EmailQuery<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EmailQuery<'a> {
    email_address: &'a str,
    method: &'a str,
}

#[derive(Deserialize)]
struct UserSearchResponse {
    #[serde(default)]
    result: Vec<UserEntry>,
}

#[derive(Deserialize)]
struct UserEntry {
    id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ImportHumanUserRequest<'a> {
    user_name: &'a str,
    profile: HumanProfile<'a>,
    email: HumanEmail<'a>,
    password: &'a str,
    password_change_required: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HumanProfile<'a> {
    first_name: &'a str,
    last_name: &'a str,
    display_name: &'a str,
    preferred_language: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HumanEmail<'a> {
    email: &'a str,
    is_email_verified: bool,
}

/// Which resources the run created rather than found.
#[expect(
    clippy::struct_excessive_bools,
    reason = "the six resources the bootstrap creates, reported one flag each"
)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CreatedFlags {
    pub(crate) project: bool,
    pub(crate) web: bool,
    pub(crate) app: bool,
    pub(crate) cli: bool,
    pub(crate) member: bool,
    pub(crate) branding: bool,
}

/// The ids and issuer `local.toml` needs. It holds no secrets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BootstrapResult {
    pub(crate) issuer: String,
    pub(crate) project_id: String,
    pub(crate) web_client_id: String,
    pub(crate) app_client_id: String,
    pub(crate) cli_client_id: String,
    pub(crate) created_flags: CreatedFlags,
}

fn web_app_spec() -> AppSpec<'static> {
    AppSpec {
        name: "axon-web",
        redirect_uris: &[
            "https://axongw.local:44415/auth/callback",
            "https://axongw.local:44410/docs/oauth2-redirect.html",
        ],
        post_logout_redirect_uris: &["https://axongw.local:44415"],
        response_types: &["OIDC_RESPONSE_TYPE_CODE"],
        grant_types: &[
            "OIDC_GRANT_TYPE_AUTHORIZATION_CODE",
            "OIDC_GRANT_TYPE_REFRESH_TOKEN",
        ],
        app_type: "OIDC_APP_TYPE_USER_AGENT",
        auth_method_type: "OIDC_AUTH_METHOD_TYPE_NONE",
        dev_mode: false,
        access_token_type: "OIDC_TOKEN_TYPE_JWT",
    }
}

fn app_app_spec() -> AppSpec<'static> {
    AppSpec {
        name: "axon-app",
        redirect_uris: &[
            "io.github.asm2025.axon.dev:/auth/callback",
            "http://127.0.0.1/auth/callback",
        ],
        post_logout_redirect_uris: &[
            "io.github.asm2025.axon.dev:/auth/logout",
            "http://127.0.0.1/auth/logout",
        ],
        response_types: &["OIDC_RESPONSE_TYPE_CODE"],
        grant_types: &[
            "OIDC_GRANT_TYPE_AUTHORIZATION_CODE",
            "OIDC_GRANT_TYPE_REFRESH_TOKEN",
        ],
        app_type: "OIDC_APP_TYPE_NATIVE",
        auth_method_type: "OIDC_AUTH_METHOD_TYPE_NONE",
        dev_mode: true,
        access_token_type: "OIDC_TOKEN_TYPE_JWT",
    }
}

fn cli_app_spec() -> AppSpec<'static> {
    AppSpec {
        name: "axon-cli",
        redirect_uris: &[],
        post_logout_redirect_uris: &[],
        response_types: &["OIDC_RESPONSE_TYPE_CODE"],
        grant_types: &[
            "OIDC_GRANT_TYPE_DEVICE_CODE",
            "OIDC_GRANT_TYPE_REFRESH_TOKEN",
        ],
        app_type: "OIDC_APP_TYPE_NATIVE",
        auth_method_type: "OIDC_AUTH_METHOD_TYPE_NONE",
        dev_mode: false,
        access_token_type: "OIDC_TOKEN_TYPE_JWT",
    }
}

/// Runs the whole bootstrap against `issuer` with `key` at `now`.
pub(crate) async fn run_bootstrap(
    http: &HttpClient,
    issuer: &Url,
    key: &MachineKey,
    now: OffsetDateTime,
    branding: &Branding,
) -> Result<BootstrapResult> {
    let client = ZitadelClient::authenticate(http.clone(), issuer, key, now).await?;
    let (project_id, project) = client.find_or_create_project("axon").await?;
    let (web_client_id, web) = client.ensure_oidc_app(&project_id, &web_app_spec()).await?;
    let (app_client_id, app) = client.ensure_oidc_app(&project_id, &app_app_spec()).await?;
    let (cli_client_id, cli) = client.ensure_oidc_app(&project_id, &cli_app_spec()).await?;
    let member = client.ensure_member("member@axongw.dev").await?;
    let branding = client.apply_branding(branding).await?;
    Ok(BootstrapResult {
        issuer: normalized_issuer(issuer),
        project_id,
        web_client_id,
        app_client_id,
        cli_client_id,
        created_flags: CreatedFlags {
            project,
            web,
            app,
            cli,
            member,
            branding,
        },
    })
}

#[cfg(test)]
mod tests;
