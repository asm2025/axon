# F2: Configuration and outbound HTTP Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fill `axon-http` (the only `reqwest` factory: rustls roots, timeouts, request ids, redaction, error classification, opt-in retry) and `axon-config` (environment selection, the six configuration layers, the settings tree, validation and the redacted dump), with the committed `backend/config/*.toml` files.

**Architecture:** `axon-http` wraps one `reqwest::Client` built from its own `HttpOptions`, with a rustls `ClientConfig` on the `ring` provider whose roots come from the platform store (`native`) or the OS verifier (`platform`), plus extra CA files. Every request goes through `HttpClient::send`, which adds a request id, marks credential headers sensitive, logs a span with a redacted URL, and maps failures to a classified `HttpError`. `axon-config` merges the layers with `figment`, taking the environment variables as an input map so tests never read the process environment, then validates the extracted `Settings` and reports each problem with its key and the layer it came from: every validation issue together, or the first deserialization error (serde stops at the first one), never with the offending value. It maps its `http` settings onto `HttpOptions`, so `axon-http` never sees config types.

**Tech Stack:** Rust 1.100.1, `reqwest` 0.13 (`rustls-no-provider`), `rustls` 0.23 (`ring`), `rustls-native-certs` 0.8, `rustls-platform-verifier` 0.7, `rustls-pki-types` 1.16, `tokio` 1.54, `tracing` 0.1, `httpdate` 1.0, `rand` 0.10, `wiremock` 0.6, `figment` 0.10 (`toml`), `secrecy` 0.10, `humantime-serde` 1.1, `dotenvy` 0.15, `url` 2.5, `ipnet` 2.12; tests: `rcgen` 0.14, `tokio-rustls` 0.26, `tracing-subscriber` 0.3, `tempfile` 3.27.

**Spec:** `docs/contracts/02. Foundation.md` (phase F2: [Environments and configuration](../contracts/02.%20Foundation.md#environments-and-configuration), [`axon-config`](../contracts/02.%20Foundation.md#axon-config), [`axon-http`](../contracts/02.%20Foundation.md#axon-http)), with `docs/contracts/01. Vision and architecture.md` ([Rust practices](../contracts/01.%20Vision%20and%20architecture.md#rust-practices), [Crate dependencies](../contracts/01.%20Vision%20and%20architecture.md#crate-dependencies)) and `docs/contracts/03. Infrastructure and tooling.md` (vault keys, ports, the `app` profile and smoke overrides that `development.toml` must allow).

**Carried-over work:** `docs/plans/2026-12-12-f1-workspace-and-core-deferred-done.md` has two entries; neither trigger is F2 (the `chrono` choice waits for F4, the clippy-path CI check for 03 I7, which covers F2's `reqwest` entries too). No `*-verification.md` or `*-verification-deferred.md` file exists. F2 has no human checks.

**Decisions confirmed with the user (2026-12-12):** `ring` as the TLS provider, not `aws-lc-rs`; redirects followed within the original origin only, at most 5 hops; the rate-limit and pool defaults of Task 5's `default.toml`; dev certificate files `axon-dev-ca.{crt,key}` and `axongw.local.{crt,key,pfx}`; defaults only in `default.toml`; `AXON__X__FILE` overrides `AXON__X` when both are set (the contract's layer order); subagent-driven execution; the development `auth.bootstrap.admin_email` is written to `local.toml` by `cargo xtask zitadel-bootstrap`, not committed in `development.toml`, because an empty variable means unset and no later layer could clear it (a developer setting `admin_subject` would hit the mutual-exclusion rule with no way out). Task 5 records this in contracts 02 and 03.

## Global Constraints

- Every path below is relative to the repository root; every `cargo` command runs in `backend/`.
- F1's rules stand: dependencies declared once in `[workspace.dependencies]` with `"<major>.<minor>"` specs (`"0.<minor>"` for 0.x), internal crates added there by the change that first depends on them; workspace lints in every crate; `#[must_use]` on value-returning side-effect-free public functions; type and crate names in backticks in doc comments; scoped `#[expect(lint, reason = "…")]`, never `#[allow]`; no `unwrap`, `expect` or `panic!` outside tests; `thiserror` only (no `anyhow` in these crates); US English; Conventional Commits, each commit command passing `-m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"` as written below.
- `reqwest` is declared in the workspace as `{ version = "0.13", default-features = false, features = ["rustls-no-provider", "charset", "http2", "system-proxy", "gzip", "json"] }`. Never `blocking`, never `cookies`. Only `crates/http/Cargo.toml` depends on it. F7 adds `form` when the token endpoint needs it, and a later phase adds `query` if a caller needs `RequestBuilder::query` (0.13 moved it behind that feature).
- TLS uses the `ring` provider everywhere: `rustls = { version = "0.23", default-features = false, features = ["ring", "std", "tls12", "logging"] }`; test crates `rcgen` (default features, which are `ring`) and `tokio-rustls = { version = "0.26", default-features = false, features = ["ring", "logging", "tls12"] }`. No crate in the tree may enable `aws-lc-rs`; `cargo tree -i aws-lc-rs` prints nothing.
- `axon-http` re-exports `Method`, `StatusCode`, `Url`, `header`, `Request`, `RequestBuilder`, `Response` and `Body` from `reqwest`, and never `reqwest::Client` or the crate itself, so no other crate can reach a client constructor.
- Tests never read the process environment: `axon-config` functions take the variables as a `BTreeMap<String, String>`, and only `process_env()` reads the real ones.
- Secrets are `secrecy::SecretString` (`secrecy` feature `serde`). No error message, log line, `Debug` output or dump contains a secret value, a database URL's credentials, a token-bearing query value or a credential header value.
- Durations in config are `humantime` strings (`"30s"`, `"5m"`, `"365d"`), deserialized with `humantime_serde` into `std::time::Duration`.
- `cargo deny check` passes after every task that adds a dependency. A new license is added to `deny.toml` only if it is permissive (expect `ISC` for `ring`); a duplicate version that cannot be removed goes into `[bans] skip` with a `reason`.

## Review Focus

- A secret never leaks through an error path: a malformed secrets-file line, a database URL carrying credentials (parsable or not), a secret of the wrong type and a wrong-shaped `auth.api_key` produce errors that name the line, key and layer but never the text. The `url` crate's own deserialize error repeats the whole URL and figment's `InvalidType`/`InvalidValue` print the actual value, so `load` never passes either through. Tests: `secrets_file_syntax_error_names_the_line_not_its_text`, `unparsable_url_never_echoes_its_text`, `wrong_type_secret_never_echoes_it` (Task 5), `database_url_with_credentials_is_refused_without_echoing_them`, `api_key_mode_checks_the_key_shape_without_echoing_it` (Task 6), `timeout_is_transient_and_names_only_the_redacted_url` (Task 2).
- A missing required key is reported under its own key as `not set`, not against the parent table's layer (serde reports a missing field on the parent, whose metadata is `default.toml`'s). Test: `missing_keys_are_reported_as_not_set` (Task 5).
- A misspelled environment variable (`AXON__DATABASE__PASWORD`) is an error naming that variable, not a silently ignored key and not a message blaming `default.toml`, even though serde reports unknown fields against the merged parent table. Test: `unknown_keys_name_their_own_layer` (Task 5).
- A redirect to another origin never carries a credential: `reqwest` strips `Authorization` and cookies on a cross-host redirect but not `x-api-key`, so `axon-http` follows redirects only within the original origin (scheme, host and port), at most 5 hops. Tests: `cross_origin_redirect_is_returned_not_followed`, `same_origin_redirects_are_followed_up_to_five_hops` (Task 2).
- A server that answers `429` with `Retry-After: 3600` (or an HTTP date a day ahead) makes the retry give up at once and return that response, never sleep for an hour inside a request. Test: `retry_gives_up_when_retry_after_exceeds_max_delay` (Task 3).
- An environment value that is not valid Unicode (possible on Windows and Unix) never panics, as `std::env::vars()` would: under an `AXON_` prefix it is an error naming the variable, elsewhere it is skipped. Test: `non_unicode_values_fail_only_under_the_axon_prefix` (Task 4).

## Out of scope (owned elsewhere)

- Per-host rate limiting, SSE parsing and streaming helpers of `axon-http`: contract 05.
- Logging the effective config at startup, exiting non-zero on invalid config, `AXON_ROLE`, and applying the `AXON_ENV` rule to `serve` and `healthcheck`: F6 (it calls `Environment::resolve` and `load` from here).
- Parsing and validating the `v<N>:<base64>` entries of `crypto.keys`: F3 (`axon-crypto`); F2 only requires the list to be non-empty.
- Mapping `auth.oidc.algorithms` onto `jsonwebtoken`: F5. Validating `log.level` as a tracing filter: F6.
- `deploy/env/<env>.env.example` (03 I6) and `docs/configuration.md` (03 I8).
- `loopback` (04) and the `form` feature (F7) of the client stack.

## File structure

```text
backend/
  Cargo.toml                     # new workspace dependencies; axon-http as an internal dependency
  clippy.toml                    # + the four reqwest disallowed-methods entries
  deny.toml                      # + ISC (ring); skips with reasons if needed
  config/
    default.toml                 # every default of the settings tree
    development.toml             # dev stack values (03 ports, certificate, Zitadel issuer)
    qa.toml  production.toml     # container binds
  crates/
    core/tests/constructor_guard.rs   # + axon-http factory file; + reqwest manifest rules
    http/
      Cargo.toml                 # feature testkit = ["dep:wiremock"]
      src/lib.rs                 # modules, re-exports
      src/options.rs             # RootSource, HttpOptions
      src/tls.rs                 # rustls ClientConfig from roots and extra CA files
      src/client.rs              # HttpClient: the factory (the one allowed reqwest constructor), send
      src/redirect.rs            # same-origin redirect policy
      src/redact.rs              # RedactedUrl, redact_url, sensitive headers
      src/error.rs               # BuildError, HttpError, ErrorClass, error_for_status, Retry-After
      src/retry.rs               # RetryPolicy, backoff, send_with_retry
      src/testkit.rs             # cfg(any(test, feature = "testkit")): test options, mock server
      src/tls_tests.rs           # cfg(test): rcgen CA + tokio-rustls server
      src/client_tests.rs        # cfg(test): wiremock tests of send and retry
    config/
      Cargo.toml
      src/lib.rs                 # modules, re-exports
      src/environment.rs         # Environment, BuildProfile, process_env, env_from_os
      src/settings.rs            # the settings tree, ConfigPath, cors_origins, to_options
      src/sources.rs             # env-like layers: secrets file, AXON__ variables, __FILE variants
      src/load.rs                # layering, LoadedConfig, figment errors to ConfigIssue
      src/validate.rs            # validation rules and warnings
      src/redact.rs              # serializers that write "[REDACTED]"
      src/error.rs               # ConfigError, ConfigIssue
      tests/load.rs              # layering, sources, committed files
      tests/validate.rs          # validation, paths, dump, mapping
docs/contracts/03. Infrastructure and tooling.md   # names the dev certificate files (Task 5)
```

---

### Task 1: `axon-http` client factory and TLS roots

**Files:**

- Modify: `backend/Cargo.toml` (workspace dependencies `reqwest`, `rustls`, `rustls-native-certs`, `rustls-platform-verifier`, `rustls-pki-types` (feature `std`), `tokio`, `tracing`; test-only `rcgen`, `tokio-rustls`, `tempfile`. Not `url`: `axon-http` uses `reqwest::Url`, and the `url` entry arrives with its first user in Task 5), `backend/clippy.toml`, `backend/deny.toml`
- Modify: `backend/crates/http/Cargo.toml`, `backend/crates/http/src/lib.rs`
- Create: `backend/crates/http/src/options.rs`, `src/tls.rs`, `src/client.rs`, `src/tls_tests.rs`
- Modify: `backend/crates/core/tests/constructor_guard.rs`

**Interfaces:**

- Produces, re-exported at the crate root:
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum RootSource { Native, Platform }`: `Native` loads the platform store through `rustls_native_certs::load_native_certs()` into a `RootCertStore` (the server's default); `Platform` uses `rustls_platform_verifier::Verifier::new_with_extra_roots` (the clients' default from 04).
  - `#[derive(Clone, Debug)] pub struct HttpOptions { pub roots: RootSource, pub extra_ca_files: Vec<PathBuf>, pub connect_timeout: Duration, pub request_timeout: Duration, pub user_agent: String }` with `#[must_use] pub fn new(roots: RootSource, user_agent: impl Into<String>) -> Self` (connect 10 s, request 30 s, no extra CA).
  - `#[derive(Clone, Debug)] pub struct HttpClient` holding a `reqwest::Client`: `pub fn new(options: &HttpOptions) -> Result<Self, BuildError>` and `#[must_use] pub fn request(&self, method: Method, url: Url) -> RequestBuilder`.
  - `#[derive(Debug, thiserror::Error)] pub enum BuildError`: `CaFile { path: PathBuf, reason: String }` (`"cannot read CA file {path}: {reason}"`), `CaFileEmpty { path: PathBuf }` (`"CA file {path} holds no PEM certificate"`), `NoRootCertificates` (`"no trusted root certificates: the platform store is empty and no extra CA file is set"`), `Tls(#[from] rustls::Error)`, `Client(#[source] reqwest::Error)`.
- The factory in `client.rs` is the only place that calls `reqwest::Client::builder()`, under `#[expect(clippy::disallowed_methods, reason = "axon-http is the only reqwest factory (01)")]`. It sets `tls_backend_preconfigured(config)`, `connect_timeout`, `timeout` (the request timeout), `user_agent` and `gzip(true)`; Task 2 adds the redirect policy. The rustls `ClientConfig` is built with `ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))`, safe default protocol versions, no client auth, and `alpn_protocols = [b"h2", b"http/1.1"]`.
- Extra CA files are read with `rustls_pki_types::pem::PemObject::pem_file_iter`; every certificate in a file is added. `Native` ignores unparsable platform certificates (logging their count at `warn`), and fails with `NoRootCertificates` only when the store ends up empty. On Android, where `new_with_extra_roots` does not exist, `Platform` with a non-empty `extra_ca_files` fails with `CaFile { reason: "extra CA files are not supported on Android" }` (compiled under `cfg(target_os = "android")`, not tested here).
- `clippy.toml` gains `disallowed-methods` entries for `reqwest::Client::new`, `reqwest::Client::builder`, `reqwest::ClientBuilder::new` and `reqwest::get`, each with reason `"build HTTP clients through axon-http (01)"`.
- The guard (`constructor_guard.rs`): `clippy::disallowed_methods` is also allowed under `crates/http/src/client.rs` (that file only). A new `const REQWEST_DISALLOWED: &[&str]` lists the four `reqwest` paths, and `clippy_toml_disallows_the_constructors_at_their_current_paths` also asserts that `clippy.toml` holds each (they are external, so there is no source marker to check; Step 4 checks that clippy resolves them). New manifest rules:
  - No member `Cargo.toml` other than `crates/http/Cargo.toml` depends on `reqwest` in any spelling: a line whose trimmed text starts with `reqwest` followed by ` `, `.` or `=`; a table header ending in `.reqwest]` (`[dependencies.reqwest]`, `[dev-dependencies.reqwest]`, `[target.'…'.dependencies.reqwest]`); or a `package = "reqwest"` rename anywhere.
  - The workspace `reqwest` entry is written on one line, has `default-features = false`, and names neither `blocking` nor `cookies`.
  - `crates/http/Cargo.toml` names neither `"blocking"` nor `"cookies"` on any line, because a member's `features` add to the workspace entry's.
    Its module doc says so.

- [x] **Step 1: Write the failing tests in `src/tls_tests.rs`** (declared in `lib.rs` as `#[cfg(test)] mod tls_tests;`)

  A helper generates, with `rcgen`, a CA and a leaf certificate for `localhost` (SANs `DNS:localhost`, `IP:127.0.0.1`, `extended_key_usages = [ExtendedKeyUsagePurpose::ServerAuth]`, valid from one day ago to 30 days ahead, since macOS's verifier refuses a server certificate without `serverAuth` or valid for more than 825 days, and rcgen's defaults have neither) signed by it, writes the CA PEM into a `tempfile::TempDir`, and serves the leaf with `tokio-rustls` on `127.0.0.1:0`, answering each connection with `HTTP/1.1 200 OK`, `content-length: 2`, body `ok`. Requests go to `https://localhost:<port>/` through `client.request(Method::GET, url).send()` (the raw `reqwest` send; Task 2 adds `HttpClient::send`).
  - `native_roots_with_extra_ca_reach_a_server_it_signed`: status 200, body `ok`.
  - `platform_roots_with_extra_ca_reach_a_server_it_signed`: the same with `RootSource::Platform`.
  - `server_signed_by_an_unknown_ca_is_refused`: both root sources without the extra CA give an error with `is_connect()`.
  - `missing_extra_ca_file_names_its_path`: `BuildError::CaFile`, whose `to_string()` contains the path.
  - `extra_ca_file_without_a_certificate_is_refused`: a file holding `not a certificate` gives `BuildError::CaFileEmpty`.

  And in `constructor_guard.rs`, extend the existing guard self-tests: `crates/http/src/client.rs` may carry the expect while `crates/http/src/tls.rs` may not; a `crates/data/Cargo.toml` is reported for each of `reqwest.workspace = true`, `[dependencies.reqwest]` and `http = { package = "reqwest", version = "0.13" }`; a workspace manifest whose `reqwest` entry lacks `default-features = false` or names `blocking` is reported; a `crates/http/Cargo.toml` with `reqwest = { workspace = true, features = ["blocking"] }` is reported, and one with `reqwest.workspace = true` is not.

- [x] **Step 2: Run them to verify they fail**

  Run: `cargo test -p axon-http` and `cargo test -p axon-core --test constructor_guard`
  Expected: `axon-http` fails to compile (types not defined); the new guard cases fail.

- [x] **Step 3: Implement `options.rs`, `tls.rs`, `client.rs` and the guard rules per the Interfaces block**

- [x] **Step 4: Verify**

  Run: `cargo test -p axon-http`, `cargo test -p axon-core --test constructor_guard`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo deny check`, `cargo tree -i aws-lc-rs`; then plant all four calls in `crates/http/src/tls.rs` (`reqwest::Client::new()`, `reqwest::Client::builder()`, `reqwest::ClientBuilder::new()`, `reqwest::get("http://x")`), run `cargo clippy -p axon-http -- -D warnings 2>&1`, and revert.
  Expected: 5 TLS tests and every guard test pass; no warnings; `cargo deny` exits 0; the `aws-lc-rs` tree is empty ("did not match any packages"); clippy reports `disallowed_methods` on each of the four planted lines, and neither run prints `does not refer to a reachable function` (an unresolved path is only a warning, as F1 found with `axon_core::Actor::new`). If a path does not resolve, name it by the path clippy resolves (for example `reqwest::async_impl::client::Client::new`) and update `REQWEST_DISALLOWED` to match.

- [x] **Step 5: Commit**

  ```bash
  git add backend/Cargo.toml backend/Cargo.lock backend/clippy.toml backend/deny.toml backend/crates/http backend/crates/core/tests/constructor_guard.rs
  git commit -m "feat(http): add the reqwest factory with native and platform roots" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
  ```

### Task 2: Sending: request ids, redaction, classified errors, redirects

**Files:**

- Modify: `backend/Cargo.toml` (`httpdate`, `uuid` already present; `wiremock` and `tracing-subscriber` (features `fmt`) for tests)
- Modify: `backend/crates/http/Cargo.toml` (`wiremock` optional and as a dev-dependency; `[features] testkit = ["dep:wiremock"]`), `src/lib.rs`, `src/client.rs`
- Create: `backend/crates/http/src/redact.rs`, `src/error.rs`, `src/redirect.rs`, `src/testkit.rs`, `src/client_tests.rs`

**Interfaces:**

- Consumes: `HttpClient`, `HttpOptions` (Task 1).
- Produces, re-exported at the crate root:
  - `#[derive(Clone, PartialEq, Eq)] pub struct RedactedUrl(String)` with `Display` and `Debug` printing the string, and `#[must_use] pub fn redact_url(url: &Url) -> RedactedUrl`: the URL text with any userinfo replaced by `[REDACTED]@`, the value of every query parameter whose name matches (ASCII case-insensitively) `access_token`, `refresh_token`, `id_token`, `token`, `code`, `key`, `api_key`, `apikey`, `client_secret`, `password`, `sig` or `signature` replaced by `[REDACTED]`, and the fragment dropped. It is built as text, not through `Url` setters, which would percent-encode the brackets.
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum ErrorClass { Transient, RateLimited { retry_after: Option<Duration> }, Permanent }`.
  - `#[derive(Debug, thiserror::Error)] pub enum HttpError`:
    - `Timeout { url: RedactedUrl, source: reqwest::Error }`, `"request to {url} timed out"`: `Transient`.
    - `Connect { url, source }`, `"cannot connect to {url}"`: `Transient`.
    - `Status { url, status: StatusCode, retry_after: Option<Duration> }`, `"{url} answered {status}"`: 429 is `RateLimited { retry_after }`; 408, 500, 502, 503 and 504 are `Transient`; every other status is `Permanent`.
    - `Request { url, source }`, `"request to {url} failed"`: `Transient` when `source.is_request() || source.is_body()`, else `Permanent`.
    - `InvalidRequest { source }`, `"invalid request"`: `Permanent`.
    - `RetryNotAllowed { method: Method }`, `"{method} requests are not idempotent and are never retried"`: `Permanent` (Task 3 returns it).
    - `Decode { url, line: usize, column: usize }`, `"the body from {url} is not the JSON expected (line {line}, column {column})"`: `Permanent`. Added by the branch review: it keeps no source, because `serde_json`'s message quotes the value it rejected.
      Every stored `reqwest::Error` is passed through `without_url()` first, because its `Display` would print the unredacted URL. `#[must_use] pub fn class(&self) -> ErrorClass`.
  - `pub fn error_for_status(response: Response) -> Result<Response, HttpError>`: `Ok` for 1xx to 3xx, otherwise `HttpError::Status` with `retry_after` from the `Retry-After` header.
  - `body.rs` (added by the branch review): `pub async fn read_bytes`, `read_text` and `read_json<T: DeserializeOwned>`, each taking a `Response`; their errors carry the redacted URL, and `read_json` decodes the bytes itself and fails with `Decode`. `clippy.toml` disallows `reqwest`'s own senders, body readers and `error_for_status` outside `axon-http`'s marked call sites.
  - `pub(crate) fn parse_retry_after(value: &HeaderValue, now: SystemTime) -> Option<Duration>`: non-negative integer seconds, or an HTTP date (`httpdate`) giving the time until then (`Duration::ZERO` when past); anything else `None`.
  - `HttpClient::send(&self, request: RequestBuilder) -> Result<Response, HttpError>`: builds the request (a build error is `InvalidRequest`), prepares it, opens the request span, sends it once through `execute`, and returns any HTTP status as `Ok`; callers that want status errors call `error_for_status`.
  - `async fn execute(&self, request: Request, span: &Span, attempt: u32) -> Result<Response, HttpError>` (private): records `attempt` on the span, runs `reqwest::Client::execute` inside it, records `status`, emits the `debug!` below, and maps transport errors in this order: `is_timeout()` to `Timeout`, `is_connect()` to `Connect`, otherwise `Request`. `send` and Task 3's `send_with_retry` both call it, so a retried request keeps one span and one request id.
  - `pub(crate) fn prepare(request: &mut Request) -> String` (returns the request id): adds `x-request-id` as a fresh `Uuid::now_v7()` unless the request already has one, and marks `authorization`, `proxy-authorization`, `x-api-key` and `cookie` values sensitive (`HeaderValue::set_sensitive(true)`), so their `Debug` prints `Sensitive`.
  - Tracing: each send runs in `debug_span!("http.request", method = %method, url = %redacted_url, request_id = %id, attempt = 1, status = tracing::field::Empty)`, records `status`, and emits one `debug!` with the status and the elapsed milliseconds. No header value and no body is ever logged.
  - `redirect.rs`: `pub(crate) fn same_origin_policy() -> reqwest::redirect::Policy` (`Policy::custom`): follow while the next URL has the scheme, host and port (`port_or_known_default`) of the first URL in `attempt.previous()` and `attempt.previous().len() <= 5` (the list starts with the original URL, so its length is the number of redirects followed plus one; `reqwest`'s own `Policy::limited` counts the same way); otherwise `attempt.stop()`, which returns the 3xx response to the caller. Task 1's factory sets it.
  - `testkit.rs` (`#[cfg(any(test, feature = "testkit"))] pub mod testkit`): `#[must_use] pub fn test_options() -> HttpOptions` (`Native`, connect 2 s, request 5 s, user agent `axon-test`), `pub fn test_client() -> Result<HttpClient, BuildError>`, and `pub async fn mock_server() -> Result<(wiremock::MockServer, HttpClient), BuildError>`. They return `Result` because the `testkit` feature compiles them outside `cfg(test)`, where `allow-expect-in-tests` does not apply and `expect_used`, `unwrap_used` and `panic` stay denied (`cargo clippy --all-features` checks that build). Tests call them with `.unwrap()`. F5's test issuer and F7's client tests build on it.

- [x] **Step 1: Write the failing tests**

  Unit tests in `redact.rs` and `error.rs`:
  - `redact_url_hides_credentials_and_token_parameters`: `https://user:pw@h.example/p?access_token=a&Key=b&page=2#frag` gives exactly `https://[REDACTED]@h.example/p?access_token=[REDACTED]&Key=[REDACTED]&page=2`; a URL without userinfo or query is unchanged.
  - `status_classes`: `Status` with 400, 401, 404, 501 is `Permanent`; 408, 500, 502, 503, 504 `Transient`; 429 with `retry_after: Some(7 s)` is `RateLimited { retry_after: Some(7 s) }`.
  - `retry_after_parses_seconds_and_http_dates`: `"7"` gives 7 s; an HTTP date 30 s after `now` gives 30 s; one in the past gives `Duration::ZERO`; `"soon"`, `"-1"` and `"1.5"` give `None`.
  - `prepare_adds_a_v7_request_id_and_hides_credential_headers`: a request with `Authorization: Bearer SENTINEL-A` and `x-api-key: SENTINEL-B` gets an `x-request-id` that parses as a v7 UUID, and `format!("{request:?}")` contains neither sentinel; a request that already carries `x-request-id: abc` keeps it.

  wiremock tests in `client_tests.rs` (`#[tokio::test]`, clients from `testkit`):
  - `send_returns_every_status_as_a_response`: a 404 mock gives `Ok` with 404; `error_for_status` on it gives `HttpError::Status` with 404.
  - `timeout_is_transient_and_names_only_the_redacted_url`: a response delayed 2 s, `request_timeout` 200 ms, URL `…/slow?access_token=SENTINEL` gives `HttpError::Timeout`, class `Transient`; its `to_string()` contains `access_token=[REDACTED]`, and neither `to_string()` nor `{:?}` contains `SENTINEL`.
  - `connection_refused_is_transient`: a port from a bound-then-dropped `TcpListener` gives `HttpError::Connect`, class `Transient`.
  - `request_id_user_agent_and_gzip_are_sent`: the received request has an `x-request-id`, `user-agent: axon-test` and an `accept-encoding` containing `gzip`.
  - `cookies_are_never_stored`: after a response with `Set-Cookie: s=1`, the next request to the same server has no `cookie` header.
  - `cross_origin_redirect_is_returned_not_followed`: server A answers 302 to server B; the response is the 302 and B received no request.
  - `same_origin_redirects_are_followed_up_to_five_hops`: `/r1` to `/r2` to `/ok` ends in 200; a chain of six redirects ends in the sixth 302.
  - `credentials_never_reach_the_logs`: under a `tracing_subscriber::fmt` subscriber at `TRACE` for every target, writing into a shared buffer (`tracing::subscriber::set_default` on a current-thread runtime), a request with `Authorization: Bearer SENTINEL-A`, `x-api-key: SENTINEL-B` and `?token=SENTINEL-C` leaves output that contains `http.request` and `token=[REDACTED]` and none of the sentinels.

- [x] **Step 2: Run them to verify they fail**

  Run: `cargo test -p axon-http`
  Expected: FAIL to compile (`send`, `HttpError`, `redact_url`, `testkit` not defined).

- [x] **Step 3: Implement `redact.rs`, `error.rs`, `redirect.rs`, `testkit.rs` and `HttpClient::send` per the Interfaces block**

- [x] **Step 4: Verify**

  Run: `cargo test -p axon-http`, `cargo clippy -p axon-http --all-targets --all-features -- -D warnings`, `cargo deny check`
  Expected: all tests pass; no warnings; `cargo deny` exits 0.

- [x] **Step 5: Commit**

  ```bash
  git add backend/Cargo.toml backend/Cargo.lock backend/deny.toml backend/crates/http
  git commit -m "feat(http): send with request ids, redaction and classified errors" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
  ```

### Task 3: Opt-in retry with backoff and full jitter

**Files:**

- Modify: `backend/Cargo.toml` (`rand`), `backend/crates/http/Cargo.toml`, `src/lib.rs`
- Create: `backend/crates/http/src/retry.rs`
- Modify: `backend/crates/http/src/client_tests.rs`

**Interfaces:**

- Consumes: `execute`, `prepare`, `HttpError`, `ErrorClass`, `parse_retry_after` (Task 2). `send_with_retry` does not call `send`: it opens the request span once and calls `execute` for each attempt with the attempt number.
- Produces, re-exported at the crate root:
  - `#[derive(Clone, Debug)] pub struct RetryPolicy { pub max_attempts: u32, pub base_delay: Duration, pub max_delay: Duration }`, `Default` = 3 attempts, 200 ms, 5 s. `max_attempts` below 1 counts as 1.
  - `HttpClient::send_with_retry(&self, request: RequestBuilder, policy: &RetryPolicy) -> Result<Response, HttpError>`: refuses a method other than `GET`, `HEAD`, `OPTIONS`, `TRACE`, `PUT` and `DELETE` with `RetryNotAllowed` before sending anything. Builds and prepares the request once, so every attempt carries the same `x-request-id`, and sends a `try_clone()` per attempt (a body that cannot be cloned is sent once, without retry). After each attempt:
    - a response with status 408, 429, 500, 502, 503 or 504, or an error of class `Transient` or `RateLimited`, is retried while attempts remain; anything else is returned as is;
    - the delay is the response's `Retry-After` when present; when that exceeds `max_delay`, the retry stops and returns that response at once; without `Retry-After` it is `full_jitter(backoff_cap(policy, attempt))`;
    - when attempts run out, the last response (`Ok`) or error (`Err`) is returned;
    - each retry logs `warn!` with the attempt number, the status or error class and the delay, inside the request's one span, whose `attempt` field `execute` updates.
  - `pub(crate) fn backoff_cap(policy: &RetryPolicy, attempt: u32) -> Duration`: `min(max_delay, base_delay * 2^(attempt - 1))`, saturating, for `attempt >= 1`.
  - `pub(crate) fn full_jitter(cap: Duration) -> Duration`: uniform in `[0, cap]` from `rand::random_range` over nanoseconds.

- [x] **Step 1: Write the failing tests**

  Unit tests in `retry.rs`:
  - `backoff_cap_doubles_and_saturates`: with 100 ms and 1 s, attempts 1 to 5 give 100, 200, 400, 800 and 1000 ms; attempt 200 gives 1 s without panicking.
  - `full_jitter_stays_within_the_cap`: 1 000 draws for a 50 ms cap are all `<= 50 ms` and not all equal; a zero cap gives zero.

  wiremock tests in `client_tests.rs` (policy 3 attempts, base 1 ms, max 5 s unless stated):
  - `retries_a_transient_status_then_succeeds`: 503 twice (`up_to_n_times(2)`), then 200: the result is 200 after 3 requests, all with one `x-request-id`; under a capturing subscriber (as in `credentials_never_reach_the_logs`) the output holds two retry `warn!` lines, and the last line in the `http.request` span shows `attempt=3`.
  - `returns_the_last_response_when_attempts_run_out`: always 500: `Ok` with 500 after exactly 3 requests.
  - `does_not_retry_a_permanent_status`: 404 after 1 request.
  - `honors_retry_after_on_429`: 429 with `Retry-After: 1` once, then 200: 200 after 2 requests and at least 1 s.
  - `retry_gives_up_when_retry_after_exceeds_max_delay`: 429 with `Retry-After: 3600`: `Ok` with 429 after 1 request, in under 1 s; the same with an HTTP date one day ahead.
  - `retries_connection_errors_then_reports_them`: a refused port gives `HttpError::Connect` after the attempts.
  - `refuses_to_retry_a_non_idempotent_method`: `POST` gives `RetryNotAllowed` and the server received no request.

- [x] **Step 2: Run them to verify they fail**

  Run: `cargo test -p axon-http`
  Expected: FAIL to compile (`RetryPolicy`, `send_with_retry` not defined).

- [x] **Step 3: Implement `retry.rs` per the Interfaces block**

- [x] **Step 4: Verify**

  Run: `cargo test -p axon-http`, `cargo clippy -p axon-http --all-targets --all-features -- -D warnings`, `cargo deny check`
  Expected: all tests pass; no warnings; `cargo deny` exits 0.

- [x] **Step 5: Commit**

  ```bash
  git add backend/Cargo.toml backend/Cargo.lock backend/deny.toml backend/crates/http
  git commit -m "feat(http): add opt-in retry with exponential backoff and full jitter" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
  ```

### Task 4: Environment selection and the process environment

**Files:**

- Modify: `backend/crates/config/Cargo.toml` (`thiserror`), `backend/crates/config/src/lib.rs`
- Create: `backend/crates/config/src/environment.rs`, `backend/crates/config/src/error.rs`

**Interfaces:**

- Produces, re-exported at the crate root:
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub enum Environment { Development, Qa, Production }` with `pub const fn as_str(self) -> &'static str` (`development`, `qa`, `production`), `Display`, and `pub const fn is_development(self) -> bool`.
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum BuildProfile { Debug, Release }` with `#[must_use] pub const fn current() -> Self` (`Debug` when `cfg!(debug_assertions)`).
  - `Environment::resolve(value: Option<&str>, build: BuildProfile) -> Result<Environment, ConfigError>`: exact lowercase names only; `None` or `""` gives `Development` in a `Debug` build and `ConfigError::EnvironmentRequired` in a `Release` build; anything else `ConfigError::InvalidEnvironment { value }`.
  - `pub fn env_from_os(vars: impl IntoIterator<Item = (OsString, OsString)>) -> Result<BTreeMap<String, String>, ConfigError>`: keeps every pair that is valid Unicode; a non-Unicode key is skipped; a non-Unicode value under a key that starts with `AXON_` is `ConfigError::NonUnicode { variable }`, elsewhere skipped.
  - `pub fn process_env() -> Result<BTreeMap<String, String>, ConfigError>`: `env_from_os(std::env::vars_os())`; the only function of the crate that reads the process environment.
  - `error.rs`: `#[derive(Debug, thiserror::Error)] pub enum ConfigError`, starting with `InvalidEnvironment { value: String }` (`"AXON_ENV must be development, qa or production, not {value:?}"`), `EnvironmentRequired` (`"AXON_ENV is required in a release build: development, qa or production"`) and `NonUnicode { variable: String }` (`"environment variable {variable} is not valid Unicode"`). Tasks 5 and 6 add variants.

- [x] **Step 1: Write the failing tests** (`#[cfg(test)] mod tests` in `environment.rs`)
  - `environment_parses_exact_names`: the three names parse; `"Production"`, `"prod"` and `" qa"` give `InvalidEnvironment` with that value.
  - `unset_environment_defaults_to_development_only_in_debug_builds`: `None` and `Some("")` give `Development` with `Debug` and `EnvironmentRequired` with `Release`.
  - `non_unicode_values_fail_only_under_the_axon_prefix`: build a non-Unicode `OsString` per platform (`OsString::from_wide(&[0xD800])` under `cfg(windows)`, `OsString::from_vec(vec![0xff])` under `cfg(unix)`); as the value of `AXON__LOG__LEVEL` it gives `NonUnicode { variable: "AXON__LOG__LEVEL" }`, as the value of `PATHEXT_TEST` it is skipped and the other pairs are kept.

- [x] **Step 2: Run them to verify they fail**

  Run: `cargo test -p axon-config`
  Expected: FAIL to compile.

- [x] **Step 3: Implement `environment.rs` and `error.rs` per the Interfaces block**

- [x] **Step 4: Verify**

  Run: `cargo test -p axon-config`, `cargo clippy -p axon-config --all-targets -- -D warnings`
  Expected: 3 tests pass; no warnings.

- [x] **Step 5: Commit**

  ```bash
  git add backend/crates/config backend/Cargo.lock
  git commit -m "feat(config): select the environment and read the process environment safely" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
  ```

### Task 5: Settings tree, committed config files and the six layers

**Files:**

- Modify: `backend/Cargo.toml` (`axon-http` by path; `figment` (feature `toml`), `secrecy` (feature `serde`), `humantime-serde`, `dotenvy`, `ipnet` (feature `serde`), `url` (feature `serde`))
- Modify: `backend/crates/config/Cargo.toml` (also `axon-http`, `serde`, `serde_json`; dev-dependency `tempfile`), `src/lib.rs`, `src/error.rs`
- Create: `backend/crates/config/src/settings.rs`, `src/sources.rs`, `src/load.rs`, `backend/crates/config/tests/load.rs`
- Create: `backend/config/default.toml`, `development.toml`, `qa.toml`, `production.toml`
- Modify: `docs/contracts/03. Infrastructure and tooling.md`:
  - the `cert gen` bullet names its files: CA `axon-dev-ca.crt` and `axon-dev-ca.key`, server `axongw.local.crt`, `axongw.local.key` and `axongw.local.pfx`;
  - [Zitadel bootstrap](../contracts/03.%20Infrastructure%20and%20tooling.md#zitadel-bootstrap): the `steps.yaml` sentence reads "(so the `auth.bootstrap.admin_email` that `zitadel-bootstrap` writes matches; …)", and the last bullet reads "It writes the issuer, audience, the three client ids and `auth.bootstrap.admin_email = "admin@axongw.dev"` into `backend/config/local.toml`. Clients read the ids from `GET /api/v1/auth/config`. The bootstrap rule lives there, not in `development.toml`, because an empty variable means unset (02) and could never clear a value a committed file sets: a developer who wants `admin_subject` instead edits that git-ignored file. A rerun writes `admin_email` only when `local.toml` has no `[auth.bootstrap]` table, so such an edit survives.";
  - the `doctor` row `zitadel-bootstrap` reads "(`local.toml` has the ids and a bootstrap rule)".
- Modify: `docs/contracts/02. Foundation.md`: the [Per-environment behavior](../contracts/02.%20Foundation.md#per-environment-behavior) row "Bootstrap admin" for development reads "`admin@axongw.dev` (Zitadel seed user, written to `local.toml` by `cargo xtask zitadel-bootstrap`)".

**Interfaces:**

- Consumes: `Environment`, `BuildProfile`, `ConfigError` (Task 4).
- Produces, in `settings.rs`, re-exported at the crate root. Every struct derives `Clone, Debug, Deserialize, Serialize` with `#[serde(deny_unknown_fields)]`; every `Duration` uses `#[serde(with = "humantime_serde")]`; every list has `#[serde(default)]`; every enum uses `#[serde(rename_all = "snake_case")]` unless stated. Secret fields serialize through Task 6's redacting serializers; until then they are `#[serde(skip_serializing)]`.

  ```rust
  pub struct Settings { pub server: ServerSettings, pub database: DatabaseSettings, pub auth: AuthSettings,
      pub crypto: CryptoSettings, pub audit: AuditSettings, pub rate_limit: RateLimitSettings,
      pub http: HttpSettings, pub worker: WorkerSettings, pub log: LogSettings }
  pub struct ServerSettings { pub api_bind: SocketAddr, pub worker_bind: SocketAddr, pub tls: TlsSettings,
      pub trusted_proxies: Vec<IpNet>, pub public_url: Option<Url>, pub web_url: Option<Url>,
      pub shutdown_timeout: Duration, pub cors: CorsSettings }
  pub struct TlsSettings { pub enabled: bool, pub cert_path: Option<ConfigPath>, pub key_path: Option<ConfigPath> }
  pub struct CorsSettings { pub allowed_origins: Vec<String> }
  pub struct DatabaseSettings { pub url: Url, pub username: SecretString, pub password: SecretString,
      pub max_connections: NonZeroU32, pub acquire_timeout: Duration }
  pub struct AuthSettings { pub mode: AuthMode, pub api_key: Option<SecretString>, pub principal_cache_ttl: Duration,
      pub oidc: OidcSettings, pub bootstrap: BootstrapSettings }
  pub enum AuthMode { Oidc, ApiKey }                       // "oidc", "api_key"
  pub struct OidcSettings { pub issuer: Option<Url>, pub audiences: Vec<String>, pub web_client_id: Option<String>,
      pub app_client_id: Option<String>, pub cli_client_id: Option<String>, pub scopes: Vec<String>,
      pub algorithms: Vec<JwtAlgorithm>, pub leeway: Duration, pub jwks_refresh_interval: Duration,
      pub claims: ClaimNames, pub userinfo: UserinfoMode, pub account_url: Option<Url> }
  pub enum JwtAlgorithm { Rs256, Rs384, Rs512, Ps256, Ps384, Ps512, Es256, Es384, EdDsa }
      // each #[serde(rename = …)] to its JOSE name: "RS256" … "ES384", "EdDSA"
  pub struct ClaimNames { pub email: String, pub email_verified: String, pub name: String, pub preferred_username: String }
  pub enum UserinfoMode { Fallback, Always, Never }
  pub struct BootstrapSettings { pub admin_email: Option<String>, pub admin_subject: Option<String> }
  pub struct CryptoSettings { pub keys: Vec<SecretString> }
  pub struct AuditSettings { pub retention: Duration }
  pub struct RateLimitSettings { pub ip: RateLimit, pub provisioning: RateLimit, pub user: RateLimit }
  pub struct RateLimit { pub per_minute: NonZeroU32, pub burst: NonZeroU32 }
  pub struct HttpSettings { pub connect_timeout: Duration, pub request_timeout: Duration,
      pub user_agent: Option<String>, pub extra_ca_files: Vec<ConfigPath> }
  pub struct WorkerSettings { pub audit_retention: Duration }   // the interval of the audit_retention task
  pub struct LogSettings { pub format: LogFormat, pub level: String }
  pub enum LogFormat { Pretty, Json }
  ```

  - Every `Url` field (`database.url`, `server.public_url`, `server.web_url`, `auth.oidc.issuer`, `auth.oidc.account_url`) deserializes through `deserialize_with` helpers in `settings.rs` that parse a string with `Url::parse` and, on failure, return `serde::de::Error::custom("is not a valid URL")`. The `url` crate's own `Deserialize` fails with `format!("{err}: {s:?}")`, which would put a database URL's credentials into the message.
  - `pub struct ConfigPath(figment::value::magic::RelativePathBuf)`, deriving `Deserialize` with `#[serde(transparent)]` (so figment's relative-path handling still applies) and implementing `Serialize` by hand, with `#[must_use] pub fn resolved(&self) -> PathBuf` (`relative()`: a path from a TOML file joined to that file's directory) and `#[must_use] pub fn from_file(&self) -> bool` (`metadata_path().is_some()`); it serializes as the resolved path.
  - `trusted_proxies` entries deserialize from text through `deserialize_with`: a CIDR (`10.0.0.0/8`) or a bare address (`172.31.0.10`, `::1`, taken as a `/32` or `/128` host network).
  - Defaults live only in `default.toml`, never in `#[serde(default = …)]`, so the file is the one place to read them; the only code default is the empty list of `#[serde(default)]`. `user_agent` absent means `axon/<CARGO_PKG_VERSION>` (Task 6).

- `sources.rs`: the env-like layers, each a `figment::Provider` whose data is a nested `Dict` built from `AXON__` keys, with `Metadata` whose `interpolater` maps a key path back to its variable name (`AXON__` plus the uppercased segments joined by `__`):
  - A key that starts with `AXON__` (exact case) is split on `__` after the prefix and each segment lowercased; an empty segment is a `ConfigIssue` (`"malformed variable name"`). Keys without the prefix are ignored (`AXON_ENV`, `AXON_CONFIG_DIR`, `AXON_SECRETS_FILE` and `AXON_ROLE` are read by name, not as settings).
  - `pub(crate) const LIST_KEYS: &[&str] = &["auth.oidc.audiences", "auth.oidc.scopes", "auth.oidc.algorithms", "server.cors.allowed_origins", "server.trusted_proxies", "http.extra_ca_files", "crypto.keys"]`: their values split on `,`, each entry trimmed; an empty value is an empty list; an empty entry inside a non-empty value is an issue (`"empty list entry"`). Every other key with an empty value is left out (unset). Values stay `Value::String`; `load` extracts with `Figment::extract_lossy`, which reads numbers and booleans from strings.
  - The secrets file (layer 4): when `AXON_SECRETS_FILE` is set and non-empty, its path is read with `dotenvy::from_path_iter` (never loaded into the process environment). A missing file is `ConfigError::SecretsFileMissing { path }` (`"AXON_SECRETS_FILE names {path}, which does not exist; run `vault unpack` to extract the vault"`). A parse error is `ConfigError::SecretsFileSyntax { path, line }` (`"secrets file {path}: line {line} is not a KEY=value line"`). The line number is found by comparing the first line of `dotenvy::Error::LineParse`'s text (trimmed) with the file's lines (trimmed); that text spans several lines when a quote is left open, and when nothing matches, `line` is the file's last line. The `dotenvy` error is then dropped: its `Display` and `Debug` hold the line text, so it is never kept as a `#[source]`, and the text is never stored or printed. Metadata `Source::Custom("secrets file <path>")`, so a relative path there counts as a non-file path.
  - `dotenvy` substitutes `$NAME` and `${NAME}` in values, reading the process environment through `std::env::var`. Vault values are base62 and base64 and never hold `$`, and Docker's `env_file:` interpolates the same way, so the two readings of one file agree. Tests write no `$` into a secrets file, so they stay independent of the process environment. The module doc says so.
  - The variables (layer 5): every `AXON__` key not ending in `__FILE`. Metadata named `environment variable`.
  - The file variants (layer 6): every `AXON__…__FILE` key; the suffix is stripped, the named file read, one trailing `\n` or `\r\n` removed, and the result treated like a variable's value. An unreadable file is `ConfigError::ValueFile { variable, path, source: io::Error }` (`"{variable} names {path}, which cannot be read"`). Metadata named `file named by environment variable`, interpolating to the `…__FILE` name. Only the process environment is scanned for `__FILE` keys; one in the secrets file is an issue (`"__FILE variants are read from the environment only"`).
- `load.rs`:
  - `#[derive(Debug)] pub struct LoadedConfig { pub environment: Environment, pub settings: Settings, pub warnings: Vec<String> }`.
  - `pub fn load(vars: &BTreeMap<String, String>, build: BuildProfile) -> Result<LoadedConfig, ConfigError>`: resolves `AXON_ENV`; reads the TOML files from `AXON_CONFIG_DIR`, by default `Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config")` (joined, not canonicalized); merges `default.toml` and `<env>.toml` with `Toml::file_exact` (missing is `ConfigError::ConfigFile { path, reason }`), then `local.toml` with `Toml::file` in development only (present elsewhere adds the warning `"local.toml is ignored outside development"`), then layers 4, 5 and 6; extracts `Settings` with `extract_lossy`. Task 6 inserts validation before returning.
  - Layers are combined with `Figment::merge` only (never `admerge`), so a list from a later layer replaces the earlier one.
  - Every figment error (iterate the `figment::Error`) becomes a `ConfigIssue`:
    - Key: the error's `path` joined with `.`, plus the field for `Kind::UnknownField` and `Kind::MissingField`, because serde reports both against the parent table.
    - Layer: for `MissingField`, always `not set`. Otherwise `Figment::find_metadata(<key>)`, falling back to the error's own metadata, because the parent table's metadata is `default.toml`'s. A TOML layer is named by its file path; an env-like layer by its metadata name and interpolated variable, for example `environment variable AXON__SERVER__BOGUS`.
    - Message: built from `error.kind` by `load.rs`, never from figment's `Display`, which prints the actual value. `InvalidType(_, expected)` gives `"invalid type, expected {expected}"`, `InvalidValue(_, expected)` `"invalid value, expected {expected}"`, `InvalidLength(_, expected)` `"invalid length, expected {expected}"`; the other kinds keep figment's text, which names fields and variants but no value. A `Message` on a key equal to or under one of `pub(crate) const SECRET_KEYS: &[&str] = &["database.username", "database.password", "database.url", "auth.api_key", "crypto.keys"]` becomes `"is not valid"`, since a third-party deserializer may echo its input.
  - `error.rs` gains `#[derive(Clone, Debug, PartialEq, Eq)] pub struct ConfigIssue { pub key: String, pub layer: String, pub message: String }` (`Display`: `{key}: {message} (from {layer})`, with layer `not set` for a missing key), and the variants `ConfigFile`, `SecretsFileMissing`, `SecretsFileSyntax`, `ValueFile` above and `Invalid(Vec<ConfigIssue>)` (`"invalid configuration:"` followed by one issue per line, indented two spaces).
- Committed files (values that 03's dev stack, `app` profile and smoke stack rely on):
  - `default.toml`: `server` binds `127.0.0.1:8080` and `127.0.0.1:8081`, `tls.enabled = false`, `trusted_proxies = []`, `shutdown_timeout = "30s"`, `cors.allowed_origins = []`; `database` `max_connections = 10`, `acquire_timeout = "5s"` (no `url`: every environment file sets it or the variable does); `auth` `mode = "oidc"`, `principal_cache_ttl = "5m"`, `oidc` `audiences = []`, `scopes = ["openid", "profile", "email", "offline_access"]`, `algorithms = ["RS256", "ES256"]`, `leeway = "60s"`, `jwks_refresh_interval = "1h"`, `userinfo = "fallback"`, `claims` with `email`, `email_verified`, `name`, `preferred_username` named as the standard claims; `audit.retention = "365d"`; `rate_limit` `ip` 1200 per minute burst 100, `provisioning` 10 per minute burst 5, `user` 600 per minute burst 60; `http` `connect_timeout = "10s"`, `request_timeout = "30s"`, `extra_ca_files = []`; `worker.audit_retention = "1d"`; `log` `format = "json"`, `level = "info"`.
  - `development.toml`: binds `127.0.0.1:44410` and `127.0.0.1:44411`; `tls` enabled with `cert_path = "../../docker/shared/nginx/certs/axongw.local.crt"` and `key_path = "../../docker/shared/nginx/certs/axongw.local.key"`; `public_url = "https://axongw.local:44410"`, `web_url = "https://axongw.local:44415"`; `database.url = "postgres://localhost:5433/axon"`; `auth.oidc.issuer = "https://axongw.local:44400"`; `http.extra_ca_files = ["../../docker/shared/nginx/certs/axon-dev-ca.crt"]`; `log` `format = "pretty"`, `level = "debug"`. Audiences, client ids and `auth.bootstrap.admin_email` come from `local.toml` (`cargo xtask zitadel-bootstrap`, 03); no `auth.bootstrap` key is committed, so a developer can choose `admin_subject` instead.
  - `qa.toml` and `production.toml`: binds `0.0.0.0:8080` and `0.0.0.0:8081` (inside the container; compose publishes on loopback, 03); everything else from the deployment's variables. Each file opens with a comment naming what the deployment must set.

- [x] **Step 1: Write the failing tests in `tests/load.rs`**

  Helpers: a temp config dir holding copies of the committed files (read from `concat!(env!("CARGO_MANIFEST_DIR"), "/../../config")`) plus files a test adds, and `fn base_vars(dir) -> BTreeMap` with `AXON_CONFIG_DIR`, `AXON_ENV=development`, `AXON__DATABASE__USERNAME`, `AXON__DATABASE__PASSWORD`, `AXON__CRYPTO__KEYS`, `AXON__SERVER__TLS__ENABLED=false`, `AXON__HTTP__EXTRA_CA_FILES=` (empty), `AXON__AUTH__OIDC__AUDIENCES` and `AXON__AUTH__OIDC__WEB_CLIENT_ID`, enough to pass Task 6's validation too. All calls pass `BuildProfile::Debug`.
  - `layers_override_in_order`: `log.level` is `debug` (development.toml) over `info`; `warn` from `local.toml`; `error` from the secrets file; `trace` from `AXON__LOG__LEVEL`; `off` from `AXON__LOG__LEVEL__FILE`. Removing the top layer each time shows the one below.
  - `local_toml_applies_only_in_development`: with `AXON_ENV=qa` (plus the variables qa needs) a `local.toml` setting `log.level` is not applied and `warnings` contains `local.toml is ignored outside development`.
  - `committed_files_deserialize_in_every_environment`: development, qa and production load with `base_vars` (qa and production add `AXON__SERVER__PUBLIC_URL`, `AXON__SERVER__WEB_URL`, `AXON__DATABASE__URL` and an `https` `AXON__AUTH__OIDC__ISSUER`); development gives binds `127.0.0.1:44410` and `:44411`, issuer `https://axongw.local:44400`, no bootstrap rule (both `auth.bootstrap` fields `None`) and format `Pretty`; qa gives bind `0.0.0.0:8080` and `Json`.
  - `env_lists_split_on_commas_and_trim`: `" a , b "` gives `["a", "b"]`; an empty `AXON__AUTH__OIDC__SCOPES` gives `[]` over the default; `"a,,b"` gives an `Invalid` issue for `auth.oidc.audiences` with `empty list entry`; `AXON__CRYPTO__KEYS=v2:AAAA+/==,v1:BBBB` gives two entries.
  - `empty_env_scalar_counts_as_unset`: `AXON__AUTH__OIDC__ISSUER=` leaves `https://axongw.local:44400`; with `admin_email = "admin@axongw.dev"` in `local.toml`, `AXON__AUTH__BOOTSTRAP__ADMIN_EMAIL=` leaves it.
  - `file_variant_trims_one_newline_and_wins`: a file holding `trace\n` under `AXON__LOG__LEVEL__FILE` beside `AXON__LOG__LEVEL=error` gives `trace`; `trace\r\n` gives `trace`; `x\n\n` under `AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT__FILE` gives `x\n`.
  - `missing_value_file_names_variable_and_path`: `ValueFile`, whose text contains the variable and the path.
  - `secrets_file_missing_names_the_variable_and_vault_unpack`: `SecretsFileMissing`, whose text contains `AXON_SECRETS_FILE`, the path and `vault unpack`.
  - `secrets_file_syntax_error_names_the_line_not_its_text`: a file whose second line is `BROKEN LINE sentinel-SECRET` gives `SecretsFileSyntax` with `line: 2`; neither its `Display` nor its `Debug` contains `sentinel-SECRET`.
  - `unknown_keys_name_their_own_layer`: `AXON__DATABASE__PASWORD=x` gives an issue with key `database.pasword` and a layer containing `AXON__DATABASE__PASWORD`; `[log] colour = true` in `local.toml` gives key `log.colour` and a layer containing `local.toml`.
  - `invalid_values_name_key_and_layer`: `AXON__SERVER__API_BIND=nope` gives key `server.api_bind` and a layer containing `AXON__SERVER__API_BIND`; `max_connections = 0` in `local.toml` gives key `database.max_connections` and a layer containing `local.toml`.
  - `missing_default_toml_is_an_error`: an empty config dir gives `ConfigFile` naming `default.toml`'s path.
  - `missing_keys_are_reported_as_not_set`: qa without `AXON__DATABASE__URL` gives an issue with key `database.url` and layer `not set`, and its `Display` does not contain `default.toml`.
  - `unparsable_url_never_echoes_its_text`: `AXON__DATABASE__URL=postgres://u:pw-SENTINEL/x@h/db` (the port does not parse) gives an issue with key `database.url`, a layer containing `AXON__DATABASE__URL` and message `is not a valid URL`; neither the error's `Display` nor its `Debug` contains `pw-SENTINEL`.
  - `wrong_type_secret_never_echoes_it`: `[database] password = 987654321` in `local.toml` gives an issue with key `database.password`, a layer containing `local.toml` and a message starting `invalid type`; neither `Display` nor `Debug` contains `987654321`.

- [x] **Step 2: Run them to verify they fail**

  Run: `cargo test -p axon-config --test load`
  Expected: FAIL to compile (`load`, `Settings` not defined).

- [x] **Step 3: Implement `settings.rs`, `sources.rs` and `load.rs`, write the four TOML files, and make the contract 02 and 03 edits listed under Files**

- [x] **Step 4: Verify**

  Run: `cargo test -p axon-config`, `cargo clippy -p axon-config --all-targets -- -D warnings`, `cargo deny check`
  Expected: all tests pass; no warnings; `cargo deny` exits 0.

- [x] **Step 5: Commit**

  ```bash
  git add backend/Cargo.toml backend/Cargo.lock backend/deny.toml backend/config backend/crates/config "docs/contracts/02. Foundation.md" "docs/contracts/03. Infrastructure and tooling.md"
  git commit -m "feat(config): layer default, environment, local, secrets and variable sources" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
  ```

### Task 6: Validation, paths, the redacted dump and the HTTP options

**Files:**

- Create: `backend/crates/config/src/validate.rs`, `src/redact.rs`, `backend/crates/config/tests/validate.rs`
- Modify: `backend/crates/config/src/load.rs`, `src/settings.rs`, `src/lib.rs`

**Interfaces:**

- Consumes: `load`, `Settings`, `ConfigIssue`, `ConfigPath` (Task 5); `HttpOptions`, `RootSource` (Task 1).
- Produces:
  - `load` runs every rule below on the extracted settings, collects all issues (each with its key and the layer from `find_metadata`, `not set` when absent) and returns `ConfigError::Invalid` when there is any. Warnings are added to `LoadedConfig::warnings`.
  - Rules (`validate.rs`), messages fixed here:
    - `database.url`: scheme `postgres` or `postgresql`, else `"must be a postgres:// URL"`; a username or password in it gives `"must not carry credentials; set database.username and database.password"`. No message repeats the URL.
    - `crypto.keys`: non-empty, else `"at least one master key is required"`.
    - `oidc` mode: `auth.oidc.issuer` set; `https` unless development (`"must use https outside development"`); `auth.oidc.audiences` non-empty; at least one of the three client ids (issue key `auth.oidc.web_client_id`, message `"at least one of web_client_id, app_client_id and cli_client_id is required"`). In development the missing-audience and missing-client messages end with `"; run `cargo xtask zitadel-bootstrap` to write them to backend/config/local.toml"`.
    - `api_key` mode: `auth.api_key` set and matching `axk_` followed by exactly 43 ASCII alphanumerics (`"must be axk_ followed by 43 base62 characters"`), never echoed. When `auth.oidc.issuer` is set, the warning `"auth.oidc is ignored in api_key mode"`.
    - `auth.bootstrap`: `admin_email` and `admin_subject` not both set (`"admin_email and admin_subject are mutually exclusive"`, key `auth.bootstrap.admin_subject`).
    - qa and production: `log.format` is not `pretty` (`"pretty logs are for development only"`); `server.public_url` and `server.web_url` set (`"is required outside development"`).
    - `server.tls.enabled`: `cert_path` and `key_path` set and naming existing files (`"is required when server.tls.enabled is true"`, `"names {resolved path}, which does not exist"`); not checked when TLS is off.
    - `http.extra_ca_files`: each names an existing file (same message).
    - Paths from a layer that is not a TOML file (`!ConfigPath::from_file()`) must be absolute: `"must be an absolute path when set outside a TOML file"`.
    - `server.cors.allowed_origins`: each value parses as an `http` or `https` URL whose `origin().ascii_serialization()` equals the value (`"must be an origin such as https://app.example.com"`).
  - `impl Settings { #[must_use] pub fn cors_origins(&self) -> Vec<String> }`: `allowed_origins` when non-empty, otherwise the origin of `web_url`, otherwise empty.
  - `impl Settings { #[must_use] pub fn redacted(&self) -> serde_json::Value }`: the serialized settings, where `redact.rs`'s serializers write each secret (`database.username`, `database.password`, `auth.api_key`, every `crypto.keys` entry) as `"[REDACTED]"` and an absent optional secret as `null`. Replaces Task 5's `skip_serializing`.
  - `impl HttpSettings { #[must_use] pub fn to_options(&self) -> axon_http::HttpOptions }`: `RootSource::Native`, the two timeouts, `user_agent` or `concat!("axon/", env!("CARGO_PKG_VERSION"))`, and the resolved `extra_ca_files`.

- [x] **Step 1: Write the failing tests in `tests/validate.rs`** (Task 5's helpers, moved into `tests/common/mod.rs`)
  - `database_url_with_credentials_is_refused_without_echoing_them`: `postgres://u:pw-SENTINEL@h/db` gives an issue for `database.url` with the credentials message; the error's `Display` contains neither `pw-SENTINEL` nor `u:`; `mysql://h/db` gives the scheme message.
  - `oidc_mode_requires_issuer_audience_and_client`: each missing piece gives its issue. The missing issuer is checked in qa, whose committed file sets none (in development `development.toml` sets it and an empty variable cannot clear it); the missing audience and client are checked in development by leaving their variables out of `base_vars`, and those messages contain `cargo xtask zitadel-bootstrap`. An `http://` issuer is refused in qa and accepted in development.
  - `api_key_mode_checks_the_key_shape_without_echoing_it`: `mode = api_key` without a key, with `axk_` plus 42 characters, and with `axk_` plus 43 characters including `-` each give the shape issue; with 43 alphanumerics it loads and, with the development issuer still set, warns `auth.oidc is ignored in api_key mode`; no error text contains the key.
  - `bootstrap_rules_are_mutually_exclusive`: both set gives the issue for `auth.bootstrap.admin_subject`; in development, `AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT` alone loads (no committed file sets `admin_email`), and so does `admin_email` alone from `local.toml`.
  - `qa_and_production_refuse_pretty_logs_and_require_urls`.
  - `crypto_keys_are_required`: `AXON__CRYPTO__KEYS=` (empty list) gives the issue.
  - `tls_paths_are_checked_only_when_enabled`: enabled with a missing file gives an issue for `server.tls.cert_path`; the committed development paths with TLS off load without the files.
  - `relative_toml_paths_resolve_against_their_file`: a `local.toml` in the temp config dir with `cert_path = "../certs/a.crt"` (file created) resolves to `<dir>/../certs/a.crt`; `AXON__SERVER__TLS__CERT_PATH=certs/a.crt` gives the absolute-path issue; an absolute path from the variable loads.
  - `extra_ca_files_must_exist`.
  - `cors_origins_must_be_origins_and_default_to_web_url`: `https://a.example/path` gives the origin issue; with none set, `cors_origins()` is `["https://axongw.local:44415"]`; an explicit list is returned as given.
  - `trusted_proxies_accept_cidrs_and_bare_addresses`: `"10.0.0.0/8, 172.31.0.10, ::1"` gives three networks, the last two host networks; `"nope"` gives an issue for `server.trusted_proxies`.
  - `every_issue_is_reported_together`: an `http` issuer in qa and a missing `web_url` give one `Invalid` with both issues; its `Display` has one `key: message (from layer)` line per issue.
  - `redacted_dump_and_debug_hide_every_secret`: with sentinels as database username and password, two `crypto.keys` and an `api_key`, `redacted().to_string()` contains `[REDACTED]` and no sentinel, and `format!("{settings:?}")` contains no sentinel.
  - `http_settings_map_to_options`: `to_options()` gives `Native`, the configured timeouts, `concat!("axon/", env!("CARGO_PKG_VERSION"))` without a `user_agent` (not a hard-coded version), and resolved CA paths.

- [x] **Step 2: Run them to verify they fail**

  Run: `cargo test -p axon-config --test validate`
  Expected: FAIL to compile (`redacted`, `cors_origins`, `to_options` not defined).

- [x] **Step 3: Implement `validate.rs`, `redact.rs` and the `Settings` and `HttpSettings` methods; call validation from `load`**

- [x] **Step 4: Verify**

  Run: `cargo test -p axon-config`, `cargo clippy -p axon-config --all-targets -- -D warnings`
  Expected: all tests pass (Task 5's included); no warnings.

- [x] **Step 5: Commit**

  ```bash
  git add backend/crates/config
  git commit -m "feat(config): validate settings and dump them with secrets redacted" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
  ```

### Task 7: Phase exit gate

**Files:** none new; fixes go to the files they concern.

- [x] **Step 1: Run the F2 exit checks in `backend/`**

  ```bash
  cargo build --workspace
  cargo fmt --all --check
  cargo clippy --workspace --all-targets --all-features -- -D warnings
  cargo test -p axon-http -p axon-config
  cargo test -p axon-core --test constructor_guard
  cargo check -p axon --no-default-features --features server
  cargo check -p axon --no-default-features --features cli
  cargo deny check
  ```

  Expected: every command exits 0; `cargo build --workspace` prints no warning. The workspace test suite is not rerun: F2 changes only these two crates and the guard, and `axon`, the only crate with tests that links them, gains no code.

- [x] **Step 2: Check the dependency tree**

  ```bash
  cargo tree --workspace -e features -i reqwest
  cargo tree --workspace -i aws-lc-rs
  cargo tree --workspace -i native-tls
  ```

  Expected: no `reqwest feature "blocking"` or `"cookies"` line; `reqwest` has `axon-http` as its only workspace dependent; the last two report no matching package.

- [x] **Step 3: Check the working tree**

  Run: `git status --short` from the repository root.
  Expected: clean; `backend/config/local.toml` does not exist in the repository (it is git-ignored).

- [x] **Step 4: Fix every issue found, then commit any fixes**

  Every issue found in this phase, minor ones included, is fixed here. Only an issue that cannot be fixed inside F2 goes to `docs/plans/2026-12-12-f2-configuration-and-http-deferred.md` (issue, why not now, trigger). F2 has no human checks, so no `-verification.md` is expected.

  Outcome: the branch review found raw `reqwest` paths that skipped redaction (`RequestBuilder::send`, `Client::execute`, the body readers and `error_for_status`), now disallowed in `clippy.toml` with `read_bytes`, `read_text` and `read_json` in their place (Task 2); `read_json` errors whose `serde_json` source quoted the body, now `HttpError::Decode` with only a position (Task 2); TLS handshake failures classed `Transient`, now `Permanent`, and more signed-URL and OAuth parameters to redact (Task 2); `reqwest`'s `blocking` and `cookies` features banned in `cargo deny` as well as the guard (Task 1); a misspelled variable named by a rebuilt name instead of the one set (Task 5); URLs with credentials or tokens in the dump, and secret parameters in the database URL (Task 6); and values echoed by unknown-variant errors, a byte order mark in a secrets or `__FILE` file, a `.` in a variable name, `AXON_` names in another case on Windows, and a non-Unicode path breaking the dump (Tasks 4 to 6). The deferred file holds the `humantime-serde` replacement (F4) and the OIDC issuer comparison without the trailing slash (F5). All exit checks above pass.

  Changed after the review, at the user's request (2026-12-12): the TLS provider is `aws-lc-rs`, not `ring`, because `rustls` 0.23.48 deprecates `ring` for lacking post-quantum key exchange. This replaces the `ring` decision, the `ring` Global Constraint and the `aws-lc-rs` checks above: `cargo tree -i ring` now prints nothing, and `deny.toml` bans `ring`.

## Risks and checks at task start

- **`rustls-platform-verifier` with extra roots (Task 1).** On Windows the verifier hands the chain to the OS with the extra root added; if it rejects the `rcgen` CA (for example over revocation data the test CA lacks), find out why before changing anything. Do not weaken the test or switch the root source; record the finding in this plan.
- **`tls_backend_preconfigured` (Task 1).** `reqwest` 0.13 takes the rustls `ClientConfig` (owned, not in an `Arc`) as `impl Any`. When the type does not match its own `rustls` version, `build()` fails with `"Unknown TLS backend passed to use_preconfigured_tls"` (checked in 0.13.5), which surfaces as `BuildError::Client` and fails every TLS test. Keep the workspace `rustls` on the 0.23 line `reqwest` uses, so `Cargo.lock` holds one `rustls`.
- **`reqwest::Client::default()` (Task 1).** `Default` calls `Client::new` inside `reqwest`, so clippy's `disallowed-methods` does not see it at the call site. The manifest rule (only `axon-http` depends on `reqwest`) and the narrow re-exports close that path; no other crate can name `reqwest::Client`.
- **Test hosts (Tasks 2 and 3).** `test_options()` uses `Native`, so on a host whose certificate store is empty (a minimal container) every wiremock test fails with `NoRootCertificates`, although they use plain HTTP. With the `system-proxy` feature, a machine with `HTTP_PROXY` set, or a Windows proxy whose bypass list does not cover `127.0.0.1`, may send the wiremock requests through the proxy. If either shows up, report it before changing anything; do not weaken a test. GitHub's runners have neither problem.
- **Duplicate versions (Tasks 1 to 3).** `rand`, `windows-sys` and `getrandom` may appear twice once `reqwest`, `rustls-platform-verifier` and `wiremock` are in the tree. Prefer a version that unifies; otherwise a `[bans] skip` with a reason.
