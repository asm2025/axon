//! Verifying an access token against the cached signing keys.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use axon_config::JwtAlgorithm;
use axon_core::Clock;
use jsonwebtoken::errors::ErrorKind;
use jsonwebtoken::jwk::{JwkSet, KeyAlgorithm, PublicKeyUse};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde_json::{Map, Value};
use time::OffsetDateTime;
use tokio::sync::OwnedMutexGuard;
use tracing::{Instrument as _, instrument, warn};

use super::{JwksSource, OidcError, VerifierConfig, normalize_issuer};
use crate::Unauthenticated;

/// How long after an attempt to fetch the keys an unknown `kid` may cause the next one.
pub const KID_REFETCH_INTERVAL: Duration = Duration::from_mins(1);

/// The first wait after a failed load in [`OidcVerifier::keep_fresh`], and the longest.
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_mins(1);

/// The longest subject accepted, in bytes: OIDC Core caps it at 255 ASCII characters.
const MAX_SUBJECT_BYTES: usize = 255;

/// A token whose signature and claims hold.
pub struct VerifiedToken {
    pub subject: String,
    pub claims: Map<String, Value>,
}

/// The claims hold personal data, so only the subject is printed.
impl fmt::Debug for VerifiedToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifiedToken")
            .field("subject", &self.subject)
            .finish_non_exhaustive()
    }
}

/// Why a token was not verified.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum VerifyError {
    #[error("the signing keys are not loaded yet")]
    NotLoaded,
    #[error("unauthenticated")]
    Rejected(Unauthenticated),
}

impl From<Unauthenticated> for VerifyError {
    fn from(reason: Unauthenticated) -> Self {
        Self::Rejected(reason)
    }
}

/// One signing key, built once per fetch.
struct Key {
    decoding: DecodingKey,
    /// The key's own `alg`. Kept as the JWK states it, so that one that names no signature
    /// algorithm never matches a token's.
    algorithm: Option<KeyAlgorithm>,
}

/// The usable keys of a set, by `kid`.
type KeyMap = HashMap<String, Key>;

fn key_map(set: &JwkSet) -> KeyMap {
    set.keys
        .iter()
        .filter(|jwk| jwk.common.public_key_use != Some(PublicKeyUse::Encryption))
        .filter_map(|jwk| {
            let kid = jwk.common.key_id.clone()?;
            let key = Key {
                decoding: DecodingKey::from_jwk(jwk).ok()?,
                algorithm: jwk.common.key_algorithm,
            };
            Some((kid, key))
        })
        .collect()
}

fn algorithm_of(algorithm: JwtAlgorithm) -> Algorithm {
    match algorithm {
        JwtAlgorithm::Rs256 => Algorithm::RS256,
        JwtAlgorithm::Rs384 => Algorithm::RS384,
        JwtAlgorithm::Rs512 => Algorithm::RS512,
        JwtAlgorithm::Ps256 => Algorithm::PS256,
        JwtAlgorithm::Ps384 => Algorithm::PS384,
        JwtAlgorithm::Ps512 => Algorithm::PS512,
        JwtAlgorithm::Es256 => Algorithm::ES256,
        JwtAlgorithm::Es384 => Algorithm::ES384,
        JwtAlgorithm::EdDsa => Algorithm::EdDSA,
    }
}

/// Verifies access tokens against the keys of one issuer.
pub struct OidcVerifier {
    config: VerifierConfig,
    algorithms: Vec<Algorithm>,
    /// Shared with the task a request fetches in, which may outlive that request.
    cache: Arc<KeyCache>,
}

/// The keys, and what fetching them takes.
struct KeyCache {
    source: Arc<dyn JwksSource>,
    clock: Arc<dyn Clock>,
    /// `None` until a key set has been fetched.
    keys: RwLock<Option<Arc<KeyMap>>>,
    /// When the last fetch was started, whether or not it succeeded.
    attempted: Mutex<Option<OffsetDateTime>>,
    /// Held over every fetch, so that only one runs at a time.
    fetching: Arc<tokio::sync::Mutex<()>>,
}

impl OidcVerifier {
    /// A verifier without keys: [`OidcVerifier::refresh`] or [`OidcVerifier::keep_fresh`] loads
    /// them.
    #[must_use]
    pub fn new(config: VerifierConfig, source: Arc<dyn JwksSource>, clock: Arc<dyn Clock>) -> Self {
        let algorithms = config
            .algorithms
            .iter()
            .copied()
            .map(algorithm_of)
            .collect();
        let cache = KeyCache {
            source,
            clock,
            keys: RwLock::new(None),
            attempted: Mutex::new(None),
            fetching: Arc::default(),
        };
        Self {
            config,
            algorithms,
            cache: Arc::new(cache),
        }
    }

    /// Whether a key set has been loaded.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.cache.keys().is_some()
    }

    /// Fetches the keys now.
    ///
    /// # Errors
    ///
    /// The source's error. The keys loaded before, if any, stay.
    pub async fn refresh(&self) -> Result<(), OidcError> {
        let _fetching = self.cache.fetching.lock().await;
        self.cache.stamp();
        self.cache.load().await
    }

    /// Loads the keys and then refreshes them `every` so often. A failure is retried after one
    /// second, doubling up to a minute, with the old keys kept. It never returns, and is meant to
    /// run as a task.
    pub async fn keep_fresh(&self, every: Duration) {
        let mut retry = FIRST_RETRY;
        loop {
            match self.refresh().await {
                Ok(()) => {
                    retry = FIRST_RETRY;
                    tokio::time::sleep(every).await;
                }
                Err(error) => {
                    warn_not_fetched(&error);
                    tokio::time::sleep(retry).await;
                    retry = (retry * 2).min(LAST_RETRY);
                }
            }
        }
    }

    /// Checks the signature and the claims of `token`.
    ///
    /// # Errors
    ///
    /// [`VerifyError::NotLoaded`] while there are no keys, and [`VerifyError::Rejected`] with the
    /// reason for every token that does not hold.
    #[instrument(skip_all)]
    pub async fn verify(&self, token: &str) -> Result<VerifiedToken, VerifyError> {
        let header = decode_header(token).map_err(|_| Unauthenticated::Malformed)?;
        if !self.algorithms.contains(&header.alg) {
            return Err(Unauthenticated::AlgorithmNotAllowed.into());
        }
        let kid = header.kid.ok_or(Unauthenticated::MissingKid)?;
        let keys = self.keys_for(&kid).await.ok_or(VerifyError::NotLoaded)?;
        let key = keys.get(&kid).ok_or(Unauthenticated::UnknownKey)?;
        // The key's own `alg`, when it states one, and in any case its family must fit the
        // header. `jsonwebtoken` reports the latter as a bad key, so it is checked here.
        let other_than_stated = key
            .algorithm
            .is_some_and(|own| own != KeyAlgorithm::from(header.alg));
        if other_than_stated || key.decoding.family() != header.alg.family() {
            return Err(Unauthenticated::AlgorithmNotAllowed.into());
        }
        let claims = self.signed_claims(token, &key.decoding, header.alg)?;
        let subject = self.check_claims(&claims)?;
        Ok(VerifiedToken { subject, claims })
    }

    /// The claims of `token`, once its signature and audience hold.
    fn signed_claims(
        &self,
        token: &str,
        key: &DecodingKey,
        alg: Algorithm,
    ) -> Result<Map<String, Value>, Unauthenticated> {
        let mut validation = Validation::new(alg);
        // `jsonwebtoken` reads the system time; `check_claims` uses the injected clock. It
        // compares issuers as they are; `check_claims` normalizes them.
        validation.validate_exp = false;
        validation.validate_nbf = false;
        validation.set_audience(&self.config.audiences);
        // Not `iss`: a number there counts as missing, and it is the wrong issuer.
        validation.set_required_spec_claims(&["aud", "exp"]);
        decode::<Map<String, Value>>(token, key, &validation)
            .map(|token| token.claims)
            .map_err(|error| match error.kind() {
                ErrorKind::InvalidSignature => Unauthenticated::BadSignature,
                ErrorKind::InvalidAudience => Unauthenticated::WrongAudience,
                _ => Unauthenticated::Malformed,
            })
    }

    /// The subject, once the issuer and the times hold.
    fn check_claims(&self, claims: &Map<String, Value>) -> Result<String, Unauthenticated> {
        match claims.get("iss") {
            None | Some(Value::Null) => return Err(Unauthenticated::Malformed),
            Some(Value::String(issuer)) if normalize_issuer(issuer) == self.config.issuer => {}
            Some(_) => return Err(Unauthenticated::WrongIssuer),
        }

        // A NumericDate is seconds since the epoch and may have a fraction.
        let now = (self.cache.clock.now() - OffsetDateTime::UNIX_EPOCH).as_seconds_f64();
        let leeway = self.config.leeway.as_secs_f64();
        let expires = claims
            .get("exp")
            .and_then(Value::as_f64)
            .ok_or(Unauthenticated::Malformed)?;
        if now > expires + leeway {
            return Err(Unauthenticated::Expired);
        }
        if let Some(not_before) = claims.get("nbf") {
            let not_before = not_before.as_f64().ok_or(Unauthenticated::Malformed)?;
            if now + leeway < not_before {
                return Err(Unauthenticated::NotYetValid);
            }
        }

        let subject = claims
            .get("sub")
            .and_then(Value::as_str)
            .filter(|subject| !subject.is_empty())
            .ok_or(Unauthenticated::MissingSubject)?;
        // OpenID Connect caps a subject at 255 ASCII characters; one with a control character (a
        // NUL, which Postgres refuses in `text`) or past the cap cannot be stored.
        if subject.len() > MAX_SUBJECT_BYTES || subject.chars().any(char::is_control) {
            return Err(Unauthenticated::Malformed);
        }
        Ok(subject.to_owned())
    }

    /// The keys to look `kid` up in, refetched first when it is not among them and the last attempt
    /// is old enough. `None` while no key set has been loaded.
    async fn keys_for(&self, kid: &str) -> Option<Arc<KeyMap>> {
        let cache = &self.cache;
        let keys = cache.keys()?;
        // The attempt time is read before the mutex is taken: while a fetch hangs, an unknown
        // `kid` is answered at once instead of queueing behind it.
        if keys.contains_key(kid) || !cache.may_refetch() {
            return Some(keys);
        }
        let fetching = Arc::clone(&cache.fetching).lock_owned().await;
        // Another request may have fetched while this one waited.
        if !cache.keys()?.contains_key(kid) && cache.may_refetch() {
            self.refetch(fetching).await;
        }
        cache.keys()
    }

    /// Fetches in a task of its own, which holds `fetching`, and waits for it. A request that is
    /// dropped meanwhile, by a client that disconnects, leaves the fetch running: otherwise its
    /// attempt would count and bring nothing, and anyone could keep new keys out that way.
    async fn refetch(&self, fetching: OwnedMutexGuard<()>) {
        // Stamped here, not in the task, which may not have run when the next unknown `kid` looks.
        self.cache.stamp();
        let cache = Arc::clone(&self.cache);
        let task = async move {
            let _fetching = fetching;
            if let Err(error) = cache.load().await {
                warn_not_fetched(&error);
            }
        };
        if let Err(error) = tokio::spawn(task.in_current_span()).await {
            warn!(
                error = &error as &dyn std::error::Error,
                "the task fetching the signing keys did not finish"
            );
        }
    }
}

impl KeyCache {
    fn keys(&self) -> Option<Arc<KeyMap>> {
        self.keys
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn may_refetch(&self) -> bool {
        let attempted = *self
            .attempted
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        // A negative elapsed time (the clock stepped back) is no reason to wait.
        attempted.is_none_or(|at| {
            let elapsed = self.clock.now() - at;
            elapsed.is_negative() || elapsed >= KID_REFETCH_INTERVAL
        })
    }

    /// Records an attempt. Called before the fetch, so that failed and unfinished ones count.
    fn stamp(&self) {
        *self
            .attempted
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(self.clock.now());
    }

    /// Fetches the keys and keeps them. The caller holds `fetching` and has stamped the attempt.
    async fn load(&self) -> Result<(), OidcError> {
        let keys = Arc::new(key_map(&self.source.fetch().await?));
        *self.keys.write().unwrap_or_else(PoisonError::into_inner) = Some(keys);
        Ok(())
    }
}

fn warn_not_fetched(error: &OidcError) {
    warn!(
        error = error as &dyn std::error::Error,
        "cannot fetch the identity provider's signing keys"
    );
}
