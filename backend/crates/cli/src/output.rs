//! Design-system terminal output: ANSI colors, status glyphs, human renderers and the `--json`
//! renderers.

#![expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "the renderer signatures take &Palette as the plan's interface specifies"
)]

use std::error::Error as StdError;
use std::fmt::Write as _;

use axon_client::{ApiError, ClientError, DeviceCode, Revocation, SignOutOutcome};
use axon_core::GatewayTokenId;
use axon_core::wire::{
    AuthMode, CreatedToken, ErrorCode, Me, TeamRole, Token, UserRole, UserStatus,
};
use serde::Serialize;
use time::OffsetDateTime;

use crate::config::ColorPreference;
use crate::error::CliError;

const RESET: &str = "\x1b[0m";
const GLYPH_LIVE: &str = "◆";
const GLYPH_HEALTHY: &str = "●";
const GLYPH_DEGRADED: &str = "▲";
const GLYPH_DOWN: &str = "✕";
const GLYPH_IDLE: &str = "○";

/// How much color the terminal receives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorLevel {
    /// No ANSI escape sequences.
    None,
    /// 256-color ANSI codes, with accent as color 202.
    Ansi256,
    /// 24-bit ANSI codes, with accent as `#ff5a26`.
    Truecolor,
}

/// Resolves the color level from `NO_COLOR`, the `COLORTERM` hint, whether the stream is a
/// terminal, whether that terminal supports ANSI colors, and the configured preference.
#[must_use]
pub fn resolve_color(
    pref: ColorPreference,
    no_color: Option<&str>,
    colorterm: Option<&str>,
    is_tty: bool,
    ansi_supported: bool,
) -> ColorLevel {
    if no_color.is_some_and(|value| !value.is_empty()) {
        return ColorLevel::None;
    }
    if is_tty && !ansi_supported {
        return ColorLevel::None;
    }
    if matches!(pref, ColorPreference::Never) {
        return ColorLevel::None;
    }
    let colored = match pref {
        ColorPreference::Always => true,
        ColorPreference::Auto => is_tty,
        ColorPreference::Never => false,
    };
    if !colored {
        return ColorLevel::None;
    }
    match colorterm {
        Some(value)
            if value.eq_ignore_ascii_case("truecolor") || value.eq_ignore_ascii_case("24bit") =>
        {
            ColorLevel::Truecolor
        }
        _ => ColorLevel::Ansi256,
    }
}

/// A palette for one resolved color level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    level: ColorLevel,
}

impl Palette {
    /// A palette at `level`.
    #[must_use]
    pub const fn new(level: ColorLevel) -> Self {
        Self { level }
    }

    /// The color level of this palette.
    #[must_use]
    pub const fn level(&self) -> ColorLevel {
        self.level
    }

    fn simple(&self, code: &str, text: &str) -> String {
        if self.level == ColorLevel::None {
            text.to_owned()
        } else {
            format!("{code}{text}{RESET}")
        }
    }

    /// The accent color: truecolor `#ff5a26` or 256-color 202.
    #[must_use]
    pub fn accent(&self, text: &str) -> String {
        match self.level {
            ColorLevel::None => text.to_owned(),
            ColorLevel::Ansi256 => format!("\x1b[38;5;202m{text}{RESET}"),
            ColorLevel::Truecolor => format!("\x1b[38;2;255;90;38m{text}{RESET}"),
        }
    }

    /// Success green (ANSI 2, rendered as 32).
    #[must_use]
    pub fn success(&self, text: &str) -> String {
        self.simple("\x1b[32m", text)
    }

    /// Warning yellow (ANSI 3, rendered as 33).
    #[must_use]
    pub fn warning(&self, text: &str) -> String {
        self.simple("\x1b[33m", text)
    }

    /// Danger red (ANSI 1, rendered as 31).
    #[must_use]
    pub fn danger(&self, text: &str) -> String {
        self.simple("\x1b[31m", text)
    }

    /// Dim text for `ink-muted`.
    #[must_use]
    pub fn muted(&self, text: &str) -> String {
        self.simple("\x1b[2m", text)
    }

    /// Bold text.
    #[must_use]
    pub fn bold(&self, text: &str) -> String {
        self.simple("\x1b[1m", text)
    }

    /// `◆` plus a word in the accent color, for the live route.
    #[must_use]
    pub fn live(&self, word: &str) -> String {
        self.accent(&format!("{GLYPH_LIVE} {word}"))
    }

    /// `●` plus a word in the success color, for a healthy state.
    #[must_use]
    pub fn healthy(&self, word: &str) -> String {
        self.success(&format!("{GLYPH_HEALTHY} {word}"))
    }

    /// `▲` plus a word in the warning color, for a degraded state.
    #[must_use]
    pub fn degraded(&self, word: &str) -> String {
        self.warning(&format!("{GLYPH_DEGRADED} {word}"))
    }

    /// `✕` plus a word in the danger color, for a down or failed state.
    #[must_use]
    pub fn down(&self, word: &str) -> String {
        self.danger(&format!("{GLYPH_DOWN} {word}"))
    }

    /// `○` plus a word in dim text, for an idle, pending or disabled state.
    #[must_use]
    pub fn idle(&self, word: &str) -> String {
        self.muted(&format!("{GLYPH_IDLE} {word}"))
    }
}

/// The result of a health or readiness probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeState {
    /// The server answered 2xx.
    Ok,
    /// The server answered with a non-2xx status.
    Unavailable,
    /// No answer arrived.
    Unreachable,
}

/// Everything `axon status` reports, in human and JSON form.
#[derive(Clone, Debug, Serialize)]
pub struct StatusReport {
    /// The server URL.
    pub server: String,
    /// The `/health` result.
    pub health: ProbeState,
    /// The `/ready` result.
    pub ready: ProbeState,
    /// The server's auth mode, when known.
    pub auth_mode: Option<AuthMode>,
    /// The OIDC issuer, when the server uses OIDC.
    pub issuer: Option<String>,
    /// Whether a session is stored; `None` when the session store cannot be read.
    pub signed_in: Option<bool>,
    /// The signed-in identity, when it was read.
    pub identity: Option<Me>,
    /// Why there is no identity, such as `keyring locked` or `account disabled`.
    pub identity_note: Option<String>,
}

fn user_status_badge(status: UserStatus, palette: &Palette) -> String {
    match status {
        UserStatus::Active => palette.healthy("Active"),
        UserStatus::Pending => palette.idle("Pending"),
        UserStatus::Disabled => palette.down("Disabled"),
        UserStatus::Unknown => palette.idle("Unknown"),
    }
}

fn user_role_str(role: UserRole) -> &'static str {
    match role {
        UserRole::Admin => "admin",
        UserRole::Member => "member",
        UserRole::Unknown => "unknown",
    }
}

fn team_role_str(role: TeamRole) -> &'static str {
    match role {
        TeamRole::Owner => "owner",
        TeamRole::Member => "member",
        TeamRole::Unknown => "unknown",
    }
}

fn auth_mode_str(mode: AuthMode) -> &'static str {
    match mode {
        AuthMode::Oidc => "oidc",
        AuthMode::ApiKey => "api_key",
        AuthMode::Unknown => "unknown",
    }
}

fn probe_badge(state: ProbeState, palette: &Palette) -> String {
    match state {
        ProbeState::Ok => palette.healthy("Ok"),
        ProbeState::Unavailable => palette.degraded("Unavailable"),
        ProbeState::Unreachable => palette.down("Unreachable"),
    }
}

fn format_utc(time: OffsetDateTime) -> String {
    let utc = time.to_offset(time::UtcOffset::UTC);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02} UTC",
        utc.year(),
        u8::from(utc.month()),
        utc.day(),
        utc.hour(),
        utc.minute()
    )
}

fn format_optional_utc(time: Option<OffsetDateTime>) -> String {
    time.map_or_else(|| "Never".to_owned(), format_utc)
}

/// Renders `axon whoami`.
#[must_use]
pub fn render_whoami(me: &Me, palette: &Palette) -> String {
    let user = &me.user;
    let mut out = String::new();
    let _ = writeln!(out, "{}", palette.bold(&user.display_name));
    if let Some(email) = &user.email {
        let _ = writeln!(out, "  Email: {email}");
    }
    let _ = writeln!(out, "  Role: {}", user_role_str(user.role));
    let _ = writeln!(out, "  Status: {}", user_status_badge(user.status, palette));
    let _ = writeln!(out, "  User id: {}", user.id);
    if me.teams.is_empty() {
        out.push_str("  Teams: none\n");
    } else {
        out.push_str("  Teams:\n");
        for membership in &me.teams {
            let _ = writeln!(
                out,
                "    {} · {}",
                membership.team.name,
                team_role_str(membership.role)
            );
        }
    }
    out
}

/// Renders `axon whoami --json`.
///
/// # Errors
///
/// Returns [`CliError::Other`] when the value cannot be serialized.
pub fn render_whoami_json(me: &Me) -> Result<String, CliError> {
    to_json(me)
}

/// Renders `axon status`.
#[must_use]
pub fn render_status(report: &StatusReport, palette: &Palette) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Server: {}", report.server);
    let _ = writeln!(out, "Health: {}", probe_badge(report.health, palette));
    let _ = writeln!(out, "Ready: {}", probe_badge(report.ready, palette));
    if let Some(mode) = report.auth_mode {
        let _ = writeln!(out, "Auth mode: {}", auth_mode_str(mode));
    }
    if let Some(issuer) = &report.issuer {
        let _ = writeln!(out, "Issuer: {issuer}");
    }
    let signed_in = match report.signed_in {
        Some(true) => palette.healthy("Yes"),
        Some(false) => palette.idle("No"),
        None => palette.idle("Unknown"),
    };
    let _ = writeln!(out, "Signed in: {signed_in}");
    if let Some(me) = &report.identity {
        let _ = writeln!(
            out,
            "Identity: {} ({}, {})",
            me.user.display_name,
            user_role_str(me.user.role),
            user_status_badge(me.user.status, palette)
        );
    } else if let Some(note) = &report.identity_note {
        let _ = writeln!(out, "Identity: {}", palette.muted(note));
    }
    out
}

/// Renders `axon status --json`.
///
/// # Errors
///
/// Returns [`CliError::Other`] when the value cannot be serialized.
pub fn render_status_json(report: &StatusReport) -> Result<String, CliError> {
    to_json(report)
}

const TOKEN_HEADERS: [&str; 6] = ["NAME", "OWNER", "TOKEN", "EXPIRES", "LAST USED", "ID"];

fn format_token_row(
    cells: &[String; 6],
    widths: &[usize; 6],
    palette: &Palette,
    accent_index: Option<usize>,
) -> String {
    let mut line = String::new();
    for (index, cell) in cells.iter().enumerate() {
        let width = widths[index];
        let padding = width.saturating_sub(cell.chars().count());
        let styled = if accent_index == Some(index) {
            palette.accent(cell)
        } else {
            cell.clone()
        };
        line.push_str(&styled);
        if index + 1 < cells.len() {
            line.push_str(&" ".repeat(padding + 2));
        }
    }
    line
}

/// Renders `axon tokens list` as an aligned table with a masked token prefix.
#[must_use]
pub fn render_tokens_list(tokens: &[Token], palette: &Palette) -> String {
    if tokens.is_empty() {
        return format!("{}\n", palette.idle("No gateway tokens."));
    }
    let rows: Vec<[String; 6]> = tokens
        .iter()
        .map(|token| {
            [
                token.name.clone(),
                token
                    .team_name
                    .clone()
                    .unwrap_or_else(|| "Personal".to_owned()),
                format!("{}••••", token.prefix),
                format_optional_utc(token.expires_at),
                format_optional_utc(token.last_used_at),
                token.id.to_string(),
            ]
        })
        .collect();
    let mut widths = [0_usize; 6];
    for (index, header) in TOKEN_HEADERS.iter().enumerate() {
        widths[index] = header.chars().count();
    }
    for row in &rows {
        for (index, cell) in row.iter().enumerate() {
            widths[index] = widths[index].max(cell.chars().count());
        }
    }
    let header_cells = TOKEN_HEADERS.map(str::to_owned);
    let header = palette.muted(&format_token_row(&header_cells, &widths, palette, None));
    let mut out = String::new();
    out.push_str(&header);
    out.push('\n');
    for row in &rows {
        out.push_str(&format_token_row(row, &widths, palette, Some(2)));
        out.push('\n');
    }
    out
}

/// Renders `axon tokens list --json`.
///
/// # Errors
///
/// Returns [`CliError::Other`] when the value cannot be serialized.
pub fn render_tokens_list_json(tokens: &[Token]) -> Result<String, CliError> {
    to_json(&tokens)
}

/// Renders the standard output of `axon tokens create`: exactly the plain token and a newline.
#[must_use]
pub fn render_token_created_stdout(created: &CreatedToken) -> String {
    format!("{}\n", created.secret.expose())
}

/// Renders the one-time warning of `axon tokens create` for standard error.
#[must_use]
pub fn render_token_created_notice(created: &CreatedToken, palette: &Palette) -> String {
    format!(
        "  Token: {} ({}••••)\n  Owner: {}\n{}\n",
        created.token.name,
        created.token.prefix,
        created.token.team_name.as_deref().unwrap_or("Personal"),
        palette.warning("▲ Save this token now; it will not be shown again.")
    )
}

/// Renders `axon tokens create --json`.
///
/// # Errors
///
/// Returns [`CliError::Other`] when the value cannot be serialized.
pub fn render_token_created_json(created: &CreatedToken) -> Result<String, CliError> {
    to_json(created)
}

/// Renders `axon tokens revoke <id>`.
#[must_use]
pub fn render_token_revoked(id: GatewayTokenId, palette: &Palette) -> String {
    format!("{}\n", palette.healthy(&format!("Token {id} revoked.")))
}

#[derive(Serialize)]
struct RevokedJson {
    id: GatewayTokenId,
}

/// Renders `axon tokens revoke <id> --json`.
///
/// # Errors
///
/// Returns [`CliError::Other`] when the value cannot be serialized.
pub fn render_token_revoked_json(id: GatewayTokenId) -> Result<String, CliError> {
    to_json(&RevokedJson { id })
}

/// Renders `axon logout`.
#[must_use]
pub fn render_logout(outcome: &SignOutOutcome, palette: &Palette) -> String {
    let line = if outcome.was_signed_in {
        match outcome.revocation {
            Revocation::Revoked => palette.healthy("Signed out. The refresh token was revoked."),
            Revocation::NotSupported => {
                palette.healthy("Signed out. The identity provider has no revocation endpoint.")
            }
            Revocation::Failed => {
                palette.degraded("Signed out locally. The refresh token could not be revoked.")
            }
            Revocation::NotApplicable => {
                palette.healthy("Signed out. There was no refresh token to revoke.")
            }
        }
    } else {
        palette.idle("Not signed in.")
    };
    format!("{line}\n")
}

#[derive(Serialize)]
struct LogoutJson {
    was_signed_in: bool,
    revocation: &'static str,
}

fn revocation_str(revocation: Revocation) -> &'static str {
    match revocation {
        Revocation::Revoked => "revoked",
        Revocation::NotApplicable => "not_applicable",
        Revocation::NotSupported => "not_supported",
        Revocation::Failed => "failed",
    }
}

/// Renders `axon logout --json`.
///
/// # Errors
///
/// Returns [`CliError::Other`] when the value cannot be serialized.
pub fn render_logout_json(outcome: &SignOutOutcome) -> Result<String, CliError> {
    to_json(&LogoutJson {
        was_signed_in: outcome.was_signed_in,
        revocation: revocation_str(outcome.revocation),
    })
}

/// Renders the device-flow prompt of `axon login` for standard error.
#[must_use]
pub fn render_device_prompt(code: &DeviceCode, palette: &Palette) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{}", palette.live("Sign in to axon"));
    let _ = writeln!(out, "  Open: {}", code.verification_uri);
    let _ = writeln!(out, "  Code: {}", palette.bold(&code.user_code));
    out
}

/// Renders an error for standard error. API problems show the title, then the code and request
/// id, then the detail; a store error shows its source's message too.
#[must_use]
pub fn render_error(error: &CliError, palette: &Palette) -> String {
    match error {
        CliError::Client(ClientError::Api(api)) => render_api_error(api, palette),
        CliError::Client(ClientError::Store(store)) => {
            let mut out = format!("{}\n", palette.danger(&format!("{GLYPH_DOWN} {store}")));
            if let Some(source) = deepest_source(store) {
                let _ = writeln!(out, "  {}", palette.muted(&source));
            }
            out
        }
        other => format!("{}\n", palette.danger(&format!("{GLYPH_DOWN} {other}"))),
    }
}

fn render_api_error(api: &ApiError, palette: &Palette) -> String {
    let mut out = format!(
        "{}\n",
        palette.danger(&format!("{GLYPH_DOWN} {}", api.problem.title))
    );
    let code = error_code_str(api.problem.code);
    let second = match &api.problem.request_id {
        Some(request_id) => format!("{code} · {request_id}"),
        None => code,
    };
    let _ = writeln!(out, "  {}", palette.muted(&second));
    if let Some(detail) = &api.problem.detail {
        let _ = writeln!(out, "  {detail}");
    }
    out
}

fn error_code_str(code: ErrorCode) -> String {
    serde_json::to_value(code)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "unknown".to_owned())
}

fn deepest_source(error: &(dyn StdError + 'static)) -> Option<String> {
    let mut current = error.source();
    let mut last = None;
    while let Some(source) = current {
        last = Some(source.to_string());
        current = source.source();
    }
    last
}

fn to_json<T: Serialize>(value: &T) -> Result<String, CliError> {
    let mut text = serde_json::to_string_pretty(value).map_err(|error| {
        CliError::Other(anyhow::anyhow!("cannot encode the JSON output: {error}"))
    })?;
    text.push('\n');
    Ok(text)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use axon_client::{
        ApiError, ClientError, DeviceCode, Revocation, SignOutOutcome, StatusCode, StoreError, Url,
    };
    use axon_core::GatewayTokenId;
    use axon_core::wire::{
        AuthMode, CreatedToken, ErrorCode, Me, Problem, Secret, Team, TeamMembership, TeamRole,
        Token, User, UserRole, UserStatus,
    };
    use serde_json::Value;
    use time::OffsetDateTime;

    use super::{
        ColorLevel, Palette, ProbeState, StatusReport, render_device_prompt, render_error,
        render_logout, render_logout_json, render_status, render_status_json,
        render_token_created_json, render_token_created_notice, render_token_created_stdout,
        render_token_revoked, render_token_revoked_json, render_tokens_list,
        render_tokens_list_json, render_whoami, render_whoami_json, resolve_color,
    };
    use crate::config::ColorPreference;
    use crate::error::CliError;

    const SECRET: &str = "axk_abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG";
    const JAN_2026: i64 = 1_767_225_600;
    const FEB_2026: i64 = 1_769_904_000;
    const DEC_2025_LATE: i64 = 1_767_222_000;

    fn at(unix: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(unix).unwrap()
    }

    fn membership(team_id: &str, name: &str, role: TeamRole) -> TeamMembership {
        TeamMembership {
            team: Team {
                id: team_id.parse().unwrap(),
                name: name.to_owned(),
                created_at: at(JAN_2026),
            },
            role,
            invited_by: None,
        }
    }

    fn whoami_active() -> Me {
        Me {
            user: User {
                id: "0190e8a0-0000-7000-8000-000000000001".parse().unwrap(),
                display_name: "alice".to_owned(),
                email: Some("alice@example.com".to_owned()),
                email_verified: true,
                role: UserRole::Member,
                status: UserStatus::Active,
                last_seen_at: Some(at(DEC_2025_LATE)),
                created_at: at(JAN_2026),
            },
            teams: vec![
                membership(
                    "0190e8a0-0000-7000-8000-000000000101",
                    "Platform",
                    TeamRole::Owner,
                ),
                membership(
                    "0190e8a0-0000-7000-8000-000000000102",
                    "Core",
                    TeamRole::Member,
                ),
            ],
            account_url: None,
        }
    }

    fn whoami_pending() -> Me {
        Me {
            user: User {
                id: "0190e8a0-0000-7000-8000-000000000002".parse().unwrap(),
                display_name: "bob".to_owned(),
                email: None,
                email_verified: false,
                role: UserRole::Member,
                status: UserStatus::Pending,
                last_seen_at: None,
                created_at: at(JAN_2026),
            },
            teams: Vec::new(),
            account_url: None,
        }
    }

    fn token_laptop() -> Token {
        Token {
            id: "0190e8a0-0000-7000-8000-000000000201".parse().unwrap(),
            name: "laptop".to_owned(),
            prefix: "axk_1a2b3c4d".to_owned(),
            team_id: None,
            team_name: None,
            expires_at: Some(at(FEB_2026)),
            last_used_at: Some(at(DEC_2025_LATE)),
            created_at: at(JAN_2026),
        }
    }

    fn token_ci() -> Token {
        Token {
            id: "0190e8a0-0000-7000-8000-000000000202".parse().unwrap(),
            name: "ci".to_owned(),
            prefix: "axk_9z8y7x6w".to_owned(),
            team_id: Some("0190e8a0-0000-7000-8000-000000000301".parse().unwrap()),
            team_name: Some("Platform".to_owned()),
            expires_at: None,
            last_used_at: None,
            created_at: at(JAN_2026),
        }
    }

    fn created_token() -> CreatedToken {
        CreatedToken {
            token: token_laptop(),
            secret: Secret::new(SECRET.to_owned()),
        }
    }

    fn status_report(
        health: ProbeState,
        ready: ProbeState,
        auth_mode: Option<AuthMode>,
        issuer: Option<&str>,
        signed_in: Option<bool>,
        identity: Option<Me>,
        identity_note: Option<&str>,
    ) -> StatusReport {
        StatusReport {
            server: "https://axongw.local:44410".to_owned(),
            health,
            ready,
            auth_mode,
            issuer: issuer.map(str::to_owned),
            signed_in,
            identity,
            identity_note: identity_note.map(str::to_owned),
        }
    }

    fn validation_error() -> CliError {
        CliError::Client(ClientError::Api(ApiError {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            problem: Problem {
                kind: "urn:axon:problem:validation_failed".to_owned(),
                title: "Request validation failed".to_owned(),
                status: 422,
                code: ErrorCode::ValidationFailed,
                request_id: Some("01JQZ00000000000000000000".to_owned()),
                detail: Some("Name must not be empty.".to_owned()),
                teams: None,
                capability: None,
                resets_at: None,
                attempts: None,
            },
            retry_after: None,
        }))
    }

    fn not_found_error() -> CliError {
        CliError::Client(ClientError::Api(ApiError {
            status: StatusCode::NOT_FOUND,
            problem: Problem {
                kind: "urn:axon:problem:not_found".to_owned(),
                title: "Not found".to_owned(),
                status: 404,
                code: ErrorCode::NotFound,
                request_id: None,
                detail: None,
                teams: None,
                capability: None,
                resets_at: None,
                attempts: None,
            },
            retry_after: None,
        }))
    }

    fn store_error() -> CliError {
        CliError::Client(ClientError::Store(StoreError::new(std::io::Error::other(
            "the keyring entry is too long",
        ))))
    }

    fn snapshot_path(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("snapshots")
            .join(name)
    }

    fn assert_snapshot(name: &str, actual: &str) {
        let path = snapshot_path(name);
        if std::env::var("AXON_UPDATE_SNAPSHOTS").ok().as_deref() == Some("1") {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, actual).unwrap();
            return;
        }
        let expected = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!("missing snapshot {name}: {error}; run with AXON_UPDATE_SNAPSHOTS=1")
        });
        assert_eq!(
            actual, expected,
            "snapshot {name} differs:\n--- expected\n{expected}\n+++ actual\n{actual}"
        );
    }

    #[test]
    fn color_resolution_honors_no_color_colorterm_and_tty() {
        assert_eq!(
            resolve_color(
                ColorPreference::Always,
                Some("1"),
                Some("truecolor"),
                true,
                true
            ),
            ColorLevel::None
        );
        assert_eq!(
            resolve_color(ColorPreference::Auto, Some(""), None, true, true),
            ColorLevel::Ansi256
        );
        assert_eq!(
            resolve_color(ColorPreference::Auto, None, Some("truecolor"), true, true),
            ColorLevel::Truecolor
        );
        assert_eq!(
            resolve_color(ColorPreference::Auto, None, Some("24bit"), true, true),
            ColorLevel::Truecolor
        );
        assert_eq!(
            resolve_color(ColorPreference::Auto, None, None, true, true),
            ColorLevel::Ansi256
        );
        assert_eq!(
            resolve_color(ColorPreference::Auto, None, None, false, true),
            ColorLevel::None
        );
        assert_eq!(
            resolve_color(ColorPreference::Always, None, None, true, false),
            ColorLevel::None
        );
        assert_eq!(
            resolve_color(ColorPreference::Always, None, None, false, false),
            ColorLevel::Ansi256
        );

        let truecolor = Palette::new(ColorLevel::Truecolor);
        assert!(
            truecolor.accent("x").starts_with("\x1b[38;2;255;90;38m"),
            "{:?}",
            truecolor.accent("x")
        );
        let ansi256 = Palette::new(ColorLevel::Ansi256);
        assert!(
            ansi256.accent("x").starts_with("\x1b[38;5;202m"),
            "{:?}",
            ansi256.accent("x")
        );
        let none = Palette::new(ColorLevel::None);
        assert_eq!(none.accent("x"), "x");
    }

    #[test]
    fn whoami_snapshots() {
        for (who, me) in [("active", whoami_active()), ("pending", whoami_pending())] {
            for (label, level) in [
                ("plain", ColorLevel::None),
                ("ansi256", ColorLevel::Ansi256),
                ("truecolor", ColorLevel::Truecolor),
            ] {
                let palette = Palette::new(level);
                assert_snapshot(
                    &format!("whoami_{who}_{label}.txt"),
                    &render_whoami(&me, &palette),
                );
            }
            assert_snapshot(
                &format!("whoami_{who}_json.txt"),
                &render_whoami_json(&me).unwrap(),
            );
        }
    }

    #[test]
    fn status_snapshots() {
        let scenarios = [
            (
                "signed_in",
                status_report(
                    ProbeState::Ok,
                    ProbeState::Ok,
                    Some(AuthMode::Oidc),
                    Some("https://idp.example"),
                    Some(true),
                    Some(whoami_active()),
                    None,
                ),
            ),
            (
                "not_ready_signed_out",
                status_report(
                    ProbeState::Ok,
                    ProbeState::Unavailable,
                    Some(AuthMode::ApiKey),
                    None,
                    Some(false),
                    None,
                    None,
                ),
            ),
            (
                "unreachable",
                status_report(
                    ProbeState::Unreachable,
                    ProbeState::Unreachable,
                    None,
                    None,
                    Some(false),
                    None,
                    None,
                ),
            ),
            (
                "keyring_locked",
                status_report(
                    ProbeState::Ok,
                    ProbeState::Ok,
                    Some(AuthMode::Oidc),
                    Some("https://idp.example"),
                    None,
                    None,
                    Some("keyring locked"),
                ),
            ),
        ];

        for (name, report) in &scenarios {
            for (label, level) in [
                ("plain", ColorLevel::None),
                ("ansi256", ColorLevel::Ansi256),
                ("truecolor", ColorLevel::Truecolor),
            ] {
                let palette = Palette::new(level);
                assert_snapshot(
                    &format!("status_{name}_{label}.txt"),
                    &render_status(report, &palette),
                );
            }
            assert_snapshot(
                &format!("status_{name}_json.txt"),
                &render_status_json(report).unwrap(),
            );
        }
    }

    #[test]
    fn tokens_list_snapshots() {
        let filled = vec![token_laptop(), token_ci()];
        let empty: Vec<Token> = Vec::new();
        for (name, tokens) in [("filled", filled), ("empty", empty)] {
            for (label, level) in [
                ("plain", ColorLevel::None),
                ("ansi256", ColorLevel::Ansi256),
            ] {
                let palette = Palette::new(level);
                assert_snapshot(
                    &format!("tokens_list_{name}_{label}.txt"),
                    &render_tokens_list(&tokens, &palette),
                );
            }
            assert_snapshot(
                &format!("tokens_list_{name}_json.txt"),
                &render_tokens_list_json(&tokens).unwrap(),
            );
        }
    }

    #[test]
    fn tokens_create_snapshots() {
        let created = created_token();
        assert_eq!(render_token_created_stdout(&created), format!("{SECRET}\n"));
        assert_snapshot(
            "tokens_create_stdout.txt",
            &render_token_created_stdout(&created),
        );
        for (label, level) in [
            ("plain", ColorLevel::None),
            ("ansi256", ColorLevel::Ansi256),
        ] {
            let palette = Palette::new(level);
            assert_snapshot(
                &format!("tokens_create_notice_{label}.txt"),
                &render_token_created_notice(&created, &palette),
            );
        }
        let json = render_token_created_json(&created).unwrap();
        let value: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["token"]["name"], "laptop");
        assert_eq!(value["secret"], SECRET);
        assert_snapshot("tokens_create_json.txt", &json);

        let id: GatewayTokenId = "0190e8a0-0000-7000-8000-000000000201".parse().unwrap();
        let palette = Palette::new(ColorLevel::None);
        assert!(
            render_token_revoked(id, &palette).contains(&id.to_string()),
            "the revoked token id is missing"
        );
        let json = render_token_revoked_json(id).unwrap();
        let value: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["id"], id.to_string());
    }

    #[test]
    fn logout_snapshots() {
        let outcomes = [
            (
                "revoked",
                SignOutOutcome {
                    was_signed_in: true,
                    revocation: Revocation::Revoked,
                    end_session: None,
                },
            ),
            (
                "not_supported",
                SignOutOutcome {
                    was_signed_in: true,
                    revocation: Revocation::NotSupported,
                    end_session: None,
                },
            ),
            (
                "failed",
                SignOutOutcome {
                    was_signed_in: true,
                    revocation: Revocation::Failed,
                    end_session: None,
                },
            ),
            (
                "not_applicable",
                SignOutOutcome {
                    was_signed_in: true,
                    revocation: Revocation::NotApplicable,
                    end_session: None,
                },
            ),
            (
                "not_signed_in",
                SignOutOutcome {
                    was_signed_in: false,
                    revocation: Revocation::NotApplicable,
                    end_session: None,
                },
            ),
        ];

        for (name, outcome) in &outcomes {
            for (label, level) in [
                ("plain", ColorLevel::None),
                ("ansi256", ColorLevel::Ansi256),
            ] {
                let palette = Palette::new(level);
                assert_snapshot(
                    &format!("logout_{name}_{label}.txt"),
                    &render_logout(outcome, &palette),
                );
            }
            let json = render_logout_json(outcome).unwrap();
            let value: Value = serde_json::from_str(&json).unwrap();
            assert_eq!(value["was_signed_in"], outcome.was_signed_in);
            assert_eq!(
                value["revocation"],
                match outcome.revocation {
                    Revocation::Revoked => "revoked",
                    Revocation::NotApplicable => "not_applicable",
                    Revocation::NotSupported => "not_supported",
                    Revocation::Failed => "failed",
                }
            );
            assert_snapshot(&format!("logout_{name}_json.txt"), &json);
        }
    }

    #[test]
    fn error_problem_json() {
        let cases = [
            ("problem", validation_error()),
            ("problem_no_request_id", not_found_error()),
            ("store", store_error()),
        ];
        for (name, error) in &cases {
            for (label, level) in [
                ("plain", ColorLevel::None),
                ("ansi256", ColorLevel::Ansi256),
            ] {
                let palette = Palette::new(level);
                assert_snapshot(
                    &format!("error_{name}_{label}.txt"),
                    &render_error(error, &palette),
                );
            }
        }
        let plain = Palette::new(ColorLevel::None);
        let problem = render_error(&validation_error(), &plain);
        assert!(problem.contains("Request validation failed"), "{problem}");
        assert!(problem.contains("validation_failed"), "{problem}");
        assert!(problem.contains("01JQZ00000000000000000000"), "{problem}");
        assert!(problem.contains("Name must not be empty."), "{problem}");
        let without_id = render_error(&not_found_error(), &plain);
        assert!(!without_id.contains(" · "), "{without_id}");
        let store = render_error(&store_error(), &plain);
        assert!(store.contains("the keyring entry is too long"), "{store}");
    }

    #[test]
    fn device_prompt_names_url_and_code() {
        let code = DeviceCode {
            user_code: "ABCD-EFGH".to_owned(),
            verification_uri: Url::parse("https://idp.example/device").unwrap(),
            verification_uri_complete: Some(
                Url::parse("https://idp.example/device?user_code=ABCD-EFGH").unwrap(),
            ),
            expires_in: std::time::Duration::from_mins(10),
        };
        let prompt = render_device_prompt(&code, &Palette::new(ColorLevel::None));
        assert!(prompt.contains("https://idp.example/device"), "{prompt}");
        assert!(prompt.contains("ABCD-EFGH"), "{prompt}");
    }

    #[test]
    fn rendered_output_contains_no_emoji() {
        let allowed_glyphs = ['◆', '●', '▲', '✕', '○'];
        let dir = snapshot_path("");
        let entries = std::fs::read_dir(&dir).unwrap();
        let mut checked = 0;
        for entry in entries {
            let path = entry.unwrap().path();
            if !path.is_file() {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            checked += 1;
            for ch in text.chars() {
                if allowed_glyphs.contains(&ch) {
                    continue;
                }
                let code = ch as u32;
                let emoji = matches!(
                    code,
                    0x1F000..=0x1FAFF
                        | 0x2600..=0x27BF
                        | 0x2B00..=0x2BFF
                        | 0xFE0F
                        | 0x200D
                );
                assert!(
                    !emoji,
                    "emoji character {ch:?} (U+{code:04X}) in {}",
                    path.display()
                );
            }
        }
        assert!(checked > 0, "no snapshots were checked");
    }
}
