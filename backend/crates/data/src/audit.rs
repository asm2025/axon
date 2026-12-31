//! The audit log: who did what, to whom. No other module writes `audit_log`.

use std::sync::Arc;

use axon_core::{
    AuditEventId, AuditKind, GatewayTokenId, IdGenerator, ProviderCredentialId, TeamId,
    TeamInviteId, TeamRole, UserId, UserRole, UserStatus,
};
use serde_json::{Value, json};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::stored;
use crate::page_bounds;
use crate::{DataError, Pagination, ResultSet};

/// Something to record. An event holds ids and enums only, so no secret and no free text fits in
/// it. The provider's id always comes from the credential or provider row, never from the request.
/// The actor is `actor`, and `user` where there is no `actor`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuditEvent {
    UserProvisioned {
        user: UserId,
        status: UserStatus,
    },
    BootstrapAdminGranted {
        user: UserId,
    },
    UserApproved {
        actor: UserId,
        user: UserId,
    },
    UserDisabled {
        actor: UserId,
        user: UserId,
    },
    UserEnabled {
        actor: UserId,
        user: UserId,
    },
    RoleChanged {
        actor: UserId,
        user: UserId,
        from: UserRole,
        to: UserRole,
    },
    UserDeleted {
        actor: UserId,
        user: UserId,
    },
    GatewayTokenCreated {
        user: UserId,
        team: Option<TeamId>,
        token: GatewayTokenId,
    },
    GatewayTokenRevoked {
        actor: UserId,
        user: UserId,
        team: Option<TeamId>,
        token: GatewayTokenId,
    },
    TeamCreated {
        actor: UserId,
        team: TeamId,
    },
    TeamRenamed {
        actor: UserId,
        team: TeamId,
    },
    TeamDeleted {
        actor: UserId,
        team: TeamId,
    },
    TeamInviteCreated {
        actor: UserId,
        team: TeamId,
        invite: TeamInviteId,
    },
    TeamInviteRevoked {
        actor: UserId,
        team: TeamId,
        invite: TeamInviteId,
    },
    TeamMemberJoined {
        user: UserId,
        team: TeamId,
        invite: TeamInviteId,
    },
    TeamMemberRemoved {
        actor: UserId,
        team: TeamId,
        user: UserId,
    },
    TeamMemberLeft {
        user: UserId,
        team: TeamId,
    },
    TeamRoleChanged {
        actor: UserId,
        team: TeamId,
        user: UserId,
        from: TeamRole,
        to: TeamRole,
    },
    ProviderKeyCreated {
        actor: UserId,
        team: Option<TeamId>,
        key: ProviderCredentialId,
        provider_id: String,
    },
    ProviderKeyRotated {
        actor: UserId,
        team: Option<TeamId>,
        key: ProviderCredentialId,
        provider_id: String,
    },
    ProviderKeyDeleted {
        actor: UserId,
        team: Option<TeamId>,
        key: ProviderCredentialId,
        provider_id: String,
    },
    ProviderEnabled {
        actor: UserId,
        provider_id: String,
    },
    ProviderDisabled {
        actor: UserId,
        provider_id: String,
    },
}

/// The columns an event fills, besides its kind.
struct Columns {
    actor: UserId,
    user: Option<UserId>,
    team: Option<TeamId>,
    subject: Option<Uuid>,
    details: Value,
}

impl Columns {
    fn on_user(actor: UserId, user: UserId) -> Self {
        Self {
            actor,
            user: Some(user),
            team: None,
            subject: None,
            details: json!({}),
        }
    }

    fn on_team(actor: UserId, team: TeamId) -> Self {
        Self {
            actor,
            user: None,
            team: Some(team),
            subject: None,
            details: json!({}),
        }
    }
}

/// The details of a change from one value to another.
fn change(from: &str, to: &str) -> Value {
    json!({"from": from, "to": to})
}

/// The columns of a provider toggle event: the provider is named only in the details.
fn provider_columns(actor: UserId, provider_id: &str) -> Columns {
    Columns {
        actor,
        user: None,
        team: None,
        subject: None,
        details: json!({"provider": provider_id}),
    }
}

/// The columns of a provider key event: the key is the subject, and the event is about the team
/// or, for a personal key, the actor.
fn provider_key_columns(
    actor: UserId,
    team: Option<TeamId>,
    key: ProviderCredentialId,
    provider_id: &str,
) -> Columns {
    let mut columns = match team {
        Some(team) => Columns::on_team(actor, team),
        None => Columns {
            actor,
            user: Some(actor),
            team: None,
            subject: None,
            details: json!({}),
        },
    };
    columns.subject = Some(key.as_uuid());
    columns.details = json!({"provider": provider_id});
    columns
}

impl AuditEvent {
    /// Which kind of event this is.
    #[must_use]
    pub fn kind(&self) -> AuditKind {
        match self {
            Self::UserProvisioned { .. } => AuditKind::UserProvisioned,
            Self::BootstrapAdminGranted { .. } => AuditKind::BootstrapAdminGranted,
            Self::UserApproved { .. } => AuditKind::UserApproved,
            Self::UserDisabled { .. } => AuditKind::UserDisabled,
            Self::UserEnabled { .. } => AuditKind::UserEnabled,
            Self::RoleChanged { .. } => AuditKind::RoleChanged,
            Self::UserDeleted { .. } => AuditKind::UserDeleted,
            Self::GatewayTokenCreated { .. } => AuditKind::GatewayTokenCreated,
            Self::GatewayTokenRevoked { .. } => AuditKind::GatewayTokenRevoked,
            Self::TeamCreated { .. } => AuditKind::TeamCreated,
            Self::TeamRenamed { .. } => AuditKind::TeamRenamed,
            Self::TeamDeleted { .. } => AuditKind::TeamDeleted,
            Self::TeamInviteCreated { .. } => AuditKind::TeamInviteCreated,
            Self::TeamInviteRevoked { .. } => AuditKind::TeamInviteRevoked,
            Self::TeamMemberJoined { .. } => AuditKind::TeamMemberJoined,
            Self::TeamMemberRemoved { .. } => AuditKind::TeamMemberRemoved,
            Self::TeamMemberLeft { .. } => AuditKind::TeamMemberLeft,
            Self::TeamRoleChanged { .. } => AuditKind::TeamRoleChanged,
            Self::ProviderKeyCreated { .. } => AuditKind::ProviderKeyCreated,
            Self::ProviderKeyRotated { .. } => AuditKind::ProviderKeyRotated,
            Self::ProviderKeyDeleted { .. } => AuditKind::ProviderKeyDeleted,
            Self::ProviderEnabled { .. } => AuditKind::ProviderEnabled,
            Self::ProviderDisabled { .. } => AuditKind::ProviderDisabled,
        }
    }

    fn columns(&self) -> Columns {
        match self {
            Self::UserProvisioned { user, status } => Columns {
                details: json!({"status": status.as_str()}),
                ..Columns::on_user(*user, *user)
            },
            Self::BootstrapAdminGranted { user } => Columns::on_user(*user, *user),
            Self::UserApproved { actor, user }
            | Self::UserDisabled { actor, user }
            | Self::UserEnabled { actor, user }
            | Self::UserDeleted { actor, user } => Columns::on_user(*actor, *user),
            Self::RoleChanged {
                actor,
                user,
                from,
                to,
            } => Columns {
                details: change(from.as_str(), to.as_str()),
                ..Columns::on_user(*actor, *user)
            },
            Self::GatewayTokenCreated { user, team, token } => Columns {
                subject: Some(token.as_uuid()),
                team: *team,
                ..Columns::on_user(*user, *user)
            },
            Self::GatewayTokenRevoked {
                actor,
                user,
                team,
                token,
            } => Columns {
                subject: Some(token.as_uuid()),
                team: *team,
                ..Columns::on_user(*actor, *user)
            },
            Self::TeamCreated { actor, team }
            | Self::TeamRenamed { actor, team }
            | Self::TeamDeleted { actor, team } => Columns::on_team(*actor, *team),
            Self::TeamInviteCreated {
                actor,
                team,
                invite,
            }
            | Self::TeamInviteRevoked {
                actor,
                team,
                invite,
            } => Columns {
                subject: Some(invite.as_uuid()),
                ..Columns::on_team(*actor, *team)
            },
            Self::TeamMemberJoined { user, team, invite } => Columns {
                user: Some(*user),
                subject: Some(invite.as_uuid()),
                ..Columns::on_team(*user, *team)
            },
            Self::TeamMemberRemoved { actor, team, user } => Columns {
                user: Some(*user),
                ..Columns::on_team(*actor, *team)
            },
            Self::TeamMemberLeft { user, team } => Columns {
                user: Some(*user),
                ..Columns::on_team(*user, *team)
            },
            Self::TeamRoleChanged {
                actor,
                team,
                user,
                from,
                to,
            } => Columns {
                user: Some(*user),
                details: change(from.as_str(), to.as_str()),
                ..Columns::on_team(*actor, *team)
            },
            Self::ProviderKeyCreated {
                actor,
                team,
                key,
                provider_id,
            }
            | Self::ProviderKeyRotated {
                actor,
                team,
                key,
                provider_id,
            }
            | Self::ProviderKeyDeleted {
                actor,
                team,
                key,
                provider_id,
            } => provider_key_columns(*actor, *team, *key, provider_id),
            Self::ProviderEnabled { actor, provider_id }
            | Self::ProviderDisabled { actor, provider_id } => {
                provider_columns(*actor, provider_id)
            }
        }
    }
}

/// A recorded event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditRecord {
    pub id: AuditEventId,
    pub occurred_at: OffsetDateTime,
    pub kind: AuditKind,
    pub actor_id: UserId,
    pub subject_user_id: Option<UserId>,
    pub subject_team_id: Option<TeamId>,
    /// The token, the invite, or the provider key the event is about.
    pub subject_id: Option<Uuid>,
    pub details: Value,
}

/// Which events [`AuditLog::list`] returns. The default is all of them.
#[derive(Default)]
pub struct AuditFilter {
    pub kind: Option<AuditKind>,
    /// Events at this instant or later.
    pub from: Option<OffsetDateTime>,
    /// Events before this instant.
    pub to: Option<OffsetDateTime>,
    /// Events this user did, or that are about this user.
    pub user: Option<UserId>,
}

/// A row as stored, its kind still text.
struct Record {
    id: Uuid,
    occurred_at: OffsetDateTime,
    kind: String,
    actor_id: Uuid,
    subject_user_id: Option<Uuid>,
    subject_team_id: Option<Uuid>,
    subject_id: Option<Uuid>,
    details: Value,
}

impl TryFrom<Record> for AuditRecord {
    type Error = DataError;

    fn try_from(record: Record) -> Result<Self, DataError> {
        Ok(Self {
            id: AuditEventId::from_uuid(record.id),
            occurred_at: record.occurred_at,
            kind: stored(&record.kind, "audit_log.kind")?,
            actor_id: UserId::from_uuid(record.actor_id),
            subject_user_id: record.subject_user_id.map(UserId::from_uuid),
            subject_team_id: record.subject_team_id.map(TeamId::from_uuid),
            subject_id: record.subject_id,
            details: record.details,
        })
    }
}

/// The audit log.
pub struct AuditLog {
    ids: Arc<dyn IdGenerator>,
}

impl AuditLog {
    /// A log whose events get their ids from `ids`.
    #[must_use]
    pub fn new(ids: Arc<dyn IdGenerator>) -> Self {
        Self { ids }
    }

    /// Records `event`, as happening now. Give it the transaction that makes the change, so that
    /// the change and its record are kept or dropped together.
    ///
    /// # Errors
    ///
    /// [`DataError::Query`] when the database refuses the event.
    pub async fn record(
        &self,
        conn: &mut PgConnection,
        event: &AuditEvent,
    ) -> Result<AuditEventId, DataError> {
        let id = AuditEventId::generate(&*self.ids);
        let columns = event.columns();
        sqlx::query!(
            "INSERT INTO audit_log
                 (id, kind, actor_id, subject_user_id, subject_team_id, subject_id, details)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
            id.as_uuid(),
            event.kind().as_str(),
            columns.actor.as_uuid(),
            columns.user.map(UserId::as_uuid),
            columns.team.map(TeamId::as_uuid),
            columns.subject,
            columns.details
        )
        .execute(conn)
        .await?;
        Ok(id)
    }

    /// One page of the events `filter` selects, the newest first.
    ///
    /// # Errors
    ///
    /// [`DataError::InvalidPagination`] for a page out of range, [`DataError::Query`] when the
    /// database cannot be asked, and [`DataError::Decode`] when a row cannot be read.
    pub async fn list(
        &self,
        conn: &mut PgConnection,
        filter: &AuditFilter,
        page: Pagination,
    ) -> Result<ResultSet<AuditRecord>, DataError> {
        let (limit, offset) = page_bounds(page)?;
        let kind = filter.kind.map(AuditKind::as_str);
        let user = filter.user.map(UserId::as_uuid);

        let total = sqlx::query_scalar!(
            r#"SELECT count(*) AS "total!" FROM audit_log
             WHERE ($1::text IS NULL OR kind = $1)
                 AND ($2::timestamptz IS NULL OR occurred_at >= $2)
                 AND ($3::timestamptz IS NULL OR occurred_at < $3)
                 AND ($4::uuid IS NULL OR actor_id = $4 OR subject_user_id = $4)"#,
            kind,
            filter.from,
            filter.to,
            user
        )
        .fetch_one(&mut *conn)
        .await?;
        let records = sqlx::query_as!(
            Record,
            "SELECT id, occurred_at, kind, actor_id, subject_user_id, subject_team_id, subject_id,
                 details
             FROM audit_log
             WHERE ($1::text IS NULL OR kind = $1)
                 AND ($2::timestamptz IS NULL OR occurred_at >= $2)
                 AND ($3::timestamptz IS NULL OR occurred_at < $3)
                 AND ($4::uuid IS NULL OR actor_id = $4 OR subject_user_id = $4)
             ORDER BY occurred_at DESC, id DESC
             LIMIT $5 OFFSET $6",
            kind,
            filter.from,
            filter.to,
            user,
            limit,
            offset
        )
        .fetch_all(conn)
        .await?;

        Ok(ResultSet {
            data: records
                .into_iter()
                .map(AuditRecord::try_from)
                .collect::<Result<_, _>>()?,
            total: total.unsigned_abs(),
            pagination: Some(page),
        })
    }

    /// Deletes the events from before `cutoff`, and says how many there were.
    ///
    /// # Errors
    ///
    /// [`DataError::Query`] when the database refuses.
    pub async fn delete_before(
        &self,
        conn: &mut PgConnection,
        cutoff: OffsetDateTime,
    ) -> Result<u64, DataError> {
        let done = sqlx::query!("DELETE FROM audit_log WHERE occurred_at < $1", cutoff)
            .execute(conn)
            .await?;
        Ok(done.rows_affected())
    }
}
