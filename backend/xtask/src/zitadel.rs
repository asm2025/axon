//! Authenticates to the development Zitadel with its machine key and creates the project, OIDC
//! applications and member user the Axon clients sign in with, idempotently.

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
        if let Some(rest) = line.strip_prefix("-----BEGIN ")
            && let Some(name) = rest.strip_suffix("-----")
        {
            label = Some(name.to_owned());
            in_body = true;
            continue;
        }
        if line.starts_with("-----END ") {
            in_body = false;
            ended = true;
            continue;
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
            } else {
                let message = read_text(response).await.unwrap_or_default();
                let no_changes = status == StatusCode::BAD_REQUEST
                    && serde_json::from_str::<serde_json::Value>(&message)
                        .ok()
                        .and_then(|body| body["message"].as_str().map(str::to_owned))
                        .is_some_and(|text| text.contains("No changes"));
                if !no_changes {
                    bail!(
                        "Zitadel API answered {} when updating app '{}'",
                        status.as_u16(),
                        spec.name
                    );
                }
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
    reason = "the five resources the bootstrap creates, reported one flag each"
)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CreatedFlags {
    pub(crate) project: bool,
    pub(crate) web: bool,
    pub(crate) app: bool,
    pub(crate) cli: bool,
    pub(crate) member: bool,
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
            "https://axon.local:44415/auth/callback",
            "https://axon.local:44410/docs/oauth2-redirect.html",
        ],
        post_logout_redirect_uris: &["https://axon.local:44415"],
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
) -> Result<BootstrapResult> {
    let client = ZitadelClient::authenticate(http.clone(), issuer, key, now).await?;
    let (project_id, project) = client.find_or_create_project("axon").await?;
    let (web_client_id, web) = client.ensure_oidc_app(&project_id, &web_app_spec()).await?;
    let (app_client_id, app) = client.ensure_oidc_app(&project_id, &app_app_spec()).await?;
    let (cli_client_id, cli) = client.ensure_oidc_app(&project_id, &cli_app_spec()).await?;
    let member = client.ensure_member("member@axon.local").await?;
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
        },
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use aws_lc_rs::encoding::{AsDer, Pkcs8V1Der};
    use aws_lc_rs::rsa::{KeyPair, KeySize};
    use axon_http::{HttpClient, HttpOptions, RootSource};
    use jsonwebtoken::jwk::Jwk;
    use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
    use serde_json::{Value, json};
    use time::Duration;
    use wiremock::matchers::any;
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    use super::*;
    use crate::local_toml::render_local_toml;

    const ACCESS_TOKEN: &str = "test-access-token-7c3e91";

    fn wrap_pem(label: &str, der: &[u8]) -> String {
        let encoded = STANDARD.encode(der);
        let mut out = format!("-----BEGIN {label}-----\n");
        for chunk in encoded.as_bytes().chunks(64) {
            out.push_str(std::str::from_utf8(chunk).unwrap());
            out.push('\n');
        }
        out.push_str("-----END ");
        out.push_str(label);
        out.push_str("-----\n");
        out
    }

    struct TestKey {
        machine: MachineKey,
        pkcs1_der: Vec<u8>,
        pkcs1_pem: String,
        pkcs8_pem: String,
    }

    fn test_key() -> TestKey {
        let pair = KeyPair::generate(KeySize::Rsa2048).unwrap();
        let pkcs8 = AsDer::<Pkcs8V1Der>::as_der(&pair).unwrap();
        let pkcs1 = pkcs1_from_pkcs8(pkcs8.as_ref()).unwrap();
        let pkcs1_der = pkcs1.to_vec();
        let pkcs1_pem = wrap_pem("RSA PRIVATE KEY", pkcs1);
        let pkcs8_pem = wrap_pem("PRIVATE KEY", pkcs8.as_ref());
        let machine = MachineKey {
            user_id: "user-1".to_owned(),
            key_id: "key-1".to_owned(),
            key: SecretString::from(pkcs1_pem.clone()),
        };
        TestKey {
            machine,
            pkcs1_der,
            pkcs1_pem,
            pkcs8_pem,
        }
    }

    fn test_client() -> HttpClient {
        HttpClient::new(&HttpOptions::new(RootSource::Empty, "axon-xtask-test")).unwrap()
    }

    fn verify_token(token: &SecretString, pkcs1_der: &[u8], now: OffsetDateTime, audience: &str) {
        let header = decode_header(token.expose_secret()).unwrap();
        assert_eq!(header.alg, Algorithm::RS256);
        assert_eq!(header.kid.as_deref(), Some("key-1"));
        let encoding = EncodingKey::from_rsa_der(pkcs1_der);
        let jwk = Jwk::from_encoding_key(&encoding, Algorithm::RS256).unwrap();
        let decoding = DecodingKey::from_jwk(&jwk).unwrap();
        let mut validation = Validation::new(Algorithm::RS256);
        validation.validate_exp = false;
        validation.set_audience(&[audience]);
        validation.set_issuer(&["user-1"]);
        let claims: Value = decode::<Value>(token.expose_secret(), &decoding, &validation)
            .unwrap()
            .claims;
        assert_eq!(claims["iss"], "user-1");
        assert_eq!(claims["sub"], "user-1");
        assert_eq!(claims["aud"], audience);
        assert_eq!(claims["iat"], now.unix_timestamp());
        assert_eq!(claims["exp"], now.unix_timestamp() + 300);
    }

    #[test]
    fn pem_decoder_accepts_pkcs1_and_pkcs8() {
        let key = test_key();
        let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);
        let issuer = Url::parse("https://axon.local:44400").unwrap();
        let audience = "https://axon.local:44400";

        for pem in [key.pkcs1_pem.clone(), key.pkcs8_pem.clone()] {
            let machine = MachineKey {
                user_id: "user-1".to_owned(),
                key_id: "key-1".to_owned(),
                key: SecretString::from(pem.clone()),
            };
            let token = sign_jwt_assertion(&machine, &issuer, now).unwrap();
            verify_token(&token, &key.pkcs1_der, now, audience);
        }

        let secret_body = STANDARD.encode(b"secret-body-bytes");
        let machine = MachineKey {
            user_id: "user-1".to_owned(),
            key_id: "key-1".to_owned(),
            key: SecretString::from(format!(
                "-----BEGIN EC PRIVATE KEY-----\n{secret_body}\n-----END EC PRIVATE KEY-----\n"
            )),
        };
        let error = sign_jwt_assertion(&machine, &issuer, now).unwrap_err();
        let text = format!("{error:#}");
        assert!(text.contains("EC PRIVATE KEY"), "{text}");
        assert!(!text.contains(&secret_body), "{text}");
    }

    #[derive(Clone)]
    struct FakeZitadel {
        state: Arc<Mutex<FakeState>>,
    }

    struct FakeApp {
        id: String,
        project_id: String,
        name: String,
        client_id: String,
    }

    #[derive(Default)]
    struct FakeState {
        projects: Vec<(String, String)>,
        apps: Vec<FakeApp>,
        users: Vec<(String, String)>,
        next_id: u32,
        created: Vec<String>,
        updated: Vec<String>,
        token_content_type: Option<String>,
        token_form: Vec<(String, String)>,
        fail_after_token: Option<u16>,
        import_conflict: bool,
        update_no_changes: bool,
        requests: Vec<(String, Value)>,
    }

    impl FakeState {
        fn next_id(&mut self) -> String {
            self.next_id += 1;
            format!("{}", 400_000 + self.next_id)
        }
    }

    async fn fake_server() -> (Arc<Mutex<FakeState>>, MockServer) {
        let state = Arc::new(Mutex::new(FakeState::default()));
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(FakeZitadel {
                state: Arc::clone(&state),
            })
            .mount(&server)
            .await;
        (state, server)
    }

    fn is_authorized(request: &Request) -> bool {
        let expected = format!("Bearer {ACCESS_TOKEN}");
        request
            .headers
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value == expected)
    }

    fn body_of(request: &Request) -> Value {
        request.body_json::<Value>().unwrap_or(Value::Null)
    }

    impl Respond for FakeZitadel {
        #[expect(
            clippy::too_many_lines,
            reason = "one in-memory stand-in covers every route the bootstrap calls"
        )]
        fn respond(&self, request: &Request) -> ResponseTemplate {
            let mut state = self.state.lock().unwrap();
            let method = request.method.as_str();
            let path = request.url.path();
            if method == "POST" && path == "/oauth/v2/token" {
                state.token_content_type = request
                    .headers
                    .get("content-type")
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned);
                state.token_form = url::form_urlencoded::parse(&request.body)
                    .into_owned()
                    .collect();
                return ResponseTemplate::new(200).set_body_json(json!({
                    "access_token": ACCESS_TOKEN,
                    "token_type": "Bearer",
                    "expires_in": 3600,
                }));
            }
            if !is_authorized(request) {
                return ResponseTemplate::new(401).set_body_json(json!({"code": 16}));
            }
            if let Some(status) = state.fail_after_token {
                return ResponseTemplate::new(status);
            }
            let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
            match (method, segments.as_slice()) {
                ("POST", ["management", "v1", "projects", "_search"]) => {
                    let body = body_of(request);
                    state
                        .requests
                        .push(("project_search".to_owned(), body.clone()));
                    let name = body["queries"][0]["nameQuery"]["name"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned();
                    let result: Vec<Value> = state
                        .projects
                        .iter()
                        .filter(|(_, project)| *project == name)
                        .map(|(id, project)| json!({"id": id, "name": project}))
                        .collect();
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"details": {}, "result": result}))
                }
                ("POST", ["management", "v1", "projects"]) => {
                    let body = body_of(request);
                    state
                        .requests
                        .push(("project_create".to_owned(), body.clone()));
                    let name = body["name"].as_str().unwrap_or_default().to_owned();
                    if state.projects.iter().any(|(_, project)| *project == name) {
                        return ResponseTemplate::new(409).set_body_json(
                            json!({"code": 6, "message": "Project already exists"}),
                        );
                    }
                    let id = state.next_id();
                    state.projects.push((id.clone(), name.clone()));
                    state.created.push(format!("project:{name}"));
                    ResponseTemplate::new(200).set_body_json(json!({"id": id}))
                }
                (
                    "POST",
                    [
                        "management",
                        "v1",
                        "projects",
                        project_id,
                        "apps",
                        "_search",
                    ],
                ) => {
                    let result: Vec<Value> = state
                        .apps
                        .iter()
                        .filter(|app| app.project_id == *project_id)
                        .map(|app| {
                            json!({
                                "id": app.id,
                                "name": app.name,
                                "oidcConfig": {"clientId": app.client_id},
                            })
                        })
                        .collect();
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"details": {}, "result": result}))
                }
                ("POST", ["management", "v1", "projects", project_id, "apps", "oidc"]) => {
                    let body = body_of(request);
                    state.requests.push(("app_create".to_owned(), body.clone()));
                    let name = body["name"].as_str().unwrap_or_default().to_owned();
                    let id = state.next_id();
                    let client_id = format!("client-{id}");
                    state.apps.push(FakeApp {
                        id: id.clone(),
                        project_id: (*project_id).to_owned(),
                        name: name.clone(),
                        client_id: client_id.clone(),
                    });
                    state.created.push(format!("app:{name}"));
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"appId": id, "clientId": client_id}))
                }
                (
                    "PUT",
                    [
                        "management",
                        "v1",
                        "projects",
                        project_id,
                        "apps",
                        app_id,
                        "oidc_config",
                    ],
                ) => {
                    state
                        .requests
                        .push(("app_update".to_owned(), body_of(request)));
                    let found = state
                        .apps
                        .iter()
                        .find(|app| app.project_id == *project_id && app.id == *app_id)
                        .map(|app| app.name.clone());
                    if let Some(name) = found {
                        state.updated.push(format!("app:{name}"));
                        if state.update_no_changes {
                            ResponseTemplate::new(400).set_body_json(
                                json!({"code": 9, "message": "No changes (COMMAND-1m88i)"}),
                            )
                        } else {
                            ResponseTemplate::new(200).set_body_json(json!({"details": {}}))
                        }
                    } else {
                        ResponseTemplate::new(404).set_body_json(json!({"code": 5}))
                    }
                }
                ("POST", ["management", "v1", "users", "_search"]) => {
                    let body = body_of(request);
                    state
                        .requests
                        .push(("user_search".to_owned(), body.clone()));
                    let email = body["queries"][0]["emailQuery"]["emailAddress"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned();
                    let result: Vec<Value> = state
                        .users
                        .iter()
                        .filter(|(_, user)| *user == email)
                        .map(|(id, _)| json!({"id": id}))
                        .collect();
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"details": {}, "result": result}))
                }
                ("POST", ["management", "v1", "users", "human", "_import"]) => {
                    let body = body_of(request);
                    state
                        .requests
                        .push(("user_import".to_owned(), body.clone()));
                    let email = body["email"]["email"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned();
                    if state.import_conflict || state.users.iter().any(|(_, user)| *user == email) {
                        return ResponseTemplate::new(409)
                            .set_body_json(json!({"code": 6, "message": "User already exists"}));
                    }
                    let id = state.next_id();
                    state.users.push((id.clone(), email.clone()));
                    state.created.push(format!("user:{email}"));
                    ResponseTemplate::new(200).set_body_json(json!({"userId": id}))
                }
                _ => ResponseTemplate::new(404).set_body_json(json!({"code": 5})),
            }
        }
    }

    fn recorded(state: &FakeState, label: &str) -> Vec<Value> {
        state
            .requests
            .iter()
            .filter(|(name, _)| name == label)
            .map(|(_, body)| body.clone())
            .collect()
    }

    #[tokio::test]
    async fn token_request_is_form_encoded() {
        let key = test_key();
        let (state, server) = fake_server().await;
        let issuer = Url::parse(&server.uri()).unwrap();
        let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);
        let _client = ZitadelClient::authenticate(test_client(), &issuer, &key.machine, now)
            .await
            .unwrap();
        let state = state.lock().unwrap();
        assert_eq!(
            state.token_content_type.as_deref(),
            Some("application/x-www-form-urlencoded")
        );
        assert_eq!(state.token_form.len(), 3);
        let pairs: HashMap<&str, &str> = state
            .token_form
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        assert_eq!(
            pairs.get("grant_type").copied(),
            Some("urn:ietf:params:oauth:grant-type:jwt-bearer")
        );
        assert_eq!(
            pairs.get("scope").copied(),
            Some("openid urn:zitadel:iam:org:project:id:zitadel:aud")
        );
        let assertion = pairs.get("assertion").unwrap();
        assert_eq!(assertion.split('.').count(), 3);
        let claims: Value = jsonwebtoken::dangerous::insecure_decode_claims(assertion).unwrap();
        assert_eq!(claims["iss"], "user-1");
        assert_eq!(claims["aud"], server.uri());
    }

    #[tokio::test]
    async fn secrets_are_redacted_in_debug_and_errors() {
        let key = test_key();
        let secret_body = key
            .machine
            .key
            .expose_secret()
            .lines()
            .nth(1)
            .unwrap()
            .to_owned();
        let issuer = Url::parse("https://axon.local:44400").unwrap();
        let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);
        let assertion = sign_jwt_assertion(&key.machine, &issuer, now).unwrap();
        let assertion_secret = assertion.expose_secret().to_owned();

        let key_debug = format!("{:?}", key.machine);
        assert!(!key_debug.contains(&secret_body), "{key_debug}");
        assert!(!key_debug.contains("BEGIN RSA PRIVATE KEY"), "{key_debug}");
        assert!(!key_debug.contains(&assertion_secret), "{key_debug}");

        let client = ZitadelClient {
            http: test_client(),
            base_url: issuer.clone(),
            token: SecretString::from(ACCESS_TOKEN),
        };
        let client_debug = format!("{client:?}");
        assert!(!client_debug.contains(ACCESS_TOKEN), "{client_debug}");
        assert!(client_debug.contains("[REDACTED]"), "{client_debug}");

        let unauthorized = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(401))
            .mount(&unauthorized)
            .await;
        let unauthorized_issuer = Url::parse(&unauthorized.uri()).unwrap();
        let error =
            ZitadelClient::authenticate(test_client(), &unauthorized_issuer, &key.machine, now)
                .await
                .unwrap_err();
        let text = format!("{error:#}");
        assert!(!text.contains(&secret_body), "{text}");
        assert!(!text.contains(&assertion_secret), "{text}");
        assert!(!text.contains(ACCESS_TOKEN), "{text}");

        let (state, server) = fake_server().await;
        state.lock().unwrap().fail_after_token = Some(500);
        let server_issuer = Url::parse(&server.uri()).unwrap();
        let client = ZitadelClient::authenticate(test_client(), &server_issuer, &key.machine, now)
            .await
            .unwrap();
        let error = client.find_or_create_project("axon").await.unwrap_err();
        let text = format!("{error:#}");
        assert!(!text.contains(&secret_body), "{text}");
        assert!(!text.contains(&assertion_secret), "{text}");
        assert!(!text.contains(ACCESS_TOKEN), "{text}");
    }

    #[expect(
        clippy::too_many_lines,
        reason = "the end-to-end bootstrap assertions read best in one place"
    )]
    #[tokio::test]
    async fn bootstrap_creates_resources_and_is_idempotent_against_wiremock() {
        let key = test_key();
        let (state, server) = fake_server().await;
        let http = test_client();
        let issuer = Url::parse(&server.uri()).unwrap();
        let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);

        let first = run_bootstrap(&http, &issuer, &key.machine, now)
            .await
            .unwrap();
        assert_eq!(first.issuer, server.uri());
        assert_eq!(
            first.created_flags,
            CreatedFlags {
                project: true,
                web: true,
                app: true,
                cli: true,
                member: true,
            }
        );
        assert_ne!(first.project_id, "");
        assert_ne!(first.web_client_id, "");
        assert_ne!(first.app_client_id, "");
        assert_ne!(first.cli_client_id, "");
        {
            let state = state.lock().unwrap();
            assert_eq!(state.created.len(), 5);
        }

        let first_toml = render_local_toml(None, &first).unwrap();
        let edited = first_toml.replacen(
            "admin_email = \"admin@axon.local\"",
            "admin_subject = \"sub-123\"",
            1,
        );
        assert!(edited.contains("admin_subject"));

        let second = run_bootstrap(&http, &issuer, &key.machine, now)
            .await
            .unwrap();
        assert_eq!(second.issuer, first.issuer);
        assert_eq!(second.project_id, first.project_id);
        assert_eq!(second.web_client_id, first.web_client_id);
        assert_eq!(second.app_client_id, first.app_client_id);
        assert_eq!(second.cli_client_id, first.cli_client_id);
        assert_eq!(second.created_flags, CreatedFlags::default());
        {
            let state = state.lock().unwrap();
            assert_eq!(
                state.created.len(),
                5,
                "the second run must not create duplicates"
            );
            assert_eq!(state.updated.len(), 3);
            assert_eq!(state.projects.len(), 1);
            assert_eq!(state.apps.len(), 3);
            assert_eq!(state.users.len(), 1);

            let project_query = json!({
                "queries": [{
                    "nameQuery": {"name": "axon", "method": "TEXT_QUERY_METHOD_EQUALS"}
                }]
            });
            let searches = recorded(&state, "project_search");
            assert_eq!(searches.len(), 2);
            assert!(searches.iter().all(|body| body == &project_query));
            assert_eq!(
                recorded(&state, "project_create"),
                [json!({"name": "axon"})]
            );
            assert!(
                recorded(&state, "app_search")
                    .iter()
                    .all(|body| body == &json!({}))
            );
            let user_query = json!({
                "queries": [{
                    "emailQuery": {
                        "emailAddress": "member@axon.local",
                        "method": "TEXT_QUERY_METHOD_EQUALS"
                    }
                }]
            });
            let user_searches = recorded(&state, "user_search");
            assert_eq!(user_searches.len(), 2);
            assert!(user_searches.iter().all(|body| body == &user_query));

            let web_create = json!({
                "name": "axon-web",
                "redirectUris": [
                    "https://axon.local:44415/auth/callback",
                    "https://axon.local:44410/docs/oauth2-redirect.html"
                ],
                "postLogoutRedirectUris": ["https://axon.local:44415"],
                "responseTypes": ["OIDC_RESPONSE_TYPE_CODE"],
                "grantTypes": [
                    "OIDC_GRANT_TYPE_AUTHORIZATION_CODE",
                    "OIDC_GRANT_TYPE_REFRESH_TOKEN"
                ],
                "appType": "OIDC_APP_TYPE_USER_AGENT",
                "authMethodType": "OIDC_AUTH_METHOD_TYPE_NONE",
                "version": "OIDC_VERSION_1_0",
                "devMode": false,
                "accessTokenType": "OIDC_TOKEN_TYPE_JWT"
            });
            let app_create = json!({
                "name": "axon-app",
                "redirectUris": [
                    "io.github.asm2025.axon.dev:/auth/callback",
                    "http://127.0.0.1/auth/callback"
                ],
                "postLogoutRedirectUris": [
                    "io.github.asm2025.axon.dev:/auth/logout",
                    "http://127.0.0.1/auth/logout"
                ],
                "responseTypes": ["OIDC_RESPONSE_TYPE_CODE"],
                "grantTypes": [
                    "OIDC_GRANT_TYPE_AUTHORIZATION_CODE",
                    "OIDC_GRANT_TYPE_REFRESH_TOKEN"
                ],
                "appType": "OIDC_APP_TYPE_NATIVE",
                "authMethodType": "OIDC_AUTH_METHOD_TYPE_NONE",
                "version": "OIDC_VERSION_1_0",
                "devMode": true,
                "accessTokenType": "OIDC_TOKEN_TYPE_JWT"
            });
            let cli_create = json!({
                "name": "axon-cli",
                "redirectUris": [],
                "postLogoutRedirectUris": [],
                "responseTypes": ["OIDC_RESPONSE_TYPE_CODE"],
                "grantTypes": [
                    "OIDC_GRANT_TYPE_DEVICE_CODE",
                    "OIDC_GRANT_TYPE_REFRESH_TOKEN"
                ],
                "appType": "OIDC_APP_TYPE_NATIVE",
                "authMethodType": "OIDC_AUTH_METHOD_TYPE_NONE",
                "version": "OIDC_VERSION_1_0",
                "devMode": false,
                "accessTokenType": "OIDC_TOKEN_TYPE_JWT"
            });
            let creates = recorded(&state, "app_create");
            assert_eq!(creates.len(), 3);
            let by_name: HashMap<&str, &Value> = creates
                .iter()
                .filter_map(|body| {
                    body.get("name")
                        .and_then(Value::as_str)
                        .map(|name| (name, body))
                })
                .collect();
            assert_eq!(by_name.get("axon-web"), Some(&&web_create));
            assert_eq!(by_name.get("axon-app"), Some(&&app_create));
            assert_eq!(by_name.get("axon-cli"), Some(&&cli_create));

            let update_of = |create: &Value| {
                let mut update = create.clone();
                let object = update.as_object_mut().unwrap();
                object.remove("name");
                object.remove("version");
                update
            };
            let updates = recorded(&state, "app_update");
            assert_eq!(updates.len(), 3);
            for expected in [
                update_of(&web_create),
                update_of(&app_create),
                update_of(&cli_create),
            ] {
                assert!(updates.contains(&expected), "missing update {expected}");
            }
            assert_eq!(
                recorded(&state, "user_import"),
                [json!({
                    "userName": "member@axon.local",
                    "profile": {
                        "firstName": "Axon",
                        "lastName": "Member",
                        "displayName": "Axon Member",
                        "preferredLanguage": "en"
                    },
                    "email": {
                        "email": "member@axon.local",
                        "isEmailVerified": true
                    },
                    "password": "AxonDevMember1!",
                    "passwordChangeRequired": false
                })]
            );
        }

        let second_toml = render_local_toml(Some(&edited), &second).unwrap();
        assert!(
            second_toml.contains("admin_subject = \"sub-123\""),
            "{second_toml}"
        );
        assert!(!second_toml.contains("admin_email"), "{second_toml}");
        let doc: toml_edit::DocumentMut = second_toml.parse().unwrap();
        assert_eq!(
            doc["auth"]["oidc"]["issuer"].as_str(),
            Some(first.issuer.as_str())
        );
        assert_eq!(
            doc["auth"]["oidc"]["cli_client_id"].as_str(),
            Some(first.cli_client_id.as_str())
        );
    }

    #[tokio::test]
    async fn update_no_changes_is_idempotent() {
        let key = test_key();
        let (state, server) = fake_server().await;
        let http = test_client();
        let issuer = Url::parse(&server.uri()).unwrap();
        let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);
        let first = run_bootstrap(&http, &issuer, &key.machine, now)
            .await
            .unwrap();
        assert!(first.created_flags.web && first.created_flags.app && first.created_flags.cli);
        state.lock().unwrap().update_no_changes = true;
        let second = run_bootstrap(&http, &issuer, &key.machine, now)
            .await
            .unwrap();
        assert_eq!(second.created_flags, CreatedFlags::default());
        assert_eq!(second.web_client_id, first.web_client_id);
        assert_eq!(second.app_client_id, first.app_client_id);
        assert_eq!(second.cli_client_id, first.cli_client_id);
    }

    #[tokio::test]
    async fn member_create_conflict_is_idempotent() {
        let key = test_key();
        let (state, server) = fake_server().await;
        let http = test_client();
        let issuer = Url::parse(&server.uri()).unwrap();
        let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);
        let run = run_bootstrap(&http, &issuer, &key.machine, now)
            .await
            .unwrap();
        assert!(run.created_flags.member);
        {
            let mut state = state.lock().unwrap();
            state.users.clear();
            state.import_conflict = true;
        }
        let second = run_bootstrap(&http, &issuer, &key.machine, now)
            .await
            .unwrap();
        assert!(!second.created_flags.member);
    }
}
