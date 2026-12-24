# F8: Hardening Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close contract 02 with a threat review of the foundation surface, the property tests of the auth path, and `docs/security.md`, so that every finding is either fixed with a test that pins it or recorded there as an accepted risk.

**Architecture:** F8 adds no feature. Two tasks add `proptest` coverage: the verifier and the code shapes without a database (Task 1), then the whole auth path through the router with a database (Task 2). Four review tasks (3–6) each walk one part of the surface against a fixed checklist. Each checklist item ends in one of three states, recorded in the [Threat review ledger](#threat-review-ledger) at the end of this plan: **holds** (the test that proves it is named), **fixed** (a new failing test, the fix, and the commit), or **accepted** (the risk is written to `docs/security.md`). Task 7 writes `docs/security.md` and the first part of `docs/deployment.md`, resolves the F6 deferred entry whose trigger is F8, and runs the branch's final gate.

**Tech Stack:** Rust 1.100.1, the F1–F7 stack. New: `proptest` 1.x as a dev-dependency of `axon-auth` and `axon-api`.

**Spec:** `docs/contracts/02. Foundation.md`: the F8 phase and its exit, [Testing](../contracts/02.%20Foundation.md#testing) (the Redaction and Property tests items), [Risks and checks at phase start](../contracts/02.%20Foundation.md#risks-and-checks-at-phase-start) (IdP outage, principal cache window), and every section the F8 list names: [`axon-auth`](../contracts/02.%20Foundation.md#axon-auth) (verifier, the "Which credential where" table, `api_key` mode, gateway tokens, invites), [`axon-api`](../contracts/02.%20Foundation.md#axon-api) (CORS, rate limiting, errors), [`axon-client`](../contracts/02.%20Foundation.md#axon-client). `docs/contracts/01. Vision and architecture.md`: Authentication (its Switching modes item), Teams, User deletion. `docs/contracts/03. Infrastructure and tooling.md`: the `docs/` item of I8 (what `security.md` and `deployment.md` hold) and the accepted risk of one vault password.

**Prerequisite:** F7 is committed (`50362a6`). As in F4–F7, the user's environment sets `DATABASE_URL` to the `axon_test` master database of `#[sqlx::test]`. The executor never prints or passes its value: `test -n "$DATABASE_URL"` is the only check. A fix that adds or changes a query runs `cargo sqlx prepare --workspace` and commits `backend/.sqlx/` with it.

**Carried-over work:**

- `2026-12-13-f6-api-server-and-worker-deferred-done.md`, "Deployment guide: DELETE bodies and the Swagger redirect URL" (trigger "03 I8 / F8, when `docs/deployment.md` is written"): pulled in. Task 7 creates `docs/deployment.md` with those two sections and the trusted-proxy note of Task 5, and marks the entry resolved. 03 I8 extends the file later; it does not rewrite these sections.
- The same file, "CI: run the `axon-server` tests in their own `cargo test` invocation": stays open (trigger 03 I6 / I7). Since that entry remains, the file keeps its `-deferred.md` name.
- `2026-12-12-f2-configuration-and-http-deferred.md`, "Build `aws-lc-sys` in the server image and for mobile targets": not F8's (03 I6, 04 C5).
- `2026-12-12-f1-workspace-and-core-deferred-done.md`, "Fail CI on an unresolved `clippy.toml` path": not F8's (03 I7).
- No `*-verification.md` entry has an F8 trigger.

**Decisions made by this plan (review them before execution):**

- **The ledger lives in this plan; the risks live in `docs/security.md`.** The ledger records what was checked and how it ended, which is history. `docs/security.md` describes the system as it is: the trust boundary, how each credential is handled, and the accepted risks, each with its reason and its mitigation. An **accepted** ledger row names the `security.md` heading it points to.
- **What may be accepted.** Only a risk that the contract already names (the principal cache window, the IdP outage), a property of the design that a fix would contradict (a JWT outlives a deleted account until it expires), or a fix that belongs to a later contract (name it). A gap in code that F1–F7 own is fixed, not accepted, however small (CLAUDE.md, "Finishing plan execution").
- **A finding is fixed test-first.** The failing test goes into the crate and test binary that already covers the area (the paths in each task's **Files**), named for the behavior, not for the finding. The fix is the smallest one at the layer that owns the rule. One commit per finding, `fix(<crate>): …`, so the ledger can name it.
- **A review task that finds nothing still ends with a commit:** the ledger rows it filled in. The ledger is the task's deliverable.
- **Property tests over async code use a fixed-seed sample loop, not the `proptest!` macro.** The verifier and the auth path are async, the verifier tests share one `TestIssuer` (a mock server) and one key cache across all cases, and the router tests run inside `#[sqlx::test]`, which owns the runtime, so a test builds `proptest::test_runner::TestRunner::new_with_rng(Config::default(), TestRng::deterministic_rng(RngAlgorithm::ChaCha))`, draws `CASES` values with `strategy.new_tree(&mut runner)?.current()`, and awaits each. That gives up shrinking and keeps every run reproducible: on a failure the assertion message prints the drawn input (`{input:?}`, which is test data, never a real secret). Only the synchronous code-shape tests of Task 1 (`codes.rs`) use the `proptest!` macro, with shrinking, and with `failure_persistence: None` in their `ProptestConfig`: no `proptest-regressions/` file is written, because a failure is a finding and its input becomes a named regression test (Decisions, test-first).
- **Property tests reuse the test kits.** The verifier test uses `Setup`, `StaticJwks` (whose `fetches()` counts fetches) and the helpers of `backend/crates/auth/tests/verifier.rs`; the router tests use `start`, `api_key_options`, `with_headers`, `get` and `loopback` of `backend/crates/api/tests/api/support.rs`. A helper is added to those files only when none fits.
- **Case counts.** `CASES = 256` per strategy in Task 1 (proptest's default), `CASES = 64` per strategy and cell in Task 2, which keeps Task 2 within a few seconds of database setup per test.
- **"The same error shape"** (02, Property tests) means, for one input class in one cell (mode × route group): the same status, the same `code`, the same `type`, `title` and `status` in the body, a `content-type` of `application/problem+json`, the same `WWW-Authenticate` value when the status is 401, and no body field beyond those of `wire::Problem` (`request_id` is present and differs per request). Two inputs that fail for different internal reasons (`Malformed`, `BadSignature`, `UnknownToken`) must not be told apart by the answer.
- **Headers that cannot be built are out of scope.** `http::HeaderValue` refuses control bytes, so the strategies draw visible ASCII and `obs-text` bytes (`0x80..=0xFF`), the input that can reach the server through a real connection. Non-UTF-8 bytes go through `HeaderValue::from_bytes`.

## Global Constraints

- Every path below is relative to the repository root. Every `cargo` command runs in `backend/`, every `git` command at the repository root.
- F1–F7 rules stand:
  - Dependencies are declared once in `[workspace.dependencies]` with `"<major>.<minor>"` specs.
  - Workspace lints apply in every crate.
  - Add `# Errors` sections and `#[must_use]` wherever clippy's pedantic set asks.
  - Use a scoped `#[expect(lint, reason = "…")]`, never `#[allow]`.
  - No `unwrap`, `expect` or `panic!` outside tests.
  - US English throughout.
  - Commits follow Conventional Commits, and each one passes `-m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"`.
  - Each commit first stages the paths of its task's **Files** list (and of any fix it made) with `git add`, plus `backend/Cargo.lock` when a dependency changed and `backend/.sqlx/` when a query changed. Afterwards, `git status --short` shows nothing of the task left unstaged.
- `cargo test` takes one name filter before `--`. Several filters go after it: `cargo test -p axon-auth --lib -- shape verify`.
- **Tests run scoped**: the module a task touches and the tests of code that consumes it. A fix in `axon-auth` also runs the `axon-api` tests of the same area. The whole workspace runs once, in Task 7. `cargo test -p axon-server` never shares an invocation with `-p axon-api` or `-p axon-client` (the F6 deferred CI entry explains why).
- **`testkit` never reaches a release build.** `cargo tree -e normal,build,features -p axon --no-default-features --features server`, and the same with `--features cli`, list no `testkit` and no `proptest`.
- **Dependency direction (01, item 10)** is unchanged: `proptest` is a dev-dependency only; `axon-client` gains no dependency.
- **No secret in logs, errors or `Debug`** (02, Redaction): no access token, refresh token, gateway token, invite code, `api_key`, database password, master key, PKCE verifier, state, device code or authorization code.
- **`docs/security.md` and `docs/deployment.md` are prose for operators**: plain US English, no ledger history, no commit hashes, links to contract sections where a rule is defined.

## Review Focus

- **A huge or hostile bearer value.** A 16 KiB `Authorization` header of random visible ASCII, a JWT whose header segment decodes to 16 KiB of JSON, or one with a `kid` of 4 KiB gets 401 `unauthenticated`, with no JWKS refetch beyond the one-per-minute limit and no panic. Tests: `malformed_tokens_never_panic` (Task 1, counts `StaticJwks::fetches()`), `hostile_bearers_share_one_answer` (Task 2, counts `TestIssuer::jwks_requests()`), checklist A3 (Task 3).
- **An `axk_` string that is almost a token.** `axk_` plus 42 or 44 base62 characters, plus 43 characters with one `-`, plus 43 non-ASCII letters (whose byte length differs from its character count), and a well-formed token that does not exist: on `/api/v1` in `oidc` mode all get 403 `gateway_token_not_allowed`; on `/v1` all get 401 `unauthenticated`, and none is told apart from the others. Tests: `gateway_shape_is_exact` (Task 1), `near_gateway_tokens_share_one_answer` (Task 2).
- **An `x-api-key` header on `/api/v1`.** It is never read there, whatever `Authorization` holds. Test: `x_api_key_is_read_only_on_v1` (`backend/crates/api/tests/api/auth.rs`, extended in Task 2).
- **A request that fails authentication provisions nobody.** After each property run, `users` and `owners` hold exactly the rows they held before it. Assertion inside every Task 2 test.
- **A failed `LISTEN` connection in one process.** A disabled user keeps access on that process for up to `auth.principal_cache_ttl`, and no longer; `/ready` reports the listener as down while it is. Checklist C3 (Task 4), accepted risk "Principal cache window" (Task 7).

## Out of scope (owned elsewhere)

- The rest of `docs/deployment.md` (qa and production, IdP requirements, database privileges, backups, upgrades, key rotation), `docs/configuration.md` and `docs/scripts.md`: 03 I8.
- Threats of the dev stack, the vault, the images and CI: 03. F8 records only the one accepted risk 03 asks `security.md` to hold (one vault password for every environment), because the file is created here.
- The CLI's keyring store and file lock, the loopback receiver, Flutter's storage: 04 C4 and C5, which review them with their code.
- Provider credentials sealed with `axon-crypto`, the front doors and their per-host limits: 05.

## File structure

```text
backend/
  Cargo.toml                                  # proptest in [workspace.dependencies]
  crates/auth/Cargo.toml                      # proptest dev-dependency
  deny.toml                                   # skip entries, only if proptest duplicates a crate
  crates/auth/src/codes.rs                    # property tests of the code shapes (mod tests)
  crates/auth/tests/verifier.rs               # property test of the verifier
  crates/api/Cargo.toml                       # proptest dev-dependency
  crates/api/tests/api/main.rs                # mod properties
  crates/api/tests/api/properties.rs          # auth path through the router
  crates/api/tests/api/auth.rs                # x_api_key_is_read_only_on_v1 extended
  (fix sites as the review finds them)
docs/
  security.md                                 # new
  deployment.md                               # new: reverse proxy, trusted proxy, IdP redirects
  plans/2026-12-20-f8-hardening.md            # this plan: the ledger
  plans/2026-12-13-f6-api-server-and-worker-deferred-done.md   # entry resolved
```

---

### Task 1: Property tests without a database

**Files:**
- Modify: `backend/Cargo.toml` (`[workspace.dependencies]`: `proptest = { version = "1.<latest minor>", default-features = false, features = ["std"] }`; check the minor with `cargo search proptest --limit 1`)
- Modify: `backend/crates/auth/Cargo.toml` (`[dev-dependencies]`: `proptest.workspace = true`)
- Modify: `backend/deny.toml` (only if Step 2 finds a duplicate: a `skip` entry with its reason, in the style of the existing ones)
- Modify: `backend/crates/auth/src/codes.rs` (`mod tests`)
- Modify: `backend/crates/auth/tests/verifier.rs` (the verifier's tests are integration tests; `verifier.rs` has no `mod tests`)

**Interfaces:**
- Consumes: `has_gateway_shape(&str) -> bool`, `has_invite_shape(&str) -> bool`, `hash_secret(&str) -> Result<[u8; 32], CodeError>` (`codes.rs`); `OidcVerifier::verify(&self, &str) -> Result<VerifiedToken, VerifyError>` through the `Setup` of `tests/verifier.rs` (a `TestIssuer`, a verifier that loaded its keys once from a `StaticJwks`, a `ManualClock` at `t0()`); `StaticJwks::fetches()`; `TestIssuer::token(subject)` and its `TokenBuilder` (`claim`, `kid`, `header_alg`, `sign`); the `Unauthenticated` variants of `crates/auth/src/error.rs`.
- Produces: the strategies Task 2 reuses are not shared across crates; Task 2 writes its own (a test binary cannot import a `cfg(test)` module or another test binary).

- [ ] **Step 1: Add the dependency** to `[workspace.dependencies]` and to `axon-auth`'s `[dev-dependencies]`.
- [ ] **Step 2: Check the dependency graph**

  Run: `cargo deny check bans`
  Expected: PASS. `multiple-versions = "deny"` is set; `rand` 0.9 and its `getrandom` 0.3 are already skipped. If `proptest` brings a second version of another crate, first try `cargo update -p <crate> --precise <version>` to unify it; only when that cannot work, add a `skip` entry naming `proptest` (test only) as the reason.
- [ ] **Step 3: Write the code-shape property tests** in `codes.rs`'s `mod tests`, with `proptest!` and `#![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]`:
  - `gateway_shape_is_exact`: for any `s: String` (`".{0,16384}"`, `"axk_[A-Za-z0-9]{0,60}"` and `"axk_.{43}"`), `has_gateway_shape(&s)` equals `s.len() == 47 && s.starts_with("axk_") && s[4..].bytes().all(|b| b.is_ascii_alphanumeric())`. The second side is written with `as_bytes` slicing, so a multibyte string never panics the test itself.
  - `invite_shape_is_exact`: the same with `axi_` and 33 (total length 37).
  - `hash_secret_accepts_any_text`: for any `String` up to 16 KiB (`".{0,16384}"`; `any::<String>()` stays short), `hash_secret` is `Ok`, and equal inputs give equal hashes.
- [ ] **Step 4: Write the verifier property test** in `backend/crates/auth/tests/verifier.rs`: `malformed_tokens_never_panic`, one `#[tokio::test]`. Build one `Setup::new().await` for the whole test and read `source.fetches()` once after the setup. Then, with the fixed-seed loop of the Decisions (`CASES = 256` per strategy), draw each token and assert `verify(&token)` is `Err(VerifyError::Rejected(_))`, with `{token:?}` in the message. That every such error reaches the client as 401 `unauthenticated` is Task 2's assertion. Strategies:
  - any `String` up to 16 KiB (`".{0,16384}"`);
  - three `.`-joined base64url segments of random bytes (0–4 KiB each);
  - a JSON header with `alg` drawn from `["none", "HS256", "hs256", "RS256", "ES256", "PS256", ""]` and a `kid` drawn from `["", <the test kid>, a random string up to 4 KiB]`, a random JSON payload, and a random signature segment;
  - a validly signed token with one claim (`iss`, `aud`, `exp`, `nbf`, `sub`) replaced by a random JSON value of another type (`TokenBuilder::claim`).
  After the loop, assert `source.fetches()` is at most 1 more than the count read after the setup: the clock does not move, so the unknown-`kid` refetch limit holds under fuzzing. Do not advance the clock inside the loop.
- [ ] **Step 5: Run them**

  Run: `cargo test -p axon-auth --lib -- shape hash_secret`, then `cargo test -p axon-auth --test verifier malformed_tokens`
  Expected: PASS. A failure is a finding: record it in the ledger (A1 or A2), fix it test-first per the Decisions, and re-run.
- [ ] **Step 6: Clippy**

  Run: `cargo clippy -p axon-auth --all-targets --all-features -- -D warnings`
  Expected: no warnings.
- [ ] **Step 7: Commit** (add `backend/deny.toml` too if Step 2 changed it)

  ```bash
  git add backend/Cargo.toml backend/Cargo.lock backend/crates/auth/Cargo.toml backend/crates/auth/src/codes.rs backend/crates/auth/tests/verifier.rs
  git commit -m "test(auth): add property tests of the verifier and the code shapes" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
  ```

### Task 2: Property tests of the auth path through the router

**Files:**
- Modify: `backend/crates/api/Cargo.toml` (`[dev-dependencies]`: `proptest.workspace = true`)
- Modify: `backend/crates/api/tests/api/main.rs` (`mod properties;`)
- Create: `backend/crates/api/tests/api/properties.rs`
- Modify: `backend/crates/api/tests/api/auth.rs` (`x_api_key_is_read_only_on_v1`)

**Interfaces:**
- Consumes: `axon_api::testkit::{TestApp, TestOptions}` (`TestApp::start(pool, options)`, `TestApp::call_from(peer, Request<Body>) -> TestResponse { status, headers, body }`, `TestApp::token`, `TestApp::issuer` with `token(subject)` and `jwks_requests()`, `TestApp::local_key`), `TestOptions::default()` (limits too high to trip), `AuthMode::{Oidc, ApiKey}`, the test route `GET /v1/testkit/whoami`, `GET /api/v1/me`, `wire::Problem`; the helpers of `tests/api/support.rs` (`start`, `api_key_options`, `with_headers`, `get`, `loopback`).
- Produces: `fn assert_one_shape(answers: &[(String, TestResponse)])` (private to the module) that checks "the same error shape" of the Decisions and names the first diverging input.

- [ ] **Step 1: Write the tests**, each `#[sqlx::test(migrator = "axon_data::MIGRATOR")]`, each drawing with the fixed-seed loop of the Decisions, `CASES = 64`, sending every request from its own peer address (`127.0.0.1` plus the case index in the last two octets) so no limiter is shared. Each test counts `users` and `owners` before and after and asserts both counts are unchanged.
  - `hostile_bearers_share_one_answer`: `oidc` mode, `GET /api/v1/me`, `Authorization: Bearer <s>` with `s` from: random visible ASCII up to 16 KiB not starting with `axk_`; three base64url segments; the hostile-header JWTs of Task 1; a token the test issuer signs for another audience (`TokenBuilder::audience`); one whose `kid` the JWKS does not hold (`TokenBuilder::kid(Some(<random kid>))`, `UnknownKey`); one with the test kid whose signature segment is replaced by another token's (`BadSignature`). Every answer: 401, `code` `unauthenticated`, `WWW-Authenticate: Bearer error="invalid_token"`, one shape across all classes. `app.issuer.jwks_requests()` is read after `start` and is unchanged after the run (the app's clock does not move, so no unknown `kid` may refetch).
  - `near_gateway_tokens_share_one_answer`: inputs `axk_` + `[A-Za-z0-9]{0,42}`, `{44,60}`, 43 characters with one non-alphanumeric ASCII character, 43 non-ASCII letters, and 43 base62 characters (well formed, unknown). In `oidc` mode: on `/api/v1/me` all 403 `gateway_token_not_allowed`; on `/v1/testkit/whoami` all 401 `unauthenticated`. In `api_key` mode: on both routes all 401 `unauthenticated`. One shape per (mode, route).
  - `odd_authorization_values_share_one_answer`: `Authorization` values built with `HeaderValue::from_bytes` from `obs-text` bytes, from schemes other than `Bearer` (`Basic`, `bearer` lowercase accepted, `Bearer` with no token, `Bearer` with only spaces), and a missing header. Every answer on `/api/v1/me` is 401 `unauthenticated` (lowercase `bearer` with an unknown token included), one shape.
  - Extend `x_api_key_is_read_only_on_v1` in `auth.rs`, which already covers `x-api-key` alone (401 on `/api/v1/me`, 200 on `/v1/testkit/whoami`); `gateway_tokens_are_refused_on_api_v1` covers the local key as `Authorization: Bearer` (200). Add, on `/api/v1/me` in `api_key` mode with `x-api-key: <the local key>`: `Authorization: Basic YTpi`, `Authorization: Bearer` with only spaces, and `Authorization: Bearer <a wrong key of the gateway shape>`. Each is 401 `unauthenticated`: whatever `Authorization` holds, the key is never read there.
- [ ] **Step 2: Run them**

  Run: `cargo test -p axon-api --test api properties x_api_key`
  Expected: PASS. A failure is a finding (ledger rows A1–A6), fixed test-first.
- [ ] **Step 3: Clippy**

  Run: `cargo clippy -p axon-api --all-targets --all-features -- -D warnings`
  Expected: no warnings.
- [ ] **Step 4: Commit**

  ```bash
  git add backend/Cargo.lock backend/crates/api/Cargo.toml backend/crates/api/tests/api/main.rs backend/crates/api/tests/api/properties.rs backend/crates/api/tests/api/auth.rs
  git commit -m "test(api): add property tests of the auth path through the router" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
  ```

### Tasks 3–6: How a review task runs

Every review task follows the same steps; only its checklist and files differ.

- [ ] **Step 1: Read** the spec sections the task names and the code under its **Files**, end to end, not only the functions the checklist names.
- [ ] **Step 2: Walk the checklist.** For each item, find the test that proves the property. When one exists, the row is **holds** with the test's path and name. When none exists, write it: it either passes (the row is **holds**, and the new test is committed with the task) or fails (a finding).
- [ ] **Step 3: Fix each finding** test-first, one commit each (Decisions). After each fix, run the scoped tests of the crate fixed and of its consumers (named in the task).
- [ ] **Step 4: Look past the checklist.** Note any further threat the reading turned up as a new row (`A7`, `B5`, …) and treat it the same way.
- [ ] **Step 5: Clippy** on every crate the task changed: `cargo clippy -p <crate> --all-targets --all-features -- -D warnings`.
- [ ] **Step 6: Fill in the task's ledger rows and commit** the ledger with the tests that came out **holds**: `test(<crate>): pin the <area> review` when tests were added, else `docs: record the <area> review`.

### Task 3: Review A — token validation, the credential table and `api_key` mode

**Files (to read):** `backend/crates/auth/src/oidc/{verifier,discovery}.rs`, `backend/crates/auth/src/authenticate.rs`, `backend/crates/auth/src/principal.rs`, `backend/crates/auth/src/codes.rs`, `backend/crates/api/src/auth/{mod,extract}.rs`, `backend/crates/server/src/boot.rs` (mode start-up). **Tests:** `backend/crates/auth/tests/verifier.rs`, `backend/crates/auth/tests/services/{identity,api_key,tokens}.rs`, `backend/crates/api/tests/api/auth.rs`. **Consumers to re-run after a fix:** `cargo test -p axon-auth`, `cargo test -p axon-api --test api auth properties`.

Checklist:

- **A1 Algorithms.** Only the asymmetric algorithms of `auth.oidc.algorithms` verify; `none`, HMAC with the public key as secret, and an algorithm the JWK's `kty` does not fit are refused; a JWK with `alg` set is used only for that algorithm.
- **A2 Claims.** `iss` compares after the one-slash normalization, `aud` as a string or an array, `exp` and `nbf` with `leeway` only, a missing `exp` refused, `sub` required and non-empty. A token from the right issuer for another client of the same IdP (the web client id as `aud` when only the project id is accepted) is refused.
- **A3 JWKS refresh.** An unknown `kid` refetches at most once a minute across concurrent requests; a hostile `kid` (long, many distinct values) cannot grow memory or trigger more fetches; a discovery document whose `issuer` differs from the configured one is refused; the JWKS URL must be `https` outside development.
- **A4 The credential table.** Every cell of 02's "Which credential where" table has a test, both modes, both route groups, `Authorization` and `x-api-key`; a gateway token whose owner belongs to the other mode is 401; a revoked or expired token fails on its next use (no cache of the token itself). The middleware trims the credential before the shape check (`read_credential`), so `Bearer   axk_…` with extra spaces is the same token: confirm a test pins that, or that the answer for it matches the untrimmed token's.
- **A5 Local key.** Compared in constant time against a key of the gateway shape only; a wrong key of the same length is 401; an empty or unset `auth.api_key` cannot match an empty bearer; the synthetic user cannot sign in by OIDC (`issuer = "axon:api_key"` cannot be a real issuer: the config validation refuses it or the issuer comparison makes it unreachable).
- **A6 Mode switches.** After `oidc` → `api_key`, no earlier user's JWT or gateway token works; after `api_key` → `oidc`, the local user's gateway tokens fail and bootstrap still grants an admin; the admin counts leave out the tombstone and local users.
- **A7 Userinfo.** A userinfo answer is used only when its `sub` equals the token's; userinfo is fetched only from the discovered endpoint, never from a URL in the token.

### Task 4: Review B and C — invites, teams and the principal cache

**Files (to read):** `backend/crates/auth/src/{teams,users,cache}.rs`, `backend/crates/data/src/{invites,teams,users,user_changes}.rs`, `backend/crates/api/src/routes/{teams,admin}.rs`, `backend/crates/api/src/auth/scope.rs`. **Tests:** `backend/crates/auth/tests/services/{teams,users,cache_listener}.rs`, `backend/crates/data/tests/repos/{invites,teams,user_changes}.rs`, `backend/crates/api/tests/api/{teams,admin}.rs`. **Consumers to re-run after a fix:** `cargo test -p axon-data` (the touched module), `cargo test -p axon-auth --test services`, `cargo test -p axon-api --test api teams admin`.

Checklist:

- **B1 Invite codes.** Looked up by hash only; `inspect` and `redeem` are rate-limited like provisioning; every failure (unknown, expired, used, revoked, email mismatch, unverified email) answers the same 422 `invite_invalid` shape; a code is single use under two concurrent redeems (one succeeds, one gets `invite_invalid`).
- **B2 Invites never approve.** A `pending` redeemer stays `pending`; a `disabled` user cannot redeem; a team owner has no route that changes a user's status.
- **B3 Team authorization.** A non-member gets 404 on every `/api/v1/teams/{id}/…` route and method, a member without the role 403; an owner cannot act on another team's member or invite by mixing ids (`/teams/{a}/members/{user of b}`, `/teams/{a}/invites/{invite of b}`); the last-owner and sole-owner guards hold under two concurrent demotions or departures.
- **B4 Invites outlive no owner.** Leaving, removal, demotion and deletion revoke the user's open invites in the same transaction.
- **C1 Admin routes.** The tombstone and local users are 404 on every admin route; the last-admin guard holds under two concurrent demotions or disablings.
- **C2 Eviction.** Every status, role and deletion change notifies in its transaction (no path writes `users.status` or `users.role` without it); a notification evicts by user id and reaches the `(issuer, sub)` index.
- **C3 The cache window.** On reconnect the listener clears the whole cache; while it is down, `/ready` is false; an entry never lives past `auth.principal_cache_ttl`. The remaining window is the accepted risk of 02 (Task 7).

### Task 5: Review D — CORS, rate limits, trusted proxies and the HTTP surface

**Files (to read):** `backend/crates/api/src/layers/{mod,client_ip,rate_limit}.rs`, `backend/crates/api/src/{lib,error,openapi}.rs`, `backend/crates/server/src/{listen,boot}.rs`, `backend/crates/config/src/validate.rs`. **Tests:** `backend/crates/api/tests/api/{layers,limits,basics,openapi}.rs`, `backend/crates/server/tests/server/serve.rs`. **Consumers to re-run after a fix:** `cargo test -p axon-api --test api layers limits basics openapi`, `cargo test -p axon-server` (alone).

Checklist:

- **D1 CORS.** Only the configured origins (or the origin of `web_url`) are allowed; no `Access-Control-Allow-Credentials`; a wildcard or `null` origin is never echoed; a config value of `*` is refused by validation.
- **D2 Rate limits.** The per-IP limit runs before any credential is checked, the provisioning limit before any insert, the per-user limit after authentication; a refusal is 429 with `Retry-After` and the CORS headers a browser needs; the limiter state is bounded (`retain_recent` once a minute); IPv6 keys by `/64`.
- **D3 Trusted proxies.** `X-Forwarded-For` is read only from a trusted peer and walked from the right to the first untrusted address; a client-written leftmost entry never wins; with an empty `trusted_proxies` the header is ignored.
- **D4 Request size and time.** Header size, body size (`payload_too_large`), the global timeout (`request_timeout`), slow-body reads during shutdown, and the number of concurrent connections are bounded; note which bound hyper or axum sets by default and whether it fits.
- **D5 Response headers and errors.** `nosniff` and `Cache-Control: no-store` on every API answer, errors included; `internal` and `service_unavailable` carry no cause; no route answers plain text.
- **D6 Exposure.** `/docs` is off in `production`; `/api/openapi.json` names no secret and no internal host beyond the issuer's public endpoints; the worker port serves only `/health` and `/ready`; `/v1/testkit/*` is absent from a release build (the F6 feature-tree checks).
- **D7 TLS.** The native listener's rustls config offers TLS 1.2 and 1.3 only, with the `aws-lc-rs` provider.

### Task 6: Review E and F — `axon-client`, outbound HTTP and redaction

**Files (to read):** `backend/crates/client/src/{client,session,store}.rs`, `backend/crates/client/src/oidc/{mod,device,pkce}.rs`, `backend/crates/http/src/{client,redact,error}.rs`, every `#[instrument]` site (`rg -n "#\[instrument" backend/crates`), every hand-written `Debug` of a secret-bearing type. **Tests:** `backend/crates/client/src/**` unit tests, `backend/crates/client/tests/client/*.rs`, `backend/crates/http/src/client_tests.rs`, `backend/crates/auth/tests/services/redaction.rs`, `backend/crates/config/tests/validate.rs`. **Consumers to re-run after a fix:** `cargo test -p axon-client --lib`, `cargo test -p axon-client --test client`, `cargo test -p axon-http`.

Checklist:

- **E1 Where tokens go.** The access token goes only to the base URL's origin; a refresh token only to the token endpoint of the issuer that minted it; neither follows a redirect to another origin (`axon-http`'s redirect policy); every URL passes `check_url`.
- **E2 Refresh under contention.** Each refresh token is presented once, across tasks and across sessions over one store (the F7 tests); sign-in and sign-out cannot be overwritten by a refresh in flight.
- **E3 What a store holds.** No ID token, no client secret; the `TokenStore` docs tell 04's implementations to keep the refresh token in the OS secret store and the lock outside it.
- **E4 Hostile issuer answers.** A token response with a huge body, a non-`Bearer` `token_type`, a negative or huge `expires_in`, or an OAuth error with a long `error_description` gives a typed error, never a panic, and the description never reaches `Display`.
- **F1 Outbound redaction.** `axon-http` redacts `Authorization`, `x-api-key`, and token-bearing query parameters in spans and errors; no crate sends outside `HttpClient::send` (the `clippy.toml` rules).
- **F2 Inbound redaction.** The request span of `axon-api` records no header value and no query that can hold a secret; a rejected bearer is never logged.
- **F3 `Debug` and `instrument`.** Every type that holds a secret has a hand-written `Debug` that hides it; every `#[instrument]` on a function that takes a secret uses `skip_all` or skips it by name; config dumps redact every `SecretString`.

### Task 7: `docs/security.md`, `docs/deployment.md` and the final gate

**Files:**
- Create: `docs/security.md`
- Create: `docs/deployment.md`
- Modify: `docs/plans/2026-12-13-f6-api-server-and-worker-deferred-done.md`
- Modify: `docs/plans/2026-12-20-f8-hardening.md` (ledger complete)

**Interfaces:**
- Consumes: every ledger row of Tasks 1–6; the accepted rows name their `security.md` heading.

- [ ] **Step 1: Write `docs/security.md`** with these sections, in order:
  1. **Trust boundary.** What axon trusts (the configured IdP and its JWKS, the reverse proxy listed in `server.trusted_proxies`, the database and its owner role, the operator who holds the vault) and what it never trusts (every request header, the client IP before the proxy walk, discovery answers until checked).
  2. **Credentials.** One subsection each for OIDC access tokens, gateway tokens, the local key, invite codes, refresh tokens in `axon-client`, master keys (`axon-crypto`, the rotation order of 02) and database credentials: how each is formed, stored (hash, sealed, secret type, or never stored), compared, expired or revoked, and kept out of logs.
  3. **Limits.** The three rate limits and what each protects, the body and time limits, and why `/health` and `/ready` are not limited.
  4. **Accepted risks.** One `###` heading per risk with: the risk, why it is accepted, the mitigation, and the contract that would change it. At least: *Principal cache window* (02); *IdP outage* (02: no sign-in, issued tokens work until they expire, `api_key` mode unaffected); *A JWT outlives a deleted account* (it provisions a new `pending` user, 01 User deletion); *Rate limits are per process* (several API replicas multiply them); *One vault password for every environment* (03); and every **accepted** ledger row.
- [ ] **Step 2: Write `docs/deployment.md`** with only these sections; its header says 03 I8 completes the file:
  - **Reverse proxy**: it must pass `DELETE` request bodies (`DELETE /api/v1/me` carries `confirm_display_name`, `DELETE /api/v1/teams/{id}` carries `confirm_name`; Caddy and nginx pass them); it terminates TLS and adds HSTS.
  - **Trusted proxy address**: `server.trusted_proxies` lists only the proxy's address as the server sees it; with Docker's published ports that is the bridge gateway, safe only while the ports listen on loopback (03); an address listed there can claim any client IP.
  - **Identity provider redirects**: register `<server.public_url>/docs/oauth2-redirect.html` for the web client when Swagger UI sign-in is wanted (qa and development; `/docs` is off in production).
- [ ] **Step 3: Resolve the F6 deferred entry.** Under "Deployment guide: DELETE bodies and the Swagger redirect URL" add `- **Resolved:** F8 Task 7 (docs/plans/2026-12-20-f8-hardening.md): docs/deployment.md, sections "Reverse proxy" and "Identity provider redirects".` The file keeps its name: its CI entry is still open.
- [ ] **Step 4: Check the ledger.** Every row has a state; every **holds** row names a test that exists (`rg -n "fn <name>" backend/crates`); every **fixed** row names its commit; every **accepted** row names a heading that exists in `docs/security.md`.
- [ ] **Step 5: Final gate**, once, on the branch:

  Run, in `backend/`:
  `cargo fmt --check`
  `cargo clippy --workspace --all-targets --all-features -- -D warnings`
  `cargo test --workspace --exclude axon-server`, then `cargo test -p axon-server`
  `cargo sqlx prepare --workspace --check`
  `cargo xtask openapi --check`
  `cargo deny check`
  `cargo build -p axon --no-default-features --features server` and `--features cli`
  `cargo tree -e normal,build,features -p axon --no-default-features --features server | rg "testkit|proptest"` and the same with `--features cli`
  Expected: all pass; both `rg` runs print nothing.
- [ ] **Step 6: Commit**

  ```bash
  git add docs/security.md docs/deployment.md docs/plans/2026-12-13-f6-api-server-and-worker-deferred-done.md docs/plans/2026-12-20-f8-hardening.md
  git commit -m "docs: add the security and deployment guides and close the F8 review" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
  ```

---

## Threat review ledger

States: **holds** (test path and name), **fixed** (test name and commit), **accepted** (`docs/security.md` heading). Tasks add rows below their area for anything found past the checklist.

| Id | Item | State | Evidence |
| --- | --- | --- | --- |
| P1 | Code shapes and hashing under any input (Task 1) | holds | `backend/crates/auth/src/codes.rs`: `gateway_shape_is_exact`, `invite_shape_is_exact`, `hash_secret_accepts_any_text` |
| P2 | Verifier under malformed tokens (Task 1) | holds | `backend/crates/auth/tests/verifier.rs`: `malformed_tokens_never_panic` |
| P3 | Auth path answers one shape per class, provisions nobody (Task 2) | holds | `backend/crates/api/tests/api/properties.rs`: `hostile_bearers_share_one_answer`, `near_gateway_tokens_share_one_answer`, `odd_authorization_values_share_one_answer`; `backend/crates/api/tests/api/auth.rs`: `x_api_key_is_read_only_on_v1` |
| A1 | Algorithms | holds | `backend/crates/auth/tests/verifier.rs`: `accepts_rs256_and_es256`, `refuses_bad_signatures_and_algorithms` |
| A2 | Claims | holds | `backend/crates/auth/tests/verifier.rs`: `refuses_wrong_issuer_audience_and_times`, `a_host_only_issuer_matches_with_or_without_slash`, `refuses_subjects_that_cannot_be_stored`, `a_token_for_another_client_is_refused` |
| A3 | JWKS refresh | holds | `backend/crates/auth/tests/verifier.rs`: `unknown_kids_refetch_at_most_once_a_minute`, `failed_refetches_are_limited_too`, `a_hanging_refetch_does_not_hold_up_unknown_kids`, `requests_waiting_for_a_refetch_do_not_fetch_again`, `a_dropped_request_does_not_cancel_its_refetch`, `discovery_refuses_another_issuer`, `malformed_tokens_never_panic`; `backend/crates/auth/src/oidc/discovery.rs`: `an_https_issuer_names_only_https_endpoints`, `an_https_issuer_names_only_https_oauth_endpoints`, `an_http_issuer_may_name_http_endpoints` |
| A4 | The credential table | fixed | commit `f564ccc`: UTF-8 obs-text bearer values were unreadable via `HeaderValue::to_str` and answered 401 instead of 403 `gateway_token_not_allowed` for an `axk_` prefix on `/api/v1` in `oidc` mode; `backend/crates/api/src/auth/mod.rs`: `a_utf8_bearer_token_is_read` and, in the follow-up review (commit `f9a66a3`, `x-api-key` read the same way), `a_utf8_api_key_is_read_like_a_utf8_bearer`, and `backend/crates/api/tests/api/properties.rs`: `near_gateway_tokens_share_one_answer`. Also holds: `backend/crates/api/tests/api/auth.rs`: `credential_table_through_the_router`, `extra_spaces_around_a_credential_do_not_change_the_answer`, `gateway_tokens_are_refused_on_api_v1`, `gateway_tokens_work_on_v1_from_either_header`, `x_api_key_is_read_only_on_v1`; `backend/crates/auth/tests/services/tokens.rs`: `refused_on_api_accepted_on_gateway`, `an_oidc_users_token_is_refused_in_api_key_mode`, `the_local_users_token_is_refused_in_oidc_mode`, `revoked_and_expired_tokens_fail_at_once`, `malformed_credentials_get_one_answer` |
| A5 | Local key | holds | `backend/crates/auth/tests/services/api_key.rs`: `the_local_key_works_on_both_groups`, `a_wrong_key_of_the_same_length_is_refused`, `start_needs_a_gateway_shaped_key`, `only_the_local_users_gateway_tokens_work`, `start_restores_the_local_admin`; `backend/crates/auth/src/authenticate.rs`: `only_a_gateway_shaped_key_is_a_key`; `backend/crates/config/tests/validate.rs`: `http_urls_need_an_http_scheme_and_a_host` (refuses `axon:api_key` as issuer), `api_key_mode_checks_the_key_shape_without_echoing_it` |
| A6 | Mode switches | holds | `backend/crates/auth/tests/services/tokens.rs`: `an_oidc_users_token_is_refused_in_api_key_mode`, `the_local_users_token_is_refused_in_oidc_mode`; `backend/crates/auth/tests/services/identity.rs`: `bootstrap_applies_after_a_switch_from_api_key_mode`, `startup_check_refuses_production_without_admin_or_rule`; `backend/crates/auth/tests/services/users.rs`: `the_local_admin_counts_in_api_key_mode`, `hidden_users_answer_not_found`; `backend/crates/api/tests/api/auth.rs`: `credential_table_through_the_router` |
| A7 | Userinfo | holds | `backend/crates/auth/tests/services/identity.rs`: `userinfo_fills_missing_claims`, `a_failed_userinfo_keeps_the_stored_profile`, `userinfo_comes_only_from_the_discovered_endpoint`; `backend/crates/auth/tests/verifier.rs`: `userinfo_reads_the_claims` |
| B1 | Invite codes | holds | `backend/crates/data/tests/repos/invites.rs`: `create_and_find_open_by_hash`, `redeem_is_single_use`, `concurrent_redeems_have_one_winner`, `revoke_only_touches_that_team`, `list_open_hides_used_revoked_and_expired`; `backend/crates/auth/tests/services/teams.rs`: `concurrent_redeems_have_one_winner`, `invites_expire_and_are_single_use`, `email_restriction`, `redemption_checks_the_stored_email`, `malformed_codes_are_invalid`, `a_malformed_code_is_refused_before_any_query`; `backend/crates/api/tests/api/teams.rs`: `invalid_invites_have_one_code`, `invite_routes_are_limited_like_provisioning`; `backend/crates/api/tests/api/auth.rs`: `invite_routes_charge_once` |
| B2 | Invites never approve | holds | `backend/crates/auth/tests/services/teams.rs`: `a_pending_redeemer_joins_but_stays_pending`, `a_disabled_redeemer_is_refused`; `backend/crates/api/tests/api/teams.rs`: `a_pending_redeemer_joins_but_stays_pending`, `a_pending_member_cannot_be_made_owner`, `a_disabled_user_cannot_redeem`; `backend/crates/api/tests/api/admin.rs`: `members_get_403_on_admin_routes` |
| B3 | Team authorization | holds | `backend/crates/api/tests/api/teams.rs`: `outsiders_get_404_and_members_403`, `ids_from_another_team_reach_nothing`; `backend/crates/auth/tests/services/teams.rs`: `owner_guards`, `two_owners_demoting_or_leaving_leave_one_owner`, `the_last_owner_stays`; `backend/crates/data/tests/repos/teams.rs`: `a_co_owner_leaving_during_a_deletion_waits_and_counts_again`, `a_deletion_during_a_co_owner_leaving_waits_and_sees_it`, `deleting_a_user_locks_the_teams_before_the_user`; `backend/crates/auth/tests/services/users.rs`: `deletion_guards_and_effects` |
| B4 | Invites outlive no owner | holds | `backend/crates/auth/tests/services/teams.rs`: `invites_of_a_departing_owner_are_revoked`; `backend/crates/auth/tests/services/users.rs`: `deletion_guards_and_effects`; `backend/crates/api/tests/api/teams.rs`: `leaving_revokes_the_leavers_invites` |
| C1 | Admin routes | holds | `backend/crates/auth/tests/services/users.rs`: `hidden_users_answer_not_found`, `the_last_admin_is_guarded`, `mutual_demotion_leaves_one_admin`, `mutual_disabling_leaves_one_admin`, `an_admin_deleting_another_and_themselves_leaves_one`, `an_admin_disabled_while_their_request_waits_is_refused`, `an_admin_demoted_while_their_request_waits_is_refused`; `backend/crates/api/tests/api/admin.rs`: `tombstone_and_local_user_are_404`, `the_last_admin_is_guarded`, `deleting_the_last_admin_through_the_admin_route_is_409` |
| C2 | Eviction | holds | `backend/crates/data/tests/repos/user_changes.rs`: `committed_changes_are_delivered`, `rolled_back_changes_are_not`, `profile_updates_are_not_notified`, `ensure_local_admin_notifies_only_on_a_change`; `backend/crates/auth/tests/services/cache_listener.rs`: `a_status_change_in_one_process_evicts_in_another`, `a_deletion_evicts`; `backend/crates/auth/src/cache.rs`: `subject_and_id_reach_the_same_entry`, `a_load_started_before_an_eviction_is_not_cached` (the only production writers of `users.status` and `users.role` call `announced`, and deletion notifies in its transaction) |
| C3 | The cache window | accepted | Accepted risk "Principal cache window" in `docs/security.md`; the bounds hold: `backend/crates/auth/src/cache.rs`: `entries_expire_after_the_ttl`, `a_clock_step_back_expires_entries`, `clear_empties_both_views`; `backend/crates/auth/tests/services/cache_listener.rs`: `a_lost_connection_clears_the_cache`, `a_failed_reconnection_clears_the_cache`, `a_watch_sees_the_listener_stop`; `backend/crates/api/tests/api/basics.rs`: `ready_is_503_once_the_user_change_listener_has_stopped` |
| D1 | CORS | holds | `backend/crates/config/tests/validate.rs`: `cors_origins_must_be_origins_and_default_to_web_url` (wildcard and `null` refused); `backend/crates/api/tests/api/layers.rs`: `cors_allows_the_web_origin_without_credentials`, `cors_refuses_other_origins`, `cors_allows_each_configured_origin_and_nothing_else`, `cors_headers_are_on_problems_too` |
| D2 | Rate limits | holds | `backend/crates/api/tests/api/limits.rs`: `ip_limit_applies_before_credentials`, `a_refused_request_keeps_the_headers_a_browser_needs`, `an_ipv6_client_is_limited_by_its_64`, `health_is_not_rate_limited`, `a_preflight_is_not_limited`; `backend/crates/api/tests/api/auth.rs`: `the_user_limit_applies_after_authentication`, `sign_ins_are_limited_like_provisioning`, `known_users_are_not_gated`, `invite_routes_charge_once`; `backend/crates/api/src/layers/rate_limit.rs`: `the_provisioning_layer_marks_what_it_admits_and_refuses_the_rest`, `the_gate_and_the_layer_share_one_quota`, `the_user_limit_counts_each_user_apart`, `retain_recent_keeps_a_key_that_is_not_replenished`, `retain_recent_drops_the_replenished_keys_of_every_limiter`; `backend/crates/server/src/boot.rs`: `prune_limiters` runs `retain_recent` once a minute |
| D3 | Trusted proxies | holds | `backend/crates/api/src/layers/client_ip.rs`: `client_ip_resolution`; `backend/crates/api/tests/api/limits.rs`: `forged_forwarded_for_is_ignored`, `a_trusted_proxy_forwards_the_client`; `backend/crates/server/tests/server/serve.rs`: `the_api_sees_the_peer_address` |
| D4 | Request size and time | fixed | commits `01f3a00`, `7e243cd`: `axum-server` disabled hyper's header read timeout and h2 defaulted to a 16 MiB header list; `listen.rs` sets a 30 s HTTP/1 header and first-request timeout and a 64 KiB h2 header list: `backend/crates/server/src/listen.rs`: `slow_request_headers_are_closed_after_the_head_timeout`, `an_idle_connection_is_closed_after_the_head_timeout`, `oversized_http1_headers_are_refused`; `backend/crates/server/tests/server/serve.rs`: `http2_request_headers_over_the_limit_are_refused`. HTTP/1 heads stay within hyper's default 100 header fields and 8 KiB + 4,096 × 100 = 417,792-byte read buffer; after a connection's first request, HTTP/2 header arrival time is not bounded by the server (header-list size 64 KiB and hyper's stream limit bound memory; the reverse proxy bounds slow clients; recorded in `docs/security.md`, Limits). `/api/v1` bodies by `Limits::API` 64 KiB (`layers/mod.rs`: `large_bodies_get_413`; `layers.rs`: `the_api_body_limit_is_413_with_the_problem_headers`); handler time by the 30 s timeout (`layers/mod.rs`: `slow_requests_get_504`); slow bodies during shutdown by `server.shutdown_timeout` (`serve.rs`: `shutdown_is_bounded_with_a_slow_body`). Hyper and axum set no concurrent-connection cap; the OS descriptor limit and the deployment's reverse proxy bound it (recorded in `docs/security.md`, Limits) |
| D5 | Response headers and errors | holds | `backend/crates/api/src/error.rs`: `service_errors_have_their_status_and_code`, `internal_errors_say_nothing_but_the_request_id`, `service_unavailable_errors_say_nothing_but_the_request_id`, `bare_error_statuses_become_problems`; `backend/crates/api/tests/api/layers.rs`: `api_responses_are_nosniff_and_no_store`, `security_headers_and_ids_are_on_every_kind_of_answer`, `worker_answers_problems_too`, `the_api_body_limit_is_413_with_the_problem_headers`; `backend/crates/api/tests/api/basics.rs`: `unknown_paths_and_methods_are_problems`, `panics_become_internal`; `backend/crates/api/tests/api/limits.rs`: `a_refused_request_keeps_the_headers_a_browser_needs`; `backend/crates/api/src/layers/mod.rs`: `slow_requests_get_504`, `large_bodies_get_413` |
| D6 | Exposure | holds | `backend/crates/api/tests/api/openapi.rs`: `docs_are_off_in_production`, `docs_are_on_in_development_and_qa`, `the_committed_spec_names_placeholder_endpoints`, `served_spec_uses_the_issuer_endpoints`, `served_spec_names_the_configured_scopes`, `the_spec_and_docs_are_limited_by_ip_but_the_probes_are_not`; `backend/crates/server/tests/server/serve.rs`: `role_worker_serves_no_api`, `role_all_serves_both_ports` (testkit route is 404 in the release router); the Task 7 final gate's two `cargo tree` runs and single-feature builds keep `testkit` and `proptest` out of release builds |
| D7 | TLS | holds | `backend/crates/server/src/listen.rs`: `tls_config_uses_aws_lc_rs_and_tls_12_and_13` (provider is `aws-lc-rs`, versions are exactly TLS 1.2 and 1.3, ALPN `h2` and `http/1.1`); `backend/crates/server/tests/server/serve.rs`: `tls_serves_https`, `a_bad_tls_file_fails_the_boot` |
| E1 | Where tokens go | holds | `backend/crates/client/src/url_rule.rs`: `only_https_or_loopback`, `a_base_keeps_exactly_one_trailing_slash`; `backend/crates/http/src/redirect.rs`: `same_origin_compares_scheme_host_and_port`; `backend/crates/http/src/client_tests.rs`: `cross_origin_redirect_is_returned_not_followed`, `same_origin_redirects_are_followed_up_to_five_hops`; `backend/crates/client/src/session.rs`: `a_refresh_token_never_leaves_its_issuer`; `backend/crates/client/src/oidc/mod.rs`: `discovery_refuses_insecure_endpoints`, `discovery_refuses_a_foreign_issuer`; `backend/crates/client/src/oidc/device.rs`: `device_refuses_an_insecure_verification_uri`, `device_refuses_an_insecure_complete_verification_uri`; `backend/crates/client/src/client.rs`: `a_redirect_to_another_origin_is_unexpected_status` |
| E2 | Refresh under contention | holds | `backend/crates/client/src/session.rs`: `concurrent_calls_share_one_refresh`, `concurrent_calls_share_one_failed_refresh`, `concurrent_calls_share_one_short_lived_refresh`, `a_session_saved_by_another_process_is_adopted`, `two_sessions_share_one_rotation`, `a_sign_out_during_a_refresh_stays_signed_out`, `a_sign_out_elsewhere_during_a_refresh_stays_signed_out`, `a_sign_in_during_a_refresh_is_kept`, `a_failed_save_never_presents_the_spent_token`, `a_save_that_keeps_failing_keeps_the_rotation_in_memory`; `backend/crates/client/tests/client/session.rs`: `two_sessions_rotate_once_against_the_issuer` |
| E3 | What a store holds | holds | `backend/crates/client/src/store.rs`: `StoredSession` holds only the local key or the OIDC access/refresh tokens and expiry, `TokenStore` docs require the session in the OS secret store and the lock outside it; `memory_store_round_trips`, `stored_session_debug_hides_secrets`, `the_lock_is_exclusive`; `backend/crates/client/src/oidc/mod.rs`: `token_set_debug_hides_secrets` (no ID token or client secret is read or stored) |
| E4 | Hostile issuer answers | fixed | commits `6b8ad05`, `7e243cd`: token-response and other outbound bodies over `MAX_BODY_BYTES` (1 MiB), by content length or chunking, are `HttpError::TooLarge` for `read_bytes`, `read_json` and `read_text`, and an `expires_in` over ten years is OAuth `invalid_expires_in`; negative `expires_in` stays a typed decode error. Tests: `backend/crates/http/src/client_tests.rs`: `a_body_over_the_limit_is_permanent_and_never_quoted`, `read_text_shares_the_body_limit`, `read_text_honors_the_content_type_charset`, `a_chunked_body_over_the_limit_is_refused`; `backend/crates/client/src/oidc/mod.rs`: `a_negative_expires_in_is_a_typed_error`, `a_huge_expires_in_is_a_typed_error`, `a_huge_token_body_is_a_typed_error`, `a_long_oauth_error_description_is_typed_and_hidden`, `token_type_must_be_bearer`, `oauth_error_display_hides_the_description` |
| F1 | Outbound redaction | holds | `backend/crates/http/src/redact.rs`: `redact_url_hides_credentials_and_token_parameters`, `redact_url_handles_partial_credentials_and_encoded_names`, `redact_url_hides_signed_url_and_oauth_parameters`, `prepare_adds_a_v7_request_id_and_hides_credential_headers`; `backend/crates/http/src/client_tests.rs`: `credentials_never_reach_the_logs`, `timeout_is_transient_and_names_only_the_redacted_url`, `a_body_that_does_not_decode_is_permanent_and_never_quoted`, `a_body_over_the_limit_is_permanent_and_never_quoted`, `a_chunked_body_over_the_limit_is_refused`; `backend/crates/core/tests/constructor_guard.rs`: `guard_keeps_reqwest_in_axon_http`, `clippy_toml_disallows_the_constructors_at_their_current_paths`, `restricted_constructors_and_their_lint_appear_only_where_allowed`, `guard_keeps_blocking_and_cookies_off` |
| F2 | Inbound redaction | holds | `backend/crates/api/tests/api/layers.rs`: `logs_never_hold_credentials`, `real_authentication_never_logs_credentials`; `backend/crates/auth/tests/services/redaction.rs`: `no_secret_in_audit_rows_or_debug`, `logs_never_show_invite_codes`; `backend/crates/auth/tests/services/tokens.rs`: `logs_never_show_credentials`; `backend/crates/client/src/session.rs`: `logs_hold_no_tokens` |
| F3 | `Debug` and `instrument` | holds | `backend/crates/client/src/store.rs`: `stored_session_debug_hides_secrets`; `backend/crates/client/src/oidc/mod.rs`: `token_set_debug_hides_secrets`; `backend/crates/client/src/oidc/pkce.rs`: `pkce_pending_debug_hides_secrets`, `pkce_logs_no_secrets`; `backend/crates/client/src/oidc/device.rs`: `device_flow_logs_no_secrets`; `backend/crates/client/tests/client/api.rs`: `secrets_on_the_wire_stay_redacted`; `backend/crates/auth/src/codes.rs`: `generated_token_debug_shows_only_the_prefix`; `backend/crates/auth/src/authenticate.rs`: `a_credential_is_never_printed`; `backend/crates/auth/tests/services/redaction.rs`: `no_secret_in_audit_rows_or_debug`, `logs_never_show_invite_codes`; `backend/crates/config/tests/validate.rs`: `redacted_dump_and_debug_hide_every_secret`; every `#[instrument]` site uses `skip_all` (`auth/src/{authenticate,teams,tokens}.rs`, `auth/src/oidc/{discovery,verifier}.rs`, `data/src/pool.rs`) |
