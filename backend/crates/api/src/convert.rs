//! What the API shows of the rows and settings it reads, and what the data layer is asked for: rows
//! and service results become wire types, wire queries become filters, and URLs of the settings are
//! written as the wire spells them.

use axon_auth::{InvitePreview, TeamDetail};
use axon_config::AuthMode;
use axon_core::wire::{self, ErrorCode, UnknownValue};
use axon_data::audit::{AuditFilter, AuditRecord};
use axon_data::credentials::CredentialRow;
use axon_data::invites::InviteRow;
use axon_data::teams::{MemberRow, Membership, OwnerlessTeam as OwnerlessTeamRow, TeamRow};
use axon_data::tokens::TokenRow;
use axon_data::users::{UserFilter, UserRow};
use axon_router::AdminProviderView;
use axon_router::{CatalogModelView, RouteStepView, RouteView};
use url::Url;

use crate::error::ApiError;

/// The authentication mode of the settings, as the API names it.
pub(crate) const fn auth_mode(mode: AuthMode) -> wire::AuthMode {
    match mode {
        AuthMode::Oidc => wire::AuthMode::Oidc,
        AuthMode::ApiKey => wire::AuthMode::ApiKey,
    }
}

/// The user of a stored row, as the API shows it.
pub(crate) fn user(row: &UserRow) -> wire::User {
    wire::User {
        id: row.id,
        display_name: row.display_name.clone(),
        email: row.email.clone(),
        email_verified: row.email_verified,
        role: row.role.into(),
        status: row.status.into(),
        last_seen_at: row.last_seen_at,
        created_at: row.created_at,
    }
}

/// A team of a stored row.
pub(crate) fn team(row: &TeamRow) -> wire::Team {
    wire::Team {
        id: row.id,
        name: row.name.clone(),
        created_at: row.created_at,
    }
}

/// A team a user belongs to, with the user's role in it.
pub(crate) fn membership(membership: &Membership) -> wire::TeamMembership {
    wire::TeamMembership {
        team: team(&membership.team),
        role: membership.role.into(),
        invited_by: membership.invited_by,
    }
}

/// A team with its members, as one of its members sees it.
pub(crate) fn team_detail(detail: &TeamDetail) -> wire::TeamDetail {
    wire::TeamDetail {
        team: team(&detail.team),
        role: detail.role.into(),
        members: detail.members.iter().map(member).collect(),
    }
}

/// A team without an active owner, with its owners and active members.
pub(crate) fn ownerless_team(row: &OwnerlessTeamRow) -> wire::OwnerlessTeam {
    wire::OwnerlessTeam {
        team: team(&row.team),
        members: row
            .members
            .iter()
            .map(|member| wire::OwnerlessTeamMember {
                user_id: member.user_id,
                display_name: member.display_name.clone(),
                email: member.email.clone(),
                role: member.role.into(),
            })
            .collect(),
        can_delete: row.can_delete,
    }
}

/// A member of a team.
pub(crate) fn member(row: &MemberRow) -> wire::TeamMember {
    wire::TeamMember {
        user_id: row.user_id,
        display_name: row.display_name.clone(),
        email: row.email.clone(),
        status: row.status.into(),
        role: row.role.into(),
        joined_at: row.joined_at,
    }
}

/// An open invite, without its code (which the server does not keep).
pub(crate) fn invite(row: &InviteRow) -> wire::Invite {
    wire::Invite {
        id: row.id,
        team_id: row.team_id,
        email: row.email.clone(),
        created_by: row.created_by,
        expires_at: row.expires_at,
        created_at: row.created_at,
    }
}

/// What an invite code leads into.
pub(crate) fn invite_preview(preview: &InvitePreview) -> wire::InvitePreview {
    wire::InvitePreview {
        team_id: preview.team_id,
        team_name: preview.team_name.clone(),
        expires_at: preview.expires_at,
    }
}

/// A gateway token as it is listed: no secret, only its prefix.
pub(crate) fn token(row: &TokenRow) -> wire::Token {
    wire::Token {
        id: row.id,
        name: row.name.clone(),
        prefix: row.prefix.clone(),
        team_id: row.team_id,
        team_name: row.team_name.clone(),
        expires_at: row.expires_at,
        last_used_at: row.last_used_at,
        created_at: row.created_at,
    }
}

/// A provider key as the API shows it to those who manage it: no secret, only its hint when it has
/// one.
pub(crate) fn provider_key(row: &CredentialRow) -> wire::ProviderKey {
    wire::ProviderKey {
        id: row.id,
        provider_id: row.provider_id.clone(),
        label: row.label.clone(),
        has_secret: row.has_secret,
        hint: row.hint.clone(),
        config: Some(row.config.clone()),
        settings: Some(row.settings.clone().into()),
        status: row.status.into(),
        is_default: row.is_default,
        checked_at: row.checked_at,
        rotated_at: row.rotated_at,
        notice_accepted_at: row.notice_accepted_at,
        route_names: row.route_names.clone(),
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

/// A team's provider key as a member who is not an owner sees it: without the non-secret fields. A
/// base URL can carry a token in its path.
pub(crate) fn provider_key_for_member(row: &CredentialRow) -> wire::ProviderKey {
    wire::ProviderKey {
        config: None,
        settings: None,
        ..provider_key(row)
    }
}

/// A provider as an admin sees it.
pub(crate) fn admin_provider(view: &AdminProviderView) -> wire::AdminProvider {
    wire::AdminProvider {
        id: view.id.clone(),
        display_name: view.display_name.clone(),
        enabled: view.enabled,
        experimental: view.experimental,
    }
}

/// What a user list request asks for, as the data layer filters it.
///
/// # Errors
///
/// 422 `validation_failed` when `status` is a value this server does not know.
pub(crate) fn user_filter(query: &wire::UserListQuery) -> Result<UserFilter, ApiError> {
    Ok(UserFilter {
        search: query.search.clone(),
        status: query.status.map(known).transpose()?,
    })
}

/// What an audit request asks for, as the data layer filters it.
///
/// # Errors
///
/// 422 `validation_failed` when `kind` is a value this server does not know.
pub(crate) fn audit_filter(query: &wire::AuditQuery) -> Result<AuditFilter, ApiError> {
    Ok(AuditFilter {
        kind: query.kind.map(known).transpose()?,
        from: query.from,
        to: query.to,
        user: query.user,
    })
}

/// The domain value of a wire value a request carried; `Unknown` is 422 `validation_failed`.
pub(crate) fn known<W, D>(value: W) -> Result<D, ApiError>
where
    D: TryFrom<W, Error = UnknownValue>,
{
    D::try_from(value).map_err(|_| ApiError::new(ErrorCode::ValidationFailed))
}

/// A recorded audit event, as the API shows it.
pub(crate) fn audit_event(record: &AuditRecord) -> wire::AuditEvent {
    wire::AuditEvent {
        id: record.id,
        occurred_at: record.occurred_at,
        kind: record.kind.into(),
        actor_id: record.actor_id,
        subject_user_id: record.subject_user_id,
        subject_team_id: record.subject_team_id,
        subject_id: record.subject_id,
        details: record.details.clone(),
    }
}

/// `url` as text, without the `/` that `Url` adds to a URL that has no path: `https://web.test/`
/// is written `https://web.test`. A URL with a path, a query or a fragment is written as it is.
pub(crate) fn without_root_slash(url: &Url) -> String {
    let text = url.as_str();
    if url.path() == "/" && url.query().is_none() && url.fragment().is_none() {
        text.strip_suffix('/').unwrap_or(text).to_owned()
    } else {
        text.to_owned()
    }
}

/// What a catalog model can do, as the API shows it.
pub(crate) fn model_capabilities(
    capabilities: axon_core::gateway::ModelCapabilities,
) -> wire::ModelCapabilities {
    capabilities.into()
}

/// A catalog model.
pub(crate) fn model(view: &CatalogModelView) -> wire::Model {
    wire::Model {
        provider_id: view.provider_id.clone(),
        model_id: view.model_id.clone(),
        display_name: view.display_name.clone(),
        capabilities: view.capabilities.map(model_capabilities),
    }
}

/// One step of a route.
pub(crate) fn route_step(step: &RouteStepView) -> wire::RouteStep {
    wire::RouteStep {
        id: step.id,
        position: step.position,
        provider_id: step.provider_id.clone(),
        model_id: step.model_id.clone(),
        credential_id: step.credential_id,
    }
}

/// A route: saved or built in.
pub(crate) fn route(view: &RouteView) -> wire::Route {
    wire::Route {
        id: view.id,
        alias: view.alias.clone(),
        built_in: view.built_in,
        steps: view.steps.iter().map(route_step).collect(),
        created_at: view.created_at,
        updated_at: view.updated_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_only_url_loses_its_slash() {
        let url = |text: &str| Url::parse(text).unwrap();
        assert_eq!(
            without_root_slash(&url("https://web.test")),
            "https://web.test"
        );
        assert_eq!(
            without_root_slash(&url("https://web.test:8443/")),
            "https://web.test:8443"
        );
        assert_eq!(
            without_root_slash(&url("https://idp.test/realms/axon/")),
            "https://idp.test/realms/axon/"
        );
        assert_eq!(
            without_root_slash(&url("https://web.test/?a=1")),
            "https://web.test/?a=1"
        );
    }
}
