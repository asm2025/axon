//! The users: a user's own profile and deletion, and what an admin does to others.
//!
//! Everything that can leave the deployment without an active admin, or remove a user, takes the
//! admin lock first and reads the target afterwards, so each check sees what the previous holder
//! committed. The lock order is the one of `axon-data`: the admin lock, the teams of the user, the
//! user row, then the other rows.

use axon_config::AuthMode;
use axon_core::{TeamId, UserId, UserRole, UserStatus};
use axon_data::audit::{AuditEvent, AuditFilter, AuditRecord};
use axon_data::teams::{self, Membership};
use axon_data::users::{self, UserFilter, UserRow};
use axon_data::{DataError, Pagination, ResultSet};
use sqlx::PgTransaction;

use crate::{AuthContext, Principal, ServiceError};

/// A user and the teams they belong to, as the user sees themselves.
#[derive(Debug)]
pub struct Me {
    pub user: UserRow,
    pub teams: Vec<Membership>,
}

/// A user and the teams they belong to, as an admin sees them.
#[derive(Debug)]
pub struct UserDetail {
    pub user: UserRow,
    pub teams: Vec<Membership>,
}

/// What an admin changes about a user. At least one field must be set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UserPatch {
    pub role: Option<UserRole>,
    pub status: Option<UserStatus>,
}

/// The user service.
pub struct Users {
    ctx: AuthContext,
}

impl Users {
    #[must_use]
    pub fn new(ctx: AuthContext) -> Self {
        Self { ctx }
    }

    /// The user `p` is, with their teams. A pending user may ask.
    ///
    /// # Errors
    ///
    /// [`ServiceError::AccountDisabled`] for a disabled account, [`ServiceError::NotFound`] when the
    /// row is gone, and [`ServiceError::Unavailable`] or [`ServiceError::Internal`] when the database
    /// fails.
    pub async fn me(&self, p: &Principal) -> Result<Me, ServiceError> {
        if p.status == UserStatus::Disabled {
            return Err(ServiceError::AccountDisabled);
        }
        let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
        let user = users::get(&mut conn, p.user_id)
            .await?
            .ok_or(ServiceError::NotFound)?;
        let teams = teams::memberships(&mut conn, p.user_id).await?;
        Ok(Me { user, teams })
    }

    /// Deletes the account of `p`, if `confirm_display_name` is exactly the display name stored
    /// now. Not available in `api_key` mode, whose one user is the local admin.
    ///
    /// # Errors
    ///
    /// [`ServiceError::AccountPending`] or [`ServiceError::AccountDisabled`] for an account that is
    /// not active, [`ServiceError::Forbidden`] in `api_key` mode, [`ServiceError::Validation`] for a
    /// wrong confirmation, [`ServiceError::LastAdmin`] for the only active admin,
    /// [`ServiceError::SoleTeamOwner`] while a team has no other active owner,
    /// [`ServiceError::Busy`] when
    /// the user's teams kept changing, [`ServiceError::NotFound`] when the row is gone, and
    /// [`ServiceError::Unavailable`] or [`ServiceError::Internal`] when the database fails.
    pub async fn delete_me(
        &self,
        p: &Principal,
        confirm_display_name: &str,
    ) -> Result<(), ServiceError> {
        p.require_active()?;
        if self.ctx.settings.mode == AuthMode::ApiKey {
            return Err(ServiceError::Forbidden);
        }
        self.delete_user(p.user_id, p.user_id, Some(confirm_display_name))
            .await
    }

    /// One page of the users `filter` selects.
    ///
    /// # Errors
    ///
    /// [`ServiceError::Forbidden`] and the account errors of a caller who is not an active admin,
    /// and [`ServiceError::Unavailable`] or [`ServiceError::Internal`] when the database fails.
    pub async fn list(
        &self,
        p: &Principal,
        filter: &UserFilter,
        page: Pagination,
    ) -> Result<ResultSet<UserRow>, ServiceError> {
        p.require_admin()?;
        let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
        Ok(users::list(&mut conn, filter, page).await?)
    }

    /// The user `id` with their teams.
    ///
    /// # Errors
    ///
    /// As [`Users::list`]; [`ServiceError::NotFound`] for no such user, the tombstone and the local
    /// user.
    pub async fn get(&self, p: &Principal, id: UserId) -> Result<UserDetail, ServiceError> {
        p.require_admin()?;
        let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
        let user = users::get_visible(&mut conn, id)
            .await?
            .ok_or(ServiceError::NotFound)?;
        let teams = teams::memberships(&mut conn, id).await?;
        Ok(UserDetail { user, teams })
    }

    /// Changes the status or the role of the user `id`. A patch with both applies the status first,
    /// and the role check sees the new status.
    ///
    /// Status: `pending` to `active` (an approval), `pending` to `disabled` and `active` to
    /// `disabled` (a disabling), `disabled` to `active` (an enabling); any other pair is refused,
    /// the same status again too. Role: only an `active` or `disabled` user has one changed, and
    /// the role they have already is no change and records nothing.
    ///
    /// # Errors
    ///
    /// As [`Users::list`]; [`ServiceError::NotFound`] as for [`Users::get`];
    /// [`ServiceError::Validation`] for an empty patch, a transition that is not allowed or a role
    /// on a pending user; [`ServiceError::LastAdmin`] when the change would leave no active admin.
    pub async fn update(
        &self,
        p: &Principal,
        id: UserId,
        patch: &UserPatch,
    ) -> Result<UserRow, ServiceError> {
        p.require_admin()?;
        if patch.role.is_none() && patch.status.is_none() {
            return Err(ServiceError::Validation("the patch changes nothing"));
        }
        let mut tx = self.ctx.pool.begin().await.map_err(DataError::from)?;
        users::lock_admins(&mut tx).await?;
        let before = users::get_visible(&mut tx, id)
            .await?
            .ok_or(ServiceError::NotFound)?;

        let mut events = Vec::new();
        let mut status = before.status;
        if let Some(to) = patch.status {
            events.push(match (before.status, to) {
                (UserStatus::Pending, UserStatus::Active) => AuditEvent::UserApproved {
                    actor: p.user_id,
                    user: id,
                },
                (UserStatus::Pending | UserStatus::Active, UserStatus::Disabled) => {
                    AuditEvent::UserDisabled {
                        actor: p.user_id,
                        user: id,
                    }
                }
                (UserStatus::Disabled, UserStatus::Active) => AuditEvent::UserEnabled {
                    actor: p.user_id,
                    user: id,
                },
                _ => {
                    return Err(ServiceError::Validation(
                        "the status cannot change that way",
                    ));
                }
            });
            status = to;
        }
        let mut role = before.role;
        if let Some(to) = patch.role {
            if status == UserStatus::Pending {
                return Err(ServiceError::Validation(
                    "the role of a user who awaits approval cannot change",
                ));
            }
            if to != before.role {
                events.push(AuditEvent::RoleChanged {
                    actor: p.user_id,
                    user: id,
                    from: before.role,
                    to,
                });
                role = to;
            }
        }

        let was_active_admin =
            before.role == UserRole::Admin && before.status == UserStatus::Active;
        let stays_active_admin = role == UserRole::Admin && status == UserStatus::Active;
        if was_active_admin && !stays_active_admin {
            self.ensure_another_admin(&mut tx).await?;
        }
        Self::ensure_acting_admin(&mut tx, p.user_id).await?;

        let mut after = before;
        if status != after.status {
            after = users::set_status(&mut tx, id, status)
                .await?
                .ok_or(ServiceError::NotFound)?;
        }
        if role != after.role {
            after = users::set_role(&mut tx, id, role)
                .await?
                .ok_or(ServiceError::NotFound)?;
        }
        for event in &events {
            self.ctx.audit.record(&mut tx, event).await?;
        }
        tx.commit().await.map_err(DataError::from)?;
        Ok(after)
    }

    /// Deletes the user `id`: their teams are left only where another owner remains, the invites
    /// they made are revoked, what they created for others passes to the tombstone user, and their
    /// tokens go with them.
    ///
    /// # Errors
    ///
    /// As [`Users::update`] for the caller and the target; [`ServiceError::Validation`] when `id` is
    /// the caller's own (an account is deleted through [`Users::delete_me`]);
    /// [`ServiceError::LastAdmin`]; [`ServiceError::SoleTeamOwner`] while a team has no other
    /// active owner; [`ServiceError::Busy`] when the user's teams kept changing.
    pub async fn delete(&self, p: &Principal, id: UserId) -> Result<(), ServiceError> {
        p.require_admin()?;
        if id == p.user_id {
            return Err(ServiceError::Validation(
                "delete your own account through your profile",
            ));
        }
        self.delete_user(p.user_id, id, None).await
    }

    /// One page of the audit log.
    ///
    /// # Errors
    ///
    /// As [`Users::list`].
    pub async fn audit(
        &self,
        p: &Principal,
        filter: &AuditFilter,
        page: Pagination,
    ) -> Result<ResultSet<AuditRecord>, ServiceError> {
        p.require_admin()?;
        let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
        Ok(self.ctx.audit.list(&mut conn, filter, page).await?)
    }

    /// Fails with [`ServiceError::LastAdmin`] unless an active admin besides the target remains.
    /// The caller holds the admin lock and the target is an active admin, counted here; the local
    /// user counts in `api_key` mode.
    async fn ensure_another_admin(&self, tx: &mut PgTransaction<'_>) -> Result<(), ServiceError> {
        let include_local = self.ctx.settings.mode == AuthMode::ApiKey;
        if users::count_active_admins(tx, include_local).await? > 1 {
            Ok(())
        } else {
            Err(ServiceError::LastAdmin)
        }
    }

    /// Fails unless `actor` is an active admin in the committed state. The principal behind a request
    /// is a copy cached up to a TTL, and the request may have queued on the admin lock behind the
    /// change that disabled or demoted its admin; the caller holds the lock, so the row read here is
    /// what everything after it in the transaction depends on. The caller runs it after the
    /// last-admin guard, so two admins who change each other at once still get
    /// [`ServiceError::LastAdmin`]. In `api_key` mode the actor is the local admin, who always passes.
    async fn ensure_acting_admin(
        tx: &mut PgTransaction<'_>,
        actor: UserId,
    ) -> Result<(), ServiceError> {
        // A row that is gone is not an admin.
        let row = users::get(tx, actor)
            .await?
            .ok_or(ServiceError::Forbidden)?;
        Principal::from(&row).require_admin()
    }

    /// The deletion of `target` by `actor`, in one transaction. `confirm` is the display name the
    /// deleted user must have given, compared with the row read under the locks.
    async fn delete_user(
        &self,
        actor: UserId,
        target: UserId,
        confirm: Option<&str>,
    ) -> Result<(), ServiceError> {
        let mut tx = self.ctx.pool.begin().await.map_err(DataError::from)?;
        users::lock_admins(&mut tx).await?;
        // The teams of the target and the target itself, in that order. From here no team gains or
        // loses an owner, and the target joins no team, until the transaction ends.
        teams::lock_for_member(&mut tx, target).await?;
        let user = users::get_visible(&mut tx, target)
            .await?
            .ok_or(ServiceError::NotFound)?;
        if let Some(confirm) = confirm {
            // The row may have changed since the principal was cached.
            match user.status {
                UserStatus::Active => {}
                UserStatus::Pending => return Err(ServiceError::AccountPending),
                UserStatus::Disabled => return Err(ServiceError::AccountDisabled),
            }
            if confirm != user.display_name {
                return Err(ServiceError::Validation(
                    "the confirmation is not the display name",
                ));
            }
        }
        if user.role == UserRole::Admin && user.status == UserStatus::Active {
            self.ensure_another_admin(&mut tx).await?;
        }
        if confirm.is_none() {
            // An admin's deletion of another user: the admin is the one the row says now.
            Self::ensure_acting_admin(&mut tx, actor).await?;
        }
        let sole: Vec<TeamId> = teams::sole_owned_by(&mut tx, target).await?;
        if !sole.is_empty() {
            return Err(ServiceError::SoleTeamOwner { teams: sole });
        }
        // The locks above are held, so this finds them held and returns at once.
        let revoked = users::delete(&mut tx, target, self.ctx.clock.now())
            .await?
            .ok_or(ServiceError::NotFound)?;
        for (invite, team) in revoked {
            let event = AuditEvent::TeamInviteRevoked {
                actor,
                team,
                invite,
            };
            self.ctx.audit.record(&mut tx, &event).await?;
        }
        let event = AuditEvent::UserDeleted {
            actor,
            user: target,
        };
        self.ctx.audit.record(&mut tx, &event).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(())
    }
}
