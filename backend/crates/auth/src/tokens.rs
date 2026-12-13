//! The gateway tokens of a user: making, listing and revoking them. Only the hash of a token is
//! stored, and the token itself is shown once, when it is made.

use axon_core::GatewayTokenId;
use axon_data::DataError;
use axon_data::audit::AuditEvent;
use axon_data::tokens::{self, NewToken, TokenInsert, TokenRow};
use secrecy::SecretString;
use time::OffsetDateTime;
use tracing::instrument;

use crate::codes::generate_gateway_token;
use crate::{AuthContext, Principal, ServiceError};

/// How many live tokens a user may hold.
pub const MAX_LIVE_TOKENS: i64 = 50;

/// The longest name of a token or a team, in characters.
const MAX_NAME_CHARS: usize = 100;

/// A token as it was just made: its row, and the token itself, which is not stored.
#[derive(Debug)]
pub struct CreatedToken {
    pub row: TokenRow,
    pub token: SecretString,
}

/// The gateway-token service.
pub struct Tokens {
    ctx: AuthContext,
}

impl Tokens {
    #[must_use]
    pub fn new(ctx: AuthContext) -> Self {
        Self { ctx }
    }

    /// The tokens of `p` that are not revoked, the newest first. A [`TokenRow`] has no hash.
    ///
    /// # Errors
    ///
    /// [`ServiceError::AccountPending`] or [`ServiceError::AccountDisabled`] for an account that is
    /// not active, and [`ServiceError::Unavailable`] or [`ServiceError::Internal`] when the database
    /// fails.
    pub async fn list(&self, p: &Principal) -> Result<Vec<TokenRow>, ServiceError> {
        p.require_active()?;
        let mut conn = self.ctx.pool.acquire().await.map_err(DataError::from)?;
        Ok(tokens::list_for_user(&mut conn, p.user_id).await?)
    }

    /// Makes a token for `p`, named `name` (trimmed), good until `expires_at` if given.
    ///
    /// # Errors
    ///
    /// As [`Tokens::list`]; [`ServiceError::Validation`] for a bad name or an expiry that is not in
    /// the future; [`ServiceError::TokenLimitReached`] at [`MAX_LIVE_TOKENS`] live tokens;
    /// [`ServiceError::NotFound`] when the user was deleted since they authenticated; and
    /// [`ServiceError::Code`] when the token cannot be made.
    #[instrument(skip_all)]
    pub async fn create(
        &self,
        p: &Principal,
        name: &str,
        expires_at: Option<OffsetDateTime>,
    ) -> Result<CreatedToken, ServiceError> {
        p.require_active()?;
        let name = clean_name(name)?;
        let now = self.ctx.clock.now();
        if expires_at.is_some_and(|at| at <= now) {
            return Err(ServiceError::Validation("the expiry must be in the future"));
        }
        let generated = generate_gateway_token()?;
        let new = NewToken {
            id: GatewayTokenId::generate(&*self.ctx.ids),
            user_id: p.user_id,
            name,
            prefix: &generated.prefix,
            hash: &generated.hash,
            expires_at,
        };
        let mut tx = self.ctx.pool.begin().await.map_err(DataError::from)?;
        let row = match tokens::insert_capped(&mut tx, &new, MAX_LIVE_TOKENS, now).await? {
            TokenInsert::Inserted(row) => row,
            TokenInsert::CapReached => return Err(ServiceError::TokenLimitReached),
            TokenInsert::NoSuchUser => return Err(ServiceError::NotFound),
        };
        let event = AuditEvent::GatewayTokenCreated {
            user: p.user_id,
            token: row.id,
        };
        self.ctx.audit.record(&mut tx, &event).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(CreatedToken {
            row,
            token: generated.token,
        })
    }

    /// Revokes the token `id` of `p`.
    ///
    /// # Errors
    ///
    /// As [`Tokens::list`]; [`ServiceError::NotFound`] when `p` has no such token, or it is
    /// revoked already.
    pub async fn revoke(&self, p: &Principal, id: GatewayTokenId) -> Result<(), ServiceError> {
        p.require_active()?;
        let mut tx = self.ctx.pool.begin().await.map_err(DataError::from)?;
        if !tokens::revoke(&mut tx, p.user_id, id, self.ctx.clock.now()).await? {
            return Err(ServiceError::NotFound);
        }
        let event = AuditEvent::GatewayTokenRevoked {
            user: p.user_id,
            token: id,
        };
        self.ctx.audit.record(&mut tx, &event).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(())
    }
}

/// `name` trimmed, if it is 1 to 100 characters with no control character.
fn clean_name(name: &str) -> Result<&str, ServiceError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ServiceError::Validation("the name must not be blank"));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(ServiceError::Validation("the name is too long"));
    }
    if name.chars().any(char::is_control) {
        return Err(ServiceError::Validation(
            "the name must not hold control characters",
        ));
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_trimmed_and_bounded() {
        assert_eq!(clean_name("  team ci  ").unwrap(), "team ci");
        assert_eq!(clean_name(&"é".repeat(100)).unwrap().chars().count(), 100);
        for bad in ["", "   ", "\t", "a\nb", "a\u{7f}", &"x".repeat(101)] {
            assert!(
                matches!(clean_name(bad), Err(ServiceError::Validation(_))),
                "{bad:?}"
            );
        }
    }
}
