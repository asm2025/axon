//! The gateway tokens of a user: making, listing and revoking them. Only the hash of a token is
//! stored, and the token itself is shown once, when it is made.

use axon_core::{GatewayTokenId, TeamId};
use axon_data::DataError;
use axon_data::audit::AuditEvent;
use axon_data::teams;
use axon_data::tokens::{self, NewToken, TokenInsert, TokenRow};
use secrecy::SecretString;
use time::OffsetDateTime;
use tracing::instrument;

use crate::codes::generate_gateway_token;
use crate::names::clean_name;
use crate::principal::ensure_active_user;
use crate::{AuthContext, Principal, ServiceError};

/// How many live tokens a user may hold.
pub const MAX_LIVE_TOKENS: i64 = 50;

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
        team_id: Option<TeamId>,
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
            team_id,
            name,
            prefix: &generated.prefix,
            hash: &generated.hash,
            expires_at,
        };
        let mut tx = self.ctx.pool.begin().await.map_err(DataError::from)?;
        if let Some(team) = team_id {
            if !teams::lock(&mut tx, team).await? {
                return Err(ServiceError::NotFound);
            }
            teams::member_role(&mut tx, team, p.user_id)
                .await?
                .ok_or(ServiceError::NotFound)?;
        }
        let outcome = tokens::insert_capped(&mut tx, &new, MAX_LIVE_TOKENS, now).await?;
        // `insert_capped` holds the user row, and waited for whoever held it before: the account is
        // as the last commit left it. Checked before the outcome, so that a disabled user learns it
        // whatever their count.
        ensure_active_user(&mut tx, p.user_id).await?;
        let row = match outcome {
            TokenInsert::Inserted(row) => row,
            TokenInsert::CapReached => return Err(ServiceError::TokenLimitReached),
            TokenInsert::NoSuchUser => return Err(ServiceError::NotFound),
        };
        let event = AuditEvent::GatewayTokenCreated {
            user: p.user_id,
            team: team_id,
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
        let Some(revoked) = tokens::revoke(&mut tx, p.user_id, id, self.ctx.clock.now()).await?
        else {
            return Err(ServiceError::NotFound);
        };
        let event = AuditEvent::GatewayTokenRevoked {
            actor: p.user_id,
            user: p.user_id,
            team: revoked.team_id,
            token: id,
        };
        self.ctx.audit.record(&mut tx, &event).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(())
    }
}
