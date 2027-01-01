//! The routes service: saved routes, the built-in aliases reduced to an owner's usable providers,
//! and the owner locks of a write.

use std::collections::BTreeSet;
use std::sync::Arc;

use axon_core::{
    IdGenerator, OwnerScope, ProviderCredentialId, RouteId, RouteStepId, TeamId, TeamRole,
    UserStatus, clean_alias, clean_model_id,
};
use axon_data::routes::{self as repo, NewRouteStep, RouteWithSteps, RouteWriteOutcome};
use axon_data::{DataError, providers, teams, users};
use axon_keys::KeyStore;
use sqlx::{PgPool, PgTransaction};
use time::OffsetDateTime;

use crate::catalog::{BuiltInStep, Catalog};
use crate::error::RouterError;
use crate::registry::ProviderRegistry;

/// The most steps a route may hold.
const MAX_STEPS: usize = 50;
/// The message for a provider that is not registered.
const PROVIDER_UNAVAILABLE: &str = "the provider is not available";
/// The message for a keyless provider given a credential id.
const KEYLESS_CREDENTIAL: &str = "the provider takes no key";
/// The message for a credential id the owner does not hold for that provider.
const CREDENTIAL_UNAVAILABLE: &str = "the key is not available for this step";
/// The message for a patch that changes nothing.
const EMPTY_PATCH: &str = "the patch changes nothing";
/// The message for a step list outside 1..=50.
const STEPS_OUT_OF_RANGE: &str = "a route needs between 1 and 50 steps";

/// One step of a saved route as the API sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteStepView {
    /// The id of the step; `None` for a built-in alias.
    pub id: Option<RouteStepId>,
    /// The position of the step, from 0.
    pub position: u32,
    /// The id of the provider.
    pub provider_id: String,
    /// The model's id at its provider.
    pub model_id: String,
    /// The key the step names; `None` for the owner's default key.
    pub credential_id: Option<ProviderCredentialId>,
}

/// A route as the API sees it: saved or built in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteView {
    /// The id of the route; `None` for a built-in alias.
    pub id: Option<RouteId>,
    /// The model name that selects the route.
    pub alias: String,
    /// Whether this is a built-in alias.
    pub built_in: bool,
    /// The steps in order.
    pub steps: Vec<RouteStepView>,
    /// When the route was created; `None` for a built-in alias.
    pub created_at: Option<OffsetDateTime>,
    /// When the route was last changed; `None` for a built-in alias.
    pub updated_at: Option<OffsetDateTime>,
}

/// A step to save in a route.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteStepDraft {
    /// The id of the provider.
    pub provider_id: String,
    /// The model's id at its provider.
    pub model_id: String,
    /// The key the step names; `None` for the owner's default key.
    pub credential_id: Option<ProviderCredentialId>,
}

/// The routes service over the database, the key store, the registered providers and the catalog.
#[derive(Clone)]
pub struct Routes {
    pool: PgPool,
    keys: KeyStore,
    registry: Arc<ProviderRegistry>,
    ids: Arc<dyn IdGenerator>,
    catalog: Arc<Catalog>,
}

struct StepInput<'a> {
    provider: &'a str,
    model: &'a str,
    credential: Option<ProviderCredentialId>,
}

impl Routes {
    /// A routes service over `pool`, reading keys from `keys`, providers from `registry` and
    /// built-in aliases from `catalog`.
    #[must_use]
    pub fn new(
        pool: PgPool,
        keys: KeyStore,
        registry: Arc<ProviderRegistry>,
        ids: Arc<dyn IdGenerator>,
        catalog: Arc<Catalog>,
    ) -> Self {
        Self {
            pool,
            keys,
            registry,
            ids,
            catalog,
        }
    }

    /// Every saved route of `scope`'s owner and the built-in aliases they do not override, ordered
    /// by alias. A built-in alias's steps are reduced to the providers the owner can use.
    ///
    /// # Errors
    ///
    /// [`RouterError`] when the database fails.
    #[tracing::instrument(skip_all)]
    pub async fn list(&self, scope: OwnerScope) -> Result<Vec<RouteView>, RouterError> {
        let owner = scope.owner();
        let (saved, provider_rows) = {
            let mut conn = self.pool.acquire().await.map_err(DataError::from)?;
            let saved = repo::list_for_owner(&mut conn, owner).await?;
            let provider_rows = providers::list(&mut conn).await?;
            (saved, provider_rows)
        };
        let owner_providers = self.keys.providers_with_keys(scope).await?;
        let enabled: BTreeSet<String> = provider_rows
            .into_iter()
            .filter(|row| row.enabled)
            .map(|row| row.id)
            .collect();
        let overridden: BTreeSet<String> = saved
            .iter()
            .map(|stored| stored.route.alias.clone())
            .collect();
        let mut views: Vec<RouteView> = saved.into_iter().map(stored_view).collect();
        for alias in self.catalog.built_in_aliases() {
            if overridden.contains(&alias.alias) {
                continue;
            }
            let steps = alias
                .steps
                .iter()
                .filter(|step| self.step_usable(scope, step, &enabled, &owner_providers))
                .enumerate()
                .map(|(index, step)| RouteStepView {
                    id: None,
                    position: u32::try_from(index).unwrap_or(u32::MAX),
                    provider_id: step.provider_id.clone(),
                    model_id: step.model_id.clone(),
                    credential_id: None,
                })
                .collect();
            views.push(RouteView {
                id: None,
                alias: alias.alias.clone(),
                built_in: true,
                steps,
                created_at: None,
                updated_at: None,
            });
        }
        views.sort_by(|a, b| a.alias.cmp(&b.alias));
        Ok(views)
    }

    /// The saved route `id` of `scope`'s owner.
    ///
    /// # Errors
    ///
    /// [`RouterError::NotFound`] when the owner has no such route, and [`RouterError`] when the
    /// database fails.
    #[tracing::instrument(skip_all)]
    pub async fn get(&self, scope: OwnerScope, id: RouteId) -> Result<RouteView, RouterError> {
        let mut conn = self.pool.acquire().await.map_err(DataError::from)?;
        let stored = repo::get_for_owner(&mut conn, scope.owner(), id)
            .await?
            .ok_or(RouterError::NotFound)?;
        Ok(stored_view(stored))
    }

    /// Creates a route of `scope`'s owner.
    ///
    /// # Errors
    ///
    /// [`RouterError::Validation`] for a bad alias, step or key, [`RouterError::Conflict`] for a
    /// duplicate alias, [`RouterError::Forbidden`] for a team member or a `personal_only`
    /// provider on a team route, and [`RouterError`] when the database fails.
    #[tracing::instrument(skip_all)]
    pub async fn create(
        &self,
        scope: OwnerScope,
        alias: &str,
        steps: &[RouteStepDraft],
    ) -> Result<RouteView, RouterError> {
        let alias = clean_alias(alias)?;
        let inputs = self.validate_steps(scope, steps)?;
        let mut tx = self.pool.begin().await.map_err(DataError::from)?;
        self.lock_and_authorize(&mut tx, scope).await?;
        let id = RouteId::generate(&*self.ids);
        let new_steps: Vec<NewRouteStep<'_>> = inputs
            .iter()
            .map(|input| NewRouteStep {
                id: RouteStepId::generate(&*self.ids),
                provider_id: input.provider,
                model_id: input.model,
                credential_id: input.credential,
            })
            .collect();
        let outcome = repo::create(
            &mut tx,
            id,
            scope.owner(),
            alias,
            &new_steps,
            scope.actor().user_id(),
        )
        .await?;
        let view = saved_outcome(outcome)?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(view)
    }

    /// Changes the route `id` of `scope`'s owner: `alias` when given and the whole step list when
    /// `steps` is given.
    ///
    /// # Errors
    ///
    /// As [`Routes::create`], and [`RouterError::NotFound`] when the owner has no such route.
    #[tracing::instrument(skip_all)]
    pub async fn update(
        &self,
        scope: OwnerScope,
        id: RouteId,
        alias: Option<&str>,
        steps: Option<&[RouteStepDraft]>,
    ) -> Result<RouteView, RouterError> {
        if alias.is_none() && steps.is_none() {
            return Err(RouterError::Validation(EMPTY_PATCH));
        }
        let alias = alias.map(clean_alias).transpose()?;
        let inputs = match steps {
            Some(steps) => Some(self.validate_steps(scope, steps)?),
            None => None,
        };
        let mut tx = self.pool.begin().await.map_err(DataError::from)?;
        self.lock_and_authorize(&mut tx, scope).await?;
        let new_steps: Option<Vec<NewRouteStep<'_>>> = inputs.as_ref().map(|inputs| {
            inputs
                .iter()
                .map(|input| NewRouteStep {
                    id: RouteStepId::generate(&*self.ids),
                    provider_id: input.provider,
                    model_id: input.model,
                    credential_id: input.credential,
                })
                .collect()
        });
        let outcome = repo::update(
            &mut tx,
            scope.owner(),
            id,
            alias,
            new_steps.as_deref(),
            scope.actor().user_id(),
        )
        .await?;
        let view = saved_outcome(outcome)?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(view)
    }

    /// Deletes the route `id` of `scope`'s owner, cascading its steps.
    ///
    /// # Errors
    ///
    /// [`RouterError::NotFound`] when the owner has no such route, [`RouterError::Forbidden`] for
    /// a team member, and [`RouterError`] when the database fails.
    #[tracing::instrument(skip_all)]
    pub async fn delete(&self, scope: OwnerScope, id: RouteId) -> Result<(), RouterError> {
        let mut tx = self.pool.begin().await.map_err(DataError::from)?;
        self.lock_and_authorize(&mut tx, scope).await?;
        let deleted = repo::delete(&mut tx, scope.owner(), id).await?;
        if !deleted {
            return Err(RouterError::NotFound);
        }
        tx.commit().await.map_err(DataError::from)?;
        Ok(())
    }

    fn step_usable(
        &self,
        scope: OwnerScope,
        step: &BuiltInStep,
        enabled: &BTreeSet<String>,
        owner_providers: &BTreeSet<String>,
    ) -> bool {
        let Some(provider) = self.registry.get(&step.provider_id) else {
            return false;
        };
        let descriptor = provider.descriptor();
        if descriptor.experimental {
            return false;
        }
        if descriptor.personal_only && !scope.is_personal() {
            return false;
        }
        if !enabled.contains(&step.provider_id) {
            return false;
        }
        descriptor.key_fields.is_empty() || owner_providers.contains(&step.provider_id)
    }

    fn validate_steps<'a>(
        &self,
        scope: OwnerScope,
        steps: &'a [RouteStepDraft],
    ) -> Result<Vec<StepInput<'a>>, RouterError> {
        if steps.is_empty() || steps.len() > MAX_STEPS {
            return Err(RouterError::Validation(STEPS_OUT_OF_RANGE));
        }
        let mut inputs = Vec::with_capacity(steps.len());
        for step in steps {
            let Some(provider) = self.registry.get(&step.provider_id) else {
                return Err(RouterError::Validation(PROVIDER_UNAVAILABLE));
            };
            let descriptor = provider.descriptor();
            let model = clean_model_id(&step.model_id)?;
            if descriptor.personal_only && !scope.is_personal() {
                return Err(RouterError::Forbidden);
            }
            if step.credential_id.is_some() && descriptor.key_fields.is_empty() {
                return Err(RouterError::Validation(KEYLESS_CREDENTIAL));
            }
            inputs.push(StepInput {
                provider: step.provider_id.as_str(),
                model,
                credential: step.credential_id,
            });
        }
        Ok(inputs)
    }

    /// Locks and authorizes a write of `scope`, in the lock order of `axon-data`: the team row
    /// when the scope is a team's, then the actor's user row, then the live status and team role.
    async fn lock_and_authorize(
        &self,
        tx: &mut PgTransaction<'_>,
        scope: OwnerScope,
    ) -> Result<(), RouterError> {
        let actor = scope.actor().user_id();
        let team = (!scope.is_personal()).then(|| TeamId::from_uuid(scope.owner().as_uuid()));
        if let Some(team) = team
            && !teams::lock(tx, team).await?
        {
            return Err(RouterError::NotFound);
        }
        if !users::lock(tx, actor).await? {
            return Err(RouterError::NotFound);
        }
        let user = users::get(&mut *tx, actor)
            .await?
            .ok_or(RouterError::NotFound)?;
        match user.status {
            UserStatus::Active => {}
            UserStatus::Pending => return Err(RouterError::AccountPending),
            UserStatus::Disabled => return Err(RouterError::AccountDisabled),
        }
        if let Some(team) = team {
            match teams::member_role(&mut *tx, team, actor).await? {
                None => return Err(RouterError::NotFound),
                Some(TeamRole::Member) => return Err(RouterError::Forbidden),
                Some(TeamRole::Owner) => {}
            }
        }
        Ok(())
    }
}

fn stored_view(stored: RouteWithSteps) -> RouteView {
    let steps = stored
        .steps
        .into_iter()
        .enumerate()
        .map(|(index, step)| RouteStepView {
            id: Some(step.id),
            position: u32::try_from(index).unwrap_or(u32::MAX),
            provider_id: step.provider_id,
            model_id: step.model_id,
            credential_id: step.credential_id,
        })
        .collect();
    RouteView {
        id: Some(stored.route.id),
        alias: stored.route.alias,
        built_in: false,
        steps,
        created_at: Some(stored.route.created_at),
        updated_at: Some(stored.route.updated_at),
    }
}

fn saved_outcome(outcome: RouteWriteOutcome) -> Result<RouteView, RouterError> {
    match outcome {
        RouteWriteOutcome::Saved(stored) => Ok(stored_view(stored)),
        RouteWriteOutcome::NotFound => Err(RouterError::NotFound),
        RouteWriteOutcome::DuplicateAlias => Err(RouterError::Conflict),
        RouteWriteOutcome::InvalidCredential => {
            Err(RouterError::Validation(CREDENTIAL_UNAVAILABLE))
        }
    }
}
