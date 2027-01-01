//! The key store: owner-scoped, sealed provider credentials and the batch re-wrap of secrets.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use axon_core::gateway::KeySettings;
use axon_core::{
    Clock, IdGenerator, KeyStatus, OwnerScope, ProviderCredentialId, TeamId, TeamRole, UserStatus,
};
use axon_crypto::{Aad, CryptoError, Keyring, Sealed};
use axon_data::audit::{AuditEvent, AuditLog};
use axon_data::credentials::{
    self, CheckResult, CredentialPatch, CredentialRow, NewCredential, UpdateOutcome,
};
use axon_data::{DataError, teams, users};
use secrecy::{ExposeSecret, SecretBox, SecretString};
use sqlx::{PgPool, PgTransaction};
use time::OffsetDateTime;
use tracing::{instrument, warn};

use crate::error::KeysError;
use crate::hint::compute_hint;

/// The largest batch of stale secrets one query of [`rewrap_all`] reads.
pub const DEFAULT_REWRAP_BATCH: i64 = 100;

/// A key with its opened secret, when it has one. The `Debug` of this type never shows the secret.
pub struct OpenedKey {
    /// The key as stored.
    pub row: CredentialRow,
    /// The opened secret, `None` for a key without one.
    pub secret: Option<SecretString>,
}

impl fmt::Debug for OpenedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenedKey")
            .field("row", &self.row)
            .field("secret", &self.secret.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

/// A key to create.
pub struct CreateStoredKey<'a> {
    /// The provider the key is for.
    pub provider_id: &'a str,
    /// The owner's name for the key.
    pub label: &'a str,
    /// The secret to seal, when the provider takes one.
    pub secret: Option<&'a SecretString>,
    /// The non-secret fields.
    pub config: &'a BTreeMap<String, String>,
    /// The settings of the key.
    pub settings: &'a KeySettings,
    /// The result of the check that saved the key.
    pub status: KeyStatus,
    /// When the check ran, if it did.
    pub checked_at: Option<OffsetDateTime>,
    /// When the provider's notice was accepted, if it has one.
    pub notice_accepted_at: Option<OffsetDateTime>,
}

/// Changes to a stored key; a field left out stays as it is. `expected_revision` is required with
/// `config` or `secret`.
pub struct UpdateStoredKey<'a> {
    /// A new label.
    pub label: Option<&'a str>,
    /// Whether the key becomes the default. `Some(false)` on the default key is refused.
    pub is_default: Option<bool>,
    /// The non-secret fields, replacing the stored ones.
    pub config: Option<&'a BTreeMap<String, String>>,
    /// The settings of the key, replacing the stored ones.
    pub settings: Option<&'a KeySettings>,
    /// A new secret, which is sealed and written as a rotation.
    pub secret: Option<&'a SecretString>,
    /// The new status.
    pub status: Option<KeyStatus>,
    /// When the check ran; `Some(None)` clears the time.
    pub checked_at: Option<Option<OffsetDateTime>>,
    /// The revision the caller read, which a write of `config` or `secret` requires.
    pub expected_revision: Option<i64>,
}

/// What a call to [`rewrap_all`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RewrapReport {
    /// How many values were re-wrapped and written.
    pub rewrapped: u64,
    /// How many values another request changed first, so the write was skipped.
    pub skipped: u64,
    /// How many values could not be read or re-wrapped.
    pub failed: u64,
    /// How many values still carry a master key version other than the current one.
    pub remaining: u64,
}

/// The provider key store, sealed under `keyring`.
#[derive(Clone)]
pub struct KeyStore {
    pool: PgPool,
    keyring: Arc<Keyring>,
    ids: Arc<dyn IdGenerator>,
    clock: Arc<dyn Clock>,
    audit: Arc<AuditLog>,
}

impl KeyStore {
    /// A store working on `pool`, sealing under `keyring`, with `ids` and `clock` and recording to
    /// `audit`.
    #[must_use]
    pub fn new(
        pool: PgPool,
        keyring: Arc<Keyring>,
        ids: Arc<dyn IdGenerator>,
        clock: Arc<dyn Clock>,
        audit: Arc<AuditLog>,
    ) -> Self {
        Self {
            pool,
            keyring,
            ids,
            clock,
            audit,
        }
    }

    /// The keys of the scope's owner, ordered by provider, the default first within a provider,
    /// then by creation and id.
    ///
    /// # Errors
    ///
    /// [`KeysError::Unavailable`] or [`KeysError::Internal`] when the database fails.
    #[instrument(skip_all)]
    pub async fn list(&self, scope: OwnerScope) -> Result<Vec<CredentialRow>, KeysError> {
        let mut conn = self.pool.acquire().await.map_err(DataError::from)?;
        Ok(credentials::list_for_owner(&mut conn, scope.owner()).await?)
    }

    /// The key `id` of the scope's owner.
    ///
    /// # Errors
    ///
    /// [`KeysError::NotFound`] when the owner has no such key, and as [`KeyStore::list`].
    #[instrument(skip_all)]
    pub async fn get(
        &self,
        scope: OwnerScope,
        id: ProviderCredentialId,
    ) -> Result<CredentialRow, KeysError> {
        let mut conn = self.pool.acquire().await.map_err(DataError::from)?;
        credentials::get_for_owner(&mut conn, scope.owner(), id)
            .await?
            .ok_or(KeysError::NotFound)
    }

    /// The default key of the scope's owner for `provider_id`.
    ///
    /// # Errors
    ///
    /// [`KeysError::Unavailable`] or [`KeysError::Internal`] when the database fails.
    #[instrument(skip_all)]
    pub async fn get_default(
        &self,
        scope: OwnerScope,
        provider_id: &str,
    ) -> Result<Option<CredentialRow>, KeysError> {
        let mut conn = self.pool.acquire().await.map_err(DataError::from)?;
        Ok(credentials::get_default_for_owner(&mut conn, scope.owner(), provider_id).await?)
    }

    /// Every provider the scope's owner has at least one key for, whatever the key's status.
    ///
    /// # Errors
    ///
    /// [`KeysError::Unavailable`] or [`KeysError::Internal`] when the database fails.
    #[instrument(skip_all)]
    pub async fn providers_with_keys(
        &self,
        scope: OwnerScope,
    ) -> Result<BTreeSet<String>, KeysError> {
        let mut conn = self.pool.acquire().await.map_err(DataError::from)?;
        Ok(credentials::providers_with_keys(&mut conn, scope.owner()).await?)
    }

    /// Marks the key `id` of the scope's owner as `auth_failed`, only when its revision is still
    /// `expected_revision` and it is not already marked. No audit event is recorded, and any
    /// member of the scope's team may call it. `true` when it wrote.
    ///
    /// # Errors
    ///
    /// [`KeysError::Unavailable`] or [`KeysError::Internal`] when the database fails.
    #[instrument(skip_all)]
    pub async fn mark_auth_failed(
        &self,
        scope: OwnerScope,
        id: ProviderCredentialId,
        expected_revision: i64,
    ) -> Result<bool, KeysError> {
        let mut conn = self.pool.acquire().await.map_err(DataError::from)?;
        Ok(credentials::mark_auth_failed(&mut conn, scope.owner(), id, expected_revision).await?)
    }

    /// The key `id` of the scope's owner, with its opened secret when it has one.
    ///
    /// # Errors
    ///
    /// [`KeysError::NotFound`] when the owner has no such key, [`KeysError::Crypto`] when the
    /// stored secret cannot be read, and as [`KeyStore::list`].
    #[instrument(skip_all)]
    pub async fn open(
        &self,
        scope: OwnerScope,
        id: ProviderCredentialId,
    ) -> Result<OpenedKey, KeysError> {
        let sealed_row = {
            let mut conn = self.pool.acquire().await.map_err(DataError::from)?;
            credentials::get_sealed_for_owner(&mut conn, scope.owner(), id)
                .await?
                .ok_or(KeysError::NotFound)?
        };
        let secret = match sealed_row.secret {
            None => None,
            Some(bytes) => {
                let sealed = Sealed::from_bytes(bytes)?;
                let plain = self.keyring.open(&sealed, &aad(id))?;
                let text = std::str::from_utf8(plain.expose_secret())
                    .map_err(|_| CryptoError::Malformed)?;
                Some(SecretString::from(text.to_owned()))
            }
        };
        Ok(OpenedKey {
            row: sealed_row.row,
            secret,
        })
    }

    /// Creates a key of the scope's owner. The first key of an owner for a provider is its default.
    ///
    /// # Errors
    ///
    /// [`KeysError::AccountPending`], [`KeysError::AccountDisabled`], [`KeysError::Forbidden`] or
    /// [`KeysError::NotFound`] for an actor that may not write keys of the scope,
    /// [`KeysError::Crypto`] when the secret cannot be sealed, and as [`KeyStore::list`] when the
    /// database fails.
    #[instrument(skip_all)]
    pub async fn create(
        &self,
        scope: OwnerScope,
        input: &CreateStoredKey<'_>,
    ) -> Result<CredentialRow, KeysError> {
        let actor = scope.actor().user_id();
        let mut tx = self.pool.begin().await.map_err(DataError::from)?;
        lock_and_authorize(&mut tx, scope).await?;
        let id = ProviderCredentialId::generate(&*self.ids);
        let sealed = match input.secret {
            Some(secret) => Some(seal_secret(&self.keyring, id, secret)?),
            None => None,
        };
        let hint = input.secret.and_then(compute_hint);
        let new = NewCredential {
            id,
            owner_id: scope.owner(),
            provider_id: input.provider_id,
            label: input.label,
            secret: sealed.as_deref(),
            config: input.config,
            settings: input.settings,
            hint: hint.as_deref(),
            status: input.status,
            checked_at: input.checked_at,
            notice_accepted_at: input.notice_accepted_at,
            actor,
        };
        let row = credentials::insert(&mut tx, &new).await?;
        let event = AuditEvent::ProviderKeyCreated {
            actor,
            team: team_of(scope),
            key: row.id,
            provider_id: row.provider_id.clone(),
        };
        self.audit.record(&mut tx, &event).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(row)
    }

    /// Applies `patch` to the key `id` of the scope's owner. A new secret is sealed and written as
    /// a rotation.
    ///
    /// # Errors
    ///
    /// [`KeysError::Conflict`] when a write of `config` or `secret` carries no expected revision or
    /// the revision moved, [`KeysError::Validation`] when `is_default` is set to `false` on the
    /// default key, as [`KeysError::NotFound`] when the owner has no such key, [`KeysError::Crypto`]
    /// when a secret cannot be sealed, and as [`KeyStore::create`] for an actor that may not write
    /// or for a database failure.
    #[instrument(skip_all)]
    pub async fn update(
        &self,
        scope: OwnerScope,
        id: ProviderCredentialId,
        patch: &UpdateStoredKey<'_>,
    ) -> Result<CredentialRow, KeysError> {
        let mut tx = self.pool.begin().await.map_err(DataError::from)?;
        lock_and_authorize(&mut tx, scope).await?;
        let writes_guarded = patch.config.is_some() || patch.secret.is_some();
        if writes_guarded && patch.expected_revision.is_none() {
            return Err(KeysError::Conflict);
        }
        if patch.is_default == Some(false) {
            let existing = credentials::get_for_owner(&mut tx, scope.owner(), id)
                .await?
                .ok_or(KeysError::NotFound)?;
            if existing.is_default {
                return Err(KeysError::Validation(
                    "choose another key as the default instead",
                ));
            }
        }
        let now = self.clock.now();
        let (sealed, hint) = match patch.secret {
            Some(secret) => (
                Some(seal_secret(&self.keyring, id, secret)?),
                compute_hint(secret),
            ),
            None => (None, None),
        };
        let change = CredentialPatch {
            label: patch.label,
            is_default: patch.is_default,
            config: patch.config,
            settings: patch.settings,
            secret: sealed.as_deref(),
            hint: patch.secret.map(|_| hint.as_deref()),
            status: patch.status,
            checked_at: patch.checked_at,
            rotated_at: patch.secret.map(|_| now),
            expected_revision: patch.expected_revision,
            actor: scope.actor().user_id(),
        };
        let row = outcome(credentials::update(&mut tx, scope.owner(), id, &change).await?)?;
        if patch.secret.is_some() {
            let event = AuditEvent::ProviderKeyRotated {
                actor: scope.actor().user_id(),
                team: team_of(scope),
                key: row.id,
                provider_id: row.provider_id.clone(),
            };
            self.audit.record(&mut tx, &event).await?;
        }
        tx.commit().await.map_err(DataError::from)?;
        Ok(row)
    }

    /// Replaces the secret of the key `id` of the scope's owner, when its revision is still
    /// `expected_revision`, and records the rotation.
    ///
    /// # Errors
    ///
    /// [`KeysError::Conflict`] when the revision moved, [`KeysError::NotFound`] when the owner has
    /// no such key, [`KeysError::Crypto`] when the secret cannot be sealed, and as
    /// [`KeyStore::create`] for an actor that may not write or for a database failure.
    #[instrument(skip_all)]
    pub async fn rotate(
        &self,
        scope: OwnerScope,
        id: ProviderCredentialId,
        expected_revision: i64,
        secret: &SecretString,
        status: KeyStatus,
        checked_at: Option<OffsetDateTime>,
    ) -> Result<CredentialRow, KeysError> {
        let actor = scope.actor().user_id();
        let mut tx = self.pool.begin().await.map_err(DataError::from)?;
        lock_and_authorize(&mut tx, scope).await?;
        let sealed = seal_secret(&self.keyring, id, secret)?;
        let hint = compute_hint(secret);
        let now = self.clock.now();
        let row = outcome(
            credentials::rotate(
                &mut tx,
                scope.owner(),
                id,
                expected_revision,
                &sealed,
                hint.as_deref(),
                status,
                checked_at,
                now,
                actor,
            )
            .await?,
        )?;
        let event = AuditEvent::ProviderKeyRotated {
            actor,
            team: team_of(scope),
            key: row.id,
            provider_id: row.provider_id.clone(),
        };
        self.audit.record(&mut tx, &event).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(row)
    }

    /// Writes the result of a check of the key `id` of the scope's owner, when its revision is
    /// still the one that was checked and no later check was written meanwhile. No audit event is
    /// recorded.
    ///
    /// # Errors
    ///
    /// [`KeysError::Conflict`] when the revision moved or a later check was written, [`KeysError::NotFound`] when the owner has
    /// no such key, and as [`KeyStore::create`] for an actor that may not write or for a database
    /// failure.
    #[instrument(skip_all)]
    pub async fn set_status(
        &self,
        scope: OwnerScope,
        id: ProviderCredentialId,
        check: &CheckResult,
    ) -> Result<CredentialRow, KeysError> {
        let actor = scope.actor().user_id();
        let mut tx = self.pool.begin().await.map_err(DataError::from)?;
        lock_and_authorize(&mut tx, scope).await?;
        let row =
            outcome(credentials::set_status(&mut tx, scope.owner(), id, check, actor).await?)?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(row)
    }

    /// Deletes the key `id` of the scope's owner, promoting the oldest remaining key when it was
    /// the default, and records the deletion.
    ///
    /// # Errors
    ///
    /// [`KeysError::NotFound`] when the owner has no such key, and as [`KeyStore::create`] for an
    /// actor that may not write or for a database failure.
    #[instrument(skip_all)]
    pub async fn delete(
        &self,
        scope: OwnerScope,
        id: ProviderCredentialId,
    ) -> Result<CredentialRow, KeysError> {
        let actor = scope.actor().user_id();
        let mut tx = self.pool.begin().await.map_err(DataError::from)?;
        lock_and_authorize(&mut tx, scope).await?;
        let row = credentials::delete_and_promote_default(&mut tx, scope.owner(), id)
            .await?
            .ok_or(KeysError::NotFound)?;
        let event = AuditEvent::ProviderKeyDeleted {
            actor,
            team: team_of(scope),
            key: row.id,
            provider_id: row.provider_id.clone(),
        };
        self.audit.record(&mut tx, &event).await?;
        tx.commit().await.map_err(DataError::from)?;
        Ok(row)
    }

    /// Re-wraps every sealed secret under the keyring's current master key, in batches of
    /// `batch_size`.
    ///
    /// # Errors
    ///
    /// [`KeysError::Crypto`] is never returned for one bad value, which is counted as failed; as
    /// [`KeysError::Internal`] when the database fails.
    #[instrument(skip_all)]
    pub async fn rewrap_all(&self, batch_size: i64) -> Result<RewrapReport, KeysError> {
        rewrap_all(&self.pool, &self.keyring, batch_size).await
    }
}

/// The associated data of a key's sealed secret: its row in `provider_credentials.secret`.
fn aad(id: ProviderCredentialId) -> Aad {
    Aad::new("provider_credentials", "secret", id.as_uuid())
}

/// The team of a team scope, and `None` for a personal scope.
fn team_of(scope: OwnerScope) -> Option<TeamId> {
    (!scope.is_personal()).then(|| TeamId::from_uuid(scope.owner().as_uuid()))
}

/// Seals `secret` for the row `id` under the current master key.
fn seal_secret(
    keyring: &Keyring,
    id: ProviderCredentialId,
    secret: &SecretString,
) -> Result<Vec<u8>, CryptoError> {
    let value: SecretBox<[u8]> = SecretBox::new(secret.expose_secret().as_bytes().into());
    let sealed = keyring.seal(&value, &aad(id))?;
    Ok(sealed.into_bytes())
}

/// Locks and authorizes a write of `scope`, in the lock order of `axon-data`: the team row when the
/// scope is a team's, then the actor's user row, then the live status and team role. Locks are
/// taken before the checks so that neither a demotion, a removal, a disabling nor a deletion can
/// commit between them and the write.
async fn lock_and_authorize(
    tx: &mut PgTransaction<'_>,
    scope: OwnerScope,
) -> Result<(), KeysError> {
    let team = team_of(scope);
    let actor = scope.actor().user_id();
    if let Some(team) = team
        && !teams::lock(tx, team).await?
    {
        return Err(KeysError::NotFound);
    }
    if !users::lock(tx, actor).await? {
        return Err(KeysError::NotFound);
    }
    let user = users::get(&mut *tx, actor)
        .await?
        .ok_or(KeysError::NotFound)?;
    match user.status {
        UserStatus::Active => {}
        UserStatus::Pending => return Err(KeysError::AccountPending),
        UserStatus::Disabled => return Err(KeysError::AccountDisabled),
    }
    if let Some(team) = team {
        match teams::member_role(&mut *tx, team, actor).await? {
            None => return Err(KeysError::NotFound),
            Some(TeamRole::Member) => return Err(KeysError::Forbidden),
            Some(TeamRole::Owner) => {}
        }
    }
    Ok(())
}

/// The row a guarded write updated, or the error its outcome stands for.
fn outcome(outcome: UpdateOutcome) -> Result<CredentialRow, KeysError> {
    match outcome {
        UpdateOutcome::Updated(row) => Ok(row),
        UpdateOutcome::NotFound => Err(KeysError::NotFound),
        UpdateOutcome::RevisionMoved => Err(KeysError::Conflict),
    }
}

/// Re-wraps every sealed provider secret under `keyring`'s current master key, in batches of
/// `batch_size`. A value that cannot be read or re-wrapped is logged with its credential id, counted
/// as failed and skipped; a database error ends the run.
///
/// # Errors
///
/// [`KeysError::Unavailable`] or [`KeysError::Internal`] when the database fails.
#[instrument(skip_all)]
pub async fn rewrap_all(
    pool: &PgPool,
    keyring: &Keyring,
    batch_size: i64,
) -> Result<RewrapReport, KeysError> {
    let header = keyring.current_header();
    let mut rewrapped = 0_u64;
    let mut skipped = 0_u64;
    let mut failed = 0_u64;
    let mut after: Option<ProviderCredentialId> = None;
    let mut conn = pool.acquire().await.map_err(DataError::from)?;
    loop {
        let rows = credentials::list_stale_secrets(&mut conn, &header, after, batch_size).await?;
        let Some(last) = rows.last().map(|(id, _)| *id) else {
            break;
        };
        after = Some(last);
        for (id, bytes) in rows {
            let result = Sealed::from_bytes(bytes)
                .and_then(|sealed| keyring.rewrap(&sealed).map(|fresh| (sealed, fresh)));
            match result {
                Ok((sealed, fresh)) => {
                    let written = credentials::compare_and_swap_secret(
                        &mut conn,
                        id,
                        sealed.as_bytes(),
                        fresh.as_bytes(),
                    )
                    .await?;
                    if written {
                        rewrapped += 1;
                    } else {
                        skipped += 1;
                    }
                }
                Err(error) => {
                    failed += 1;
                    warn!(
                        credential_id = %id,
                        error = %error,
                        "cannot re-wrap a provider credential secret"
                    );
                }
            }
        }
    }
    let remaining = credentials::count_stale_secrets(&mut conn, &header).await?;
    Ok(RewrapReport {
        rewrapped,
        skipped,
        failed,
        remaining,
    })
}
