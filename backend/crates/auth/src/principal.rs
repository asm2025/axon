//! Who a verified credential stands for.

use axon_config::ClaimNames;
use axon_core::{Actor, UserId, UserRole, UserStatus};
use axon_data::users::{self, Profile, UserRow};
use serde_json::{Map, Value};
use sqlx::PgConnection;

use crate::ServiceError;

/// The user a request was authenticated as. It is a copy of the stored row, so what it may do is
/// checked with [`Principal::require_active`] and [`Principal::require_admin`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Principal {
    pub user_id: UserId,
    pub issuer: String,
    pub subject: String,
    pub role: UserRole,
    pub status: UserStatus,
    pub email: Option<String>,
    pub email_verified: bool,
    pub display_name: String,
}

impl From<&UserRow> for Principal {
    fn from(user: &UserRow) -> Self {
        Self {
            user_id: user.id,
            issuer: user.issuer.clone(),
            subject: user.subject.clone(),
            role: user.role,
            status: user.status,
            email: user.email.clone(),
            email_verified: user.email_verified,
            display_name: user.display_name.clone(),
        }
    }
}

impl Principal {
    /// The acting user, for the owner scope of a request.
    #[expect(clippy::disallowed_methods, reason = "a Principal is verified")]
    #[must_use]
    pub fn actor(&self) -> Actor {
        Actor::new(self.user_id, self.role)
    }

    /// Lets an active user pass.
    ///
    /// # Errors
    ///
    /// [`ServiceError::AccountPending`] or [`ServiceError::AccountDisabled`].
    pub fn require_active(&self) -> Result<(), ServiceError> {
        match self.status {
            UserStatus::Active => Ok(()),
            UserStatus::Pending => Err(ServiceError::AccountPending),
            UserStatus::Disabled => Err(ServiceError::AccountDisabled),
        }
    }

    /// Lets an active admin pass.
    ///
    /// # Errors
    ///
    /// What [`Principal::require_active`] returns, then [`ServiceError::Forbidden`].
    pub fn require_admin(&self) -> Result<(), ServiceError> {
        self.require_active()?;
        match self.role {
            UserRole::Admin => Ok(()),
            UserRole::Member => Err(ServiceError::Forbidden),
        }
    }
}

/// Fails unless `actor` is an active admin in the committed state. The principal behind a request
/// is a copy cached up to a TTL, and the request may have queued on the admin lock behind the
/// change that disabled or demoted its admin; the caller holds the admin lock, so the row read here
/// is what everything after it in the transaction depends on. [`crate::Users`] calls it after the
/// last-admin guard, so two admins who change each other at once still get
/// [`ServiceError::LastAdmin`]; the team methods have no such guard. In `api_key` mode the actor is
/// the local admin, who always passes.
///
/// # Errors
///
/// [`ServiceError::Forbidden`] for a user who is gone, not an admin, or not active, and the
/// database errors of [`users::get`].
pub(crate) async fn ensure_acting_admin(
    conn: &mut PgConnection,
    actor: UserId,
) -> Result<(), ServiceError> {
    // A row that is gone is not an admin.
    let row = users::get(conn, actor)
        .await?
        .ok_or(ServiceError::Forbidden)?;
    Principal::from(&row).require_admin()
}

/// Fails unless the user `id` is active in the committed state, read now. A principal is a cache
/// copy, so a service that writes on behalf of one calls this inside its transaction, once the lock
/// it may have queued on is held: a user disabled or deleted meanwhile must not act. It takes no
/// lock itself, so it fits anywhere in the lock order.
///
/// # Errors
///
/// [`ServiceError::AccountPending`] or [`ServiceError::AccountDisabled`] for an account that is not
/// active, [`ServiceError::NotFound`] when the row is gone, and [`ServiceError::Unavailable`] or
/// [`ServiceError::Internal`] when the database fails.
pub(crate) async fn ensure_active_user(
    conn: &mut PgConnection,
    id: UserId,
) -> Result<(), ServiceError> {
    let row = users::get(conn, id).await?.ok_or(ServiceError::NotFound)?;
    Principal::from(&row).require_active()
}

/// [`ensure_active_user`] for what a pending user may do too: it fails only for a disabled account
/// or a row that is gone, and returns the row it read.
///
/// # Errors
///
/// [`ServiceError::AccountDisabled`], [`ServiceError::NotFound`], and the database errors of
/// [`ensure_active_user`].
pub(crate) async fn ensure_not_disabled_user(
    conn: &mut PgConnection,
    id: UserId,
) -> Result<UserRow, ServiceError> {
    let row = users::get(conn, id).await?.ok_or(ServiceError::NotFound)?;
    match row.status {
        UserStatus::Disabled => Err(ServiceError::AccountDisabled),
        UserStatus::Pending | UserStatus::Active => Ok(row),
    }
}

/// The longest text claim that is kept, in characters: the longest email address.
pub(crate) const MAX_CLAIM_CHARS: usize = 320;

/// The claim `name` of `claims`, trimmed, unless it is missing, blank or not a string. A value that
/// cannot be stored is absent too: one holding a control character (Postgres refuses NUL in `text`,
/// and the others have no place in a name or an address) or longer than [`MAX_CLAIM_CHARS`].
pub(crate) fn text_claim<'a>(claims: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    claims
        .get(name)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| {
            !value.is_empty()
                && value.chars().count() <= MAX_CLAIM_CHARS
                && !value.chars().any(char::is_control)
        })
}

/// The claim `name` of `claims`, unless it is missing or not a boolean.
pub(crate) fn flag_claim(claims: &Map<String, Value>, name: &str) -> Option<bool> {
    claims.get(name).and_then(Value::as_bool)
}

/// The profile the `claims` of a token or of userinfo describe, read under the configured `names`.
/// A claim that is not a string, or is blank, is absent; `email_verified` counts only as `true`.
pub(crate) fn profile_from_claims(
    claims: &Map<String, Value>,
    names: &ClaimNames,
    subject: &str,
) -> Profile {
    let text = |name: &str| text_claim(claims, name).map(str::to_owned);
    let email = text(&names.email);
    let display_name = text(&names.name)
        .or_else(|| text(&names.preferred_username))
        .or_else(|| email.clone())
        .unwrap_or_else(|| subject.to_owned());
    Profile {
        email_verified: flag_claim(claims, &names.email_verified) == Some(true),
        email,
        display_name,
    }
}

/// Whether two email addresses are the same: the whole trimmed address, whatever its case.
#[must_use]
pub fn emails_match(a: &str, b: &str) -> bool {
    // ASCII case only: Unicode lowercasing folds characters such as KELVIN SIGN (U+212A) onto
    // ASCII letters, which would let another address pass for a bootstrap or invite address.
    a.trim().eq_ignore_ascii_case(b.trim())
}

#[cfg(test)]
mod tests {
    use axon_core::{SequentialIdGenerator, UserId};
    use serde_json::json;
    use time::OffsetDateTime;

    use super::*;

    fn names() -> ClaimNames {
        ClaimNames {
            email: "email".to_owned(),
            email_verified: "email_verified".to_owned(),
            name: "name".to_owned(),
            preferred_username: "preferred_username".to_owned(),
        }
    }

    fn profile(claims: &Value) -> Profile {
        profile_from_claims(claims.as_object().unwrap(), &names(), "subject-1")
    }

    fn row(role: UserRole, status: UserStatus) -> UserRow {
        let now = OffsetDateTime::UNIX_EPOCH;
        UserRow {
            id: UserId::generate(&SequentialIdGenerator::new()),
            issuer: "https://issuer.test".to_owned(),
            subject: "subject-1".to_owned(),
            email: Some("alice@example.test".to_owned()),
            email_verified: true,
            display_name: "Alice".to_owned(),
            role,
            status,
            last_seen_at: None,
            created_at: now,
            updated_at: now,
        }
    }

    fn principal(role: UserRole, status: UserStatus) -> Principal {
        Principal::from(&row(role, status))
    }

    #[test]
    fn a_principal_copies_its_row() {
        let row = row(UserRole::Admin, UserStatus::Active);
        let principal = Principal::from(&row);

        assert_eq!(
            principal,
            Principal {
                user_id: row.id,
                issuer: "https://issuer.test".to_owned(),
                subject: "subject-1".to_owned(),
                role: UserRole::Admin,
                status: UserStatus::Active,
                email: Some("alice@example.test".to_owned()),
                email_verified: true,
                display_name: "Alice".to_owned(),
            }
        );
        assert_eq!(principal.actor().user_id(), row.id);
        assert_eq!(principal.actor().role(), UserRole::Admin);
    }

    #[test]
    fn display_name_falls_back_in_order() {
        let all = json!({
            "name": " Alice Liddell ",
            "preferred_username": "alice",
            "email": "alice@example.test",
        });
        assert_eq!(profile(&all).display_name, "Alice Liddell");
        let blank_name = json!({
            "name": "  ",
            "preferred_username": "alice",
            "email": "alice@example.test",
        });
        assert_eq!(profile(&blank_name).display_name, "alice");
        // A claim that is not a string is absent.
        let email_only = json!({ "name": 7, "email": " alice@example.test " });
        assert_eq!(profile(&email_only).display_name, "alice@example.test");
        assert_eq!(
            profile(&email_only).email.as_deref(),
            Some("alice@example.test")
        );
        let none = profile(&json!({ "email": " " }));
        assert_eq!(none.display_name, "subject-1");
        assert_eq!(none.email, None);
    }

    #[test]
    fn email_verified_counts_only_true() {
        assert!(profile(&json!({ "email_verified": true })).email_verified);
        for claims in [
            json!({ "email_verified": false }),
            json!({ "email_verified": "true" }),
            json!({ "email_verified": 1 }),
            json!({}),
        ] {
            assert!(!profile(&claims).email_verified, "{claims}");
        }
    }

    #[test]
    fn claims_are_read_under_the_configured_names() {
        let names = ClaimNames {
            email: "mail".to_owned(),
            email_verified: "mail_checked".to_owned(),
            name: "full_name".to_owned(),
            preferred_username: "login".to_owned(),
        };
        let claims = json!({ "mail": "a@b.test", "mail_checked": true, "login": "al" });
        let profile = profile_from_claims(claims.as_object().unwrap(), &names, "subject-1");

        assert_eq!(profile.email.as_deref(), Some("a@b.test"));
        assert!(profile.email_verified);
        assert_eq!(profile.display_name, "al");
    }

    #[test]
    fn emails_match_ignores_case_on_the_whole_address() {
        assert!(emails_match("Alice@Example.TEST", "alice@example.test"));
        assert!(emails_match(" alice@example.test ", "alice@example.test"));
        assert!(!emails_match("alice@example.test", "alice@example.tes"));
        // Only ASCII letters fold: KELVIN SIGN and ANGSTROM SIGN are not `k` and `å`.
        assert!(!emails_match("\u{212A}im@corp.test", "kim@corp.test"));
        assert!(!emails_match("\u{212B}sa@corp.test", "\u{e5}sa@corp.test"));
        assert!(emails_match("\u{e5}sa@corp.test", "\u{e5}sa@corp.test"));
    }

    #[test]
    fn claims_that_cannot_be_stored_are_absent() {
        let long = "a".repeat(MAX_CLAIM_CHARS + 1);
        let longest = "a".repeat(MAX_CLAIM_CHARS);
        for bad in ["Al\u{0}ice", "Al\nice", "Al\u{7f}ice", long.as_str()] {
            let claims = json!({ "name": bad, "preferred_username": bad, "email": bad });
            let profile = profile(&claims);
            assert_eq!(profile.email, None, "{bad:?}");
            assert_eq!(profile.display_name, "subject-1", "{bad:?}");
        }
        assert_eq!(profile(&json!({ "name": longest })).display_name, longest);
    }

    #[test]
    fn require_active_and_admin() {
        let pending = principal(UserRole::Admin, UserStatus::Pending);
        assert!(matches!(
            pending.require_active(),
            Err(ServiceError::AccountPending)
        ));
        assert!(matches!(
            pending.require_admin(),
            Err(ServiceError::AccountPending)
        ));
        let disabled = principal(UserRole::Admin, UserStatus::Disabled);
        assert!(matches!(
            disabled.require_active(),
            Err(ServiceError::AccountDisabled)
        ));
        assert!(matches!(
            disabled.require_admin(),
            Err(ServiceError::AccountDisabled)
        ));
        let member = principal(UserRole::Member, UserStatus::Active);
        assert!(member.require_active().is_ok());
        assert!(matches!(
            member.require_admin(),
            Err(ServiceError::Forbidden)
        ));
        assert!(
            principal(UserRole::Admin, UserStatus::Active)
                .require_admin()
                .is_ok()
        );
    }
}
