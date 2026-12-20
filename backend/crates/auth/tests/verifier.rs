//! Discovery, the JWKS cache and the verification of access tokens. No database.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axon_auth::Unauthenticated;
use axon_auth::oidc::{
    BoxFuture, JwksSource, OidcDiscovery, OidcError, OidcVerifier, VerifiedToken, VerifierConfig,
    VerifyError,
};
use axon_auth::testkit::{StaticJwks, TestIssuer, auth_settings, t0};
use axon_config::{AuthMode, JwtAlgorithm};
use axon_core::ManualClock;
use axon_http::testkit::{mock_server, test_client};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::Algorithm;
use jsonwebtoken::jwk::{JwkSet, KeyAlgorithm, PublicKeyUse};
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::string::string_regex;
use proptest::test_runner::{Config as ProptestConfig, RngAlgorithm, TestRng, TestRunner};
use secrecy::SecretString;
use serde_json::{Value, json};
use time::OffsetDateTime;
use tokio::sync::Semaphore;
use tokio::task::{JoinHandle, yield_now};
use tokio::time::{sleep, timeout};
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

const DISCOVERY_PATH: &str = "/.well-known/openid-configuration";

/// An issuer, a verifier that has loaded its keys once from `source`, and the verifier's clock.
struct Setup {
    issuer: TestIssuer,
    source: Arc<StaticJwks>,
    clock: ManualClock,
    verifier: Arc<OidcVerifier>,
}

impl Setup {
    async fn new() -> Self {
        let issuer = TestIssuer::start().await.unwrap();
        let keys = served_keys(&issuer).await;
        Self::with(issuer, keys, |_| {}).await
    }

    /// Loads `keys`, with the test settings for `issuer` as changed by `change`.
    async fn with(
        issuer: TestIssuer,
        keys: JwkSet,
        change: impl FnOnce(&mut VerifierConfig),
    ) -> Self {
        let mut config = config(&issuer.issuer());
        change(&mut config);
        let source = Arc::new(StaticJwks::new(keys));
        let clock = ManualClock::new(t0());
        let verifier = Arc::new(verifier(config, source.clone(), &clock));
        verifier.refresh().await.unwrap();
        Self {
            issuer,
            source,
            clock,
            verifier,
        }
    }

    /// A token of the test issuer that nothing is wrong with.
    fn good_token(&self) -> String {
        self.issuer.token("alice").sign().unwrap()
    }

    async fn refusal(&self, token: &str) -> Unauthenticated {
        refusal(self.verifier.verify(token).await)
    }
}

/// The verifier settings of the test settings for `issuer`.
fn config(issuer: &str) -> VerifierConfig {
    let settings = auth_settings(issuer, AuthMode::Oidc).unwrap();
    VerifierConfig::from_settings(&settings.oidc).unwrap()
}

fn verifier(
    config: VerifierConfig,
    source: Arc<dyn JwksSource>,
    clock: &ManualClock,
) -> OidcVerifier {
    OidcVerifier::new(config, source, Arc::new(clock.clone()))
}

/// The JWKS `issuer` serves now.
async fn served_keys(issuer: &TestIssuer) -> JwkSet {
    OidcDiscovery::new(test_client().unwrap(), &issuer.issuer())
        .fetch()
        .await
        .unwrap()
}

/// A good token in all but its key id, which no key has.
fn unknown_kid_token(issuer: &TestIssuer) -> String {
    let kid = Uuid::now_v7().to_string();
    issuer.token("alice").kid(Some(&kid)).sign().unwrap()
}

fn refusal(result: Result<VerifiedToken, VerifyError>) -> Unauthenticated {
    match result {
        Err(VerifyError::Rejected(reason)) => reason,
        other => panic!("not a rejection: {other:?}"),
    }
}

/// `token` with the last character of its signature changed. That character of an RS256 or ES256
/// signature carries two bits, so the replacement must be one of the four that are valid base64.
fn with_another_signature(token: &str) -> String {
    let (rest, last) = token.split_at(token.len() - 1);
    let other = if last == "A" { "Q" } else { "A" };
    format!("{rest}{other}")
}

/// Waits, without moving a clock, until `condition` holds.
async fn until(condition: impl Fn() -> bool) {
    timeout(Duration::from_secs(5), async {
        while !condition() {
            yield_now().await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn accepts_rs256_and_es256() {
    let setup = Setup::new().await;

    for builder in [
        setup.issuer.token("alice"),
        setup.issuer.token("alice").es256(),
    ] {
        let token = builder
            .claim("email", json!("alice@example.test"))
            .sign()
            .unwrap();
        let verified = setup.verifier.verify(&token).await.unwrap();

        assert_eq!(verified.subject, "alice");
        assert_eq!(verified.claims["email"], json!("alice@example.test"));
        assert_eq!(verified.claims["iss"], json!(setup.issuer.issuer()));
        let printed = format!("{verified:?}");
        assert!(printed.contains("alice"), "{printed}");
        assert!(!printed.contains("example.test"), "{printed}");
    }
    assert_eq!(setup.source.fetches(), 1);
}

#[tokio::test]
async fn refuses_wrong_issuer_audience_and_times() {
    use Unauthenticated::{
        Expired, Malformed, MissingSubject, NotYetValid, WrongAudience, WrongIssuer,
    };

    let setup = Setup::new().await;
    let token = || setup.issuer.token("alice");
    let seconds = time::Duration::seconds;
    let now = (t0() - OffsetDateTime::UNIX_EPOCH).as_seconds_f64();

    for (case, builder, reason) in [
        (
            "another iss",
            token().issuer("https://elsewhere.test"),
            WrongIssuer,
        ),
        ("no iss", token().without("iss"), Malformed),
        ("a null iss", token().claim("iss", Value::Null), Malformed),
        (
            "another aud",
            token().audience(json!("other")),
            WrongAudience,
        ),
        (
            "other auds",
            token().audience(json!(["other", "another"])),
            WrongAudience,
        ),
        ("an empty aud", token().audience(json!([])), WrongAudience),
        ("no aud", token().without("aud"), Malformed),
        ("no exp", token().without("exp"), Malformed),
        (
            "expired 61 s ago",
            token().expires(t0() - seconds(61)),
            Expired,
        ),
        (
            "expired 60.5 s ago",
            token().claim("exp", json!(now - 60.5)),
            Expired,
        ),
        (
            "exp a string",
            token().claim("exp", json!("later")),
            Malformed,
        ),
        (
            "nbf 61 s ahead",
            token().not_before(t0() + seconds(61)),
            NotYetValid,
        ),
        (
            "nbf a string",
            token().claim("nbf", json!("soon")),
            Malformed,
        ),
        ("no sub", token().without("sub"), MissingSubject),
        (
            "an empty sub",
            token().claim("sub", json!("")),
            MissingSubject,
        ),
        (
            "a numeric sub",
            token().claim("sub", json!(7)),
            MissingSubject,
        ),
    ] {
        let token = builder.sign().unwrap();
        assert_eq!(setup.refusal(&token).await, reason, "{case}");
    }

    // An `iss` that is there but is no string names the wrong issuer.
    for iss in [
        json!([setup.issuer.issuer()]),
        json!(7),
        json!(true),
        json!({}),
    ] {
        let signed = token().claim("iss", iss.clone()).sign().unwrap();
        assert_eq!(setup.refusal(&signed).await, WrongIssuer, "{iss}");
    }

    for (case, builder) in [
        (
            "aud in an array",
            token().audience(json!(["other", "axon-test"])),
        ),
        ("expired 59 s ago", token().expires(t0() - seconds(59))),
        (
            "a fractional exp ahead",
            token().claim("exp", json!(now + 30.5)),
        ),
        ("nbf 59 s ahead", token().not_before(t0() + seconds(59))),
        ("no nbf", token().without("nbf")),
    ] {
        let token = builder.sign().unwrap();
        let result = setup.verifier.verify(&token).await;
        assert!(result.is_ok(), "{case}: {result:?}");
    }
}

#[tokio::test]
async fn a_token_for_another_client_is_refused() {
    let setup = Setup::new().await;
    let settings = auth_settings(&setup.issuer.issuer(), AuthMode::Oidc).unwrap();
    let oidc = settings.oidc;

    for client in [oidc.web_client_id, oidc.app_client_id, oidc.cli_client_id]
        .into_iter()
        .flatten()
    {
        let token = setup
            .issuer
            .token("alice")
            .audience(json!(client))
            .sign()
            .unwrap();
        assert_eq!(
            setup.refusal(&token).await,
            Unauthenticated::WrongAudience,
            "{client}"
        );
    }
}

#[tokio::test]
async fn refuses_subjects_that_cannot_be_stored() {
    let setup = Setup::new().await;
    let token = || setup.issuer.token("alice");

    // Postgres refuses NUL in `text`, and OIDC caps a subject at 255 ASCII characters.
    for (case, subject) in [
        ("a NUL", "al\u{0}ice".to_owned()),
        ("a newline", "al\nice".to_owned()),
        ("256 characters", "a".repeat(256)),
    ] {
        let signed = token().claim("sub", json!(subject)).sign().unwrap();
        assert_eq!(
            setup.refusal(&signed).await,
            Unauthenticated::Malformed,
            "{case}"
        );
    }
    let longest = token().claim("sub", json!("a".repeat(255))).sign().unwrap();
    let verified = setup.verifier.verify(&longest).await.unwrap();
    assert_eq!(verified.subject.len(), 255);
}

#[tokio::test]
async fn refuses_bad_signatures_and_algorithms() {
    use Unauthenticated::{AlgorithmNotAllowed, BadSignature, Malformed, MissingKid, UnknownKey};

    let setup = Setup::new().await;
    let token = || setup.issuer.token("alice");

    for good in [setup.good_token(), token().es256().sign().unwrap()] {
        let changed = with_another_signature(&good);
        assert_eq!(setup.refusal(&changed).await, BadSignature);
    }
    for garbage in ["", "a.b.c", "not a token"] {
        assert_eq!(setup.refusal(garbage).await, Malformed, "{garbage:?}");
    }
    assert_eq!(
        setup.refusal(&setup.issuer.unsigned("alice")).await,
        Malformed
    );
    let confused = setup.issuer.hs256_with_public_key("alice").unwrap();
    assert_eq!(setup.refusal(&confused).await, AlgorithmNotAllowed);
    let other_signature = token()
        .es256()
        .header_alg(Algorithm::RS256)
        .kid(Some("rsa-1"))
        .sign()
        .unwrap();
    assert_eq!(setup.refusal(&other_signature).await, BadSignature);
    let no_kid = token().kid(None).sign().unwrap();
    assert_eq!(setup.refusal(&no_kid).await, MissingKid);

    // The EC key's own `alg` does not fit a header that says RS256.
    let names_the_ec_key = token().kid(Some("ec-1")).sign().unwrap();
    assert_eq!(setup.refusal(&names_the_ec_key).await, AlgorithmNotAllowed);

    // Without an `alg` on the key, its family still does not fit.
    let mut keys = served_keys(&setup.issuer).await;
    for jwk in &mut keys.keys {
        jwk.common.key_algorithm = None;
    }
    setup.source.set(keys);
    setup.verifier.refresh().await.unwrap();
    assert_eq!(setup.refusal(&names_the_ec_key).await, AlgorithmNotAllowed);
    let names_the_rsa_key = token().es256().kid(Some("rsa-1")).sign().unwrap();
    assert_eq!(setup.refusal(&names_the_rsa_key).await, AlgorithmNotAllowed);
    assert!(setup.verifier.verify(&setup.good_token()).await.is_ok());

    // A key for something else than a signature verifies nothing.
    let mut keys = served_keys(&setup.issuer).await;
    keys.keys[0].common.key_algorithm = Some(KeyAlgorithm::RSA_OAEP);
    keys.keys[1].common.public_key_use = Some(PublicKeyUse::Encryption);
    setup.source.set(keys);
    setup.verifier.refresh().await.unwrap();
    assert_eq!(
        setup.refusal(&setup.good_token()).await,
        AlgorithmNotAllowed
    );
    let encryption_key = token().es256().sign().unwrap();
    assert_eq!(setup.refusal(&encryption_key).await, UnknownKey);

    let keys = served_keys(&setup.issuer).await;
    let es256_only = Setup::with(setup.issuer, keys, |config| {
        config.algorithms = vec![JwtAlgorithm::Es256];
    })
    .await;
    let rs256 = es256_only.good_token();
    assert_eq!(es256_only.refusal(&rs256).await, AlgorithmNotAllowed);
}

#[tokio::test]
async fn not_ready_until_loaded() {
    let issuer = TestIssuer::start().await.unwrap();
    let source = Arc::new(StaticJwks::new(served_keys(&issuer).await));
    let clock = ManualClock::new(t0());
    let verifier = verifier(config(&issuer.issuer()), source.clone(), &clock);
    let token = issuer.token("alice").sign().unwrap();

    assert!(!verifier.is_ready());
    assert_eq!(
        verifier.verify(&token).await.unwrap_err(),
        VerifyError::NotLoaded
    );
    // Loading is `refresh`'s work, not a request's.
    assert_eq!(source.fetches(), 0);

    verifier.refresh().await.unwrap();

    assert!(verifier.is_ready());
    assert!(verifier.verify(&token).await.is_ok());
}

#[tokio::test]
async fn unknown_kids_refetch_at_most_once_a_minute() {
    let setup = Setup::new().await;
    assert_eq!(setup.source.fetches(), 1);

    for (at, fetches) in [(30, 1), (61, 2), (90, 2)] {
        setup.clock.set(t0() + time::Duration::seconds(at));
        for _ in 0..20 {
            let token = unknown_kid_token(&setup.issuer);
            assert_eq!(setup.refusal(&token).await, Unauthenticated::UnknownKey);
        }
        assert_eq!(setup.source.fetches(), fetches, "at t0 + {at} s");
    }
}

#[tokio::test]
async fn a_clock_step_back_does_not_block_refetching() {
    let setup = Setup::new().await;
    assert_eq!(setup.source.fetches(), 1);

    // The keys were fetched at t0; the clock now reads earlier. An elapsed time below zero is not a
    // reason to wait, or the verifier would stay deaf to new keys until the clock caught up.
    setup.clock.set(t0() - time::Duration::seconds(30));
    let token = unknown_kid_token(&setup.issuer);
    assert_eq!(setup.refusal(&token).await, Unauthenticated::UnknownKey);
    assert_eq!(setup.source.fetches(), 2);

    // The attempt is stamped on the new reading, so the limit applies again from there.
    let token = unknown_kid_token(&setup.issuer);
    assert_eq!(setup.refusal(&token).await, Unauthenticated::UnknownKey);
    assert_eq!(setup.source.fetches(), 2);
}

#[tokio::test]
async fn failed_refetches_are_limited_too() {
    let setup = Setup::new().await;
    setup.source.fail_from_now();
    let good = setup.good_token();

    for (at, fetches) in [(61, 2), (90, 2), (120, 2), (121, 3)] {
        setup.clock.set(t0() + time::Duration::seconds(at));
        for _ in 0..20 {
            let token = unknown_kid_token(&setup.issuer);
            assert_eq!(setup.refusal(&token).await, Unauthenticated::UnknownKey);
        }
        assert_eq!(setup.source.fetches(), fetches, "at t0 + {at} s");
        assert!(setup.verifier.verify(&good).await.is_ok());
        assert!(setup.verifier.is_ready());
    }
}

#[tokio::test]
async fn a_hanging_refetch_does_not_hold_up_unknown_kids() {
    let setup = Setup::new().await;
    setup.source.hang_from_now();
    setup.clock.set(t0() + time::Duration::seconds(61));

    let spawn = |token: String| {
        let verifier = Arc::clone(&setup.verifier);
        tokio::spawn(async move { verifier.verify(&token).await })
    };
    let hanging = spawn(unknown_kid_token(&setup.issuer));
    let within = Duration::from_secs(1);
    // Sent right behind it, before the fetch itself has run: the attempt already counts.
    let right_behind = spawn(unknown_kid_token(&setup.issuer));
    let refused = timeout(within, right_behind).await.unwrap().unwrap();
    assert_eq!(refusal(refused), Unauthenticated::UnknownKey);
    until(|| setup.source.fetches() == 2).await;

    for _ in 0..3 {
        let token = unknown_kid_token(&setup.issuer);
        let refused = timeout(within, setup.refusal(&token)).await.unwrap();
        assert_eq!(refused, Unauthenticated::UnknownKey);
    }
    let good = setup.good_token();
    let accepted = timeout(within, setup.verifier.verify(&good)).await.unwrap();
    assert!(accepted.is_ok(), "{accepted:?}");
    assert_eq!(setup.source.fetches(), 2);
    assert!(!hanging.is_finished());
    hanging.abort();
}

/// Serves `keys`, but holds each fetch until the test lets one through.
struct GatedJwks {
    keys: Mutex<JwkSet>,
    gate: Semaphore,
    fetches: AtomicUsize,
}

impl JwksSource for GatedJwks {
    fn fetch(&self) -> BoxFuture<'_, Result<JwkSet, OidcError>> {
        Box::pin(async move {
            self.fetches.fetch_add(1, Ordering::SeqCst);
            self.gate.acquire().await.unwrap().forget();
            Ok(self.keys.lock().unwrap().clone())
        })
    }
}

/// A verifier that has loaded `issuer`'s keys once from a source whose gate is now shut.
async fn gated(issuer: &TestIssuer) -> (Arc<GatedJwks>, ManualClock, Arc<OidcVerifier>) {
    let source = Arc::new(GatedJwks {
        keys: Mutex::new(served_keys(issuer).await),
        gate: Semaphore::new(1),
        fetches: AtomicUsize::new(0),
    });
    let clock = ManualClock::new(t0());
    let verifier = Arc::new(verifier(config(&issuer.issuer()), source.clone(), &clock));
    verifier.refresh().await.unwrap();
    (source, clock, verifier)
}

#[tokio::test]
async fn a_dropped_request_does_not_cancel_its_refetch() {
    let issuer = TestIssuer::start().await.unwrap();
    let (source, clock, verifier) = gated(&issuer).await;
    issuer.rotate_keys().unwrap();
    *source.keys.lock().unwrap() = served_keys(&issuer).await;
    let rotated = issuer.token("alice").sign().unwrap();
    clock.advance(time::Duration::seconds(61));

    let request = tokio::spawn({
        let verifier = Arc::clone(&verifier);
        let token = unknown_kid_token(&issuer);
        async move { verifier.verify(&token).await }
    });
    until(|| source.fetches.load(Ordering::SeqCst) == 2).await;
    // The client goes away while the keys are on their way.
    request.abort();
    assert!(request.await.unwrap_err().is_cancelled());
    source.gate.add_permits(10);

    let accepted = timeout(Duration::from_secs(5), async {
        loop {
            match verifier.verify(&rotated).await {
                Ok(found) => break found,
                Err(_) => yield_now().await,
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(accepted.subject, "alice");
    assert_eq!(source.fetches.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn requests_waiting_for_a_refetch_do_not_fetch_again() {
    let issuer = TestIssuer::start().await.unwrap();
    let (source, clock, verifier) = gated(&issuer).await;
    let spawn = |token: String| -> JoinHandle<Result<VerifiedToken, VerifyError>> {
        let verifier = Arc::clone(&verifier);
        tokio::spawn(async move { verifier.verify(&token).await })
    };

    clock.advance(time::Duration::seconds(61));
    let fetching = spawn(unknown_kid_token(&issuer));
    until(|| source.fetches.load(Ordering::SeqCst) == 2).await;
    // That fetch is slow: a minute later, further requests queue behind it.
    clock.advance(time::Duration::seconds(61));
    issuer.rotate_keys().unwrap();
    let still_unknown = spawn(unknown_kid_token(&issuer));
    let rotated = spawn(issuer.token("alice").sign().unwrap());
    let late = spawn(unknown_kid_token(&issuer));
    for _ in 0..10 {
        yield_now().await;
    }
    assert_eq!(source.fetches.load(Ordering::SeqCst), 2);
    *source.keys.lock().unwrap() = served_keys(&issuer).await;
    source.gate.add_permits(10);

    let answer = |handle| async move { timeout(Duration::from_secs(5), handle).await.unwrap() };
    let unknown = Unauthenticated::UnknownKey;
    assert_eq!(refusal(answer(fetching).await.unwrap()), unknown);
    // The first in line finds the fetch before it a minute old, and fetches once more.
    assert_eq!(refusal(answer(still_unknown).await.unwrap()), unknown);
    // The others find the key that fetch brought, or its attempt too young to repeat.
    assert_eq!(answer(rotated).await.unwrap().unwrap().subject, "alice");
    assert_eq!(refusal(answer(late).await.unwrap()), unknown);
    assert_eq!(source.fetches.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn key_rotation_is_picked_up() {
    let issuer = TestIssuer::start().await.unwrap();
    let discovery = Arc::new(OidcDiscovery::new(test_client().unwrap(), &issuer.issuer()));
    let clock = ManualClock::new(t0());
    let verifier = verifier(config(&issuer.issuer()), discovery, &clock);
    verifier.refresh().await.unwrap();
    let old = issuer.token("alice").sign().unwrap();
    assert!(verifier.verify(&old).await.is_ok());

    issuer.rotate_keys().unwrap();
    let new = issuer.token("alice").sign().unwrap();
    let fetched = issuer.jwks_requests();
    assert_eq!(
        refusal(verifier.verify(&new).await),
        Unauthenticated::UnknownKey
    );
    assert_eq!(issuer.jwks_requests(), fetched);

    clock.advance(time::Duration::seconds(61));

    assert_eq!(verifier.verify(&new).await.unwrap().subject, "alice");
    assert_eq!(
        refusal(verifier.verify(&old).await),
        Unauthenticated::UnknownKey
    );
    assert_eq!(issuer.jwks_requests(), fetched + 1);
}

#[tokio::test]
async fn a_host_only_issuer_matches_with_or_without_slash() {
    let issuer = TestIssuer::start().await.unwrap();
    let keys = served_keys(&issuer).await;
    let settings = auth_settings("https://idp.test", AuthMode::Oidc).unwrap();
    assert_eq!(
        settings.oidc.issuer.as_ref().unwrap().as_str(),
        "https://idp.test/"
    );
    let config = VerifierConfig::from_settings(&settings.oidc).unwrap();
    assert_eq!(config.issuer, "https://idp.test");
    let clock = ManualClock::new(t0());
    let verifier = verifier(config, Arc::new(StaticJwks::new(keys)), &clock);
    verifier.refresh().await.unwrap();
    let token = |iss: &str| issuer.token("alice").issuer(iss).sign().unwrap();

    for iss in ["https://idp.test", "https://idp.test/"] {
        let result = verifier.verify(&token(iss)).await;
        assert!(result.is_ok(), "{iss}: {result:?}");
    }
    for iss in [
        "https://idp.test/other",
        "https://idp.test//",
        "https://idp.test.evil",
        "http://idp.test",
    ] {
        let result = verifier.verify(&token(iss)).await;
        assert_eq!(refusal(result), Unauthenticated::WrongIssuer, "{iss}");
    }

    let mut without_issuer = settings.oidc.clone();
    without_issuer.issuer = None;
    assert!(VerifierConfig::from_settings(&without_issuer).is_none());
}

#[tokio::test]
async fn discovery_refuses_another_issuer() {
    let (server, client) = mock_server().await.unwrap();
    Mock::given(method("GET"))
        .and(path(DISCOVERY_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "issuer": "https://elsewhere.test",
            "jwks_uri": format!("{}/jwks", server.uri()),
        })))
        .mount(&server)
        .await;
    let discovery = OidcDiscovery::new(client, &server.uri());

    assert!(matches!(
        discovery.document().await,
        Err(OidcError::IssuerMismatch)
    ));
    assert!(matches!(
        discovery.fetch().await,
        Err(OidcError::IssuerMismatch)
    ));
    // Its keys are never asked for.
    let requests = server.received_requests().await.unwrap();
    assert!(requests.iter().all(|r| r.url.path() == DISCOVERY_PATH));
}

#[tokio::test]
async fn discovery_is_read_once_after_it_succeeds() {
    let (server, client) = mock_server().await.unwrap();
    let failing = |status| {
        Mock::given(method("GET"))
            .and(path(DISCOVERY_PATH))
            .respond_with(ResponseTemplate::new(status).set_body_string("<html>"))
            .up_to_n_times(1)
    };
    failing(503).mount(&server).await;
    failing(200).mount(&server).await;
    // The document spells the issuer with the slash the configured one lacks, or the reverse.
    Mock::given(method("GET"))
        .and(path(DISCOVERY_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "issuer": server.uri(),
            "jwks_uri": format!("{}/jwks", server.uri()),
            "something_else": true,
        })))
        .expect(1)
        .mount(&server)
        .await;
    let discovery = OidcDiscovery::new(client, &format!("{}/", server.uri()));

    assert!(matches!(
        discovery.document().await,
        Err(OidcError::Http(_))
    ));
    assert!(matches!(
        discovery.document().await,
        Err(OidcError::Document)
    ));
    for _ in 0..2 {
        let document = discovery.document().await.unwrap();
        assert_eq!(document.issuer, server.uri());
        assert!(document.userinfo_endpoint.is_none());
    }
    let token = SecretString::from("token");
    assert!(matches!(
        discovery.userinfo(&token).await,
        Err(OidcError::NoUserinfo)
    ));
}

#[tokio::test]
async fn loaded_is_none_until_the_document_is_fetched() {
    let issuer = TestIssuer::start().await.unwrap();
    let discovery = OidcDiscovery::new(test_client().unwrap(), &issuer.issuer());

    assert!(discovery.loaded().is_none());

    discovery.document().await.unwrap();
    let loaded = discovery.loaded().unwrap();
    let token_endpoint = format!("{}/token", issuer.issuer());
    assert_eq!(
        loaded.token_endpoint.as_ref().map(axon_http::Url::as_str),
        Some(token_endpoint.as_str())
    );
}

/// Fails `failures` fetches, then serves an empty set.
struct FlakyJwks {
    failures: usize,
    fetches: AtomicUsize,
}

impl JwksSource for FlakyJwks {
    fn fetch(&self) -> BoxFuture<'_, Result<JwkSet, OidcError>> {
        Box::pin(async move {
            if self.fetches.fetch_add(1, Ordering::SeqCst) < self.failures {
                return Err(OidcError::Document);
            }
            Ok(JwkSet { keys: Vec::new() })
        })
    }
}

#[tokio::test(start_paused = true)]
async fn keep_fresh_retries_until_loaded() {
    let source = Arc::new(FlakyJwks {
        failures: 2,
        fetches: AtomicUsize::new(0),
    });
    let clock = ManualClock::new(t0());
    let verifier = Arc::new(verifier(config("https://idp.test"), source.clone(), &clock));
    let task = tokio::spawn({
        let verifier = Arc::clone(&verifier);
        async move { verifier.keep_fresh(Duration::from_hours(1)).await }
    });

    // One second, then two.
    sleep(Duration::from_millis(2900)).await;
    assert!(!verifier.is_ready());
    assert_eq!(source.fetches.load(Ordering::SeqCst), 2);
    sleep(Duration::from_millis(200)).await;
    assert!(verifier.is_ready());
    assert_eq!(source.fetches.load(Ordering::SeqCst), 3);
    task.abort();
}

#[tokio::test]
async fn keep_fresh_backs_off_to_a_minute_and_keeps_the_old_keys() {
    let setup = Setup::new().await;
    tokio::time::pause();
    let task = tokio::spawn({
        let verifier = Arc::clone(&setup.verifier);
        async move { verifier.keep_fresh(Duration::from_secs(100)).await }
    });
    // Its own first load, after the one of `Setup`.
    until(|| setup.source.fetches() == 2).await;
    setup.source.fail_from_now();

    sleep(Duration::from_millis(99_500)).await;
    assert_eq!(setup.source.fetches(), 2);
    // Failures at 100, 101, 103, 107, 115, 131, 163, 223 and 283 s: 64 s is cut to 60.
    sleep(Duration::from_secs(184)).await;
    assert_eq!(setup.source.fetches(), 11);
    assert!(setup.verifier.is_ready());
    assert!(setup.verifier.verify(&setup.good_token()).await.is_ok());
    task.abort();
}

const CASES: usize = 256;

fn small_string() -> BoxedStrategy<String> {
    string_regex(".{0,64}").unwrap().boxed()
}

fn json_value() -> BoxedStrategy<Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::from),
        small_string().prop_map(Value::String),
    ]
    .boxed();
    leaf.prop_recursive(3, 32, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            prop::collection::hash_map(small_string(), inner, 0..4)
                .prop_map(|map| Value::Object(map.into_iter().collect())),
        ]
    })
    .boxed()
}

fn three_segments() -> BoxedStrategy<String> {
    let bytes = prop::collection::vec(any::<u8>(), 0..=4096).boxed();
    (bytes.clone(), bytes.clone(), bytes)
        .prop_map(|(first, second, third)| {
            format!(
                "{}.{}.{}",
                URL_SAFE_NO_PAD.encode(first),
                URL_SAFE_NO_PAD.encode(second),
                URL_SAFE_NO_PAD.encode(third)
            )
        })
        .boxed()
}

fn hostile_header_tokens() -> BoxedStrategy<String> {
    let alg = prop_oneof![
        Just("none".to_owned()),
        Just("HS256".to_owned()),
        Just("hs256".to_owned()),
        Just("RS256".to_owned()),
        Just("ES256".to_owned()),
        Just("PS256".to_owned()),
        Just(String::new()),
    ]
    .boxed();
    let kid = prop_oneof![
        Just(String::new()),
        Just("rsa-1".to_owned()),
        string_regex(".{0,4096}").unwrap().boxed(),
    ]
    .boxed();
    let signature = prop::collection::vec(any::<u8>(), 0..=256)
        .prop_map(|bytes| URL_SAFE_NO_PAD.encode(bytes))
        .boxed();
    (alg, kid, json_value(), signature)
        .prop_map(|(alg, kid, payload, signature)| {
            let header = json!({ "alg": alg, "kid": kid, "typ": "JWT" });
            format!(
                "{}.{}.{}",
                URL_SAFE_NO_PAD.encode(header.to_string()),
                URL_SAFE_NO_PAD.encode(payload.to_string()),
                signature
            )
        })
        .boxed()
}

fn huge_header_tokens() -> BoxedStrategy<String> {
    let pad = prop::collection::vec(b'a'..=b'z', 16_000..=16_384)
        .prop_map(|bytes| String::from_utf8(bytes).unwrap());
    let alg = prop_oneof![Just("RS256"), Just("ES256"), Just("none")];
    (alg, pad)
        .prop_map(|(alg, pad)| {
            let header = json!({ "alg": alg, "kid": "rsa-1", "typ": "JWT", "pad": pad });
            format!(
                "{}.{}.{}",
                URL_SAFE_NO_PAD.encode(header.to_string()),
                URL_SAFE_NO_PAD.encode("{}"),
                URL_SAFE_NO_PAD.encode("signature")
            )
        })
        .boxed()
}

fn replaced_claims() -> BoxedStrategy<(&'static str, Value)> {
    let wrong_string = json_value()
        .prop_filter("a string is not another type", |value| {
            !matches!(value, Value::String(_))
        })
        .boxed();
    let wrong_number = json_value()
        .prop_filter("a number is not another type", |value| {
            !matches!(value, Value::Number(_))
        })
        .boxed();
    let wrong_audience = json_value()
        .prop_filter("a string or array is not another type", |value| {
            !matches!(value, Value::String(_) | Value::Array(_))
        })
        .boxed();
    prop_oneof![
        wrong_string.clone().prop_map(|value| ("iss", value)),
        wrong_string.clone().prop_map(|value| ("sub", value)),
        wrong_audience.prop_map(|value| ("aud", value)),
        wrong_number.clone().prop_map(|value| ("exp", value)),
        wrong_number.prop_map(|value| ("nbf", value)),
    ]
    .boxed()
}

async fn assert_all_rejected<S>(setup: &Setup, runner: &mut TestRunner, strategy: &S)
where
    S: Strategy<Value = String>,
{
    for _ in 0..CASES {
        let token = strategy.new_tree(runner).unwrap().current();
        let result = setup.verifier.verify(&token).await;
        assert!(
            matches!(result, Err(VerifyError::Rejected(_))),
            "{token:?}: {result:?}"
        );
    }
}

#[tokio::test]
async fn malformed_tokens_never_panic() {
    let setup = Setup::new().await;
    let after_setup = setup.source.fetches();
    let mut runner = TestRunner::new_with_rng(
        ProptestConfig::default(),
        TestRng::deterministic_rng(RngAlgorithm::ChaCha),
    );

    let any_string = string_regex(".{0,16384}").unwrap().boxed();
    assert_all_rejected(&setup, &mut runner, &any_string).await;
    assert_all_rejected(&setup, &mut runner, &three_segments()).await;
    assert_all_rejected(&setup, &mut runner, &hostile_header_tokens()).await;
    assert_all_rejected(&setup, &mut runner, &huge_header_tokens()).await;

    let replaced = replaced_claims();
    for _ in 0..CASES {
        let (name, value) = replaced.new_tree(&mut runner).unwrap().current();
        let token = setup
            .issuer
            .token("alice")
            .claim(name, value)
            .sign()
            .unwrap();
        let result = setup.verifier.verify(&token).await;
        assert!(
            matches!(result, Err(VerifyError::Rejected(_))),
            "{name} = {token:?}: {result:?}"
        );
    }

    assert!(setup.source.fetches() <= after_setup + 1);
}

#[tokio::test]
async fn userinfo_reads_the_claims() {
    let issuer = TestIssuer::start().await.unwrap();
    let claims = json!({ "sub": "alice", "email": "alice@example.test", "email_verified": true });
    issuer.set_userinfo("alice", claims.clone());
    let discovery = OidcDiscovery::new(test_client().unwrap(), &issuer.issuer());
    let token = |subject: &str| SecretString::from(issuer.token(subject).sign().unwrap());

    let answered = discovery.userinfo(&token("alice")).await.unwrap();

    assert_eq!(Value::Object(answered), claims);
    assert!(matches!(
        discovery.userinfo(&token("bob")).await,
        Err(OidcError::Http(_))
    ));
}
