//! The admin provider service: the startup sync and the enable/disable toggle.

use std::collections::BTreeMap;
use std::sync::Arc;

use axon_core::{Actor, UserRole, UserStatus};
use axon_data::DataError;
use axon_data::audit::{AuditEvent, AuditLog};
use axon_data::providers::{self, ProviderRow, ProviderSeed};
use axon_data::users::{self, UserRow};
use sqlx::PgPool;
use tracing::instrument;

use crate::error::RouterError;
use crate::registry::ProviderRegistry;

/// A provider as an admin sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdminProviderView {
    /// The provider's id.
    pub id: String,
    /// The name shown to an admin.
    pub display_name: String,
    /// Whether the provider is on for the deployment.
    pub enabled: bool,
    /// Whether the provider is experimental.
    pub experimental: bool,
}

/// The admin provider service.
#[derive(Clone)]
pub struct AdminProviders {
    pool: PgPool,
    registry: Arc<ProviderRegistry>,
    audit: Arc<AuditLog>,
}

impl AdminProviders {
    /// A service over `pool`, `registry` and `audit`.
    #[must_use]
    pub fn new(pool: PgPool, registry: Arc<ProviderRegistry>, audit: Arc<AuditLog>) -> Self {
        Self {
            pool,
            registry,
            audit,
        }
    }

    /// Writes every registered provider into the `providers` table. A new provider starts enabled
    /// when it is not experimental; an existing row keeps the `enabled` an admin chose.
    ///
    /// # Errors
    ///
    /// As [`RouterError`] for a database failure.
    #[instrument(skip_all)]
    pub async fn sync(&self) -> Result<(), RouterError> {
        let seeds: Vec<ProviderSeed<'_>> = self
            .registry
            .descriptors()
            .map(|descriptor| ProviderSeed {
                id: descriptor.id,
                experimental: descriptor.experimental,
            })
            .collect();
        let mut tx = self.pool.begin().await.map_err(DataError::from)?;
        providers::upsert_all(&mut tx, &seeds).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(())
    }

    /// Every registered provider, in id order. A `providers` row that this build does not register
    /// is left out.
    ///
    /// # Errors
    ///
    /// [`RouterError::Forbidden`] for a non-admin, [`RouterError::AccountPending`] or
    /// [`RouterError::AccountDisabled`] for an account that is not active, and as
    /// [`RouterError`] for a database failure.
    #[instrument(skip_all)]
    pub async fn list(&self, actor: Actor) -> Result<Vec<AdminProviderView>, RouterError> {
        if actor.role() != UserRole::Admin {
            return Err(RouterError::Forbidden);
        }
        let mut conn = self.pool.acquire().await.map_err(DataError::from)?;
        let user = users::get(&mut conn, actor.user_id())
            .await?
            .ok_or(RouterError::NotFound)?;
        check_active_admin(actor, &user)?;
        let rows = providers::list(&mut conn).await?;
        let rows: BTreeMap<String, ProviderRow> =
            rows.into_iter().map(|row| (row.id.clone(), row)).collect();
        let views = self
            .registry
            .descriptors()
            .map(|descriptor| {
                let enabled = rows
                    .get(descriptor.id)
                    .map_or(!descriptor.experimental, |row| row.enabled);
                AdminProviderView {
                    id: descriptor.id.to_owned(),
                    display_name: descriptor.display_name.to_owned(),
                    enabled,
                    experimental: descriptor.experimental,
                }
            })
            .collect();
        Ok(views)
    }

    /// Turns the provider `provider_id` on or off, recording an audit event when the value changed.
    ///
    /// # Errors
    ///
    /// [`RouterError::NotFound`] for a provider this build does not register,
    /// [`RouterError::Forbidden`] for a non-admin, [`RouterError::AccountPending`] or
    /// [`RouterError::AccountDisabled`] for an account that is not active, and as
    /// [`RouterError`] for a database failure.
    #[instrument(skip_all)]
    pub async fn set_enabled(
        &self,
        actor: Actor,
        provider_id: &str,
        enabled: bool,
    ) -> Result<AdminProviderView, RouterError> {
        let provider = self
            .registry
            .get(provider_id)
            .cloned()
            .ok_or(RouterError::NotFound)?;
        let mut tx = self.pool.begin().await.map_err(DataError::from)?;
        if !users::lock(&mut tx, actor.user_id()).await? {
            return Err(RouterError::NotFound);
        }
        let user = users::get(&mut tx, actor.user_id())
            .await?
            .ok_or(RouterError::NotFound)?;
        check_active_admin(actor, &user)?;
        let Some((row, changed)) = providers::set_enabled(&mut tx, provider_id, enabled).await?
        else {
            return Err(RouterError::NotFound);
        };
        if changed {
            let event = if row.enabled {
                AuditEvent::ProviderEnabled {
                    actor: actor.user_id(),
                    provider_id: provider_id.to_owned(),
                }
            } else {
                AuditEvent::ProviderDisabled {
                    actor: actor.user_id(),
                    provider_id: provider_id.to_owned(),
                }
            };
            self.audit.record(&mut tx, &event).await?;
        }
        tx.commit().await.map_err(DataError::from)?;
        let descriptor = provider.descriptor();
        Ok(AdminProviderView {
            id: descriptor.id.to_owned(),
            display_name: descriptor.display_name.to_owned(),
            enabled: row.enabled,
            experimental: descriptor.experimental,
        })
    }
}

fn check_active_admin(actor: Actor, user: &UserRow) -> Result<(), RouterError> {
    match user.status {
        UserStatus::Active => {}
        UserStatus::Pending => return Err(RouterError::AccountPending),
        UserStatus::Disabled => return Err(RouterError::AccountDisabled),
    }
    if actor.role() != UserRole::Admin || user.role != UserRole::Admin {
        return Err(RouterError::Forbidden);
    }
    Ok(())
}
