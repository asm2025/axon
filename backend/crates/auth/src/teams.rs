//! The teams: their members and roles, and the invites that bring people in.
//!
//! The access rule of the members' methods on a team: someone who is not a member gets
//! [`ServiceError::NotFound`], so a team id reveals nothing, and a member without the role the
//! method needs gets [`ServiceError::Forbidden`]. The four admin methods need an active admin
//! instead, whether a member or not, and the three that write take the admin lock before the team
//! lock.
//!
//! `axon-data` checks no role when it renames or deletes a team, changes or removes a member, or
//! revokes an invite. Each method that does one of these as an owner therefore takes the team lock
//! first and reads the caller's role afterwards, in the same transaction: an owner demoted or
//! removed while the call waited for the lock is refused. The lock order is the one of `axon-data`:
//! team rows, then the user row, then the other rows.

use axon_core::{TeamId, TeamInviteId, TeamRole, UserId, UserStatus};
use axon_data::audit::AuditEvent;
use axon_data::invites::{self, InviteRow, NewInvite, OpenInvite};
use axon_data::teams::{self, MemberRow, Membership, OwnerlessTeam, TeamRow};
use axon_data::tokens;
use axon_data::users;
use axon_data::{DataError, LOCAL_ISSUER, Pagination, ResultSet};
use secrecy::{ExposeSecret, SecretString};
use sqlx::PgTransaction;
use time::{Duration, OffsetDateTime};
use tracing::instrument;

use crate::codes::{generate_invite_code, has_invite_shape, hash_secret};
use crate::names::clean_name;
use crate::principal::{ensure_acting_admin, ensure_active_user, ensure_not_disabled_user};
use crate::{AuthContext, Principal, ServiceError, emails_match};

/// How long an invite stays open.
pub const INVITE_LIFETIME: Duration = Duration::days(7);

/// The longest email an invite is restricted to, in characters.
const MAX_EMAIL_CHARS: usize = 320;

/// The SQLSTATE `foreign_key_violation`.
const FOREIGN_KEY_VIOLATION: &str = "23503";

/// A team as one of its members sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamDetail {
    pub team: TeamRow,
    /// The role of the caller.
    pub role: TeamRole,
    pub members: Vec<MemberRow>,
}

/// An invite as it was just made: its row, and the code, which is not stored.
#[derive(Debug)]
pub struct CreatedInvite {
    pub invite: InviteRow,
    pub code: SecretString,
}

/// What a holder of an invite code may see before joining.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvitePreview {
    pub team_id: TeamId,
    pub team_name: String,
    pub expires_at: OffsetDateTime,
}

/// The team service.
pub struct Teams {
    ctx: AuthContext,
}

impl Teams {
    #[must_use]
    pub fn new(ctx: AuthContext) -> Self {
        Self { ctx }
    }

    /// The teams `p` belongs to, by name.
    ///
    /// # Errors
    ///
    /// [`ServiceError::AccountPending`] or [`ServiceError::AccountDisabled`] for an account that is
    /// not active, and [`ServiceError::Unavailable`] or [`ServiceError::Internal`] when the database
    /// fails.
    pub async fn list(&self, p: &Principal) -> Result<Vec<Membership>, ServiceError> {
        p.require_active()?;
        let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
        Ok(teams::memberships(&mut conn, p.user_id).await?)
    }

    /// Makes a team named `name` (trimmed) with `p` as its owner.
    ///
    /// # Errors
    ///
    /// As [`Teams::list`]; [`ServiceError::Validation`] for a bad name; [`ServiceError::NotFound`]
    /// when the user was deleted since they authenticated.
    pub async fn create(&self, p: &Principal, name: &str) -> Result<TeamRow, ServiceError> {
        p.require_active()?;
        let name = clean_name(name)?;
        let id = TeamId::generate(&*self.ctx.ids);
        let mut tx = self.ctx.pool.begin().await.map_err(DataError::from)?;
        let row = teams::create(&mut tx, id, name, p.user_id)
            .await
            .map_err(missing_user)?;
        // The membership took only a share of the user row, which a disabling does not wait for:
        // read the user as the commit will leave them.
        ensure_active_user(&mut tx, p.user_id).await?;
        let event = AuditEvent::TeamCreated {
            actor: p.user_id,
            team: id,
        };
        self.ctx.audit.record(&mut tx, &event).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(row)
    }

    /// The team `team` with its members. Its three reads are not one snapshot.
    ///
    /// # Errors
    ///
    /// As [`Teams::list`]; [`ServiceError::NotFound`] unless `p` is a member.
    pub async fn get(&self, p: &Principal, team: TeamId) -> Result<TeamDetail, ServiceError> {
        p.require_active()?;
        let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
        let role = teams::member_role(&mut conn, team, p.user_id)
            .await?
            .ok_or(ServiceError::NotFound)?;
        let row = teams::get(&mut conn, team)
            .await?
            .ok_or(ServiceError::NotFound)?;
        let members = teams::members(&mut conn, team).await?;
        Ok(TeamDetail {
            team: row,
            role,
            members,
        })
    }

    /// Gives `team` another name, trimmed.
    ///
    /// # Errors
    ///
    /// As [`Teams::list`]; [`ServiceError::Validation`] for a bad name; [`ServiceError::NotFound`]
    /// unless `p` is a member; [`ServiceError::Forbidden`] unless `p` is an owner.
    pub async fn rename(
        &self,
        p: &Principal,
        team: TeamId,
        name: &str,
    ) -> Result<TeamRow, ServiceError> {
        p.require_active()?;
        let name = clean_name(name)?;
        let mut tx = self.ctx.pool.begin().await.map_err(DataError::from)?;
        self.lock_owner(&mut tx, team, p.user_id).await?;
        let row = teams::rename(&mut tx, team, name)
            .await?
            .ok_or(ServiceError::NotFound)?;
        let event = AuditEvent::TeamRenamed {
            actor: p.user_id,
            team,
        };
        self.ctx.audit.record(&mut tx, &event).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(row)
    }

    /// Deletes `team` with everything it owns, if `confirm_name` is exactly its name.
    ///
    /// # Errors
    ///
    /// As [`Teams::rename`]; [`ServiceError::Validation`] for a wrong confirmation.
    pub async fn delete(
        &self,
        p: &Principal,
        team: TeamId,
        confirm_name: &str,
    ) -> Result<(), ServiceError> {
        p.require_active()?;
        let mut tx = self.ctx.pool.begin().await.map_err(DataError::from)?;
        self.lock_owner(&mut tx, team, p.user_id).await?;
        self.delete_team(&mut tx, p.user_id, team, confirm_name)
            .await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(())
    }

    /// One page of the teams with no active owner, by name and then by id, each with its owners and
    /// active members.
    ///
    /// # Errors
    ///
    /// [`ServiceError::Forbidden`] and the account errors of a caller who is not an active admin,
    /// [`ServiceError::Validation`] for a page out of range, and [`ServiceError::Unavailable`] or
    /// [`ServiceError::Internal`] when the database fails.
    pub async fn list_ownerless(
        &self,
        p: &Principal,
        page: Pagination,
    ) -> Result<ResultSet<OwnerlessTeam>, ServiceError> {
        p.require_admin()?;
        let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
        Ok(teams::list_ownerless(&mut conn, page, self.ctx.counts_local_user()).await?)
    }

    /// Makes the active member `user` an owner of `team`, which must have no active owner.
    ///
    /// # Errors
    ///
    /// As [`Teams::list_ownerless`], with [`ServiceError::NotFound`] when the team does not exist or
    /// `user` is not a member (or is hidden from admin routes), [`ServiceError::Conflict`] when the
    /// team has an active owner or is owned by the local user of `api_key` mode and has no active
    /// member besides it, and [`ServiceError::Validation`] for a user who is not active.
    pub async fn make_owner(
        &self,
        p: &Principal,
        team: TeamId,
        user: UserId,
    ) -> Result<(), ServiceError> {
        p.require_admin()?;
        let mut tx = self.ctx.pool.begin().await.map_err(DataError::from)?;
        self.lock_ownerless(&mut tx, p, team).await?;
        teams::member_role(&mut tx, team, user)
            .await?
            .ok_or(ServiceError::NotFound)?;
        let target = users::get_visible(&mut tx, user)
            .await?
            .ok_or(ServiceError::NotFound)?;
        ensure_can_own(&target)?;
        if !teams::set_member_role(&mut tx, team, user, TeamRole::Owner).await? {
            return Err(ServiceError::NotFound);
        }
        // An owner who passes `ensure_can_own` would be an active owner, which `lock_ownerless`
        // excludes, so the member's role is `Member`. The local user, the one active owner who
        // might not count, is hidden by `users::get_visible`.
        let event = AuditEvent::TeamRoleChanged {
            actor: p.user_id,
            team,
            user,
            from: TeamRole::Member,
            to: TeamRole::Owner,
        };
        self.ctx.audit.record(&mut tx, &event).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(())
    }

    /// Makes an owner of a team without an active owner a member again, and revokes the invites they
    /// made for it. It never checks for another owner: `lock_ownerless` has shown that no owner
    /// counts, so the team loses nobody who could manage it.
    ///
    /// # Errors
    ///
    /// As [`Teams::list_ownerless`], with [`ServiceError::NotFound`] when the team does not exist or
    /// `user` is not an owner (or is hidden from admin routes), and [`ServiceError::Conflict`] when
    /// the team has an active owner, or is owned by the local user of `api_key` mode and has no
    /// active member besides it.
    pub async fn remove_owner(
        &self,
        p: &Principal,
        team: TeamId,
        user: UserId,
    ) -> Result<(), ServiceError> {
        p.require_admin()?;
        let mut tx = self.ctx.pool.begin().await.map_err(DataError::from)?;
        self.lock_ownerless(&mut tx, p, team).await?;
        users::get_visible(&mut tx, user)
            .await?
            .ok_or(ServiceError::NotFound)?;
        if teams::member_role(&mut tx, team, user).await? != Some(TeamRole::Owner) {
            return Err(ServiceError::NotFound);
        }
        if !teams::set_member_role(&mut tx, team, user, TeamRole::Member).await? {
            return Err(ServiceError::NotFound);
        }
        self.revoke_invites_of(&mut tx, p.user_id, team, user)
            .await?;
        let event = AuditEvent::TeamRoleChanged {
            actor: p.user_id,
            team,
            user,
            from: TeamRole::Owner,
            to: TeamRole::Member,
        };
        self.ctx.audit.record(&mut tx, &event).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(())
    }

    /// Deletes `team` with everything it owns, which must have no active owner, if `confirm_name` is
    /// exactly its name.
    ///
    /// # Errors
    ///
    /// As [`Teams::list_ownerless`], with [`ServiceError::NotFound`] when the team does not exist,
    /// [`ServiceError::Conflict`] when it has an active owner, or is owned by the local user of
    /// `api_key` mode, and [`ServiceError::Validation`] for a wrong confirmation.
    pub async fn delete_ownerless(
        &self,
        p: &Principal,
        team: TeamId,
        confirm_name: &str,
    ) -> Result<(), ServiceError> {
        p.require_admin()?;
        let mut tx = self.ctx.pool.begin().await.map_err(DataError::from)?;
        self.lock_ownerless(&mut tx, p, team).await?;
        if teams::owned_by_local_user(&mut tx, team).await? {
            return Err(ServiceError::Conflict);
        }
        self.delete_team(&mut tx, p.user_id, team, confirm_name)
            .await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(())
    }

    /// The invites of `team` that are open, the newest first.
    ///
    /// # Errors
    ///
    /// As [`Teams::rename`], without the name.
    pub async fn list_invites(
        &self,
        p: &Principal,
        team: TeamId,
    ) -> Result<Vec<InviteRow>, ServiceError> {
        p.require_active()?;
        let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
        match teams::member_role(&mut conn, team, p.user_id).await? {
            None => return Err(ServiceError::NotFound),
            Some(TeamRole::Member) => return Err(ServiceError::Forbidden),
            Some(TeamRole::Owner) => {}
        }
        Ok(invites::list_open(&mut conn, team, self.ctx.clock.now()).await?)
    }

    /// Makes an invite into `team`, open for [`INVITE_LIFETIME`], and restricted to `email` (trimmed)
    /// when one is given.
    ///
    /// # Errors
    ///
    /// As [`Teams::rename`], with [`ServiceError::Validation`] for an email that is too long or has
    /// no `@` with text on both sides, and [`ServiceError::Code`] when the code cannot be made.
    #[instrument(skip_all)]
    pub async fn create_invite(
        &self,
        p: &Principal,
        team: TeamId,
        email: Option<&str>,
    ) -> Result<CreatedInvite, ServiceError> {
        p.require_active()?;
        // Before anything is validated: someone who is no member learns nothing about the team, not
        // even from the shape of their request. `invites::create` checks again under its locks.
        let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
        match teams::member_role(&mut conn, team, p.user_id).await? {
            None => return Err(ServiceError::NotFound),
            Some(TeamRole::Member) => return Err(ServiceError::Forbidden),
            Some(TeamRole::Owner) => {}
        }
        drop(conn);
        let email = email.map(clean_email).transpose()?;
        let (code, hash) = generate_invite_code()?;
        let new = NewInvite {
            id: TeamInviteId::generate(&*self.ctx.ids),
            team_id: team,
            code_hash: &hash,
            email: email.map(str::to_owned),
            created_by: p.user_id,
            expires_at: self.ctx.clock.now() + INVITE_LIFETIME,
        };
        let mut tx = self.ctx.pool.begin().await.map_err(DataError::from)?;
        let Some(invite) = invites::create(&mut tx, &new).await? else {
            // The team is gone, or the caller is not its owner (any more). Nothing was written.
            tx.rollback().await.map_err(DataError::from)?;
            let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
            return Err(
                match teams::member_role(&mut conn, team, p.user_id).await? {
                    None => ServiceError::NotFound,
                    Some(_) => ServiceError::Forbidden,
                },
            );
        };
        // `invites::create` queued for the team and the user row; what it found may be older than the
        // principal.
        ensure_active_user(&mut tx, p.user_id).await?;
        let event = AuditEvent::TeamInviteCreated {
            actor: p.user_id,
            team,
            invite: invite.id,
        };
        self.ctx.audit.record(&mut tx, &event).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(CreatedInvite { invite, code })
    }

    /// Revokes the open invite `invite` of `team`.
    ///
    /// # Errors
    ///
    /// As [`Teams::rename`], without the name; [`ServiceError::NotFound`] too when the team has no
    /// such open invite.
    pub async fn revoke_invite(
        &self,
        p: &Principal,
        team: TeamId,
        invite: TeamInviteId,
    ) -> Result<(), ServiceError> {
        p.require_active()?;
        let mut tx = self.ctx.pool.begin().await.map_err(DataError::from)?;
        self.lock_owner(&mut tx, team, p.user_id).await?;
        if !invites::revoke(&mut tx, team, invite, self.ctx.clock.now()).await? {
            return Err(ServiceError::NotFound);
        }
        let event = AuditEvent::TeamInviteRevoked {
            actor: p.user_id,
            team,
            invite,
        };
        self.ctx.audit.record(&mut tx, &event).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(())
    }

    /// What the invite `code` leads into, for someone who has not joined yet. A pending user may
    /// ask.
    ///
    /// # Errors
    ///
    /// [`ServiceError::AccountDisabled`] for a disabled account; [`ServiceError::InviteInvalid`]
    /// for a code that is malformed, unknown, expired, used or revoked, or restricted to an email
    /// that `p` does not have verified; and [`ServiceError::Unavailable`] or
    /// [`ServiceError::Internal`] when the database fails.
    #[instrument(skip_all)]
    pub async fn inspect_invite(
        &self,
        p: &Principal,
        code: &SecretString,
    ) -> Result<InvitePreview, ServiceError> {
        let open = self.open_invite(p, code).await?;
        Ok(InvitePreview {
            team_id: open.invite.team_id,
            team_name: open.team_name,
            expires_at: open.invite.expires_at,
        })
    }

    /// Joins the team the invite `code` leads into, as a member. A pending user joins and stays
    /// pending.
    ///
    /// # Errors
    ///
    /// As [`Teams::inspect_invite`], with the email restriction checked against the stored user as
    /// well as against `p`; [`ServiceError::Conflict`] when `p` is a member already, in
    /// which case the code stays unused; [`ServiceError::NotFound`] when the user was deleted since
    /// they authenticated.
    #[instrument(skip_all)]
    pub async fn redeem_invite(
        &self,
        p: &Principal,
        code: &SecretString,
    ) -> Result<Membership, ServiceError> {
        let open = self.open_invite(p, code).await?;
        let invite = open.invite.id;
        let team = open.invite.team_id;
        let mut tx = self.ctx.pool.begin().await.map_err(DataError::from)?;
        let redeemed = invites::redeem(&mut tx, invite, p.user_id, self.ctx.clock.now())
            .await
            .map_err(missing_user)?;
        if !redeemed {
            tx.rollback().await.map_err(DataError::from)?;
            return Err(ServiceError::InviteInvalid);
        }
        // Not added: `p` is a member already. Rolling back leaves the code unused.
        if !teams::add_member(&mut tx, team, p.user_id, TeamRole::Member).await? {
            tx.rollback().await.map_err(DataError::from)?;
            return Err(ServiceError::Conflict);
        }
        // A pending user may join, so only a disabled account is refused. The email restriction is
        // checked again against the stored row: the principal is a cache copy, and a profile change
        // evicts no cache, so an address lost since then must not still open the invite.
        let user = ensure_not_disabled_user(&mut tx, p.user_id).await?;
        if !email_allows(
            open.invite.email.as_deref(),
            user.email_verified,
            user.email.as_deref(),
        ) {
            tx.rollback().await.map_err(DataError::from)?;
            return Err(ServiceError::InviteInvalid);
        }
        let row = teams::get(&mut tx, team)
            .await?
            .ok_or(ServiceError::InviteInvalid)?;
        let event = AuditEvent::TeamMemberJoined {
            user: p.user_id,
            team,
            invite,
        };
        self.ctx.audit.record(&mut tx, &event).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(Membership {
            team: row,
            role: TeamRole::Member,
            invited_by: Some(open.invite.created_by),
        })
    }

    /// Gives the member `user` of `team` the role `role`. The role they have already is no change
    /// and records nothing. An owner made a member loses the open invites they made for the team.
    ///
    /// # Errors
    ///
    /// As [`Teams::rename`], without the name; [`ServiceError::NotFound`] too when `user` is not a
    /// member; [`ServiceError::Validation`] for a user who is not active made an owner, or for the
    /// local user of `api_key` mode made an owner in `oidc` mode; [`ServiceError::LastTeamOwner`]
    /// for the only active owner made a member (in `oidc` mode the local user of `api_key` mode
    /// does not count).
    pub async fn set_member_role(
        &self,
        p: &Principal,
        team: TeamId,
        user: UserId,
        role: TeamRole,
    ) -> Result<(), ServiceError> {
        p.require_active()?;
        let include_local = self.ctx.counts_local_user();
        let mut tx = self.ctx.pool.begin().await.map_err(DataError::from)?;
        self.lock_owner(&mut tx, team, p.user_id).await?;
        let from = teams::member_role(&mut tx, team, user)
            .await?
            .ok_or(ServiceError::NotFound)?;
        if from == role {
            return Ok(());
        }
        match role {
            TeamRole::Owner => {
                let target = users::get(&mut tx, user)
                    .await?
                    .ok_or(ServiceError::NotFound)?;
                if !include_local && target.issuer == LOCAL_ISSUER {
                    return Err(ServiceError::Validation(
                        "the local user cannot own a team in this mode",
                    ));
                }
                ensure_can_own(&target)?;
            }
            TeamRole::Member => {
                // `user` is an owner, so the team needs another one that counts.
                if !teams::has_active_owner(&mut tx, team, user, include_local).await? {
                    return Err(ServiceError::LastTeamOwner);
                }
            }
        }
        if !teams::set_member_role(&mut tx, team, user, role).await? {
            return Err(ServiceError::NotFound);
        }
        if role == TeamRole::Member {
            self.revoke_invites_of(&mut tx, p.user_id, team, user)
                .await?;
        }
        let event = AuditEvent::TeamRoleChanged {
            actor: p.user_id,
            team,
            user,
            from,
            to: role,
        };
        self.ctx.audit.record(&mut tx, &event).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(())
    }

    /// Removes the member `user` from `team`: `p` leaving when `user` is `p`, any member may, and
    /// otherwise an owner removing someone. The open invites `user` made for the team are revoked.
    ///
    /// # Errors
    ///
    /// As [`Teams::set_member_role`], with [`ServiceError::LastTeamOwner`] for the only active owner
    /// removed, or leaving (in `oidc` mode the local user of `api_key` mode does not count, unless
    /// the team goes back to it).
    pub async fn remove_member(
        &self,
        p: &Principal,
        team: TeamId,
        user: UserId,
    ) -> Result<(), ServiceError> {
        p.require_active()?;
        let leaving = user == p.user_id;
        let mut tx = self.ctx.pool.begin().await.map_err(DataError::from)?;
        let caller = self.lock_member(&mut tx, team, p.user_id).await?;
        if !leaving && caller != TeamRole::Owner {
            return Err(ServiceError::Forbidden);
        }
        let role = teams::member_role(&mut tx, team, user)
            .await?
            .ok_or(ServiceError::NotFound)?;
        if role == TeamRole::Owner
            && !teams::has_active_owner(&mut tx, team, user, self.ctx.counts_local_user()).await?
            && !teams::returns_to_local_user(&mut tx, team, user).await?
        {
            return Err(ServiceError::LastTeamOwner);
        }
        let live_tokens =
            tokens::list_live_for_member(&mut tx, team, user, self.ctx.clock.now()).await?;
        if !teams::remove_member(&mut tx, team, user).await? {
            return Err(ServiceError::NotFound);
        }
        for token in live_tokens {
            let event = AuditEvent::GatewayTokenRevoked {
                actor: p.user_id,
                user,
                team: Some(team),
                token,
            };
            self.ctx.audit.record(&mut tx, &event).await?;
        }
        self.revoke_invites_of(&mut tx, p.user_id, team, user)
            .await?;
        let event = if leaving {
            AuditEvent::TeamMemberLeft { user, team }
        } else {
            AuditEvent::TeamMemberRemoved {
                actor: p.user_id,
                team,
                user,
            }
        };
        self.ctx.audit.record(&mut tx, &event).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(())
    }

    /// Takes the lock of `team` and returns the role `user` has in it, as it stands once the lock is
    /// held. [`ServiceError::NotFound`] when there is no such team or `user` is not a member, and
    /// [`ServiceError::AccountPending`] or [`ServiceError::AccountDisabled`] when `user` is not
    /// active now.
    async fn lock_member(
        &self,
        tx: &mut PgTransaction<'_>,
        team: TeamId,
        user: UserId,
    ) -> Result<TeamRole, ServiceError> {
        if !teams::lock(tx, team).await? {
            return Err(ServiceError::NotFound);
        }
        // The user as the committed state has them now, after the wait: an account disabled or
        // deleted while the call queued for the lock must not act. A plain read, so the lock order
        // (team, then user row) is kept.
        ensure_active_user(tx, user).await?;
        teams::member_role(tx, team, user)
            .await?
            .ok_or(ServiceError::NotFound)
    }

    /// [`Teams::lock_member`], and [`ServiceError::Forbidden`] unless the role is owner.
    async fn lock_owner(
        &self,
        tx: &mut PgTransaction<'_>,
        team: TeamId,
        user: UserId,
    ) -> Result<(), ServiceError> {
        match self.lock_member(tx, team, user).await? {
            TeamRole::Owner => Ok(()),
            TeamRole::Member => Err(ServiceError::Forbidden),
        }
    }

    /// Takes the admin lock, checks `p` is still an active admin, locks `team`, and refuses a team
    /// that is not ownerless. A team of the local user with no active OIDC member is a conflict
    /// too. Every enabling and disabling takes the admin lock too, so no owner is re-enabled
    /// between the check and the change.
    async fn lock_ownerless(
        &self,
        tx: &mut PgTransaction<'_>,
        p: &Principal,
        team: TeamId,
    ) -> Result<(), ServiceError> {
        users::lock_admins(tx).await?;
        ensure_acting_admin(tx, p.user_id).await?;
        if !teams::lock(tx, team).await? {
            return Err(ServiceError::NotFound);
        }
        if !teams::is_ownerless(tx, team, self.ctx.counts_local_user()).await? {
            return Err(ServiceError::Conflict);
        }
        Ok(())
    }

    /// Compares `confirm_name` with the team's name, deletes the team, and records the deletion. The
    /// caller has locked the team and checked that `actor` may delete it.
    async fn delete_team(
        &self,
        tx: &mut PgTransaction<'_>,
        actor: UserId,
        team: TeamId,
        confirm_name: &str,
    ) -> Result<(), ServiceError> {
        let row = teams::get(tx, team).await?.ok_or(ServiceError::NotFound)?;
        if confirm_name != row.name {
            return Err(ServiceError::Validation(
                "the confirmation is not the team name",
            ));
        }
        if !teams::delete(tx, team).await? {
            return Err(ServiceError::NotFound);
        }
        let event = AuditEvent::TeamDeleted { actor, team };
        self.ctx.audit.record(tx, &event).await?;
        Ok(())
    }

    /// Revokes the open invites `creator` made for `team`, each with an event by `actor`. The
    /// caller holds the team lock.
    async fn revoke_invites_of(
        &self,
        tx: &mut PgTransaction<'_>,
        actor: UserId,
        team: TeamId,
        creator: UserId,
    ) -> Result<(), ServiceError> {
        let revoked =
            invites::revoke_open_by_creator(tx, creator, Some(team), self.ctx.clock.now()).await?;
        for (invite, _) in revoked {
            let event = AuditEvent::TeamInviteRevoked {
                actor,
                team,
                invite,
            };
            self.ctx.audit.record(tx, &event).await?;
        }
        Ok(())
    }

    /// The invite `code` names, if it is open and `p` may use it. Every way of not being let in
    /// but a disabled account is [`ServiceError::InviteInvalid`], so the answer does not say which.
    async fn open_invite(
        &self,
        p: &Principal,
        code: &SecretString,
    ) -> Result<OpenInvite, ServiceError> {
        if p.status == UserStatus::Disabled {
            return Err(ServiceError::AccountDisabled);
        }
        let code = code.expose_secret();
        if !has_invite_shape(code) {
            return Err(ServiceError::InviteInvalid);
        }
        let hash = hash_secret(code)?;
        let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
        let open = invites::find_open_by_hash(&mut conn, &hash, self.ctx.clock.now())
            .await?
            .ok_or(ServiceError::InviteInvalid)?;
        if !email_allows(
            open.invite.email.as_deref(),
            p.email_verified,
            p.email.as_deref(),
        ) {
            return Err(ServiceError::InviteInvalid);
        }
        Ok(open)
    }
}

/// Refuses a user who is not active as a team owner.
fn ensure_can_own(user: &users::UserRow) -> Result<(), ServiceError> {
    if user.status == UserStatus::Active {
        Ok(())
    } else {
        Err(ServiceError::Validation(
            "only an active user can own a team",
        ))
    }
}

/// Whether a user with `email`, verified or not, may use an invite `restricted_to` an address: any
/// user when the invite names none, else only one who has that address verified.
fn email_allows(restricted_to: Option<&str>, verified: bool, email: Option<&str>) -> bool {
    restricted_to.is_none_or(|restricted_to| {
        verified && email.is_some_and(|email| emails_match(email, restricted_to))
    })
}

/// `email` trimmed, if it is at most 320 characters and has one `@` with text on both sides.
fn clean_email(email: &str) -> Result<&str, ServiceError> {
    let email = email.trim();
    if email.chars().count() > MAX_EMAIL_CHARS {
        return Err(ServiceError::Validation("the email is too long"));
    }
    match email.split_once('@') {
        Some((local, domain))
            if !local.is_empty() && !domain.is_empty() && !domain.contains('@') =>
        {
            Ok(email)
        }
        _ => Err(ServiceError::Validation("the email is not an address")),
    }
}

/// Turns the refusal of a row that refers to a user who is gone, for a principal cached before the
/// deletion, into [`ServiceError::NotFound`]. Any other error stays what it is.
fn missing_user(error: DataError) -> ServiceError {
    match &error {
        DataError::Query(source) if source.code() == Some(FOREIGN_KEY_VIOLATION) => {
            ServiceError::NotFound
        }
        _ => error.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emails_are_trimmed_and_need_text_around_one_at() {
        assert_eq!(clean_email("  a@b.test ").unwrap(), "a@b.test");
        let long = format!("{}@b.test", "a".repeat(313));
        assert_eq!(long.chars().count(), 320);
        assert!(clean_email(&long).is_ok());
        for bad in [
            "",
            "   ",
            "a",
            "@b.test",
            "a@",
            "a@@b.test",
            "a@b@c",
            &format!("{}@b.test", "a".repeat(314)),
        ] {
            assert!(
                matches!(clean_email(bad), Err(ServiceError::Validation(_))),
                "{bad:?}"
            );
        }
    }
}
