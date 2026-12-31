# G1: Streaming HTTP and the Normalized Model Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Extend `axon-http` with per-call body limits, streamed bodies, a bounded WHATWG SSE parser, per-call timeouts, a per-host rate limiter, and the outbound SSRF address rule; add the normalized gateway request, stream, collector, and capability types to `axon-core`; and resolve F8's deferred entry.

**Architecture:** `axon-http` stays the workspace's sole `reqwest` owner and keeps every existing caller on the 1 MiB body limit and `options.request_timeout` default. Moving `options.request_timeout` from `reqwest::ClientBuilder::timeout` to per-request `timeout_mut()` lets one `HttpClient` serve both short buffered calls and long-lived streaming calls (`CallTimeouts` with `first_byte`, `idle`, and `total` limits). `BodyStream` is the one body reader: the buffered readers and the `SseStream` (around a sans-I/O `SseParser`) are built on it. Outbound address enforcement combines a pre-send URL/IP/port check with a custom `reqwest::dns::Resolve` wrapper on the same single client: the pre-send check refuses a listed hostname on a port that is not listed, so every listed name that reaches the resolver already has a permitted port. `axon-core` gains a `gateway` module holding the normalized request, stream, bounded collector, and capability types. Content sits in newtypes whose `Debug` prints only a size, so message content never leaks into logs and a new field is safe by its type.

**Tech Stack:** Rust 1.100.1 (edition 2024, `reqwest` 0.13.5, `tokio` 1.54, `bytes` 1.12, `governor` 0.10, `ipnet` 2.12, `url` 2.5, `serde` / `serde_json` 1.0, `thiserror` 2.0, `proptest` 1.12, `wiremock` 0.6 — zero new external crates in `backend/Cargo.lock` or `app/rust/Cargo.lock`).

**Spec:** [Contract 05 G1](../contracts/05.%20Gateway%20and%20providers.md#g1-streaming-http-and-the-normalized-model), with [The normalized model (`axon-core`)](../contracts/05.%20Gateway%20and%20providers.md#the-normalized-model-axon-core), [Streaming and limits](../contracts/05.%20Gateway%20and%20providers.md#streaming-and-limits), [Addresses a user can set](../contracts/05.%20Gateway%20and%20providers.md#addresses-a-user-can-set), [Capabilities](../contracts/05.%20Gateway%20and%20providers.md#capabilities), [Security](../contracts/05.%20Gateway%20and%20providers.md#security), and [Testing](../contracts/05.%20Gateway%20and%20providers.md#testing). Read also [01 Engineering standards](../contracts/01.%20Vision%20and%20architecture.md#engineering-standards) and [02 `axon-http`](../contracts/02.%20Foundation.md#axon-http).

## Carried-over work

Every open `docs/plans/*-deferred.md` and `*-verification*.md` was scanned on 2026-12-29:

- **Pulled in:** [`2026-12-20-f8-hardening-deferred-done.md`](2026-12-20-f8-hardening-deferred-done.md) (*"`axon-http`: a body limit per call for provider responses"*). Trigger is the first plan of Contract 05. Resolved by Task 1 (`read_bytes_limit`, `read_text_limit`, `read_json_limit`, and `BodyStream`, keeping the 1 MiB default for `read_bytes`, `read_text`, and `read_json`) and marked done (`git mv` to `-done.md`) in Task 8.
- **Not G1:**
  - `i8-deferred` (*"Master key rotation text"*) waits for G3 (`secrets_rewrap`); *"Rollback without a restore"* waits for the first release.
  - `c2a-deferred` (*"Reach the development stack from a phone"*) waits for the user or a plan needing a real phone.
  - `zitadel-v4-23-2-upgrade-deferred` waits for the next Zitadel image upgrade.
  - Open human verifications (`i4`, `i8`, `c2a`, `zitadel`, `c5`, `c6`, `c7` verification and `-verification-deferred` files) wait on human checks or outside hardware; they do not block G1.

## Checked before planning

Checked on 2026-12-29 at `e88b72a`, on Windows (`stage` branch):

- Local toolchain: `rustc 1.100.1`, `cargo 1.100.1`.
- Every crate G1 adds to `axon-http` is already resolved in both `backend/Cargo.lock` and `app/rust/Cargo.lock` (no new external crate, no `deny.toml` skip change). `proptest` is in `backend/Cargo.lock` only, which is enough: the app does not build the dev-dependencies of `axon-http`.
  - `bytes` `1.12.2` (add `bytes = "1.12"` to `backend/Cargo.toml` `[workspace.dependencies]`).
  - `governor` `0.10.4` (already in `backend/Cargo.toml` `[workspace.dependencies]`; pure Rust, Android/iOS-compatible).
  - `ipnet` `2.12.3` (already in `backend/Cargo.toml` `[workspace.dependencies]`).
  - `url` `2.5.9` (already in `backend/Cargo.toml` `[workspace.dependencies]`). `reqwest` re-exports only `Url`, not `url::Host`, so `axon-http` needs the crate itself.
  - `proptest` `1.12.0` (already in `backend/Cargo.toml` `[workspace.dependencies]`, dev-dependency only).
  - `tokio` `1.54.2` (enable `net` alongside `time` in `axon-http` for non-blocking `tokio::net::lookup_host`).
- Verified against `reqwest` 0.13.5 source:
  - `reqwest::dns::GaiResolver` is `pub(crate)`, so custom `Resolve` implementations resolve hostnames with `tokio::net::lookup_host((name.as_str(), 0))` (which uses tokio's blocking pool internally). `reqwest::dns::Name::as_str(&self) -> &str` is public.
  - `reqwest::ClientBuilder::timeout(...)` sets a client-level fallback `TotalTimeout` that a per-request `None` cannot clear; leaving `ClientBuilder::timeout` unset and writing `*request.timeout_mut() = Some(default_timeout)` in `HttpClient::send` / `send_with_retry` preserves exact existing behavior (headers + body covered by `options.request_timeout`) while allowing `send_with_timeouts` to pass longer or `None` total deadlines on the same `HttpClient`.
  - `reqwest::Response::chunk(&mut self)` works without enabling `reqwest`'s `stream` feature (keeping `tokio/fs` out of `axon-http`).
  - `connect_via_proxy` connects with the client's own `HttpConnector`, so a custom resolver also resolves the hostname of a proxy.
- Verified with a scratch crate on `reqwest` 0.13.5 and `url` 2.5.9:
  - One client with one resolver reaches a listed name at a loopback address. An error type returned by the resolver is found by walking `source()` of the `reqwest::Error`, and `is_connect()` is true for it.
  - `model.lan.` (trailing dot) reaches the resolver as `model.lan.`, so it does not match an entry `model.lan` and stays under the strict rule.
  - With a proxy at `http://proxy.lan:<port>`, the resolver sees `proxy.lan` and never the target. An unlisted private proxy name is refused; a listed one works. A proxy given as an IP address (`http://127.0.0.1:<port>`) works with nothing listed, because an IP address never reaches the resolver.
  - `url::Host::parse` lowercases names, converts them to punycode, accepts `_`, turns `127.1` into `127.0.0.1`, and refuses empty text, spaces, and `@`. It accepts `*.lan`, and `u16::from_str` accepts `+80`, so the entry parser must refuse both itself.
- Existing `HttpOptions` struct literals exist in exactly two places (`backend/crates/config/src/settings.rs` and `backend/crates/http/src/tls_tests.rs`); every other caller uses `HttpOptions::new(...)`.
- No caller outside `axon-http` destructures `HttpError::Timeout`'s `source` field (all match `HttpError::Timeout { .. }`), so widening `source` from `HttpSource` to `Option<HttpSource>` is source-compatible across the workspace and `app/rust/`.
- `backend/crates/core/tests/constructor_guard.rs` allows `clippy::disallowed_methods` in `crates/http/src/body.rs` and `crates/http/src/client.rs` (not other files of `axon-http`). Putting `pub(crate) async fn next_raw_chunk` in `body.rs` and building the clients in `client.rs` keeps `stream.rs` free of `#[expect(clippy::disallowed_methods)]` without widening `RULES`.
- `app/rust/Cargo.lock` depends on `axon-http` through `axon-client`, and CI rejects a stale `app/rust/Cargo.lock`. Task 8 refreshes and verifies `app/rust/Cargo.lock` and runs `scripts/ci/bridge-clippy.sh` and `cargo deny check` in `app/rust/`.
- `tests/scripts/test_docs.sh` checks every relative link in `docs/contracts/*.md`, so renaming `2026-12-20-f8-hardening-deferred.md` to `-done.md` in Task 8 must also update its link in Contract 05 G1.

## Decisions

- **Default `request_timeout` moved to per-request application.** `HttpClient::new` no longer calls `reqwest::ClientBuilder::timeout`; instead it stores `default_timeout: Duration` and applies it to `request.timeout_mut()` in `send` and `send_with_retry` when the caller did not set one. `send_with_timeouts` applies `CallTimeouts { first_byte, idle, total }` independently, so a 15-minute streaming call and a 30-second JSON call share the same client and connection pool cleanly.
- **One owner per limit.** For a call with `CallTimeouts`, `BodyStream` enforces every limit and the `reqwest` timeout of the request is cleared, also when the caller set one on the `RequestBuilder`. For `send` and `send_with_retry`, `reqwest` enforces the one total timeout, as today. No limit is enforced twice.
- **`first_byte` lasts until the first body chunk, not only until the headers.** A provider that answers 200 and then stalls is cut off after `first_byte` (60 s in Contract 05), not after `idle` (120 s). `idle` starts after the first chunk, or with the headers when `first_byte` is `None`.
- **One body reader.** `read_bytes`, `read_text`, `read_json`, their `_limit` forms, and the methods of `StreamResponse` all drain a `BodyStream`. `StreamResponse` has no way back to a raw `Response`, because that would silently drop its limits.
- **`HttpError::Timeout` accepts optional `HttpSource`.** Changing `Timeout { url: RedactedUrl, #[source] source: Option<HttpSource> }` allows both `reqwest`-originated timeouts (`Some`) and `tokio::time::timeout` deadlines (`None`, for `first_byte`, `idle`, and `total` on streamed bodies) to map to the same transient `HttpError::Timeout`.
- **One client, with the port of a listed hostname checked before sending.** `reqwest::dns::Resolve` receives only `Name`, never the scheme or port. Instead of a second client for listed hostnames, the pre-send check refuses a URL whose hostname is listed only with other ports (`AddressRefusal::PortNotAllowed`). Every listed name that reaches the resolver therefore has a permitted port, and the resolver can accept the name. Redirects stay on the same origin, so they cannot change the port. This follows Contract 05: "An entry with a port permits that port alone, which is checked before sending."
  - Accepted trade-off: an entry `api.example.com:8443` also blocks `https://api.example.com/` (port 443), even though that host is public, until the operator lists `api.example.com:443` or `api.example.com`. This is rarely met: a public `https` host needs no entry on any port, so only private hosts, and public ones that speak plain `http`, belong in the list. Task 8 writes this into Contract 05 and `docs/security.md`.
  - An IP address in the URL needs no such rule: the pre-send check decides it completely.
- **A private system proxy is set by IP address, or listed by name.** With `system_proxy` on, the resolver sees the name of the proxy instead of the target.
  - Recommended: the operator sets the proxy by IP address (`HTTPS_PROXY=http://10.0.0.9:3128`) and lists nothing. The address never reaches the resolver, and a user URL that names it is still refused before sending, unless another entry covers it.
  - A proxy whose name resolves to a private address is refused until its hostname is in `allowed_private_hosts`. This fails closed. Skipping the resolver check instead would open every host in `NO_PROXY` to user URLs. The cost is that a user URL can then name the proxy host too, so the entry should carry the proxy's port.
  - Behind any proxy, axon does not see the final address, so a user's hostname that resolves to a private address is not caught by axon. The proxy itself must refuse private destinations. Task 8 documents all three points.
- **All-or-nothing DNS filtering and IPv4-in-IPv6 canonicalization.** If a hostname resolves to multiple addresses and *any* resolved address is disallowed (e.g., `[93.184.216.34, 127.0.0.1]`), resolution fails with `AddressRefusal::NonPublicIp` so no fallback or dual-stack path can ever reach a private address. IPv4-mapped IPv6 addresses (`::ffff:0:0/96`) are canonicalized to their embedded `Ipv4Addr` before both public-IP and IP/CIDR allowlist checks; deprecated IPv4-compatible (`::/96`), NAT64 (`64:ff9b::/96`, `64:ff9b:1::/48`), 6to4 (`2002::/16`), and Teredo/IETF (`2001::/23`) are unconditionally non-public.
- **The query rule belongs to the base URL only.** Contract 05 forbids a query in the URL a user sets, so `check_base_url` refuses it. `check_request_url` does not look at the query: axon's own provider code builds it (Gemini's `?alt=sse`, for example). `AddressPolicy` therefore holds only the allowed hosts, and its `Default` is the strictest policy.
- **Sans-I/O `SseParser` + pull-driven `SseStream`.** `SseParser` operates on raw `&[u8]` slices with a single `max_event_bytes` cap (covering both the in-progress line — including comments — and accumulated event fields), decodes completed lines with `String::from_utf8_lossy` per WHATWG SSE so split multi-byte UTF-8 and invalid bytes never corrupt or panic, handles `\r\n` split across chunks, strips one leading UTF-8 BOM, and discards incomplete events at EOF. `push` appends to the caller's queue, so events completed before an oversized one in the same chunk are still delivered and the result never depends on how the bytes were split. `SseStream` pulls from `BodyStream` only when its event queue is empty, guaranteeing backpressure.
- **The rate limiter is internal.** Only `HostRateLimit` and the `HttpOptions` field are public. Waiting for a slot counts toward the time limit of the call: `request_timeout` for each attempt of `send` and `send_with_retry`, and the earlier of `first_byte` and `total` for `send_with_timeouts`. A wait that would pass the limit fails at once with `HttpError::Timeout`.
- **Redaction by type, not by handwritten `Debug`.** Contract 05 requires redaction tests for message content in `Debug` output. `Content(String)` and `JsonContent(serde_json::Value)` print only a size or a JSON kind, as `wire::Secret` already does for secrets. Every field that can hold prompt text, answer text, tool arguments, tool descriptions and schemas, hosted tool settings, stop sequences, media data or URLs, filenames, opaque values, unknown field values, or a provider's error text uses one of them, and every type derives `Debug`. `axon-http` does not depend on `axon-core`, so `SseEvent` and `SseParser`, which hold the same text before it is parsed, have a handwritten `Debug` instead. Roles, model names, media types, tool names, ids, and counts stay readable.
- **All missing capabilities are reported, not the first.** Contract 05 answers 422 when every step of an alias is skipped for the same missing capability. The router can only find that shared capability when each step reports its whole set: a step without `remote_media` and `web_search` and a step without `web_search` share `web_search`.
- **A collected answer is complete or an error.** `StreamCollector::finish` fails with `CollectError::Incomplete` when no `Finish` event arrived, so a cut stream never passes for an answer. Saving a partial chat answer is G9's work.
- **Work branch for execution.** Planning stays on `stage`. Before the first code edit (Task 1 Step 1), switch to `feat/g1-streaming-http-and-normalized-model` from `stage`.

## Global Constraints

- US English everywhere, including identifiers and wire values. Conventional Commits.
- Every code edit goes on work branch `feat/g1-streaming-http-and-normalized-model`; never commit code directly on `stage` or `main`, and never push without user approval.
- `unsafe_code = "forbid"`; no `unwrap`, `expect`, or `panic!` outside tests; no blocking calls on tokio runtime threads; library crates (`axon-http`, `axon-core`) use `thiserror`, never `anyhow`.
- Silence any unavoidable lint with scoped `#[expect(..., reason = "...")]`, never `#[allow]`. Do not widen `constructor_guard.rs` `RULES` unless unavoidable (this plan does not widen `RULES`).
- Zero new external crates in `backend/Cargo.lock` or `app/rust/Cargo.lock`; reuse workspace `bytes`, `governor`, `ipnet`, `proptest`, `tokio`, and `url`.
- Never enable `reqwest`'s `blocking` or `cookies` features.
- Every existing caller of `axon-http` keeps the 1 MiB body limit (`MAX_BODY_BYTES`) and `options.request_timeout` default.
- Never stop, restart, or remove running `axon-*` containers or volumes.

## Review Focus

| Condition | Expected result | Test |
| --- | --- | --- |
| `allowed_private_hosts` contains `model.lan:11434` and a request hits `https://model.lan:8443/` where `model.lan` resolves to `10.0.0.5` | Refused before sending with `HttpError::AddressRefused { reason: PortNotAllowed }` (`ErrorClass::Permanent`); the resolver is never asked | Task 4, `hostname_port_entry_refuses_every_other_port` |
| `system_proxy` is on and the proxy is at a private address | Set by hostname: refused with `AddressRefused` until that hostname is listed. Set by IP address: works with nothing listed, while a user URL naming that address is still refused before sending | Task 4, `a_private_proxy_name_needs_an_entry`, `a_proxy_set_by_ip_address_needs_no_entry` |
| `allowed_private_hosts` contains `10.0.0.0/8` or `10.0.0.5` and a request hits `http://internal.example/` resolving to `10.0.0.5` | Refused before sending (`http` is only allowed when the host written in the URL is itself permitted, never via resolved IP), while `https://internal.example/` succeeds | Task 4, `http_is_allowed_only_when_written_host_is_permitted` |
| A hostname resolves to both a public and a private IP (`[93.184.216.34, 127.0.0.1]`), rebinds to a private IP on a later connection, or a URL embeds IPv4 in IPv6 (`::ffff:127.0.0.1`, `::127.0.0.1`, `64:ff9b::127.0.0.1`, `2002:7f00:0001::`) | Every case fails with `HttpError::AddressRefused` (`ErrorClass::Permanent`) and never connects to the private IP | Task 4, `mixed_public_and_private_dns_is_refused`, `dns_rebinding_is_refused_on_reconnect`, `refuses_ipv4_embedded_in_ipv6` |
| An SSE stream splits `\r\n` or a 4-byte UTF-8 character across chunk boundaries, sends an infinite comment line without `\n`, or sends a valid event and an oversized one in one chunk | Split `\r\n` and split UTF-8 decode identically to an unsplit stream; an oversized comment line fails with `SseError::EventTooLarge` without unbounded buffering; the valid event is delivered before the error; arbitrary byte splits never panic | Task 2, `split_crlf_and_multibyte_utf8_match_unsplit`, `oversized_event_and_oversized_comment_are_rejected`, `events_before_an_oversized_one_are_delivered`, `prop_arbitrary_splits_and_bytes_never_panic` |
| A streaming call runs longer than `options.request_timeout` while sending chunks faster than `idle`, sends headers and then no body, stalls past `idle`, or is dropped mid-stream | Runs cleanly past `options.request_timeout` up to `CallTimeouts::total`, times out after `first_byte` when no chunk arrives and after `idle` on a later stall, and cancels the upstream TCP stream when dropped | Task 1, `stream_outlives_default_request_timeout_within_total`, `stream_first_byte_timeout_covers_the_first_chunk`, `stream_idle_timeout_fires_on_stall`, `dropping_body_stream_cancels_upstream` |
| A `GatewayRequest`, `StreamEvent`, `GatewayResponse`, or `CollectError` containing sensitive prompt/answer/tool/filename/opaque strings is formatted with `{:?}` or, for the error, `{}` | Zero sentinel strings appear in the output, nor in that of an `SseEvent` or `SseParser` | Task 2, `debug_output_holds_no_event_data`; Task 5, `debug_output_redacts_all_request_content`; Task 6, `stream_and_collector_output_redacts_content` |
| A tool call's arguments keep arriving after a text delta or another tool call started, or name an index that never started, or the stream ends without `Finish` | Late arguments land in their own call at its original position; an unknown index is `CollectError::UnknownToolCall`; a missing `Finish` is `CollectError::Incomplete` | Task 6, `late_tool_arguments_land_in_their_call`, `unknown_index_and_missing_finish_are_errors` |
| A request targets a model absent from the catalog (`model_caps = None`) while using a remote image URL or hosted `web_search` tool, or sets `reasoning.effort = High` with `required = false` | Unknown model skips model capability flags but still returns `MissingCapability::RemoteMedia` / `MissingCapability::HostedTool("web_search")`; non-required reasoning tuning does not require `reasoning` | Task 7, `unknown_model_still_checks_provider_capabilities`, `reasoning_tuning_alone_does_not_require_reasoning_capability` |

## File Structure

| File | Responsibility |
| --- | --- |
| `backend/Cargo.toml` | Adds `bytes = "1.12"` to `[workspace.dependencies]` (already `1.12.2` in lockfile) |
| `backend/crates/http/Cargo.toml` | Wires workspace `bytes`, `governor`, `ipnet`, `url`, `tokio/net`, and dev-only `proptest` |
| `backend/crates/http/src/error.rs` | Makes `HttpError::Timeout.source` optional; adds `SseEventTooLarge`, `AddressRefusal`, and `AddressRefused`; downcasts connect-time address refusals to `AddressRefused` |
| `backend/crates/http/src/body.rs` | Adds `read_bytes_limit`, `read_text_limit`, `read_json_limit` over `BodyStream`, and `pub(crate) next_raw_chunk`; keeps 1 MiB defaults on `read_bytes`/`read_text`/`read_json` |
| `backend/crates/http/src/stream.rs` | `CallTimeouts`, `StreamResponse`, and `BodyStream`, the one body reader, enforcing per-call `first_byte`, `idle`, and `total` deadlines |
| `backend/crates/http/src/sse.rs` | Sans-I/O `SseParser`, `SseEvent`, `SseError`, `DEFAULT_MAX_SSE_EVENT_BYTES`, and async `SseStream` + `proptest` suite |
| `backend/crates/http/src/rate_limit.rs` | Public `HostRateLimit` and the `pub(crate)` `HostRateLimiter` backed by `governor`, keyed by the host of the URL |
| `backend/crates/http/src/address.rs` | `AllowedHost`, `ParseAllowedHostError`, `AddressPolicy`, `is_public_ip`, `Lookup` trait, and `reqwest::dns::Resolve` adapter |
| `backend/crates/http/src/options.rs` | Adds optional `host_rate_limit` and `address_policy` fields and builder helpers to `HttpOptions` |
| `backend/crates/http/src/client.rs` | Per-request default timeout, `send_with_timeouts`, per-host rate limiting, pre-send address check, and the policy resolver on the one client |
| `backend/crates/http/src/lib.rs` | Re-exports the new `axon-http` public surface |
| `backend/crates/http/src/client_tests.rs`, `tls_tests.rs`, `backend/crates/config/src/settings.rs` | Updates `HttpOptions` struct literals and adds body-limit regression tests |
| `backend/crates/core/src/gateway/mod.rs` | Module root, `WireFormat`, and re-exports |
| `backend/crates/core/src/gateway/content.rs` | `Content` and `JsonContent`, the newtypes whose `Debug` prints no content |
| `backend/crates/core/src/gateway/request.rs` | Normalized `GatewayRequest`, `Instruction`, `Message`, `ContentPart`, `MediaSource`, `ToolDefinition`, `ToolChoice`, `ResponseFormat`, `SamplingSettings`, `ReasoningSettings`, `CacheControl`, `OpaqueState` |
| `backend/crates/core/src/gateway/stream.rs` | `StreamEvent`, `TokenUsage`, `FinishReason`, `GatewayResponse`, bounded `StreamCollector`, and `CollectError` |
| `backend/crates/core/src/gateway/capabilities.rs` | `ModelCapabilities`, `ProviderCapabilities`, `RequiredCapabilities`, `MissingCapability`, `estimate_tokens`, and `missing_capabilities` |
| `backend/crates/core/src/lib.rs`, `backend/crates/core/tests/gateway_request.rs`, `gateway_stream.rs`, `gateway_capabilities.rs` | Exports `pub mod gateway` and tests each part |
| `docs/plans/2026-12-20-f8-hardening-deferred-done.md`, `docs/contracts/02. Foundation.md`, `docs/contracts/05. Gateway and providers.md`, `docs/security.md`, `CONTEXT.md`, `app/rust/Cargo.lock` | Marks F8 deferred done, updates the contracts, security guide and glossary, syncs the app lockfile |

---

### Task 1: Per-call body limits, streamed bodies, and per-call timeouts in `axon-http`

**Files:**
- Create: `backend/crates/http/src/stream.rs`
- Modify: `backend/Cargo.toml`, `backend/crates/http/Cargo.toml`, `backend/crates/http/src/error.rs`, `backend/crates/http/src/body.rs`, `backend/crates/http/src/client.rs`, `backend/crates/http/src/lib.rs`, `backend/crates/http/src/client_tests.rs`

**Interfaces:**
- Consumes: existing `HttpClient`, `HttpOptions`, `HttpError`, `MAX_BODY_BYTES`, `redact_url`, `retry_after`.
- Produces:
  - In `axon_http` (re-exported from `body.rs`):
    ```rust
    pub async fn read_bytes_limit(response: Response, max_bytes: usize) -> Result<Vec<u8>, HttpError>;
    pub async fn read_text_limit(response: Response, max_bytes: usize) -> Result<String, HttpError>;
    pub async fn read_json_limit<T: DeserializeOwned>(response: Response, max_bytes: usize) -> Result<T, HttpError>;
    ```
  - In `axon_http` (re-exported from `stream.rs` and `bytes`):
    ```rust
    pub use bytes::Bytes;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct CallTimeouts {
        pub first_byte: Option<Duration>,
        pub idle: Option<Duration>,
        pub total: Option<Duration>,
    }

    pub struct StreamResponse { /* wraps BodyStream */ }
    impl StreamResponse {
        pub fn status(&self) -> StatusCode;
        pub fn headers(&self) -> &header::HeaderMap;
        pub fn url(&self) -> &Url;
        pub fn retry_after(&self, now: SystemTime) -> Option<Duration>;
        pub fn error_for_status(self) -> Result<Self, HttpError>;
        pub fn into_body_stream(self) -> BodyStream;
        pub async fn read_bytes(self, max_bytes: usize) -> Result<Vec<u8>, HttpError>;
        pub async fn read_text(self, max_bytes: usize) -> Result<String, HttpError>;
        pub async fn read_json<T: DeserializeOwned>(self, max_bytes: usize) -> Result<T, HttpError>;
    }

    pub struct BodyStream { /* wraps Response, url: RedactedUrl, first_chunk_deadline: Option<Instant>, idle: Option<Duration>, total_deadline: Option<Instant>, started: bool, done: bool */ }
    impl BodyStream {
        pub fn new(response: Response) -> Self; // no limits of its own: the timeout of the request still applies
        pub fn url(&self) -> &RedactedUrl;
        pub async fn next_chunk(&mut self) -> Option<Result<Bytes, HttpError>>;
    }
    ```
  - On `HttpClient`:
    ```rust
    pub async fn send_with_timeouts(
        &self,
        request: RequestBuilder,
        timeouts: CallTimeouts,
    ) -> Result<StreamResponse, HttpError>;
    ```
  - On `HttpError`: `Timeout { url: RedactedUrl, #[source] source: Option<HttpSource> }` and `SseEventTooLarge { url: RedactedUrl, limit: usize }` (classed `ErrorClass::Permanent`, consumed by Task 2).

- [ ] **Step 1: Verify and create the work branch**

Check `git branch --show-current`. On `stage`, switch to `feat/g1-streaming-http-and-normalized-model`:
```bash
git switch -c feat/g1-streaming-http-and-normalized-model
```

- [ ] **Step 2: Wire `bytes` in manifests**

Add `bytes = "1.12"` to `[workspace.dependencies]` in `backend/Cargo.toml` and `bytes.workspace = true` to `[dependencies]` in `backend/crates/http/Cargo.toml`.

- [ ] **Step 3: Write failing tests for per-call body limits, `BodyStream`, and `CallTimeouts`**

Add tests in `backend/crates/http/src/client_tests.rs` and `backend/crates/http/src/stream.rs`:

| Test | Asserts |
| --- | --- |
| `body_limit_variants_accept_larger_and_reject_smaller_caps` | A 1.5 MiB response fails `read_bytes` (`TooLarge { limit: MAX_BODY_BYTES }`) and succeeds with `read_bytes_limit(resp, 2 * 1024 * 1024)`; a 100-byte JSON/text response fails `read_text_limit(..., 50)` and `read_json_limit::<Value>(..., 50)` with `TooLarge { limit: 50 }` (`ErrorClass::Permanent`, redacted URL) |
| `stream_outlives_default_request_timeout_within_total` | With `options.request_timeout = 150ms`, a raw TCP server sends 4 chunks spaced 80ms apart (~320ms total); `send_with_timeouts` with `CallTimeouts { first_byte: Some(500ms), idle: Some(300ms), total: Some(2s) }` receives all 4 chunks in order and terminates with `None` |
| `stream_first_byte_timeout_fires_before_headers` | A raw TCP server accepts and holds without writing headers; `send_with_timeouts` with `first_byte: Some(150ms)` fails with `HttpError::Timeout { .. }` (`ErrorClass::Transient`, redacted URL) in under 1s |
| `stream_first_byte_timeout_covers_the_first_chunk` | A raw TCP server sends headers at once and no body; with `first_byte: Some(150ms)`, `idle: Some(5s)`, `next_chunk` returns `Some(Err(HttpError::Timeout { .. }))` in under 1s. With `first_byte: None`, `idle: Some(150ms)` ends the same call |
| `call_timeouts_replace_a_timeout_set_on_the_request` | `client.request(..).timeout(100ms)` sent with `CallTimeouts { total: Some(2s), .. }` receives chunks for ~300ms without an error |
| `stream_idle_timeout_fires_on_stall` | A raw TCP server sends headers + chunk 1 immediately and then stalls; `BodyStream::next_chunk` yields chunk 1 and then returns `Some(Err(HttpError::Timeout { .. }))` after `idle: Some(150ms)` |
| `stream_total_timeout_fires_even_when_chunks_keep_arriving` | A raw TCP server trickles 1 byte every 50ms indefinitely; `BodyStream::next_chunk` fails with `HttpError::Timeout { .. }` once `total: Some(250ms)` elapses |
| `stream_response_buffered_readers_enforce_limit_and_timeout` | `StreamResponse::read_bytes(10)` rejects a 20-byte body with `TooLarge { limit: 10 }`, and a stalling body returns `HttpError::Timeout` under `idle` |
| `dropping_body_stream_cancels_upstream` | A raw TCP server writes headers + chunk 1 and waits on a write/EOF loop; dropping `BodyStream` after chunk 1 causes the server side to observe EOF/reset within 1s |

Stub `read_*_limit`, `CallTimeouts`, `StreamResponse`, `BodyStream`, and `send_with_timeouts` so tests compile and fail.

- [ ] **Step 4: Run tests to verify they fail**

Run in `backend/`: `cargo test -p axon-http`.
Expected: FAIL on the new tests.

- [ ] **Step 5: Implement body limits, `BodyStream`, `StreamResponse`, and per-call timeouts**

- `backend/crates/http/src/error.rs`:
  - Change `HttpError::Timeout`'s `source` to `#[source] source: Option<HttpSource>`. Update `HttpError::transport` to construct `Self::Timeout { url, source: Some(source) }`.
  - Add `HttpError::SseEventTooLarge { url: RedactedUrl, limit: usize }` with `#[error("an SSE event from {url} is larger than {limit} bytes")]`, mapped to `ErrorClass::Permanent`.
- `backend/crates/http/src/body.rs`:
  - Extract `pub(crate) async fn next_raw_chunk(response: &mut Response, url: &RedactedUrl) -> Result<Option<Bytes>, HttpError>` holding the single `#[expect(clippy::disallowed_methods, ...)]` around `response.chunk().await`.
  - Implement `read_bytes_limit` as `BodyStream::new(response).read_to_end(max_bytes)`, and `read_text_limit` and `read_json_limit` on top of it, with one `pub(crate)` helper each for the charset (`encoding_of(headers)`) and for JSON decoding (position only in the error), which `StreamResponse` reuses. The old read loop goes away.
  - Implement `read_bytes`, `read_text`, and `read_json` by calling `*_limit(..., MAX_BODY_BYTES)`.
- `backend/crates/http/src/stream.rs`:
  - Define `CallTimeouts`, `StreamResponse`, and `BodyStream`.
  - In `BodyStream::next_chunk(&mut self)`, with `tokio::time::Instant` for every deadline:
    - Return `None` when `done`.
    - When `total_deadline` has passed, set `done = true` and return `Some(Err(HttpError::Timeout { url, source: None }))`, even when more data is ready. Otherwise a trickling server would never hit the limit.
    - Pick the wait limit: before the first chunk `first_chunk_deadline`, or `now + idle` when there is none; after it `now + idle`. Take the earlier of that and `total_deadline`.
    - Wrap `body::next_raw_chunk(&mut self.response, &self.url)` in `tokio::time::timeout_at` when a limit exists. It polls the body first, so a chunk that has already arrived wins over a passed `first_chunk_deadline` when the caller was slow to read.
    - On elapsed, on `Err`, and on the end of the body, set `done = true`. Map elapsed to `HttpError::Timeout { url, source: None }`.
  - `pub(crate) async fn read_to_end(self, max_bytes: usize) -> Result<Vec<u8>, HttpError>`: check `content_length()` first, then drain `next_chunk` and fail with `TooLarge` before a chunk would pass `max_bytes`.
  - `StreamResponse::read_bytes`, `read_text`, and `read_json` call `read_to_end` and the helpers of `body.rs`.
- `backend/crates/http/src/client.rs`:
  - Remove `.timeout(options.request_timeout)` from `reqwest::Client::builder()` and store `default_timeout: Duration` on `HttpClient`.
  - In `send` and `send_with_retry`: if `request.timeout().is_none()`, set `*request.timeout_mut() = Some(self.default_timeout)`.
  - Implement `send_with_timeouts(request, timeouts)`:
    - Build and prepare `request`, create `request_span`.
    - Compute `started`, `first_chunk_deadline = started + first_byte`, and `total_deadline = started + total`, each only when its limit is set.
    - Set `*request.timeout_mut() = None`: `BodyStream` owns the limits of this call.
    - Run `self.execute(request, &span, 1)` in `timeout_at` with the earlier of the two deadlines (mapping `Elapsed` to `HttpError::Timeout { url, source: None }`).
    - Return a `StreamResponse` whose `BodyStream` carries `first_chunk_deadline`, `idle`, and `total_deadline`.
- `backend/crates/http/src/lib.rs`: declare `mod stream;` and re-export `Bytes`, `BodyStream`, `CallTimeouts`, `StreamResponse`, `read_bytes_limit`, `read_text_limit`, `read_json_limit`.

- [ ] **Step 6: Run tests and verify every existing caller still passes**

```bash
(cd backend && cargo test -p axon-http)
(cd backend && cargo test -p axon-core --test constructor_guard)
(cd backend && bash ../scripts/ci/clippy.sh)
```
Expected: all tests PASS (including `a_body_that_stalls_times_out`, `timeout_is_transient_and_names_only_the_redacted_url`, and `constructor_guard`), clippy clean with `-D warnings`.

- [ ] **Step 7: Commit**

```bash
git add backend/Cargo.toml backend/Cargo.lock backend/crates/http/
git commit -m "feat(http): add per-call body limits, streamed bodies, and call timeouts"
```

---

### Task 2: Bounded WHATWG SSE parser and `SseStream` in `axon-http`

**Files:**
- Create: `backend/crates/http/src/sse.rs`
- Modify: `backend/crates/http/Cargo.toml`, `backend/crates/http/src/stream.rs`, `backend/crates/http/src/lib.rs`

**Interfaces:**
- Consumes: `BodyStream`, `StreamResponse`, `HttpError::SseEventTooLarge`, `RedactedUrl`.
- Produces (re-exported at `axon_http` root):
  ```rust
  /// Default per-event byte cap (1 MiB).
  pub const DEFAULT_MAX_SSE_EVENT_BYTES: usize = 1024 * 1024;

  // Handwritten `Debug`: the event name, `retry`, and the byte lengths of `data` and `id`.
  #[derive(Clone, PartialEq, Eq)]
  pub struct SseEvent {
      pub event: Option<String>,
      pub data: String,
      pub id: Option<String>,
      pub retry: Option<u64>,
  }

  #[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
  pub enum SseError {
      #[error("SSE event exceeded {limit} bytes")]
      EventTooLarge { limit: usize },
  }

  // Handwritten `Debug`: buffer sizes only.
  pub struct SseParser { /* line buffer, event accumulators, last_event_id, max_event_bytes, saw_first_chunk, pending_cr */ }
  impl SseParser {
      pub fn new(max_event_bytes: usize) -> Self;
      /// Appends each completed event to `events`. On an error, `events` keeps those completed before it.
      pub fn push(&mut self, bytes: &[u8], events: &mut VecDeque<SseEvent>) -> Result<(), SseError>;
      pub fn finish(&mut self);
      pub fn last_event_id(&self) -> Option<&str>;
  }

  pub struct SseStream { /* BodyStream, SseParser, VecDeque<SseEvent>, failed: Option<HttpError>, done */ }
  impl SseStream {
      pub fn new(body: BodyStream, max_event_bytes: usize) -> Self;
      pub fn last_event_id(&self) -> Option<&str>;
      pub async fn next_event(&mut self) -> Option<Result<SseEvent, HttpError>>;
  }
  ```
- On `StreamResponse`: `pub fn into_sse(self, max_event_bytes: usize) -> SseStream`.

- [ ] **Step 1: Wire `proptest` dev-dependency**

Add `proptest.workspace = true` to `[dev-dependencies]` in `backend/crates/http/Cargo.toml`.

- [ ] **Step 2: Write failing unit, property, and live stream tests in `backend/crates/http/src/sse.rs`**

| Test | Asserts |
| --- | --- |
| `parses_openai_and_anthropic_style_events` | Parses `data: {...}\n\n`, `data: [DONE]\n\n`, `event: content_block_delta\ndata: {...}\n\n`, multiline `data:` joined with `\n`, empty `data:\n\n` dispatching `data: ""`, single leading space stripped (`data:  two` -> `" two"`), field without colon (`data\n\n` -> `""`), unknown fields ignored, and `: keep-alive\n\n` comments ignored without dispatching |
| `handles_bom_line_endings_id_and_retry` | Leading UTF-8 BOM `\xEF\xBB\xBF` stripped only at stream start; `\n`, `\r\n`, and bare `\r` all delimit lines; `id:` sets `event.id` and `last_event_id()`, `id:` containing `\0` is ignored, empty `id:` clears `last_event_id`; `retry: 3000` parses `Some(3000)` while `retry: -1` / `retry: abc` yield `None`; incomplete event at `finish()` is discarded |
| `split_crlf_and_multibyte_utf8_match_unsplit` | Feeding a stream containing `\r\n`, emoji (`🦀`), and CJK split at every possible 1-byte and 2-byte boundary produces the exact same events as feeding it in one slice |
| `oversized_event_and_oversized_comment_are_rejected` | Accumulating `data:` across multiple lines past `max_event_bytes` returns `Err(SseError::EventTooLarge { limit })`; a single comment line `:aaaa...` exceeding `max_event_bytes` without `\n` fails with `EventTooLarge`; many small comments whose total stream length exceeds `max_event_bytes` succeed because each comment line resets the line buffer |
| `events_before_an_oversized_one_are_delivered` | One slice holding a valid event and then an oversized one leaves the valid event in the queue and returns `EventTooLarge`, exactly as feeding it byte by byte does; `SseStream` yields the event, then the error, then `None` |
| `prop_arbitrary_splits_and_bytes_never_panic` | `proptest!`: (a) arbitrary raw byte buffers sliced at arbitrary split points never panic, and after every successful `push` the parser holds at most `max_event_bytes`; (b) any byte stream, valid or not, fed in random chunk partitions produces the same events and the same result as single-shot parsing |
| `debug_output_holds_no_event_data` | `SENTINEL_*` text in a completed event's `data` and `id`, and in the unfinished line and event of an `SseParser`, does not appear in `{:?}` of either type: `data` is an answer of a model |
| `sse_stream_enforces_event_cap_and_idle_timeout` | Over a raw TCP server: receives streamed SSE events in order, maps an oversized event to `HttpError::SseEventTooLarge` (`ErrorClass::Permanent`, redacted URL), and returns `HttpError::Timeout` when the server stalls between events |

- [ ] **Step 3: Run tests to verify they fail**

Run in `backend/`: `cargo test -p axon-http sse`.
Expected: FAIL.

- [ ] **Step 4: Implement `backend/crates/http/src/sse.rs` and wire `into_sse` in `stream.rs` and `lib.rs`**

Implementation notes:
- Keep `line: Vec<u8>`, `pending_cr: bool`, `bom_checked: bool`, `bom_buf: [u8; 3]`, `bom_len: usize` (so a BOM split across 1-byte chunks `\xEF`, `\xBB`, `\xBF` is still stripped cleanly!).
- When scanning each byte:
  - If `pending_cr` is true and byte is `b'\n'`, clear `pending_cr` and continue (consumes the `\n` of a split `\r\n`). Otherwise clear `pending_cr` before handling the byte.
  - On `b'\r'`: set `pending_cr = true` and process the completed `line` buffer.
  - On `b'\n'`: process the completed `line` buffer.
  - Otherwise: push byte to `line`; if `self.buffered_bytes() > self.max_event_bytes`, return `Err(SseError::EventTooLarge { limit: self.max_event_bytes })` immediately.
- `buffered_bytes()` equals `self.line.len() + self.event_bytes` where `event_bytes` tracks accumulated `data` + `event` + `id` bytes of the in-progress event and resets to `0` on dispatch. Check the cap again after each completed line, because lossy decoding can turn one invalid byte into three (and comment lines never add to `event_bytes`, only `line.len()`, which clears at EOL).
- Decode completed lines with `String::from_utf8_lossy(&line)` per WHATWG SSE.
- In `SseStream::next_event`: pop from the queue first. When it is empty, return a stored `failed` error once and set `done = true`. Only then pull `self.body.next_chunk().await` and `push` it. On `Err(SseError::EventTooLarge { limit })`, store `HttpError::SseEventTooLarge { url: self.body.url().clone(), limit }` in `failed` and loop, so events of the same chunk come out first; never push again after it. On `None`, call `self.parser.finish()` and return `None`. An error of the body ends the stream the same way.

- [ ] **Step 5: Run tests and lint**

```bash
(cd backend && cargo test -p axon-http)
(cd backend && bash ../scripts/ci/clippy.sh)
```
Expected: all unit, property, and integration tests PASS; clippy clean.

- [ ] **Step 6: Commit**

```bash
git add backend/Cargo.lock backend/crates/http/
git commit -m "feat(http): add bounded WHATWG SSE parser and SseStream"
```

---

### Task 3: Per-host rate limiter in `axon-http`

**Files:**
- Create: `backend/crates/http/src/rate_limit.rs`
- Modify: `backend/crates/http/Cargo.toml`, `backend/crates/http/src/options.rs`, `backend/crates/http/src/client.rs`, `backend/crates/http/src/lib.rs`, `backend/crates/config/src/settings.rs`, `backend/crates/http/src/tls_tests.rs`

**Interfaces:**
- Consumes: `governor::RateLimiter`, `governor::Quota`, `governor::clock::{Clock, DefaultClock}`, `Url`.
- Produces (re-exported at `axon_http` root):
  ```rust
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub struct HostRateLimit {
      pub quota: NonZeroU32,
      pub period: Duration,
      pub burst: NonZeroU32,
  }
  impl HostRateLimit {
      pub const fn per_second(rate: NonZeroU32, burst: NonZeroU32) -> Self;
      pub const fn per_minute(rate: NonZeroU32, burst: NonZeroU32) -> Self;
  }
  ```
- Produces inside the crate:
  ```rust
  /// Waiting for a slot would pass the deadline of the call.
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub(crate) struct SlotTimeout;

  #[derive(Clone, Debug)]
  pub(crate) struct HostRateLimiter { /* Arc<governor::RateLimiter<String, DefaultKeyedStateStore<String>, DefaultClock>> + prune counter */ }
  impl HostRateLimiter {
      pub(crate) fn new(limit: HostRateLimit) -> Result<Self, BuildError>;
      /// Waits for a slot for the host of `url`, or fails at once when the wait would pass `deadline`.
      pub(crate) async fn acquire(&self, url: &Url, deadline: Option<Instant>) -> Result<(), SlotTimeout>;
  }
  ```
- On `HttpOptions`: `pub host_rate_limit: Option<HostRateLimit>` (default `None` in `HttpOptions::new`) and `pub const fn with_host_rate_limit(mut self, limit: HostRateLimit) -> Self`.
- On `BuildError`: `InvalidRateLimit` when `period` is zero or `period / quota` rounds to zero nanoseconds.

- [ ] **Step 1: Wire `governor` in `backend/crates/http/Cargo.toml`**

Add `governor.workspace = true` to `[dependencies]`.

- [ ] **Step 2: Write failing tests in `backend/crates/http/src/rate_limit.rs`**

| Test | Asserts |
| --- | --- |
| `invalid_zero_period_or_sub_nanosecond_interval_is_rejected` | `HostRateLimit { quota: 1, period: Duration::ZERO, burst: 1 }` and `period = Duration::from_nanos(1), quota = 2` fail with `BuildError::InvalidRateLimit` |
| `burst_refill_and_host_isolation_with_fake_clock` | Using an internal generic `HostRateLimiterWithClock<C>` + `governor::clock::FakeRelativeClock`: burst of 2 for `api.example` passes twice, 3rd returns `Err(wait)` with exact wait; `other.example` still succeeds immediately; `https://API.EXAMPLE/` shares a bucket with `https://api.example/`, because `Url` lowercases the host; advancing clock by `wait` allows the next call |
| `acquire_fails_at_once_when_the_wait_passes_the_deadline` | When the burst is exhausted and the wait exceeds `deadline`, `acquire` returns `Err(SlotTimeout)` immediately instead of sleeping, and takes no slot; with a later deadline it waits and succeeds |
| `http_client_applies_per_host_rate_limit` | An `HttpClient` configured with `with_host_rate_limit` (burst 1, 1 per 200ms) delays the 2nd request to the same wiremock host by ~200ms. A `send_with_timeouts` whose `first_byte` is shorter than the wait, and a `send` whose request timeout is shorter than it, both return `HttpError::Timeout`, and the server never sees that request |

- [ ] **Step 3: Run tests to verify they fail**

Run in `backend/`: `cargo test -p axon-http rate_limit`.
Expected: FAIL.

- [ ] **Step 4: Implement `backend/crates/http/src/rate_limit.rs` and wire into `HttpOptions` and `HttpClient`**

- Build `governor::Quota::with_period(replenish)` where `replenish = limit.period / limit.quota.get()` (returning `BuildError::InvalidRateLimit` if `replenish.is_zero()`), then `.allow_burst(limit.burst)`.
- Key by `url.host_str()`, which `Url` has already lowercased for `http` and `https`.
- Prune with governor's `retain_recent()` every 256 calls (an `AtomicUsize` counter), so stale hosts do not accumulate.
- In `HttpClient`: store `rate_limiter: Option<HostRateLimiter>` and give `execute` a `deadline: Option<Instant>` argument. `execute` acquires the slot before each attempt and maps `SlotTimeout` to `HttpError::Timeout { url, source: None }`. `send` and `send_with_retry` pass `now + request.timeout()` for each attempt and shorten the request's timeout by the time spent waiting, so the slot wait and the call share one limit. `send_with_timeouts` passes the earlier of its first-chunk and total deadlines.
- Update the two `HttpOptions` struct literals in `backend/crates/config/src/settings.rs` and `backend/crates/http/src/tls_tests.rs` to set `host_rate_limit: None`.

- [ ] **Step 5: Run tests and lint**

```bash
(cd backend && cargo test -p axon-http -p axon-config)
(cd backend && bash ../scripts/ci/clippy.sh)
```
Expected: all tests PASS; clippy clean.

- [ ] **Step 6: Commit**

```bash
git add backend/Cargo.lock backend/crates/http/ backend/crates/config/src/settings.rs
git commit -m "feat(http): add per-host outbound rate limiter"
```

---

### Task 4: Outbound address rule (SSRF guard) in `axon-http`

**Files:**
- Create: `backend/crates/http/src/address.rs`
- Modify: `backend/crates/http/Cargo.toml`, `backend/crates/http/src/error.rs`, `backend/crates/http/src/options.rs`, `backend/crates/http/src/client.rs`, `backend/crates/http/src/lib.rs`, `backend/crates/config/src/settings.rs`, `backend/crates/http/src/tls_tests.rs`

**Interfaces:**
- Consumes: `ipnet::IpNet`, `reqwest::dns::{Addrs, Name, Resolve, Resolving}`, `tokio::net::lookup_host`, `url::Host`, `Url`.
- Produces (re-exported at `axon_http` root):
  ```rust
  #[derive(Clone, Debug, PartialEq, Eq)]
  pub enum AllowedHost {
      Hostname { host: String, port: Option<u16> },
      Ip { ip: IpAddr, port: Option<u16> },
      Cidr(IpNet),
  }
  impl FromStr for AllowedHost { type Err = ParseAllowedHostError; }

  #[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
  pub struct ParseAllowedHostError { /* fixed-text reason; never echoes secrets */ }

  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub enum AddressRefusal {
      SchemeNotAllowed,
      CredentialsNotAllowed,
      QueryNotAllowed,
      FragmentNotAllowed,
      MissingHost,
      PortNotAllowed,
      NonPublicIp,
      NoAddresses,
  }

  #[derive(Clone, Debug, Default, PartialEq, Eq)]
  pub struct AddressPolicy { /* allowed: Vec<AllowedHost>; the default, an empty list, is the strictest */ }
  impl AddressPolicy {
      pub fn new(allowed: Vec<AllowedHost>) -> Self;
      /// The rule for a URL a user sets: `check_request_url`, and no query.
      pub fn check_base_url(&self, url: &Url) -> Result<(), AddressRefusal>;
      /// The rule `HttpClient` applies before it sends.
      pub fn check_request_url(&self, url: &Url) -> Result<(), AddressRefusal>;
  }

  pub fn is_public_ip(ip: IpAddr) -> bool;
  ```
- On `HttpError`: `AddressRefused { url: RedactedUrl, reason: AddressRefusal }` (classed `ErrorClass::Permanent`).
- On `HttpOptions`:
  - `pub address_policy: Option<AddressPolicy>` (default `None` in `HttpOptions::new`).
  - `pub fn with_address_policy(mut self, policy: AddressPolicy) -> Self` (sets `address_policy = Some(policy)` and `system_proxy = false`).
  - `pub const fn with_system_proxy(mut self, enabled: bool) -> Self`.

- [ ] **Step 1: Wire `ipnet`, `url`, and `tokio/net` in `backend/crates/http/Cargo.toml`**

Add `ipnet.workspace = true` and `url.workspace = true`, and update `tokio = { workspace = true, features = ["net", "time"] }`.

- [ ] **Step 2: Write failing unit and integration tests in `backend/crates/http/src/address.rs`**

| Test | Asserts |
| --- | --- |
| `refuses_every_non_public_ipv4_range_and_accepts_public` | `is_public_ip` returns `false` for `0.0.0.0`, `0.1.2.3`, `10.0.0.1`, `100.64.0.1`, `100.127.255.254`, `127.0.0.1`, `169.254.169.254`, `172.16.0.1`, `172.31.255.254`, `192.0.0.1`, `192.0.2.1`, `192.88.99.1`, `192.168.1.1`, `198.18.0.1`, `198.51.100.1`, `203.0.113.1`, `224.0.0.1`, `240.0.0.1`, `255.255.255.255`; returns `true` for `1.1.1.1`, `8.8.8.8`, `93.184.216.34`, `100.128.0.1`, `172.32.0.1` |
| `refuses_every_non_public_ipv6_range_and_accepts_public` | `is_public_ip` returns `false` for `::`, `::1`, `100::1`, `2001::1`, `2001:db8::1`, `3fff::1`, `3fff:fff::1`, `2002:0101:0101::1`, `64:ff9b::1.1.1.1`, `64:ff9b:1::1`, `fc00::1`, `fd12:3456::1`, `fe80::1`, `fec0::1`, `ff02::1`; returns `true` for `2606:2800:220:1:248:1893:25c8:1946` |
| `refuses_ipv4_embedded_in_ipv6` | `is_public_ip` returns `false` for `::ffff:127.0.0.1`, `::ffff:10.0.0.1`, `::ffff:169.254.169.254`, `::ffff:100.64.0.1`, `::127.0.0.1`, `::10.0.0.1`, `64:ff9b::127.0.0.1`, `2002:7f00:0001::` |
| `parses_and_validates_allowed_host_entries` | Accepts `model.lan`, `MODEL.LAN:11434` (stored lowercase), `my_model:8000`, `bücher.lan` (stored as punycode), `127.1` (stored as `127.0.0.1`), `192.168.1.5`, `192.168.1.5:8080`, `::1`, `[::1]:8080`, `10.0.0.0/8`, `fd00::/8`; rejects `10.0.0.0/8:8080`, `[fd00::/8]:8080`, `model.lan:0`, `model.lan:99999`, `model.lan:+80`, `model.lan:`, `http://model.lan`, `model.lan/v1`, `u@model.lan`, `*.lan`, `""`, whitespace |
| `rejects_scheme_credentials_query_and_fragment` | `AddressPolicy::default()` rejects `http://1.1.1.1/`, `ftp://1.1.1.1/`, `https://u:p@1.1.1.1/`, `https://u@1.1.1.1/`, and `https://1.1.1.1/#frag` with the matching `AddressRefusal` in both checks; `https://1.1.1.1/?key=SENTINEL` fails `check_base_url` with `QueryNotAllowed` and passes `check_request_url`; `HttpError::AddressRefused` redacts `u:p` and `key=SENTINEL` |
| `http_is_allowed_only_when_written_host_is_permitted` | With `allowed = [10.0.0.0/8]` (or `[10.0.0.5]`): `http://10.0.0.5/` passes pre-send, `http://internal.example/` (resolving to `10.0.0.5`) fails pre-send with `SchemeNotAllowed`, while `https://internal.example/` passes both pre-send and connect-time lookup; with `allowed = [internal.example]`, `http://internal.example/` succeeds |
| `ip_with_port_matches_written_host_only` | With `allowed = [127.0.0.1:<port>]`: `http://127.0.0.1:<port>/` connects to mock server and succeeds; `https://127.0.0.1:<other>/` fails pre-send (`NonPublicIp`); `https://alias.example:<port>/` resolving to `127.0.0.1` fails at connect time (`AddressRefused { reason: NonPublicIp }`, `ErrorClass::Permanent`) |
| `hostname_port_entry_refuses_every_other_port` | With `allowed = [model.lan:<port>]` and fake DNS `model.lan -> 127.0.0.1`: `http://model.lan:<port>/` connects and returns 200; `http://model.lan:<other>/` and `https://model.lan:<other>/` fail before sending with `PortNotAllowed`, and the fake DNS records no lookup for them. With both `model.lan:<port>` and `model.lan:<other>` listed, both ports pass; with `model.lan` listed as well, every port passes |
| `a_public_host_listed_with_a_port_is_refused_on_others` | With `allowed = [api.example:8443]`, `https://api.example/` fails with `PortNotAllowed`, and passes once `api.example:443` is listed too (the accepted trade-off) |
| `a_trailing_dot_does_not_match_an_entry` | With `allowed = [model.lan:<port>]` and fake DNS sending both spellings to `127.0.0.1`, `https://model.lan.:<other>/` fails at connect time with `NonPublicIp` |
| `a_private_proxy_name_needs_an_entry` | A client with `system_proxy` on and the test proxy `http://proxy.lan:<port>` (a wiremock server at `127.0.0.1`), requesting `http://origin.example/` with `allowed = [origin.example]`, fails with `NonPublicIp`; with `proxy.lan:<port>` listed too, the call returns 200 through the proxy |
| `a_proxy_set_by_ip_address_needs_no_entry` | The same client with the test proxy `http://127.0.0.1:<port>` and `allowed = [origin.example]` returns 200 through the proxy, and the fake DNS records no lookup. `https://127.0.0.1:<port>/`, the address of the proxy as a user URL, fails before sending with `NonPublicIp` |
| `mixed_public_and_private_dns_is_refused` | Fake DNS returns `[93.184.216.34, 127.0.0.1]` for `dual.example`; `HttpClient` fails with `AddressRefused { reason: NonPublicIp }` (`ErrorClass::Permanent`) |
| `dns_rebinding_is_refused_on_reconnect` | First, `PolicyResolver::resolve` with a scripted `Lookup` returning `[93.184.216.34]` on call 1 and `[127.0.0.1]` on call 2 returns `Ok` then `Err(NonPublicIp)`. Second, using a local `tokio-rustls` test server (with `rcgen` cert for `rebind.example` in `extra_ca_files` and `Connection: close`) and `HttpClient::new_with_lookup` with `allowed = [127.0.0.1]`: call 1 to `https://rebind.example:<port>/` resolves to `[127.0.0.1]` and returns 200; the scripted `Lookup` then switches to `[10.0.0.99]` and call 2 fails with `HttpError::AddressRefused { reason: NonPublicIp }` |
| `redirects_stay_on_same_origin_and_never_reach_loopback` | An allowed server at `http://127.0.0.1:<port>/redir` redirecting to `http://127.0.0.1:<other>/secret` stops at the 302 and never hits `<other>`, while a same-origin redirect to `/target` succeeds |
| `address_policy_disables_system_proxy_by_default` | `HttpOptions::new(...).with_address_policy(...)` sets `system_proxy = false`; chaining `.with_system_proxy(true)` re-enables it |

- [ ] **Step 3: Run tests to verify they fail**

Run in `backend/`: `cargo test -p axon-http address`.
Expected: FAIL.

- [ ] **Step 4: Implement `backend/crates/http/src/address.rs` and wire into `error.rs`, `options.rs`, `client.rs`, `lib.rs`**

Implementation notes:
- `canonical_ip(ip: IpAddr) -> IpAddr`: converts `IpAddr::V6(v6)` with `v6.to_ipv4_mapped()` into `IpAddr::V4(v4)`.
- `is_public_ip(ip: IpAddr) -> bool`: canonicalize first, then check:
  - IPv4: reject `0.0.0.0/8`, `10.0.0.0/8`, `100.64.0.0/10`, `127.0.0.0/8`, `169.254.0.0/16`, `172.16.0.0/12`, `192.0.0.0/24`, `192.0.2.0/24`, `192.88.99.0/24`, `192.168.0.0/16`, `198.18.0.0/15`, `198.51.100.0/24`, `203.0.113.0/24`, `224.0.0.0/4`, `240.0.0.0/4` (covers broadcast).
  - IPv6: must be inside Global Unicast `2000::/3` (`segments[0] & 0xe000 == 0x2000`) AND not in `2001::/23` (`segments[0] == 0x2001 && segments[1] < 0x0200`), `2001:db8::/32`, `2002::/16`, or `3fff::/20` (documentation, `segments[0] == 0x3fff && segments[1] < 0x1000`). (Everything outside `2000::/3` — `::/96`, `64:ff9b::/96`, `64:ff9b:1::/48`, `100::/64`, `fc00::/7`, `fe80::/10`, `fec0::/10`, `ff00::/8` — is automatically excluded.)
- `AllowedHost::from_str` never trims. It uses `url::Host::parse`, the parser behind `Url`, so an entry and a URL normalize the same way (case, punycode, `127.1`). Parse order:
  1. Contains `*` or whitespace -> error (`Host::parse` would accept `*.lan`).
  2. Contains `/` -> parse as `IpNet`; anything else (a scheme, a path, a CIDR with a port) is an error.
  3. Parses directly as `IpAddr` -> `Ip { ip: canonical_ip(ip), port: None }`. This covers `::1` without brackets.
  4. Split off a port: after `]` for a bracketed address, else at the single `:`. The port must be ASCII digits only (`u16::from_str` alone accepts `+80`) and not `0`. A bracketed address without a port is an error.
  5. `Host::parse` the rest: `Ipv4` and `Ipv6` -> `Ip` with the canonical address, `Domain(name)` -> `Hostname { host: name, port }`.
- `AddressPolicy::check_request_url(&self, url: &Url)`, in this order:
  - Reject userinfo (`!url.username().is_empty() || url.password().is_some()`) and a fragment (`url.fragment().is_some()`).
  - Determine the written host (`url.host()`) and effective port (`url.port_or_known_default()`).
  - The written host is **permitted** when an entry matches it:
    - `Host::Domain(name)` -> `Hostname { host, port }` with `name == host` (both are normalized) and `port.is_none_or(|p| Some(p) == effective_port)`.
    - `Host::Ipv4(v4)` / `Host::Ipv6(v6)` -> canonicalize, then `Ip { ip, port }` (with the port check) or `Cidr(net)` (`net.contains(&ip)`).
  - A `Domain` that is not permitted but appears in some `Hostname` entry -> `PortNotAllowed`. This is what makes the single resolver safe, so it runs before the scheme check and for every scheme.
  - Scheme: `https` is allowed; `http` only when the written host is permitted; anything else -> `SchemeNotAllowed`.
  - A written IP address must be public or permitted, else `NonPublicIp`.
- `check_base_url` refuses `url.query().is_some()` with `QueryNotAllowed` and then runs `check_request_url`.
- `PolicyResolver` wraps `Arc<dyn Lookup>` and the `AddressPolicy`. It resolves with `lookup.lookup(name.as_str()).await`. An empty answer -> `AddressRefusedError(NoAddresses)`. A name in any `Hostname` entry returns all its addresses: the pre-send check has already limited its port. Otherwise EVERY address must satisfy `is_public_ip(ip) || policy.allows_resolved_ip(ip)` (where `allows_resolved_ip` checks ONLY `Ip { port: None }` and `Cidr`), else `AddressRefusedError(NonPublicIp)`. State in its doc comment that it relies on `check_request_url` having run, and on redirects staying on the same origin.
- In `HttpError::transport`: before the timeout and connect checks, walk `causes(&source)` for `AddressRefusedError` and return `HttpError::AddressRefused { url, reason }`.
- In `HttpClient`: add `address_policy: Option<Arc<AddressPolicy>>`; with a policy, set `dns_resolver(PolicyResolver)` on the one client and run `check_request_url` in `execute`, the one place every request passes, before the rate limiter. Without a policy nothing changes for existing callers. Add `#[cfg(test)] pub(crate) fn new_with_lookup(options: &HttpOptions, lookup: Arc<dyn Lookup>, proxy: Option<reqwest::Proxy>) -> Result<Self, BuildError>`, sharing one private builder with `new`, at the end of the file, because `constructor_guard` stops reading a file at its first `#[cfg(test)]`. Tests then run the real `HttpClient` with fake DNS and a test proxy (setting `HTTP_PROXY` in a test needs `unsafe` in edition 2024).
- Update the two `HttpOptions` struct literals in `backend/crates/config/src/settings.rs` and `backend/crates/http/src/tls_tests.rs` to set `address_policy: None`.

- [ ] **Step 5: Run tests and lint**

```bash
(cd backend && cargo test -p axon-http -p axon-config)
(cd backend && cargo test -p axon-core --test constructor_guard)
(cd backend && bash ../scripts/ci/clippy.sh)
```
Expected: all tests PASS; clippy clean.

- [ ] **Step 6: Commit**

```bash
git add backend/Cargo.lock backend/crates/http/ backend/crates/config/src/settings.rs
git commit -m "feat(http): add outbound SSRF address policy and DNS resolver guard"
```

---

### Task 5: Normalized request types and redacting content types in `axon-core`

**Files:**
- Create: `backend/crates/core/src/gateway/mod.rs`, `backend/crates/core/src/gateway/content.rs`, `backend/crates/core/src/gateway/request.rs`, `backend/crates/core/tests/gateway_request.rs`
- Modify: `backend/crates/core/src/lib.rs`

**Interfaces:**
- Consumes: `serde`, `serde_json`, `thiserror` (no new dependencies in `axon-core`).
- Produces (`pub mod gateway;` in `axon-core`). Every type derives `Clone, Debug, PartialEq`, and `Eq` where its fields allow it.
  - `gateway/mod.rs`: `WireFormat`: `OpenAiChat`, `OpenAiResponses`, `AnthropicMessages`.
  - `gateway/content.rs`:
    ```rust
    /// Text that must not reach a log: `Debug` prints only its length in bytes. It has no `Display`.
    #[derive(Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
    #[serde(transparent)]
    pub struct Content(String);
    impl Content {
        pub fn new(text: impl Into<String>) -> Self;
        pub fn as_str(&self) -> &str;
        pub fn len(&self) -> usize;
        pub fn is_empty(&self) -> bool;
        pub fn push_str(&mut self, text: &str);
        pub fn into_string(self) -> String;
    }

    /// A JSON value that must not reach a log: `Debug` prints only its kind.
    #[derive(Clone, PartialEq, Deserialize, Serialize)]
    #[serde(transparent)]
    pub struct JsonContent(serde_json::Value);
    impl JsonContent {
        pub const fn new(value: serde_json::Value) -> Self;
        pub const fn as_value(&self) -> &serde_json::Value;
        pub fn into_value(self) -> serde_json::Value;
    }
    ```
  - `gateway/request.rs`:
    - `GatewayRequest { model: String, instructions: Vec<Instruction>, messages: Vec<Message>, tools: Vec<ToolDefinition>, tool_choice: ToolChoice, parallel_tool_calls: Option<bool>, response_format: ResponseFormat, sampling: SamplingSettings, max_output_tokens: Option<u32>, reasoning: Option<ReasoningSettings>, stream: bool, include_usage: bool, source_format: Option<WireFormat>, extra_fields: BTreeMap<String, JsonContent> }`
    - `Instruction { text: Content, cache_control: Option<CacheControl> }`
    - `MessageRole`: `System`, `User`, `Assistant`, `Tool`
    - `Message { role: MessageRole, parts: Vec<ContentPart> }`
    - `ContentPart`: `Text { text: Content, cache_control: Option<CacheControl>, opaque: Option<OpaqueState> }`, `Image { source: MediaSource, detail: Option<ImageDetail>, cache_control: Option<CacheControl>, opaque: Option<OpaqueState> }`, `Document { source: MediaSource, filename: Option<Content>, cache_control: Option<CacheControl>, opaque: Option<OpaqueState> }`, `ToolCall(ToolCallPart)`, `ToolResult(ToolResultPart)`, `Reasoning(ReasoningPart)`
    - `MediaSource`: `Base64 { media_type: String, data: Content }`, `Url { url: Content }`
    - `ImageDetail`: `Auto`, `Low`, `High`
    - `ToolCallKind`: `Function { arguments: Content }`, `Freeform { input: Content }`
    - `ToolCallPart { id: String, name: String, namespace: Option<String>, kind: ToolCallKind, cache_control: Option<CacheControl>, opaque: Option<OpaqueState> }`
    - `ToolResultContent`: `Text { text: Content }`, `Image { source: MediaSource, detail: Option<ImageDetail> }`, `Document { source: MediaSource, filename: Option<Content> }`
    - `ToolResultPart { tool_call_id: String, name: Option<String>, content: Vec<ToolResultContent>, is_error: bool, cache_control: Option<CacheControl>, opaque: Option<OpaqueState> }`
    - `ReasoningPart { text: Option<Content>, redacted: bool, cache_control: Option<CacheControl>, opaque: Option<OpaqueState> }`
    - `CacheControl { ttl: Option<CacheTtl> }`, `CacheTtl`: `FiveMinutes`, `OneHour`
    - `OpaqueState { provider: String, value: Content }` with `new(...)`, `for_provider(&self, provider: &str) -> Option<&str>`, `encode_envelope(&self) -> String` (`axon:v1:<provider>:<value>`), `decode_envelope(raw: &str) -> Option<Self>`
    - `ToolDefinition`: `Function(FunctionTool)`, `Freeform(FreeformTool)`, `Hosted(HostedTool)`
    - `FunctionTool { name: String, namespace: Option<String>, description: Option<Content>, parameters: JsonContent, strict: Option<bool>, deferred: bool, cache_control: Option<CacheControl> }`
    - `FreeformTool { name: String, namespace: Option<String>, description: Option<Content>, format: Option<FreeformFormat>, deferred: bool, cache_control: Option<CacheControl> }`
    - `FreeformFormat { syntax: String, definition: Content }`
    - `HostedTool { name: String, config: JsonContent, cache_control: Option<CacheControl> }`
    - `ToolChoice`: `Auto`, `None`, `Required`, `Specific { name: String, namespace: Option<String> }`
    - `ResponseFormat`: `Text`, `JsonObject`, `JsonSchema { name: String, description: Option<Content>, schema: JsonContent, strict: Option<bool> }`
    - `SamplingSettings { temperature: Option<f64>, top_p: Option<f64>, top_k: Option<u32>, frequency_penalty: Option<f64>, presence_penalty: Option<f64>, stop: Vec<Content>, seed: Option<i64> }`. `f64`, because an `f32` would send `0.7` on as `0.699999988079071`.
    - `ReasoningEffort`: `None`, `Minimal`, `Low`, `Medium`, `High`, `XHigh`, `Max`. OpenAI and Anthropic both have `xhigh` and `max`; a provider crate maps what its model lacks.
    - `ReasoningSettings { effort: Option<ReasoningEffort>, budget_tokens: Option<u32>, required: bool }`
  - **Serialization:** `Message` and everything inside it (`MessageRole`, `ContentPart`, `MediaSource`, `ImageDetail`, the tool call, tool result and reasoning types, `CacheControl`, `CacheTtl`, `OpaqueState`) derive `Serialize` and `Deserialize`, because G9 stores messages in this form. Enums with fields are tagged with `type`, and all names are `snake_case`. `ToolResultContent::Text` is a struct variant because serde cannot put a tag into a plain string. The request itself, tool definitions and settings do not derive them: the front doors and providers map those by hand to each wire format.

- [ ] **Step 1: Write failing tests in `backend/crates/core/tests/gateway_request.rs`**

| Test | Asserts |
| --- | --- |
| `content_types_print_no_content` | `format!("{:?}")` of `Content` shows the byte length and of `JsonContent` the JSON kind, neither shows the value; both serialize as the plain string or JSON value |
| `opaque_state_round_trips_envelope_and_isolates_by_provider` | `encode_envelope` produces `axon:v1:gemini:<sig>`, `decode_envelope` recovers it (including payloads containing colons), `for_provider("gemini")` returns `Some`, `for_provider("anthropic")` returns `None`, non-envelope strings and empty provider ids decode to `None` |
| `messages_round_trip_through_json` | One message with every part kind, every media source, a cache marker and an opaque value serializes to `snake_case` JSON and reads back equal |
| `debug_output_redacts_all_request_content` | Places distinct `SENTINEL_*` markers in instructions, user/assistant text, image base64 & URL, document base64 & filename, function arguments, freeform input, tool result text/image/document, reasoning text, opaque value, tool descriptions, function parameters, freeform definition, hosted tool config, response schema and its description, stop sequences, and `extra_fields` values; none appears in `format!("{request:?}")`, while the model, roles, tool names and ids do |

Create minimal stub files in `backend/crates/core/src/gateway/` and export `pub mod gateway;` in `lib.rs`.

- [ ] **Step 2: Run tests to verify they fail**

Run in `backend/`: `cargo test -p axon-core --test gateway_request`.
Expected: FAIL.

- [ ] **Step 3: Implement `backend/crates/core/src/gateway/{mod,content,request}.rs`**

Implementation notes:
- `Content` and `JsonContent` are the only types with a handwritten `Debug`. Neither implements `Display` or `Deref<Target = str>`, so taking the text out is always a visible `as_str()`.
- `OpaqueState::encode_envelope`: format `axon:v1:{provider}:{value}`. `decode_envelope` splits the provider at the first `:` after the prefix and returns `None` for an empty provider.
- A field added later that can hold content must use `Content` or `JsonContent`. Say so in the module documentation.

- [ ] **Step 4: Run tests and lint**

```bash
(cd backend && cargo test -p axon-core)
(cd backend && bash ../scripts/ci/clippy.sh)
```
Expected: all `axon-core` unit tests, `wire`, `constructor_guard`, and `gateway_request` tests PASS; clippy clean.

- [ ] **Step 5: Commit**

```bash
git add backend/crates/core/
git commit -m "feat(core): add the normalized gateway request types"
```

---

### Task 6: Stream events and the bounded collector in `axon-core`

**Files:**
- Create: `backend/crates/core/src/gateway/stream.rs`, `backend/crates/core/tests/gateway_stream.rs`
- Modify: `backend/crates/core/src/gateway/mod.rs`

**Interfaces:**
- Consumes: `Content`, `ContentPart`, `ToolCallPart`, `ReasoningPart`, and `OpaqueState` of Task 5.
- Produces (`gateway/stream.rs`):
  - `ToolCallStartKind`: `Function`, `Freeform`
  - `FinishReason`: `Stop`, `Length`, `ToolCalls`, `ContentFilter`
  - `TokenUsage { input_tokens: u64, output_tokens: u64, cached_input_tokens: u64, cache_creation_input_tokens: u64, reasoning_tokens: Option<u64>, estimated: bool }` with `uncached_input_tokens(&self) -> u64`. `input_tokens` includes both the tokens read from a cache and those written to one.
  - `StreamEvent`: `Start { id: Option<String>, model: Option<String> }`, `TextDelta { text: Content, opaque: Option<OpaqueState> }`, `ReasoningDelta { text: Content, redacted: bool, opaque: Option<OpaqueState> }`, `ToolCallStart { index: u32, id: String, name: String, namespace: Option<String>, kind: ToolCallStartKind, opaque: Option<OpaqueState> }`, `ToolCallDelta { index: u32, arguments_delta: Content }`, `Usage(TokenUsage)`, `Finish { reason: FinishReason }`, `Error { code: String, message: Content }` with `is_content_start(&self) -> bool`. `code` is one of axon's own codes, never a provider's text.
  - `GatewayResponse { id: Option<String>, model: Option<String>, parts: Vec<ContentPart>, usage: Option<TokenUsage>, finish_reason: FinishReason }`
  - `CollectError`, whose `Display` never includes `message`:
    ```rust
    #[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
    pub enum CollectError {
        #[error("the stream ended with the error {code}")]
        StreamError { code: String, message: Content },
        #[error("the collected answer is larger than {limit} bytes")]
        TooLarge { limit: usize },
        #[error("arguments arrived for the tool call {index}, which never started")]
        UnknownToolCall { index: u32 },
        #[error("the stream ended before the answer was complete")]
        Incomplete,
    }
    ```
  - `StreamCollector`: `new(max_bytes: usize)`, `push(&mut self, event: StreamEvent) -> Result<(), CollectError>`, `finish(self) -> Result<GatewayResponse, CollectError>`

- [ ] **Step 1: Write failing tests in `backend/crates/core/tests/gateway_stream.rs`**

| Test | Asserts |
| --- | --- |
| `collector_assembles_text_reasoning_and_parallel_tool_calls` | `Start`, `ReasoningDelta` (text, then an empty one with an opaque signature), `TextDelta`, interleaved `ToolCallStart`/`ToolCallDelta` for indices 0 and 1 (one function, one freeform with namespace), `Finish`, and a `Usage` after it collect into the exact `GatewayResponse`, with the parts in order of their first event |
| `an_opaque_value_on_text_is_kept` | `TextDelta { text: "a" }`, then `TextDelta { text: "", opaque: Some(sig) }` give one text part `"a"` with `sig`; a text delta after that starts a new part; an empty delta with an opaque value and no open text part gives an empty text part that carries it |
| `late_tool_arguments_land_in_their_call` | `ToolCallStart` 0, a delta, a `TextDelta`, `ToolCallStart` 1, then another delta for 0: the call 0 has its full arguments and stays in first position |
| `unknown_index_and_missing_finish_are_errors` | A `ToolCallDelta` for an index that never started is `UnknownToolCall { index }`; `finish()` without a `Finish` event is `Incomplete` |
| `collector_enforces_byte_cap_and_surfaces_stream_error` | Exceeding `max_bytes` across text, reasoning, tool argument and opaque values returns `TooLarge { limit }`; pushing `StreamEvent::Error` returns `StreamError { .. }` |
| `content_start_is_the_first_text_reasoning_or_tool_call` | `is_content_start()` is true for `ToolCallStart`, a `TextDelta` with text, and a `ReasoningDelta` with text or an opaque value; false for `Start`, `Usage`, `Finish`, `Error`, `ToolCallDelta`, and an empty `TextDelta`, with or without an opaque value |
| `uncached_input_tokens_leaves_out_cache_reads_and_writes` | `input_tokens: 1000, cached_input_tokens: 700, cache_creation_input_tokens: 200` -> `100`; malformed counts whose sum is above the input saturate to `0` |
| `stream_and_collector_output_redacts_content` | `SENTINEL_*` markers in every `Content` field of `StreamEvent`, `GatewayResponse` and `CollectError` appear neither in `{:?}` nor, for `CollectError`, in `{}` |

Create a stub `stream.rs` so the tests compile and fail.

- [ ] **Step 2: Run tests to verify they fail**

Run in `backend/`: `cargo test -p axon-core --test gateway_stream`.
Expected: FAIL.

- [ ] **Step 3: Implement `backend/crates/core/src/gateway/stream.rs`**

Implementation notes:
- `StreamCollector` pushes a part into `parts` when its first event arrives, so order is the order of appearance and nothing is flushed later. A `BTreeMap<u32, usize>` maps a tool call index to its position in `parts`, and a `ToolCallDelta` appends there, whatever arrived in between. A second `ToolCallStart` with the same index starts a new part and takes over the index.
- A `TextDelta` extends the last part when that is an open text part, else it starts one. A `ReasoningDelta` does the same for an open reasoning part with the same `redacted`. A delta with an opaque value sets it on the part and closes the part, because the value signs exactly that part.
- Track the bytes of every appended string, opaque values and their provider, ids and names included, plus `PART_OVERHEAD_BYTES` for each part, and fail with `CollectError::TooLarge { limit }` before allocating past `limit`.
- The last `Usage` wins, and it may follow `Finish`: OpenAI-compatible services send it in a chunk of its own at the end.
- `uncached_input_tokens`: `input_tokens.saturating_sub(cached_input_tokens).saturating_sub(cache_creation_input_tokens)`. Anthropic's `input_tokens` leaves out both, so `/v1/messages` (G6) would count written tokens twice without the second subtraction.

- [ ] **Step 4: Run tests and lint**

```bash
(cd backend && cargo test -p axon-core)
(cd backend && bash ../scripts/ci/clippy.sh)
```
Expected: all PASS; clippy clean.

- [ ] **Step 5: Commit**

```bash
git add backend/crates/core/
git commit -m "feat(core): add gateway stream events and a bounded collector"
```

---

### Task 7: Capability types in `axon-core`

**Files:**
- Create: `backend/crates/core/src/gateway/capabilities.rs`, `backend/crates/core/tests/gateway_capabilities.rs`
- Modify: `backend/crates/core/src/gateway/mod.rs`

**Interfaces:**
- Consumes: the request types of Task 5.
- Produces (`gateway/capabilities.rs`):
  - `ModelCapabilities { vision: bool, documents: bool, tools: bool, json_schema: bool, reasoning: bool, context_window: Option<u32>, max_output_tokens: Option<u32> }`
  - `ProviderCapabilities { remote_media: bool, hosted_tools: BTreeSet<String>, freeform_tools: bool, tool_namespaces: bool, mid_conversation_instructions: bool, native_format: Option<WireFormat> }`
  - `RequiredCapabilities { vision: bool, documents: bool, tools: bool, json_schema: bool, reasoning: bool, remote_media: bool, hosted_tools: BTreeSet<String>, estimated_input_tokens: u64 }`
  - `MissingCapability`, deriving `Ord`, in this order: `HostedTool(String)`, `RemoteMedia`, `Vision`, `Documents`, `Tools`, `JsonSchema`, `Reasoning`, with `as_str(&self) -> &str`
  - `GatewayRequest::required_capabilities(&self) -> RequiredCapabilities`
  - `estimate_tokens(text: &str) -> u64`
  - `missing_capabilities(required: &RequiredCapabilities, model: Option<&ModelCapabilities>, provider: &ProviderCapabilities) -> BTreeSet<MissingCapability>`. Empty means nothing is missing. For a concrete model the 422 names the first; for an alias, G4 intersects the sets of the skipped steps.

- [ ] **Step 1: Write failing tests in `backend/crates/core/tests/gateway_capabilities.rs`**

| Test | Asserts |
| --- | --- |
| `required_capabilities_detects_all_parts_and_tool_results` | Detects `vision` and `documents` in both message parts and `ToolResultContent`; detects `remote_media` only for `MediaSource::Url` (not `Base64`); detects `tools` for function/freeform definitions and tool call/result history (not hosted-only tool definitions); detects `json_schema` only for `ResponseFormat::JsonSchema`; collects hosted tool names into `hosted_tools`; produces a non-zero `estimated_input_tokens` growing with content |
| `reasoning_tuning_alone_does_not_require_reasoning_capability` | `ReasoningSettings { effort: Some(High), budget_tokens: Some(4096), required: false }` gives `required.reasoning == false`; setting `required: true` gives `required.reasoning == true` |
| `unknown_model_still_checks_provider_capabilities` | With `model = None`: `vision`/`documents`/`tools`/`json_schema`/`reasoning` are never missing, while a remote image without `provider.remote_media` gives `RemoteMedia` (`as_str() == "remote_media"`), and a hosted `web_search` tool absent from `provider.hosted_tools` gives `HostedTool("web_search")` (`as_str() == "web_search"`) |
| `known_model_reports_exact_missing_capability_wire_names` | Each missing model flag returns the matching `MissingCapability` variant whose `as_str()` equals `"vision"`, `"documents"`, `"tools"`, `"json_schema"`, `"reasoning"` |
| `every_missing_capability_is_reported` | A request with a remote image and `web_search` against a provider with neither gives both; the intersection with the set of a second provider that lacks only `web_search` is exactly `HostedTool("web_search")` |

Create a stub `capabilities.rs` so the tests compile and fail.

- [ ] **Step 2: Run tests to verify they fail**

Run in `backend/`: `cargo test -p axon-core --test gateway_capabilities`.
Expected: FAIL.

- [ ] **Step 3: Implement `backend/crates/core/src/gateway/capabilities.rs`**

Implementation notes:
- `estimate_tokens(text: &str) -> u64`: `(text.len() as u64).div_ceil(4)`, with the conversion written so that clippy accepts it. For `GatewayRequest::required_capabilities`, sum `estimate_tokens` over instructions, message text/reasoning/tool arguments/tool result text, and serialized tool definitions, plus fixed allowances per image (256 tokens) and document (512 tokens). It never counts base64 data as text.
- `missing_capabilities` does not judge the context size. Contract 05 leaves it to the provider for a concrete model, and G4 compares `estimated_input_tokens` with `context_window` for an alias.

- [ ] **Step 4: Run tests and lint**

```bash
(cd backend && cargo test -p axon-core)
(cd backend && bash ../scripts/ci/clippy.sh)
```
Expected: all PASS; clippy clean.

- [ ] **Step 5: Commit**

```bash
git add backend/crates/core/
git commit -m "feat(core): add gateway capability types"
```

---

### Task 8: Mark F8 deferred done, update docs, sync the app lockfile, and run the G1 exit gate

**Files:**
- Rename & modify: `docs/plans/2026-12-20-f8-hardening-deferred.md` -> `docs/plans/2026-12-20-f8-hardening-deferred-done.md`
- Modify: `docs/contracts/02. Foundation.md`, `docs/contracts/05. Gateway and providers.md`, `docs/security.md`, `CONTEXT.md`, `app/rust/Cargo.lock`

**Interfaces:**
- Consumes: Tasks 1–7.
- Produces: an updated app lockfile, the resolved F8 deferred record, updated docs, and green workspace, bridge and docs checks.

- [ ] **Step 1: Resolve F8's deferred file and update docs**

- Run `git mv docs/plans/2026-12-20-f8-hardening-deferred.md docs/plans/2026-12-20-f8-hardening-deferred-done.md`.
- Append a `- **Resolved:**` line to `docs/plans/2026-12-20-f8-hardening-deferred-done.md` naming G1 Task 1 (`read_bytes_limit`, `read_text_limit`, `read_json_limit`, and `BodyStream`, keeping the 1 MiB default on `read_bytes`, `read_text`, and `read_json`).
- In `docs/contracts/05. Gateway and providers.md`:
  - Update the link under G1 from `../plans/2026-12-20-f8-hardening-deferred.md` to `../plans/2026-12-20-f8-hardening-deferred-done.md`.
  - Under "Addresses a user can set", add to the entry about ports that a hostname listed only with ports is refused on every other port, even when the host is public, and that a public `https` host needs no entry.
  - Next to `gateway.use_system_proxy`, add that the proxy is best set by IP address, which needs no entry; that a proxy whose name resolves to a private address must itself be listed in `gateway.allowed_private_hosts`, with its port; and that the proxy must refuse private destinations, because axon cannot check them behind it.
- In `docs/contracts/02. Foundation.md`, under `axon-http`, name `HttpClient::send_with_timeouts`, the `_limit` readers and `BodyStream` next to `send`, `read_bytes`, `read_text` and `read_json`, and link to Contract 05 for them.
- In `docs/security.md`:
  - Update the outbound HTTP body-limit bullet under `## Limits` to record the 1 MiB default for identity provider and `/api/v1` answers alongside per-call body limits, streamed bodies, and the per-SSE-event byte cap.
  - Add an `### Addresses set by users` subsection under `## Trust boundary` documenting the `axon-http` address rule: `https` only without userinfo, query, or fragment; non-public IPv4/IPv6 (including IPv4-in-IPv6) refused before sending and at connect time; same-origin redirects; `gateway.allowed_private_hosts` semantics (hostnames and `:port` entries match only the written URL, a hostname listed with ports is refused on all others, unported IPs and CIDRs also match resolved IPs, `http` allowed only when the written host is permitted); and the system proxy, off by default. Write it as the rule of `axon-http` that the provider clients of later phases use, since no client uses it yet.
  - In the same subsection, give operators this advice:
    - List only private hosts, and public hosts that speak plain `http`. A public `https` host needs no entry on any port. An entry with a port lets users reach that port alone; a bare hostname, an IP address without a port, or a CIDR lets them reach every port.
    - Leave the system proxy off unless the network requires it. When it does, set the proxy by IP address and do not list it. If it has only a hostname, list it with its port; users can then send requests to that port.
    - **Warning:** behind a proxy, axon cannot see the final address, so a hostname that resolves to a private address is not refused by axon. Configure the proxy itself to refuse loopback, private and link-local destinations, cloud metadata addresses included.
- In `CONTEXT.md`, under `## Gateway`, add **address rule**, **normalized model** (the request, stream and collected answer in `axon-core` that every front door and provider maps to and from), and **opaque state** (a provider's signed value that axon wraps with the provider's name, hands to the client, and returns only to that provider), each with its link to Contract 05.

- [ ] **Step 2: Sync `app/rust/Cargo.lock` and run the G1 verification gate**

Refresh the lockfile first: `(cd app/rust && cargo check --all-targets --all-features)`. Then run:
```bash
(cd backend && cargo fmt --check)
(cd backend && cargo deny check)
bash scripts/ci/clippy.sh
bash scripts/ci/testkit-free.sh
(cd backend && cargo check -p axon --no-default-features --features server)
(cd backend && cargo check -p axon --no-default-features --features cli)
(cd backend && cargo xtask openapi --check --rust-only)
(cd backend && cargo test -p axon-core -p axon-http -p axon-config)
(cd app/rust && cargo fmt --check)
(cd app/rust && cargo deny check)
bash scripts/ci/bridge-clippy.sh
(cd app/rust && cargo test --lib)
bash tests/scripts/run.sh test_docs.sh
```
`axon-client`, `axon-auth`, `axon-cli`, `axon-server` and the bridge also send through `axon-http`, and Task 1 moves its default timeout, so their tests are required too. They need the development database:
```bash
./db.sh test -p axon-client -p axon-auth -p axon-cli
./db.sh test -p axon-server
./db.sh test --manifest-path ../app/rust/Cargo.toml --features testkit --test bridge
```
If the database is not running, ask the user to start it, and do not report G1 as done without these runs. A full workspace run is not needed: the other crates do not use what G1 changes.

Expected: every command exits `0`, zero clippy warnings, zero `cargo deny` issues, `app/rust/Cargo.lock` is up to date (check `git status`), and `test_docs.sh` passes with zero broken links.

- [ ] **Step 3: Commit**

```bash
git add docs/plans/2026-12-20-f8-hardening-deferred-done.md \
  docs/contracts/02.\ Foundation.md \
  docs/contracts/05.\ Gateway\ and\ providers.md \
  docs/security.md \
  CONTEXT.md \
  app/rust/Cargo.lock
git commit -m "docs: mark F8 deferred done, document the address rule, and sync the app lockfile"
```
