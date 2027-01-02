# G5: First front door Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Implement the first gateway front doors (`POST /v1/chat/completions` and `GET /v1/models` in OpenAI and Anthropic formats), OpenAI and Anthropic gateway error envelopes with structured `Problem` fields, gateway headers and limits (`max_body_bytes`, `max_concurrent_calls`, 15 s SSE keep-alive, upstream cancel on disconnect), the `usage_events` table and async background writer with shutdown drain, the `axon-provider-generic` (`deepseek`, `mistral`, `together`, `fireworks`, `cerebras`, `abacus`, `custom`) and `axon-provider-groq` provider crates behind `provider-*` feature gates, the shared wiremock provider compliance suite, and scrubbed OpenCode request fixtures and golden stream tests.

**Architecture:** `axon-core` gains the 7 remaining gateway `ErrorCode` variants, structured `Problem` fields (`capability`, `resets_at`, `attempts`), and `WireFormat::as_str`. The model catalog gains the reasoning effort levels that each model takes, from LiteLLM, a dated extract of models.dev and axon's overrides, and an owner can define the levels of a model, or of a whole provider, on the key. The router chooses the effort of each step and passes it to `Provider::call`. `axon-config` adds `gateway.max_body_bytes` (32 MiB) and `gateway.max_concurrent_calls` (32). `axon-data` adds `usage_events` to `0001_InitialSchema.sql` with a repository and updates `users::delete` and `teams::delete` to tombstone team usage rows in deadlock-free lock order. `axon-router` adds `dropped_params` and `ttft` to `ProviderCall`/`RoutedStream`/`RoutedResponse`, adds `GatewayRouter::route_recorded` with a shared `RouteProgress` that counts the tried steps even when the call is dropped, adds `ModelCatalog::list_for_gateway` for owner-scoped model listing, owns the OpenAI Chat wire code that several provider crates share (`axon_router::openai_chat`), and exposes a reusable `provider-testkit` compliance suite over `wiremock`. `axon-provider-generic` and `axon-provider-groq` implement `Provider` cleanly over `axon-http` (`send_with_timeouts` with `CallTimeouts::default()` so `http.request_timeout` never cuts off long streams) without depending on each other. `axon-api` adds format-aware gateway error wrapping in `normalize`, per-user `ConcurrencyTracker`, async `UsageRecorder` with `UsageWriterHandle::{flush, drain}`, an `AdmittedCall` guard that records every admitted call exactly once, CORS header updates, `GET /v1/models`, and `POST /v1/chat/completions` (streaming and non-streaming) documented in `openapi.json`. `axon-server` wires the feature-gated providers into `default_registry` and drains pending `usage_events` in time reserved at the end of `server.shutdown_timeout`; `axon`'s `server` feature enables `provider-generic` and `provider-groq`.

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

- **Zero new external crates needed.** `bytes 1.12`, `futures-core 0.3`, `tracing-subscriber 0.3`, and `wiremock 0.6` are already in both `backend/Cargo.toml` / `backend/Cargo.lock` and `app/rust/Cargo.lock`. Changing dependency edges of `axon-router` or `axon-api` updates `app/rust/Cargo.lock`, so Tasks 5 and 7 refresh and commit it (`cargo metadata --locked --format-version 1 > /dev/null` in `app/rust/`).
- **`axon-http` streaming timeout trap.** `HttpClient::send()` applies `http.request_timeout` (default `30s`) to the entire request, which would kill 60 s first-byte waits and 15 min streams. `HttpClient::send_with_timeouts(req, CallTimeouts::default())` clears `request.timeout_mut()` so `GatewayRouter`'s `first_byte_timeout`, `idle_timeout`, and `total_timeout` govern provider streams cleanly. Dropping `StreamResponse` / `SseStream` / `BodyStream` drops the underlying `reqwest::Response` and cancels the upstream TCP/HTTP stream immediately (verified by `dropping_body_stream_cancels_upstream` in `backend/crates/http/src/stream.rs`).
- **`SseStream` is no `Stream`.** It has only `async fn next_event(&mut self)`, and the workspace has neither `futures-util` nor `async-stream`. Task 5 adds the adapter to `axon-http`, which owns SSE, so that the provider crates do not each write one.
- **nginx holds a request body back.** By default it reads the whole body before it connects to axon. Tested on 2027-01-01 with nginx 1.31.2, over HTTP/1.1 and HTTP/2: a stalled upload never reached the server behind it, and the client got no answer from that server. With `proxy_request_buffering off` the client got the server's 504, and a 429 that was sent before the body was read, and a body of 20 MB arrived whole. So a longer `client_body_timeout` alone does not bring axon's error to the client.
- **`axum 0.8` SSE support.** `axum` is enabled with default features in `backend/Cargo.toml`, so `axum::response::sse::{Sse, Event, KeepAlive}` is built in; `KeepAlive::new().interval(Duration::from_secs(15)).text("keep-alive")` emits `: keep-alive\n\n` every 15 s while the provider is silent, and outer `SetResponseHeaderLayer::overriding(CACHE_CONTROL, "no-store")` keeps `Cache-Control: no-store`.
- **Exact-count tests & guards to update:**
  - `backend/crates/core/tests/wire.rs`: `known_values_round_trip` checks all `ErrorCode` values (`25` -> `32`).
  - `backend/crates/api/tests/api/openapi.rs`: `OPERATIONS` checks every OpenAPI path/method (`58` -> `60`, adding `post /v1/chat/completions` and `get /v1/models`). The number also stands in an `assert_eq!` of its own, whose message counts the paths.
  - `backend/crates/config/tests/load.rs`: `configuration_md_lists_every_setting_and_default` compares `default.toml` values (`33554432` without underscores, `32`) verbatim against `docs/configuration.md`.
  - `app/test/widgets_test.dart`: `error_code_wire_names_match_the_api` asserts Dart `ErrorCode.values` matches `backend/openapi.json`'s `ErrorCode` enum, and `app/lib/ui/widgets/problem_alert.dart` switches exhaustively on `ErrorCode`.
  - `backend/crates/api/tests/api/properties.rs`: `PROBLEM_FIELDS` refuses any other body field, and the file calls `/v1/testkit/whoami`. Task 7 allows `error` there for `/v1/*` answers only.
  - `Problem { .. }` literals in `backend/crates/client/src/{client,session}.rs`, `backend/crates/cli/src/output.rs` and `app/rust/src/tests.rs` need the three new fields (Task 1).
  - `backend/crates/core/tests/constructor_guard.rs`: asserts every workspace member has `[lints]\nworkspace = true`, no own `[lints.*]`, and only `axon-http` depends on `reqwest`. Both new provider crates follow this with zero changes to `RULES`.
- **Provider facts checked on 2027-01-01** against official docs and vendor SDK sources. A fact marked *unconfirmed* was not found there; Task 5 checks it again before it is coded:
  - **Groq** (`https://api.groq.com/openai/v1`): OpenAI-compatible `/chat/completions` and `/models`. Supports `stream_options: { include_usage: true }`. Rate-limit headers: `retry-after`, `x-ratelimit-remaining-requests` (RPD), `x-ratelimit-remaining-tokens` (TPM), `x-ratelimit-reset-requests` and `x-ratelimit-reset-tokens` using compound durations such as `2m59.56s`, `7.66s`, `500ms`. Streaming reasoning arrives in `choices[0].delta.reasoning` (when parsed) or `delta.reasoning_content`; final usage arrives in top-level `usage` or `x_groq.usage`. `reasoning_effort` takes `none`, `low`, `medium`, `high` and `xhigh` depending on the model; no model is documented with `minimal` or `max`, and a level that the model lacks is a `400`. Context overflow returns `400` (`error.code = "context_length_exceeded"`) or `413` (also used for TPM overflow). Commercial/API terms permit programmatic gateway routing with per-owner keys.
  - **`generic` presets:**
    - `deepseek`: `https://api.deepseek.com/v1` — supports `stream_options: { include_usage: true }`; the usage comes on the last content chunk, the one with the `finish_reason`, and no usage-only chunk follows. Takes `reasoning_effort` `none`, `low`, `high` and `max`; DeepSeek itself maps `minimal` to `low`, and `medium` and `xhigh` to `high`. Emits `delta.reasoning_content`, reports cached input tokens in `usage.prompt_tokens_details.cached_tokens` or `usage.prompt_cache_hit_tokens`, concurrency-limited (`429`).
    - `mistral`: `https://api.mistral.ai/v1` — the official SDK's request type has no `stream_options`, and the API refuses parameters it does not know (`Extra inputs are not permitted`), so axon never sends it. It has `top_k`, `reasoning_effort` (all seven levels in the SDK's type), and `random_seed` instead of `seed`. Of the other fields, that type has `metadata`, `min_tokens`, `repetition_penalty`, `prediction`, `prompt_mode`, `guardrails`, `prompt_cache_key`, `service_tier`, `watermarking` and `safe_prompt`, but not, for example, `store` or `user`. Whether the last chunk always carries `usage` is *unconfirmed*; without it axon estimates. `delta.content` can be an array of `text` and `thinking` chunks (*unconfirmed*). Rate-limit headers (*unconfirmed*) `x-ratelimit-remaining-req-minute` / `x-ratelimit-remaining-tokens-minute` plus `retry-after`.
    - `together`: `https://api.together.xyz/v1` — the official SDK and docs list no `stream_options`, so axon never sends it. Takes `reasoning_effort` `low`, `medium` and `high`, and `max` for some models; thinking is turned off with another field (`reasoning.enabled`). `429`/`503` + `retry-after`.
    - `fireworks`: `https://api.fireworks.ai/inference/v1` — supports `stream_options: { include_usage: true }` (on by default) and `reasoning_effort` (`none`, `low`, `medium`, `high`, `xhigh`, `max`; no `minimal`), `429` + `retry-after`.
    - `cerebras`: `https://api.cerebras.ai/v1` — supports `stream_options: { include_usage: true }` and `reasoning_effort` (all seven levels); headers (*unconfirmed*: the current docs name none) `x-ratelimit-remaining-requests-day`, `x-ratelimit-remaining-tokens-minute`, `x-ratelimit-reset-requests-day`, `x-ratelimit-reset-tokens-minute`, `retry-after`.
    - `abacus`: `https://routellm.abacus.ai/v1` — OpenAI-compatible `/chat/completions` and `/models`. Its docs list neither `stream_options`, `reasoning_effort`, `top_k` nor `seed`, and say that the final chunk carries `usage`, so axon sends none of the four.
    - `custom`: user-supplied `base_url` (checked by `axon-http`'s `AddressPolicy`) and optional `api_key`. Sends `stream_options: { include_usage: true }` **only** when the client asked for it (`request.include_usage`), because third-party OpenAI-compatible servers can reject unknown `stream_options`.
- **Earlier reasoning in a request, checked on 2027-01-01.** The providers take the reasoning text of earlier assistant messages under different names:
  - `reasoning_content`: DeepSeek and Fireworks (their docs), and most Together models (its schema takes `reasoning` too; models.dev names `reasoning_content` for 21 of 22 models).
  - `reasoning`: Groq (its SDK's request type) and Cerebras (its docs).
  - Mistral has no such field. It takes a chunk in `content`: `{"type": "thinking", "thinking": [{"type": "text", "text": "..."}]}`, whose `signature` is optional (its SDK), and refuses unknown fields.
  - Abacus documents nothing.
  - DeepSeek in thinking mode, which is its default, answers 400 to a request with `tools` when an assistant message lacks its `reasoning_content`, also for a turn without a tool call. `reasoning_effort: "none"` turns thinking off.
- **Groq puts reasoning into the answer by default** (its reasoning docs, 2027-01-01). `reasoning_format` is `raw` unless the request has tools or JSON mode, and `raw` writes `<think>` tags into `content`. `parsed` gives the `reasoning` field. `openai/gpt-oss-20b` and `openai/gpt-oss-120b` do not support the parameter and use that field anyway. It excludes `include_reasoning`.
- **DeepSeek in thinking mode refuses a forced tool choice** (its API reference, 2027-01-01): `tool_choice` `required` or a named tool is a 400 until thinking is off. Its `thinking` object (`{"type": "enabled"}` or `"disabled"`) wins over `reasoning_effort`, so a client's own `thinking` would undo a `none` from axon. No page names a model that refuses `none`: the API takes `deepseek-flash`, `deepseek-v4-pro` and the legacy names `deepseek-v4-flash` and `deepseek-v4-flash-vision-exp`, and its pricing page gives both current models a non-thinking mode. `deepseek-chat` and `deepseek-reasoner` were retired on 2026-07-24; `models.json` still has them, and no built-in alias uses them. Its `response_format` takes only `text` and `json_object`, although LiteLLM gives most of its models `supports_response_schema`. It documents no `seed`.
- **Groq refuses some fields** with a 400: `logprobs`, `top_logprobs`, `logit_bias`, `messages[].name`, and `n` other than 1 (its OpenAI compatibility page).
- **Reasoning effort levels per model, checked on 2027-01-01.** Providers refuse or silently change a level that the model lacks, so the levels must be known per model:
  - LiteLLM's file at the pinned commit has an optional `reasoning_effort_levels` array (values `none`, `minimal`, `low`, `medium`, `high`, `xhigh`, `max`; an empty array on some entries). None of axon's Groq, DeepSeek, Cerebras, Cloudflare, Cohere or OpenRouter models has it.
  - models.dev (`anomalyco/models.dev`, MIT) serves `https://models.dev/api.json` (7.6 MB): `<provider>.models.<id>.reasoning_options`, a list of `{type: "effort", values: [...]}`, `{type: "toggle"}` and `{type: "budget_tokens", ...}`. An empty list is common and says nothing. `values` can hold `default`, which is not a level. The file is live and has no pinned form: its repository holds TOML files with inheritance, and not the built JSON.
  - Together they give the levels of 159 of the 265 reasoning models in `models.json`. They disagree on 15: on Fireworks' Kimi models and on two of Together's, where models.dev has more levels.
  - `toggle` without `none` in `values` means `reasoning_effort: "none"` on DeepSeek and Fireworks (documented by both), and another request field on Together.
  - DeepSeek and Fireworks turn `medium` into `high` on models without `medium`.
  - models.dev lists `none` for 12 of Together's models, the steps of `auto` and `coder` among them. Together's docs list `none` for no model, and say that Kimi K3 takes an unsupported level without an error, so thinking would silently stay on.
  - Servers behind a `custom` URL differ, and no list of values covers them. vLLM takes `none` to `max`, and its docs say that efforts missing from its map pass through unchanged. llama.cpp gives any value except `none` to the model's template, which can answer 400. SGLang gives it to the template too, and documents no values. Ollama takes names that each model defines. Fireworks also takes integers and booleans. LM Studio documents no such field for Chat Completions.
- **OpenCode & Anthropic `/v1/models` formats read from source and docs on 2027-01-01** (Task 8 records what OpenCode really sends and corrects this list where it differs):
  - OpenCode (`@ai-sdk/openai-compatible`) sends `POST /v1/chat/completions` with `model`, `messages` (including `system`/`developer`, `user` text & `image_url`, `assistant` `tool_calls` & `reasoning_content`, `tool` results), `tools`, `tool_choice`, `stream: true`, `stream_options: { include_usage: true }`, and reads `delta.content`, `delta.reasoning_content`, `delta.tool_calls`, `finish_reason`, and the final `usage` chunk.
  - Anthropic `GET /v1/models` (when request carries `anthropic-version`) returns `{ "data": [{ "type": "model", "id": "...", "display_name": "...", "created_at": "..." }], "first_id": ... | null, "last_id": ... | null, "has_more": false }`.
- **Schema edit note:** `0001_InitialSchema.sql` is edited in place until the first release (`usage_events` table). Existing local `development` databases need `./db.sh drop development` with explicit user consent (recorded in the verification companion).

## Decisions

- **Error code for `RouteError::AnswerTooLarge`.** Contract 05 says *"A non-streamed answer over axon's own 32 MiB bound ends the call without a fallback; G5 gives it its error code"* and lists no separate code beyond `provider_failed` (502). `RouteError::AnswerTooLarge` therefore maps to `502` `ErrorCode::ProviderFailed` with fixed detail `"the provider answer exceeded the size limit"` and `x-should-retry: false` (so SDKs do not retry an oversized answer). Task 9 records this in Contract 05.
- **Format-aware gateway error envelopes in `normalize`.** `backend/crates/api/src/error.rs::normalize` inspects the request path and headers before invoking `next`:
  - A gateway path is `/v1` itself or starts with `/v1/`, so `/v10/x` is not one. The test for `anthropic-version` is one function that `normalize` and the handler of `GET /v1/models` share.
  - `GatewayEnvelope::Anthropic` when path is `/v1/messages` or (`/v1/models` and header `anthropic-version` is present): sets top-level `type` to `"error"`, adds `"error": { "type": <anthropic_type>, "message": <message> }`, and keeps all `Problem` fields (`title`, `status`, `code`, `request_id`, `detail`, `capability`, `resets_at`, `attempts`). For `context_length_exceeded`, `error.type` is `"invalid_request_error"` and `error.message` starts with `"prompt is too long"`.
  - `GatewayEnvelope::OpenAi` for every other `/v1/*` path (including `/v1/chat/completions`, `/v1/responses`, `/v1/models` without `anthropic-version`, and unmatched `/v1/*` 404/405): keeps `type: "urn:axon:problem:<code>"` and all `Problem` fields, and adds `"error": { "message": <detail or title>, "type": <openai_type>, "param": <field name for unsupported_parameter, else null>, "code": <openai_code> }`.
  - `GatewayEnvelope::Standard` for `/api/v1/*`, `/health`, `/ready`, `/docs`, `/api/openapi.json`: unchanged RFC 9457 `Problem` without `error`.
  - The types inside `error`, by axon's `code` first and then by status. Contract 05 fixes `error.code` and part of the Anthropic types; it says nothing of the OpenAI `type`, so this table is axon's choice, and Task 9 records it there:

    | axon's `code`, or the status | OpenAI `error.type` | Anthropic `error.type` |
    | --- | --- | --- |
    | `context_length_exceeded` | `invalid_request_error` | `invalid_request_error` |
    | `quota_exceeded` | `insufficient_quota` | `rate_limit_error` |
    | 401 | `authentication_error` | `authentication_error` |
    | 403 | `permission_error` | `permission_error` |
    | 404, `model_not_found` included | `invalid_request_error` | `not_found_error` |
    | 413 | `invalid_request_error` | `request_too_large` |
    | 429 | `rate_limit_error` | `rate_limit_error` |
    | Any other 4xx | `invalid_request_error` | `invalid_request_error` |
    | 500, 502 | `server_error` | `api_error` |
    | 503 | `server_error` | `overloaded_error` |
    | 504 | `server_error` | `timeout_error` |

  - Because `normalize` sits outside authentication, rate limiting, and body limits, every pre-handler error (401, 403, 404, 405, 413, 415, 429, 500) on `/v1/*` carries the format's `error` object automatically.
- **`Retry-After` and `x-should-retry` precision.** `ApiError` carries `should_retry: Option<bool>` (emitting `x-should-retry: false` when `Some(false)`). `retry_after_seconds()` chooses its default by `code`, not by status as today: `RateLimited` 1 s, `ServiceUnavailable` `UNAVAILABLE_RETRY`. `NoCapableProvider` and `QuotaExceeded` emit `Retry-After` **only** when `self.retry_after` is `Some`, and every other code never does. `respond` emits `x-should-retry: false` when `should_retry == Some(false)`. `QuotaExceeded` and `ProviderAuthFailed` always emit `x-should-retry: false`; `QuotaExceeded` also emits `Retry-After` computed from `resets_at`: `with_resets_at(at, now)` sets both. On the web client, `isTransientProblem` returns `false` for `quota_exceeded` and whenever `x-should-retry` is `"false"`.
- **`provider_rejected` sanitization.** `ApiError::from(RouteError::ProviderRejected { message })` trims control chars (`\r`, `\n`, `\t` -> space), redacts what looks like a secret token (`axk_...`, `sk-...`, `gsk_...`, `Bearer ...`, `key=...`, `api_key=...`, `token=...`), and truncates safely on a UTF-8 char boundary to 512 bytes (appending `"..."` when cut). It populates `detail` (and `error.message`) and is never written to logs. Patterns are not enough, because the keys of some providers have no prefix, and a member of a team must not see the key of its owner in an echoed error. So the router, which opened the key, first replaces every occurrence of that secret in a `ProviderError::Rejected` with `[REDACTED]` (an empty secret is skipped, since `str::replace` finds an empty text between all characters), for a call that fails at once and for a stream that fails later (Task 2). These two are the only redactors: a provider crate passes the raw text on in `Content`, cut to 4 KiB, whose `Debug` shows no text.
- **Time to send the body.** `/v1` has no 30 s limit, and the server limits only the time for the headers. A body that stalls would hold its concurrency slot for as long as the connection lives. The front door therefore gives the whole body 120 s, a constant like the keep-alive interval, and then answers 504 `request_timeout`, frees the slot and records no row.
- **`capability_unsupported` Codex hint.** When `capability == MissingCapability::HostedTool("web_search")`, `detail` is `"The model or provider does not support the hosted tool 'web_search'. In Codex, set web_search = \"disabled\" to turn it off."`.
- **Provider crate isolation & shared test suite.** Per Contract 01 item 9, `axon-provider-generic` and `axon-provider-groq` depend only on `axon-core`, `axon-http`, and `axon-router` — never on each other. What both need of the OpenAI Chat format (request builder, SSE and JSON parsers, error classifier, reset-time parser) lives once in `axon_router::openai_chat`. It is pure: bytes and JSON in, normalized types out, no HTTP types. What differs per provider is a field of its `ChatProfile`; header names stay in the provider crate. Task 5 adds the module to the ownership table of Contract 01. Both use `HttpClient::send_with_timeouts(req, CallTimeouts::default())` for streaming `call()` and bounded `send()` + `read_json_limit` for `check_key()` / `list_models()`. `axon-router` adds feature `provider-testkit` (Task 5; never enabled by `axon-api/testkit` or release builds). It reuses `mock_server` and `capture_logs` of `axon-http`'s testkit and hosts the shared compliance suite that `axon-provider-generic`, `axon-provider-groq`, and future G7/G12 providers all run against `wiremock`.
- **Earlier reasoning goes back in the form that each provider takes.** `ChatProfile.reasoning_history` is one of:
  - `Field(name)`: the text goes into that field of the assistant message.
  - `RequiredField(name)`: the same, for a provider that refuses a history without it. When the request has tools and any assistant message has no reasoning text (the client dropped it, or another model wrote the message), the call goes out with `reasoning_effort: "none"`, whatever the `EffortChoice`, and `reasoning_effort` is listed in `X-Gateway-Dropped-Params`, unless `none` was asked for. DeepSeek documents the 400 for thinking mode only, so an answer without thinking replaces a refused call.
  - `ThinkingChunks`: a `thinking` chunk in front of the text in `content`.
  - `Omitted`: left out, because no form is documented.
- **A forced tool choice turns DeepSeek's thinking off.** `ChatProfile.forced_tool_ends_thinking` is `true` for `deepseek` only. When `tool_choice` is `Required` or `Specific`, the call goes out with `reasoning_effort: "none"`, whatever the `EffortChoice`, and `reasoning_effort` is listed unless `none` was asked for, as for `RequiredField`. In both cases a `thinking` object that the client sent is left out and listed too, because DeepSeek follows it and not `reasoning_effort`.
- **Groq is asked for parsed reasoning.** The Groq crate adds `reasoning_format: "parsed"` for the reasoning models of its docs that take it: `qwen/qwen3.8-27b`, `minimaxai/minimax-m2.7` and `meta-models/muse-spark-open`. Any other model gets no such field. A `reasoning_format` or `include_reasoning` that the client sent goes out instead, and then axon adds nothing.
- **Fields that axon does not know, per provider.** Speaking the same format does not mean taking every field. `ChatProfile.extra_fields` is `All`, `Except(names)` or `Only(names)`. What a provider does not take is left out and listed, since a refusal would also stop an alias.
- **Reasoning effort per model.** `ModelCapabilities.reasoning_efforts: Option<ReasoningEfforts>` holds the levels that a model takes. `None` is unknown; an empty set means that the model takes no level. The router looks it up with the other capabilities of a step, so each step of an alias gets its own level. `ReasoningEfforts::choose(level)` decides what is sent:
  1. A level that the model takes goes out unchanged.
  2. `none` without an equivalent is dropped, and never replaced by a level that reasons. A level that reasons is never replaced by `none`.
  3. `medium` becomes `high` when the model has `high`, as DeepSeek and Fireworks do themselves.
  4. Any other level becomes the next lower one, or the lowest one that reasons when there is none below. Without any, it is dropped.

  A dropped setting is listed in `X-Gateway-Dropped-Params` as `reasoning_effort`; a changed level is not listed. A model whose `reasoning` is `false` counts as taking no level.
- **The router chooses the effort, a provider only sends it.** `Provider::call` gets one `EffortChoice`: nothing was asked, a level that the model takes, a value to send as it is, a dropped setting, or a level whose fit is unknown. Only for the last one does the provider use its own table. The levels of a step come from the first of these that has any: the key's dictionary for the model, the key's dictionary for the provider, the catalog.
- **Effort levels defined on a key.** A key has optional `settings`, which an owner can give when connecting the provider, or add, edit and delete later. They hold dictionaries of effort levels, one for the provider and one per model:
  ```json
  {
    "reasoning_efforts": { "low": null, "high": null },
    "models": {
      "qwen3-32b": { "reasoning_efforts": { "none": false, "high": 8192, "ultra": null } }
    }
  }
  ```
  - The key of an entry is the name of a level: one of the seven, or any name of the owner's own. The value is what the provider gets in `reasoning_effort`, and is a text, a number or a boolean. Objects and arrays are refused: no server that was checked takes them in this field. Without a value (`null`), the name itself is sent: `ultra` above goes out as `"ultra"`.
  - A request finds its level by name, exactly as written. When the name is not in the dictionary and is one of the seven, the four rules above choose among those of the seven that are: `medium` on `qwen3-32b` becomes `high`, and the provider gets the number `8192`. An owner's own name is never chosen in place of another level.
  - Both dictionaries work for every provider with a key, so an owner can correct any mapping of axon's. A dictionary replaces what it overrides and is not merged with it: an entry for a model wins over the dictionary of the provider, which wins over the catalog for every model without an entry. An empty dictionary means that no level is taken. Deleting the dictionary brings the next source back.
  - Bounds: 200 models, ids as `clean_model_id` takes them; 32 levels in a dictionary; names of 1 to 64 characters after trimming, without control characters, unique in their dictionary; texts as values with the same bounds as names. An unknown field is refused. axon does not judge the values: only the server behind the key knows them. Only the API type refuses an unknown field. The type that reads the database ignores it, so an older process still reads a key after a later release adds a setting.
  - Settings are no credential. A change does not check the key again, does not raise `revision` (which would reset circuits and the cached model list), and works while the provider is turned off. Of two changes at once the last one wins, as for the label. Members of a team who are not owners see `null`, as for `config`.
  - `PATCH` replaces the whole object, and `{}` clears it.
  - The editor comes with the key screens of G10 and G11 (Contract 05, *Web and Flutter*). It starts from the levels in effect, so `reasoning_efforts` of a catalog model is in the API from Task 4 on.
- **An effort that axon does not know.** `reasoning_effort` in a request can be a text, a number or a boolean outside the seven levels (`"ultra"`, `8192`, `true`). When the step's dictionary has an entry with that text as its name, the entry's value is sent, whatever the provider. Otherwise a step gets it exactly as it came when its provider declares `ProviderCapabilities.any_effort_value`: `custom` in this phase, and `ollama` in G7, whose models define names of their own and which has no key to hold a dictionary. For a concrete model of any other provider it is 422 `validation_failed` with `error.param = "reasoning_effort"`, before any provider is called. In an alias, a step of another provider drops it and lists it, so a mixed alias still works. An object, an array, or a text that is empty, longer than 64 characters or has control characters is 422 for every model.
- **Reasoning effort of an unknown model.** When neither the key nor the catalog gives the levels, the function in `ChatProfile.reasoning_effort` decides per provider: a level that the provider documents for any of its models goes out unchanged, and one that it documents for none goes out as the nearest that it has, or is dropped. Such a model can still answer 400 `provider_rejected`. There is no second try without the setting: a provider never retries, and a step is tried once per call (Contract 05).
- **Where the levels come from.** In order, the last one wins: LiteLLM's `reasoning_effort_levels` in `models.json`; `backend/catalog/reasoning_efforts.json`, an extract of models.dev; `reasoning_efforts` in `overrides.toml`. The extract is a file of its own because models.dev cannot be pinned to a commit: it is written only by `cargo xtask catalog --efforts` and carries the date of the download, so a plain `cargo xtask catalog` stays reproducible. An empty list means unknown in both sources, and "takes no level" in an override. `parse_models_dev_efforts` leaves out `none` for `together`, whose docs do not have it, so it is dropped and listed instead of ignored by the provider. When the database holds a newer refresh, the startup writes the levels of the extract to the rows that exist, and then the overrides. Task 4 adds them to the capabilities in the API, for the editor of the key's levels.
- **Feature gates on `axon-server` and `axon`.** `axon-server` defines `default = []`, `provider-generic = ["dep:axon-provider-generic"]`, and `provider-groq = ["dep:axon-provider-groq"]`. `axon` defines `provider-generic = ["axon-server?/provider-generic"]`, `provider-groq = ["axon-server?/provider-groq"]`, and `server = ["dep:axon-server", "provider-generic", "provider-groq"]`. `axon-server::boot::start` builds its `ProviderRegistry` via `default_registry(&settings.http, &settings.gateway, clock)`, registering whichever `provider-*` features are compiled in.
- **`usage_events` schema, lock order, and async writer.** `usage_events` stores `id`, `occurred_at` (when the call was admitted, from the `Clock`, not when the row was written), `actor_id` (`REFERENCES users`), `owner_id` (`REFERENCES owners ON DELETE CASCADE`), `front_door`, `requested_model`, `provider_id` (nullable), `model_id` (nullable), `input_tokens`, `output_tokens`, `cached_input_tokens`, `tokens_estimated`, `ttft_ms` (nullable), `total_ms`, `steps_tried`, `outcome` (`succeeded`, `failed`, `canceled`), and `error_code` (nullable) — never prompt or response content. `users::delete` locks `usage_events WHERE actor_id = $1 ORDER BY id FOR UPDATE` and updates `actor_id = TOMBSTONE_USER_ID` (4th in the row lock order after `routes`); `teams::delete` locks `usage_events WHERE owner_id = $1 ORDER BY id FOR UPDATE` after `routes` so concurrent user + team deletion cannot deadlock. `axon-api` writes rows asynchronously via a bounded `mpsc` channel (capacity `4096`) drained by a background task (`UsageWriterHandle`), and `Running::shutdown` awaits `usage_writer.drain()` after HTTP listeners stop and before `pool.close()`.
- **`flush` and `drain` are two operations.** `UsageWriterHandle::flush(&self)` sends a marker through the channel and returns once every row queued before it is written. Tests use it while the app lives, because the router of a `TestApp` holds a `UsageRecorder` for its whole life. `UsageWriterHandle::drain(self)` returns once every `UsageRecorder` is gone and the queue is empty, so it also catches the rows of connections that were just cut; only the shutdown uses it. The handle keeps a `WeakSender`, since a strong one would keep the channel open and `drain` would never end.
- **A row that cannot be written.** The writer never stops on a database error. On a foreign key violation (SQLSTATE `23503`: the user or the team was deleted during the call) it tries once more with `TOMBSTONE_USER_ID` as the actor. A second violation means that the owner is gone, and the row with it: it is dropped with a `debug` line. Any other error is a `warn` without row values, and the row is lost.
- **Time for the drain.** One open stream makes the listener wait use up the whole shutdown deadline. `Running::shutdown` therefore reserves `reserve = min(2 s, shutdown_timeout / 4)` at the end. `axum-server` gets `shutdown_timeout - reserve` as its grace period and cuts the connections that still run when it ends. axon waits for the listeners `reserve / 4` longer than that: with the same deadline for both, axon's own wait could end first and log an abandoned listener that was about to finish. The rest is for the drain and the pool, so the cut streams record `canceled` in time.
- **Every admitted call records one row.** A call is admitted once it holds its concurrency slot and its body is parsed. From then on an `AdmittedCall` guard owns the slot, the usage recorder and the `RouteProgress`. `finish(...)` records the outcome; a drop without it records `canceled`. So a client that leaves before the first chunk, or during a non-streamed call, still gives a row: axum drops the handler, and with it the guard. Such a row has the steps tried so far, no provider, no `ttft_ms`, zero tokens and `tokens_estimated = false`. A stream canceled after its first chunk records the provider's usage, or estimates.
- **Length of a model name.** `model` must be 1 to 300 characters without control characters, else 422 `validation_failed` before admission. `usage_events.requested_model` has the same bound: `provider/` in front of a 200-character model id does not fit in 200.
- **Request fields without a place in the normalized model.** `n` above 1, `audio`, `modalities` other than text, and the legacy `functions` and `function_call` answer 400 `unsupported_parameter`, with the field's name in `detail` and in `error.param`: the answer could not carry their result. `n: 0` is 422 `validation_failed`. `logprobs: true` and `top_logprobs` are left out and listed in `X-Gateway-Dropped-Params`, in one sorted list without duplicates with what the router reports. A content part of an unknown type (`input_audio`, for example) is 422 `validation_failed`, because content is never dropped.
- **Errors after the first chunk.** The SSE error event carries the same `error` object as the matching HTTP error: a provider's `Err(ProviderError)` is mapped to the `RouteError` of a concrete model and through `ApiError::from`. `StreamEvent::Error` becomes `provider_failed` with its fixed title; the provider's `code` and `message` are neither sent nor logged. `usage_events.error_code` holds the same axon code.
- **One task owns a streamed call.** When a client stops reading, the server stops polling the response body, and with it every limit that the router's stream checks: the provider call and the slot would stay open until the connection dies. So the body does not drive the call. A task per stream, spawned once `route_recorded` has returned a stream, owns the provider's stream, the `AdmittedCall` and the counts, and sends events to the body through a bounded channel. No other code ends the call or records its row, so there is no lock and no race.
  - The whole loop runs inside one `timeout_at` of `gateway.total_timeout` after the admission. It covers a silent provider and a client that stops reading, because a blocked send counts too. The row is then `failed` with `provider_timeout`, as for any call that reaches this limit, or `succeeded` after the `Finish`.
  - The loop also waits for `Sender::closed()`, while it reads and while it sends. A client that leaves drops the receiver, and the task drops the provider's stream at once. So does a connection that the shutdown cuts, which is why the drain can wait for these tasks: each one ends and drops its `UsageRecorder`.
  - The channel has two places. One is reserved at the start with an `OwnedPermit` for the end of the stream, so a client that reads on after the limit still gets the matching end: the error event without `[DONE]`, or after the `Finish` the usage chunk (when asked for) and `[DONE]`. When the limit comes while the `Finish` still waits for its place, the end carries it too, so the client does not miss the `finish_reason`. The other place holds one event, so a slow client still slows the provider.
  - A task that panics drops the `AdmittedCall`, which records `canceled`, and the body ends without `[DONE]`.
  - The client's connection itself stays open after the limit, with only what it had buffered. Collected calls need no task: they release the slot before the answer is sent.
- **The end of a stream.** An answer is complete at its `Finish`. The front door then waits for the usage until it arrives, the stream closes or 2 s pass, whichever is first, ignores any later error or silence, and ends with the usage chunk (when asked for) and `[DONE]`; the outcome is `succeeded`, also when the client leaves after the `Finish`. This is what the router does for collected answers (`TRAILING_USAGE_WAIT`, which becomes `pub`); its `collect_trailing_usage` goes on reading after the usage today, and Task 2 makes it stop there. When one chunk carries both, `ChatStreamParser` emits `Finish` before `Usage`. So only a usage that comes with or after the finish ends the wait. A usage from before the finish can be a running count that the final one replaces, so it does not end it.
- **Values the contract leaves open.** `ProblemAttempt.reason` is `AttemptReason::as_str`: `unknown_provider`, `personal_only`, `provider_disabled`, `no_key`, `key_auth_failed`, `capability_unsupported`, `context_too_small`, `no_active_session`, `circuit_open`, `rate_limited`, `model_not_found`, `provider_failed`, `provider_timeout`, `stream_error`. axon knows no release date of a model, so `GET /v1/models` answers `created: 0` (OpenAI) and `created_at: "1970-01-01T00:00:00Z"` (Anthropic). `X-Gateway-*` values percent-encode every byte outside visible ASCII, and `%`, `,` and `;` in ids and names, because a model id may hold any of them; a value never fails the response. `X-Gateway-Dropped-Params` holds whole names only, so no percent escape is cut. The whole value, its end included, is at most 4096 bytes: when names are left over, it ends with `,...`, or is just `...` when not even the first name fits.
- **`GatewayRouter::route_recorded` and `ttft`.** `GatewayRouter::route` keeps its existing signature for G4 tests and delegates to `GatewayRouter::route_recorded(scope, request, &RouteProgress) -> Result<RouteResult, RouteError>`. `RouteProgress` is a cloneable counter of the steps tried. The caller holds it, so the count survives a call that is dropped halfway, which a value in the returned error would not. `ttft` runs from the start of `route_recorded`, and not from the start of the step that serves, so the time of a fallback counts and `ttft_ms` is never above `total_ms`. `RoutedStream` gains `dropped_params: Vec<String>` and `ttft: Duration`; `RoutedResponse` gains `dropped_params: Vec<String>` and `ttft: Option<Duration>`.
- **Output token estimation when provider reports none.** `axon_core::gateway::estimate_response_tokens(&[ContentPart])` adds up the bytes of text, reasoning, and tool-call names and arguments and divides once (`bytes.div_ceil(4)`), for non-streamed calls. The task of a streamed call counts the same bytes, the name of each `ToolCallStart` included, and divides once at the end. So the same answer gives the same estimate streamed or not, and both streamed (`include_usage: true` final chunk + `usage_events`) and non-streamed calls report `tokens_estimated = true` when a provider omits usage.
- **Work branch for execution.** Planning stays on `stage`. Before the first code edit (Task 1 Step 1), switch to `feat/g5-first-front-door` from `stage`.

## Global Constraints

- Tests are scoped to what each task touches; full workspace, web, Flutter, bridge, and Docker/script checks run in Task 9. Every Rust task runs `cargo fmt --check` and `cargo clippy --workspace --all-targets --all-features -- -D warnings` before its commit.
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
| A request to `/v1/chat/completions` or `/v1/models` fails *before* the handler runs (missing/invalid bearer or `x-api-key`, body exceeding `gateway.max_body_bytes`, rate limit hit, or `X-Axon-Owner` sent with a gateway token) | The response carries both RFC 9457 `Problem` fields and the format-native `error` object (OpenAI `{message, type, param, code}` or Anthropic `type: "error"` + `{type, message}` when `anthropic-version` is set on `/v1/models`), with `x-request-id` and CORS headers | Task 7, `gateway_pre_handler_errors_carry_format_envelopes` |
| A streaming `/v1/chat/completions` client disconnects mid-stream (drops the response body), or the provider is silent for longer than the keep-alive interval, or fails after the first content chunk, or finishes its answer but never closes the stream | Disconnecting immediately drops the upstream `ProviderStream`, releases the user's `ConcurrencyTracker` slot, and records one `usage_events` row with `outcome = 'canceled'`; silence emits `: keep-alive` comments; post-first-chunk failure emits an OpenAI error SSE event with no unsanitized provider text, ends without `[DONE]`, and records `outcome = 'failed'`; a finished answer ends with `[DONE]` within about 2 s and records `succeeded` | Task 8, `stream_disconnect_cancels_upstream_releases_slot_and_records_canceled`, `stream_emits_keep_alive_during_silence`, `stream_post_first_chunk_error_emits_error_event_without_done`, `stream_ends_with_done_when_the_provider_stays_open_after_finish` |
| A client disconnects before the first chunk, or during a non-streamed call; or the server shuts down while a stream is open | One `usage_events` row with `outcome = 'canceled'` and the steps tried so far, and the slot is free again; the shutdown stays inside `server.shutdown_timeout` | Task 8, `disconnect_before_the_answer_records_canceled`; Task 9, `shutdown_records_an_open_stream_as_canceled` |
| A user or a team is deleted while one of its calls is in flight | The row of a team call is written with `actor_id = TOMBSTONE_USER_ID`; a row whose owner is gone is dropped; the writer goes on with the next row | Task 7, `rows_of_a_deleted_user_or_team_are_tombstoned_or_dropped` |
| The requested model is `custom/` plus a 200-character id, is longer than 300 characters, or holds a NUL or non-ASCII characters | The first is served and recorded; an overlong name or a control character is 422 before admission; non-ASCII ids arrive percent-encoded in the `X-Gateway-*` headers | Task 8, `model_names_are_bounded_recorded_and_safe_in_headers` |
| A `/v1/chat/completions` caller omits `stream_options.include_usage` vs sets `include_usage: true` against a provider that reports no usage (and against `custom` vs a preset) | `custom` forwards `stream_options` only when the client asked for it; `deepseek`, `fireworks` and `cerebras` always send it; `mistral`, `together` and `abacus` never do; `/v1/chat/completions` emits the final `usage` chunk only when the client asked for it, using axon's estimate when the provider reported none, and `usage_events` always records `tokens_estimated = true` | Task 5, `stream_options_follow_each_preset`; Task 8, `streaming_usage_chunk_respects_include_usage_and_estimates_missing_usage` |
| A user who made personal and team `/v1/chat/completions` calls is deleted, concurrently with team deletion | Personal `usage_events` cascade with the user's owner; team `usage_events` stay with `actor_id = TOMBSTONE_USER_ID`; lock ordering (`team_invites` -> `provider_credentials` -> `routes` -> `usage_events` in id order) prevents deadlocks | Task 2, `deleting_user_cascades_personal_usage_and_tombstones_team_usage`, `team_and_user_deletions_lock_usage_events_in_order` |
| A request asks for a reasoning effort that the model does not take (`xhigh` or `none` on Groq's `gpt-oss-120b`, `medium` on a model with `low`, `high` and `max`), alone or as a step of an alias | The level that the model takes is sent, chosen per step; `none` is dropped and listed, and never becomes a level that reasons; a model with unknown levels gets the provider's table | Task 3, `choose_follows_the_rules_for_every_set_and_level`, `each_step_gets_the_levels_of_its_own_model`; Task 6, `groq_maps_reasoning_effort` |
| A key defines levels for the provider and for one model, with texts, numbers, booleans and no value, some under names of the owner's own; a request asks for a defined level, for one that is not defined, or for a value that axon does not know | The model's dictionary wins over the provider's, which wins over the catalog; the value arrives with its JSON type, or the name when there is none; an undefined standard level becomes a defined one by the rules and never an own name; an unknown value goes to `custom` as it came, is 422 on another provider's concrete model, and is dropped and listed on another provider's alias step | Task 4, `key_settings_choose_the_value_of_each_step`; Task 5, `custom_sends_effort_values_with_their_type`; Task 8, `unknown_effort_values_reach_custom_only` |
| Two team owners change a key at once, one its settings and one its secret, or the settings of an `auth_failed` key change | The secret's change is not refused or lost; the settings change runs no check and leaves `status` and `revision` alone; a member who is not an owner sees `settings: null` | Task 4, `settings_change_without_a_check_or_a_new_revision` |
| A thread with earlier reasoning and tool calls goes to each provider; on DeepSeek, one assistant message has no reasoning | Each provider gets the reasoning in its own form, and none gets a field that it refuses; DeepSeek is called with thinking off, and `reasoning_effort` is listed | Task 5, `reasoning_history_follows_each_preset`, `deepseek_turns_thinking_off_when_reasoning_is_lost`; Task 6, `groq_sends_earlier_reasoning_as_reasoning` |
| A request forces a tool on DeepSeek, or asks it for a JSON schema | The forced call goes out with thinking off, and `reasoning_effort` is listed; the schema is a missing capability, so an alias moves on and a concrete model is 422 | Task 5, `deepseek_turns_thinking_off_for_a_forced_tool`; Task 3, `deepseek_models_take_no_json_schema` |
| A request without tools goes to a reasoning model on Groq | The reasoning arrives as reasoning and never as `<think>` text in the answer; `gpt-oss` models do not get the parameter | Task 6, `groq_asks_for_parsed_reasoning` |
| A provider answers the check of a key with an error that says nothing about the key, such as a 405 for `GET /models` | The key is saved as `unchecked`, and a recheck does not mark it `auth_failed` | Task 5, `a_check_fails_a_key_only_when_it_is_refused` |
| A client sends `store`, `user` or `metadata` to Mistral | Only the fields that Mistral has are sent; the others are listed, and the call is not refused | Task 5, `extra_fields_follow_each_preset` |
| A client sends the headers and a part of the body, and then nothing | 504 `request_timeout` with the format's `error` object, the slot is free again, and no row is recorded | Task 8, `a_stalled_body_frees_its_slot` |
| A client keeps its connection open but stops reading the stream, before or after the `Finish` | At `gateway.total_timeout` the provider call is canceled, the slot is free and one row is recorded: `failed` with `provider_timeout`, or `succeeded` after the `Finish` | Task 8, `a_client_that_stops_reading_is_ended_at_the_total_timeout` |
| A provider whose keys have no prefix repeats the key in its error, at once or in the middle of a stream | The client never sees the key | Task 2, `a_rejected_message_never_holds_the_key_of_the_call` |
| A provider returns `400` or `413` with a context-length error, or returns a `400` error message containing a leaked API key (`gsk_...` / `sk-...`) or multi-kilobyte payload | Context length maps to `400 context_length_exceeded` (never falling back on an alias; Anthropic envelope starts `error.message` with `"prompt is too long"`); rejected messages are truncated to 512 bytes, redacted of secrets, never logged, and never trigger alias fallback | Task 6, `groq_maps_400_and_413_context_and_rate_limits`; Task 7, `provider_rejected_redacts_secrets_and_truncates` |
| A non-streaming provider returns an answer larger than 32 MiB (`RouteError::AnswerTooLarge`) or an alias hits a shared missing `web_search` hosted tool | `AnswerTooLarge` ends without fallback and answers `502 provider_failed` with `x-should-retry: false`; `web_search` answers `422 capability_unsupported` with `capability: "web_search"` and a `detail` naming `web_search = "disabled"` | Task 7, `route_error_mapping_covers_answer_too_large_and_web_search_hint` |
| A team gateway token or `X-Axon-Owner` calls `GET /v1/models` or `POST /v1/chat/completions` while the user also has personal keys and routes | `GET /v1/models` and `/v1/chat/completions` expose and use strictly the resolved owner's aliases and usable providers; personal keys never appear in a team call and vice versa | Task 7, `gateway_models_isolates_owners_and_supports_openai_and_anthropic`; Task 8, `chat_completions_enforces_owner_isolation_and_fallback_headers` |

## File Structure

| File | Responsibility |
| --- | --- |
| `backend/Cargo.toml` | Adds `crates/providers/generic` and `crates/providers/groq` workspace members, and in Task 9, with the first crate that uses them, their `[workspace.dependencies]` entries |
| `backend/crates/core/src/{gateway/mod.rs,gateway/capabilities.rs,wire/enums.rs,wire/problem.rs,wire/mod.rs}`, `tests/wire.rs` | 7 new gateway `ErrorCode`s, `ProblemAttempt`, structured `Problem` fields (`capability`, `resets_at`, `attempts`), `WireFormat::as_str`, `estimate_response_tokens` |
| `backend/catalog/{reasoning_efforts.json,overrides.toml}`, `backend/xtask/src/catalog.rs`, `backend/crates/core/src/gateway/{capabilities,request}.rs`, `backend/crates/data/src/models.rs`, `backend/crates/router/src/{catalog,provider,routing,fake}.rs`, `.gitattributes`, `THIRD_PARTY_NOTICES.md` | The reasoning effort levels of each model: their sources, the `models` column, `ReasoningEfforts::choose`, the `EffortChoice` argument of `Provider::call`, and `ProviderCapabilities::any_effort_value` |
| `backend/crates/core/src/{gateway/effort.rs,wire/{keys,routes}.rs}`, `backend/crates/data/src/credentials.rs`, `backend/crates/keys/src/store.rs`, `backend/crates/router/src/{keys,routing}.rs`, `backend/crates/api/src/{convert,routes/keys}.rs` | `settings` of a key: the `provider_credentials.settings` column, its validation, its fields in the key API, and its use in routing; the catalog's levels in the API |
| `backend/crates/config/src/{settings,validate}.rs`, `backend/config/default.toml`, `tests/{load,validate}.rs`, `docs/configuration.md` | `gateway.max_body_bytes` (32 MiB) and `gateway.max_concurrent_calls` (32) settings, validation, and docs |
| `backend/crates/data/migrations/0001_InitialSchema.sql`, `src/{lib,usage_events,users,teams}.rs`, `tests/repos/{main,schema,usage_events,users,teams}.rs`, `backend/.sqlx/**` | `usage_events` table, `UsageOutcome`, `insert`/`list_for_owner`, user-deletion tombstoning, team-deletion lock order, and regenerated SQLx cache |
| `backend/crates/router/Cargo.toml`, `src/{lib,provider,fake,models,routing,openai_chat,provider_testkit}.rs`, `tests/{routes_and_models,routing,openai_chat}.rs` | `dropped_params` & `ttft` propagation, `GatewayRouter::route_recorded` and `RouteProgress`, the redaction of the opened key, `ModelCatalog::list_for_gateway`, the shared OpenAI Chat wire module, and shared `provider-testkit` compliance suite |
| `backend/crates/{client/src/{client,session},cli/src/output}.rs`, `app/rust/src/tests.rs` | The new `Problem` fields in existing test literals |
| `backend/crates/http/{Cargo.toml,src/{lib,sse}.rs}` | `SseStream::into_stream` |
| `backend/crates/providers/generic/{Cargo.toml,src/{lib,presets,rate_limit}.rs,tests/suite.rs}` | `axon-provider-generic`: `deepseek`, `mistral`, `together`, `fireworks`, `cerebras`, `abacus`, `custom` providers + compliance tests |
| `backend/crates/providers/groq/{Cargo.toml,src/{lib,rate_limit}.rs,tests/suite.rs}` | `axon-provider-groq`: Groq native OpenAI-compatible provider (compound reset durations, `delta.reasoning`, `x_groq.usage`, `413` mapping, `context_window`) + compliance tests |
| `backend/crates/api/{Cargo.toml,src/{lib,error,state,openapi,usage,testkit,layers/{mod,concurrency},routes/{mod,gateway/{mod,call,models,chat_completions/{mod,request,response}}}}.rs}`, `tests/{fixtures/opencode/*.json,api/{main,layers,properties,openapi,gateway_errors,gateway_models,chat_completions}.rs}` | Gateway error envelopes, `ConcurrencyTracker`, `UsageRecorder`/`UsageWriterHandle`, the `AdmittedCall` guard and gateway headers that G6's front doors reuse, CORS updates, `GET /v1/models`, `POST /v1/chat/completions`, OpenCode fixtures, golden stream tests, OpenAPI updates |
| `backend/crates/server/{Cargo.toml,src/boot.rs}`, `backend/crates/axon/Cargo.toml`, `backend/crates/server/tests/server/serve.rs` | `provider-generic`/`provider-groq` feature gates, `default_registry`, shutdown usage drain, and end-to-end server tests |
| `backend/openapi.json`, `web/src/{api/{schema.d.ts,problem.ts,problem.test.ts,query-client.test.ts},i18n/locales/en-US.json}`, `app/{rust/{Cargo.lock,src/{api/types.rs,frb_generated.rs}},lib/{bridge/**,ui/widgets/problem_alert.dart,l10n/{app_en.arb,generated/**}}}` | Synced OpenAPI, TypeScript types, web retry policy & translations, Flutter bridge mirror, `ProblemAlert`, l10n, and lockfile |
| `.github/workflows/ci.yml`, `tests/scripts/test_ci.sh` | The `axon-server` tests with its provider features in CI |
| `docker/shared/nginx/app.conf`, `backend/crates/config/tests/load.rs`, `docs/{deployment,security,contracts/01. Vision and architecture,contracts/05. Gateway and providers}.md`, `AGENTS.md`, `README.md`, `CONTEXT.md`, `docs/plans/2027-01-01-g5-first-front-door-verification-done.md` | Nginx `/v1/` body limit & read timeout with the test that keeps them above the gateway limits, proxy & security docs, contract updates, and G5 human verification companion |

---

### Task 1: Gateway `ErrorCode`s, `Problem` structured fields, gateway limit settings, and client sync (`axon-core`, `axon-config`, `axon-api`, `web/`, `app/`)

**Files:**
- Modify: `backend/crates/core/src/gateway/mod.rs`, `backend/crates/core/src/gateway/capabilities.rs`
- Modify: `backend/crates/core/src/wire/enums.rs`, `backend/crates/core/src/wire/problem.rs`, `backend/crates/core/src/wire/mod.rs`
- Modify: `backend/crates/config/src/settings.rs`, `backend/crates/config/src/validate.rs`, `backend/config/default.toml`, `docs/configuration.md`
- Modify: `backend/crates/api/src/error.rs` (update `ApiError` to `Cow<'static, str>` detail, structured fields, `should_retry`, and `describe` arms for the 7 new `ErrorCode`s so `--workspace` compiles cleanly at this commit)
- Modify: `web/src/api/problem.ts`, `web/src/api/problem.test.ts`, `web/src/api/query-client.test.ts`, `web/src/i18n/locales/en-US.json`
- Modify: `app/rust/src/api/types.rs`, `app/lib/ui/widgets/problem_alert.dart`, `app/lib/l10n/app_en.arb`
- Modify (the new fields in `Problem` literals): `backend/crates/client/src/{client,session}.rs`, `backend/crates/cli/src/output.rs`, `app/rust/src/tests.rs`
- Regenerate: `backend/openapi.json`, `web/src/api/schema.d.ts`, `app/rust/src/frb_generated.rs`, `app/lib/bridge/**`, `app/lib/l10n/generated/**`
- Test: `backend/crates/core/tests/wire.rs`, `backend/crates/config/tests/{load,validate}.rs`, `backend/crates/api/src/error.rs`, `web/src/api/{problem,query-client}.test.ts`, `app/test/widgets_test.dart`

**Interfaces:**
- Produces:
  - `axon_core::gateway::WireFormat::as_str(self) -> &'static str` (`"openai_chat"`, `"openai_responses"`, `"anthropic_messages"`)
  - `axon_core::gateway::estimate_response_tokens(parts: &[ContentPart]) -> u64`
  - `axon_core::wire::ErrorCode::{UnsupportedParameter, ContextLengthExceeded, ProviderRejected, ModelNotFound, CapabilityUnsupported, QuotaExceeded, NoCapableProvider}`
  - `axon_core::wire::{Problem, ProblemAttempt}` where `Problem` adds optional `capability: Option<String>`, `resets_at: Option<OffsetDateTime>` (RFC 3339), `attempts: Option<Vec<ProblemAttempt>>`
  - `axon_config::GatewaySettings::{max_body_bytes: usize, max_concurrent_calls: NonZeroU32}`
  - `axon_api::ApiError::{with_detail(impl Into<Cow<'static, str>>), with_capability(String), with_resets_at(OffsetDateTime, now: OffsetDateTime), with_attempts(Vec<ProblemAttempt>), with_should_retry(bool)}`

- [x] **Step 1: Switch to work branch**

Check `git status`. Changes to this plan and to contracts 01 and 05 that are not committed yet are planning work: commit them on `stage` first, so that no later `git add` of a contract mixes them into a code commit:
```bash
git add docs/plans/2027-01-01-g5-first-front-door.md "docs/contracts/01. Vision and architecture.md" "docs/contracts/05. Gateway and providers.md"
git commit -m "docs(g5): plan the first front door and the reasoning effort levels"
```
Then create work branch `feat/g5-first-front-door` from `stage`:
```bash
git switch -c feat/g5-first-front-door
```

- [x] **Step 2: Write failing tests for the new `ErrorCode`s, `Problem` structured fields, `estimate_response_tokens`, and config limits**

In `backend/crates/core/tests/wire.rs`:
- Add the 7 new `ErrorCode` variants to `known_values_round_trip` and assert their exact `snake_case` spellings (`"unsupported_parameter"`, `"context_length_exceeded"`, `"provider_rejected"`, `"model_not_found"`, `"capability_unsupported"`, `"quota_exceeded"`, `"no_capable_provider"`).
- Add `problem_structured_gateway_fields_round_trip_and_omit_when_none` asserting a `Problem` with `capability`, `resets_at` (RFC 3339 UTC), and `attempts: Some(vec![ProblemAttempt { provider_id, model_id, tried, reason }])` round-trips through JSON, and when `None` those keys are absent from serialized JSON.

In `backend/crates/core/tests/gateway_capabilities.rs`:
- Add `estimate_response_tokens_counts_text_reasoning_and_tool_calls` verifying `estimate_response_tokens` counts text, reasoning text, and tool call names/arguments/inputs, rounds once for all parts together, and does not panic on empty parts.

In `backend/crates/config/tests/load.rs` and `backend/crates/config/tests/validate.rs`:
- Extend `gateway_and_worker_defaults` to assert `settings.gateway.max_body_bytes == 33_554_432` and `settings.gateway.max_concurrent_calls.get() == 32`.
- Add validation test asserting `AXON__GATEWAY__MAX_BODY_BYTES=0` and `AXON__GATEWAY__MAX_CONCURRENT_CALLS=0` fail config loading naming the exact key.

Run: `cargo test -p axon-core --test wire --test gateway_capabilities && cargo test -p axon-config`
Expected: FAIL to compile (`ErrorCode::UnsupportedParameter` / `ProblemAttempt` / `max_body_bytes` not found).

- [x] **Step 3: Implement `axon-core` and `axon-config` additions + `docs/configuration.md`**

- `backend/crates/core/src/gateway/mod.rs`: add `WireFormat::as_str(self) -> &'static str` returning `"openai_chat"`, `"openai_responses"`, `"anthropic_messages"`.
- `backend/crates/core/src/gateway/capabilities.rs`: add `estimate_response_tokens(parts: &[ContentPart]) -> u64`, which adds up the bytes of `Text`, `Reasoning.text`, and `ToolCall` (`name` + `arguments`/`input`) and divides once by 4, rounded up, re-exported from `gateway/mod.rs`.
- `backend/crates/core/src/wire/enums.rs`: add the 7 `ErrorCode` variants (`UnsupportedParameter`, `ContextLengthExceeded`, `ProviderRejected`, `ModelNotFound`, `CapabilityUnsupported`, `QuotaExceeded`, `NoCapableProvider`).
- `backend/crates/core/src/wire/problem.rs` and `wire/mod.rs`: define and export `ProblemAttempt { pub provider_id: String, pub model_id: String, pub tried: bool, pub reason: String }` (`utoipa::ToSchema`), and add `capability: Option<String>`, `resets_at: Option<OffsetDateTime>` (`with = "time::serde::rfc3339::option"`), and `attempts: Option<Vec<ProblemAttempt>>` (all `#[serde(default, skip_serializing_if = "Option::is_none")]`) to `Problem`.
- `backend/crates/config/src/settings.rs`: add `pub max_body_bytes: usize` and `pub max_concurrent_calls: NonZeroU32` to `GatewaySettings`.
- `backend/crates/config/src/validate.rs`: reject `gateway.max_body_bytes == 0` with `"must be greater than 0"`.
- `backend/config/default.toml`: add `max_body_bytes = 33554432` and `max_concurrent_calls = 32` under `[gateway]`.
- `docs/configuration.md`: add rows for `gateway.max_body_bytes` (`AXON__GATEWAY__MAX_BODY_BYTES`, default `33554432`) and `gateway.max_concurrent_calls` (`AXON__GATEWAY__MAX_CONCURRENT_CALLS`, default `32`).

- [x] **Step 4: Update `axon-api` `ApiError` and sync `web/` and `app/`**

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
  - Make `retry_after_seconds` match on `self.code` as under **Decisions**, without a default for `NoCapableProvider` and `QuotaExceeded`. `with_resets_at(at, now)` also sets `retry_after` to `at - now` (at least 1 s), so `QuotaExceeded` needs no default of its own.
  - Emit `x-should-retry: false` whenever `self.should_retry == Some(false)` or `matches!(self.code, ErrorCode::ProviderAuthFailed | ErrorCode::QuotaExceeded)`.
  - Add unit tests in `error.rs` verifying `NoCapableProvider` with `with_should_retry(false)` and no `retry_after` omits `Retry-After` and sends `x-should-retry: false`, while `NoCapableProvider` with `retry_after` sends `Retry-After` and omits `x-should-retry: false`, and `QuotaExceeded` with `with_resets_at` 90 s ahead sends `Retry-After: 90`, `resets_at` and `x-should-retry: false`, and without `with_resets_at` no `Retry-After`.
- `web/src/api/problem.ts`, `web/src/api/problem.test.ts` and `web/src/api/query-client.test.ts`:
  - Parse `x-should-retry` header (`shouldRetry: boolean | null` on `ApiProblemError`), and make `isTransientProblem` return `false` when `problem.shouldRetry === false` or `problem.code === "quota_exceeded"` or `problem.code === "provider_auth_failed"`. In `ApiProblemInit` the field is optional (`shouldRetry?: boolean | null`, `null` when left out), because most places that build the error have no response.
  - Test the parsing of the header in `problem.test.ts`, and there also call `isTransientProblem` itself for `quota_exceeded` (429) and for `shouldRetry: false`: `shouldRetryQuery` refuses every 429 before it asks `isTransientProblem`, so a 429 through it would prove nothing. Add a 503 with `shouldRetry: false` to `query-client.test.ts`.
- `web/src/i18n/locales/en-US.json`, `app/rust/src/api/types.rs`, `app/lib/ui/widgets/problem_alert.dart`, `app/lib/l10n/app_en.arb`:
  - Mirror all 7 new `ErrorCode` variants and add clear US English error messages.
- Regenerate contracts and bindings:
  ```bash
  cd backend && cargo xtask openapi && cargo xtask bridge
  cd ../app && flutter gen-l10n --suppress-analytics
  ```

- [x] **Step 5: Run scoped tests and checks, then commit**

Run:
```bash
cd backend
cargo test -p axon-core --all-features
cargo test -p axon-config
cargo test -p axon-api --lib error::tests
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cd ../web && pnpm exec vitest run src/api/problem.test.ts src/api/query-client.test.ts && pnpm run typecheck
cd ../app && flutter analyze --suppress-analytics && flutter test test/widgets_test.dart --suppress-analytics
cd rust && cargo test --lib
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
  - `axon_router::RouteProgress` (`Clone + Default`, `steps_tried(&self) -> u32`)
  - `axon_router::GatewayRouter::route_recorded(&self, scope: OwnerScope, request: &GatewayRequest, progress: &RouteProgress) -> Result<RouteResult, RouteError>`
  - `axon_router::AttemptReason::as_str(&self) -> &'static str` (the wire values under **Decisions**)
  - `axon_router::ProviderError::AnswerTooLarge`, for an answer that a provider crate reads whole
  - `axon_router::TRAILING_USAGE_WAIT` (now `pub`)
  - `axon_router::ModelCatalog::list_for_gateway(&self, scope: OwnerScope, routes: &Routes) -> Result<Vec<GatewayModelEntry>, RouterError>` (returns owner's aliases + concrete `provider/model` entries for the owner's usable providers, including cached/best-effort `custom` default key models)

- [x] **Step 1: Add `usage_events` to `0001_InitialSchema.sql` and write failing `axon-data` tests**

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
    requested_model text NOT NULL CHECK (char_length(requested_model) BETWEEN 1 AND 300),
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
    error_code text CHECK (error_code <> ''),
    CHECK ((provider_id IS NULL) = (model_id IS NULL))
);
CREATE INDEX ON usage_events (owner_id, occurred_at);
CREATE INDEX ON usage_events (occurred_at);
CREATE INDEX ON usage_events (actor_id);
```

In `backend/crates/data/tests/repos/usage_events.rs` (and `main.rs`, `schema.rs`, `users.rs`, `teams.rs`):
- In `schema.rs`, add a case for each `CHECK` of `usage_events` to `checks_refuse_bad_values`, and a row of it to `deleting_an_owner_cascades`.
- Add `insert_and_list_usage_events_for_owner` verifying all fields round-trip (a given `occurred_at`, a 300-character `requested_model`, succeeded with tokens + `ttft_ms`, failed with `provider_id: None`, `model_id: None`, `ttft_ms: None`, `error_code: Some(...)`, canceled with `tokens_estimated: true`) and owner filtering isolates personal vs team rows.
- Add `deleting_user_cascades_personal_usage_and_tombstones_team_usage` (Review Focus) verifying personal `usage_events` are deleted and team `usage_events` remain with `actor_id == TOMBSTONE_USER_ID`.
- Add `team_and_user_deletions_lock_usage_events_in_order` (Review Focus) verifying concurrent `teams::delete` and `users::delete` for a former member who has team `usage_events` complete without deadlock.

Run: `./db.sh test -p axon-data --test repos`
Expected: FAIL (`usage_events` module not found).

- [x] **Step 2: Implement `axon_data::usage_events`, update `users::delete` and `teams::delete`, and run `./db.sh prepare`**

- Create `backend/crates/data/src/usage_events.rs` with `UsageOutcome::{Succeeded, Failed, Canceled}` (`as_str`/`FromStr`), `NewUsageEvent` (every column of the table, `occurred_at` included: the caller sets it), `UsageEventRow`, `insert(conn, &NewUsageEvent) -> Result<UsageEventRow, DataError>`, and `list_for_owner(conn, OwnerId, limit: i64) -> Result<Vec<UsageEventRow>, DataError>` (ordered `occurred_at DESC, id DESC`).
- In `backend/crates/data/src/users.rs::delete`, after re-pointing `routes`:
  - `SELECT id FROM usage_events WHERE actor_id = $1 ORDER BY id FOR UPDATE`
  - `UPDATE usage_events SET actor_id = $2 WHERE actor_id = $1` (to `TOMBSTONE_USER_ID`).
- In `backend/crates/data/src/teams.rs::delete`, after locking `routes`:
  - `SELECT id FROM usage_events WHERE owner_id = $1 ORDER BY id FOR UPDATE`.
- Update the lock-order doc comment in `backend/crates/data/src/lib.rs` (`team_invites` -> `provider_credentials` -> `routes` -> `usage_events`) and export `pub mod usage_events;`.
- Run `./db.sh prepare` and `./db.sh test -p axon-data --test repos`.
Expected: PASS.

- [x] **Step 3: Write failing tests for `dropped_params`, `ttft`, `route_recorded`, and `ModelCatalog::list_for_gateway`**

- In `backend/crates/router/tests/routing.rs`:
  - Add `route_recorded_propagates_dropped_params_ttft_and_steps_tried`:
    - Verifies `RoutedStream` and `RoutedResponse` return sorted deduplicated `dropped_params` from `ProviderCall` and non-zero/recorded `ttft`.
    - Verifies `RouteProgress::steps_tried` is 0 when every step is skipped, 1 after a first step that serves, and 2 when an alias tries two failing steps before timing out or returning `NoCapableProvider`.
    - Verifies it is 1 after the `route_recorded` future is dropped while the first step hangs.
  - Add `a_rejected_message_never_holds_the_key_of_the_call` (Review Focus): the key has no known prefix, and `FakeProvider` repeats it twice in a `Rejected`, from `call` itself, before the first content, in the middle of a stream, and in the middle of a collected answer. Each time the message holds `[REDACTED]` and the rest of the text, and never the key. A key without a secret, and one whose secret is empty, change nothing.
  - Add `an_answer_too_large_for_the_provider_crate_ends_the_call`: `ProviderError::AnswerTooLarge` from the first step of an alias gives `RouteError::AnswerTooLarge`, the second step is not called, and the circuit does not count it.
  - Add `attempt_reasons_have_stable_wire_values` (every variant) and `attempt_headers_encode_unsafe_ids` (a model id with `é`, a space, `,` and `;`).
- In the unit tests of `backend/crates/router/src/routing.rs` (paused time, no database):
  - Add `usage_after_the_finish_ends_the_wait`: `Finish`, `Usage`, then silence completes at once with that usage; `Usage`, `Finish`, `Usage` keeps the last one; `Usage`, `Finish`, then silence completes after `TRAILING_USAGE_WAIT` with the first one.
- In `backend/crates/router/tests/routes_and_models.rs`:
  - Add `list_for_gateway_returns_owner_aliases_and_usable_provider_models`:
    - Verifies personal vs team isolation, saved routes + usable built-in aliases (omitting built-in aliases with 0 usable steps), enabled providers with keys (or keyless) listed as `provider/model`, and disabled or keyless-unowned providers excluded.
    - Verifies a `custom` host that does not answer delays the list by about 2 s once, and not at all for the next 30 s.

Run: `./db.sh test -p axon-router`
Expected: FAIL to compile (`dropped_params` / `RouteProgress` / `list_for_gateway` not found).

- [x] **Step 4: Implement `axon-router` plumbing**

- `backend/crates/router/src/provider.rs`: add `pub dropped_params: Vec<String>` to `ProviderCall`, and `AnswerTooLarge` to `ProviderError`. `settle_failure` answers it like the router's own bound: `permit.answered()`, then `Stop(RouteError::AnswerTooLarge)`. `provider_failure` in `models.rs` maps it to `ProviderFailed`.
- `backend/crates/router/src/fake.rs`: add `dropped_params: Vec<String>` to `CallOutcome::Stream` (default empty in `CallOutcome::events` / `hang`, plus `CallOutcome::with_dropped_params`). `tests/routing.rs` builds the variant directly in six places, which need the field.
- `backend/crates/router/src/routing.rs`:
  - Add `pub dropped_params: Vec<String>` and `pub ttft: Duration` to `RoutedStream`; add `pub dropped_params: Vec<String>` and `pub ttft: Option<Duration>` to `RoutedResponse`.
  - Add `start: Instant`, the start of the call, to `Deadlines`, which `attempt_step` and the functions below it already get: `ttft` counts from it. A streamed call takes its `ttft` when `await_first_chunk` returns.
  - Capture `first_content_at: Option<Instant>` inside `collect_response` on the first content event so non-streamed calls compute `ttft = first_content_at.map(|at| at.saturating_duration_since(start))`.
  - Deduplicate and sort `dropped_params` before returning `RoutedStream` / `RoutedResponse`.
  - Add `pub struct RouteProgress(Arc<AtomicU32>)` and `route_recorded(&self, scope, request, progress)`. The counter goes up right before `attempt_step` invokes `provider.call`. Make `route` delegate to it with a fresh `RouteProgress`.
  - `collect_trailing_usage` returns after the first `Usage`.
  - In `attempt_step`, replace the opened secret in a `Rejected` with `[REDACTED]`: in the error of `provider.call`, and in the errors of its stream through one wrapper put around `ProviderCall.stream` before it is held, collected or passed on. The wrapper keeps the secret as a `SecretString` and is dropped with the call. Without a secret, or with an empty one, nothing is replaced.
  - Add `AttemptReason::as_str`, make `TRAILING_USAGE_WAIT` `pub`, and add `pub fn header_text(&str) -> String`, the percent-encoding of **Decisions**, which `StepAttempt::header_token` and `axon-api` both use.
- `backend/crates/router/src/models.rs`:
  - Add `GatewayModelEntry { pub id: String, pub display_name: Option<String>, pub owned_by: String, pub is_alias: bool }`.
  - Add `ModelCatalog::list_for_gateway(&self, scope: OwnerScope, routes: &Routes) -> Result<Vec<GatewayModelEntry>, RouterError>`:
    1. Calls `routes.list(scope)`: includes every saved route (`!route.built_in`) and every built-in alias with `!route.steps.is_empty()`, with `owned_by: "axon"`, `is_alias: true`.
    2. Loads enabled providers and `keys.providers_with_keys(scope)`. A provider is usable for `scope` when registered, enabled, `!personal_only || scope.is_personal()`, and (`key_fields.is_empty()` or in `owner_providers`).
    3. Includes catalog models (`list_catalog`) whose `provider_id` is usable, formatted `"{provider_id}/{model_id}"` with `owned_by: provider_id`, `is_alias: false`.
    4. If `"custom"` is usable, looks up the owner's default `"custom"` key (`keys.get_default(scope, "custom")`): if present and not `AuthFailed`, fetches `list_for_key` best-effort inside `GATEWAY_LIST_TIMEOUT` (2 s), ignores its errors so an unreachable custom host never fails `/v1/models`, remembers a failure by key id and revision for 30 s (as `OLLAMA_FAILURE_HOLD` does, in a map capped like the model cache), and adds `"custom/{model_id}"` entries.
    5. Returns aliases sorted by `id` first, then concrete models sorted by `id` (deduplicated).
- Re-export `RouteProgress`, `TRAILING_USAGE_WAIT`, `header_text` and `GatewayModelEntry` from `backend/crates/router/src/lib.rs`.

- [x] **Step 5: Run tests, lint, and commit**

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

### Task 3: Reasoning effort levels per model (`axon-core`, `axon-data`, `axon-router`, `xtask`)

**Files:**
- Create: `backend/crates/core/src/gateway/effort.rs`
- Modify: `backend/crates/core/src/gateway/{capabilities,request,mod}.rs`, `backend/crates/core/src/wire/routes.rs`
- Modify: `backend/crates/data/migrations/0001_InitialSchema.sql`, `backend/crates/data/src/models.rs`
- Modify: `backend/crates/router/src/{catalog,provider,routing,fake}.rs`
- Modify: `backend/xtask/src/catalog.rs`, `backend/xtask/src/main.rs` (`USAGE`), `backend/catalog/overrides.toml`, `.gitattributes`
- Modify: `THIRD_PARTY_NOTICES.md`, `AGENTS.md`, `CONTEXT.md`
- Create (written by `cargo xtask catalog --efforts`): `backend/catalog/reasoning_efforts.json`
- Regenerate: `backend/catalog/models.json`, `backend/.sqlx/**`
- Test: `backend/crates/core/tests/{gateway_capabilities,gateway_request}.rs`, `backend/crates/data/tests/repos/models.rs`, `backend/crates/router/tests/{catalog,routes_and_models,routing}.rs` (`routes_and_models.rs` has two `ModelCapabilities` without `..default()`), `backend/xtask/src/catalog.rs`

**Interfaces:**
- Produces:
  - `axon_core::gateway::ReasoningEffort::{ALL, as_str(self) -> &'static str}` and `FromStr` (`none`, `minimal`, `low`, `medium`, `high`, `xhigh`, `max`), with `Ord` in that order
  - `axon_core::gateway::ReasoningEfforts` (`Copy`, a bit set, so that `ModelCapabilities` stays `Copy`): `EMPTY`, `FromIterator<ReasoningEffort>`, `iter`, `contains`, `choose(self, ReasoningEffort) -> Option<ReasoningEffort>`
  - `axon_core::gateway::ModelCapabilities::reasoning_efforts: Option<ReasoningEfforts>`
  - `axon_core::gateway::EffortValue::{Text(String), Number(serde_json::Number), Bool(bool)}`, serialized as the bare JSON value; an object, an array and `null` do not parse; its `Debug` shows the kind and never the value
  - `axon_core::gateway::RequestedEffort::{Level(ReasoningEffort), Other(EffortValue)}`, with `from_json(&serde_json::Value) -> Option<Self>`; `ReasoningSettings.effort` becomes `Option<RequestedEffort>`
  - `axon_core::gateway::EffortChoice::{Unset, Level(ReasoningEffort), Value(EffortValue), Dropped, Unknown(ReasoningEffort)}`
  - `axon_router::Provider::call(&self, request, model, credential, effort: &EffortChoice)`
  - `axon_core::gateway::ProviderCapabilities::any_effort_value: bool` (the provider takes effort values that axon does not know)
  - `axon_data::models::apply_efforts(tx, &[ModelEffortsInput])`, which changes only rows that exist
  - `axon_router::RouteError::InvalidEffort`
  - `axon_router::catalog::{parse_models_dev_efforts, render_efforts_json, EffortsFile}`; `validate_catalog_files` takes the text of `reasoning_efforts.json` as a fourth file
  - `cargo xtask catalog --efforts [--source <path>]`

- [x] **Step 1: Write failing tests**

- `core/tests/gateway_capabilities.rs`:
  - `choose_follows_the_rules_for_every_set_and_level` (Review Focus): a loop over all 128 sets and 7 levels checks the invariants (the result is in the set; a level in the set is returned unchanged; `none` only ever gives `none` or nothing; a level that reasons never gives `none`, and gives nothing only when the set has no level that reasons). Then a table of cases: `{low, medium, high}` turns `xhigh` and `max` into `high`, `minimal` into `low`, and drops `none`; `{low, high, max}` turns `medium` and `xhigh` into `high`; `{low, medium, xhigh}` turns `high` into `medium`; `{none, high}` turns every other level into `high`; `{none}` drops every other level; the empty set drops all.
  - `or` keeps the known levels, and an empty set counts as known.
- `core/tests/gateway_request.rs`: `RequestedEffort::from_json` reads the seven names as levels, and any other text within the bounds, a number or a boolean as `Other`; an object, an array and a text that is empty, too long or has control characters give `None`; `Debug` shows no value.
- `data/tests/repos/models.rs`: `None`, an empty set and a full set round-trip through `replace_compiled`, `apply_overrides` and `get`; an override without levels keeps the stored ones; the database refuses an unknown level.
- `router/tests/catalog.rs`:
  - LiteLLM's `reasoning_effort_levels` is read; an empty array is unknown; a level that axon does not know is skipped; a value that is not an array of strings is an error.
  - `parse_models_dev_efforts` maps the provider ids (`togetherai`, `fireworks-ai`, `google` and `cloudflare-workers-ai` differ from axon's), skips `default`, adds `none` for a `toggle` of `deepseek` and `fireworks` only, leaves out `none` for `together`, and leaves out models without levels.
  - The order of the three sources, an override with an empty list, an extract entry for a model that the catalog does not hold (ignored), and an extract that is unsorted, has a duplicate, an empty list or an unknown level (refused).
  - `sync_adds_the_extract_to_a_newer_refresh`: with newer rows in the table, the levels of the extract are written to the rows that exist, no row is added for the others, an override still wins, and `source_date` stays.
  - `deepseek_models_take_no_json_schema` (Review Focus): after a sync of the compiled catalog, every `deepseek` model has `json_schema = false`.
  - `built_in_aliases_know_their_efforts`: on the compiled catalog, every step of `auto` and `coder` on `cerebras`, `deepseek`, `fireworks`, `groq`, `mistral` and `together`, the providers of this phase with a catalog, has known levels.
- `router/tests/routing.rs`: `each_step_gets_the_levels_of_its_own_model` (Review Focus): an alias whose first step fails; `FakeProvider` records the `EffortChoice` of both calls; a level of a model that the catalog does not hold is `Unknown`, one of a model with `reasoning = false` is `Dropped`, and a request without an effort is `Unset`. Add `an_unknown_effort_value_reaches_custom_only`: `Value` for a provider with `any_effort_value`; `RouteError::InvalidEffort` for a concrete model of another one, with no call and `steps_tried == 0`; `Dropped` for an alias step of another one.
- `xtask/src/catalog.rs`: `--efforts` with `--source` writes only `reasoning_efforts.json`; `--efforts` with `--check` is refused; a plain run does not touch the extract; `--check` fails on a broken extract. The helper `write_valid_dir` also writes a `reasoning_efforts.json`.

Run: `cargo test -p axon-core --test gateway_capabilities`
Expected: FAIL to compile (`ReasoningEfforts` not found).

- [x] **Step 2: Implement the type, the column and the sources**

- `core`: add the types above. `choose` follows the four rules under **Decisions**. `wire/routes.rs` destructures the new field and ignores it until Task 4 adds it to the API.
- `0001_InitialSchema.sql`, table `models`, after `reasoning`:
  ```sql
  reasoning_efforts text[] CHECK (
      reasoning_efforts <@ ARRAY['none', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max']
  ),
  ```
- `data/src/models.rs`: add the column to `Record`, both reads, `ModelOverrideInput` and both writes. `UNNEST` flattens an array of arrays, so `replace_compiled` passes the levels of each model as one comma-separated `text` and names its columns instead of `SELECT *`, with `string_to_array(efforts, ',')` for this one: `NULL` stays `NULL`, and an empty text becomes `{}`. A stored level that does not parse is `DataError::Decode`. Add `apply_efforts`, and call it in `Catalog::sync` before `apply_overrides` when a newer refresh is stored.
- `router/src/catalog.rs`: read `reasoning_effort_levels`, add `reasoning_efforts` to `CapabilitiesRepr` and `OverrideEntry`, and merge the extract between the two in `merged_models`. `EffortsFile` is `{ source_url, source_date, models: [{ provider_id, model_id, efforts }] }`, sorted, rendered like `models.json`. `Catalog` keeps the extract for `sync`, so `Catalog::from_parts` takes it as well, and every caller of `validate_catalog_files` (`Catalog::compiled`, the xtask, `router/tests/catalog.rs`) passes the fourth text.
- `xtask/src/catalog.rs`: `--efforts` downloads `https://models.dev/api.json` through `axon-http` with the 16 MiB bound, keeps the models that `models.json` or `overrides.toml` holds, and writes the extract with the current date. Without `--efforts` the task works as before. The errors of `fetch` name the source that was asked.
- `.gitattributes`: `backend/catalog/reasoning_efforts.json text eol=lf`.
- Run `cargo xtask catalog`, `cargo xtask catalog --efforts` and `./db.sh prepare`. `models.json` may change only by added `reasoning_efforts`.
- `overrides.toml`: add, with the page as a comment, `groq` `meta-models/muse-spark-open` (`low`, `medium`, `high`, `xhigh`; `https://console.groq.com/docs/reasoning`) and `cerebras` `gemma-4-31b` (`none`, `low`, `medium`, `high`; `https://inference-docs.cerebras.ai/capabilities/reasoning`). Add any other step that `built_in_aliases_know_their_efforts` names, from the provider's own documentation only.
- `overrides.toml`, same commit: `json_schema = false` for every `deepseek` model of `models.json` (ten: six have `true`, four have no value), with `https://api-docs.deepseek.com/api/create-chat-completion` as a comment. LiteLLM says `true` for most of them, the steps of `auto` and `coder` included, so the router would send a format that DeepSeek does not have, and a 400 would stop the alias.

- [x] **Step 3: Pass the levels to the provider**

- `core/src/gateway/capabilities.rs`: add `any_effort_value` to `ProviderCapabilities`; of the test descriptors in `fake.rs`, only `custom()` sets it.
- `provider.rs`: add `effort: &EffortChoice` to `Provider::call`. The doc comment of `call` says what a provider does with each choice, that it never reads `request.reasoning.effort`, and that it uses its own table for `Unknown` only.
- `routing.rs`: `prepare_step` makes the `EffortChoice` from the capabilities that it already looked up, and stores it in `PreparedStep`. Levels that are unknown count as `EMPTY` when `reasoning` is `Some(false)`. No second lookup. For a concrete model with an effort that its provider cannot take, `prepare_step` returns `RouteError::InvalidEffort` and drops its permit, so no provider is called. The choice is made last, when the key is open, because Task 4 reads the key's levels there. Today the branch with a key returns its `PreparedStep` from inside the `match` on `finish_open`, and only a provider without a key reaches the end of the function. So first let both branches hand the credential, its id, its revision, the `KeyIdentity` and the permit to one place at the end, which makes the choice and builds the `PreparedStep`. Otherwise every provider with a key would skip it.
- `api/src/error.rs` has no `From<RouteError>` yet, so the new variant gets its answer in Task 7.
- `fake.rs`: record the argument.

- [x] **Step 4: Update the notices and the guides**

- `THIRD_PARTY_NOTICES.md`: credit models.dev next to LiteLLM, with the copyright line and the MIT text of its `LICENSE` file, the date of the extract and the name of the file made from it.
- `AGENTS.md`: `cargo xtask catalog --efforts` in the commands, `reasoning_efforts.json` in the layout and in the list of generated files.
- `CONTEXT.md`: the second source in the **catalog** entry.
- The contracts already describe this (05, *Capabilities*, *Model catalog* and the `Provider` contract; 01, the catalog decision and the `models` table). Correct them if the code has to differ.

- [x] **Step 5: Run tests, lint, and commit**

Run:
```bash
cd backend
cargo test -p axon-core --all-features
cargo test -p xtask catalog
cargo xtask catalog --check
cargo xtask openapi --check --rust-only
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cd ..
./db.sh test -p axon-data --test repos models
./db.sh test -p axon-router
```
Expected: All PASS, and no change in `openapi.json`.

Commit:
```bash
git add .gitattributes AGENTS.md CONTEXT.md THIRD_PARTY_NOTICES.md backend/
git commit -m "feat(catalog,router): know the reasoning effort levels of each model"
```

---

### Task 4: Effort levels defined on a key (`axon-core`, `axon-data`, `axon-keys`, `axon-router`, `axon-api`, `web/`)

**Files:**
- Modify: `backend/crates/core/src/gateway/effort.rs`, `backend/crates/core/src/wire/{keys,mod,routes}.rs`
- Modify: `backend/crates/data/migrations/0001_InitialSchema.sql`, `backend/crates/data/src/credentials.rs`
- Modify: `backend/crates/keys/src/store.rs`, `backend/crates/router/src/{keys,routing}.rs`
- Modify: `backend/crates/api/src/{convert,routes/keys}.rs`
- Regenerate: `backend/.sqlx/**`, `backend/openapi.json`, `web/src/api/schema.d.ts`
- Test: `backend/crates/core/tests/wire.rs`, `backend/crates/data/tests/repos/credentials.rs`, `backend/crates/keys/tests/keys.rs`, `backend/crates/router/tests/{keys_service,routing}.rs`, `backend/crates/api/tests/api/keys.rs`
- Modify (the new field in `CreateStoredKey` literals): `backend/crates/router/tests/routes_and_models.rs`, `backend/crates/server/tests/server/worker.rs`

**Interfaces:**
- Consumes: `EffortValue`, `EffortChoice`, `RequestedEffort`, `ReasoningEfforts`, `ModelCapabilities::reasoning_efforts` (Task 3)
- Produces:
  - `axon_core::gateway::KeySettings { reasoning_efforts: Option<EffortMap>, models: BTreeMap<String, ModelSettings> }`, `ModelSettings { reasoning_efforts: Option<EffortMap> }`, `EffortMap` (`BTreeMap<String, Option<EffortValue>>`), `KeySettings::efforts_for(&self, model_id: &str) -> Option<&EffortMap>` (the model's dictionary, else the provider's), and `EffortMap::resolve(&self, &RequestedEffort) -> Option<EffortValue>` (the entry of that name, else the one that `choose` picks for a standard level; an entry without a value gives its name)
  - `axon_core::wire::{KeySettings, ModelSettings}`, the same shape for the API (`deny_unknown_fields`, `utoipa::ToSchema`; a value is `oneOf` string, number, boolean, and `null` means the name)
  - `wire::ModelCapabilities::reasoning_efforts: Option<Vec<String>>`, the catalog's levels in their order (`null` when unknown, empty when the model takes none); the conversion back skips a name that it does not know
  - `settings` on `wire::ProviderKey` (`null` for members who are not owners), `CreateKeyRequest` and `UpdateKeyRequest` (both optional), `CredentialRow`, `CreateKeyInput`, `UpdateKeyInput`, `CreateStoredKey`, `UpdateStoredKey`, `NewCredential` and `CredentialPatch`

- [x] **Step 1: Write failing tests**

- `core/tests/wire.rs`: the JSON under **Decisions** round-trips with its types, `null` included; an unknown field, and an object or an array as a value, are refused, and a level name of the owner's own is not; the capabilities of a model carry its levels both ways; `settings` can be left out of both requests; the `Debug` of the three key types shows no value; `key_schemas_are_present_and_omit_unknown` also expects `settings`.
- `credentials.rs`: a stored setting with an unknown field is read without it.
- `credentials.rs` and `keys.rs`: the settings round-trip through `insert`, `update`, every read and `rotate`, which keeps them; an update of the settings alone leaves `revision` as it is; a value that is not an object is refused by the database.
- `keys_service.rs`:
  - `settings_change_without_a_check_or_a_new_revision` (Review Focus): `FakeProvider` counts no check; an `auth_failed` key keeps its status; a secret change that was read before the settings change still succeeds; a disabled provider does not prevent the change.
  - `settings_are_validated`: every bound under **Decisions**, and two names that are equal after trimming. A dictionary for the provider is accepted on every provider with a key.
  - A patch with only `settings` is not empty, and one with equal settings writes nothing.
- `routing.rs`: `key_settings_choose_the_value_of_each_step` (Review Focus): the model's dictionary, then the provider's, then the catalog, and back to the catalog when both are deleted, on a `custom` key and on one of another provider; a text, a number and a boolean as values, and the name when there is no value; an undefined standard level that becomes a defined one; `none` without an entry, a dictionary with only own names asked for `medium`, and an empty one are `Dropped`; an own name is served on a provider other than `custom`, and is `InvalidEffort` on its model without that entry; an alias with two steps on two keys gets the value of each key; a value that is neither known nor defined still reaches `custom` as it came.
- `api/keys.rs`: personal and team routes create, read, patch and clear the settings; a member who is not an owner gets `null`; a bad setting is 422 `validation_failed` and a wrong type is 422, neither quoting the value.

Run: `cargo test -p axon-core --test wire`
Expected: FAIL to compile (`KeySettings` not found).

- [x] **Step 2: Implement**

- `0001_InitialSchema.sql`, table `provider_credentials`, after `config`:
  ```sql
  settings jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(settings) = 'object'),
  ```
- `credentials.rs`: add the column to `Record` and `SealedRecord`, to the `SELECT` or `RETURNING` list of all nine queries that fill them, `insert` and `update`. `update` sets it without touching the `revision` expression. `gateway::KeySettings` has no `deny_unknown_fields`, unlike the wire type. A stored value of a wrong type is `DataError::Decode`.
- `store.rs`: pass it through. A change records no audit event, like a change of the label, and needs no `expected_revision`.
- `router/src/keys.rs`: validate with fixed error texts. Treat `settings` as `label` is treated, outside `plan_patch`, so that it needs neither a check nor an enabled or registered provider. In `ProviderKeys::update` it joins the test for `PATCH_EMPTY` and the early return for a patch that changes nothing; settings equal to the stored ones count as no change there. Trim the names before storing them.
- `routing.rs`: when the key's row gives a dictionary for the step's model, it replaces the levels of the catalog. What `EffortMap::resolve` returns is sent as `EffortChoice::Value`. This belongs to the one place at the end of `prepare_step` (Task 3). Without a result, a standard level is `Dropped`, and any other value is handled as without a dictionary (Task 3). Read the dictionary from the row of the opened key, which can be newer than the row read first.
- `wire/routes.rs`: add the levels to the capabilities, so `GET /api/v1/models` and `GET /keys/{key_id}/models` show them.
- `convert.rs` and `routes/keys.rs`: map the field, and set it to `None` in `provider_key_for_member`.
- Run `./db.sh prepare` and `cargo xtask openapi`.

- [x] **Step 3: Run tests, lint, and commit**

Run:
```bash
./db.sh test -p axon-data --test repos credentials
./db.sh test -p axon-keys
./db.sh test -p axon-router
./db.sh test -p axon-api --test api keys
./db.sh test -p axon-api --test api models
./db.sh test -p axon-api --test api openapi
cd backend && cargo test -p axon-core --all-features && cargo xtask openapi --check && cargo fmt --check && cargo clippy --workspace --all-targets --all-features -- -D warnings
cd .. && bash scripts/ci/openapi-breaking.sh
cd web && pnpm run typecheck
```
Expected: All PASS.

Commit:
```bash
git add backend/ web/src/api/schema.d.ts
git commit -m "feat(keys,router,api): let a key define the reasoning effort levels of its models"
```

---

### Task 5: Shared OpenAI Chat wire module and provider compliance suite (`axon-router`), and `axon-provider-generic`

**Files:**
- Modify: `backend/Cargo.toml`, `backend/crates/http/{Cargo.toml,src/{lib,sse}.rs}`, `backend/crates/router/Cargo.toml`, `backend/crates/router/src/lib.rs`, `app/rust/Cargo.lock`, `docs/contracts/01. Vision and architecture.md`
- Create: `backend/crates/router/src/{openai_chat,provider_testkit}.rs`, `backend/crates/router/tests/openai_chat.rs`
- Create: `backend/crates/providers/generic/Cargo.toml`
- Create: `backend/crates/providers/generic/src/{lib,presets,rate_limit}.rs`
- Create: `backend/crates/providers/generic/tests/suite.rs`

**Interfaces:**
- Consumes: `axon_core::gateway::*`, `axon_http::{HttpClient, CallTimeouts, StreamResponse, SseStream, DEFAULT_MAX_SSE_EVENT_BYTES, read_bytes_limit, read_json_limit, retry_after}` (the function `retry_after` takes the `Response` of `send`; the `StreamResponse` of `send_with_timeouts` has a method of that name; both take a `SystemTime`, made from `clock.now()`), `axon_router::{Provider, ProviderDescriptor, ProviderCall, ProviderError, ProviderModel, ProviderStream, RateLimitWindow, OpenedCredential}`
- Produces:
  - `axon_http::SseStream::into_stream(self) -> SseEvents`, where `SseEvents` is `Send + Unpin` and a `Stream<Item = Result<SseEvent, HttpError>>`
  - `axon_router::openai_chat` (always compiled, no HTTP types):
    - `ChatProfile { stream_usage: StreamUsage, max_tokens_field: &'static str, seed_field: Option<&'static str>, top_k: bool, reasoning_effort: fn(ReasoningEffort) -> Option<&'static str>, reasoning_history: ReasoningHistory, forced_tool_ends_thinking: bool, tool_result_media: ToolResultMedia, documents: DocumentChunk, extra_fields: ExtraFields }`, `ToolResultMedia::{ToolMessage, UserMessage}`, `DocumentChunk::{File, DocumentUrl}`, `StreamUsage::{Always, WhenRequested, Never}`, `ReasoningHistory::{Field(&'static str), RequiredField(&'static str), ThinkingChunks, Omitted}`, `ExtraFields::{All, Except(&'static [&'static str]), Only(&'static [&'static str])}`
    - `build_chat_request(&GatewayRequest, model: &str, effort: &EffortChoice, &ChatProfile) -> (serde_json::Value, Vec<String> /* dropped_params */)`
    - `ChatStreamParser::{new, push(&mut self, data: &str) -> Result<Vec<StreamEvent>, ProviderError>, is_done}`
    - `chat_stream(source: S, data: F) -> ProviderStream`, where `S` is any `Stream + Send + Unpin + 'static` and `F: FnMut(S::Item) -> Result<String, ProviderError> + Send + Unpin + 'static` takes the data out of one of its items
    - `parse_chat_completion(&[u8]) -> Result<Vec<StreamEvent>, ProviderError>`
    - `MAX_MODEL_LIST_BYTES` (8 MiB)
    - `classify_error(status: u16, body: &[u8], retry_after: Option<Duration>, rate_limit: Option<RateLimitWindow>) -> ProviderError`
    - `classify_check_error(...)`, with the arguments of `classify_error`: for `check_key` only
    - `parse_reset(value: &str, now: OffsetDateTime) -> Option<OffsetDateTime>`
  - `axon_router::provider_testkit::{ProviderSuiteAdapter, run_provider_suite}` (behind feature `provider-testkit`)
  - `axon_provider_generic::{GenericPreset, GenericProvider, register_all}`
    - `register_all(registry: &mut ProviderRegistry, http: HttpClient, clock: Arc<dyn Clock>) -> Result<(), RegistryError>` registers all 7 providers: `deepseek`, `mistral`, `together`, `fireworks`, `cerebras`, `abacus`, `custom`.
    - `GenericProvider::with_base_url(preset: GenericPreset, base_url: Url, http: HttpClient, clock: Arc<dyn Clock>) -> Self` (for wiremock tests).

- [x] **Step 1: Write `axon_router::openai_chat` test-first**

First check the facts marked *unconfirmed* under **Checked before planning** against the providers' docs again, and correct the profiles of Step 4 where they differ. An option that no official source documents stays unsent.

Then add `SseStream::into_stream` to `backend/crates/http/src/sse.rs`, test-first in the tests of that file, and `futures-core.workspace = true` to the dependencies of `axon-http`. `SseEvents` holds either the idle `SseStream` or a boxed future that owns it, waits for `next_event` and gives both back: no `unsafe`, no task and no channel. The tests: it gives the same events as `next_event`; an error and the end come once; dropping it while it waits cancels the upstream connection.

Add `proptest.workspace = true` to the `[dev-dependencies]` of `axon-router` for the property tests.

In `backend/crates/router/tests/openai_chat.rs`, write failing tests, then implement `backend/crates/router/src/openai_chat.rs`:
- `build_chat_request`:
  - Serializes leading `instructions` as `role: "system"`, `messages` (including mid-conversation `System`, `User` text/images/documents, `Assistant` text, reasoning and `tool_calls`, and one `role: "tool"` message per `ToolResultPart`), function `tools`, `tool_choice`, `parallel_tool_calls`, `response_format`, `temperature`, `top_p`, `frequency_penalty`, `presence_penalty`, `stop` and `stream: true`.
  - Follows the profile for `stream_options: { include_usage: true }`, the output limit, the seed, `top_k` and `reasoning_effort`. A setting the profile lacks is left out and named in `dropped_params`, `reasoning_budget_tokens` always, and `reasoning_effort` for `EffortChoice::Dropped`. `Level` is sent under its name, `Value` as it is with its JSON type, and `Unknown` goes through the profile's function, where `None` also drops it.
  - Sends earlier reasoning as `reasoning_history` says, with the rule of `RequiredField` under **Decisions**. Applies `forced_tool_ends_thinking` in the same way. When one of the two rules turns thinking off, a `thinking` in the `extra_fields` is left out and listed. The reasoning parts of one message are joined; a part without text counts as lost.
  - Passes on the `extra_fields` that the profile takes when `source_format == Some(WireFormat::OpenAiChat)`, never over a key the builder set; otherwise it names them in `dropped_params`.
- `ChatStreamParser`: `[DONE]`, top-level `error` objects, `Start`, `delta.reasoning_content` / `delta.reasoning`, `delta.content` as a string or as an array of `text` and `thinking` chunks, `delta.tool_calls` (`ToolCallStart` once per index, then `ToolCallDelta`), `finish_reason`, and `usage` or `x_groq.usage` (`prompt_tokens`, `completion_tokens`, `prompt_tokens_details.cached_tokens` / `prompt_cache_hit_tokens`, `completion_tokens_details.reasoning_tokens`). Usage and `finish_reason` can come in one chunk (`Finish` is then emitted before `Usage`) or in two, in either order. Input tokens are never below the cached ones: `input_tokens = max(prompt_tokens, cached)`, because the normalized input count includes them. Property tests feed it broken JSON and split events; it never panics.
- `chat_stream`: a hand-written `Stream` that owns its source, a `ChatStreamParser` and the events that are not handed out yet. It ends at `[DONE]` or after an error. Dropping it drops the source, so the upstream call is canceled.
- `parse_chat_completion`: the same events from a `chat.completion` object.
- `classify_error`: 401/403 -> `AuthFailed { status }`; 404 -> `ModelNotFound`; 429 -> `RateLimited`; 400/413/422 -> `ContextLengthExceeded` when `error.code` or the message says so, else `Rejected`; 402 (no balance), 408 and 5xx -> `Transient { status }`, so an alias moves on and the key is not marked; any other 4xx -> `Rejected`. A `Rejected` message is the raw text in `Content`, cut to 4 KiB on a character boundary.
- `classify_check_error`: as `classify_error`, but what would be `Rejected` is `Transient` with its status. `ProviderKeys` takes `Rejected` from a check as a refused key, and a 400 or 405 for `GET /models` says nothing about the key: a `custom` server without that route could not be saved, and a recheck would mark a good key `auth_failed`.
- `parse_reset`: compound durations (`1h2m3.5s`, `2m59.56s`, `500ms`), plain seconds and RFC 3339.

In `docs/contracts/01. Vision and architecture.md`, add the OpenAI Chat wire code that provider crates share to the `axon-router` row of the ownership table, and to item 8 of the crate dependencies that `axon-router` may use `axon-http` behind `provider-testkit` only.

Run: `cargo test -p axon-http --lib sse && cargo test -p axon-router --test openai_chat`
Expected: PASS.

- [x] **Step 2: Add `provider-testkit` feature to `axon-router` and create `provider_testkit.rs`**

In `backend/crates/router/Cargo.toml`:
```toml
[features]
testkit = []
provider-testkit = [
    "testkit",
    "dep:axon-http",
    "axon-http/testkit",
    "dep:wiremock",
    "tokio/io-util",
    "tokio/net",
    "tokio/rt",
]

[dependencies]
axon-http = { workspace = true, optional = true }
wiremock = { workspace = true, optional = true }
```
Create `backend/crates/router/src/provider_testkit.rs` defining `trait ProviderSuiteAdapter` (each provider test supplies wiremock response fixtures for: text stream, multimodal image stream, function tool call, parallel tool calls, a second turn with earlier reasoning and a tool result, whose request body the adapter checks, `401`/`403` auth failure, `429` rate limit with `Retry-After` and rate-limit headers, `500`/`502`/`503` transient, a refused connection, `404` model not found, `400` context length exceeded, `400` rejected with secret sentinel, `check_key` OK, 401 & 405 (not a refusal), `list_models` OK & 401, plus a raw TCP slow-stream cancel scenario) and `pub async fn run_provider_suite(adapter: &impl ProviderSuiteAdapter)` that runs every scenario under `axon_http::testkit::capture_logs` and asserts that the provider API key sentinel NEVER appears in any log line, `ProviderError` `Display`/`Debug`, or `StreamEvent` `Debug`.

  The module lives in `src/`, so the workspace lints apply to it: no `unwrap`, `expect` or `panic!`, only `assert!` with a message, and a `# Panics` section. `capture_logs` captures the current thread only, so the suite runs in a plain `#[tokio::test]` (current-thread runtime), which its doc comment says. It calls `bridge_log_records()` first, so that `reqwest`'s own records are searched too.

- [x] **Step 3: Scaffold `axon-provider-generic` and write failing tests**

- Add `"crates/providers/generic"` to `[workspace] members` in `backend/Cargo.toml`. Its `[workspace.dependencies]` entry comes in Task 9, because cargo warns about an entry that no crate uses.
- Create `backend/crates/providers/generic/Cargo.toml` inheriting `[lints]\nworkspace = true`, depending ONLY on `axon-core`, `axon-http`, `axon-router`, `futures-core`, `secrecy`, `serde`, `serde_json`, `time`, `tokio`, `tracing`, `url` (and `axon-http = { workspace = true, features = ["testkit"] }`, `axon-router = { workspace = true, features = ["provider-testkit"] }`, `wiremock`, `proptest` in `[dev-dependencies]`).
- Create `backend/crates/providers/generic/tests/suite.rs` with:
  - `deepseek_passes_shared_provider_suite` and `custom_passes_shared_provider_suite` calling `run_provider_suite`.
  - `stream_options_follow_each_preset` (Review Focus): verifies `deepseek`/`fireworks`/`cerebras` always send `stream_options: { include_usage: true }`, `mistral`/`together`/`abacus` never do, and `custom` does only when `request.include_usage == true`.
  - `presets_name_settings_as_their_api_does`: verifies `mistral` sends `random_seed` and never `seed`, that `deepseek` drops and lists `seed`, and that `abacus` drops and lists `seed`, `top_k` and `reasoning_effort`.
  - `reasoning_effort_follows_each_preset`: checks all seven levels for all seven presets against the table of Step 4 for `EffortChoice::Unknown`, that the table is not used for any other choice, and that a dropped level is listed.
  - `custom_sends_effort_values_with_their_type` (Review Focus): `"ultra"`, `8192`, `0.5`, `true` and `false` arrive in the body as that JSON type.
  - `reasoning_history_follows_each_preset` (Review Focus): one thread with reasoning, text, a tool call and its result; each preset sends the reasoning as the table of Step 4 says, and under no other name.
  - `deepseek_turns_thinking_off_when_reasoning_is_lost` (Review Focus): with tools and one assistant message without reasoning, `reasoning_effort` is `"none"` and is listed for `Unset`, `Level(High)` and `Value`, and not listed for `Level(None)`; without tools, or with all the reasoning, the effort is the chosen one.
  - `deepseek_turns_thinking_off_for_a_forced_tool` (Review Focus): with `ToolChoice::Required` and `Specific`, `reasoning_effort` is `"none"` and is listed for `Unset` and `Level(High)`, and not listed for `Level(None)`; with `Auto` and `None`, and on every other preset, the effort is the chosen one. A client's `thinking: {"type": "enabled"}` is left out and listed when axon turns thinking off, and sent otherwise.
  - `a_check_fails_a_key_only_when_it_is_refused` (Review Focus): `GET /models` with 401 and 403 is `AuthFailed` and a blocked address is `Rejected`; 400, 404, 405 and 500 are none of the two.
  - `extra_fields_follow_each_preset` (Review Focus): `store`, `user`, `metadata` and `prompt_cache_key` on `mistral`: the last two are sent, the first two listed. On `fireworks` all four are sent.
  - `usage_on_the_finish_chunk_is_read`: verifies a `deepseek` stream whose last content chunk carries both `finish_reason` and `usage`.
  - `dropped_params_and_extra_fields_passthrough`: verifies for `deepseek` that `top_k` is omitted and listed in `dropped_params`; unknown `extra_fields` pass through into the JSON body when `source_format == Some(WireFormat::OpenAiChat)` (never overwriting `model`/`messages`/`stream`/`stream_options`) and are omitted + listed by key name in `dropped_params` when `source_format == Some(WireFormat::AnthropicMessages)`.
  - `custom_keyless_omits_authorization_and_refuses_blocked_private_host`: verifies keyless `custom` sends no `Authorization` header, and a `custom` base URL blocked by `AddressPolicy` fails with `ProviderError::Rejected` whose message is the fixed text, without the URL or the internal IP.
  - `a_model_list_over_one_mebibyte_is_read`: a `custom` list of 2 MiB is listed whole and validates the key.
  - `custom_base_url_works_with_and_without_a_trailing_slash` and `a_page_that_is_no_model_list_does_not_validate_a_key`.
  - `rate_limit_header_parsing_handles_standard_mistral_and_cerebras_headers`: unit tests for `x-ratelimit-remaining-requests`, `x-ratelimit-remaining-req-minute`, `x-ratelimit-remaining-requests-day`, `x-ratelimit-remaining-tokens`, `x-ratelimit-remaining-tokens-minute`, compound durations (`2m30s`, `500ms`), numeric seconds, and RFC 3339 timestamps.
  - `non_streaming_json_fallback_for_custom_endpoint`: verifies a `custom` endpoint answering `200 application/json` with a `chat.completion` object still yields normalized `Start`, `TextDelta`, `ToolCallStart`/`ToolCallDelta`, `Usage`, and `Finish` events, that one over 1 MiB is read whole, and that one over `MAX_COLLECTED_BYTES` is `AnswerTooLarge`.

Run: `cargo test -p axon-provider-generic`
Expected: FAIL to compile (module stubs missing).

- [x] **Step 4: Implement `axon-provider-generic`**

- `presets.rs`: define `GenericPreset` (`DeepSeek`, `Mistral`, `Together`, `Fireworks`, `Cerebras`, `Abacus`, `Custom`) with exact id, display name, base URL (`None` for `Custom`), the `ChatProfile` below, `remote_media: bool` (`false` for `DeepSeek`/`Cerebras`, `true` for the rest), `freeform_tools: false`, `tool_namespaces: false`, no hosted tools, `any_effort_value: true` for `Custom` only, `mid_conversation_instructions: true`, `native_format: Some(WireFormat::OpenAiChat)`, and `key_fields` (`api_key` required secret for presets; `base_url` required URL with `recheck_on_change: true, require_secret_on_change: true` + `api_key` optional secret for `Custom`).

  | Preset | `stream_usage` | `max_tokens_field` | `seed_field` | `top_k` | `reasoning_effort` of an unknown model: what changes |
  | --- | --- | --- | --- | --- | --- |
  | `deepseek` | `Always` | `max_tokens` | none | no | `minimal` -> `low`; `medium`, `xhigh` -> `high` |
  | `mistral` | `Never` | `max_tokens` | `random_seed` | yes | nothing |
  | `together` | `Never` | `max_tokens` | `seed` | yes | `none` is dropped; `minimal` -> `low`; `xhigh` -> `high` |
  | `fireworks` | `Always` | `max_tokens` | `seed` | yes | `minimal` -> `low` |
  | `cerebras` | `Always` | `max_completion_tokens` | `seed` | no | nothing |
  | `abacus` | `Never` | `max_tokens` | none | no | every level is dropped |
  | `custom` | `WhenRequested` | `max_tokens` | `seed` | yes | nothing |

  | Preset | `reasoning_history` | `extra_fields` |
  | --- | --- | --- |
  | `deepseek` | `RequiredField("reasoning_content")` | `All` |
  | `mistral` | `ThinkingChunks` | `Only`: the fields of its request type under **Checked before planning** |
  | `together`, `fireworks`, `custom` | `Field("reasoning_content")` | `All` |
  | `cerebras` | `Field("reasoning")` | `All` |
  | `abacus` | `Omitted` | `All` |

  `forced_tool_ends_thinking` is `true` for `deepseek` and `false` for every other preset. `tool_result_media` is `ToolMessage` for `mistral`, whose tool messages take the same chunks as a user message (its SDK), and `UserMessage` for every other preset. `documents` is `DocumentUrl` for `mistral`, whose `file` chunk takes only the id of an uploaded file (its SDK), and `File` for every other preset.

  In the first table, a level that the last column does not name goes out under its own name (`none`, `minimal`, `low`, `medium`, `high`, `xhigh`, `max`).

- `rate_limit.rs`: parse `RateLimitWindow` from standard, Mistral, and Cerebras rate-limit headers, with `openai_chat::parse_reset` and `clock.now()`. A header that is missing or does not parse is `None`.
- `lib.rs`: implement `Provider` for `GenericProvider` (`call` via `http.send_with_timeouts(..., CallTimeouts::default())` + `into_sse(DEFAULT_MAX_SSE_EVENT_BYTES).into_stream()` + `openai_chat::chat_stream`, or `parse_chat_completion` when the answer is `application/json`, read with `read_bytes(MAX_COLLECTED_BYTES)`, whose `HttpError::TooLarge` becomes `ProviderError::AnswerTooLarge` (Task 2); the stream ends at `[DONE]`; an error body is read up to 64 KiB and given to `classify_error`; `check_key` and `list_models` via `GET <base_url>/models`), plus `register_all`.
  - Join paths with one helper that appends them to the base URL's path, whether or not it ends in `/`: `Url::join` alone would turn `https://host/v1` into `https://host/chat/completions`. Tests cover both forms for `chat/completions` and `models`.
  - `check_key` gives an error answer to `classify_check_error`, so only a 401, a 403 or a refused address fails a key. It also reads the answer as a model list. Both it and `list_models` use `read_json_limit` with `MAX_MODEL_LIST_BYTES`: behind a `custom` URL can be an aggregator whose list is larger than the 1 MiB of `read_json`. A 200 that is not one (an HTML page behind a wrong URL) is `Transient`, which `ProviderKeys` stores as `unchecked`. It is not `Rejected`: a recheck would mark a good key `auth_failed` because of one maintenance page.
  - `HttpError::AddressRefused` becomes `Rejected` with the fixed text `the address of this provider is not allowed`, never the text of the `HttpError`, which holds the URL.
- Refresh `app/rust/Cargo.lock` (`cd app/rust && cargo metadata --format-version 1 > /dev/null` then verify with `--locked`).

- [x] **Step 5: Run tests, lint, and commit**

Run:
```bash
cd backend
cargo test -p axon-http --lib sse
cargo test -p axon-router --test openai_chat
cargo test -p axon-provider-generic
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo deny check
cd ../app/rust && cargo metadata --locked --format-version 1 > /dev/null
```
Expected: All PASS.

Commit:
```bash
git add backend/ app/rust/Cargo.lock "docs/contracts/01. Vision and architecture.md"
git commit -m "feat(providers): add shared provider suite and axon-provider-generic"
```

---

### Task 6: `axon-provider-groq` (`backend/crates/providers/groq`)

**Files:**
- Modify: `backend/Cargo.toml`
- Create: `backend/crates/providers/groq/Cargo.toml`
- Create: `backend/crates/providers/groq/src/{lib,rate_limit}.rs`
- Create: `backend/crates/providers/groq/tests/suite.rs`

**Interfaces:**
- Consumes: `axon_core::gateway::*`, `axon_http::*`, `axon_router::{Provider, ProviderDescriptor, ProviderCall, ProviderError, ProviderModel, ProviderStream, RateLimitWindow, OpenedCredential}`, `axon_router::openai_chat` (Task 5) (never `axon-provider-generic`)
- Produces:
  - `axon_provider_groq::GroqProvider::{new(http: HttpClient, clock: Arc<dyn Clock>), with_base_url(base_url: Url, http: HttpClient, clock: Arc<dyn Clock>)}`

- [x] **Step 1: Scaffold `axon-provider-groq` and write failing tests**

- Add `"crates/providers/groq"` to `[workspace] members` in `backend/Cargo.toml`; its `[workspace.dependencies]` entry comes in Task 9.
- Create `backend/crates/providers/groq/Cargo.toml` inheriting `[lints]\nworkspace = true` with NO dependency on `axon-provider-generic` or `reqwest`.
- Create `backend/crates/providers/groq/tests/suite.rs` with:
  - `groq_passes_shared_provider_suite` calling `axon_router::provider_testkit::run_provider_suite`.
  - `groq_parses_compound_rate_limit_reset_durations`: verifies `x-ratelimit-remaining-requests`, `x-ratelimit-remaining-tokens`, `x-ratelimit-reset-requests: 2m59.56s`, `x-ratelimit-reset-tokens: 7.66s`, `1h2m3.5s`, and `500ms` produce exact `OffsetDateTime` resets relative to `ManualClock`.
  - `groq_streams_parsed_reasoning_and_x_groq_usage`: verifies `choices[0].delta.reasoning` emits `StreamEvent::ReasoningDelta` and `x_groq.usage` populates `StreamEvent::Usage` when top-level `usage` is absent.
  - `groq_maps_400_and_413_context_and_rate_limits` (Review Focus): verifies `400` with `context_length_exceeded` and `413` with context-length text map to `ProviderError::ContextLengthExceeded`, `413` with TPM rate-limit text maps to `ProviderError::RateLimited`, and `400` with an unrelated error maps to `ProviderError::Rejected` whose `Debug` and `Display` show no message.
  - `groq_maps_reasoning_effort` (Review Focus): `EffortChoice::Level(High)` goes out as `high`, `Dropped` leaves the field out and lists it, and for `Unknown` all seven follow the profile.
  - `groq_sends_earlier_reasoning_as_reasoning` (Review Focus): a second turn sends `reasoning` and no `reasoning_content`, and `logit_bias` is left out and listed.
  - `groq_asks_for_parsed_reasoning` (Review Focus): `qwen/qwen3.8-27b` gets `reasoning_format: "parsed"` with and without tools; `openai/gpt-oss-120b` and an unknown model get none; a client's own `reasoning_format` or `include_reasoning` is sent alone.
  - `groq_list_models_filters_inactive_and_extracts_context_window`: verifies `GET /models` skips `active: false` entries and maps `context_window` into `ProviderModel.capabilities`.

Run: `cargo test -p axon-provider-groq`
Expected: FAIL to compile.

- [x] **Step 2: Implement `axon-provider-groq`**

- `rate_limit.rs`: parse Groq's `x-ratelimit-remaining-requests`, `x-ratelimit-remaining-tokens`, `x-ratelimit-reset-requests`, `x-ratelimit-reset-tokens` (through `openai_chat::parse_reset`), and `Retry-After`.
- `lib.rs`: implement `Provider` for `GroqProvider` (base URL `https://api.groq.com/openai/v1`, descriptor id `"groq"`, display name `"Groq"`, required `api_key` secret field, `remote_media: true`, `native_format: Some(WireFormat::OpenAiChat)`, `mid_conversation_instructions: true`) over `openai_chat` with the profile `stream_usage: Always`, `max_completion_tokens`, `seed`, no `top_k`, `reasoning_history: Field("reasoning")`, `forced_tool_ends_thinking: false`, `tool_result_media: UserMessage`, `documents: File`, `extra_fields: Except(&["logit_bias"])`, and a `reasoning_effort` for unknown models that sends `minimal` as `low`, `max` as `xhigh`, and every other level unchanged. A `413` whose message is about the token rate limit is `RateLimited`, checked before `classify_error`; `reasoning_format` is added to the built body as under **Decisions**; `check_key` uses `classify_check_error`; `list_models` skips inactive models and reads `context_window`. As in Task 5, the stream goes through `SseStream::into_stream` and `openai_chat::chat_stream`, and the model list is read with `MAX_MODEL_LIST_BYTES`.

- [x] **Step 3: Run tests, lint, and commit**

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

### Task 7: Gateway error envelopes, concurrency gate, async usage recorder, CORS updates, and `GET /v1/models` (`axon-api`)

**Files:**
- Modify: `backend/crates/api/Cargo.toml`, `app/rust/Cargo.lock`
- Create: `backend/crates/api/src/layers/concurrency.rs`, `backend/crates/api/src/usage.rs`
- Create: `backend/crates/api/src/routes/gateway/mod.rs`, `backend/crates/api/src/routes/gateway/models.rs`
- Modify: `backend/crates/api/src/{lib,error,state,testkit}.rs`, `backend/crates/api/src/layers/mod.rs`, `backend/crates/api/src/routes/mod.rs`
- Create: `backend/crates/api/tests/api/gateway_errors.rs`, `backend/crates/api/tests/api/gateway_models.rs`
- Modify: `backend/crates/api/tests/api/{main,layers,properties}.rs`

**Interfaces:**
- Consumes: `axon_data::usage_events::{NewUsageEvent, UsageOutcome, insert}`, `axon_router::{RouteError, AttemptReason, StepAttempt, ModelCatalog::list_for_gateway}` (Tasks 1–2)
- Produces:
  - `axon_api::Api::usage_writer: UsageWriterHandle` (`pub async fn flush(&self)`, `pub async fn drain(self)`)
  - `axon_api::layers::concurrency::{ConcurrencyTracker, CallGuard}` (`acquire(&self, user: UserId) -> Result<CallGuard, ApiError>`)
  - `axon_api::usage::{UsageRecorder, UsageWriterHandle}` (`record(&self, event: NewUsageEvent)`)
  - `axon_api::ApiError::from(RouteError)` + `normalize` format-aware OpenAI/Anthropic gateway error envelopes
  - `GET /v1/models` handler (OpenAI list by default, Anthropic list when `anthropic-version` header is present)

- [x] **Step 1: Write failing tests for gateway error envelopes, `ConcurrencyTracker`, `UsageRecorder`, CORS, and `GET /v1/models`**

- In `backend/crates/api/tests/api/gateway_errors.rs`:
  - `gateway_pre_handler_errors_carry_format_envelopes` (Review Focus): tests 401 (no auth), 400 `header_not_allowed` (gateway token + `X-Axon-Owner`), 429 `rate_limited`, and 404 on `/v1/models` without `anthropic-version` (OpenAI `error: { message, type, param, code }` + `type: "urn:axon:problem:..."`) and with `anthropic-version: 2023-06-01` (Anthropic `type: "error"` + `error: { type, message }` + axon `code`).
  - `error_types_follow_the_table`: a unit test in `error.rs` over every `ErrorCode` and both envelopes, and that `/v1` and `/v1/x` get an `error` object while `/v10/x` does not.
  - `provider_rejected_redacts_secrets_and_truncates` (Review Focus): verifies `ApiError::from(RouteError::ProviderRejected { .. })` strips control chars, redacts `axk_...`/`sk-...`/`gsk_...`/`Bearer ...`, truncates >512 chars cleanly, and never writes the rejected message to captured `tracing` logs.
  - `route_error_mapping_covers_answer_too_large_and_web_search_hint` (Review Focus): verifies `AnswerTooLarge` -> `502 provider_failed` with `x-should-retry: false`; `CapabilityUnsupported(HostedTool("web_search"))` -> `422 capability_unsupported` with `capability: "web_search"` and `detail` containing `web_search = "disabled"`; `ContextLengthExceeded` -> `400 context_length_exceeded` (and Anthropic envelope `error.type == "invalid_request_error"`, `error.message` starting with `"prompt is too long"`); `QuotaExceeded` -> OpenAI `error.code == "insufficient_quota"`, Anthropic `error.type == "rate_limit_error"`, `x-should-retry: false`, `Retry-After`; `NoCapableProvider` passing vs lasting reasons (`Retry-After` vs `x-should-retry: false`).
- In `backend/crates/api/tests/api/gateway_models.rs`:
  - `gateway_models_isolates_owners_and_supports_openai_and_anthropic` (Review Focus): creates personal and team keys + saved routes + built-in aliases; verifies `GET /v1/models` with personal token vs team token vs OIDC + `X-Axon-Owner` returns strictly that owner's aliases and usable `provider/model` entries, in OpenAI format (`object: "list"`) by default and Anthropic format (`first_id`, `last_id`, `has_more`, `type: "model"`) with `anthropic-version`.
- In `backend/crates/api/tests/api/layers.rs`:
  - Extend `cors_allows_the_web_origin_without_credentials` to assert `allow-headers` includes `x-axon-conversation`, and `expose-headers` includes `x-gateway-provider`, `x-gateway-model`, `x-gateway-attempts`, `x-gateway-dropped-params`, `x-axon-message`, `x-should-retry`.
- In `backend/crates/api/tests/api/properties.rs`: allow the field `error` for answers of `/v1/*`, and assert that they carry it and that `/api/v1/*` answers do not. `assert_one_shape` also compares the `error` objects of a cell, so that none shows a difference between inputs.

Run: `./db.sh test -p axon-api --test api gateway_errors`
Expected: FAIL to compile.

- [x] **Step 2: Implement gateway error envelopes, `ConcurrencyTracker`, `UsageRecorder`, CORS updates, and `GET /v1/models`**

- `backend/crates/api/Cargo.toml`: add `bytes.workspace = true` and `futures-core.workspace = true`, and the feature `rt` to `tokio`, for the tasks of the usage writer and of streamed calls; refresh `app/rust/Cargo.lock`.
- `backend/crates/api/src/error.rs`:
  - Add `GatewayEnvelope::{Standard, OpenAi, Anthropic}` detected in `normalize` from `request.uri().path()` and `anthropic-version` header.
  - Render OpenAI and Anthropic `error` objects alongside the `Problem` fields in `ApiError::respond(request_id, envelope)` according to the table under **Decisions** (including Anthropic `type: "error"` and `"prompt is too long"` prefix for `context_length_exceeded`).
  - Implement `From<RouteError> for ApiError` covering every variant, with `sanitize_provider_message(&str) -> String` (redaction + 512-byte char-boundary truncation) and Codex `web_search` hint. `attempts` uses `AttemptReason::as_str`.
  - Add `error.param` from an optional `param` of `ApiError` (`with_param`), for `unsupported_parameter` and for `RouteError::InvalidEffort`, which is 422 `validation_failed` with a fixed detail that names `reasoning_effort` and the seven levels and mentions the levels defined on the key, never the value; it is `null` otherwise.
- `backend/crates/api/src/layers/concurrency.rs`:
  - `ConcurrencyTracker` (`Arc<Mutex<HashMap<UserId, usize>>>`, limit `usize`) with `acquire(&self, user: UserId) -> Result<CallGuard, ApiError>` returning 429 `rate_limited` (`Retry-After: 1`) when at limit; `CallGuard::drop` decrements and removes zero entries. Include unit tests for limit enforcement, per-user isolation, and drop release.
- `backend/crates/api/src/usage.rs`:
  - `UsageRecorder` + `UsageWriterHandle` backed by a `tokio::sync::mpsc::channel` of capacity 4096 and a spawned task calling `axon_data::usage_events::insert`; `record` uses `try_send` (logging a warning on full/closed channel without blocking). The channel carries rows and flush markers (`Flush(oneshot::Sender<()>)`); `flush`, `drain` and the handling of database errors are as under **Decisions**. Only `ApiState` and `AdmittedCall` hold a `UsageRecorder`.
  - Tests in `usage.rs`: `flush_writes_queued_rows_while_a_recorder_lives`, `drain_waits_for_the_last_recorder`, and `rows_of_a_deleted_user_or_team_are_tombstoned_or_dropped` (Review Focus), which also checks that the next row is still written.
- `backend/crates/api/src/layers/mod.rs`: update `cors()` `allow_headers` and `expose_headers`.
- `backend/crates/api/src/state.rs`, `lib.rs`, `testkit.rs`:
  - Store `ConcurrencyTracker` and `UsageRecorder` in `ApiState`; add `keep_alive_interval: Duration` (defaulting to `Duration::from_secs(15)`) and `body_read_timeout: Duration` (defaulting to `Duration::from_secs(120)`) to `ApiParts` (matching `ready_ttl`), plus optional `max_body_bytes`, `max_concurrent_calls`, `keep_alive_interval`, `body_read_timeout` and `total_timeout` (`gateway.total_timeout`) overrides on `TestOptions`; lower the other limits with a given `total_timeout`, because `TestApp::start` changes settings that were already validated: `first_answer_timeout` to at most the same value, and every `first_byte_timeout`, those of `providers` included, to at most half of it, so that the rules of `axon-config` still hold; return `usage_writer: UsageWriterHandle` on `Api` (and add `TestApp::flush_usage(&self)` over `flush` for deterministic tests).
  - Apply `DefaultBodyLimit::max(settings.gateway.max_body_bytes)` on `gateway_group` (no 30 s `TimeoutLayer`).
  - `/v1` has a route in every build from here on, so remove `if_routes` and its test `a_group_without_routes_builds` with the helpers that only it uses, let `behind_authentication` add its layers directly, and correct the comments in `lib.rs` that say that `/v1` can be without routes.
- `backend/crates/api/src/routes/gateway/models.rs` and `mod.rs`:
  - Implement `GET /models` (nested under `/v1`) using `GatewayAuth`, calling `state.parts().models.list_for_gateway(scope, &state.parts().routes)` and formatting OpenAI or Anthropic JSON based on `anthropic-version`, with `created` and `created_at` as under **Decisions**. It enters the OpenAPI document in Task 8, with the chat route.

- [x] **Step 3: Run scoped tests, lint, and commit**

Run:
```bash
./db.sh test -p axon-api --lib
./db.sh test -p axon-api --test api gateway_errors
./db.sh test -p axon-api --test api gateway_models
./db.sh test -p axon-api --test api layers
./db.sh test -p axon-api --test api auth
./db.sh test -p axon-api --test api properties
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

### Task 8: `POST /v1/chat/completions` front door, OpenCode fixtures, golden streams, and OpenAPI (`axon-api`, `web/`)

**Files:**
- Create: `backend/crates/api/src/routes/gateway/call.rs`, `backend/crates/api/src/routes/gateway/chat_completions/{mod,request,response}.rs`
- Modify: `backend/crates/api/src/routes/gateway/mod.rs`, `backend/crates/api/src/openapi.rs`, `backend/crates/api/src/lib.rs`, `backend/crates/api/src/state.rs`, `backend/crates/api/src/testkit.rs`
- Create: `backend/crates/api/tests/fixtures/opencode/{basic_chat,tool_roundtrip,multimodal_vision}.json`
- Create: `backend/crates/api/tests/api/chat_completions.rs`
- Modify: `backend/crates/api/tests/api/{main,openapi}.rs`
- Regenerate: `backend/openapi.json`, `web/src/api/schema.d.ts`

**Interfaces:**
- Consumes: `GatewayRouter::route_recorded`, `format_attempts_header`, `ConcurrencyTracker`, `UsageRecorder`, `estimate_response_tokens` (Tasks 1–7)
- Produces:
  - `POST /v1/chat/completions` (streaming SSE and non-streaming JSON) mounted under `/v1` and documented in `openapi.json` alongside `GET /v1/models` with `api_key` (`X-Api-Key`), `bearer`, and `oidc` security schemes.

- [x] **Step 1: Add scrubbed OpenCode fixtures and write failing `/v1/chat/completions` integration & golden-stream tests**

Record what the current OpenCode really sends (Contract 05, *Client traffic*):
- In `!tmp/g5-opencode/`, write a small capture server on `127.0.0.1` that saves each request body and answers with scripted OpenAI SSE: one plain answer, and one tool call followed by an answer.
- Run a pinned OpenCode (`npx --yes opencode-ai@<version> run ...`) in an empty project there, with its home and config folders also inside `!tmp/g5-opencode/`, a provider whose `baseURL` is the capture server, and the key `dummy`. It must not read the user's own OpenCode configuration or keys.
- Scrub the saved bodies of paths, user names, host names and the long system prompt, shorten them, and note the OpenCode version in Contract 05 (Task 9). Correct **Checked before planning** and the tests where the recording differs.
- If OpenCode cannot run here, write the fixtures from its source, say so in the task report, and add the recording to the verification companion.

Keep the scrubbed recordings under `backend/crates/api/tests/fixtures/opencode/`. They must cover these three cases; a part that the recording lacks is added by hand:
- `basic_chat.json`: `developer` + `user` messages, `stream: true`, `stream_options: { include_usage: true }`, `reasoning_effort: "medium"`.
- `tool_roundtrip.json`: `system` + `user` + `assistant` (`tool_calls` + `reasoning_content`) + `tool` (`tool_call_id`), function `tools` with JSON Schema parameters, `tool_choice: "auto"`, `parallel_tool_calls: true`.
- `multimodal_vision.json`: `user` message with `text` + base64 `image_url` data URI and `detail: "high"`.

Add `TestApp::send_raw(&self, peer, request) -> Response` to `backend/crates/api/src/testkit.rs`, which sets the `ConnectInfo` and returns the response with its body unread; `send`, which reads the whole body, is built on it. The streaming, keep-alive and disconnect tests need it.

Create `backend/crates/api/tests/api/chat_completions.rs`:
- `opencode_fixtures_round_trip_through_chat_completions`: loads all 3 fixtures, sends them to `POST /v1/chat/completions` against `FakeProvider`, asserts normalized request fields arrived unchanged in meaning and response matches OpenAI schema.
- `non_streaming_chat_completions_returns_json_headers_and_usage_event`: verifies `X-Gateway-Provider`, `X-Gateway-Model`, `X-Gateway-Dropped-Params`, `choices[0].message` (text, `reasoning_content`, `tool_calls`), `usage`, and the persisted `usage_events` row (`succeeded`, `ttft_ms`, `total_ms`, `steps_tried == 1`, zero prompt/answer content).
- `golden_streaming_sse_order_and_shape`: asserts exact chunk sequence (`role: "assistant"`, `content` deltas, `reasoning_content` deltas, interleaved parallel `tool_calls` deltas, `finish_reason`, final `usage` chunk, `data: [DONE]`).
- `streaming_usage_chunk_respects_include_usage_and_estimates_missing_usage` (Review Focus): verifies `include_usage: false` omits the final usage chunk while `usage_events` still records estimated tokens (`tokens_estimated = true`), and `include_usage: true` with no provider usage emits the estimated final usage chunk. A streamed answer that is only a tool call gets the same estimate as the collected one.
- `stream_emits_keep_alive_during_silence` (Review Focus): configures a fast test keep-alive interval (e.g., 50 ms on `TestOptions`), stalls the fake provider after the first chunk, and asserts `: keep-alive` SSE comment arrives before the next delta.
- `stream_post_first_chunk_error_emits_error_event_without_done` (Review Focus): fails `FakeProvider` after the first chunk; asserts an OpenAI `{"error": ...}` SSE event is emitted, stream ends without `[DONE]`, no fallback occurs, and `usage_events` records `outcome = "failed"`. Covers `StreamEvent::Error`, whose text reaches neither the client nor the log, and `Err(ProviderError::Rejected)`, whose text reaches the client only sanitized and the log never.
- `stream_ends_with_done_when_the_provider_stays_open_after_finish` (Review Focus): the fake provider sends `Finish` and then hangs, and in a second case fails; asserts `[DONE]` arrives in under 4 s, no error event, and `outcome = "succeeded"`. In a third case `Usage` follows the `Finish` before the hang: `[DONE]` arrives in under 1 s.
- `disconnect_before_the_answer_records_canceled` (Review Focus): drops the request while the fake provider hangs before its first content, streamed and not, and while a non-streamed answer is half collected; asserts one `canceled` row each with `steps_tried == 1`, `provider_id` and `ttft_ms` null and zero tokens, and that the slot is free with `max_concurrent_calls = 1`.
- `model_names_are_bounded_recorded_and_safe_in_headers` (Review Focus): `custom/` plus 200 characters is served and recorded; 301 characters and a NUL are 422 without a row; a model id with `é` and `,` is served with percent-encoded headers.
- `fields_without_a_place_are_refused_or_listed`: `n: 2`, `audio`, `modalities: ["text", "audio"]` and `functions` are 400 `unsupported_parameter` with `error.param`; `n: 1` is accepted and `n: 0` is 422; `stop` works as a string and as an array; an assistant message with `content: null` and `tool_calls` is accepted; `logprobs: true` and a setting that the provider dropped are listed together and once each in `X-Gateway-Dropped-Params`, whose value, `,...` included, is at most 4096 bytes of whole names, and is `...` for one dropped field with a name of 5000 characters; an `input_audio` part is 422.
- `request_fields_follow_the_format`: `system`, `developer`, `assistant` and `tool` messages take their `content` as a string and as an array of `text` parts, with the same result; `max_completion_tokens` wins over `max_tokens`; `stream_options` without `stream: true` is ignored; `reasoning_effort: null` is neither sent nor listed.
- `unknown_effort_values_reach_custom_only` (Review Focus): `"ultra"`, `8192` and `true` reach a provider with `any_effort_value` unchanged; on a concrete model of another one they are 422 `validation_failed` with `error.param = "reasoning_effort"`; an alias with a step of each kind is served by either, and the step that cannot take the value lists `reasoning_effort` in `X-Gateway-Dropped-Params`; an object is 422 for both; `"ultra"` reaches the other provider too once its key defines that level.
- `stream_disconnect_cancels_upstream_releases_slot_and_records_canceled` (Review Focus): sets `max_concurrent_calls = 1`, starts a hanging stream after first chunk, verifies a second concurrent call gets `429 rate_limited`, drops the first response body, verifies the upstream `FakeProvider` stream drops immediately, a new call succeeds (slot released), and `usage_events` records `outcome = "canceled"`.
- `chat_completions_enforces_owner_isolation_and_fallback_headers` (Review Focus): verifies alias fallback on 429 sets `X-Gateway-Attempts: p1/m1;429`, records `steps_tried == 2` in `usage_events`, and never crosses between personal and team keys.
- `chat_completions_enforces_max_body_bytes_and_records_failed_calls`: sets small `max_body_bytes` on `TestOptions`, asserts oversized body returns `413 payload_too_large` with OpenAI `error` object, and routing failure writes a `usage_events` row with `outcome = "failed"` and `error_code`.
- `a_call_over_the_limit_is_refused_before_its_body_is_read`: with `max_concurrent_calls = 1` and one open stream, a second request whose body never yields a byte gets its 429 at once; a malformed body with a free slot is refused, leaves the slot free and records no row.
- `a_stalled_body_frees_its_slot` (Review Focus): with `max_concurrent_calls = 1` and a short `body_read_timeout`, a body that stops after its first bytes gets 504 `request_timeout` with the OpenAI `error` object; the next call is served, and no row is recorded for the first.
- `a_client_that_stops_reading_is_ended_at_the_total_timeout` (Review Focus): with `max_concurrent_calls = 1` and a short `total_timeout`, the test reads the first chunk through `send_raw`, keeps the response and does not poll it again, once with a provider that then hangs and once with one that goes on sending. Without any further poll, the `FakeProvider` stream is dropped, a second call is served, and one row is recorded as `failed` with `provider_timeout`; reading on then gives the error event and no `[DONE]`. In a second case the test stops reading after the chunk with the `finish_reason`, and the provider stays open: the row is `succeeded`, and reading on gives `[DONE]`. The same holds when exactly one text delta and then the `Finish` are left unread: the delta takes the one free place of the channel, and the task has read the `Finish` and waits to send it when the limit comes. Reading on then gives the delta, the `finish_reason` and `[DONE]`. With two deltas left, the task waits on the second and never reads the `Finish`, so the row is `failed`; the test covers that as well. In a third case the response is dropped early: the row is `canceled`, and there is no second one after the timeout.
- `chat_completions_redacts_prompts_answers_and_keys_from_logs`: captures `tracing` logs during a full call with sentinel prompt, tool arguments, answer, and provider key; asserts zero sentinels appear in logs or `usage_events`.

Run: `./db.sh test -p axon-api --test api chat_completions`
Expected: FAIL (route returns 404 / fixtures missing).

- [x] **Step 2: Implement `POST /v1/chat/completions`, wire OpenAPI, and regenerate specs**

- Create `backend/crates/api/src/routes/gateway/call.rs`, which G6's front doors reuse:
  - `AdmittedCall`: the `CallGuard`, the `UsageRecorder`, the `RouteProgress`, the admission time (`Clock` and `Instant`), actor, owner, front door and requested model. `finish(self, CallOutcome)` records the row; `Drop` without it records `Canceled` with what is known, and frees the slot.
  - `gateway_headers(provider_id, model_id, attempts, dropped_params) -> HeaderMap`, built with `axon_router::header_text`, and `spawn_stream`, which starts the task of **One task owns a streamed call** under **Decisions** and returns the receiving end as a `Stream`. The task counts the bytes of the events, waits after `Finish` as under **Decisions** and maps late errors. It sends normalized events and one last item, the end of the stream with its usage or its error; the format adapter turns them into SSE. The task runs in the span of the request, so that its log lines carry the request id.
  - `read_body::<T>(request, &state) -> Result<T, ApiError>`: `ApiJson::<T>::from_request` inside `body_read_timeout`, else `ErrorCode::RequestTimeout`.
- Create `backend/crates/api/src/routes/gateway/chat_completions/{mod,request,response}.rs`:
  - `request.rs`, request DTO + parser -> `GatewayRequest`:
    - Maps leading `system`/`developer` messages to `instructions`, mid-conversation `system`/`developer` to `MessageRole::System`, `user` text / `image_url` (splitting `data:<media_type>;base64,<data>` into `MediaSource::Base64` vs URL into `MediaSource::Url`) / `file` into `ContentPart::Document`, `assistant` text / `reasoning_content` / `reasoning` / `tool_calls` (with `extra_content` / `reasoning_details` opaque envelope decoding), `tool` into `ContentPart::ToolResult`.
    - Maps `tools` (`function` -> `ToolDefinition::Function`; other tool types -> `ToolDefinition::Hosted`), `tool_choice`, `parallel_tool_calls`, `response_format`, `sampling` (`temperature`, `top_p`, `top_k`, `frequency_penalty`, `presence_penalty`, `stop`, `seed`), `max_completion_tokens`/`max_tokens` (rejecting 0 with 422), `reasoning_effort` (through `RequestedEffort::from_json`; `null` is as if left out, and any other value that it refuses is 422), `stream`, `stream_options.include_usage`, and `#[serde(flatten)]` unknown fields into `extra_fields`, with `source_format: Some(WireFormat::OpenAiChat)`.
    - Every field that axon reads, refuses or lists itself is a declared field of the DTO, also `n`, `audio`, `modalities`, `functions`, `function_call`, `logprobs` and `top_logprobs`. Otherwise `flatten` would put it into `extra_fields`, and the provider would get it or the header would list it twice.
    - `max_completion_tokens` wins when both limits are given. `stream_options` counts only with `stream: true`; a non-streamed answer always has its `usage`. The `content` of every role is a string or an array of parts, and `system`, `developer`, `assistant` and `tool` take `text` parts only. `image_url` is an object with `url` and an optional `detail`.
    - Accepts `stop` as a string or an array, and `content: null` on an assistant message with `tool_calls`.
    - Rejects `n: 0`, a `model` outside 1 to 300 characters or with a control character, empty `messages`, and unknown content parts with 422 `validation_failed`; refuses or lists the fields named under **Decisions**.
  - `mod.rs`, handler (`response.rs` holds the JSON and SSE shapes):
    - Takes `GatewayAuth` and the raw `Request` as its arguments, acquires `ConcurrencyTracker::acquire(principal.user_id)`, and only then reads the body with `read_body::<ChatCompletionsRequest>(request, &state)`, so the bodies in memory are bounded per user. `ApiJson` must not be a handler argument: axum runs every extractor before the handler, so the body would be read before the slot is taken. A body that is refused or too slow drops the `CallGuard` and records no row. Then it builds the `AdmittedCall` and calls `gateway_router.route_recorded(scope, &req, &progress)`.
    - On `Err(error)`: finishes the call as `Failed` with its `error_code` and returns `ApiError::from(error)`.
    - Builds gateway response headers (`X-Gateway-Provider`, `X-Gateway-Model`, optional `X-Gateway-Attempts`, optional `X-Gateway-Dropped-Params`).
    - On `RouteResult::Collected`: computes usage (or estimates via `required.estimated_input_tokens` + `estimate_response_tokens`), records `usage_events` (`Succeeded`), and returns 200 JSON `chat.completion`.
    - On `RouteResult::Streamed`: gives `routed.stream` and the `AdmittedCall` to `spawn_stream`, and maps the stream that it returns to a `Stream<Item = Result<Event, Infallible>>` passed to `Sse::new(...).keep_alive(KeepAlive::new().interval(keep_alive_interval).text("keep-alive"))` (default 15 s, configurable in `ApiParts` / `TestOptions` for fast tests). Emits OpenAI chunks, optional final usage chunk only when `include_usage == true`, `[DONE]`, or error SSE event without `[DONE]`; dropping the body closes the channel, and the task then drops `routed.stream` and records `Canceled`, or `Succeeded` when it has read the `Finish`.
- Update `backend/crates/api/src/routes/gateway/mod.rs`, `lib.rs`, and `openapi.rs`:
  - Expose `gateway()` as an `OpenApiRouter<ApiState>` containing `POST /chat/completions` and `GET /models`, each with `#[utoipa::path]` (short description, an explicit `request_body` because the handler takes the raw `Request`, open JSON body/response, security schemes `("oidc" = []), ("bearer" = []), ("api_key" = [])`).
  - Add `api_key` (`ApiKey::Header(ApiKeyValue::new("x-api-key"))`) security scheme to `openapi.rs` and nest `/v1` in `openapi::build()`.
  - Update `OPERATIONS` in `backend/crates/api/tests/api/openapi.rs`, and the number and the message of the `assert_eq!` on its length (`58` -> `60`).
- Regenerate OpenAPI & web TypeScript types:
  ```bash
  cd backend && cargo xtask openapi
  ```

- [x] **Step 3: Run tests, lint, and commit**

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

### Task 9: Server wiring, provider feature gates, nginx/docs, verification companion, and full DoD verification

**Files:**
- Modify: `backend/Cargo.toml`, `backend/crates/server/Cargo.toml`, `backend/crates/server/src/boot.rs`, `backend/crates/server/tests/server/serve.rs`
- Modify: `backend/crates/axon/Cargo.toml`
- Modify: `docker/shared/nginx/app.conf`, `backend/crates/config/tests/load.rs`, `.github/workflows/ci.yml`, `tests/scripts/test_ci.sh`
- Modify: `docs/deployment.md`, `docs/security.md`, `docs/contracts/05. Gateway and providers.md`, `AGENTS.md`, `README.md`, `CONTEXT.md`
- Create: `docs/plans/2027-01-01-g5-first-front-door-verification-done.md`

**Interfaces:**
- Consumes: `axon_provider_generic::register_all`, `axon_provider_groq::GroqProvider`, `axon_api::Api::usage_writer` (Tasks 5–8)
- Produces:
  - `boot::default_registry(&HttpSettings, &GatewaySettings, Arc<dyn Clock>) -> anyhow::Result<ProviderRegistry>` (`pub(crate)`; the tests reach it through `axon_server::start`)
  - `axon-server` features `provider-generic`, `provider-groq` (`default = []`)
  - `axon` bin features `provider-generic`, `provider-groq`, enabled by `server = ["dep:axon-server", "provider-generic", "provider-groq"]`

- [x] **Step 1: Add provider feature gates and wire `default_registry` + shutdown usage drain in `axon-server` and `axon`**

- `backend/Cargo.toml`: add `axon-provider-generic = { path = "crates/providers/generic" }` and `axon-provider-groq = { path = "crates/providers/groq" }` to `[workspace.dependencies]`.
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
  - Add `pub(crate) fn default_registry(http: &HttpSettings, gateway: &GatewaySettings, clock: Arc<dyn Clock>) -> anyhow::Result<ProviderRegistry>` building `HttpClient::new(&http.to_provider_options(gateway))` (when any provider feature is enabled) and registering `axon_provider_generic::register_all` (`#[cfg(feature = "provider-generic")]`) and `GroqProvider::new` (`#[cfg(feature = "provider-groq")]`).
  - Update `boot::start` to build `Arc::new(default_registry(&config.settings.http, &config.settings.gateway, Arc::new(SystemClock))?)` and pass it to `start_with_registry`.
  - Store `usage_writer: Option<UsageWriterHandle>` on `Running`; in `Running::shutdown`, after `tokio::join!(listening, working)` finishes and before `pool.close()`, await `within(deadline, "draining usage events", writer.drain())`.
  - Time the steps as under **Decisions**: `control.graceful_shutdown(Some(shutdown_timeout - reserve))`; the listeners and the worker are awaited until `deadline - reserve + reserve / 4`, and a listener that is still not done gets `control.shutdown()` as today; the drain, the user-change listener and the pool get `deadline`. The listeners, and with them the router and its `UsageRecorder`, are dropped before the drain. Update the doc comments of `shutdown` and of `crates/server/src/lib.rs`.

- [x] **Step 2: Add server integration tests in `backend/crates/server/tests/server/serve.rs`**

- Add `shutdown_drains_pending_usage_events_before_closing_pool`: makes a `/v1/chat/completions` call against a `FakeProvider` through `start_with_registry`, shuts down `Running`, and asserts the `usage_events` row is committed in PostgreSQL before `shutdown()` returns.
- Add `shutdown_records_an_open_stream_as_canceled` (Review Focus): with `shutdown_timeout = 2 s`, opens a stream that hangs after its first chunk and keeps the client connected, shuts down, and asserts a `canceled` row, a shutdown of under 3 s, and no "abandoned" warning in the log.
- Add `#[cfg(all(feature = "provider-generic", feature = "provider-groq"))]` test `compiled_providers_sync_and_serve_chat_completions_through_custom_key`: starts the server with `start(...)` and `allowed_private_hosts = ["127.0.0.1"]`, asserts all 8 providers (`abacus`, `cerebras`, `custom`, `deepseek`, `fireworks`, `groq`, `mistral`, `together`) are synced in `providers`, saves a `custom` key pointing at a local `wiremock` server via `POST /api/v1/keys`, lists `GET /v1/models`, and completes a streamed `POST /v1/chat/completions` call end-to-end.

Run:
```bash
./db.sh test -p axon-server
./db.sh test -p axon-server --all-features
```
Expected: Both PASS.

CI runs only `cargo test -p axon-server`, without features, so the last test would never run there. Add a step with `cargo test -p axon-server --all-features` to `.github/workflows/ci.yml`, and let `ci_tests_the_server_alone` in `tests/scripts/test_ci.sh`, which refuses any other form of that line, accept exactly that flag and require both lines.

Run: `bash tests/scripts/run.sh ci`
Expected: PASS.

- [x] **Step 3: Update nginx config, docs, contracts, and write the G5 human verification companion**

- Add this test to `backend/crates/config/tests/load.rs` first. It keeps nginx above axon's limits when somebody raises a default, and reads only files of the repository: no Docker, no running nginx, no new crate.

  ```rust
  /// nginx must let axon refuse a body or end a call itself, so that the client gets axon's error
  /// and not nginx's HTML page.
  #[test]
  fn nginx_allows_more_than_the_gateway_limits() {
      let conf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docker/shared/nginx/app.conf");
      let conf = fs::read_to_string(conf).unwrap();
      let (_, block) = conf.split_once("location /v1/ {").unwrap();
      let (block, _) = block.split_once('}').unwrap();
      let number = |directive: &str, unit: &str| -> u64 {
          block
              .lines()
              .find_map(|line| line.trim().strip_prefix(directive)?.strip_suffix(';'))
              .and_then(|value| value.trim().strip_suffix(unit)?.parse().ok())
              .unwrap_or_else(|| panic!("location /v1/ needs `{directive} <number>{unit};`"))
      };
      let body_bytes = number("client_max_body_size", "m") * 1024 * 1024;
      let read_timeout = Duration::from_secs(number("proxy_read_timeout", "s"));

      let dir = config_dir();
      let gateway = loaded(&base_vars(&dir)).settings.gateway;
      assert!(body_bytes > u64::try_from(gateway.max_body_bytes).unwrap());
      assert!(read_timeout > gateway.total_timeout);
      // 120 s is the `body_read_timeout` of `axon-api`, which is no setting.
      assert!(number("client_body_timeout", "s") > 120);
      // Otherwise nginx keeps a slow body to itself, and axon can neither time it out nor refuse it.
      assert!(block.lines().any(|line| line.trim() == "proxy_request_buffering off;"));
  }
  ```

  Run: `cd backend && cargo test -p axon-config --test load nginx_allows_more_than_the_gateway_limits`
  Expected: FAIL (``location /v1/ needs `client_max_body_size <number>m;` ``). After the next edit, run it again: PASS.
- `docker/shared/nginx/app.conf`: in `location /v1/`, add `client_max_body_size 33m;`, `proxy_read_timeout 930s;`, `proxy_request_buffering off;` and `client_body_timeout 130s;`. The limits are slightly above axon's own limits, so the client gets axon's error with its `error` object and CORS headers, and not nginx's HTML page.
- `docs/deployment.md`: under **Reverse proxy**, instruct operators to disable response buffering for `/v1/` (`flush_interval -1` in Caddy / `proxy_buffering off` in nginx), to pass request bodies on as they arrive (the default of Caddy; `proxy_request_buffering off` and `client_body_timeout 130s` in nginx), and to raise the body limit above `gateway.max_body_bytes` (default 32 MiB, e.g. `33m`) and the read timeout above `gateway.total_timeout` (default `15m`, e.g. `930s`).
- `docs/security.md`: document gateway front-door error sanitization (`provider_rejected` redaction/truncation, never logged), that the `settings` of a key are stored in plain text and are no place for secrets, and `usage_events` storing only metrics/ids (never prompts or answers).
- `docs/contracts/05. Gateway and providers.md`: record `RouteError::AnswerTooLarge` -> `502 provider_failed` (`x-should-retry: false`), the values and rules under **Decisions** that clients can see (the `error.type` table, attempt reasons, `created` values, header encoding, refused and dropped fields, the length of `model`, the end of a stream, a client that stops reading, what a canceled call records), add `x-should-retry` and `Retry-After` to the response headers that CORS exposes, and update the G5 `Provider facts` / `Client traffic` notes under **Risks and checks at phase start** with what was confirmed on 2027-01-01.
- `AGENTS.md`: add `./db.sh test -p axon-server --all-features` to the commands.
- `AGENTS.md`, `README.md`, `CONTEXT.md`: note `backend/crates/providers/{generic,groq}`, `/v1/chat/completions`, `/v1/models`, and `usage_events`.
- Create `docs/plans/2027-01-01-g5-first-front-door-verification-done.md` with three human checks, each with why an agent cannot do it and the trigger **G5 exit**:
  1. **Recreate local development database** (`./db.sh drop development`, `./compose.sh up development`, `cargo serve`, verify `/ready` and 8 providers synced).
  2. **OpenCode on a real key** (G5 exit criterion: configure OpenCode against `https://axongw.local:44410/v1` with a gateway token and real Groq or preset key, verify `GET /v1/models` and a real streamed + tool-calling turn, check `X-Gateway-Provider`, `X-Gateway-Model`, and `usage_events`).
  3. **Fallback on rate-limited first step** (G5 exit criterion: create an alias whose first step hits a rate-limited/failing endpoint and whose second step is a real key, run OpenCode against the alias, confirm the turn succeeds via fallback and `X-Gateway-Attempts` + `usage_events.steps_tried == 2` record the fallback).

- [x] **Step 4: Run the full Definition of Done verification suite and commit**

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

cd ..
./db.sh prepare && git diff --exit-code -- backend/.sqlx
bash scripts/ci/clippy.sh
bash scripts/ci/testkit-free.sh
bash scripts/ci/rust-toolchain-sync.sh
bash scripts/ci/bridge-clippy.sh
bash scripts/ci/openapi-breaking.sh
bash docker/ci/check.sh
bash tests/scripts/run.sh ci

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
git add .github/workflows/ci.yml backend/ docker/ docs/ tests/scripts/test_ci.sh AGENTS.md README.md CONTEXT.md
git commit -m "feat(server,docs): wire generic and groq providers, usage drain, nginx limits, and G5 docs"
```
