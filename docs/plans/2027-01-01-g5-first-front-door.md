# G5: First front door Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Implement the first gateway front doors (`POST /v1/chat/completions` and `GET /v1/models` in OpenAI and Anthropic formats), OpenAI and Anthropic gateway error envelopes with structured `Problem` fields, gateway headers and limits (`max_body_bytes`, `max_concurrent_calls`, 15 s SSE keep-alive, upstream cancel on disconnect), the `usage_events` table and async background writer with shutdown drain, the `axon-provider-generic` (`deepseek`, `mistral`, `together`, `fireworks`, `cerebras`, `abacus`, `custom`) and `axon-provider-groq` provider crates behind `provider-*` feature gates, the shared wiremock provider compliance suite, and scrubbed OpenCode request fixtures and golden stream tests.

**Architecture:** `axon-core` gains the 7 remaining gateway `ErrorCode` variants, structured `Problem` fields (`capability`, `resets_at`, `attempts`), and `WireFormat::as_str`. `axon-config` adds `gateway.max_body_bytes` (32 MiB) and `gateway.max_concurrent_calls` (32). `axon-data` adds `usage_events` to `0001_InitialSchema.sql` with a repository and updates `users::delete` and `teams::delete` to tombstone team usage rows in deadlock-free lock order. `axon-router` adds `dropped_params` and `ttft` to `ProviderCall`/`RoutedStream`/`RoutedResponse`, adds `GatewayRouter::route_recorded` returning `steps_tried` on failure, adds `ModelCatalog::list_for_gateway` for owner-scoped model listing, and exposes a reusable `provider-testkit` compliance suite over `wiremock`. `axon-provider-generic` and `axon-provider-groq` implement `Provider` cleanly over `axon-http` (`send_with_timeouts` with `CallTimeouts::default()` so `http.request_timeout` never cuts off long streams) without depending on each other. `axon-api` adds format-aware gateway error wrapping in `normalize`, per-user `ConcurrencyTracker`, async `UsageRecorder` with graceful `UsageWriterHandle::drain()`, CORS header updates, `GET /v1/models`, and `POST /v1/chat/completions` (streaming and non-streaming) documented in `openapi.json`. `axon-server` wires the feature-gated providers into `default_registry` and drains pending `usage_events` inside `server.shutdown_timeout`; `axon`'s `server` feature enables `provider-generic` and `provider-groq`.

**Tech Stack:** Rust 1.101.0 (edition 2024, `axum` 0.8 with built-in `Sse`, `sqlx` 0.9 on PostgreSQL 18, `utoipa` 6, `wiremock` 0.6 — zero new external crates in `backend/Cargo.lock` or `app/rust/Cargo.lock`), React + strict TypeScript (`web/`), Flutter + `flutter_rust_bridge` (`app/`).

**Spec:** [Contract 05 G5](../contracts/05.%20Gateway%20and%20providers.md#g5-first-front-door), with [Front doors](../contracts/05.%20Gateway%20and%20providers.md#front-doors), [Errors](../contracts/05.%20Gateway%20and%20providers.md#errors), [Response headers](../contracts/05.%20Gateway%20and%20providers.md#response-headers), [Streaming and limits](../contracts/05.%20Gateway%20and%20providers.md#streaming-and-limits), [Providers](../contracts/05.%20Gateway%20and%20providers.md#providers), [Usage](../contracts/05.%20Gateway%20and%20providers.md#usage), [Data model](../contracts/05.%20Gateway%20and%20providers.md#data-model), [API](../contracts/05.%20Gateway%20and%20providers.md#api), [Configuration](../contracts/05.%20Gateway%20and%20providers.md#configuration), [Security](../contracts/05.%20Gateway%20and%20providers.md#security), [Testing](../contracts/05.%20Gateway%20and%20providers.md#testing), and [Risks and checks at phase start](../contracts/05.%20Gateway%20and%20providers.md#risks-and-checks-at-phase-start). Read also [01 Crate dependencies](../contracts/01.%20Vision%20and%20architecture.md#crate-dependencies) and [01 User deletion](../contracts/01.%20Vision%20and%20architecture.md#user-deletion).

## Carried-over work

Every open `docs/plans/*-deferred.md` and `*-verification*.md` was scanned on 2027-01-01:

- **Pulled in:** None.
- **Not G5:**
  - `i8-deferred` (*"Rollback without a restore"*) waits for the first release.
  - `c2a-deferred` (*"Reach the development stack from a phone"*) waits for a plan needing a real phone.
  - `zitadel-v4-23-2-upgrade-deferred` waits for the next Zitadel image upgrade.
  - Open human verifications (`i4`, `i8`, `c2a`, `zitadel`, `c5`, `c6`, `c7`, `g2`, `g3`) wait on human checks or outside hardware; they do not block G5.

## Checked before planning

Checked on 2027-01-01 at `628a1da`, on Windows (`stage` branch):

- **Zero new external crates needed.** `bytes 1.12`, `futures-core 0.3`, `tracing-subscriber 0.3`, and `wiremock 0.6` are already in both `backend/Cargo.toml` / `backend/Cargo.lock` and `app/rust/Cargo.lock`. Changing dependency edges of `axon-router` or `axon-api` updates `app/rust/Cargo.lock`, so Tasks 3 and 5 refresh and commit it (`cargo metadata --locked --format-version 1 > /dev/null` in `app/rust/`).
- **`axon-http` streaming timeout trap.** `HttpClient::send()` applies `http.request_timeout` (default `30s`) to the entire request, which would kill 60 s first-byte waits and 15 min streams. `HttpClient::send_with_timeouts(req, CallTimeouts::default())` clears `request.timeout_mut()` so `GatewayRouter`'s `first_byte_timeout`, `idle_timeout`, and `total_timeout` govern provider streams cleanly. Dropping `StreamResponse` / `SseStream` / `BodyStream` drops the underlying `reqwest::Response` and cancels the upstream TCP/HTTP stream immediately (verified by `dropping_body_stream_cancels_upstream` in `backend/crates/http/src/stream.rs`).
- **`axum 0.8` SSE support.** `axum` is enabled with default features in `backend/Cargo.toml`, so `axum::response::sse::{Sse, Event, KeepAlive}` is built in; `KeepAlive::new().interval(Duration::from_secs(15)).text("keep-alive")` emits `: keep-alive\n\n` every 15 s while the provider is silent, and outer `SetResponseHeaderLayer::overriding(CACHE_CONTROL, "no-store")` keeps `Cache-Control: no-store`.
- **Exact-count tests & guards to update:**
  - `backend/crates/core/tests/wire.rs`: `known_values_round_trip` checks all `ErrorCode` values (`25` -> `32`).
  - `backend/crates/api/tests/api/openapi.rs`: `OPERATIONS` checks every OpenAPI path/method (`58` -> `60`, adding `post /v1/chat/completions` and `get /v1/models`).
  - `backend/crates/config/tests/load.rs`: `configuration_md_lists_every_setting_and_default` compares `default.toml` values (`33554432` without underscores, `32`) verbatim against `docs/configuration.md`.
  - `app/test/widgets_test.dart`: `error_code_wire_names_match_the_api` asserts Dart `ErrorCode.values` matches `backend/openapi.json`'s `ErrorCode` enum, and `app/lib/ui/widgets/problem_alert.dart` switches exhaustively on `ErrorCode`.
  - `backend/crates/core/tests/constructor_guard.rs`: asserts every workspace member has `[lints]\nworkspace = true`, no own `[lints.*]`, and only `axon-http` depends on `reqwest`. Both new provider crates follow this with zero changes to `RULES`.
- **Provider facts verified against official docs on 2027-01-01:**
  - **Groq** (`https://api.groq.com/openai/v1`): OpenAI-compatible `/chat/completions` and `/models`. Supports `stream_options: { include_usage: true }`. Rate-limit headers: `retry-after`, `x-ratelimit-remaining-requests` (RPD), `x-ratelimit-remaining-tokens` (TPM), `x-ratelimit-reset-requests` and `x-ratelimit-reset-tokens` using compound durations such as `2m59.56s`, `7.66s`, `500ms`. Streaming reasoning arrives in `choices[0].delta.reasoning` (when parsed) or `delta.reasoning_content`; final usage arrives in top-level `usage` or `x_groq.usage`. Context overflow returns `400` (`error.code = "context_length_exceeded"`) or `413` (also used for TPM overflow). Commercial/API terms permit programmatic gateway routing with per-owner keys.
  - **`generic` presets:**
    - `deepseek`: `https://api.deepseek.com/v1` — supports `stream_options: { include_usage: true }`, emits `delta.reasoning_content`, reports cached input tokens in `usage.prompt_tokens_details.cached_tokens` or `usage.prompt_cache_hit_tokens`, concurrency-limited (`429`).
    - `mistral`: `https://api.mistral.ai/v1` — native API supports `stream_options: { include_usage: true }`, rate-limit headers `x-ratelimit-remaining-req-minute` / `x-ratelimit-remaining-tokens-minute` plus `retry-after`.
    - `together`: `https://api.together.xyz/v1` — supports `stream_options: { include_usage: true }`, `429`/`503` + `retry-after`.
    - `fireworks`: `https://api.fireworks.ai/inference/v1` — supports `stream_options: { include_usage: true }`, `429` + `retry-after`.
    - `cerebras`: `https://api.cerebras.ai/v1` — supports `stream_options: { include_usage: true }`, headers `x-ratelimit-remaining-requests-day`, `x-ratelimit-remaining-tokens-minute`, `x-ratelimit-reset-requests-day`, `x-ratelimit-reset-tokens-minute`, `retry-after`.
    - `abacus`: `https://routellm.abacus.ai/v1` — OpenAI-compatible `/chat/completions` and `/models`, supports `stream_options: { include_usage: true }`.
    - `custom`: user-supplied `base_url` (checked by `axon-http`'s `AddressPolicy`) and optional `api_key`. Sends `stream_options: { include_usage: true }` **only** when the client asked for it (`request.include_usage`), because third-party OpenAI-compatible servers can reject unknown `stream_options`.
- **OpenCode & Anthropic `/v1/models` formats verified on 2027-01-01:**
  - OpenCode (`@ai-sdk/openai-compatible`) sends `POST /v1/chat/completions` with `model`, `messages` (including `system`/`developer`, `user` text & `image_url`, `assistant` `tool_calls` & `reasoning_content`, `tool` results), `tools`, `tool_choice`, `stream: true`, `stream_options: { include_usage: true }`, and reads `delta.content`, `delta.reasoning_content`, `delta.tool_calls`, `finish_reason`, and the final `usage` chunk.
  - Anthropic `GET /v1/models` (when request carries `anthropic-version`) returns `{ "data": [{ "type": "model", "id": "...", "display_name": "...", "created_at": "..." }], "first_id": ... | null, "last_id": ... | null, "has_more": false }`.
- **Schema edit note:** `0001_InitialSchema.sql` is edited in place until the first release (`usage_events` table). Existing local `development` databases need `./db.sh drop development` with explicit user consent (recorded in the verification companion).

## Decisions

- **Error code for `RouteError::AnswerTooLarge`.** Contract 05 says *"A non-streamed answer over axon's own 32 MiB bound ends the call without a fallback; G5 gives it its error code"* and lists no separate code beyond `provider_failed` (502). `RouteError::AnswerTooLarge` therefore maps to `502` `ErrorCode::ProviderFailed` with fixed detail `"the provider answer exceeded the size limit"` and `x-should-retry: false` (so SDKs do not retry an oversized answer). Task 7 records this in Contract 05.
- **Format-aware gateway error envelopes in `normalize`.** `backend/crates/api/src/error.rs::normalize` inspects the request path and headers before invoking `next`:
  - `GatewayEnvelope::Anthropic` when path is `/v1/messages` or (`/v1/models` and header `anthropic-version` is present): sets top-level `type` to `"error"`, adds `"error": { "type": <anthropic_type>, "message": <message> }`, and keeps all `Problem` fields (`title`, `status`, `code`, `request_id`, `detail`, `capability`, `resets_at`, `attempts`). For `context_length_exceeded`, `error.type` is `"invalid_request_error"` and `error.message` starts with `"prompt is too long"`.
  - `GatewayEnvelope::OpenAi` for every other `/v1/*` path (including `/v1/chat/completions`, `/v1/responses`, `/v1/models` without `anthropic-version`, and unmatched `/v1/*` 404/405): keeps `type: "urn:axon:problem:<code>"` and all `Problem` fields, and adds `"error": { "message": <detail or title>, "type": <openai_type>, "param": null, "code": <openai_code> }`.
  - `GatewayEnvelope::Standard` for `/api/v1/*`, `/health`, `/ready`, `/docs`, `/api/openapi.json`: unchanged RFC 9457 `Problem` without `error`.
  - Because `normalize` sits outside authentication, rate limiting, and body limits, every pre-handler error (401, 403, 404, 405, 413, 415, 429, 500) on `/v1/*` carries the format's `error` object automatically.
- **`Retry-After` and `x-should-retry` precision.** `ApiError` carries `should_retry: Option<bool>` (emitting `x-should-retry: false` when `Some(false)`). `retry_after_seconds()` emits `Retry-After` on `ErrorCode::NoCapableProvider` **only** when `self.retry_after` is `Some` (never falling back to `UNAVAILABLE_RETRY`), and emits `x-should-retry: false` when `should_retry == Some(false)`. `QuotaExceeded` and `ProviderAuthFailed` always emit `x-should-retry: false`; `QuotaExceeded` also emits `Retry-After` computed from `resets_at`. On the web client, `isTransientProblem` returns `false` for `quota_exceeded` and whenever `x-should-retry` is `"false"`.
- **`provider_rejected` sanitization.** `ApiError::from(RouteError::ProviderRejected { message })` trims control chars (`\r`, `\n`, `\t` -> space), redacts secret tokens (`axk_...`, `sk-...`, `gsk_...`, `Bearer ...`, `key=...`, `api_key=...`, `token=...`), and truncates safely on a UTF-8 char boundary to 512 bytes (appending `"..."` when cut). It populates `detail` (and `error.message`) and is never written to logs.
- **`capability_unsupported` Codex hint.** When `capability == MissingCapability::HostedTool("web_search")`, `detail` is `"The model or provider does not support the hosted tool 'web_search'. In Codex, set web_search = \"disabled\" to turn it off."`.
- **Provider crate isolation & shared test suite.** Per Contract 01 item 9, `axon-provider-generic` and `axon-provider-groq` depend only on `axon-core`, `axon-http`, and `axon-router` — never on each other. Both use `HttpClient::send_with_timeouts(req, CallTimeouts::default())` for streaming `call()` and bounded `send()` + `read_json` for `check_key()` / `list_models()`. `axon-router` adds feature `provider-testkit = ["testkit", "dep:wiremock", "dep:tracing-subscriber"]` (never enabled by `axon-api/testkit` or release builds) hosting the shared compliance suite that `axon-provider-generic`, `axon-provider-groq`, and future G7/G12 providers all run against `wiremock`.
- **Feature gates on `axon-server` and `axon`.** `axon-server` defines `default = []`, `provider-generic = ["dep:axon-provider-generic"]`, and `provider-groq = ["dep:axon-provider-groq"]`. `axon` defines `provider-generic = ["axon-server?/provider-generic"]`, `provider-groq = ["axon-server?/provider-groq"]`, and `server = ["dep:axon-server", "provider-generic", "provider-groq"]`. `axon-server::boot::start` builds its `ProviderRegistry` via `default_registry(&settings.http, &settings.gateway, clock)`, registering whichever `provider-*` features are compiled in.
- **`usage_events` schema, lock order, and async writer.** `usage_events` stores `id`, `occurred_at`, `actor_id` (`REFERENCES users`), `owner_id` (`REFERENCES owners ON DELETE CASCADE`), `front_door`, `requested_model`, `provider_id` (nullable), `model_id` (nullable), `input_tokens`, `output_tokens`, `cached_input_tokens`, `tokens_estimated`, `ttft_ms` (nullable), `total_ms`, `steps_tried`, `outcome` (`succeeded`, `failed`, `canceled`), and `error_code` (nullable) — never prompt or response content. `users::delete` locks `usage_events WHERE actor_id = $1 ORDER BY id FOR UPDATE` and updates `actor_id = TOMBSTONE_USER_ID` (4th in the row lock order after `routes`); `teams::delete` locks `usage_events WHERE owner_id = $1 ORDER BY id FOR UPDATE` after `routes` so concurrent user + team deletion cannot deadlock. `axon-api` writes rows asynchronously via a bounded `mpsc` channel (capacity `4096`) drained by a background task (`UsageWriterHandle`), and `Running::shutdown` awaits `usage_writer.drain()` within `server.shutdown_timeout` after HTTP listeners stop and before `pool.close()`.
- **`GatewayRouter::route_recorded` and `ttft`.** `GatewayRouter::route` keeps its existing signature for G4 tests and delegates to `GatewayRouter::route_recorded(scope, request) -> Result<RouteResult, RouteFailure>` where `RouteFailure { error: RouteError, steps_tried: u32 }`. `RoutedStream` gains `dropped_params: Vec<String>` and `ttft: Duration`; `RoutedResponse` gains `dropped_params: Vec<String>` and `ttft: Option<Duration>`.
- **Output token estimation when provider reports none.** `axon_core::gateway::estimate_response_tokens(&[ContentPart])` sums `estimate_tokens` across text, reasoning, and tool-call names/arguments (for non-streamed calls), and the SSE stream wrapper accumulates emitted text, reasoning, and tool-call argument byte lengths (`bytes.div_ceil(4)`) so both streamed (`include_usage: true` final chunk + `usage_events`) and non-streamed calls report `tokens_estimated = true` when a provider omits usage.
- **Work branch for execution.** Planning stays on `stage`. Before the first code edit (Task 1 Step 1), switch to `feat/g5-first-front-door` from `stage`.

## Global Constraints

- Tests are scoped to what each task touches; full workspace, web, Flutter, bridge, and Docker/script checks run in Task 7. Every Rust task runs `cargo fmt --check` and `cargo clippy --workspace --all-targets --all-features -- -D warnings` before its commit.
- No paused tokio time (`start_paused`, `tokio::time::pause`) in any test that reaches PostgreSQL. Use short real durations and `FakeProvider` gates or wiremock delays instead; paused time is for pure in-memory unit tests only.
- US English everywhere, including identifiers, wire values, docs, and UI copy. Conventional Commits.
- Every code edit goes on work branch `feat/g5-first-front-door`; never commit code directly on `stage` or `main`, and never push without user approval.
- Rust: `unsafe_code = "forbid"`; no `unwrap`, `expect`, or `panic!` outside tests; no blocking calls on tokio runtime threads; library crates (`axon-core`, `axon-config`, `axon-data`, `axon-router`, `axon-provider-generic`, `axon-provider-groq`, `axon-api`) use `thiserror`, never `anyhow`; scoped `#[expect(..., reason = "...")]`, never `#[allow]`; never widen `constructor_guard.rs` `RULES`; `testkit` / `provider-testkit` never enter `axon --no-default-features --features server` or `--features cli`.
- Zero new external crates in `backend/Cargo.lock` or `app/rust/Cargo.lock`. Any task editing `axon-router/Cargo.toml` or `axon-api/Cargo.toml` refreshes and commits `app/rust/Cargo.lock` (checked with `cargo metadata --locked --format-version 1 > /dev/null` in `app/rust/`).
- Defaults of settings live in `backend/config/default.toml` and nowhere in code.
- Generated files (`backend/openapi.json`, `backend/.sqlx/`, `web/src/api/schema.d.ts`, `app/lib/bridge/`, `app/rust/src/frb_generated.rs`, `app/lib/l10n/generated/`) are regenerated by their tools, never edited by hand.
- Secret hygiene: every `#[instrument]` uses `skip_all`; provider keys, hints, prompts, answers, tool arguments, and raw `ProviderError::Rejected` messages never reach logs, `Debug` output, or `usage_events`.
- Never run `db drop` or `compose down --volumes` without explicit user consent.

## Review Focus

| Condition | Expected result | Test |
| --- | --- | --- |
| A request to `/v1/chat/completions` or `/v1/models` fails *before* the handler runs (missing/invalid bearer or `x-api-key`, body exceeding `gateway.max_body_bytes`, rate limit hit, or `X-Axon-Owner` sent with a gateway token) | The response carries both RFC 9457 `Problem` fields and the format-native `error` object (OpenAI `{message, type, param, code}` or Anthropic `type: "error"` + `{type, message}` when `anthropic-version` is set on `/v1/models`), with `x-request-id` and CORS headers | Task 5, `gateway_pre_handler_errors_carry_format_envelopes` |
| A streaming `/v1/chat/completions` client disconnects mid-stream (drops the response body), or the provider is silent for longer than the keep-alive interval, or fails after the first content chunk | Disconnecting immediately drops the upstream `ProviderStream`, releases the user's `ConcurrencyTracker` slot, and records one `usage_events` row with `outcome = 'canceled'`; silence emits `: keep-alive` comments; post-first-chunk failure emits an OpenAI error SSE event, ends without `[DONE]`, and records `outcome = 'failed'` | Task 6, `stream_disconnect_cancels_upstream_releases_slot_and_records_canceled`, `stream_emits_keep_alive_during_silence`, `stream_post_first_chunk_error_emits_error_event_without_done` |
| A `/v1/chat/completions` caller omits `stream_options.include_usage` vs sets `include_usage: true` against a provider that reports no usage (and against `custom` vs a preset) | `custom` forwards `stream_options` only when the client asked for it; presets always ask for metering; `/v1/chat/completions` emits the final `usage` chunk only when the client asked for it, using axon's estimate when the provider reported none, and `usage_events` always records `tokens_estimated = true` | Task 3, `custom_sends_stream_options_only_when_requested_while_presets_always_do`; Task 6, `streaming_usage_chunk_respects_include_usage_and_estimates_missing_usage` |
| A user who made personal and team `/v1/chat/completions` calls is deleted, concurrently with team deletion | Personal `usage_events` cascade with the user's owner; team `usage_events` stay with `actor_id = TOMBSTONE_USER_ID`; lock ordering (`team_invites` -> `provider_credentials` -> `routes` -> `usage_events` in id order) prevents deadlocks | Task 2, `deleting_user_cascades_personal_usage_and_tombstones_team_usage`, `team_and_user_deletions_lock_usage_events_in_order` |
| A provider returns `400` or `413` with a context-length error, or returns a `400` error message containing a leaked API key (`gsk_...` / `sk-...`) or multi-kilobyte payload | Context length maps to `400 context_length_exceeded` (never falling back on an alias; Anthropic envelope starts `error.message` with `"prompt is too long"`); rejected messages are truncated to 512 bytes, redacted of secrets, never logged, and never trigger alias fallback | Task 4, `groq_maps_400_and_413_context_and_rate_limits`; Task 5, `provider_rejected_redacts_secrets_and_truncates` |
| A non-streaming provider returns an answer larger than 32 MiB (`RouteError::AnswerTooLarge`) or an alias hits a shared missing `web_search` hosted tool | `AnswerTooLarge` ends without fallback and answers `502 provider_failed` with `x-should-retry: false`; `web_search` answers `422 capability_unsupported` with `capability: "web_search"` and a `detail` naming `web_search = "disabled"` | Task 5, `route_error_mapping_covers_answer_too_large_and_web_search_hint` |
| A team gateway token or `X-Axon-Owner` calls `GET /v1/models` or `POST /v1/chat/completions` while the user also has personal keys and routes | `GET /v1/models` and `/v1/chat/completions` expose and use strictly the resolved owner's aliases and usable providers; personal keys never appear in a team call and vice versa | Task 5, `gateway_models_isolates_owners_and_supports_openai_and_anthropic`; Task 6, `chat_completions_enforces_owner_isolation_and_fallback_headers` |

## File Structure

| File | Responsibility |
| --- | --- |
| `backend/Cargo.toml` | Adds `crates/providers/generic` and `crates/providers/groq` workspace members and `[workspace.dependencies]` entries |
| `backend/crates/core/src/{gateway/mod.rs,gateway/capabilities.rs,wire/enums.rs,wire/problem.rs,wire/mod.rs}`, `tests/wire.rs` | 7 new gateway `ErrorCode`s, `ProblemAttempt`, structured `Problem` fields (`capability`, `resets_at`, `attempts`), `WireFormat::as_str`, `estimate_response_tokens` |
| `backend/crates/config/src/{settings,validate}.rs`, `backend/config/default.toml`, `tests/{load,validate}.rs`, `docs/configuration.md` | `gateway.max_body_bytes` (32 MiB) and `gateway.max_concurrent_calls` (32) settings, validation, and docs |
| `backend/crates/data/migrations/0001_InitialSchema.sql`, `src/{lib,usage_events,users,teams}.rs`, `tests/repos/{main,schema,usage_events,users,teams}.rs`, `backend/.sqlx/**` | `usage_events` table, `UsageOutcome`, `insert`/`list_for_owner`, user-deletion tombstoning, team-deletion lock order, and regenerated SQLx cache |
| `backend/crates/router/Cargo.toml`, `src/{lib,provider,fake,models,routing,provider_testkit}.rs`, `tests/{routes_and_models,routing}.rs` | `dropped_params` & `ttft` propagation, `GatewayRouter::route_recorded`, `ModelCatalog::list_for_gateway`, and shared `provider-testkit` compliance suite |
| `backend/crates/providers/generic/{Cargo.toml,src/{lib,presets,wire,rate_limit}.rs,tests/suite.rs}` | `axon-provider-generic`: `deepseek`, `mistral`, `together`, `fireworks`, `cerebras`, `abacus`, `custom` providers + compliance tests |
| `backend/crates/providers/groq/{Cargo.toml,src/{lib,wire,rate_limit}.rs,tests/suite.rs}` | `axon-provider-groq`: Groq native OpenAI-compatible provider (compound reset durations, `delta.reasoning`, `x_groq.usage`, `413` mapping, `context_window`) + compliance tests |
| `backend/crates/api/{Cargo.toml,src/{lib,error,state,openapi,usage,testkit,layers/{mod,concurrency},routes/{mod,gateway/{mod,models,chat_completions}}}.rs}`, `tests/{fixtures/opencode/*.json,api/{main,layers,openapi,gateway_errors,gateway_models,chat_completions}.rs}` | Gateway error envelopes, `ConcurrencyTracker`, `UsageRecorder`/`UsageWriterHandle`, CORS updates, `GET /v1/models`, `POST /v1/chat/completions`, OpenCode fixtures, golden stream tests, OpenAPI updates |
| `backend/crates/server/{Cargo.toml,src/boot.rs}`, `backend/crates/axon/Cargo.toml`, `backend/crates/server/tests/server/serve.rs` | `provider-generic`/`provider-groq` feature gates, `default_registry`, shutdown usage drain, and end-to-end server tests |
| `backend/openapi.json`, `web/src/{api/{schema.d.ts,problem.ts,query-client.test.ts},i18n/locales/en-US.json}`, `app/{rust/{Cargo.lock,src/{api/types.rs,frb_generated.rs}},lib/{bridge/**,ui/widgets/problem_alert.dart,l10n/{app_en.arb,generated/**}}}` | Synced OpenAPI, TypeScript types, web retry policy & translations, Flutter bridge mirror, `ProblemAlert`, l10n, and lockfile |
| `docker/shared/nginx/app.conf`, `docs/{deployment,security,contracts/05. Gateway and providers}.md`, `AGENTS.md`, `README.md`, `CONTEXT.md`, `docs/plans/2027-01-01-g5-first-front-door-verification.md` | Nginx `/v1/` body limit & read timeout, proxy & security docs, contract updates, and G5 human verification companion |

---

### Task 1: Gateway `ErrorCode`s, `Problem` structured fields, gateway limit settings, and client sync (`axon-core`, `axon-config`, `axon-api`, `web/`, `app/`)

**Files:**
- Modify: `backend/crates/core/src/gateway/mod.rs`, `backend/crates/core/src/gateway/capabilities.rs`
- Modify: `backend/crates/core/src/wire/enums.rs`, `backend/crates/core/src/wire/problem.rs`, `backend/crates/core/src/wire/mod.rs`
- Modify: `backend/crates/config/src/settings.rs`, `backend/crates/config/src/validate.rs`, `backend/config/default.toml`, `docs/configuration.md`
- Modify: `backend/crates/api/src/error.rs` (update `ApiError` to `Cow<'static, str>` detail, structured fields, `should_retry`, and `describe` arms for the 7 new `ErrorCode`s so `--workspace` compiles cleanly at this commit)
- Modify: `web/src/api/problem.ts`, `web/src/api/query-client.test.ts`, `web/src/i18n/locales/en-US.json`
- Modify: `app/rust/src/api/types.rs`, `app/lib/ui/widgets/problem_alert.dart`, `app/lib/l10n/app_en.arb`
- Regenerate: `backend/openapi.json`, `web/src/api/schema.d.ts`, `app/rust/src/frb_generated.rs`, `app/lib/bridge/**`, `app/lib/l10n/generated/**`
- Test: `backend/crates/core/tests/wire.rs`, `backend/crates/config/tests/{load,validate}.rs`, `backend/crates/api/src/error.rs`, `web/src/api/query-client.test.ts`, `app/test/widgets_test.dart`

**Interfaces:**
- Produces:
  - `axon_core::gateway::WireFormat::as_str(self) -> &'static str` (`"openai_chat"`, `"openai_responses"`, `"anthropic_messages"`)
  - `axon_core::gateway::estimate_response_tokens(parts: &[ContentPart]) -> u64`
  - `axon_core::wire::ErrorCode::{UnsupportedParameter, ContextLengthExceeded, ProviderRejected, ModelNotFound, CapabilityUnsupported, QuotaExceeded, NoCapableProvider}`
  - `axon_core::wire::{Problem, ProblemAttempt}` where `Problem` adds optional `capability: Option<String>`, `resets_at: Option<OffsetDateTime>` (RFC 3339), `attempts: Option<Vec<ProblemAttempt>>`
  - `axon_config::GatewaySettings::{max_body_bytes: usize, max_concurrent_calls: NonZeroU32}`
  - `axon_api::ApiError::{with_detail(impl Into<Cow<'static, str>>), with_capability(String), with_resets_at(OffsetDateTime), with_attempts(Vec<ProblemAttempt>), with_should_retry(bool)}`

- [ ] **Step 1: Switch to work branch**

Check `git status` and create work branch `feat/g5-first-front-door` from `stage`:
```bash
git switch -c feat/g5-first-front-door
```

- [ ] **Step 2: Write failing tests for the new `ErrorCode`s, `Problem` structured fields, `estimate_response_tokens`, and config limits**

In `backend/crates/core/tests/wire.rs`:
- Add the 7 new `ErrorCode` variants to `known_values_round_trip` and assert their exact `snake_case` spellings (`"unsupported_parameter"`, `"context_length_exceeded"`, `"provider_rejected"`, `"model_not_found"`, `"capability_unsupported"`, `"quota_exceeded"`, `"no_capable_provider"`).
- Add `problem_structured_gateway_fields_round_trip_and_omit_when_none` asserting a `Problem` with `capability`, `resets_at` (RFC 3339 UTC), and `attempts: Some(vec![ProblemAttempt { provider_id, model_id, tried, reason }])` round-trips through JSON, and when `None` those keys are absent from serialized JSON.

In `backend/crates/core/tests/gateway_capabilities.rs`:
- Add `estimate_response_tokens_counts_text_reasoning_and_tool_calls` verifying `estimate_response_tokens` counts text, reasoning text, and tool call names/arguments/inputs without panicking on empty parts.

In `backend/crates/config/tests/load.rs` and `backend/crates/config/tests/validate.rs`:
- Extend `gateway_and_worker_defaults` to assert `settings.gateway.max_body_bytes == 33_554_432` and `settings.gateway.max_concurrent_calls.get() == 32`.
- Add validation test asserting `AXON__GATEWAY__MAX_BODY_BYTES=0` and `AXON__GATEWAY__MAX_CONCURRENT_CALLS=0` fail config loading naming the exact key.

Run: `cargo test -p axon-core --test wire --test gateway_capabilities && cargo test -p axon-config`
Expected: FAIL to compile (`ErrorCode::UnsupportedParameter` / `ProblemAttempt` / `max_body_bytes` not found).

- [ ] **Step 3: Implement `axon-core` and `axon-config` additions + `docs/configuration.md`**

- `backend/crates/core/src/gateway/mod.rs`: add `WireFormat::as_str(self) -> &'static str` returning `"openai_chat"`, `"openai_responses"`, `"anthropic_messages"`.
- `backend/crates/core/src/gateway/capabilities.rs`: add `estimate_response_tokens(parts: &[ContentPart]) -> u64` summing `estimate_tokens` over `Text`, `Reasoning.text`, and `ToolCall` (`name` + `arguments`/`input`), re-exported from `gateway/mod.rs`.
- `backend/crates/core/src/wire/enums.rs`: add the 7 `ErrorCode` variants (`UnsupportedParameter`, `ContextLengthExceeded`, `ProviderRejected`, `ModelNotFound`, `CapabilityUnsupported`, `QuotaExceeded`, `NoCapableProvider`).
- `backend/crates/core/src/wire/problem.rs` and `wire/mod.rs`: define and export `ProblemAttempt { pub provider_id: String, pub model_id: String, pub tried: bool, pub reason: String }` (`utoipa::ToSchema`), and add `capability: Option<String>`, `resets_at: Option<OffsetDateTime>` (`with = "time::serde::rfc3339::option"`), and `attempts: Option<Vec<ProblemAttempt>>` (all `#[serde(default, skip_serializing_if = "Option::is_none")]`) to `Problem`.
- `backend/crates/config/src/settings.rs`: add `pub max_body_bytes: usize` and `pub max_concurrent_calls: NonZeroU32` to `GatewaySettings`.
- `backend/crates/config/src/validate.rs`: reject `gateway.max_body_bytes == 0` with `"must be greater than 0"`.
- `backend/config/default.toml`: add `max_body_bytes = 33554432` and `max_concurrent_calls = 32` under `[gateway]`.
- `docs/configuration.md`: add rows for `gateway.max_body_bytes` (`AXON__GATEWAY__MAX_BODY_BYTES`, default `33554432`) and `gateway.max_concurrent_calls` (`AXON__GATEWAY__MAX_CONCURRENT_CALLS`, default `32`).

- [ ] **Step 4: Update `axon-api` `ApiError` and sync `web/` and `app/`**

- `backend/crates/api/src/error.rs`:
  - Change `detail` to `Option<Cow<'static, str>>`; add `capability: Option<String>`, `resets_at: Option<OffsetDateTime>`, `attempts: Option<Vec<ProblemAttempt>>`, and `should_retry: Option<bool>`.
  - Add `with_capability`, `with_resets_at`, `with_attempts`, `with_should_retry` builders and update `with_detail` to take `impl Into<Cow<'static, str>>`.
  - Add `describe` arms for all 7 new codes:
    - `UnsupportedParameter` -> `(400, "Unsupported parameter")`
    - `ContextLengthExceeded` -> `(400, "Context length exceeded")`
    - `ProviderRejected` -> `(400, "Provider rejected the request")`
    - `ModelNotFound` -> `(404, "Model not found")`
    - `CapabilityUnsupported` -> `(422, "Capability unsupported")`
    - `QuotaExceeded` -> `(429, "Quota exceeded")`
    - `NoCapableProvider` -> `(503, "No capable provider")`
  - Update `retry_after_seconds`: on `ErrorCode::NoCapableProvider`, return `None` when `self.retry_after` is `None` (never defaulting to `UNAVAILABLE_RETRY`); on `QuotaExceeded` and `RateLimited`, keep default 1 s ceiling when `self.retry_after` is `Some` or `None`.
  - Emit `x-should-retry: false` whenever `self.should_retry == Some(false)` or `matches!(self.code, ErrorCode::ProviderAuthFailed | ErrorCode::QuotaExceeded)`.
  - Add unit tests in `error.rs` verifying `NoCapableProvider` without `retry_after` omits `Retry-After` and sends `x-should-retry: false`, while `NoCapableProvider` with `retry_after` sends `Retry-After` and omits `x-should-retry: false`, and `QuotaExceeded` sends both `Retry-After` and `x-should-retry: false`.
- `web/src/api/problem.ts` & `web/src/api/query-client.test.ts`:
  - Parse `x-should-retry` header (`shouldRetry: boolean | null` on `ApiProblemError`), and make `isTransientProblem` return `false` when `problem.shouldRetry === false` or `problem.code === "quota_exceeded"` or `problem.code === "provider_auth_failed"`. Add unit test cases in `query-client.test.ts`.
- `web/src/i18n/locales/en-US.json`, `app/rust/src/api/types.rs`, `app/lib/ui/widgets/problem_alert.dart`, `app/lib/l10n/app_en.arb`:
  - Mirror all 7 new `ErrorCode` variants and add clear US English error messages.
- Regenerate contracts and bindings:
  ```bash
  cd backend && cargo xtask openapi && cargo xtask bridge
  cd ../app && flutter gen-l10n --suppress-analytics
  ```

- [ ] **Step 5: Run scoped tests and checks, then commit**

Run:
```bash
cd backend
cargo test -p axon-core --all-features
cargo test -p axon-config
cargo test -p axon-api --lib error::tests
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cd ../web && pnpm exec vitest run src/api/query-client.test.ts && pnpm run typecheck
cd ../app && flutter analyze --suppress-analytics && flutter test test/widgets_test.dart --suppress-analytics
```
Expected: All PASS.

Commit:
```bash
git add backend/ web/ app/ docs/configuration.md
git commit -m "feat(core,config,api): add gateway error codes, problem fields, and limits"
```

---

### Task 2: `usage_events` table, repository, deletion tombstoning, and router plumbing (`axon-data`, `axon-router`)

**Files:**
- Modify: `backend/crates/data/migrations/0001_InitialSchema.sql`
- Create: `backend/crates/data/src/usage_events.rs`
- Modify: `backend/crates/data/src/lib.rs`, `backend/crates/data/src/users.rs`, `backend/crates/data/src/teams.rs`
- Create: `backend/crates/data/tests/repos/usage_events.rs`
- Modify: `backend/crates/data/tests/repos/{main,schema,users,teams}.rs`
- Regenerate: `backend/.sqlx/**`
- Modify: `backend/crates/router/src/{provider,fake,routing,models,lib}.rs`
- Modify: `backend/crates/router/tests/{routes_and_models,routing}.rs`

**Interfaces:**
- Consumes: `axon_core::UsageEventId`, `axon_core::gateway::WireFormat::as_str` (Task 1)
- Produces:
  - `axon_data::usage_events::{UsageOutcome, NewUsageEvent, UsageEventRow, insert, list_for_owner}`
  - `axon_router::ProviderCall::dropped_params: Vec<String>`
  - `axon_router::RoutedStream::{dropped_params: Vec<String>, ttft: Duration}`
  - `axon_router::RoutedResponse::{dropped_params: Vec<String>, ttft: Option<Duration>}`
  - `axon_router::RouteFailure { pub error: RouteError, pub steps_tried: u32 }`
  - `axon_router::GatewayRouter::route_recorded(&self, scope: OwnerScope, request: &GatewayRequest) -> Result<RouteResult, RouteFailure>`
  - `axon_router::ModelCatalog::list_for_gateway(&self, scope: OwnerScope, routes: &Routes) -> Result<Vec<GatewayModelEntry>, RouterError>` (returns owner's aliases + concrete `provider/model` entries for the owner's usable providers, including cached/best-effort `custom` default key models)

- [ ] **Step 1: Add `usage_events` to `0001_InitialSchema.sql` and write failing `axon-data` tests**

In `backend/crates/data/migrations/0001_InitialSchema.sql`, add `usage_events` right before `audit_log`:
```sql
CREATE TABLE usage_events (
    id uuid PRIMARY KEY,
    occurred_at timestamptz NOT NULL DEFAULT now(),
    actor_id uuid NOT NULL REFERENCES users,
    owner_id uuid NOT NULL REFERENCES owners ON DELETE CASCADE,
    front_door text NOT NULL CHECK (front_door IN (
        'openai_chat',
        'openai_responses',
        'anthropic_messages'
    )),
    requested_model text NOT NULL CHECK (char_length(requested_model) BETWEEN 1 AND 200),
    provider_id text CHECK (provider_id <> ''),
    model_id text CHECK (char_length(model_id) BETWEEN 1 AND 200),
    input_tokens bigint NOT NULL DEFAULT 0 CHECK (input_tokens >= 0),
    output_tokens bigint NOT NULL DEFAULT 0 CHECK (output_tokens >= 0),
    cached_input_tokens bigint NOT NULL DEFAULT 0 CHECK (cached_input_tokens >= 0),
    tokens_estimated boolean NOT NULL DEFAULT false,
    ttft_ms integer CHECK (ttft_ms >= 0),
    total_ms integer NOT NULL CHECK (total_ms >= 0),
    steps_tried integer NOT NULL DEFAULT 0 CHECK (steps_tried >= 0),
    outcome text NOT NULL CHECK (outcome IN ('succeeded', 'failed', 'canceled')),
    error_code text CHECK (error_code <> '')
);
CREATE INDEX ON usage_events (owner_id, occurred_at);
CREATE INDEX ON usage_events (occurred_at);
CREATE INDEX ON usage_events (actor_id);
```

In `backend/crates/data/tests/repos/usage_events.rs` (and `main.rs`, `schema.rs`, `users.rs`, `teams.rs`):
- Add `usage_events` to `schema.rs` table list.
- Add `insert_and_list_usage_events_for_owner` verifying all fields round-trip (succeeded with tokens + `ttft_ms`, failed with `provider_id: None`, `model_id: None`, `ttft_ms: None`, `error_code: Some(...)`, canceled with `tokens_estimated: true`) and owner filtering isolates personal vs team rows.
- Add `deleting_user_cascades_personal_usage_and_tombstones_team_usage` (Review Focus) verifying personal `usage_events` are deleted and team `usage_events` remain with `actor_id == TOMBSTONE_USER_ID`.
- Add `team_and_user_deletions_lock_usage_events_in_order` (Review Focus) verifying concurrent `teams::delete` and `users::delete` for a former member who has team `usage_events` complete without deadlock.

Run: `./db.sh test -p axon-data --test repos`
Expected: FAIL (`usage_events` module not found).

- [ ] **Step 2: Implement `axon_data::usage_events`, update `users::delete` and `teams::delete`, and run `./db.sh prepare`**

- Create `backend/crates/data/src/usage_events.rs` with `UsageOutcome::{Succeeded, Failed, Canceled}` (`as_str`/`FromStr`), `NewUsageEvent`, `UsageEventRow`, `insert(conn, &NewUsageEvent) -> Result<UsageEventRow, DataError>`, and `list_for_owner(conn, OwnerId, limit: i64) -> Result<Vec<UsageEventRow>, DataError>` (ordered `occurred_at DESC, id DESC`).
- In `backend/crates/data/src/users.rs::delete`, after re-pointing `routes`:
  - `SELECT id FROM usage_events WHERE actor_id = $1 ORDER BY id FOR UPDATE`
  - `UPDATE usage_events SET actor_id = $2 WHERE actor_id = $1` (to `TOMBSTONE_USER_ID`).
- In `backend/crates/data/src/teams.rs::delete`, after locking `routes`:
  - `SELECT id FROM usage_events WHERE owner_id = $1 ORDER BY id FOR UPDATE`.
- Update the lock-order doc comment in `backend/crates/data/src/lib.rs` (`team_invites` -> `provider_credentials` -> `routes` -> `usage_events`) and export `pub mod usage_events;`.
- Run `./db.sh prepare` and `./db.sh test -p axon-data --test repos`.
Expected: PASS.

- [ ] **Step 3: Write failing tests for `dropped_params`, `ttft`, `route_recorded`, and `ModelCatalog::list_for_gateway`**

- In `backend/crates/router/tests/routing.rs`:
  - Add `route_recorded_propagates_dropped_params_ttft_and_steps_tried`:
    - Verifies `RoutedStream` and `RoutedResponse` return sorted deduplicated `dropped_params` from `ProviderCall` and non-zero/recorded `ttft`.
    - Verifies `route_recorded` returns `RouteFailure { steps_tried: 0, .. }` when skipped before any call, and `steps_tried: 2` when an alias tries two failing steps before timing out or returning `NoCapableProvider`.
- In `backend/crates/router/tests/routes_and_models.rs`:
  - Add `list_for_gateway_returns_owner_aliases_and_usable_provider_models`:
    - Verifies personal vs team isolation, saved routes + usable built-in aliases (omitting built-in aliases with 0 usable steps), enabled providers with keys (or keyless) listed as `provider/model`, and disabled or keyless-unowned providers excluded.

Run: `./db.sh test -p axon-router`
Expected: FAIL to compile (`dropped_params` / `route_recorded` / `list_for_gateway` not found).

- [ ] **Step 4: Implement `axon-router` plumbing**

- `backend/crates/router/src/provider.rs`: add `pub dropped_params: Vec<String>` to `ProviderCall`.
- `backend/crates/router/src/fake.rs`: add `dropped_params: Vec<String>` to `CallOutcome::Stream` (default empty in `CallOutcome::events` / `hang`, plus `CallOutcome::with_dropped_params`).
- `backend/crates/router/src/routing.rs`:
  - Add `pub dropped_params: Vec<String>` and `pub ttft: Duration` to `RoutedStream`; add `pub dropped_params: Vec<String>` and `pub ttft: Option<Duration>` to `RoutedResponse`.
  - Capture `first_content_at: Option<Instant>` inside `collect_response` on the first content event so non-streamed calls compute `ttft = first_content_at.map(|at| at.saturating_duration_since(start))`.
  - Deduplicate and sort `dropped_params` before returning `RoutedStream` / `RoutedResponse`.
  - Add `pub struct RouteFailure { pub error: RouteError, pub steps_tried: u32 }` and `pub async fn route_recorded(&self, scope: OwnerScope, request: &GatewayRequest) -> Result<RouteResult, RouteFailure>`, tracking every tried step (incremented whenever `attempt_step` invokes `provider.call`), and make `route` delegate to `route_recorded`.
- `backend/crates/router/src/models.rs`:
  - Add `GatewayModelEntry { pub id: String, pub display_name: Option<String>, pub owned_by: String, pub is_alias: bool }`.
  - Add `ModelCatalog::list_for_gateway(&self, scope: OwnerScope, routes: &Routes) -> Result<Vec<GatewayModelEntry>, RouterError>`:
    1. Calls `routes.list(scope)`: includes every saved route (`!route.built_in`) and every built-in alias with `!route.steps.is_empty()`, with `owned_by: "axon"`, `is_alias: true`.
    2. Loads enabled providers and `keys.providers_with_keys(scope)`. A provider is usable for `scope` when registered, enabled, `!personal_only || scope.is_personal()`, and (`key_fields.is_empty()` or in `owner_providers`).
    3. Includes catalog models (`list_catalog`) whose `provider_id` is usable, formatted `"{provider_id}/{model_id}"` with `owned_by: provider_id`, `is_alias: false`.
    4. If `"custom"` is usable, looks up the owner's default `"custom"` key (`keys.get_default(scope, "custom")`): if present and not `AuthFailed`, fetches `list_for_key` best-effort (ignoring provider errors so an unreachable custom host never fails `/v1/models`) and adds `"custom/{model_id}"` entries.
    5. Returns aliases sorted by `id` first, then concrete models sorted by `id` (deduplicated).
- Re-export `RouteFailure` and `GatewayModelEntry` from `backend/crates/router/src/lib.rs`.

- [ ] **Step 5: Run tests, lint, and commit**

Run:
```bash
./db.sh test -p axon-data --test repos
./db.sh test -p axon-router
cd backend && cargo fmt --check && cargo clippy --workspace --all-targets --all-features -- -D warnings
```
Expected: All PASS.

Commit:
```bash
git add backend/
git commit -m "feat(data,router): add usage_events repo, tombstoning, and gateway router metadata"
```

---

### Task 3: Shared provider compliance suite (`axon-router`) and `axon-provider-generic`

**Files:**
- Modify: `backend/Cargo.toml`, `backend/crates/router/Cargo.toml`, `backend/crates/router/src/lib.rs`, `app/rust/Cargo.lock`
- Create: `backend/crates/router/src/provider_testkit.rs`
- Create: `backend/crates/providers/generic/Cargo.toml`
- Create: `backend/crates/providers/generic/src/{lib,presets,wire,rate_limit}.rs`
- Create: `backend/crates/providers/generic/tests/suite.rs`

**Interfaces:**
- Consumes: `axon_core::gateway::*`, `axon_http::{HttpClient, CallTimeouts, StreamResponse, SseStream, DEFAULT_MAX_SSE_EVENT_BYTES, retry_after}`, `axon_router::{Provider, ProviderDescriptor, ProviderCall, ProviderError, ProviderModel, ProviderStream, RateLimitWindow, OpenedCredential}`
- Produces:
  - `axon_router::provider_testkit::{ProviderSuiteAdapter, run_provider_suite}` (behind feature `provider-testkit`)
  - `axon_provider_generic::{GenericPreset, GenericProvider, register_all}`
    - `register_all(registry: &mut ProviderRegistry, http: HttpClient, clock: Arc<dyn Clock>) -> Result<(), RegistryError>` registers all 7 providers: `deepseek`, `mistral`, `together`, `fireworks`, `cerebras`, `abacus`, `custom`.
    - `GenericProvider::with_base_url(preset: GenericPreset, base_url: Url, http: HttpClient, clock: Arc<dyn Clock>) -> Self` (for wiremock tests).

- [ ] **Step 1: Add `provider-testkit` feature to `axon-router` and create `provider_testkit.rs`**

In `backend/crates/router/Cargo.toml`:
```toml
[features]
testkit = []
provider-testkit = ["testkit", "dep:wiremock", "dep:tracing-subscriber"]

[dependencies]
tracing-subscriber = { workspace = true, optional = true, features = ["fmt"] }
wiremock = { workspace = true, optional = true }
```
Create `backend/crates/router/src/provider_testkit.rs` defining `trait ProviderSuiteAdapter` (each provider test supplies wiremock response fixtures for: text stream, multimodal image stream, function tool call, parallel tool calls, `401`/`403` auth failure, `429` rate limit with `Retry-After` and rate-limit headers, `500`/`502`/`503` transient, `404` model not found, `400` context length exceeded, `400` rejected with secret sentinel, `check_key` OK & 401, `list_models` OK & 401, plus a raw TCP slow-stream cancel scenario) and `pub async fn run_provider_suite(adapter: &impl ProviderSuiteAdapter)` that runs all 9 compliance checks including a `tracing-subscriber` writer asserting the provider API key sentinel NEVER appears in any log line, `ProviderError` `Display`/`Debug`, or `StreamEvent` `Debug`.

- [ ] **Step 2: Scaffold `axon-provider-generic` and write failing tests**

- Add `"crates/providers/generic"` to `[workspace] members` and `axon-provider-generic = { path = "crates/providers/generic" }` to `[workspace.dependencies]` in `backend/Cargo.toml`.
- Create `backend/crates/providers/generic/Cargo.toml` inheriting `[lints]\nworkspace = true`, depending ONLY on `axon-core`, `axon-http`, `axon-router`, `futures-core`, `secrecy`, `serde`, `serde_json`, `time`, `tokio`, `tracing`, `url` (and `axon-http = { workspace = true, features = ["testkit"] }`, `axon-router = { workspace = true, features = ["provider-testkit"] }`, `wiremock`, `proptest` in `[dev-dependencies]`).
- Create `backend/crates/providers/generic/tests/suite.rs` with:
  - `deepseek_passes_shared_provider_suite` and `custom_passes_shared_provider_suite` calling `run_provider_suite`.
  - `custom_sends_stream_options_only_when_requested_while_presets_always_do` (Review Focus): verifies `deepseek`/`mistral`/`together`/`fireworks`/`cerebras`/`abacus` always send `stream_options: { include_usage: true }` even when `request.include_usage == false`, while `custom` omits `stream_options` when `request.include_usage == false` and includes it when `true`.
  - `dropped_params_and_extra_fields_passthrough`: verifies `top_k` is omitted and listed in `dropped_params`; unknown `extra_fields` pass through into the JSON body when `source_format == Some(WireFormat::OpenAiChat)` (never overwriting `model`/`messages`/`stream`/`stream_options`) and are omitted + listed by key name in `dropped_params` when `source_format == Some(WireFormat::AnthropicMessages)`.
  - `custom_keyless_omits_authorization_and_refuses_blocked_private_host`: verifies keyless `custom` sends no `Authorization` header, and a `custom` base URL blocked by `AddressPolicy` fails with `ProviderError::Rejected` without leaking the internal IP.
  - `rate_limit_header_parsing_handles_standard_mistral_and_cerebras_headers`: unit tests for `x-ratelimit-remaining-requests`, `x-ratelimit-remaining-req-minute`, `x-ratelimit-remaining-requests-day`, `x-ratelimit-remaining-tokens`, `x-ratelimit-remaining-tokens-minute`, compound durations (`2m30s`, `500ms`), numeric seconds, and RFC 3339 timestamps.
  - `non_streaming_json_fallback_for_custom_endpoint`: verifies a `custom` endpoint answering `200 application/json` with a `chat.completion` object still yields normalized `Start`, `TextDelta`, `ToolCallStart`/`ToolCallDelta`, `Usage`, and `Finish` events.

Run: `cargo test -p axon-provider-generic`
Expected: FAIL to compile (module stubs missing).

- [ ] **Step 3: Implement `axon-provider-generic`**

- `presets.rs`: define `GenericPreset` (`DeepSeek`, `Mistral`, `Together`, `Fireworks`, `Cerebras`, `Abacus`, `Custom`) with exact id, display name, base URL (`None` for `Custom`), `always_include_usage: bool` (`true` for the 6 presets, `false` for `Custom`), `remote_media: bool` (`false` for `DeepSeek`/`Cerebras`, `true` for the rest), `supports_reasoning_effort: bool`, and `key_fields` (`api_key` required secret for presets; `base_url` required URL with `recheck_on_change: true, require_secret_on_change: true` + `api_key` optional secret for `Custom`).
- `wire.rs`:
  - `build_chat_request(request: &GatewayRequest, model: &str, preset: &PresetConfig) -> (serde_json::Value, Vec<String> /* dropped_params */)`:
    - Serializes leading `instructions` as `role: "system"`, `messages` (including mid-conversation `System`, `User` text/images/documents, `Assistant` text/`reasoning_content`/`tool_calls`, and one `role: "tool"` message per `ToolResultPart`), function `tools`, `tool_choice`, `parallel_tool_calls`, `response_format`, `sampling` (`temperature`, `top_p`, `frequency_penalty`, `presence_penalty`, `stop`, `seed`; omits `top_k` and pushes `"top_k"` to `dropped_params`), `max_tokens` (`max_output_tokens`), `reasoning_effort` (or pushes `"reasoning_effort"`/`"reasoning_budget_tokens"` to `dropped_params`), `stream: true`, conditional `stream_options: { include_usage: true }`, and `extra_fields` passthrough when `source_format == Some(WireFormat::OpenAiChat)`.
  - `parse_sse_chunk(data: &str, state: &mut StreamParseState) -> Result<Vec<StreamEvent>, ProviderError>` handling `data: [DONE]`, top-level `error` objects, `Start`, `delta.reasoning_content` / `delta.reasoning`, `delta.content`, `delta.tool_calls` (tracking seen indices so `ToolCallStart` fires once per index and arguments stream via `ToolCallDelta`), `finish_reason`, and `usage` (`prompt_tokens`, `completion_tokens`, `prompt_tokens_details.cached_tokens` / `prompt_cache_hit_tokens`, `completion_tokens_details.reasoning_tokens`).
  - `parse_json_completion(bytes: &[u8]) -> Result<Vec<StreamEvent>, ProviderError>` fallback when upstream returns `application/json`.
  - `classify_error_response(status: StatusCode, headers: &HeaderMap, body: &[u8], now: OffsetDateTime) -> ProviderError` mapping 401/403 -> `AuthFailed { status }`, 404 -> `ModelNotFound`, 429 -> `RateLimited { retry_after, rate_limit }`, 400/413/422 -> `ContextLengthExceeded` (when `error.code == "context_length_exceeded"` or context-length message pattern) else redacted/truncated `Rejected`, 408/5xx -> `Transient`.
- `rate_limit.rs`: parse `RateLimitWindow` from standard, Mistral, and Cerebras rate-limit headers using `clock.now()`.
- `lib.rs`: implement `Provider` for `GenericProvider` (`call` via `http.send_with_timeouts(..., CallTimeouts::default())` + `into_sse(DEFAULT_MAX_SSE_EVENT_BYTES)`; `check_key` and `list_models` via `GET <base_url>/models`), plus `register_all`.
- Refresh `app/rust/Cargo.lock` (`cd app/rust && cargo metadata --format-version 1 > /dev/null` then verify with `--locked`).

- [ ] **Step 4: Run tests, lint, and commit**

Run:
```bash
cd backend
cargo test -p axon-provider-generic
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo deny check
cd ../app/rust && cargo metadata --locked --format-version 1 > /dev/null
```
Expected: All PASS.

Commit:
```bash
git add backend/ app/rust/Cargo.lock
git commit -m "feat(providers): add shared provider suite and axon-provider-generic"
```

---

### Task 4: `axon-provider-groq` (`backend/crates/providers/groq`)

**Files:**
- Modify: `backend/Cargo.toml`
- Create: `backend/crates/providers/groq/Cargo.toml`
- Create: `backend/crates/providers/groq/src/{lib,wire,rate_limit}.rs`
- Create: `backend/crates/providers/groq/tests/suite.rs`

**Interfaces:**
- Consumes: `axon_core::gateway::*`, `axon_http::*`, `axon_router::{Provider, ProviderDescriptor, ProviderCall, ProviderError, ProviderModel, ProviderStream, RateLimitWindow, OpenedCredential}` (never `axon-provider-generic`)
- Produces:
  - `axon_provider_groq::GroqProvider::{new(http: HttpClient, clock: Arc<dyn Clock>), with_base_url(base_url: Url, http: HttpClient, clock: Arc<dyn Clock>)}`

- [ ] **Step 1: Scaffold `axon-provider-groq` and write failing tests**

- Add `"crates/providers/groq"` to `[workspace] members` and `axon-provider-groq = { path = "crates/providers/groq" }` to `[workspace.dependencies]` in `backend/Cargo.toml`.
- Create `backend/crates/providers/groq/Cargo.toml` inheriting `[lints]\nworkspace = true` with NO dependency on `axon-provider-generic` or `reqwest`.
- Create `backend/crates/providers/groq/tests/suite.rs` with:
  - `groq_passes_shared_provider_suite` calling `axon_router::provider_testkit::run_provider_suite`.
  - `groq_parses_compound_rate_limit_reset_durations`: verifies `x-ratelimit-remaining-requests`, `x-ratelimit-remaining-tokens`, `x-ratelimit-reset-requests: 2m59.56s`, `x-ratelimit-reset-tokens: 7.66s`, `1h2m3.5s`, and `500ms` produce exact `OffsetDateTime` resets relative to `ManualClock`.
  - `groq_streams_parsed_reasoning_and_x_groq_usage`: verifies `choices[0].delta.reasoning` emits `StreamEvent::ReasoningDelta` and `x_groq.usage` populates `StreamEvent::Usage` when top-level `usage` is absent.
  - `groq_maps_400_and_413_context_and_rate_limits` (Review Focus): verifies `400` with `context_length_exceeded` and `413` with context-length text map to `ProviderError::ContextLengthExceeded`, `413` with TPM rate-limit text maps to `ProviderError::RateLimited`, and `400` with an unrelated error maps to `ProviderError::Rejected` with redacted message.
  - `groq_list_models_filters_inactive_and_extracts_context_window`: verifies `GET /models` skips `active: false` entries and maps `context_window` into `ProviderModel.capabilities`.

Run: `cargo test -p axon-provider-groq`
Expected: FAIL to compile.

- [ ] **Step 2: Implement `axon-provider-groq`**

- `rate_limit.rs`: parse Groq's `x-ratelimit-remaining-requests`, `x-ratelimit-remaining-tokens`, `x-ratelimit-reset-requests`, `x-ratelimit-reset-tokens` (compound Go durations `h`/`m`/`s`/`ms` with fractional seconds), and `Retry-After`.
- `wire.rs`: build Groq `/openai/v1/chat/completions` JSON (`stream: true`, `stream_options: { include_usage: true }`, `reasoning_effort`, `max_completion_tokens`, `extra_fields` passthrough for `OpenAiChat`, `dropped_params` for unsupported settings like `top_k` or cross-format `extra_fields`), parse SSE chunks including `delta.reasoning`, `delta.reasoning_content`, `usage`, `x_groq.usage`, and classify HTTP errors (`400`/`413`/`429`/`401`/`403`/`404`/`5xx`).
- `lib.rs`: implement `Provider` for `GroqProvider` (base URL `https://api.groq.com/openai/v1`, descriptor id `"groq"`, display name `"Groq"`, required `api_key` secret field, `remote_media: true`, `native_format: Some(WireFormat::OpenAiChat)`, `mid_conversation_instructions: true`).

- [ ] **Step 3: Run tests, lint, and commit**

Run:
```bash
cd backend
cargo test -p axon-provider-groq
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo deny check
```
Expected: All PASS.

Commit:
```bash
git add backend/
git commit -m "feat(providers): add axon-provider-groq"
```

---

### Task 5: Gateway error envelopes, concurrency gate, async usage recorder, CORS updates, and `GET /v1/models` (`axon-api`)

**Files:**
- Modify: `backend/crates/api/Cargo.toml`, `app/rust/Cargo.lock`
- Create: `backend/crates/api/src/layers/concurrency.rs`, `backend/crates/api/src/usage.rs`
- Create: `backend/crates/api/src/routes/gateway/mod.rs`, `backend/crates/api/src/routes/gateway/models.rs`
- Modify: `backend/crates/api/src/{lib,error,state,openapi,testkit}.rs`, `backend/crates/api/src/layers/mod.rs`, `backend/crates/api/src/routes/mod.rs`
- Create: `backend/crates/api/tests/api/gateway_errors.rs`, `backend/crates/api/tests/api/gateway_models.rs`
- Modify: `backend/crates/api/tests/api/{main,layers}.rs`

**Interfaces:**
- Consumes: `axon_data::usage_events::{NewUsageEvent, UsageOutcome, insert}`, `axon_router::{RouteError, AttemptReason, StepAttempt, ModelCatalog::list_for_gateway}` (Tasks 1–2)
- Produces:
  - `axon_api::Api::usage_writer: UsageWriterHandle` (`pub async fn drain(self)`)
  - `axon_api::layers::concurrency::{ConcurrencyTracker, CallGuard}` (`acquire(&self, user: UserId) -> Result<CallGuard, ApiError>`)
  - `axon_api::usage::{UsageRecorder, UsageWriterHandle}` (`record(&self, event: NewUsageEvent)`)
  - `axon_api::ApiError::from(RouteError)` + `normalize` format-aware OpenAI/Anthropic gateway error envelopes
  - `GET /v1/models` handler (OpenAI list by default, Anthropic list when `anthropic-version` header is present)

- [ ] **Step 1: Write failing tests for gateway error envelopes, `ConcurrencyTracker`, `UsageRecorder`, CORS, and `GET /v1/models`**

- In `backend/crates/api/tests/api/gateway_errors.rs`:
  - `gateway_pre_handler_errors_carry_format_envelopes` (Review Focus): tests 401 (no auth), 400 `header_not_allowed` (gateway token + `X-Axon-Owner`), 429 `rate_limited`, and 404 on `/v1/models` without `anthropic-version` (OpenAI `error: { message, type, param, code }` + `type: "urn:axon:problem:..."`) and with `anthropic-version: 2023-06-01` (Anthropic `type: "error"` + `error: { type, message }` + axon `code`).
  - `provider_rejected_redacts_secrets_and_truncates` (Review Focus): verifies `ApiError::from(RouteError::ProviderRejected { .. })` strips control chars, redacts `axk_...`/`sk-...`/`gsk_...`/`Bearer ...`, truncates >512 chars cleanly, and never writes the rejected message to captured `tracing` logs.
  - `route_error_mapping_covers_answer_too_large_and_web_search_hint` (Review Focus): verifies `AnswerTooLarge` -> `502 provider_failed` with `x-should-retry: false`; `CapabilityUnsupported(HostedTool("web_search"))` -> `422 capability_unsupported` with `capability: "web_search"` and `detail` containing `web_search = "disabled"`; `ContextLengthExceeded` -> `400 context_length_exceeded` (and Anthropic envelope `error.type == "invalid_request_error"`, `error.message` starting with `"prompt is too long"`); `QuotaExceeded` -> OpenAI `error.code == "insufficient_quota"`, Anthropic `error.type == "rate_limit_error"`, `x-should-retry: false`, `Retry-After`; `NoCapableProvider` passing vs lasting reasons (`Retry-After` vs `x-should-retry: false`).
- In `backend/crates/api/tests/api/gateway_models.rs`:
  - `gateway_models_isolates_owners_and_supports_openai_and_anthropic` (Review Focus): creates personal and team keys + saved routes + built-in aliases; verifies `GET /v1/models` with personal token vs team token vs OIDC + `X-Axon-Owner` returns strictly that owner's aliases and usable `provider/model` entries, in OpenAI format (`object: "list"`) by default and Anthropic format (`first_id`, `last_id`, `has_more`, `type: "model"`) with `anthropic-version`.
- In `backend/crates/api/tests/api/layers.rs`:
  - Extend `cors_allows_the_web_origin_without_credentials` to assert `allow-headers` includes `x-axon-conversation` and `anthropic-version`, and `expose-headers` includes `x-gateway-provider`, `x-gateway-model`, `x-gateway-attempts`, `x-gateway-dropped-params`, `x-axon-message`, `x-should-retry`.

Run: `./db.sh test -p axon-api --test api gateway_errors`
Expected: FAIL to compile.

- [ ] **Step 2: Implement gateway error envelopes, `ConcurrencyTracker`, `UsageRecorder`, CORS updates, and `GET /v1/models`**

- `backend/crates/api/Cargo.toml`: add `bytes.workspace = true` and `futures-core.workspace = true`; refresh `app/rust/Cargo.lock`.
- `backend/crates/api/src/error.rs`:
  - Add `GatewayEnvelope::{Standard, OpenAi, Anthropic}` detected in `normalize` from `request.uri().path()` and `anthropic-version` header.
  - Render OpenAI and Anthropic `error` objects alongside the `Problem` fields in `ApiError::respond(request_id, envelope)` according to Contract 05's exact mapping table (including Anthropic `type: "error"` and `"prompt is too long"` prefix for `context_length_exceeded`).
  - Implement `From<RouteError> for ApiError` covering every variant, with `sanitize_provider_message(&str) -> String` (redaction + 512-byte char-boundary truncation) and Codex `web_search` hint.
- `backend/crates/api/src/layers/concurrency.rs`:
  - `ConcurrencyTracker` (`Arc<Mutex<HashMap<UserId, usize>>>`, limit `usize`) with `acquire(&self, user: UserId) -> Result<CallGuard, ApiError>` returning 429 `rate_limited` (`Retry-After: 1`) when at limit; `CallGuard::drop` decrements and removes zero entries. Include unit tests for limit enforcement, per-user isolation, and drop release.
- `backend/crates/api/src/usage.rs`:
  - `UsageRecorder` + `UsageWriterHandle` backed by `tokio::sync::mpsc::channel::<NewUsageEvent>(4096)` and a spawned task calling `axon_data::usage_events::insert`; `record` uses `try_send` (logging a warning on full/closed channel without blocking); `UsageWriterHandle::drain(self)` awaits completion once all `UsageRecorder` clones drop (or signals drain and flushes queued rows). Include unit test verifying queued events flush on `drain`.
- `backend/crates/api/src/layers/mod.rs`: update `cors()` `allow_headers` and `expose_headers`.
- `backend/crates/api/src/state.rs`, `lib.rs`, `testkit.rs`:
  - Store `ConcurrencyTracker` and `UsageRecorder` in `ApiState`; add `keep_alive_interval: Duration` (defaulting to `Duration::from_secs(15)`) to `ApiParts` (matching `ready_ttl`), plus optional `max_body_bytes`, `max_concurrent_calls`, and `keep_alive_interval` overrides on `TestOptions`; return `usage_writer: UsageWriterHandle` on `Api` (and expose `drain_usage` helper on `TestApp` for deterministic tests).
  - Apply `DefaultBodyLimit::max(settings.gateway.max_body_bytes)` on `gateway_group` (no 30 s `TimeoutLayer`).
- `backend/crates/api/src/routes/gateway/models.rs` and `mod.rs`:
  - Implement `GET /models` (nested under `/v1`) using `GatewayAuth`, calling `state.parts().models.list_for_gateway(scope, &state.parts().routes)` and formatting OpenAI or Anthropic JSON based on `anthropic-version`.

- [ ] **Step 3: Run scoped tests, lint, and commit**

Run:
```bash
./db.sh test -p axon-api --lib
./db.sh test -p axon-api --test api gateway_errors
./db.sh test -p axon-api --test api gateway_models
./db.sh test -p axon-api --test api layers
./db.sh test -p axon-api --test api auth
cd backend && cargo fmt --check && cargo clippy --workspace --all-targets --all-features -- -D warnings
cd ../app/rust && cargo metadata --locked --format-version 1 > /dev/null
```
Expected: All PASS.

Commit:
```bash
git add backend/ app/rust/Cargo.lock
git commit -m "feat(api): add gateway error envelopes, concurrency guard, usage recorder, and /v1/models"
```

---

### Task 6: `POST /v1/chat/completions` front door, OpenCode fixtures, golden streams, and OpenAPI (`axon-api`, `web/`)

**Files:**
- Create: `backend/crates/api/src/routes/gateway/chat_completions.rs`
- Modify: `backend/crates/api/src/routes/gateway/mod.rs`, `backend/crates/api/src/openapi.rs`, `backend/crates/api/src/lib.rs`, `backend/crates/api/src/state.rs`, `backend/crates/api/src/testkit.rs`
- Create: `backend/crates/api/tests/fixtures/opencode/{basic_chat,tool_roundtrip,multimodal_vision}.json`
- Create: `backend/crates/api/tests/api/chat_completions.rs`
- Modify: `backend/crates/api/tests/api/{main,openapi}.rs`
- Regenerate: `backend/openapi.json`, `web/src/api/schema.d.ts`

**Interfaces:**
- Consumes: `GatewayRouter::route_recorded`, `format_attempts_header`, `ConcurrencyTracker`, `UsageRecorder`, `estimate_response_tokens` (Tasks 1–5)
- Produces:
  - `POST /v1/chat/completions` (streaming SSE and non-streaming JSON) mounted under `/v1` and documented in `openapi.json` alongside `GET /v1/models` with `api_key` (`X-Api-Key`), `bearer`, and `oidc` security schemes.

- [ ] **Step 1: Add scrubbed OpenCode fixtures and write failing `/v1/chat/completions` integration & golden-stream tests**

Create scrubbed OpenCode (`@ai-sdk/openai-compatible`) request fixtures under `backend/crates/api/tests/fixtures/opencode/`:
- `basic_chat.json`: `developer` + `user` messages, `stream: true`, `stream_options: { include_usage: true }`, `reasoning_effort: "medium"`.
- `tool_roundtrip.json`: `system` + `user` + `assistant` (`tool_calls` + `reasoning_content`) + `tool` (`tool_call_id`), function `tools` with JSON Schema parameters, `tool_choice: "auto"`, `parallel_tool_calls: true`.
- `multimodal_vision.json`: `user` message with `text` + base64 `image_url` data URI and `detail: "high"`.

Create `backend/crates/api/tests/api/chat_completions.rs`:
- `opencode_fixtures_round_trip_through_chat_completions`: loads all 3 fixtures, sends them to `POST /v1/chat/completions` against `FakeProvider`, asserts normalized request fields arrived unchanged in meaning and response matches OpenAI schema.
- `non_streaming_chat_completions_returns_json_headers_and_usage_event`: verifies `X-Gateway-Provider`, `X-Gateway-Model`, `X-Gateway-Dropped-Params`, `choices[0].message` (text, `reasoning_content`, `tool_calls`), `usage`, and the persisted `usage_events` row (`succeeded`, `ttft_ms`, `total_ms`, `steps_tried == 1`, zero prompt/answer content).
- `golden_streaming_sse_order_and_shape`: asserts exact chunk sequence (`role: "assistant"`, `content` deltas, `reasoning_content` deltas, interleaved parallel `tool_calls` deltas, `finish_reason`, final `usage` chunk, `data: [DONE]`).
- `streaming_usage_chunk_respects_include_usage_and_estimates_missing_usage` (Review Focus): verifies `include_usage: false` omits the final usage chunk while `usage_events` still records estimated tokens (`tokens_estimated = true`), and `include_usage: true` with no provider usage emits the estimated final usage chunk.
- `stream_emits_keep_alive_during_silence` (Review Focus): configures a fast test keep-alive interval (e.g., 50 ms on `TestOptions`), stalls the fake provider after the first chunk, and asserts `: keep-alive` SSE comment arrives before the next delta.
- `stream_post_first_chunk_error_emits_error_event_without_done` (Review Focus): fails `FakeProvider` after the first chunk; asserts an OpenAI `{"error": ...}` SSE event is emitted, stream ends without `[DONE]`, no fallback occurs, and `usage_events` records `outcome = "failed"`.
- `stream_disconnect_cancels_upstream_releases_slot_and_records_canceled` (Review Focus): sets `max_concurrent_calls = 1`, starts a hanging stream after first chunk, verifies a second concurrent call gets `429 rate_limited`, drops the first response body, verifies the upstream `FakeProvider` stream drops immediately, a new call succeeds (slot released), and `usage_events` records `outcome = "canceled"`.
- `chat_completions_enforces_owner_isolation_and_fallback_headers` (Review Focus): verifies alias fallback on 429 sets `X-Gateway-Attempts: p1/m1;429`, records `steps_tried == 2` in `usage_events`, and never crosses between personal and team keys.
- `chat_completions_enforces_max_body_bytes_and_records_failed_calls`: sets small `max_body_bytes` on `TestOptions`, asserts oversized body returns `413 payload_too_large` with OpenAI `error` object, and routing failure writes a `usage_events` row with `outcome = "failed"` and `error_code`.
- `chat_completions_redacts_prompts_answers_and_keys_from_logs`: captures `tracing` logs during a full call with sentinel prompt, tool arguments, answer, and provider key; asserts zero sentinels appear in logs or `usage_events`.

Run: `./db.sh test -p axon-api --test api chat_completions`
Expected: FAIL (route returns 404 / fixtures missing).

- [ ] **Step 2: Implement `POST /v1/chat/completions`, wire OpenAPI, and regenerate specs**

- Create `backend/crates/api/src/routes/gateway/chat_completions.rs`:
  - Request DTO + parser -> `GatewayRequest`:
    - Maps leading `system`/`developer` messages to `instructions`, mid-conversation `system`/`developer` to `MessageRole::System`, `user` text / `image_url` (splitting `data:<media_type>;base64,<data>` into `MediaSource::Base64` vs URL into `MediaSource::Url`) / `file` into `ContentPart::Document`, `assistant` text / `reasoning_content` / `reasoning` / `tool_calls` (with `extra_content` / `reasoning_details` opaque envelope decoding), `tool` into `ContentPart::ToolResult`.
    - Maps `tools` (`function` -> `ToolDefinition::Function`; other tool types -> `ToolDefinition::Hosted`), `tool_choice`, `parallel_tool_calls`, `response_format`, `sampling` (`temperature`, `top_p`, `top_k`, `frequency_penalty`, `presence_penalty`, `stop`, `seed`), `max_completion_tokens`/`max_tokens` (rejecting 0 with 422), `reasoning_effort`, `stream`, `stream_options.include_usage`, and `#[serde(flatten)]` unknown fields into `extra_fields`, with `source_format: Some(WireFormat::OpenAiChat)`.
    - Rejects empty `model` or empty `messages` with 422 `validation_failed`.
  - Handler:
    - Extracts `GatewayAuth`, acquires `ConcurrencyTracker::acquire(principal.user_id)`, parses `ApiJson<ChatCompletionsRequest>`, calls `gateway_router.route_recorded(scope, &req)`.
    - On `Err(RouteFailure { error, steps_tried })`: records `usage_events` (`outcome = Failed`, `error_code`, `steps_tried`, `total_ms`) and returns `ApiError::from(error)`.
    - Builds gateway response headers (`X-Gateway-Provider`, `X-Gateway-Model`, optional `X-Gateway-Attempts`, optional `X-Gateway-Dropped-Params`).
    - On `RouteResult::Collected`: computes usage (or estimates via `required.estimated_input_tokens` + `estimate_response_tokens`), records `usage_events` (`Succeeded`), and returns 200 JSON `chat.completion`.
    - On `RouteResult::Streamed`: wraps `routed.stream`, `CallGuard`, and `UsageRecorder` into a custom `Stream<Item = Result<Event, Infallible>>` passed to `Sse::new(...).keep_alive(KeepAlive::new().interval(keep_alive_interval).text("keep-alive"))` (default 15 s, configurable in `ApiParts` / `TestOptions` for fast tests). Emits OpenAI chunks, optional final usage chunk only when `include_usage == true`, `[DONE]`, or error SSE event without `[DONE]`; `Drop` records `Canceled` if unfinished and drops `routed.stream` + `CallGuard`.
- Update `backend/crates/api/src/routes/gateway/mod.rs`, `lib.rs`, and `openapi.rs`:
  - Expose `gateway()` as an `OpenApiRouter<ApiState>` containing `POST /chat/completions` and `GET /models`, each with `#[utoipa::path]` (short description, open JSON body/response, security schemes `("oidc" = []), ("bearer" = []), ("api_key" = [])`).
  - Add `api_key` (`ApiKey::Header(ApiKeyValue::new("x-api-key"))`) security scheme to `openapi.rs` and nest `/v1` in `openapi::build()`.
  - Update `OPERATIONS` in `backend/crates/api/tests/api/openapi.rs` (`58` -> `60`).
- Regenerate OpenAPI & web TypeScript types:
  ```bash
  cd backend && cargo xtask openapi
  ```

- [ ] **Step 3: Run tests, lint, and commit**

Run:
```bash
./db.sh test -p axon-api --test api chat_completions
./db.sh test -p axon-api --test api openapi
cd backend && cargo fmt --check && cargo clippy --workspace --all-targets --all-features -- -D warnings
cd ../web && pnpm run typecheck
```
Expected: All PASS.

Commit:
```bash
git add backend/ web/src/api/schema.d.ts
git commit -m "feat(api): add /v1/chat/completions front door, streaming, and OpenCode tests"
```

---

### Task 7: Server wiring, provider feature gates, nginx/docs, verification companion, and full DoD verification

**Files:**
- Modify: `backend/crates/server/Cargo.toml`, `backend/crates/server/src/boot.rs`, `backend/crates/server/tests/server/serve.rs`
- Modify: `backend/crates/axon/Cargo.toml`
- Modify: `docker/shared/nginx/app.conf`
- Modify: `docs/deployment.md`, `docs/security.md`, `docs/contracts/05. Gateway and providers.md`, `AGENTS.md`, `README.md`, `CONTEXT.md`
- Create: `docs/plans/2027-01-01-g5-first-front-door-verification.md`

**Interfaces:**
- Consumes: `axon_provider_generic::register_all`, `axon_provider_groq::GroqProvider`, `axon_api::Api::usage_writer` (Tasks 3–6)
- Produces:
  - `axon_server::boot::default_registry(&HttpSettings, &GatewaySettings, Arc<dyn Clock>) -> anyhow::Result<ProviderRegistry>`
  - `axon-server` features `provider-generic`, `provider-groq` (`default = []`)
  - `axon` bin features `provider-generic`, `provider-groq`, enabled by `server = ["dep:axon-server", "provider-generic", "provider-groq"]`

- [ ] **Step 1: Add provider feature gates and wire `default_registry` + shutdown usage drain in `axon-server` and `axon`**

- `backend/crates/server/Cargo.toml`:
  ```toml
  [features]
  default = []
  provider-generic = ["dep:axon-provider-generic"]
  provider-groq = ["dep:axon-provider-groq"]
  ```
  with optional `axon-provider-generic.workspace = true` and `axon-provider-groq.workspace = true` (and `wiremock.workspace = true` in `[dev-dependencies]`).
- `backend/crates/axon/Cargo.toml`:
  ```toml
  [features]
  default = ["server", "cli"]
  server = ["dep:axon-server", "provider-generic", "provider-groq"]
  cli = ["dep:axon-cli"]
  provider-generic = ["axon-server?/provider-generic"]
  provider-groq = ["axon-server?/provider-groq"]
  ```
- `backend/crates/server/src/boot.rs`:
  - Add `pub fn default_registry(http: &HttpSettings, gateway: &GatewaySettings, clock: Arc<dyn Clock>) -> anyhow::Result<ProviderRegistry>` building `HttpClient::new(&http.to_provider_options(gateway))` (when any provider feature is enabled) and registering `axon_provider_generic::register_all` (`#[cfg(feature = "provider-generic")]`) and `GroqProvider::new` (`#[cfg(feature = "provider-groq")]`).
  - Update `boot::start` to build `Arc::new(default_registry(&config.settings.http, &config.settings.gateway, Arc::new(SystemClock))?)` and pass it to `start_with_registry`.
  - Store `usage_writer: Option<UsageWriterHandle>` on `Running`; in `Running::shutdown`, after `tokio::join!(listening, working)` finishes and before `pool.close()`, await `within(deadline, "draining usage events", writer.drain())`.

- [ ] **Step 2: Add server integration tests in `backend/crates/server/tests/server/serve.rs`**

- Add `shutdown_drains_pending_usage_events_before_closing_pool`: makes a `/v1/chat/completions` call against a `FakeProvider` through `start_with_registry`, shuts down `Running`, and asserts the `usage_events` row is committed in PostgreSQL before `shutdown()` returns.
- Add `#[cfg(all(feature = "provider-generic", feature = "provider-groq"))]` test `compiled_providers_sync_and_serve_chat_completions_through_custom_key`: starts the server with `start(...)` and `allowed_private_hosts = ["127.0.0.1"]`, asserts all 8 providers (`abacus`, `cerebras`, `custom`, `deepseek`, `fireworks`, `groq`, `mistral`, `together`) are synced in `providers`, saves a `custom` key pointing at a local `wiremock` server via `POST /api/v1/keys`, lists `GET /v1/models`, and completes a streamed `POST /v1/chat/completions` call end-to-end.

Run:
```bash
./db.sh test -p axon-server
./db.sh test -p axon-server --all-features
```
Expected: Both PASS.

- [ ] **Step 3: Update nginx config, docs, contracts, and write the G5 human verification companion**

- `docker/shared/nginx/app.conf`: in `location /v1/`, add `client_max_body_size 32m;` and `proxy_read_timeout 930s;`.
- `docs/deployment.md`: under **Reverse proxy**, instruct operators to disable response buffering for `/v1/` (`flush_interval -1` in Caddy / `proxy_buffering off` in nginx) and raise the body limit (`32 MiB`) and read timeout above `gateway.total_timeout` (default `15m`, e.g. `930s`).
- `docs/security.md`: document gateway front-door error sanitization (`provider_rejected` redaction/truncation, never logged) and `usage_events` storing only metrics/ids (never prompts or answers).
- `docs/contracts/05. Gateway and providers.md`: record `RouteError::AnswerTooLarge` -> `502 provider_failed` (`x-should-retry: false`) and update the G5 `Provider facts` / `Client traffic` notes under **Risks and checks at phase start** with what was confirmed on 2027-01-01.
- `AGENTS.md`, `README.md`, `CONTEXT.md`: note `backend/crates/providers/{generic,groq}`, `/v1/chat/completions`, `/v1/models`, and `usage_events`.
- Create `docs/plans/2027-01-01-g5-first-front-door-verification.md` with three human checks:
  1. **Recreate local development database** (`./db.sh drop development`, `./compose.sh up development`, `cargo serve`, verify `/ready` and 8 providers synced).
  2. **OpenCode on a real key** (G5 exit criterion: configure OpenCode against `https://axongw.local:44410/v1` with a gateway token and real Groq or preset key, verify `GET /v1/models` and a real streamed + tool-calling turn, check `X-Gateway-Provider`, `X-Gateway-Model`, and `usage_events`).
  3. **Fallback on rate-limited first step** (G5 exit criterion: create an alias whose first step hits a rate-limited/failing endpoint and whose second step is a real key, run OpenCode against the alias, confirm the turn succeeds via fallback and `X-Gateway-Attempts` + `usage_events.steps_tried == 2` record the fallback).

- [ ] **Step 4: Run the full Definition of Done verification suite and commit**

Run every check (all must pass with zero warnings/errors):
```bash
cd backend
cargo fmt --check
cargo deny check
cargo check -p axon --no-default-features --features server
cargo check -p axon --no-default-features --features cli
cargo xtask openapi --check
cargo xtask catalog --check
cargo xtask tokens --check
cargo xtask bridge --check
./db.sh prepare && git diff --exit-code -- backend/.sqlx

cd ..
bash scripts/ci/clippy.sh
bash scripts/ci/testkit-free.sh
bash scripts/ci/rust-toolchain-sync.sh
bash scripts/ci/bridge-clippy.sh
bash scripts/ci/openapi-breaking.sh
bash docker/ci/check.sh

./db.sh test --workspace --exclude axon-server
./db.sh test -p axon-server
./db.sh test -p axon-server --all-features
./js.sh check

cd app
dart --suppress-analytics format --output=none --set-exit-if-changed lib test integration_test
flutter analyze --suppress-analytics
flutter test --suppress-analytics
cd rust
cargo metadata --locked --format-version 1 > /dev/null
cargo fmt --check
cargo deny check
cargo test --lib
cd ../..
./db.sh test --manifest-path ../app/rust/Cargo.toml --features testkit --test bridge
```
Expected: Every check PASSES.

Commit:
```bash
git add backend/ docker/ docs/ AGENTS.md README.md CONTEXT.md
git commit -m "feat(server,docs): wire generic and groq providers, usage drain, nginx limits, and G5 docs"
```
