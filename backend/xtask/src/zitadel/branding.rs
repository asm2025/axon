//! Applies the design system's colors, logos and font to the default organization's Zitadel login.
//!
//! Zitadel uses the same policy for its console and emails, and has no setting that separates them.

use std::fs;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use axon_http::header::CONTENT_TYPE;
use axon_http::{Method, Response, StatusCode, error_for_status};
use secrecy::ExposeSecret as _;
use serde::Serialize;

use super::{ZitadelClient, endpoint, is_unchanged};
use crate::tokens::schema;

const DESIGN_SYSTEM: &str = "docs/design/system";
const POLICY_PATH: &str = "management/v1/policies/label";
const ASSET_PATH: &str = "assets/v1/org/policy/label";
const BOUNDARY: &str = "axon-xtask-branding-4f1c9a7e52d8";
const REFUSED: &str = "Zitadel refused the login branding";

/// Each asset's name in Zitadel's upload path, its file in the design system and its media type.
const ASSETS: [(&str, &str, &str); 3] = [
    (
        "logo",
        "assets/Logos/axon-lockup-on-light.svg",
        "image/svg+xml",
    ),
    (
        "logo/dark",
        "assets/Logos/axon-lockup-on-dark.svg",
        "image/svg+xml",
    ),
    ("font", "fonts/Onest-Variable.woff2", "font/woff2"),
];

/// The label policy and the multipart uploads that brand the login, read from the design system.
pub(crate) struct Branding {
    pub(super) policy: LabelPolicy,
    uploads: Vec<Upload>,
}

struct Upload {
    asset: &'static str,
    body: Vec<u8>,
}

/// Zitadel's label policy. A field without the `Dark` suffix is the light theme's value.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LabelPolicy {
    primary_color: String,
    primary_color_dark: String,
    background_color: String,
    background_color_dark: String,
    font_color: String,
    font_color_dark: String,
    warn_color: String,
    warn_color_dark: String,
    theme_mode: &'static str,
    hide_login_name_suffix: bool,
    disable_watermark: bool,
}

impl Branding {
    pub(crate) fn load(root: &Path) -> Result<Self> {
        let tokens = schema::load(root)?;
        let accent = schema::resolve_color(&tokens, "accent")?;
        let ground = schema::resolve_color(&tokens, "ground")?;
        let ink = schema::resolve_color(&tokens, "ink")?;
        let danger = schema::resolve_color(&tokens, "danger")?;
        let policy = LabelPolicy {
            primary_color: accent.light,
            primary_color_dark: accent.dark,
            background_color: ground.light,
            background_color_dark: ground.dark,
            font_color: ink.light,
            font_color_dark: ink.dark,
            warn_color: danger.light,
            warn_color_dark: danger.dark,
            theme_mode: "THEME_MODE_AUTO",
            hide_login_name_suffix: false,
            disable_watermark: false,
        };
        let uploads = ASSETS
            .into_iter()
            .map(|(asset, file, media_type)| {
                let path = root.join(DESIGN_SYSTEM).join(file);
                let bytes =
                    fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
                let file_name = file.rsplit('/').next().unwrap_or(file);
                let body = multipart_body(file_name, media_type, &bytes)?;
                Ok(Upload { asset, body })
            })
            .collect::<Result<_>>()?;
        Ok(Self { policy, uploads })
    }
}

/// Encodes one `file` part. The workspace's `reqwest` is built without its `multipart` feature.
fn multipart_body(file_name: &str, media_type: &str, bytes: &[u8]) -> Result<Vec<u8>> {
    if bytes
        .windows(BOUNDARY.len())
        .any(|window| window == BOUNDARY.as_bytes())
    {
        bail!("{file_name} contains the multipart boundary");
    }
    let mut body = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{file_name}\"\r\nContent-Type: {media_type}\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    Ok(body)
}

fn accept(response: Response) -> Result<()> {
    error_for_status(response).context(REFUSED)?;
    Ok(())
}

impl ZitadelClient {
    /// Brands the machine user's organization and reports whether it had no policy of its own.
    ///
    /// The files are uploaded on every run, so that a changed logo or font is picked up.
    pub(super) async fn apply_branding(&self, branding: &Branding) -> Result<bool> {
        let created = self.write_label_policy(&branding.policy).await?;
        for upload in &branding.uploads {
            self.upload_asset(upload).await?;
        }
        // Until it is activated, a changed policy is only a preview.
        let activate = format!("{POLICY_PATH}/_activate");
        accept(
            self.send_raw(Method::POST, &activate, &serde_json::json!({}))
                .await?,
        )?;
        Ok(created)
    }

    async fn write_label_policy(&self, policy: &LabelPolicy) -> Result<bool> {
        let response = self.send_raw(Method::PUT, POLICY_PATH, policy).await?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            accept(self.send_raw(Method::POST, POLICY_PATH, policy).await?)?;
            return Ok(true);
        }
        if status == StatusCode::BAD_REQUEST {
            if !is_unchanged(response, "has not been changed").await {
                bail!("{REFUSED}: it answered 400 to the label policy");
            }
            return Ok(false);
        }
        accept(response)?;
        Ok(false)
    }

    async fn upload_asset(&self, upload: &Upload) -> Result<()> {
        let url = endpoint(&self.base_url, &format!("{ASSET_PATH}/{}", upload.asset))?;
        let request = self
            .http
            .request(Method::POST, url)
            .bearer_auth(self.token.expose_secret())
            .header(
                CONTENT_TYPE,
                format!("multipart/form-data; boundary={BOUNDARY}"),
            )
            .body(upload.body.clone());
        let response = self
            .http
            .send(request)
            .await
            .context("cannot reach the Zitadel API")?;
        accept(response)
    }
}
