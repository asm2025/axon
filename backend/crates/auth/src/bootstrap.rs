//! Who becomes the first admin: the rule of `auth.bootstrap`, applied only while there is none.

use axon_config::{AuthMode, AuthSettings, BootstrapSettings, Environment};
use axon_core::{UserId, UserRole, UserStatus};
use axon_data::DataError;
use axon_data::audit::AuditEvent;
use axon_data::users::{self, Profile, UserRow};
use sqlx::{PgPool, PgTransaction};

use crate::{AuthContext, emails_match};

/// Whether `rule` names the user with `subject` and `profile`. A subject must be equal; an email
/// must be verified, and is compared without regard to case.
pub(crate) fn matches(rule: &BootstrapSettings, subject: &str, profile: &Profile) -> bool {
    let by_subject = rule.admin_subject.as_deref() == Some(subject);
    let by_email = rule.admin_email.as_deref().is_some_and(|admin| {
        profile.email_verified
            && profile
                .email
                .as_deref()
                .is_some_and(|email| emails_match(admin, email))
    });
    by_subject || by_email
}

/// Takes the admin lock until `tx` ends, and says whether there is no active admin who can sign in
/// through the identity provider.
pub(crate) async fn lock_vacancy(tx: &mut PgTransaction<'_>) -> Result<bool, DataError> {
    users::lock_admins(tx).await?;
    Ok(users::count_active_admins(tx, false).await? == 0)
}

/// Makes the `pending` user an active admin, if there still is no admin. `None` when there is one, or
/// the user is gone or no longer `pending`. The caller has checked that the rule names the user.
pub(crate) async fn promote(ctx: &AuthContext, user: UserId) -> Result<Option<UserRow>, DataError> {
    let mut tx = ctx.pool.begin().await?;
    if !lock_vacancy(&mut tx).await? {
        return Ok(None);
    }
    let pending = users::get(&mut tx, user)
        .await?
        .is_some_and(|row| row.status == UserStatus::Pending);
    if !pending {
        return Ok(None);
    }
    users::set_status(&mut tx, user, UserStatus::Active).await?;
    let Some(admin) = users::set_role(&mut tx, user, UserRole::Admin).await? else {
        return Ok(None);
    };
    ctx.audit
        .record(&mut tx, &AuditEvent::BootstrapAdminGranted { user })
        .await?;
    tx.commit().await?;
    Ok(Some(admin))
}

/// Why this deployment must not start.
#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    #[error(
        "no active admin exists and auth.bootstrap names none; set auth.bootstrap.admin_email or \
         admin_subject"
    )]
    NoAdmin,
    #[error("cannot check for an active admin")]
    Data(#[source] DataError),
}

/// Refuses a `qa` or `production` deployment in `oidc` mode that nobody could administer: it has no
/// active admin, and its bootstrap rule names nobody.
///
/// # Errors
///
/// [`StartupError::NoAdmin`], or [`StartupError::Data`] when the admins cannot be counted.
pub async fn startup_admin_check(
    pool: &PgPool,
    settings: &AuthSettings,
    environment: Environment,
) -> Result<(), StartupError> {
    let rule = &settings.bootstrap;
    let named = [&rule.admin_email, &rule.admin_subject]
        .into_iter()
        .flatten()
        .any(|value| !value.trim().is_empty());
    let checked = matches!(environment, Environment::Qa | Environment::Production);
    if !checked || settings.mode != AuthMode::Oidc || named {
        return Ok(());
    }
    let admins = async {
        let mut conn = pool.acquire().await?;
        users::count_active_admins(&mut conn, false).await
    };
    match admins.await {
        Ok(0) => Err(StartupError::NoAdmin),
        Ok(_) => Ok(()),
        Err(error) => Err(StartupError::Data(error)),
    }
}
