# G4: Routing and catalog Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Implement the model catalog (`backend/catalog/{models.json,overrides.toml,aliases.toml}`, `cargo xtask catalog [--check]`, startup sync), the `models`, `routes`, and `route_steps` tables and repositories (`axon-data`), the default-key lookup and revision-guarded `mark_auth_failed` (`axon-keys`), the full routing engine with aliases, capability checks, fallback, circuit breakers, rate-limit windows, and per-key model caching (`axon-router`), the 13 route and model HTTP routes with OpenAPI and client error-code sync (`axon-api`, `axon-server`, `web/`, `app/`), and comprehensive routing tests against `FakeProvider`.

**Architecture:** `axon-core` gains alias/model-id validation, optional (unknown) model capability flags, the `Route`/`RouteStep`/`Model`/`ModelCapabilities` wire types, and three provider error codes (`ProviderAuthFailed`, `ProviderFailed`, `ProviderTimeout`) needed by `GET /keys/{key_id}/models`. `axon-data` adds `models`, `routes`, and `route_steps` (with composite foreign keys enforcing owner and provider isolation and cascading step deletion on key delete), populates `CredentialRow.route_names`, and re-points `routes.{created_by, updated_by}` to the tombstone user on user deletion. `axon-router` owns the shared LiteLLM catalog parser and compiled-in catalog sync (reused by `xtask catalog` and G8's `catalog_refresh`), in-memory `CircuitBreaker` and `RateLimitTracker` over `Clock`, `ModelCatalog` (catalog + Ollama + per-key revision-keyed cache), `Routes` CRUD + built-in alias reduction, and `GatewayRouter` (model resolution, 9-row skip table, capability/context checks, first-chunk streaming buffer, full-collection non-streaming fallback, and `X-Gateway-Attempts` formatting). `axon-api` mounts the 10 personal/team route endpoints and 3 model endpoints; `axon-server` runs catalog startup sync; `app/` and `web/` stay synced with the updated OpenAPI `ErrorCode` enum.

**Tech Stack:** Rust 1.101.0 (edition 2024, `axum`, `sqlx` on PostgreSQL 18, `utoipa`, `toml` 0.8 — already in `backend/Cargo.lock`, zero new external crates), React + strict TypeScript (`web/`), Flutter + `flutter_rust_bridge` (`app/`).

**Spec:** [Contract 05 G4](../contracts/05.%20Gateway%20and%20providers.md#g4-routing-and-catalog), with [Routing (`axon-router`)](../contracts/05.%20Gateway%20and%20providers.md#routing-axon-router), [Model catalog](../contracts/05.%20Gateway%20and%20providers.md#model-catalog), [Errors](../contracts/05.%20Gateway%20and%20providers.md#errors), [Response headers](../contracts/05.%20Gateway%20and%20providers.md#response-headers), [Streaming and limits](../contracts/05.%20Gateway%20and%20providers.md#streaming-and-limits), [Data model](../contracts/05.%20Gateway%20and%20providers.md#data-model), [API](../contracts/05.%20Gateway%20and%20providers.md#api), [Configuration](../contracts/05.%20Gateway%20and%20providers.md#configuration), [Testing](../contracts/05.%20Gateway%20and%20providers.md#testing), and [Risks and checks at phase start](../contracts/05.%20Gateway%20and%20providers.md#risks-and-checks-at-phase-start). Read also [01 Crate dependencies](../contracts/01.%20Vision%20and%20architecture.md#crate-dependencies) and [01 User deletion](../contracts/01.%20Vision%20and%20architecture.md#user-deletion).

## Carried-over work

Every open `docs/plans/*-deferred.md` and `*-verification*.md` was scanned on 2027-01-01:

- **Pulled in:** None.
- **Not G4:**
  - `i8-deferred` (*"Rollback without a restore"*) waits for the first release.
  - `c2a-deferred` (*"Reach the development stack from a phone"*) waits for the user or a plan needing a real phone.
  - `zitadel-v4-23-2-upgrade-deferred` waits for the next Zitadel image upgrade.
  - Open human verifications (`i4`, `i8`, `c2a`, `zitadel`, `c5`, `c6`, `c7`, `g2`, `g3`) wait on human checks or outside hardware; they do not block G4.

## Checked before planning

Checked on 2027-01-01 at `7790e6f`, on Windows (`stage` branch):

- Local toolchain: `rustc 1.101.0`, Node `v26.15.0`, `flutter`, `flutter_rust_bridge_codegen`, and `cargo-expand` are all installed on `PATH`.
- `toml` `0.8.23` is already a single-version crate in `backend/Cargo.lock` (brought in by `figment`), so adding `toml = "0.8"` to `[workspace.dependencies]` in `backend/Cargo.toml` adds zero new external crates and keeps `cargo deny check` clean. `app/rust/Cargo.lock` already holds `toml 0.8.23` too, but it lists the dependencies of `axon-router` (reached through `axon-api`'s `testkit`), so the new `serde`, `serde_json` and `toml` entries of `axon-router` change that lockfile. The CI step "Check bridge lockfile" runs `cargo metadata --locked` and fails on a stale one, so Task 3 updates and commits it.
- `BerriAI/litellm` at commit `0cce67700a04c6fd7991bbde3dbf41c3ace597dd` (committed 2026-12-31) is the pin. Its root `LICENSE` is MIT for everything outside `enterprise/`, and the data file is outside it. `model_prices_and_context_window.json` is 6.9 MB there. What the file holds, read from that commit:
  - The `litellm_provider` values axon uses are `groq`, `gemini`, `openrouter`, `cloudflare`, `cohere_chat`, `deepseek`, `mistral`, `together_ai`, `fireworks_ai` and `cerebras`. `cohere` has no `mode: "chat"` entry, so it is not mapped. Abacus RouteLLM is not in the file and lives in `backend/catalog/overrides.toml`.
  - A key normally starts with `<litellm_provider>/`. All 17 `cohere_chat` chat keys are bare (`command-a-03-2025`). The other bare chat keys are 10 duplicates of a prefixed key (6 `deepseek`, 4 `gemini`; `gemini-exp-1206` even has other limits than its prefixed twin) and 6 Together price tiers that are not models (`together-ai-up-to-4b`, for example). Taking bare keys only for `cohere_chat` leaves 647 chat models without a duplicate.
  - The capability flags `supports_vision`, `supports_pdf_input`, `supports_function_calling`, `supports_response_schema` and `supports_reasoning` are usually **left out** rather than `false`. `supports_function_calling` is missing on 218 of 381 Fireworks and 47 of 88 Together chat models, among them models that do call tools. A missing flag therefore means unknown, never `false`.
  - The limits are `max_input_tokens` and `max_output_tokens`, whole numbers when present.
- `backend/crates/config/tests/load.rs` (`configuration_md_lists_every_setting_and_default`) compares every setting and default with `docs/configuration.md`, so a new setting and its row land in the same task.
- `From<RouterError> for ApiError` in `backend/crates/api/src/error.rs` matches exhaustively, so a new `RouterError` variant and its arm land in the same task. `ApiParts::start` has three callers: `backend/crates/server/src/boot.rs`, `backend/crates/api/src/testkit.rs` and `backend/crates/api/tests/api/support.rs`.
- `axon-http` reads a bounded body with `read_bytes_limit` / `read_text_limit`; the default request timeout of 30 s covers the whole body.
- `docker/server.Dockerfile` copies all of `backend/` into the builder stage (`COPY backend/ ./`) and `.dockerignore` allows `!backend`, so `backend/catalog/{models.json,overrides.toml,aliases.toml}` compiled via `include_str!` automatically enter the server image with zero `.dockerignore` or Dockerfile changes.
- `backend/crates/core/src/gateway/` already defines `GatewayRequest::required_capabilities()`, `missing_capabilities()`, `MissingCapability`, `ModelCapabilities`, `ProviderCapabilities`, `StreamEvent::is_content_start()`, and `StreamCollector`. G4 builds directly on them without duplicating any capability or collector logic. Task 1 changes the five flags of `ModelCapabilities` from `bool` to `Option<bool>`; only `missing_capabilities` and `backend/crates/core/tests/gateway_capabilities.rs` read them today.
- `backend/crates/core/tests/constructor_guard.rs` enforces `[lints] workspace = true` and `reqwest` isolation. G4 adds no new crates and needs no change to `RULES`.
- `backend/crates/data/src/users.rs` (`users::delete`) re-points `team_invites.{created_by, redeemed_by}` and `provider_credentials.{created_by, updated_by}` to `TOMBSTONE_USER_ID` before deleting `owners`. Because `routes.{created_by, updated_by}` reference `users` without `ON DELETE CASCADE`, `users::delete` must also lock and re-point `routes.{created_by, updated_by}` to `TOMBSTONE_USER_ID` (4th in the workspace lock order: `team_invites` -> `provider_credentials` -> `routes`, each in id order). It does not lock a team the user has already left, so no team lock keeps it apart from a route write in that team: both must take credentials before routes. For the same reason `teams::delete`, which already locks the team's invites and then its keys in id order, must lock the team's routes in id order after them: its cascade would take them in any order.
- `backend/crates/data/src/credentials.rs` currently hardcodes `route_names: Vec::new()`. Now that `routes` and `route_steps` exist, `credentials` queries populate `route_names` with the sorted distinct aliases of routes whose steps name that credential.
- `app/test/widgets_test.dart` (`error_code_wire_names_match_the_api`) asserts that `ErrorCode.values` in Dart matches `backend/openapi.json`'s `ErrorCode` enum, and `app/lib/ui/widgets/problem_alert.dart` switches exhaustively on `ErrorCode`. Adding `ProviderAuthFailed`, `ProviderFailed`, and `ProviderTimeout` to `axon_core::wire::ErrorCode` therefore requires mirroring them in `app/rust/src/api/types.rs`, running `cargo xtask bridge`, adding l10n strings in `app/lib/l10n/app_en.arb` (`flutter gen-l10n`) and `web/src/i18n/locales/en-US.json`, and updating `backend/crates/core/tests/wire.rs` (`22` -> `25`). Task 1 does all of it, so that no commit leaves `openapi.json`, the web types or the bridge stale.
- Exact-count tests to update: the inline `ErrorCode` list in `known_values_round_trip` of `backend/crates/core/tests/wire.rs` (`22` -> `25`) and `OPERATIONS` in `backend/crates/api/tests/api/openapi.rs` (`45` -> `58`, adding 10 route operations and 3 model operations).
- `isTransientProblem` in `web/src/api/problem.ts` takes every status from 500 up for transient, so `shouldRetryQuery` would send a 502 `provider_auth_failed` three more times. Task 1 excludes that code.
- `broken_rule` in `backend/crates/config/src/load.rs` names the layer and the variables of the key it is given, and a table such as `providers` stands for every variable under it. A fault of one provider's setting therefore needs its exact key, which `Fault = (&'static str, String)` cannot hold.
- `0001_InitialSchema.sql` is edited in place until the first release. Any existing local `development` database needs `./db.sh drop development` after the schema edit (recorded in the human verification companion; never run without explicit user consent).

## Decisions

- **Catalog parser ownership & `xtask` dependency.** `axon-router::catalog` owns the LiteLLM JSON parser, `models.json` / `overrides.toml` / `aliases.toml` schemas, validation, override merging, and compiled-in startup sync. `xtask` depends on `axon-router` (layer 8 -> layer 16, strictly downward; Contract 01 item 16 is updated to list `router`) to fetch the pinned LiteLLM file through `axon-http` and invoke the shared parser/validator. G8's `catalog_refresh` worker task will reuse the exact same parser without duplication.
- **A missing capability flag is unknown, not `false`.** `ModelCapabilities` holds `Option<bool>` for `vision`, `documents`, `tools`, `json_schema` and `reasoning`; `None` is unknown in the catalog file, the database (`NULL`) and the API (`null`). `missing_capabilities` reports a flag only when it is `Some(false)`, so an unknown one passes on concrete models and on aliases, as the contract already says of a model the catalog does not know. The cost: a request can reach a model that then refuses it, and `Rejected` never falls back. `overrides.toml` sets a flag to `false` where that is known; the first entries are `vision = false` for `gpt-oss-120b` on `groq`, `cerebras` and `cloudflare`, a text-only model in the `coder` chain. When a provider reports capabilities, its known flags and limits win over the catalog's, field by field.
- **`models` table does not foreign-key `providers`.** `models` holds catalog entries for every supported provider (Groq, Gemini, OpenRouter, etc.) even in builds or phases (like G4) where those provider crates are not yet compiled into `ProviderRegistry`. `models` therefore has `provider_id text NOT NULL CHECK (provider_id <> '')` without `REFERENCES providers (id)`. `GET /api/v1/models` joins `LEFT JOIN providers p ON p.id = m.provider_id WHERE COALESCE(p.enabled, true)` so models of an admin-disabled registered provider are hidden while catalog entries for unregistered providers remain testable and intact.
- **Startup catalog sync never downgrades refreshed data.** `models.source_date` is a PostgreSQL `date` (`time::Date`, `YYYY-MM-DD`). At startup, `Catalog::sync` compares `models::max_source_date()` with the compiled catalog's `source_date`, in one transaction that first takes the catalog's advisory lock (`models::lock_catalog`). Two instances that start together, even of different releases, therefore neither deadlock on each other's rows nor compare with a date that is about to change. G8's `catalog_refresh` takes the same lock.
  - When the table is empty or `max_source_date <= compiled.source_date`, startup upserts the merged compiled catalog (`models.json` + `overrides.toml`) and deletes every row with `source_date <= compiled.source_date` that the merged catalog does not hold. Equal dates count: a changed parser or `overrides.toml` can drop a model without a new pinned date.
  - When `max_source_date > compiled.source_date` (from a newer `catalog_refresh` run), startup does **not** overwrite refreshed rows or downgrade their `source_date`; it only applies `overrides.toml` capability corrections onto matching rows (keeping their newer `source_date`) and inserts override-only rows if missing.
- **Built-in aliases (`auto`, `coder`) reduction.** `backend/catalog/aliases.toml` lists ordered `(provider_id, model_id)` steps using only non-experimental providers present in the merged catalog (`cargo xtask catalog --check` enforces this). When resolving or listing a built-in alias for an owner, its steps are reduced to providers that are: (1) registered in `ProviderRegistry` and not `experimental` (and not `personal_only` for a team), (2) enabled in `providers`, and (3) usable by the owner — either keyless (`key_fields.is_empty()`) or the owner has at least one saved key for that provider (including an `auth_failed` key, so the skip table reports `key_auth_failed` rather than silently dropping it). The enabled providers and the owner's providers with a key are each read once per request, not once per step. Every provider of `SUPPORTED_CATALOG_PROVIDERS` has a step in both chains, so one key of any of them is enough for `auto` and `coder` to work. `validate_catalog_files` enforces that too. The chains of Task 3 were checked against the pinned file. Saving a route with alias `auto` or `coder` overrides the built-in chain (`built_in: false`, `id: Some(...)`); deleting that override restores the built-in chain (`built_in: true`, `id: None`).
- **Route step validation & cascade.** Alias names match `^[a-z0-9][a-z0-9._-]{0,99}$` (1..=100 lowercase ASCII chars, starting with letter or digit, no whitespace or slashes). Routes must have `1..=50` steps when created or updated via the API. Each step requires a registered `provider_id`, a trimmed non-empty `model_id` (`1..=200` chars, no control chars), forbids `personal_only` providers on team scopes (`403 forbidden`), forbids `credential_id` on keyless providers (`422 validation_failed`), and validates any `credential_id` belongs to `(scope.owner(), step.provider_id)` (`422 validation_failed`, backed by the composite FK `(credential_id, owner_id, provider_id) REFERENCES provider_credentials ON DELETE CASCADE`). Duplicate alias for the same owner returns `409 conflict`. `route_steps` does not foreign-key `providers(id)` so direct DB/test fixtures with an unregistered provider exercise row 1 of the skip table cleanly. Deleting a credential cascades only the steps naming that `credential_id`; `CredentialRow.route_names` lists the sorted distinct aliases of routes with steps naming that key (matching Contract 05: *"The confirmation names the routes that lose a step"*).
- **A route without steps.** Deleting a key can take a saved route's last step, and a built-in alias can reduce to nothing. Both stay listed, with `steps: []`. Calling one is `NoCapableProvider { attempts: [], should_retry: false, retry_after: None }`, not `ModelNotFound`: the alias exists. A saved route without steps still overrides the built-in chain of its name. Its alias can be changed without sending steps; `steps: []` in a request stays 422.
- **Locking on route writes and deletions.** `Routes::{create, update, delete}` take the same owner locks as `KeyStore` (`teams::lock` for team scope -> `users::lock` (`FOR NO KEY UPDATE`) -> live `UserStatus::Active` and `TeamRole::Owner` checks), which serializes route writes and key deletes of one owner. That does not cover `users::delete` of someone who created the route and a key it names and has since left the team: it takes the credentials `FOR UPDATE`, then the routes. A route update that wrote the route first and then inserted its steps, whose foreign key takes `FOR KEY SHARE` on the credentials, would deadlock with it. So `routes::create` and `routes::update` first lock every credential the new steps name, in id order (`SELECT id, provider_id FROM provider_credentials WHERE owner_id = $1 AND id = ANY($2) ORDER BY id FOR KEY SHARE`), and touch `routes` only after that. The same query validates the credentials: each step looks its credential up in a map of the returned rows, and a missing one or another provider is `InvalidCredential`. The rows are never counted, because two steps may name one credential for different models. `teams::delete` locks the team's routes in id order after its invites and keys, as `users::delete` does.
- **`KeyStore::mark_auth_failed` lands in G4.** G4's routing tests verify every row of the fallback table against `FakeProvider`, including `ProviderError::AuthFailed` marking the key `auth_failed` and falling back on an alias. `KeyStore::mark_auth_failed(scope, id, expected_revision)` updates `status = 'auth_failed', updated_at = now()` conditioned on `WHERE owner_id = $1 AND id = $2 AND revision = $3 AND status <> 'auth_failed'`. It requires no team-owner check (any team member's gateway call or `GET /keys/{id}/models` call can discover a revoked key), writes no audit row, and never touches `revision` or overwrites a concurrently rotated key.
- **Error codes in G4 vs G5.** G4 adds, in Task 1 together with their OpenAPI, web and Flutter counterparts, `ProviderAuthFailed` (502, `x-should-retry: false`), `ProviderFailed` (502), and `ProviderTimeout` (504) to `axon_core::wire::ErrorCode` so `GET /keys/{key_id}/models` answers with Contract 05's exact codes. Front-door-only `ErrorCode` variants (`UnsupportedParameter`, `ContextLengthExceeded`, `ProviderRejected`, `ModelNotFound`, `CapabilityUnsupported`, `QuotaExceeded`, `NoCapableProvider`) and `Problem`'s structured gateway fields (`capability`, `resets_at`, `attempts`) wait for G5, which owns the `/v1/*` front doors and error bodies. Internally, `axon_router::RouteError` already represents every gateway routing error with its `MissingCapability`, `Vec<StepAttempt>`, `retry_after`, and `should_retry` so G5 maps it directly without changing `axon-router`.
- **Skip table row 7 (`Kaggle has no active session`) in G4.** `ProviderDescriptor` gains `requires_session: bool` (false for normal providers, true for `testkit::personal_only()` / Kaggle), and `GatewayRouter` takes an `Arc<dyn SessionAvailability>` defaulting to `NoActiveSessions` (always `false`). Tests plug in a controllable `FakeSessions` so row 7 and its exact precedence between row 6 (capability missing) and row 8 (circuit open) are verified in G4; G12 swaps in the real `kaggle_sessions` checker.
- **Context window check on aliases.** For an alias step whose catalog model specifies `context_window: Some(window)`, the step is skipped with `AttemptReason::ContextTooSmall` when `required.estimated_input_tokens > u64::from(window)`. Concrete models never skip on `context_window` (left to the provider to judge).
- **Shared missing capability rule for aliases.** When an alias has at least one step and **every** step is skipped for missing capabilities (never for disabled provider, no key, `auth_failed`, `context_too_small`, circuit open, rate-limited, or call failure), the router intersects the `BTreeSet<MissingCapability>` of all steps. It keeps these whole sets beside the attempts, because `AttemptReason::CapabilityUnsupported` holds only the first capability of a step. If the intersection is non-empty, it returns `RouteError::CapabilityUnsupported { capability }` picking the first capability in `MissingCapability`'s deterministic order (`HostedTool` first, so Codex's `web_search` always surfaces). Otherwise it returns `RouteError::NoCapableProvider`.
- **Circuits & rate-limit windows.** Keyed by `KeyIdentity` (`Credential { id, revision }` or `Keyless { owner, provider_id }`), so a rotated key or a changed base URL starts without the old circuits and windows. Circuits are per `(KeyIdentity, model_id)`:
  - **Opening.** 5 transient failures in a row within 60 s open the circuit for 30 s. Transient is `Transient`, `Timeout` or a stream error or early end before the step is final. Any other answer of the provider (success, 429, 404, a refused key, `Rejected`, `ContextLengthExceeded`) resets the count.
  - **Trial.** At `now >= open_until` exactly one call is admitted as the trial. Any answer that is not a transient failure closes the circuit; a transient failure doubles the wait, up to 300 s. A trial that is dropped or canceled gives its slot back, so a circuit never jams. A trial closes the circuit at its first content, streamed or not (`CallPermit::content_started`); a later failure of that call is the first of a new count.
  - **Late results.** Every admitted call holds a `CallPermit` with its number in the order of all admissions, and each circuit remembers the last admission before its newest change of state. The results of that call and of older ones are ignored, so calls that were already running when the circuit opened neither extend the wait nor close it.
  - **Bounded memory.** A caller chooses the model id, so the map must not grow with it. An entry exists only while it holds a failure, is not closed, or has closed after being open and had its last failure or its closing within the last 300 s. A failure whose entry expired while its call ran starts a new entry. Each write drops closed entries that never opened and whose last failure is older than 60 s, and open entries that nobody tried within 300 s of `open_until`; past 10,000 entries the one with the oldest failure goes. Windows whose resets have passed are dropped the same way, under the same cap.
  - **Windows.** Rate-limit windows are per `KeyIdentity`: updated from `ProviderCall.rate_limit` and `ProviderError::RateLimited`; blocked while `blocked_until > now` or `remaining_requests == Some(0)` before `reset_requests_at` or `remaining_tokens == Some(0)` before `reset_tokens_at`. Requests and tokens are recorded apart: a report replaces one of them only when it holds a remaining count or a reset for it, so an answer with request headers alone does not lift a token limit that still runs. A window never shortens `blocked_until`. Every block ends after 24 h at most, so a broken `Retry-After` neither overflows the clock nor disables a key for good.
- **Order of the checks, and when a secret is opened.** Rows 4 to 9 of the skip table read only the `CredentialRow` (`KeyStore::get`, or `KeyStore::get_default` for a step without a `credential_id`). `KeyStore::open` runs last, after `CircuitBreaker::admit` gave a permit and the rate-limit window is free, so a skipped step never decrypts a secret. A permit whose step is then skipped is dropped without a result. The opened row counts from there on: its `revision` goes to `mark_auth_failed`, and when it has become `auth_failed` the step is skipped for that. When `open` finds no key, because it was just deleted, the step is `NoKey`. Any other error of `open` is axon's own fault and ends the call.
- **First-chunk commit boundary.** On streaming calls (`request.stream == true`), `GatewayRouter` buffers events inside the step's `first_byte_timeout` (capped by remaining `first_answer_timeout`) until an event with `StreamEvent::is_content_start()` or `StreamEvent::Finish` arrives. Any `ProviderError`, `StreamEvent::Error`, timeout, or premature EOF before that point falls back on an alias (and updates circuit/window/key status). The events held back are bounded too: each counts `PART_OVERHEAD_BYTES` plus the length of its strings toward `max_collected_bytes`, and a provider that passes the bound before any content, for example with endless empty deltas, has failed the step with a stream error. Once content starts, the step is committed, the circuit records success, and the returned `RoutedStream` yields the buffered events followed by the live stream without ever falling back again. A live stream that ends without `Finish` or a reported error yields `ProviderError::Transient` once before it ends. On non-streaming calls (`request.stream == false`), `GatewayRouter` collects the full answer into `StreamCollector::new(max_collected_bytes)` and may still fall back on any provider failure before `Finish`. After `Finish` it waits up to 2 s for a `Usage` and the end of the stream, and ignores anything else. An early end (`CollectError::Incomplete`) and `UnknownToolCall` count as a stream error. `CollectError::TooLarge` is axon's own limit and not the provider's fault: it ends the call with `RouteError::AnswerTooLarge`, does not fall back, and counts as an answer for the circuit.
- **Time limits.** G4 adds all four limits of the contract, because the router is the one place that sees the whole call. G5 only maps their errors.
  - `first_byte_timeout` runs per step until the step's first content (or `Finish`). `providers.<id>.first_byte_timeout` replaces it for one provider. Both must be less than `first_answer_timeout`: with equal limits the search always ends first, and the circuit of a hanging provider would never open.
  - `first_answer_timeout` runs from the start of `route`. A new step starts only before it ends, and a step's wait for its first content is cut to what is left of it. A step that gets less than its own `first_byte_timeout` that way and runs out drops its `CallPermit` without a result: the provider was not slow by its own limit. When it ends the search while a step is waiting or while steps are left, the answer is `ProviderTimeout`. With no step left the answer is `NoCapableProvider` as always.
  - `idle_timeout` is the longest wait for the provider's next event after the first content, without the time a slow reader takes, and `total_timeout` runs from the start of `route` to the last event. Both bind the collected answer and the returned `RoutedStream`, which yields `ProviderError::Timeout` once and ends.
  - A non-streamed answer that has begun may take longer than `first_answer_timeout`, up to `total_timeout`. If it then fails after `first_answer_timeout`, no other step starts: an alias with steps left answers `ProviderTimeout`, and one without answers `NoCapableProvider`. When `total_timeout` ends it, the answer is always `ProviderTimeout`.
- **Errors of a concrete model.** It has no next step, so it always answers its own failure, however late: a 500 after `first_answer_timeout` is `ProviderFailed`, not `ProviderTimeout`. `Transient`, `StreamEvent::Error`, an early end and `UnknownToolCall` are `ProviderFailed`. `ProviderError::Timeout` and each of the four limits are `ProviderTimeout`. All of them are transient failures for the circuit, except a step cut short by `first_answer_timeout` as above. `AuthFailed` marks the key as on an alias, and answers `ProviderAuthFailed`.
- **Provider status in `AuthFailed`.** `X-Gateway-Attempts` shows the provider's own status, and a refused key can be 401 or 403. `ProviderError::AuthFailed` becomes `AuthFailed { status: u16 }`.
- **`X-Gateway-Attempts` vs `no_capable_provider` attempts.** Every skipped or tried step is recorded in `StepAttempt` (carrying `tried: bool`). `X-Gateway-Attempts` formats **only** tried steps before the serving step as `provider/model;outcome` (`<status>`, `timeout`, `connect`, or `error` for a pre-first-chunk stream error / premature EOF). `NoCapableProvider` carries all attempts (skipped and tried), sets `should_retry = true` and `retry_after = Some(min_wait.unwrap_or(1s))` iff at least one attempt's reason can pass by itself (`CircuitOpen`, `RateLimited`, `ProviderFailed`, `ProviderTimeout`, `StreamError`; the contract does not name the last one, so Task 7 adds it there), and otherwise sets `should_retry = false, retry_after = None`.
- **Per-key model cache (`ModelCatalog`).** Keyed by `(ProviderCredentialId, revision)` (and a separate `"ollama"` slot) with a 5-minute TTL using `Arc<dyn Clock>`, bounded in size (evicting expired entries, then oldest entries if over 512). Concurrent misses of one entry share one provider call and its result, an error included. When the caller that runs it is canceled, one of the waiting callers takes over, so none hangs. A hit opens no secret: `list_for_key` reads the row, then the cache, and calls `KeyStore::open` only on a miss. A key whose row is `auth_failed` answers `ProviderAuthFailed` at once, without the cache, the secret or a call, because marking a key does not change its `revision` and Contract 05 skips such a key until it is rotated or checked again. A failed Ollama listing is remembered for 30 s and answered with the last good list, or none, so a stopped Ollama does not hold every `GET /api/v1/models` for 10 s. `lookup_capabilities`, which runs on the call path, only reads the Ollama slot and never calls the provider; without an entry the model is unknown. Including `revision` in the key automatically invalidates cached models on key rotation or `custom` `base_url` change. `GET /keys/{key_id}/models` wraps `provider.list_models` in `KEY_CHECK_TIMEOUT` (10 s), fills the capability fields a returned `ProviderModel` leaves unknown from the catalog, marks the key `auth_failed` on `ProviderError::AuthFailed` (guarded by revision), and maps provider errors to `502 provider_auth_failed`, `502 provider_failed`, `504 provider_timeout`, or `429 rate_limited`.
- **Who builds the catalog.** `Catalog::compiled()` is parsed once, in `start_with_registry`, which syncs it and passes an `Arc<Catalog>` to `ApiParts::start` as a new parameter, next to `registry`. `ApiParts::start` keeps returning `AuthError`, and the test kit passes its own catalog the same way.
- **Work branch for execution.** Planning stays on `stage`. Before the first code edit (Task 1 Step 1), switch to `feat/g4-routing-and-catalog` from `stage`.

## Global Constraints

- Tests are scoped to what each task touches; full workspace, web, Flutter, bridge, and script checks run in Task 7. Every Rust task runs `cargo fmt --check` and `cargo clippy --workspace --all-targets --all-features -- -D warnings` before its commit.
- No paused tokio time (`start_paused`, `tokio::time::pause`) in a test that reaches PostgreSQL: the clock jumps ahead while the test waits for the socket, and `sqlx`'s `acquire_timeout` or the limit under test fires early. Such tests use short real limits and the gates of `FakeProvider`; paused time is for tests of pure in-memory code.
- US English everywhere, including identifiers, wire values, docs, and UI copy. Conventional Commits.
- Every code edit goes on work branch `feat/g4-routing-and-catalog`; never commit code directly on `stage` or `main`, and never push without user approval.
- Rust: `unsafe_code = "forbid"`; no `unwrap`, `expect`, or `panic!` outside tests; no blocking calls on tokio runtime threads; library crates (`axon-core`, `axon-config`, `axon-data`, `axon-keys`, `axon-router`, `axon-api`) use `thiserror`, never `anyhow`; scoped `#[expect(..., reason = "...")]`, never `#[allow]`; never widen `constructor_guard.rs` `RULES`; `testkit` never enters `axon` `--no-default-features --features server` or `--features cli`.
- Zero new external crates in `backend/Cargo.lock` or `app/rust/Cargo.lock`; `toml` `0.8.23` is already in both. A task that changes the dependencies of a backend crate also commits `app/rust/Cargo.lock`, checked with `cargo metadata --locked --format-version 1 > /dev/null` in `app/rust/`.
- Defaults of settings live in `backend/config/default.toml` and nowhere in the code.
- Generated files (`backend/openapi.json`, `backend/.sqlx/`, `web/src/api/schema.d.ts`, `app/lib/bridge/`, `app/rust/src/frb_generated.rs`, `app/lib/l10n/generated/`) are regenerated by their tools, never edited by hand.
- Secret hygiene: every `#[instrument]` uses `skip_all`; secrets, hints, and `ProviderError::Rejected` messages never reach logs, errors, `Debug` output, or `X-Gateway-Attempts`.
- Never run `db drop` or `compose down --volumes` without explicit user consent.

## Review Focus

| Condition | Expected result | Test |
| --- | --- | --- |
| A `route_steps` row tries to reference another owner's `provider_credentials` id or a credential for another provider, tried both through the API and directly in SQL | Direct SQL fails the composite FK `(credential_id, owner_id, provider_id)`; the API answers 422 `validation_failed` without leaking whether the credential exists for another owner | Task 2, `route_steps_composite_fk_enforces_owner_and_provider_isolation`; Task 6, `route_endpoints_reject_foreign_and_mismatched_credentials` |
| A provider key named by a route step is deleted, or a user who created/updated a team route and owns a personal route is deleted | Deleting the key cascades only the steps naming it and clears the route from remaining keys' `route_names`; deleting the user cascades personal routes and re-points team routes' `created_by`/`updated_by` to `TOMBSTONE_USER_ID` | Task 2, `deleting_credential_cascades_steps_and_updates_route_names`, `deleting_user_cascades_personal_routes_and_tombstones_team_routes` |
| A user who created a team route and a key it names has left the team and is deleted, while a team owner updates that route | The update waits on the credential before it holds the route, so neither transaction deadlocks | Task 2, `route_update_locks_credentials_before_the_route` |
| A team is deleted while a former member who created several of its routes is deleted | Both lock invites, then keys, then routes, each in id order, so they cannot deadlock | Task 2, `deletions_lock_invites_keys_and_routes_in_id_order` |
| A saved route lost its last step with a deleted key, or a built-in alias reduces to nothing | It is listed with `steps: []`, and calling it is `NoCapableProvider` with no attempts and `should_retry = false` | Task 4, `routes_without_steps_stay_listed`; Task 5, `alias_without_steps_is_no_capable_provider` |
| A catalog model leaves a capability flag out, against one that sets it to `false` | Unknown passes on concrete models and aliases; `false` is a missing capability | Task 1, `unknown_flags_are_not_missing`; Task 3, `missing_litellm_flags_stay_unknown`; Task 5, `unknown_catalog_model_passes_through_but_still_checks_provider_capabilities` |
| Startup runs `Catalog::sync` after a newer `catalog_refresh` wrote fresher rows to `models`, while `overrides.toml` holds a correction | Startup never downgrades newer `source_date` rows with older compiled-in `models.json` data, while `overrides.toml` corrections still win on matching rows | Task 3, `startup_sync_never_downgrades_newer_refreshed_models_and_keeps_overrides` |
| A changed parser or override drops a model while the pinned date stays the same, or two instances start together | The dropped row goes; the second sync waits for the first | Task 2, `models_replace_compiled_removes_dropped_models_of_the_same_date`; Task 3, `concurrent_syncs_wait_for_each_other` |
| Two or more skip reasons apply to one step (e.g., disabled provider + missing key + missing capability + open circuit), for both a concrete model and an alias | The first matching row in the 9-row skip table wins deterministically every time | Task 5, `skip_table_precedence_picks_first_matching_reason` |
| An alias has multiple steps and every step lacks the same capability (e.g., hosted `web_search` from Codex) vs steps lacking different capabilities vs one lacking a capability and another having an open circuit | Shared missing capability returns `CapabilityUnsupported` naming `web_search`; differing capabilities or mixed skip reasons return `NoCapableProvider` with `should_retry` / `Retry-After` set only when a passing reason is present | Task 5, `alias_shared_missing_capability_vs_no_capable_provider_retry_rules` |
| A streaming provider emits `StreamEvent::Error` or fails BEFORE the first content event vs AFTER the first text/reasoning/tool-call event; and a non-streaming provider fails mid-stream before `Finish` | Streaming falls back before first content (`X-Gateway-Attempts` records `;error`) and NEVER falls back after first content; non-streaming falls back on mid-stream failure before `Finish` | Task 5, `streaming_fallback_stops_at_first_content_chunk`, `non_streaming_falls_back_on_mid_stream_failure` |
| A provider returns `AuthFailed` during a gateway call while another request concurrently rotates that key; and a second call runs after an unrotated key is marked `auth_failed` | Unrotated key is marked `auth_failed` and skipped on the next call (502 `provider_auth_failed` with `should_retry = false` on concrete model, next step on alias); concurrently rotated key is left `valid` | Task 5, `auth_failed_marks_unrotated_key_and_leaves_rotated_key_alone` |
| A provider starts a non-streamed answer and then goes silent, or fails after `first_answer_timeout` | `idle_timeout` ends the wait; a failure after `first_answer_timeout` starts no other step and is `ProviderTimeout` on an alias with steps left, and the provider's own failure on a concrete model; `total_timeout` bounds everything | Task 5, `idle_and_total_timeouts_bound_a_started_answer`, `late_failure_starts_no_other_step` |
| A step is skipped for any row of the table, or its key is deleted between the checks and the call | No secret is opened for a skipped step; a deleted key is `NoKey` and leaves the circuit as it was | Task 5, `skipped_steps_open_no_secret`, `key_deleted_before_it_is_opened_is_no_key` |
| A streaming provider sends endless empty events before any content | The step ends with a stream error at the bound and falls back | Task 5, `held_events_are_bounded` |
| Calls that were running when a circuit opened report their failures later, or a caller fails on endless invented model ids | Results of calls admitted before the last change of state change nothing; the map stays within its cap | Task 4, `late_results_do_not_move_the_circuit`, `circuit_and_window_maps_stay_bounded` |
| A circuit breaker hits 5 transient failures within 60 s (vs 5 spread over > 60 s), opens for 30 s, allows exactly one concurrent trial call in half-open, handles a canceled trial via `Drop`, and doubles backoff up to 5 min | Failures > 60 s apart never open it; 5 within 60 s open for 30 s; concurrent second caller is rejected during half-open; dropped trial releases half-open cleanly; repeated trial failures cap at 300 s | Task 4, `circuit_breaker_transitions_backoff_single_trial_and_cancel_recovery` |
| A `custom` key's `base_url` is changed or a key is rotated after `GET /keys/{key_id}/models` cached its models, or `list_models` returns `AuthFailed` | Cache key `(key_id, revision)` immediately misses after rotation/URL change (re-fetching fresh models); `AuthFailed` marks the key `auth_failed` and answers 502 `provider_auth_failed` with `x-should-retry: false`; a key marked by another call answers the same although its models are cached | Task 4, `key_model_cache_invalidates_on_revision_change_and_marks_auth_failed`; Task 6, `key_models_route_caches_and_maps_provider_errors` |
| An alias contains a Kaggle step at position 0 ahead of a Groq step, and a team tries to add a Kaggle step to a team route | Routing always executes Groq before Kaggle regardless of saved position; saving a team route with a `personal_only` provider returns 403 `forbidden` | Task 5, `kaggle_steps_always_run_last_regardless_of_position`; Task 6, `route_endpoints_enforce_role_and_personal_only_rules` |

## File Structure

| File | Responsibility |
| --- | --- |
| `backend/Cargo.toml` | Adds `toml = "0.8"` to `[workspace.dependencies]` (already single-version `0.8.23` in `Cargo.lock`) |
| `backend/crates/core/src/{names,lib}.rs`, `gateway/capabilities.rs`, `wire/{enums,routes,mod}.rs`, `tests/{wire,gateway_capabilities}.rs` | `Option<bool>` capability flags, `clean_alias`, `clean_model_id`, 3 `ErrorCode` variants, and `Route`/`RouteStep`/`Model`/`ModelCapabilities` wire types |
| `backend/crates/config/src/{duration,settings,validate,lib}.rs`, `backend/config/default.toml`, `tests/{load,validate}.rs`, `docs/configuration.md` | `gateway.{first_byte_timeout,first_answer_timeout,idle_timeout,total_timeout}` and `providers.<id>.first_byte_timeout` settings, validation and documentation |
| `backend/crates/data/migrations/0001_InitialSchema.sql` | Adds `models`, `routes`, and `route_steps` tables, constraints, and indexes |
| `backend/crates/data/src/{lib,models,routes,credentials,teams,users}.rs`, `tests/repos/{main,schema,models,routes,credentials,teams,users}.rs` | `models` and `routes` repos, `credentials.route_names`, `credentials::{get_default_for_owner, providers_with_keys, mark_auth_failed}`, `users::delete` route tombstoning, and the route locks of both deletions |
| `backend/crates/keys/src/store.rs`, `tests/keys.rs` | `KeyStore::get_default`, `KeyStore::providers_with_keys`, and revision-guarded `KeyStore::mark_auth_failed` |
| `backend/catalog/{models.json,overrides.toml,aliases.toml}` | Committed catalog data, axon overrides, and built-in `auto`/`coder` chains |
| `backend/crates/router/Cargo.toml`, `src/{lib,error,provider,fake,catalog,health,models,routes,routing}.rs`, `tests/{catalog,health,routes_and_models,routing}.rs` | Shared LiteLLM parser & startup sync, `CircuitBreaker`, `RateLimitTracker`, `ModelCatalog`, `Routes`, `GatewayRouter`, and extended `FakeProvider` |
| `backend/xtask/{Cargo.toml,src/{main,catalog}.rs}` | `cargo xtask catalog [--check] [--source <path>]` offline validator and pinned LiteLLM sync |
| `backend/crates/api/src/{error,state,convert,testkit,routes/{mod,routes,models}}.rs`, `tests/api/{main,support,openapi,routes,models}.rs` | 10 route endpoints, 3 model endpoints, `ApiError` provider codes + `x-should-retry: false`, OpenAPI & integration tests |
| `backend/crates/server/src/boot.rs`, `tests/server/serve.rs` | Startup catalog sync, the shared `Arc<Catalog>` and server boot tests |
| `backend/.sqlx/**`, `backend/openapi.json`, `web/src/api/schema.d.ts`, `web/src/i18n/locales/en-US.json` | Regenerated SQLx cache, OpenAPI spec, TypeScript schema, and web error translations |
| `web/src/api/{problem,query-client.test}.ts` | No query retry of `provider_auth_failed` |
| `app/rust/src/{api/types.rs,frb_generated.rs}`, `app/lib/{bridge/**,ui/widgets/problem_alert.dart,l10n/{app_en.arb,generated/**}}` | Mirrored `ErrorCode` variants, regenerated FRB bindings, and Flutter error strings |
| `app/rust/Cargo.lock` | The new dependencies of `axon-router` |
| `THIRD_PARTY_NOTICES.md`, `.gitattributes`, `.github/{workflows/ci.yml,pull_request_template.md}`, `tests/scripts/test_ci.sh` | LiteLLM MIT notice, LF for `models.json`, CI `xtask catalog --check` and its script test |
| `AGENTS.md`, `README.md`, `CONTEXT.md`, `docs/contracts/{01. Vision and architecture,03. Infrastructure and tooling,05. Gateway and providers}.md`, `docs/plans/2027-01-01-g4-routing-and-catalog-verification.md` | Docs, contract corrections and human verification companion |

---

### Task 1: Core types, alias/model validation, time limits, and `ErrorCode` additions with their clients (`axon-core`, `axon-config`, `web/`, `app/`)

**Files:**
- Modify: `backend/crates/core/src/names.rs`, `backend/crates/core/src/lib.rs`
- Modify: `backend/crates/core/src/gateway/capabilities.rs`
- Modify: `backend/crates/core/src/wire/enums.rs`, `backend/crates/core/src/wire/mod.rs`
- Create: `backend/crates/core/src/wire/routes.rs`
- Modify: `backend/crates/config/src/{duration,settings,validate,lib}.rs`, `backend/config/default.toml`, `docs/configuration.md`
- Modify: `backend/crates/api/src/error.rs` (add the 3 `describe` arms + `x-should-retry: false` on `ProviderAuthFailed` so `--workspace` compiles cleanly at this commit)
- Modify: `web/src/api/problem.ts`, `web/src/i18n/locales/en-US.json`, `app/rust/src/api/types.rs`, `app/lib/ui/widgets/problem_alert.dart`, `app/lib/l10n/app_en.arb`
- Regenerate: `backend/openapi.json`, `web/src/api/schema.d.ts`, `app/rust/src/frb_generated.rs`, `app/lib/bridge/**`, `app/lib/l10n/generated/**`
- Test: `backend/crates/core/src/names.rs`, `backend/crates/core/tests/{wire,gateway_capabilities}.rs`, `backend/crates/config/tests/load.rs`, `backend/crates/config/tests/validate.rs`, `backend/crates/api/src/error.rs`, `web/src/api/query-client.test.ts`

**Interfaces:**
- Produces in `axon_core`:
  - `pub fn clean_alias(alias: &str) -> Result<&str, NameError>` (exact match `1..=100` ASCII chars `[a-z0-9._-]`, first char `[a-z0-9]`; rejects empty, leading/trailing whitespace, uppercase, slashes, control chars, or length > 100 with fixed `NameError` reasons).
  - `pub fn clean_model_id(model_id: &str) -> Result<&str, NameError>` (trimmed, `1..=200` chars, no control characters).
- Changes in `axon_core::gateway`:
  - `ModelCapabilities { pub vision: Option<bool>, pub documents: Option<bool>, pub tools: Option<bool>, pub json_schema: Option<bool>, pub reasoning: Option<bool>, pub context_window: Option<u32>, pub max_output_tokens: Option<u32> }`, now also `Default` (everything unknown). `None` is unknown. The `clippy::struct_excessive_bools` expectation goes, because it would no longer be fulfilled.
  - `missing_capabilities` reports a model flag only when it is `Some(false)`.
  - `pub fn or(self, other: Self) -> Self` on `ModelCapabilities`: each field of `self` when known, else that of `other`.
- Produces in `axon_core::wire`:
  - `ErrorCode` adds `ProviderAuthFailed`, `ProviderFailed`, `ProviderTimeout`.
  - `ModelCapabilities` with the same seven optional fields, each `#[serde(default)]` and documented as `null` when unknown, paired with `axon_core::gateway::ModelCapabilities` via `From` in both directions.
  - `Model { pub provider_id: String, pub model_id: String, #[serde(default)] pub display_name: Option<String>, #[serde(default)] pub capabilities: Option<ModelCapabilities> }`.
  - `RouteStep { pub id: Option<RouteStepId>, pub position: u32, pub provider_id: String, pub model_id: String, #[serde(default)] pub credential_id: Option<ProviderCredentialId> }`.
  - `Route { pub id: Option<RouteId>, pub alias: String, pub built_in: bool, pub steps: Vec<RouteStep>, #[serde(default, with = "time::serde::rfc3339::option")] pub created_at: Option<OffsetDateTime>, #[serde(default, with = "time::serde::rfc3339::option")] pub updated_at: Option<OffsetDateTime> }`.
  - `RouteStepInput { pub provider_id: String, pub model_id: String, #[serde(default)] pub credential_id: Option<ProviderCredentialId> }`.
  - `CreateRouteRequest { pub alias: String, pub steps: Vec<RouteStepInput> }`.
  - `UpdateRouteRequest { #[serde(default)] pub alias: Option<String>, #[serde(default)] pub steps: Option<Vec<RouteStepInput>> }`.
- Produces in `axon_config`:
  - `GatewaySettings` adds four durations, each `#[serde(with = "crate::duration")]`: `first_byte_timeout`, `first_answer_timeout`, `idle_timeout` and `total_timeout`. `default.toml` sets them to `60s`, `4m`, `2m` and `15m`.
  - `Settings` adds `#[serde(default)] pub providers: BTreeMap<String, ProviderSettings>`, keyed by provider id, with `#[serde(deny_unknown_fields)] pub struct ProviderSettings { #[serde(default, with = "crate::duration::option")] pub first_byte_timeout: Option<Duration> }`. The optional duration is read and written by the new `crate::duration::option` module; `default` is needed because `with` makes even an `Option` field required. `default.toml` sets no provider. The variable is `AXON__PROVIDERS__<ID>__FIRST_BYTE_TIMEOUT`.

- [ ] **Step 1: Create work branch and write failing tests**

Switch from `stage` to work branch `feat/g4-routing-and-catalog` (`git switch -c feat/g4-routing-and-catalog`), then add failing tests:
- `backend/crates/core/src/names.rs`:
  - `clean_alias_enforces_grammar`: accepts `"a"`, `"auto"`, `"claude-sonnet-5-6"`, `"my_route.v1"`, 100-char alias; rejects `""`, `" auto"`, `"Auto"`, `".leading"`, `"-leading"`, `"_leading"`, `"groq/llama"`, `"a b"`, 101-char alias.
  - `clean_model_id_trims_and_bounds`: trims surrounding spaces, accepts `"vendor/model:free"`, rejects empty/blank, control chars, > 200 chars.
- `backend/crates/core/tests/wire.rs`:
  - Extend the inline `ErrorCode` list in `known_values_round_trip` from 22 to 25 variants with `ProviderAuthFailed` (`"provider_auth_failed"`), `ProviderFailed` (`"provider_failed"`), `ProviderTimeout` (`"provider_timeout"`).
  - Add round-trip JSON tests for `Model`, `ModelCapabilities` (with an unknown flag as `null`), `Route` (both saved and built-in with `id: null, created_at: null, updated_at: null`), `RouteStep`, `CreateRouteRequest`, `UpdateRouteRequest`. Their schemas are covered by `committed_openapi_is_current` from Task 6 on.
- `backend/crates/core/tests/gateway_capabilities.rs`: move the existing cases to `Some(true)` / `Some(false)`, and add `unknown_flags_are_not_missing` (a request that needs all five capabilities against `ModelCapabilities::default()` lacks nothing, while `remote_media` and a hosted tool the provider does not declare are still reported) and `known_capabilities_win_field_by_field` for `or`.
- `backend/crates/config/tests/load.rs` & `validate.rs`:
  - Assert the four defaults (60 s, 240 s, 120 s, 900 s), an override of each by its variable, and that `AXON__PROVIDERS__GROQ__FIRST_BYTE_TIMEOUT=90s` sets the entry `groq` while no entry exists by default. An empty `[providers.groq]` table loads, with `first_byte_timeout: None`.
  - Assert `validate` rejects `0s` for each of the four and for a provider's own limit, `first_byte_timeout >= first_answer_timeout` (a provider's own limit included), and `first_answer_timeout > total_timeout`. With two providers set by variables and one of them wrong, the issue has the key `providers.<id>.first_byte_timeout` of that one and names only its variable.
  - `configuration_md_lists_every_setting_and_default` stays as it is and fails until `docs/configuration.md` has the four rows.
- `web/src/api/query-client.test.ts`: in `query_retry_policy_retries_only_transient_problems`, a 502 `provider_auth_failed` is not retried, while a 502 `provider_failed` and a 504 `provider_timeout` are. It compiles only after Step 3 regenerates `schema.d.ts`.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `backend/`):
```bash
cargo test -p axon-core -p axon-config
```
Expected: FAIL to compile because `clean_alias`, `clean_model_id`, the optional capability flags, the new `ErrorCode` variants, `wire/routes.rs`, and the new settings do not exist yet.

- [ ] **Step 3: Implement the `axon-core` and `axon-config` additions**

- In `backend/crates/core/src/names.rs` and `lib.rs`, implement and re-export `clean_alias` and `clean_model_id`.
- In `backend/crates/core/src/gateway/capabilities.rs`, make the five flags optional, and add `Default` and `or`.
- In `backend/crates/core/src/wire/enums.rs`, add `ProviderAuthFailed`, `ProviderFailed`, and `ProviderTimeout` to `ErrorCode`.
- Create `backend/crates/core/src/wire/routes.rs` with `ModelCapabilities`, `Model`, `RouteStep`, `Route`, `RouteStepInput`, `CreateRouteRequest`, and `UpdateRouteRequest`, implementing bidirectional `From` between `wire::ModelCapabilities` and `gateway::ModelCapabilities`, and re-export them from `wire/mod.rs`.
- In `backend/crates/config/src/{duration,settings,validate,lib}.rs` and `backend/config/default.toml`, add the four gateway durations and `providers`, and validate `> 0s`, `first_byte_timeout < first_answer_timeout <= total_timeout`, and the same first two rules for a provider's own limit. A fault of a provider's limit uses the exact key `providers.<id>.first_byte_timeout`. For that, `Fault` in `validate.rs` becomes `(Cow<'static, str>, String)`, `fault` takes `impl Into<Cow<'static, str>>`, and `load.rs` passes `&key` to `broken_rule`.
- In `docs/configuration.md`, add one row per gateway duration to the `gateway` table (key, variable, default as `default.toml` writes it, and the rules above). Describe `providers.<id>.first_byte_timeout` in prose under that table, not as a row: the test reads every row with an `AXON__` variable as a setting that always exists.
- In `backend/crates/api/src/error.rs`, add `describe` arms for `ErrorCode::ProviderAuthFailed` (`502`, `"Provider authentication failed"`), `ErrorCode::ProviderFailed` (`502`, `"Provider request failed"`), and `ErrorCode::ProviderTimeout` (`504`, `"Provider timeout"`), emit `x-should-retry: false` in `respond` when `self.code == ErrorCode::ProviderAuthFailed` (so `normalize`, which renders the error again, keeps it), and add unit tests verifying status, code, and header, also through `normalize`.
- Sync the clients with the new codes:
  - In `backend/`: `cargo xtask openapi`.
  - Add `provider_auth_failed`, `provider_failed` and `provider_timeout` to `errors` in `web/src/i18n/locales/en-US.json`.
  - In `web/src/api/problem.ts`, make `isTransientProblem` return `false` for `provider_auth_failed`: the same key is refused again, as the API's `x-should-retry: false` says.
  - Add the three variants to `_ErrorCode` in `app/rust/src/api/types.rs` and run `cargo xtask bridge` in `backend/`.
  - Add `errorsProviderAuthFailed`, `errorsProviderFailed` and `errorsProviderTimeout` to `app/lib/l10n/app_en.arb`, run `flutter gen-l10n --suppress-analytics` in `app/`, and add the arms to `app/lib/ui/widgets/problem_alert.dart`.

- [ ] **Step 4: Run tests, fmt, and clippy to verify green**

Run (in `backend/`):
```bash
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test -p axon-core -p axon-config
cargo test -p axon-api --lib error
cargo test -p axon-api --test api committed_openapi_is_current
cargo xtask openapi --check
cargo xtask bridge --check
```
In `web/`:
```bash
pnpm run typecheck
pnpm exec prettier --check src/i18n/locales/en-US.json src/api/problem.ts src/api/query-client.test.ts
pnpm exec vitest run src/api
```
In `app/`:
```bash
dart --suppress-analytics format --output=none --set-exit-if-changed lib test integration_test
flutter analyze --suppress-analytics
flutter test test/widgets_test.dart --suppress-analytics
```
From the repository root:
```bash
bash scripts/ci/bridge-clippy.sh
```
Expected: PASS everywhere, including `configuration_md_lists_every_setting_and_default`, `committed_openapi_is_current` and `error_code_wire_names_match_the_api`, with zero clippy warnings.

- [ ] **Step 5: Commit**

```bash
git add backend/crates/core/ backend/crates/config/ backend/config/default.toml backend/crates/api/src/error.rs backend/openapi.json docs/configuration.md web/src/api/ web/src/i18n/locales/en-US.json app/
git commit -m "feat(core,config): add route/model wire types, alias validation, gateway time limits, and provider error codes"
```

---

### Task 2: Schema (`models`, `routes`, `route_steps`), repositories, `credentials.route_names`, `users::delete` tombstoning, and `KeyStore` routing helpers (`axon-data`, `axon-keys`)

**Files:**
- Modify: `backend/crates/data/migrations/0001_InitialSchema.sql`
- Modify: `backend/crates/data/src/lib.rs`, `backend/crates/data/src/{credentials,teams,users}.rs`
- Create: `backend/crates/data/src/models.rs`, `backend/crates/data/src/routes.rs`
- Modify: `backend/crates/keys/src/store.rs`
- Regenerate: `backend/.sqlx/**`
- Test: `backend/crates/data/tests/repos/{main,schema,credentials,teams,users}.rs`, create `backend/crates/data/tests/repos/{models,routes}.rs`, modify `backend/crates/keys/tests/keys.rs`

**Interfaces:**
- Consumes: `axon_core::{ModelCapabilities, OwnerId, ProviderCredentialId, RouteId, RouteStepId, UserId}` (Task 1).
- Produces in `axon_data::models`:
  - `pub struct ModelRow { pub provider_id: String, pub model_id: String, pub display_name: Option<String>, pub capabilities: ModelCapabilities, pub source_date: Date, pub updated_at: OffsetDateTime }`
  - `pub struct CatalogModelInput<'a> { pub provider_id: &'a str, pub model_id: &'a str, pub display_name: Option<&'a str>, pub capabilities: &'a ModelCapabilities, pub source_date: Date }`
  - `pub struct ModelOverrideInput<'a> { pub provider_id: &'a str, pub model_id: &'a str, pub display_name: Option<&'a str>, pub vision: Option<bool>, pub documents: Option<bool>, pub tools: Option<bool>, pub json_schema: Option<bool>, pub reasoning: Option<bool>, pub context_window: Option<u32>, pub max_output_tokens: Option<u32> }`
  - `pub async fn lock_catalog(tx: &mut PgTransaction<'_>) -> Result<(), DataError>` (`pg_advisory_xact_lock` with a key of its own, as `users::lock_admins` does)
  - `pub async fn max_source_date(conn: &mut PgConnection) -> Result<Option<Date>, DataError>`
  - `pub async fn list_for_enabled_providers(conn: &mut PgConnection) -> Result<Vec<ModelRow>, DataError>` (joins `LEFT JOIN providers p ON p.id = m.provider_id WHERE COALESCE(p.enabled, true)`, ordered by `provider_id ASC, model_id ASC`)
  - `pub async fn get(conn: &mut PgConnection, provider_id: &str, model_id: &str) -> Result<Option<ModelRow>, DataError>`
  - `pub async fn replace_compiled(tx: &mut PgTransaction<'_>, models: &[CatalogModelInput<'_>], source_date: Date) -> Result<(), DataError>` (upserts every compiled model where `models.source_date <= EXCLUDED.source_date`, then deletes rows with `source_date <= $1` whose `(provider_id, model_id)` is not in the incoming set; the caller holds `lock_catalog`)
  - `pub async fn apply_overrides(tx: &mut PgTransaction<'_>, overrides: &[ModelOverrideInput<'_>], fallback_date: Date) -> Result<(), DataError>` (updates capability overrides on existing rows without changing `source_date`, and inserts override-only rows with `fallback_date` when absent)
- Produces in `axon_data::routes`:
  - `pub struct RouteStepRow { pub id: RouteStepId, pub route_id: RouteId, pub owner_id: OwnerId, pub position: u32, pub provider_id: String, pub model_id: String, pub credential_id: Option<ProviderCredentialId> }`
  - `pub struct RouteRow { pub id: RouteId, pub owner_id: OwnerId, pub alias: String, pub created_by: UserId, pub updated_by: UserId, pub created_at: OffsetDateTime, pub updated_at: OffsetDateTime }`
  - `pub struct RouteWithSteps { pub route: RouteRow, pub steps: Vec<RouteStepRow> }`
  - `pub struct NewRouteStep<'a> { pub id: RouteStepId, pub provider_id: &'a str, pub model_id: &'a str, pub credential_id: Option<ProviderCredentialId> }`
  - `pub enum RouteWriteOutcome { Saved(RouteWithSteps), NotFound, DuplicateAlias, InvalidCredential }`
  - `pub async fn list_for_owner(conn: &mut PgConnection, owner: OwnerId) -> Result<Vec<RouteWithSteps>, DataError>` (ordered by `alias ASC`, steps by `position ASC`)
  - `pub async fn get_for_owner(conn: &mut PgConnection, owner: OwnerId, id: RouteId) -> Result<Option<RouteWithSteps>, DataError>`
  - `pub async fn find_by_alias(conn: &mut PgConnection, owner: OwnerId, alias: &str) -> Result<Option<RouteWithSteps>, DataError>`
  - `create` and `update` lock the credentials the steps name (`FOR KEY SHARE`, in id order) before they touch `routes`, and return `InvalidCredential` when a step's credential is missing from the locked rows or belongs to another provider. Steps are looked up in a map of those rows, never counted against them.
  - `pub async fn create(tx: &mut PgTransaction<'_>, id: RouteId, owner: OwnerId, alias: &str, steps: &[NewRouteStep<'_>], actor: UserId) -> Result<RouteWriteOutcome, DataError>`
  - `pub async fn update(tx: &mut PgTransaction<'_>, owner: OwnerId, id: RouteId, alias: Option<&str>, steps: Option<&[NewRouteStep<'_>]>, actor: UserId) -> Result<RouteWriteOutcome, DataError>`
  - `pub async fn delete(tx: &mut PgTransaction<'_>, owner: OwnerId, id: RouteId) -> Result<bool, DataError>`
- Produces in `axon_data::credentials`:
  - `list_for_owner`, `get_for_owner`, `get_sealed_for_owner`, `update`, `rotate`, `set_status` all populate `route_names: Vec<String>` with sorted distinct aliases from `route_steps JOIN routes` where `route_steps.credential_id = provider_credentials.id`. `delete_and_promote_default` returns the names the key had when it was deleted.
  - `pub async fn get_default_for_owner(conn: &mut PgConnection, owner: OwnerId, provider_id: &str) -> Result<Option<CredentialRow>, DataError>`
  - `pub async fn providers_with_keys(conn: &mut PgConnection, owner: OwnerId) -> Result<BTreeSet<String>, DataError>` (every provider the owner has a key for, whatever its status)
  - `pub async fn mark_auth_failed(conn: &mut PgConnection, owner: OwnerId, id: ProviderCredentialId, expected_revision: i64) -> Result<bool, DataError>`
- Produces in `axon_keys::KeyStore`:
  - `pub async fn get_default(&self, scope: OwnerScope, provider_id: &str) -> Result<Option<CredentialRow>, KeysError>`
  - `pub async fn providers_with_keys(&self, scope: OwnerScope) -> Result<BTreeSet<String>, KeysError>`
  - `pub async fn mark_auth_failed(&self, scope: OwnerScope, id: ProviderCredentialId, expected_revision: i64) -> Result<bool, KeysError>`

- [ ] **Step 1: Write failing repository, schema, and `KeyStore` tests**

Add tests in `backend/crates/data/tests/repos/`:
- `schema.rs`: extend `checks_refuse_bad_values` for every `CHECK` of the three tables in Step 3, and add `route_uniqueness_is_per_owner` (the same alias twice for one owner is refused with `23505`, for two owners it is allowed; two steps of a route with one position are refused).
- `routes.rs`:
  - `route_steps_composite_fk_enforces_owner_and_provider_isolation`: proves directly in SQL that inserting a `route_steps` row with another owner's `credential_id` or a credential of another `provider_id` is refused by the database (`23503`), while `credential_id = NULL` succeeds.
  - `routes_crud_duplicate_alias_and_step_replacement`: create, list ordered by alias, find by alias, duplicate alias returns `DuplicateAlias`, update replaces whole step list atomically, delete cascades steps. Two steps that name one credential for different models are `Saved`, by `create` and by `update`.
  - `deleting_credential_cascades_steps_and_updates_route_names`: creates two routes referencing a credential, verifies `credentials::list_for_owner` and `get_for_owner` return sorted distinct `route_names`, deletes the credential via `delete_and_promote_default`, asserts that the returned row still has both `route_names` (the subquery in `RETURNING` runs before the cascade), and confirms the referencing steps are cascaded away while steps with `credential_id = NULL` remain.
  - `route_update_locks_credentials_before_the_route`: the route and its credential were created by user A, who is no member of the team. Transaction 1 locks the credential `FOR UPDATE`, as `users::delete` does. Task 2 runs `routes::update` with a step that names it, and the test waits until `pg_stat_activity` shows that session waiting on a lock. Transaction 1 then locks the route with `FOR UPDATE NOWAIT`, which must succeed, and commits; the update then finishes with `Saved`.
- `models.rs`: `models_replace_compiled_never_downgrades_newer_source_date_and_overrides_apply` verifying `replace_compiled`, `apply_overrides` preserving a newer `source_date`, unknown flags staying `NULL` and an override setting one of them, and `list_for_enabled_providers` hiding disabled providers while keeping unregistered catalog rows. Add `models_replace_compiled_removes_dropped_models_of_the_same_date`: a second `replace_compiled` with the same `source_date` and one model less deletes that model.
- `teams.rs`: extend `deletions_lock_invites_and_then_keys_in_id_order` with two routes that the departed user created in the team, the lower id stored last, as two more steps after the keys, and rename it to `deletions_lock_invites_keys_and_routes_in_id_order`. It covers both deletions.
- `users.rs`: `deleting_user_cascades_personal_routes_and_tombstones_team_routes`.
- `backend/crates/keys/tests/keys.rs`:
  - `get_default_providers_with_keys_and_mark_auth_failed_respect_owner_and_revision`: proves `get_default` returns the default key of the owner and provider, `providers_with_keys` lists each provider once, an `auth_failed` key included, and never those of another owner, `mark_auth_failed` marks `auth_failed` when `revision` matches and leaves the key untouched after `rotate` bumps `revision`, and works for a team member scope as well as a team owner.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (from repo root):
```bash
./db.sh test -p axon-data -p axon-keys
```
Expected: FAIL to compile because the new modules and methods do not exist yet.

- [ ] **Step 3: Update `0001_InitialSchema.sql` and implement `axon-data` and `axon-keys` changes**

- Edit `backend/crates/data/migrations/0001_InitialSchema.sql` to add these tables after `provider_credentials`:

```sql
-- No foreign key to `providers`: the catalog also holds models of providers this build lacks.
-- A NULL capability is unknown, not missing.
CREATE TABLE models (
    provider_id text NOT NULL CHECK (provider_id <> ''),
    model_id text NOT NULL CHECK (char_length(model_id) BETWEEN 1 AND 200),
    display_name text CHECK (display_name <> ''),
    vision boolean,
    documents boolean,
    tools boolean,
    json_schema boolean,
    reasoning boolean,
    context_window integer CHECK (context_window > 0),
    max_output_tokens integer CHECK (max_output_tokens > 0),
    source_date date NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (provider_id, model_id)
);

CREATE TABLE routes (
    id uuid PRIMARY KEY,
    owner_id uuid NOT NULL REFERENCES owners ON DELETE CASCADE,
    alias text NOT NULL CHECK (alias ~ '^[a-z0-9][a-z0-9._-]{0,99}$'),
    created_by uuid NOT NULL REFERENCES users,
    updated_by uuid NOT NULL REFERENCES users,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (owner_id, alias),
    UNIQUE (id, owner_id)
);
CREATE INDEX ON routes (created_by);
CREATE INDEX ON routes (updated_by);

-- A step without a `credential_id` uses the owner's default key. The second foreign key keeps a
-- step from naming a key of another owner or provider.
CREATE TABLE route_steps (
    id uuid PRIMARY KEY,
    route_id uuid NOT NULL,
    owner_id uuid NOT NULL,
    position integer NOT NULL CHECK (position >= 0),
    provider_id text NOT NULL CHECK (provider_id <> ''),
    model_id text NOT NULL CHECK (char_length(model_id) BETWEEN 1 AND 200),
    credential_id uuid,
    UNIQUE (route_id, position),
    FOREIGN KEY (route_id, owner_id) REFERENCES routes (id, owner_id) ON DELETE CASCADE,
    FOREIGN KEY (credential_id, owner_id, provider_id)
        REFERENCES provider_credentials (id, owner_id, provider_id) ON DELETE CASCADE
);
CREATE INDEX ON route_steps (credential_id);
```

- `position` is the index in the list that was sent, from 0. A cascade can leave gaps; the API numbers the remaining steps again from 0 when it reads them. `u32` limits convert to `integer` with a checked conversion.
- Create `backend/crates/data/src/models.rs` and `backend/crates/data/src/routes.rs`; export them from `backend/crates/data/src/lib.rs` and update the lock-order doc comment (`team_invites` -> `provider_credentials` -> `routes`, and the catalog's advisory lock, whose holder takes none of the others).
- Update `backend/crates/data/src/credentials.rs` to populate `route_names` via `COALESCE(ARRAY(SELECT DISTINCT r.alias FROM route_steps rs JOIN routes r ON r.id = rs.route_id WHERE rs.credential_id = provider_credentials.id ORDER BY r.alias), ARRAY[]::text[]) AS "route_names!"` in every query that returns a `Record` or `SealedRecord` (`insert` and `delete_and_promote_default` included, since `query_as!` needs the column), and add `get_default_for_owner`, `providers_with_keys`, and `mark_auth_failed`.
- Update `backend/crates/data/src/users.rs` (`users::delete`) to lock (`ORDER BY id FOR UPDATE`) and re-point `routes.created_by` and `routes.updated_by` to `TOMBSTONE_USER_ID` right after `provider_credentials` and before `DELETE FROM owners`.
- Update `backend/crates/data/src/teams.rs` (`teams::delete`) to run `SELECT id FROM routes WHERE owner_id = $1 ORDER BY id FOR UPDATE` right after the same lock on `provider_credentials`, and name the routes in its doc comment.
- Update `backend/crates/keys/src/store.rs` to add `get_default`, `providers_with_keys`, and `mark_auth_failed`.
- Regenerate the SQLx offline cache from the repo root with `./db.sh prepare`.

- [ ] **Step 4: Run tests, fmt, and clippy to verify green**

Run:
```bash
./db.sh prepare
./db.sh test -p axon-data -p axon-keys
```
And in `backend/`:
```bash
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
```
Expected: PASS across `axon-data` and `axon-keys`, clean `cargo fmt` and `clippy`.

- [ ] **Step 5: Commit**

```bash
git add backend/crates/data/ backend/crates/keys/ backend/.sqlx/
git commit -m "feat(data,keys): add models, routes, and route_steps schema, repos, route_names, and mark_auth_failed"
```

---

### Task 3: Model catalog data, shared LiteLLM parser, `cargo xtask catalog [--check]`, and `THIRD_PARTY_NOTICES.md`

**Files:**
- Modify: `backend/Cargo.toml`, `backend/crates/router/Cargo.toml`, `backend/crates/router/src/lib.rs`, `backend/xtask/Cargo.toml`, `backend/xtask/src/main.rs`
- Create: `backend/crates/router/src/catalog.rs`
- Create: `backend/xtask/src/catalog.rs`
- Create: `backend/catalog/models.json`, `backend/catalog/overrides.toml`, `backend/catalog/aliases.toml`
- Modify: `THIRD_PARTY_NOTICES.md`, `.github/workflows/ci.yml`, `.gitattributes`
- Regenerate: `app/rust/Cargo.lock`
- Test: `backend/crates/router/tests/catalog.rs`, `backend/xtask/src/catalog.rs`, `tests/scripts/test_ci.sh`

**Interfaces:**
- Consumes: `axon_core::{ModelCapabilities, clean_alias, clean_model_id}` (Task 1), `axon_data::models` (Task 2).
- Produces in `axon_router::catalog`:
  - `pub const EXPERIMENTAL_PROVIDERS: &[&str] = &["aihorde", "kaggle"];`
  - `pub const SUPPORTED_CATALOG_PROVIDERS: &[&str] = &["abacus", "cerebras", "cloudflare", "cohere", "deepseek", "fireworks", "gemini", "groq", "mistral", "openrouter", "together"];`
  - `pub struct CatalogModel { pub provider_id: String, pub model_id: String, pub display_name: Option<String>, pub capabilities: ModelCapabilities }`
  - `pub struct CatalogFile { pub source_commit: String, pub source_date: Date, pub models: Vec<CatalogModel> }`
  - `pub struct OverrideEntry { pub provider_id: String, pub model_id: String, pub display_name: Option<String>, pub vision: Option<bool>, pub documents: Option<bool>, pub tools: Option<bool>, pub json_schema: Option<bool>, pub reasoning: Option<bool>, pub context_window: Option<u32>, pub max_output_tokens: Option<u32> }`
  - `pub struct BuiltInAlias { pub alias: String, pub steps: Vec<BuiltInStep> }`
  - `pub struct BuiltInStep { pub provider_id: String, pub model_id: String }`
  - `pub struct Catalog { ... }`
  - `pub fn parse_litellm_catalog(json: &[u8], source_commit: &str, source_date: Date) -> Result<CatalogFile, CatalogError>` with these rules:
    - Keep `mode == "chat"` only, and map `litellm_provider` to the axon id: `groq`, `gemini`, `openrouter`, `cloudflare`, `deepseek`, `mistral` and `cerebras` as they are, `cohere_chat` to `cohere`, `together_ai` to `together`, `fireworks_ai` to `fireworks`. Drop every other provider.
    - Strip the prefix `<litellm_provider>/` once. A key without it is dropped, except for `cohere_chat`, whose keys are bare. This removes the duplicates and the Together price tiers.
    - Two entries that still give the same `(provider_id, model_id)` are `CatalogError::DuplicateModel`, never a silent choice.
    - `supports_vision`, `supports_pdf_input`, `supports_function_calling`, `supports_response_schema` and `supports_reasoning` become `vision`, `documents`, `tools`, `json_schema` and `reasoning`. A missing flag is `None`; `false` stays `Some(false)`.
    - `max_input_tokens` and `max_output_tokens` become the limits when they are whole numbers from 1 to `i32::MAX`; a missing one is `None`, any other value is an error.
    - A model id that `clean_model_id` refuses is an error. Sort by `(provider_id, model_id)`.
  - `pub fn render_models_json(file: &CatalogFile) -> Result<String, CatalogError>`: the one canonical form of `models.json` (two-space indent, LF, final newline, unknown fields left out, `source_date` as `YYYY-MM-DD`).
  - `pub fn validate_catalog_files(models_json: &str, overrides_toml: &str, aliases_toml: &str) -> Result<Catalog, CatalogError>` (parses all three, enforces sorted unique `(provider_id, model_id)`, enforces `auto` and `coder` aliases present, valid alias grammar, non-empty steps, zero experimental/custom/ollama providers in built-in aliases, every built-in alias step exists in the merged catalog, and every provider of `SUPPORTED_CATALOG_PROVIDERS` has a step in both `auto` and `coder`).
  - `impl Catalog`:
    - `pub fn compiled() -> Result<Self, CatalogError>` (loads `include_str!("../../../catalog/{models.json,overrides.toml,aliases.toml}")`)
    - `pub fn from_parts(source_date: Date, models: Vec<CatalogModel>, overrides: Vec<OverrideEntry>, aliases: Vec<BuiltInAlias>) -> Self` (for tests)
    - `pub fn built_in_aliases(&self) -> &[BuiltInAlias]`
    - `pub fn built_in_alias(&self, alias: &str) -> Option<&BuiltInAlias>`
    - `pub async fn sync(&self, pool: &PgPool) -> Result<(), RouterError>` (in one transaction, takes `models::lock_catalog` and then compares `models::max_source_date`: calls `replace_compiled` when empty or `max_source_date <= self.source_date`, else calls `apply_overrides` only so newer refreshed data is never downgraded).
- Produces in `xtask`:
  - `cargo xtask catalog [--check] [--source <path>]`. Without `--check` it reads the pinned URL, or the file `--source` names, and writes `models.json`. `--check` is offline: it runs `validate_catalog_files`, requires `models.json` to be byte for byte what `render_models_json` writes for its content, and requires its `source_commit` and `source_date` to be the pinned ones.

- [ ] **Step 1: Write failing catalog and `xtask catalog` tests**

- Add `toml = "0.8"` to `[workspace.dependencies]` in `backend/Cargo.toml`, and add `toml.workspace = true`, `serde.workspace = true`, `serde_json.workspace = true` to `backend/crates/router/Cargo.toml`, turn on the `formatting` and `parsing` features of its `time` dependency (for `source_date`), and add `axon-router.workspace = true` to `backend/xtask/Cargo.toml`. Then run `cargo metadata --format-version 1 > /dev/null` in `app/rust/` to bring its lockfile up to date, and check that the diff only extends the dependency list of `axon-router`.
- Create `backend/crates/router/tests/catalog.rs`:
  - `parse_litellm_maps_providers_strips_prefixes_and_filters_non_chat`: feeds a fixture containing `sample_spec`, `groq/llama-3.3-70b-versatile`, `gemini/gemini-2.5-flash`, `openrouter/anthropic/claude-sonnet-4`, `cloudflare/@cf/meta/llama-3.3-70b-instruct-fp8-fast`, the bare `command-a-03-2025` of `cohere_chat` (kept), the bare `deepseek-chat` beside `deepseek/deepseek-chat` (dropped), the Together price tier `together-ai-up-to-4b` (dropped), `together_ai/meta-llama/Llama-3.3-70B-Instruct-Turbo`, `fireworks_ai/accounts/fireworks/models/deepseek-v3`, `cerebras/llama-3.3-70b`, `deepseek/deepseek-chat`, `mistral/mistral-large-latest`, plus an `embedding` entry and an unsupported `openai` entry; verifies exact output, sorted order, and preserved inner slashes on OpenRouter/Together/Fireworks/Cloudflare.
  - `missing_litellm_flags_stay_unknown`: a missing flag is `None`, `false` is `Some(false)`, and both survive `render_models_json` and a second parse.
  - `parse_litellm_refuses_duplicates_and_bad_limits`: two keys that give one id, a limit of 0, a fraction, and one above `i32::MAX`.
  - `validate_catalog_files_rejects_experimental_or_missing_alias_targets`: verifies rejection of missing `auto`/`coder`, a chain without a step for one supported provider, experimental provider in `aliases.toml`, unknown `(provider_id, model_id)` in `aliases.toml`, duplicate override entries, and invalid alias names.
  - `compiled_catalog_is_valid`: asserts `Catalog::compiled()` succeeds and contains `auto` and `coder`.
  - `startup_sync_never_downgrades_newer_refreshed_models_and_keeps_overrides` (`#[sqlx::test]`): seeds a newer `source_date` row (simulating `catalog_refresh`), runs `Catalog::sync` with an older compiled `source_date` + an override entry, and asserts the newer row's `source_date` and non-overridden fields survive while the override wins.
  - `concurrent_syncs_wait_for_each_other` (`#[sqlx::test]`): while a transaction holds `models::lock_catalog`, `Catalog::sync` does not finish; once it ends, the sync does.
- Add unit tests in `backend/xtask/src/catalog.rs`:
  - `parse_args_accepts_check_and_source_and_rejects_unknown`
  - `catalog_sync_from_wiremock_writes_valid_models_json_and_check_passes`
  - `catalog_check_fails_on_stale_or_invalid_files` (offline test with temp dir): a reordered or reformatted `models.json`, another commit than the pinned one, and an invalid alias step.
- In `tests/scripts/test_ci.sh`, extend `ci_contract_checks_all_shared_artifacts` with a `t_match` and a `t_step_dir ... backend` for `cargo xtask catalog --check`.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `backend/`):
```bash
cargo test -p axon-router --test catalog
cargo test -p xtask catalog
```
Expected: FAIL to compile because `axon-router::catalog` and `xtask::catalog` do not exist yet.

- [ ] **Step 3: Implement `axon-router::catalog`, `xtask::catalog`, seed `backend/catalog/`, and update notices/CI**

- Implement `backend/crates/router/src/catalog.rs` and export `catalog` and `Catalog` from `backend/crates/router/src/lib.rs`.
- Implement `backend/xtask/src/catalog.rs` and wire the `catalog` subcommand into `backend/xtask/src/main.rs` (including `USAGE`). Download the pinned raw GitHub URL with `axon_http::HttpClient`, an `HttpOptions::request_timeout` of 5 minutes (the default 30 s covers the whole 6.9 MB body), `error_for_status`, and `read_bytes_limit(response, 16 * 1024 * 1024)`.
- Pin commit `0cce67700a04c6fd7991bbde3dbf41c3ace597dd` and the date `2026-12-31` in `backend/xtask/src/catalog.rs`.
- Create `backend/catalog/overrides.toml`:
  - `abacus/route-llm`, display name `RouteLLM`, with every capability left unknown. Confirm the id in Abacus's own API documentation first; if it differs, use the documented id here and in both chains.
  - `vision = false` for `groq/openai/gpt-oss-120b`, `cerebras/gpt-oss-120b` and `cloudflare/@cf/openai/gpt-oss-120b`.
- Create `backend/catalog/aliases.toml` with exactly these chains, in this order (approved by the user on 2027-01-01). `auto` starts with fast, multimodal models of moderate price; `coder` starts with stronger models for tool use, and leaves the dearest ones to a route the user saves:

  | # | `auto` | `coder` |
  | --- | --- | --- |
  | 1 | `gemini/gemini-3.8-flash` | `gemini/gemini-4-hydrogen` |
  | 2 | `mistral/mistral-5-flash` | `openrouter/openai/gpt-6.2-sol` |
  | 3 | `groq/qwen/qwen3.8-27b` | `mistral/zai-glm-5-4` |
  | 4 | `deepseek/deepseek-flash` | `fireworks/accounts/fireworks/models/glm-5p4` |
  | 5 | `openrouter/google/gemini-4-hydrogen` | `together/moonshotai/Kimi-K3.1-Pro` |
  | 6 | `cerebras/gemma-4-31b` | `deepseek/deepseek-v4-pro` |
  | 7 | `together/deepseek-ai/DeepSeek-V4.1-Flash-1214` | `groq/openai/gpt-oss-120b` |
  | 8 | `fireworks/accounts/fireworks/models/deepseek-v4p1-flash-1214` | `cerebras/gpt-oss-120b` |
  | 9 | `cohere/command-a-plus-05-2026` | `cloudflare/@cf/moonshotai/kimi-k2.7-code` |
  | 10 | `cloudflare/@cf/thinkingmachines/inkling-2-small` | `cohere/command-a-plus-05-2026` |
  | 11 | `abacus/route-llm` | `abacus/route-llm` |

  Checked on 2027-01-01 against the pinned file: every step but Abacus's exists there with tool support and without a deprecation date, and every `auto` step takes images.
- Add `backend/catalog/models.json text eol=lf` to the generated files in `.gitattributes`, because `--check` compares it byte for byte.
- Run `cargo xtask catalog` (with network access) to generate `backend/catalog/models.json`, then verify `cargo xtask catalog --check` passes offline.
- Update `THIRD_PARTY_NOTICES.md` (`## Model catalog data`) with the BerriAI/LiteLLM attribution, pinned commit SHA, upstream URL, and full MIT license text.
- Add `- name: Check model catalog` (`run: cargo xtask catalog --check`) to the `contract` job of `.github/workflows/ci.yml`.

- [ ] **Step 4: Run tests, fmt, clippy, and offline check**

Run (in `backend/`):
```bash
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo xtask catalog --check
cargo test -p xtask
```
And from repo root:
```bash
./db.sh test -p axon-router --test catalog
bash tests/scripts/run.sh ci
```
And in `app/rust/`:
```bash
cargo metadata --locked --format-version 1 > /dev/null
```
Expected: PASS across `xtask`, `axon-router::catalog` and the CI script tests, `cargo xtask catalog --check` exits 0 offline, and the bridge lockfile is current.

- [ ] **Step 5: Commit**

```bash
git add backend/Cargo.toml backend/Cargo.lock backend/crates/router/ backend/xtask/ backend/catalog/ app/rust/Cargo.lock THIRD_PARTY_NOTICES.md .gitattributes .github/workflows/ci.yml tests/scripts/test_ci.sh
git commit -m "feat(router,xtask): add LiteLLM model catalog sync, overrides, built-in aliases, and xtask catalog"
```

---

### Task 4: Circuits, rate-limit windows, model cache, `Routes` service, and programmable `FakeProvider` (`axon-router`)

**Files:**
- Modify: `backend/crates/router/src/{lib,error,provider,fake}.rs`
- Create: `backend/crates/router/src/{health,models,routes}.rs`
- Modify: `backend/crates/router/src/keys.rs` (the `AuthFailed` match), `backend/crates/api/src/error.rs` (the arms of the new `RouterError` variants, without which the workspace does not compile)
- Test: `backend/crates/router/tests/{health,routes_and_models}.rs`

**Interfaces:**
- Consumes: `axon_core::{Clock, IdGenerator, OwnerId, OwnerScope, ProviderCredentialId, RouteId, clean_alias, clean_model_id}`, `axon_data::{credentials, models, providers, routes, teams, users}`, `axon_keys::KeyStore`, `crate::catalog::Catalog` (Tasks 1–3).
- Produces in `axon_router::provider`:
  - `ProviderDescriptor` adds `pub requires_session: bool` (`false` for normal providers; `true` for `testkit::personal_only()`).
  - `ProviderError::AuthFailed` becomes `AuthFailed { status: u16 }`, the 401 or 403 the provider answered.
- Produces in `axon_router::error`:
  - `RouterError` adds `ProviderAuthFailed`, `ProviderFailed`, `ProviderTimeout`, `RateLimited { retry_after: Option<Duration> }`.
- Produces in `axon_router::health`:
  - `#[derive(Clone, Debug, PartialEq, Eq, Hash)] pub enum KeyIdentity { Credential { id: ProviderCredentialId, revision: i64 }, Keyless { owner: OwnerId, provider_id: String } }`
  - `pub struct CircuitBreaker` (clonable `Arc`-backed, constructed with `Arc<dyn Clock>`):
    - `pub fn admit(&self, key: &KeyIdentity, model_id: &str) -> Result<CallPermit, Duration>`: a permit when the circuit is closed or the caller gets the trial, else how long to wait. While a trial runs, the wait is 1 s.
    - `CallPermit` holds the call's admission number and whether it is the trial:
      - `pub fn content_started(&mut self)`: closes the circuit of a trial at its first content; the rest of the call settles like any other.
      - `pub fn answered(self)`: the provider answered, successfully or not. Resets the count, and closes the circuit for a trial.
      - `pub fn transient_failure(self)`: counts a failure, opens the circuit at the fifth within 60 s, or doubles the wait for a trial.
      - Both do nothing when the circuit changed its state after the call was admitted. `Drop` without either gives a trial's slot back (`open_until = clock.now()`) and otherwise changes nothing.
    - The lock is a `std::sync::Mutex` that is never held across an `await`. The cap of 10,000 entries is a constant, with a smaller one for tests.
  - `pub struct RateLimitTracker` (clonable `Arc`-backed, constructed with `Arc<dyn Clock>`, under the same cap):
    - `pub fn wait_for(&self, key: &KeyIdentity) -> Option<Duration>`
    - `pub fn record_window(&self, key: KeyIdentity, window: RateLimitWindow)`: replaces the request or the token limit only when `window` reports it, and never clears a running `blocked_until`.
    - `pub fn record_rate_limited(&self, key: KeyIdentity, retry_after: Option<Duration>, window: Option<RateLimitWindow>)`
- Produces in `axon_router::models`:
  - `pub struct CatalogModelView { pub provider_id: String, pub model_id: String, pub display_name: Option<String>, pub capabilities: Option<ModelCapabilities> }`
  - `pub struct ModelCatalog` (clonable, holds `PgPool`, `Arc<ProviderRegistry>`, `KeyStore`, `Arc<dyn Clock>`, `list_timeout: Duration` defaulting to `KEY_CHECK_TIMEOUT`, with `pub fn with_list_timeout(mut self, timeout: Duration) -> Self`):
    - `pub async fn list_catalog(&self) -> Result<Vec<CatalogModelView>, RouterError>` (catalog rows for non-disabled providers + Ollama cached models when Ollama is registered & enabled; an Ollama failure is logged, remembered for 30 s and answered with the last good list or none). The merged list is sorted by `(provider_id, model_id)` in byte order. A model that both sources hold appears once, with Ollama's known fields over the catalog's.
    - `pub async fn list_for_key(&self, scope: OwnerScope, key_id: ProviderCredentialId) -> Result<Vec<CatalogModelView>, RouterError>` (refuses unregistered/disabled provider with `RouterError::Validation("the provider is not available")` and `personal_only` on a team scope with `RouterError::Forbidden`, and answers `RouterError::ProviderAuthFailed` at once for a row that is `auth_failed`; 5-min TTL cache keyed by `(key_id, revision)`, read before the secret is opened; stores a fresh list under the opened row's revision; fills unknown capability fields from the DB catalog with `ModelCapabilities::or`, calls `KeyStore::mark_auth_failed` on `ProviderError::AuthFailed` and returns `RouterError::ProviderAuthFailed`).
    - `pub async fn lookup_capabilities(&self, provider_id: &str, model_id: &str) -> Result<Option<ModelCapabilities>, RouterError>` (checks DB `models` table, then the Ollama cache slot if `provider_id == "ollama"`, without calling the provider; `None` when neither knows the model).
- Produces in `axon_router::routes`:
  - `pub struct RouteStepView { pub id: Option<RouteStepId>, pub position: u32, pub provider_id: String, pub model_id: String, pub credential_id: Option<ProviderCredentialId> }`
  - `pub struct RouteView { pub id: Option<RouteId>, pub alias: String, pub built_in: bool, pub steps: Vec<RouteStepView>, pub created_at: Option<OffsetDateTime>, pub updated_at: Option<OffsetDateTime> }`
  - `pub struct RouteStepDraft { pub provider_id: String, pub model_id: String, pub credential_id: Option<ProviderCredentialId> }`
  - `pub struct Routes`:
    - `pub async fn list(&self, scope: OwnerScope) -> Result<Vec<RouteView>, RouterError>` (saved routes and the built-in aliases they do not override in one list, sorted by alias in byte order)
    - `pub async fn get(&self, scope: OwnerScope, id: RouteId) -> Result<RouteView, RouterError>`
    - `pub async fn create(&self, scope: OwnerScope, alias: &str, steps: &[RouteStepDraft]) -> Result<RouteView, RouterError>`
    - `pub async fn update(&self, scope: OwnerScope, id: RouteId, alias: Option<&str>, steps: Option<&[RouteStepDraft]>) -> Result<RouteView, RouterError>`
    - `pub async fn delete(&self, scope: OwnerScope, id: RouteId) -> Result<(), RouterError>`
- Produces in `axon_router::testkit`:
  - `FakeProvider` gains programmable `CallOutcome` queue / default behavior (events, mid-stream `ProviderError`, `StreamEvent::Error`, `RateLimitWindow`, `Hang`, `Gate`), recorded calls `recorded_calls() -> Vec<RecordedCall>`, and `ListModelsBehavior` (`Ok(Vec<ProviderModel>)`, `Err(ProviderError)`, `Hang`) + `list_models_calls() -> usize`.

- [ ] **Step 1: Write failing tests for `CircuitBreaker`, `RateLimitTracker`, `ModelCatalog`, and `Routes`**

- Create `backend/crates/router/tests/health.rs`:
  - `circuit_breaker_transitions_backoff_single_trial_and_cancel_recovery`:
    - 4 failures within 60 s keep circuit closed; a 5th failure > 60 s after the 1st prunes the expired one and keeps circuit closed.
    - 5 consecutive failures within 60 s open the circuit for 30 s (`Err(retry_after)` decreases as `ManualClock` advances).
    - An `answered` between failures (a 404, a 429 or a refused key included) resets the count.
    - At `t + 30s`, the first caller gets a trial permit; a concurrent second caller gets `Err(...)` (single trial).
    - Dropping the trial permit without a result releases half-open so the next caller can run a trial.
    - Trial transient failure doubles backoff: 30s -> 60s -> 120s -> 240s -> 300s -> 300s (capped at 5 min).
    - Trial success closes the circuit and resets consecutive failures to 0.
    - Different `(key, model)` pairs are completely isolated.
  - `late_results_do_not_move_the_circuit`: ten permits from the closed state; five failures open the circuit; the other five, as failures or answers, change neither the state nor the wait, also while a trial runs.
  - `circuit_and_window_maps_stay_bounded`: failures on more model ids than the cap leave at most the cap; expired closed entries and passed windows go at the next write; an open circuit survives the pruning of expired ones.
  - `rate_limit_tracker_blocks_until_reset_for_retry_after_and_zero_remaining`:
    - `remaining_requests = Some(0)` with future `reset_requests_at` blocks until reset, then unblocks.
    - `remaining_tokens = Some(0)` with future `reset_tokens_at` blocks until reset.
    - `record_rate_limited` with `retry_after = Some(12s)` blocks for 12 s; with `None` and no future reset does not block indefinitely.
    - Both limits active returns the longer remaining wait; different keys are isolated.
    - A used-up token limit survives a report with request headers alone, and the reverse; a report on the same dimension replaces it; a report after a `retry_after` does not end that wait.
- Create `backend/crates/router/tests/routes_and_models.rs` (`#[sqlx::test]`):
  - `routes_crud_built_in_override_and_restore`: verifies `list` includes built-in `auto`/`coder` reduced to the owner's usable providers (`id: None, built_in: true`), sorted by alias among saved routes (`a-first`, `auto`, `beta`, `coder`), `create` with `"auto"` overrides it (`built_in: false`), `delete` restores the built-in chain, duplicate alias returns `Conflict`, empty patch returns `Validation`, empty or >50 steps returns `Validation`, `personal_only` on team returns `Forbidden`, keyless provider with `credential_id` returns `Validation`, foreign `credential_id` returns `Validation`, team member cannot write (`Forbidden`), and demoted team owner waiting on lock is refused.
  - `routes_without_steps_stay_listed`: deleting the only key a route names leaves the route with `steps: []`; its alias can still be changed; an update with `steps: []` is `Validation`; a built-in alias of an owner without any key is listed with `steps: []`.
  - `key_model_cache_invalidates_on_revision_change_and_marks_auth_failed`: verifies `list_for_key` caches for 5 min (`list_models_calls() == 1`), refreshes after `ManualClock` advances 5 min, immediately invalidates after key rotation (revision bump), fills unknown capability fields from the catalog while the provider's known ones win, makes one provider call for two concurrent misses, lets the second caller finish when the first is dropped during its call (`Gate`), answers `ProviderAuthFailed` without a provider call for a key that `KeyStore::mark_auth_failed` marked after its models were cached, marks key `auth_failed` and returns `ProviderAuthFailed` on `ProviderError::AuthFailed`, and maps `RateLimited`/`Timeout`/`Transient`.
  - `list_catalog_includes_enabled_ollama_and_degrades_when_ollama_fails`: verifies `list_catalog` returns DB models, hides models of an admin-disabled provider, includes cached Ollama models when Ollama is registered & enabled, in `(provider_id, model_id)` order (`mistral`, `ollama`, `together`) and without a duplicate, and still succeeds with DB models when Ollama errors or hangs. After a failure, a second call within 30 s does not ask Ollama again, and one after 30 s does. `lookup_capabilities` never calls it.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (from repo root):
```bash
./db.sh test -p axon-router --test health --test routes_and_models
```
Expected: FAIL to compile because `health`, `models`, and `routes` do not exist yet.

- [ ] **Step 3: Implement `health.rs`, `models.rs`, `routes.rs`, `provider.rs`, `error.rs`, and `fake.rs` extensions**

- Add `requires_session: bool` to `ProviderDescriptor` (setting `true` in `fake::personal_only()`, `false` in all other presets and existing tests in `keys_service.rs`).
- Give `ProviderError::AuthFailed` its status, and update the match in `keys.rs` and the fake's `CheckBehavior::AuthFailed` (401).
- Add `ProviderAuthFailed`, `ProviderFailed`, `ProviderTimeout`, and `RateLimited { retry_after: Option<Duration> }` to `RouterError`. In the same step add their arms to `From<RouterError>` in `backend/crates/api/src/error.rs` (`RateLimited` sets `Retry-After` when it has a wait) and extend its unit test `router_errors_have_their_status_and_code`.
- Implement `backend/crates/router/src/health.rs` (`KeyIdentity`, `CircuitBreaker`, `CallPermit`, `RateLimitTracker`).
- Implement `backend/crates/router/src/models.rs` (`ModelCatalog`, `CatalogModelView`, 5-minute TTL cache with size cap). For concurrent misses, the leading call holds the sender of a `tokio::sync::watch` channel in the in-flight slot and publishes its result there, an error included. A guard clears the slot on drop; a waiting caller that sees the channel close without a result starts over, and so one of them leads.
- Implement `backend/crates/router/src/routes.rs` (`Routes`, `RouteView`, `RouteStepView`, `RouteStepDraft`, built-in alias reduction from one read each of `providers::list` and `KeyStore::providers_with_keys`, `lock_and_authorize` matching `KeyStore`'s lock order).
- Number the steps of a `RouteView` from 0 in stored order.
- Extend `backend/crates/router/src/fake.rs` with programmable `call` queue/default outcomes, `RecordedCall`, and `ListModelsBehavior`.
- Re-export the new public types from `backend/crates/router/src/lib.rs`.

- [ ] **Step 4: Run tests, fmt, and clippy to verify green**

Run:
```bash
./db.sh test -p axon-router
```
And in `backend/`:
```bash
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test -p axon-api --lib error
```
Expected: PASS across `axon-api::error` and all `axon-router` tests (including existing `keys_service.rs` and `catalog.rs`) and zero clippy warnings.

- [ ] **Step 5: Commit**

```bash
git add backend/crates/router/ backend/crates/api/src/error.rs
git commit -m "feat(router): add circuit breaker, rate-limit windows, model cache, routes service, and fake call/model support"
```

---

### Task 5: Routing engine (`GatewayRouter`) and full routing test suite (`axon-router`)

**Files:**
- Create: `backend/crates/router/src/routing.rs`
- Modify: `backend/crates/router/src/lib.rs`, `backend/crates/router/src/fake.rs`, `backend/crates/router/Cargo.toml` (`test-util` for the `tokio` dev-dependency)
- Test: `backend/crates/router/tests/routing.rs`, unit tests in `backend/crates/router/src/routing.rs`

**Interfaces:**
- Consumes: `axon_core::gateway::{Content, GatewayRequest, GatewayResponse, MissingCapability, StreamCollector, StreamEvent, missing_capabilities}`, `axon_keys::KeyStore`, `crate::{Catalog, CircuitBreaker, KeyIdentity, ModelCatalog, ProviderRegistry, RateLimitTracker, provider::ProviderError}` (Tasks 1–4).
- Produces in `axon_router::routing`:
  - `pub trait SessionAvailability: Send + Sync { fn has_active_session<'a>(&'a self, owner: OwnerId, provider_id: &'a str) -> BoxFuture<'a, Result<bool, RouterError>>; }`
  - `pub struct NoActiveSessions;` (default impl returning `Ok(false)`).
  - `pub const MAX_COLLECTED_BYTES: usize = 32 * 1024 * 1024;` (axon's own bound, not a setting).
  - `pub struct RoutingOptions { pub first_byte_timeout: Duration, pub provider_first_byte_timeouts: BTreeMap<String, Duration>, pub first_answer_timeout: Duration, pub idle_timeout: Duration, pub total_timeout: Duration, pub max_collected_bytes: usize }` without a `Default`, built by `pub fn from_settings(gateway: &GatewaySettings, providers: &BTreeMap<String, ProviderSettings>) -> Self`.
  - `pub enum AttemptReason { UnknownProvider, PersonalOnly, ProviderDisabled, NoKey, KeyAuthFailed { status: Option<u16> }, CapabilityUnsupported(MissingCapability), ContextTooSmall, NoActiveSession, CircuitOpen, RateLimited, ModelNotFound, ProviderFailed { status: Option<u16> }, ProviderTimeout, StreamError }`
  - `pub struct StepAttempt { pub provider_id: String, pub model_id: String, pub tried: bool, pub reason: AttemptReason, pub retry_after: Option<Duration> }`
  - `impl StepAttempt { pub fn header_token(&self) -> Option<String> }` (`None` when `!self.tried`; else `"{provider_id}/{model_id};{outcome}"` where `outcome` is: `RateLimited` -> `"429"`, `ModelNotFound` -> `"404"`, `KeyAuthFailed { status: Some(s) }` -> `s.to_string()` (a skipped step has no status, and no token), `ProviderFailed { status: Some(s) }` -> `s.to_string()`, `ProviderFailed { status: None }` -> `"connect"`, `ProviderTimeout` -> `"timeout"`, `StreamError` -> `"error"`).
  - `pub fn format_attempts_header(attempts: &[StepAttempt]) -> Option<String>` (comma-joined `header_token`s of tried steps; `None` if no prior step was tried).
  - `pub struct RoutedStream { pub provider_id: String, pub model_id: String, pub attempts: Vec<StepAttempt>, pub stream: ProviderStream }`
  - `pub struct RoutedResponse { pub provider_id: String, pub model_id: String, pub attempts: Vec<StepAttempt>, pub response: GatewayResponse }`
  - `pub enum RouteResult { Streamed(RoutedStream), Collected(RoutedResponse) }`
  - `pub enum RouteError { ModelNotFound, Forbidden, ProviderAuthFailed, CapabilityUnsupported { capability: MissingCapability }, NoCapableProvider { attempts: Vec<StepAttempt>, retry_after: Option<Duration>, should_retry: bool }, RateLimited { retry_after: Option<Duration> }, ProviderFailed, ProviderTimeout, ContextLengthExceeded, ProviderRejected { message: Content }, AnswerTooLarge, Unavailable, Internal(...) }` (manual `Display`/`Debug` never prints `ProviderRejected.message`).
  - `pub struct GatewayRouter` (clonable):
    - `pub fn new(...) -> Self`, which takes the `RoutingOptions` among its parts, + `pub fn with_sessions(mut self, sessions: Arc<dyn SessionAvailability>) -> Self`.
    - `pub async fn route(&self, scope: OwnerScope, request: &GatewayRequest) -> Result<RouteResult, RouteError>`
- Produces in `axon_router::testkit`:
  - `FakeSessions`: controllable in-memory `SessionAvailability` for testing row 7 of the skip table.

- [ ] **Step 1: Write the failing routing test suite**

Create `backend/crates/router/tests/routing.rs` (`#[sqlx::test]`) testing every requirement from Contract 05. These tests run in real time. Each sets only the limits it tests to a short value and leaves the others at 30 s: 100 ms for `first_byte_timeout` and `idle_timeout`, and 1 s for `first_answer_timeout` and `total_timeout`, which also cover the database reads of `route`. Order comes from the gates of `FakeProvider`, and no test asserts an upper bound on elapsed time:
- `model_name_resolution_concrete_with_slashes_saved_alias_built_in_and_unknown`: `openrouter/vendor/model` splits at first `/`; saved alias beats built-in; built-in `auto` reduces to owner's usable providers; unknown alias or malformed name (`""`, `"groq/"`, `"/model"`) returns `RouteError::ModelNotFound`.
- `skip_table_all_nine_rows_concrete_and_alias`: tests every single row 1–9 of Contract 05's skip table for both a concrete model (exact error variant + `retry_after` + `should_retry`) and an alias (falls through to a healthy second step and records the skipped attempt).
- `skip_table_precedence_picks_first_matching_reason`: pairs adjacent skip conditions (e.g., unknown vs team; personal-only vs disabled; disabled vs no-key; no-key vs missing-capability; auth_failed vs missing-capability; missing-capability vs no-active-session; no-active-session vs circuit-open; circuit-open vs rate-limit-window) and verifies the earlier row wins for concrete models and is recorded as the skip reason on aliases.
- `alias_shared_missing_capability_vs_no_capable_provider_retry_rules`:
  - All steps lack hosted `web_search` -> `CapabilityUnsupported { capability: HostedTool("web_search") }`.
  - Step 1 lacks `Vision` + `web_search`, step 2 lacks `web_search` -> `CapabilityUnsupported` naming `web_search`.
  - Step 1 lacks `Vision` + `Tools`, step 2 lacks `Tools` -> `CapabilityUnsupported` naming `Tools`. `Vision` sorts first, so comparing only the first capability of each step would miss it.
  - Step 1 lacks `Vision`, step 2 lacks `Tools` -> `NoCapableProvider { should_retry: false, retry_after: None }`.
  - Step 1 lacks `Vision`, step 2 has open circuit (25 s) -> `NoCapableProvider { should_retry: true, retry_after: Some(25s) }`.
  - Step 1 rate-limited (10 s), step 2 circuit open (25 s) -> `NoCapableProvider { should_retry: true, retry_after: Some(10s) }` (shortest known wait).
- `unknown_catalog_model_passes_through_but_still_checks_provider_capabilities`: unknown model on `custom` passes vision/tools requests through, but still fails 422 on `remote_media` or `hosted_tools` not declared by the provider.
  - A model the catalog knows, with every capability flag unknown, passes the same requests on a concrete model and as an alias step.
- `alias_without_steps_is_no_capable_provider`: a saved route without steps and a built-in alias reduced to nothing answer `NoCapableProvider { attempts: [], retry_after: None, should_retry: false }`, and the saved one does not fall through to the built-in chain.
- `context_window_skips_alias_step_but_concrete_model_passes_to_provider`: large estimated input skips small-context step on alias and serves on large-context step; concrete model still calls the provider.
- `fallback_table_all_call_outcomes_concrete_and_alias`: tests 429, 503, connect (`Transient { status: None }`), timeout, 404 (`ModelNotFound`), `AuthFailed`, `Rejected`, and `ContextLengthExceeded` — proving `Rejected` and `ContextLengthExceeded` NEVER fall back on an alias, each step is tried at most once, and `X-Gateway-Attempts` lists only tried steps (`groq/m1;429,gemini/m2;timeout`) without skipped steps or error bodies. A key refused with 403 shows `;403`. On a concrete model, `StreamEvent::Error`, an early end and `UnknownToolCall` before the answer is final are `ProviderFailed`, and five of them open the circuit.
- `skipped_steps_open_no_secret`: the credential's sealed secret is overwritten in SQL with bytes that cannot be opened. A step skipped for each of rows 5 to 9 still gives its normal skip reason, on a concrete model and an alias, while a step that is not skipped ends as `Internal`. A trial permit whose step is then skipped for its rate-limit window leaves the trial to the next caller.
- `auth_failed_marks_unrotated_key_and_leaves_rotated_key_alone`: verifies `AuthFailed` marks the key `auth_failed` in Postgres so the next call skips it immediately (`KeyAuthFailed`), on a concrete model as on an alias, whereas if the key was rotated before `AuthFailed` returned, the new revision stays `valid`.
- `streaming_fallback_stops_at_first_content_chunk`:
  - `Start` followed by `StreamEvent::Error` (no content yet) falls back to step 2 and records `;error` in `X-Gateway-Attempts`.
  - `Start` + `TextDelta("hi")` commits step 1; a subsequent mid-stream `ProviderError::Transient` surfaces to the caller and step 2 is NEVER called.
  - `ReasoningDelta` and `ToolCallStart` also commit the step.
- `non_streaming_falls_back_on_mid_stream_failure`: with `request.stream = false`, step 1 emits `TextDelta("partial")` then `ProviderError::Transient` before `Finish`; router falls back to step 2 and returns step 2's complete `GatewayResponse`. An answer over `max_collected_bytes` is `AnswerTooLarge`: step 2 is not called and the circuit counts no failure.
- `kaggle_steps_always_run_last_regardless_of_position`: route saved with `[kaggle/m1, groq/m2]` calls `groq/m2` first, and only reaches `kaggle/m1` if `groq/m2` fails.
- `step_and_aggregate_timeouts_stop_fallback_on_deadline`: `first_byte_timeout` aborts a hanging step 1 and falls back to step 2; `first_answer_timeout` ends the search across multiple hanging steps with `ProviderTimeout`; a provider's own `first_byte_timeout` replaces the general one for its steps only; a step cut short by `first_answer_timeout` counts no failure on its circuit.
- `late_failure_starts_no_other_step`: a non-streamed step 1 sends `TextDelta` and waits at a gate that opens after `first_answer_timeout`, then fails with 500. With a step left on the alias the answer is `ProviderTimeout` and step 2 is not called; as the last step it is `NoCapableProvider`; on a concrete model it is `ProviderFailed`. Silence that ends at `idle_timeout` before `first_answer_timeout` falls back to step 2.
- `circuit_and_rate_limit_integration_with_manual_clock`: 5 transient failures open step 1's circuit so the 6th call skips straight to step 2 without calling step 1; advancing `ManualClock` by 30 s sends 1 trial call to step 1 and closes the circuit on success; `ProviderCall.rate_limit` with `remaining_requests = Some(0)` skips step 1 until `reset_requests_at`.
- `owner_isolation_personal_never_uses_team_key_and_vice_versa`: personal call never sees team keys or team routes, and team call never sees personal keys or personal routes.
- `route_error_redacts_provider_rejected_message`: `format!("{err}")` and `format!("{err:?}")` never contain the raw rejected message text.

Add unit tests in `backend/crates/router/src/routing.rs`, without a database; those with a time limit run over hand-made `ProviderStream`s with `#[tokio::test(start_paused = true)]`:
- `idle_and_total_timeouts_bound_a_started_answer`:
  - Collected: silence after `TextDelta` ends at `idle_timeout`; an answer that keeps sending past `first_answer_timeout` completes; one that never finishes ends at `total_timeout`.
  - Streamed: silence after the first content yields `ProviderError::Timeout` once and then the end; a stream that keeps sending is cut the same way at `total_timeout`.
- `key_deleted_before_it_is_opened_is_no_key`: the function that turns the result of `KeyStore::open` into a step gets `KeysError::NotFound`: the reason is `NoKey`, and the dropped permit counts no failure.
- `held_events_are_bounded`: endless empty `TextDelta` events, and endless `Usage` events, end as a stream error at a small `max_collected_bytes`; the events before a normal first content are all kept, in order.

- [ ] **Step 2: Run routing tests to verify they fail**

Run (from repo root):
```bash
./db.sh test -p axon-router --lib --test routing
```
Expected: FAIL to compile because `GatewayRouter` and `routing.rs` do not exist yet.

- [ ] **Step 3: Implement `backend/crates/router/src/routing.rs` and `FakeSessions`**

Implement `GatewayRouter`, `StepAttempt`, `AttemptReason`, `format_attempts_header`, `RouteResult`, `RoutedStream`, `RoutedResponse`, `RouteError`, `SessionAvailability`, `NoActiveSessions`, and `testkit::FakeSessions`, following every rule in Decisions above. Keep the three parts that watch time or size apart from the database: holding events until the first content, collecting an answer, and the wrapper of the live stream. Each takes a `ProviderStream` and deadlines as `tokio::time::Instant`, which the paused unit tests can move. Use `#[instrument(skip_all)]` on async entry points and log only ids, provider/model names, outcomes, and counts.

- [ ] **Step 4: Run tests, fmt, and clippy to verify green**

Run:
```bash
./db.sh test -p axon-router
```
And in `backend/`:
```bash
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
```
Expected: PASS across all `axon-router` tests including the entire `routing.rs` suite, zero clippy warnings.

- [ ] **Step 5: Commit**

```bash
git add backend/crates/router/
git commit -m "feat(router): implement GatewayRouter with aliases, capabilities, fallback, circuits, and windows"
```

---

### Task 6: Route and model HTTP endpoints, server startup catalog sync, and OpenAPI (`axon-api`, `axon-server`)

**Files:**
- Modify: `backend/crates/api/src/{state,convert,testkit,routes/mod}.rs`
- Create: `backend/crates/api/src/routes/{routes,models}.rs`
- Modify: `backend/crates/api/tests/api/{main,openapi,support}.rs`
- Create: `backend/crates/api/tests/api/{routes,models}.rs`
- Modify: `backend/crates/server/src/boot.rs`, `backend/crates/server/tests/server/serve.rs`
- Regenerate: `backend/openapi.json`, `web/src/api/schema.d.ts`

**Interfaces:**
- Consumes: `axon_router::{Catalog, CircuitBreaker, GatewayRouter, ModelCatalog, RateLimitTracker, Routes, RoutingOptions}` (Tasks 3–5).
- Produces in `axon_api`:
  - `ApiParts` adds `pub routes: Routes`, `pub models: ModelCatalog`, `pub gateway_router: GatewayRouter` (built inside `ApiParts::start` from its new parameter `catalog: Arc<Catalog>`, `RoutingOptions::from_settings`, and one shared `CircuitBreaker` and `RateLimitTracker`). It still returns `AuthError`.
  - 13 new authenticated `/api/v1` endpoints:
    - `GET/POST /api/v1/routes`, `GET/PATCH/DELETE /api/v1/routes/{route_id}` (`Scope`)
    - `GET/POST /api/v1/teams/{id}/routes`, `GET/PATCH/DELETE /api/v1/teams/{id}/routes/{route_id}` (`TeamScope<TeamMemberRole>` for GET, `TeamScope<TeamOwner>` for POST/PATCH/DELETE)
    - `GET /api/v1/models` (`Scope`)
    - `GET /api/v1/keys/{key_id}/models` (`Scope`)
    - `GET /api/v1/teams/{id}/keys/{key_id}/models` (`TeamScope<TeamMemberRole>`)
- Produces in `axon_server`:
  - `start_with_registry` builds `Arc::new(Catalog::compiled()?)` once, syncs it right after `AdminProviders::sync()`, keeps it in `Parts` and passes it to `ApiParts::start`. It logs a warning for each `providers.<id>` setting whose id is not registered.

- [ ] **Step 1: Write failing API and server tests**

- Update `backend/crates/api/tests/api/openapi.rs`: update `OPERATIONS` from 45 to 58 (adding the 10 route operations and 3 model operations).
- Create `backend/crates/api/tests/api/routes.rs` (`#[sqlx::test]`):
  - `route_endpoints_enforce_role_and_personal_only_rules`: tests personal CRUD, team member GET 200 & POST/PATCH/DELETE 403, team owner CRUD, non-member & non-member admin 404, pending/disabled user 403, gateway token 403, team Kaggle step 403 `forbidden`, built-in `auto`/`coder` listing, overriding `auto`, and restoring `auto` on delete.
  - `route_endpoints_reject_foreign_and_mismatched_credentials`: team B's or another user's credential returns 422 `validation_failed`; credential for wrong provider returns 422; deleting a key updates `GET /keys` `route_names` and removes only the steps naming that key from `GET /routes`.
- Create `backend/crates/api/tests/api/models.rs` (`#[sqlx::test]`):
  - `catalog_models_endpoint_returns_catalog_and_enabled_ollama`: tests `GET /api/v1/models` for active user (catalog + Ollama when registered & enabled; hides disabled provider; 403 for pending/disabled/gateway token).
  - `key_models_route_caches_and_maps_provider_errors`: tests `GET /api/v1/keys/{key_id}/models` and `GET /api/v1/teams/{id}/keys/{key_id}/models` (including non-owner team member GET 200, non-member 404), verifies caching across repeated calls and invalidation on rotate, verifies `ProviderError::AuthFailed` returns 502 `provider_auth_failed` with `x-should-retry: false` and marks key `auth_failed`, and verifies `ProviderFailed` (502), `ProviderTimeout` (504), and `RateLimited` (429 + `Retry-After`).
- Update `backend/crates/server/tests/server/serve.rs`: add `startup_syncs_compiled_catalog_without_downgrading_newer_rows`.

- [ ] **Step 2: Run scoped API tests to verify they fail**

Run (from repo root):
```bash
./db.sh test -p axon-api --test api openapi
```
Expected: FAIL because the 13 new routes and conversions do not exist yet.

- [ ] **Step 3: Implement the `axon-api`, `axon-server` and OpenAPI changes**

- Update `backend/crates/api/src/state.rs`: `ApiParts::start` takes `catalog: Arc<Catalog>` after `registry` and constructs `CircuitBreaker`, `RateLimitTracker`, `ModelCatalog`, `Routes`, and `GatewayRouter`.
- Update `backend/crates/api/src/testkit.rs`: add `pub catalog: Option<Arc<Catalog>>` to `TestOptions` (`None` means `Catalog::compiled()`), with a placeholder in its manual `Debug`, and a `TestkitError` variant for a catalog that is not valid; sync the catalog in `TestApp::start` and pass it on. Pass one in `backend/crates/api/tests/api/support.rs` too.
- Update `backend/crates/api/src/convert.rs`: add `route`, `route_step`, `model`, `model_capabilities` conversions.
- Create `backend/crates/api/src/routes/routes.rs` and `backend/crates/api/src/routes/models.rs` with full `#[utoipa::path]` annotations (tag `"routes"` and tag `"models"`), and mount all 13 routes in `backend/crates/api/src/routes/mod.rs`.
- Update `backend/crates/server/src/boot.rs` as the Interfaces above say.
- Regenerate OpenAPI & web types (in `backend/`): `cargo xtask openapi`.

- [ ] **Step 4: Run API and server tests and the web type check to verify green**

Run:
```bash
./db.sh test -p axon-api
./db.sh test -p axon-server
```
And in `backend/`:
```bash
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo xtask openapi --check
```
And in `web/`, whose only change is the generated `schema.d.ts`:
```bash
pnpm run typecheck
pnpm exec vitest run src/api
```
And in `app/rust/`, whose tests link `axon-api`:
```bash
cargo metadata --locked --format-version 1 > /dev/null
```
Expected: PASS across `axon-api`, `axon-server` and `web/`, including `committed_openapi_is_current`, and a current bridge lockfile. The Flutter suite has no change to test here; it runs in Task 7.

- [ ] **Step 5: Commit**

```bash
git add backend/crates/api/ backend/crates/server/ backend/openapi.json web/src/api/schema.d.ts
git commit -m "feat(api,server): add route and model endpoints and catalog startup sync"
```

---

### Task 7: Documentation, human verification companion, and full repository verification

**Files:**
- Modify: `docs/contracts/{01. Vision and architecture,03. Infrastructure and tooling,05. Gateway and providers}.md`, `AGENTS.md`, `README.md`, `.github/pull_request_template.md`, `CONTEXT.md`
- Create: `docs/plans/2027-01-01-g4-routing-and-catalog-verification.md`

- [ ] **Step 1: Update documentation and create G4 verification companion**

- `docs/configuration.md` was updated in Task 1; check that it still matches.
- `docs/contracts/01. Vision and architecture.md`:
  - Crate dependencies, item 16: `xtask` also depends on `router` (for model catalog parsing and validation).
  - Data model, Catalog: `max_output` becomes `max_output_tokens`, and a capability flag can be unknown.
  - Repository layout: add `backend/catalog/`, if it is not listed.
  - Definition of done: add `cargo xtask catalog --check`.
- `docs/contracts/03. Infrastructure and tooling.md`: add `cargo xtask catalog --check` to the `contract` job, and `backend/catalog/models.json` to the LF list of `.gitattributes`.
- `docs/contracts/05. Gateway and providers.md`:
  - Capabilities: a flag the catalog leaves out is unknown, and an unknown one is not treated as missing.
  - Errors: `no_capable_provider` also carries `Retry-After` for a failure inside a 200 answer before the first chunk; an alias without any step answers it too, without `Retry-After`.
  - Streaming and limits: once a non-streamed answer has begun, `gateway.idle_timeout` and `gateway.total_timeout` bound it, and no other step starts after `gateway.first_answer_timeout`. A non-streamed answer over axon's own 32 MiB bound ends the call without a fallback; G5 gives it its error code.
  - Streaming and limits: a concrete model answers its own failure, also after `gateway.first_answer_timeout`.
  - Health: any answer that is not a transient failure resets the count of a circuit. The request and the token limit of a window are kept apart.
  - Model catalog: `GET /keys/{key_id}/models` answers 502 `provider_auth_failed` for a key that is `auth_failed`, without asking the provider.
  - Security, Memory: add the events held back before the first chunk to what is bounded.
  - Model names: every provider of the catalog has a step in both built-in aliases.
  - Risks, "Catalog (G4)": replace the open item with what was confirmed.
- `AGENTS.md`: add `cargo xtask catalog [--check]` to the `backend/` command list, `backend/catalog/` to the layout, and `backend/catalog/models.json` to the generated files.
- `README.md`: add `cargo xtask catalog --check` to the development checks and `catalog` to the `xtask` row. `.github/pull_request_template.md`: add the same check to the quality gate.
- `CONTEXT.md`: verify `alias`, `capability`, `catalog`, `fallback`, `route`, `route step` definitions align with G4 (update if anything drifted).
- Create `docs/plans/2027-01-01-g4-routing-and-catalog-verification.md` documenting the human check to recreate the local `development` database (`./db.sh drop development` with explicit user consent, followed by `./compose.sh up development` and confirming migration + `/ready`), because `0001_InitialSchema.sql` changed in place (`models`, `routes`, `route_steps`).

- [ ] **Step 2: Run full repository verification suite**

Run every check from Contract 01's Definition of done:

In `backend/`:
```bash
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo deny check
cargo check -p axon --no-default-features --features server
cargo check -p axon --no-default-features --features cli
cargo xtask catalog --check
cargo xtask openapi --check
cargo xtask tokens --check
cargo xtask bridge --check
```
From the repository root:
```bash
./db.sh prepare
./db.sh test --workspace --exclude axon-server
./db.sh test -p axon-server
./js.sh check
bash scripts/ci/clippy.sh
bash scripts/ci/testkit-free.sh
bash scripts/ci/rust-toolchain-sync.sh
bash scripts/ci/bridge-clippy.sh
AXON_TEST_JOBS=8 bash tests/scripts/run.sh docs
AXON_TEST_JOBS=8 bash tests/scripts/run.sh ci
```
In `app/` and `app/rust/`:
```bash
cd app
dart --suppress-analytics format --output=none --set-exit-if-changed lib test integration_test
flutter analyze --suppress-analytics
flutter test --suppress-analytics
cd rust
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo clippy --lib -- -D warnings
cargo deny check
cargo metadata --locked --format-version 1 > /dev/null
cargo test --lib
```
And from the repository root:
```bash
./db.sh test --manifest-path ../app/rust/Cargo.toml --features testkit --test bridge
```
Expected: Every check exits 0 and `git status` shows no unexpected untracked or modified generated files.

- [ ] **Step 3: Commit**

```bash
git add docs/ AGENTS.md README.md CONTEXT.md .github/pull_request_template.md
git commit -m "docs(g4): document routing, the model catalog, and the G4 database recreation check"
```
