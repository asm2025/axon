# F6: API, Server and Worker Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Put F5's services behind HTTP: `axon-api` with every `/api/v1` endpoint, extractor, error code, rate limit and the OpenAPI description with Swagger UI; `axon-server` with the `api`, `worker` and `all` roles, TLS, the worker and its `audit_retention` task, graceful shutdown and `healthcheck`; the `axon serve` and `axon healthcheck` subcommands; `cargo xtask openapi` and the committed `backend/openapi.json`.

**Architecture:** The `/api/v1` wire types live in `axon-core::wire` (serde always, `utoipa` behind feature `openapi`), so F7's `axon-client` sends exactly what `axon-api` serves. `axon-api` is a thin layer: handlers parse wire types, call F5's `Users`, `Teams` and `Tokens` services with the `Principal` that an authentication middleware put in the request, and turn rows into wire types and errors into problem+json. Rate limiting runs in three places: per client IP before any credential is read, per IP again on sign-ins that would provision a new user and on the invite routes, and per user after authentication. `axon-server` is the composition root: it loads config, builds the pool and the services exactly as `axon-auth`'s crate doc says, serves the roles with `axum-server` (rustls on `aws-lc-rs` when TLS is on), runs the worker, and shuts everything down inside `server.shutdown_timeout`.

**Tech Stack:** Rust 1.100.1, `axum` 0.8, `axum-server` 0.9 (`tls-rustls-no-provider`), `tower` 0.5, `tower-http` 0.7, `tower_governor` 0.8 (no default features, `axum`), `utoipa` 6.0, `utoipa-axum` 0.3, `utoipa-swagger-ui` 10.0 (`axum`, `vendored`), `anyhow` 1.0, `tokio-util` 0.7, `tracing-subscriber` 0.3 (`env-filter`, `json`, `ansi` in `axon-server`), plus the F1–F5 stack.

**Spec:** `docs/contracts/02. Foundation.md`, phase F6: [Process roles](../contracts/02.%20Foundation.md#process-roles), [Worker](../contracts/02.%20Foundation.md#worker), [`axon-core`](../contracts/02.%20Foundation.md#axon-core) (the `wire` module), [`axon-api`](../contracts/02.%20Foundation.md#axon-api), [`axon-server`](../contracts/02.%20Foundation.md#axon-server), [`axon` (bin) and `axon-cli`](../contracts/02.%20Foundation.md#axon-bin-and-axon-cli), [`xtask`](../contracts/02.%20Foundation.md#xtask), [Testing](../contracts/02.%20Foundation.md#testing) (Identity's rate-limit item, `api_key` mode, Gateway tokens, Teams, Redaction, Worker), the F6 exit, and the F6 entry of [Risks and checks at phase start](../contracts/02.%20Foundation.md#risks-and-checks-at-phase-start). `docs/contracts/01. Vision and architecture.md`: [Crate dependencies](../contracts/01.%20Vision%20and%20architecture.md#crate-dependencies), [Identity and access](../contracts/01.%20Vision%20and%20architecture.md#identity-and-access). `backend/crates/auth/src/lib.rs`, section "What F6 wires at boot", is binding for Task 12.

**Prerequisite:** F5 is committed (`557378b`). As in F4 and F5, the user's environment sets `DATABASE_URL` to the `axon_test` master database of `#[sqlx::test]`; the executor never prints or passes its value (`test -n "$DATABASE_URL"` is the only check). F6 adds no query macro, so `backend/.sqlx/` does not change.

**Carried-over work:**

- `2026-12-12-f4-data-deferred.md`, "Bound `PgPool::close` at shutdown" (trigger F6): Task 12 (`Running::shutdown`, test `shutdown_is_bounded`). Resolved there.
- `2026-12-12-f4-data-deferred.md`, "Answer `DataError::LockContended`" (F6 part): Task 3 maps `ServiceError::Busy` to 503 `service_unavailable` with `Retry-After: 1` and adds it to contract 02's error table. Resolved there. With it every entry of that file is resolved, so Task 14 renames it to `-deferred-done.md`.
- `2026-12-12-f2-configuration-and-http-deferred.md`, "Handle the URL type's trailing slash" (F6 part): Task 10 builds the Swagger redirect with `Url::join`; Task 6 returns `web_url` and the issuer from `GET /api/v1/auth/config` without the trailing slash of a host-only URL, so 04's clients append paths to them as text. Tests `swagger_redirect_joins_a_host_only_public_url`, `auth_config_urls_have_no_trailing_slash`. Resolved there. The file keeps its open `aws-lc-sys` entry (03 I6, 04 C5), so it is not renamed.
- The F1 entry "Fail CI on an unresolved `clippy.toml` path" (03 I7) and the F2 entry "Build `aws-lc-sys`…" (03 I6, 04 C5) do not match F6.
- No `*-verification.md` or `*-verification-deferred.md` file exists. F6 creates `2026-12-13-f6-api-server-and-worker-verification.md` for its live checks (Task 14).

**Phase-start check (contract 02, risks): `utoipa` and the `Unknown` variants.** Settled on `utoipa-gen` 6.0.1: `enums.rs` drops every variant whose serde attributes include `skip`, `skip_serializing` or `skip_deserializing`. `#[serde(other, skip_serializing)] Unknown` therefore deserializes any unrecognized value as `Unknown`, never serializes it (serializing it is an error, which no server path reaches), and keeps it out of the schema. No hand-written schema is needed. Task 1's tests and Task 10's `openapi_has_no_unknown_values` pin it.

**Decisions made by this plan (review them before execution):**

- **`Busy` is 503.** `ServiceError::Busy` answers 503 `service_unavailable` with `Retry-After: 1`: the same request can succeed in a moment, and 503 with `Retry-After` is the retryable answer clients already handle. No new code. Contract 02's 503 row gets "or a lock kept changing".
- **Wire enums are separate from the domain enums.** `axon_core::{UserRole, UserStatus, TeamRole, AuditKind}` stay as they are (the database reads them). `wire` has its own `UserRole`, `UserStatus`, `TeamRole`, `AuthMode`, `AuditKind` and `ErrorCode`, each with `Unknown`; `From` maps domain to wire, `TryFrom` maps wire to domain and fails on `Unknown`, which a handler answers with 422 `validation_failed`. Both sides of each pair live in `axon-core`, so the impls do too, with exhaustive matches (a new domain variant does not compile until the wire enum has it), and a test checks that each pair spells every value alike.
- **Plain secrets on the wire are `wire::Secret`,** a transparent `String` newtype whose `Debug` prints `Secret([REDACTED])`: the token of `CreatedToken`, the code of `CreatedInvite` and of `InviteCodeRequest`.
- **Pages are concrete types** (`UserPage`, `AuditPage`), not a generic, so `flutter_rust_bridge` accepts them (contract 02, risks). Queries take `page` (default 1) and `page_size` (default 50); a handler refuses `page < 1`, `page_size` outside 1..=100, or a page whose offset does not fit an `i64` with 422 before the service sees it, because `axon-data` reports them as `InvalidPagination`, which the services would turn into a 500. The rule is not written twice: `axon-data` exports its `page::limit_offset` as `pub fn page_bounds(page: Pagination) -> Result<(i64, i64), DataError>` (`Pagination` is `emixdb`'s, so it cannot carry a method of ours), and the handler calls it.
- **Problem documents:** `Content-Type: application/problem+json`, fields `type` (`urn:axon:problem:<code>`), `title` (fixed English text per code), `status`, `code`, `request_id`, optional `detail` (only the fixed text of `ServiceError::Validation`), optional `teams` (the team ids of `sole_team_owner`). Every 401 carries `WWW-Authenticate: Bearer error="invalid_token"`; every 429 and 503 carries `Retry-After` in whole seconds (at least 1); `Unavailable` gives 5.
- **One normalizer catches the rest.** A layer rewrites any 4xx or 5xx response whose content type is not `application/problem+json` into a problem with the code of its status (a 408 becomes 504 `request_timeout`; any other 4xx without a code of its own becomes `bad_request`, any other 5xx `internal`), and `CatchPanicLayer` turns a panic into 500 `internal`. Handlers still use the wrapped extractors (`ApiJson`, `ApiPath`, `ApiQuery`), which map each axum rejection precisely: JSON syntax 400 `bad_request`, JSON shape 422 `validation_failed`, missing JSON content type 415, body over the limit 413, path and query 400. A rejection's text is never logged nor put in a problem: serde's messages quote the value they refused (`invalid type: string "…"`), which may be a code or a token. The log line names the rejection's kind only (`debug`, for example `json_data`).
- **The worker router gets the same outer layers** as the API (request id, trace span, normalizer, catch panic, `nosniff` and `no-store`), without CORS, limits or rate limits, so its `/ready` 503 is a problem with a request id too.
- **Limits are constants per route group.** `Limits { request_timeout: 30 s, body_limit: 64 KiB }` is applied to `/api/v1` as a group; contract 05 gives its front doors their own. Neither is a setting: contract 02's settings tree has no key for them. The timeout wraps the authentication middleware, so a sign-in waiting on userinfo or the pool is bounded by it too.
- **Request ids.** An incoming `x-request-id` of 1 to 64 characters from `[A-Za-z0-9._-]` is kept; anything else is replaced by a new UUIDv7. The response echoes it, and the trace span and every problem carry it.
- **Trace spans** record the method, the matched route template (never the raw URI, whose query may hold a token), the request id, the status and the latency. A request that matches no route records the route as `unmatched`. Headers and bodies are never recorded.
- **Client IP.** The peer address comes from `ConnectInfo<SocketAddr>`. The peer and every `X-Forwarded-For` entry are canonicalized first (`IpAddr::to_canonical`), so an IPv4 proxy seen through a dual-stack `[::]` listener as `::ffff:10.0.0.2` still matches `10.0.0.0/8`. When the peer is in `server.trusted_proxies`, `X-Forwarded-For` (all its values, comma-separated, in header order) is read from the right, skipping trusted addresses; the first untrusted address is the client. An entry that does not parse stops the walk and the last trusted hop is the client; when every entry is trusted, the leftmost is. A peer that is not trusted is the client, whatever the header says. `Forwarded` is not read. A request without `ConnectInfo` (only in-process tests that forget it) is keyed as `0.0.0.0`.
- **Rate-limit keys.** An IPv4 client is keyed by its address; an IPv6 client by its `/64`, since one host usually holds a whole `/64` and could otherwise spread its requests across addresses (`pub(crate) fn rate_key(ip: IpAddr) -> IpAddr`).
- **Where each limit applies.** The IP limit (`rate_limit.ip`) wraps `/api/v1`, `/v1`, `/api/openapi.json` and `/docs`, outside authentication; `/health` and `/ready` are not limited (container probes). The provisioning limit (`rate_limit.provisioning`, keyed by client IP) wraps the two invite routes and is also asked by `Authenticator::authenticate_gated` when a verified access token names a subject that has no user yet, the only path that provisions one (contract 02: the stricter limit is for "requests that provision a user"). A known user whose principal is not cached (its TTL ran out, the `LISTEN` task cleared the cache, the process restarted) is not gated: with the defaults (10 a minute, burst 5) every user behind one NAT would otherwise be refused at once after a restart. Its userinfo call stays bounded by the IP limit and the cache. A request the invite routes' layer already admitted is not charged a second time by the gate: the layer marks it with a `ProvisioningAdmitted` extension, and the middleware then passes a gate that always admits. The user limit (`rate_limit.user`, keyed by user id) runs after authentication. All three are `tower_governor` configurations; the provisioning one's limiter is shared by its layer and the gate. A limiter's period is `60 s / per_minute`, its burst `burst`. The server prunes them once a minute (`RateLimiters::retain_recent`).
- **Authentication is a middleware, the extractors read its result.** It reads the credential (on `/api/v1`: `Authorization: Bearer` only; on `/v1`: `Authorization: Bearer`, else `x-api-key`), calls the authenticator for the group, and stores the `Principal` in the request extensions, so the user limit can key on it. `Auth` yields that principal (pending or active), `ActiveUser` refuses pending (403 `account_pending`), `RequireAdmin` also refuses members (403 `forbidden`), `GatewayAuth` yields the principal of a `/v1` request. A missing or non-UTF-8 credential is 401 `unauthenticated`.
- **`Scope` exists for owned content (05 on).** `Scope` yields the personal `OwnerScope`; `TeamScope<R>` reads the route's `{id}`, answers 404 to a non-member and 403 to a member without role `R` (markers `TeamOwner`, `TeamMemberRole`), and builds `OwnerScope::team`, its only call site. F6's team routes do not use it: the `Teams` service already checks membership under its locks. It is tested through a `testkit` route.
- **Test routes are `testkit`-only and outside the spec.** `GET /v1/testkit/whoami` (`GatewayAuth`) and `GET /api/v1/testkit/teams/{id}/scope` (`TeamScope<TeamOwner>`) are mounted as plain axum routes only with feature `testkit`, never through the OpenAPI router, so the generated spec is the same with or without the feature.
- **Status codes of success.** `POST` that creates (`/tokens`, `/teams`, `/teams/{id}/invites`) is 201; `DELETE` and `PATCH .../members/{user_id}` are 204; the rest are 200 with a body.
- **`GET /api/v1/auth/config`** returns `web_url` and, in `oidc` mode, the issuer, each with the trailing `/` of a host-only URL removed; `audiences`, `scopes` and the three client ids (each optional) as configured. In `api_key` mode `oidc` is `null`.
- **The served spec is patched, the committed one is not.** The committed spec's OAuth2 scheme (`oidc`, authorization code with PKCE) names `https://idp.invalid/authorize` and `https://idp.invalid/token` and the default scopes. `GET /api/openapi.json` replaces both URLs with the discovery document's endpoints once `OidcDiscovery::loaded` has one, and the scopes with `auth.oidc.scopes`; until then, and in `api_key` mode, it serves the placeholders. A `bearer` scheme covers gateway tokens and the local key. The spec documents `/api/v1/*`, `/health` and `/ready`.
- **Swagger UI** is mounted at `/docs` in `development` and `qa` only, reading `/api/openapi.json`, with the web client id, PKCE on, and `oauth2RedirectUrl` = `server.public_url` joined with `docs/oauth2-redirect.html` when `public_url` is set.
- **Readiness.** API `/ready`: the pool gives a connection that answers `ping` within 2 s, and in `oidc` mode `OidcVerifier::is_ready`, and the `LISTEN` task is alive (`ListenerWatch::is_running`, F5's crate doc). Worker `/ready`: the ping only. Not ready is 503 `service_unavailable` with `Retry-After: 5`. Both return `{"status":"ok"}` when they pass; `/health` always does.
- **`AXON_ROLE`** is read by `axon-server` from the same variable map as the config: unset or empty is `all` in every environment, otherwise exactly `all`, `api` or `worker`; anything else fails startup with a message naming the variable.
- **Worker.** Each registered task runs in its own loop that tries `worker_tasks::claim` every `poll` (15 s in the server; tests pass less), outside any transaction. A claimed tick runs in a spawned task, so a panic is caught as `Failed`; `finish` records the outcome; the log line carries the task name, the duration, the outcome and the counts the task reports. On shutdown a loop stops claiming and waits for its running tick. A crashed tick is retried at the next interval because the claim already moved `next_run_at`. A `claim` or `finish` that fails (the database is down) is logged at `warn` with the task name and the loop goes on polling; nothing but the stop token ends a loop.
- **`audit_retention`** deletes `audit_log` rows with `occurred_at < now - audit.retention` (`AuditLog::delete_before`, the system clock), every `worker.audit_retention`.
- **Shutdown order.** On SIGTERM (Unix) or Ctrl-C: stop the HTTP listeners gracefully and stop the worker loops from claiming; wait for in-flight requests and running ticks; abort the JWKS refresh and limiter pruning tasks; `ListenerHandle::stop`; `PgPool::close`. The whole sequence shares one deadline, `server.shutdown_timeout`; a step that would pass it is abandoned with a `warn` (a tick still running is aborted through its `JoinHandle`, not left behind) and the process exits.
- **TLS** builds a `rustls::ServerConfig` with `builder_with_provider(aws_lc_rs::default_provider())` (no process-wide provider is installed), ALPN `h2` and `http/1.1`, from the PEM files of `server.tls`, and serves both the API and the worker listener with it. All listeners use `axum-server` (`bind` or `bind_rustls`) with `into_make_service_with_connect_info::<SocketAddr>()`.
- **`axon healthcheck`** loads the config like `serve`, picks the port of its role (`api_bind` for `all` and `api`, `worker_bind` for `worker`), connects to `127.0.0.1` (or `::1`) when the bind address is unspecified, and GETs `/health` over plain HTTP through `axon-http` with a 5 s timeout. With `server.tls.enabled` it exits 1 at once, saying the healthcheck is for containers where the server does not terminate TLS.
- **The binary stays free of tokio.** `axon_server::serve_main()` and `healthcheck_main()` build their own runtime and return `ExitCode`; errors print as `error: {error:#}` on stderr. Both end the runtime with `Runtime::shutdown_timeout(Duration::from_secs(1))`, never by dropping it, which waits for every task and could hold the process past `server.shutdown_timeout` after `Running::shutdown` has given up on one.
- **Tests wait for evictions.** The services evict a changed user from the principal cache only through `pg_notify` and the `LISTEN` task, so a request right after an approval, a disabling or a deletion may still see the cached principal. Every test step that follows such a change and expects its effect uses `TestApp::call_until` (Task 6), which repeats the request until the expected status comes back, for up to 2 s; a test never sleeps instead.
- **Logging** (`axon_server::init_tracing`): `tracing-subscriber`'s `fmt` with `EnvFilter` parsed from `log.level`, JSON or pretty per `log.format`. After it is up, `serve` logs the warnings of `LoadedConfig` and the redacted settings once.

## Global Constraints

- Every path below is relative to the repository root; every `cargo` command runs in `backend/`, every `git` command at the repository root.
- F1–F5 rules stand: dependencies declared once in `[workspace.dependencies]` with `"<major>.<minor>"` specs (`"0.<minor>"` for 0.x); internal crates added there by the change that first depends on them (`axon-api` here); workspace lints in every crate; `# Errors` sections and `#[must_use]` where clippy's pedantic set asks; scoped `#[expect(lint, reason = "…")]`, never `#[allow]`; no `unwrap`, `expect` or `panic!` outside tests; US English; Conventional Commits, each commit passing `-m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"`. Each commit first stages the paths of its task's **Files** list with `git add` (plus `backend/Cargo.lock` when a dependency changed); `git status --short` afterwards shows nothing of the task left unstaged.
- `cargo test` takes one name filter before `--`; several go after it: `cargo test -p axon-api --test api -- auth limits`.
- New workspace entries: `axum = "0.8"`, `axum-server = { version = "0.9", features = ["tls-rustls-no-provider"] }`, `tower = "0.5"`, `tower-http = "0.7"` (features per crate), `tower_governor = { version = "0.8", default-features = false, features = ["axum"] }`, `utoipa = { version = "6.0", features = ["uuid", "time"] }`, `utoipa-axum = "0.3"`, `utoipa-swagger-ui = { version = "10.0", features = ["axum", "vendored"] }`, `anyhow = "1.0"`, `tokio-util = "0.7"`, `http-body-util = "0.1"` (tests). `governor = "0.10"` only if `tower_governor` does not re-export what the gate needs. `time` gains `serde`, `formatting` and `parsing` in `axon-core`.
- `cargo tree --workspace -i ring` matches no package; `cargo deny check` passes (a new duplicate is aligned, else a `skip` with its reason, as in F4 and F5; `governor` brings `rand` 0.9 and `getrandom` 0.3 beside the tree's 0.10 and 0.4).
- **Dependency direction (01):** `axon-api` depends on `core`, `config`, `data`, `auth` (never `http` directly except through `auth`); `axon-server` on `core`, `config`, `http`, `data`, `auth`, `api`; `xtask` on `api`. `anyhow` only in `axon-server`, the `axon` bin and `xtask`.
- **`testkit` never reaches a release build.** `axon-api` has feature `testkit = ["axon-auth/testkit"]`; `axon-server` depends on `axon-api` without it, and the `axon` bin depends only on `axon-server` (and `axon-cli`), not on `axon-api`. `cargo tree -e normal,build,features -p axon --no-default-features --features server` and the same with `--features cli` list no `testkit`.
- **No secret in logs, spans, problems or `Debug`.** Credentials are read into `SecretString` and handed to `Credential::new` at once; every function that receives one has `#[instrument(skip_all)]` or no `instrument`. Problem bodies hold only fixed text.
- **`OwnerScope::team` is built only in `crates/api/src/auth/scope.rs`** (and in `axon-auth`); Task 6 narrows the `crates/api/src/` entry of `crates/core/tests/constructor_guard.rs` to that file.
- Tests: `axon-api`'s integration tests are one binary, `crates/api/tests/api/main.rs`, one module per area, using `axon_api::testkit::TestApp`; `axon-server`'s are one binary, `crates/server/tests/server/main.rs`. Database tests use `#[sqlx::test(migrator = "axon_data::MIGRATOR")]`. Tests run scoped: `cargo test -p axon-api --test api <module>`; the whole of a crate's binaries only in Task 14.

## Review Focus

- A page request out of range (`page=0`, `page_size=0`, `page_size=1000`, `page=18446744073709551615`) gets 422 `validation_failed`, never 500. Test: `page_bounds_are_422` (Task 8).
- A credential in `Authorization`, in `x-api-key` or in a query parameter (`?access_token=…`), or a secret inside a body that is refused, never appears in the log output, the span fields or a problem body. Tests: `logs_never_hold_credentials` (Task 4), `refused_bodies_are_not_echoed` (Task 9).
- A client that is not behind a trusted proxy and sends `X-Forwarded-For: 203.0.113.9` still has its own address counted, so it cannot spread its requests across forged addresses; nor can an IPv6 client by changing addresses inside its `/64`. Tests: `client_ip_resolution`, `rate_keys_group_ipv6_by_64`, `forged_forwarded_for_is_ignored` (Task 5).
- Users already known keep signing in when the principal cache is emptied, however many share one IP; only new subjects meet the provisioning limit, and an invite request is charged once. Tests: `known_users_are_not_gated`, `invite_routes_charge_once` (Task 6).
- The identity provider is down at boot: the server starts, `/ready` answers 503, and `/api/v1` requests with a JWT answer 503 with `Retry-After`, not 401, until the keys load. Test: `boots_without_the_identity_provider` (Task 12).
- A newer client sends an enum value this server does not know (`"role": "auditor"`): 422 `validation_failed`, not 400 or 500, and the user is unchanged. Test: `unknown_request_values_are_422` (Task 8).
- A tick that never finishes cannot hold the process past `server.shutdown_timeout`. Test: `shutdown_is_bounded` (Task 12).

## Out of scope (owned elsewhere)

- `docs/deployment.md` (DELETE bodies through the reverse proxy, the Swagger redirect to register) and `docs/security.md`: 03 I8 and F8.
- CI jobs, the smoke stack, the Dockerfiles and `stop_grace_period`: 03 I6 and I7. F6 runs the same checks locally in Task 14.
- `axon-client`: F7, which reuses `axon_api::testkit::TestApp`.
- Property tests of the auth path and the threat review: F8.
- Contract 05's front doors on `/v1/*`, which mount on `GatewayAuth` with their own `Limits`.

## File structure

```text
backend/
  Cargo.toml                         # new workspace entries; axon-api internal
  deny.toml                          # duplicates the new crates bring
  openapi.json                       # generated by `cargo xtask openapi`, committed
  crates/core/
    Cargo.toml                       # feature openapi = ["dep:utoipa"]; serde_json; time serde features
    src/lib.rs                       # pub mod wire
    src/ids.rs                       # ToSchema behind openapi
    src/wire/mod.rs                  # Secret, UnknownValue, re-exports
    src/wire/enums.rs                # UserRole, UserStatus, TeamRole, AuthMode, AuditKind, ErrorCode
    src/wire/account.rs              # AuthConfig, OidcConfig, User, Me, UserPage, UserDetail, UserPatch, queries, audit
    src/wire/teams.rs                # Team, TeamMembership, TeamDetail, TeamMember, invites, requests
    src/wire/tokens.rs               # Token, CreateTokenRequest, CreatedToken
    src/wire/problem.rs              # Problem, Health
    tests/wire.rs
  crates/data/src/
    lib.rs, page.rs                  # pub fn page_bounds
  crates/auth/src/
    authenticate.rs                  # authenticate_gated (known subjects first); AuthError::RateLimited in error.rs
    oidc/discovery.rs                # OidcDiscovery::loaded
    listener.rs                      # ListenerWatch
  crates/api/
    Cargo.toml                       # feature testkit
    src/lib.rs                       # router, worker_router, ApiParts, Api, Limits
    src/state.rs                     # ApiState, Readiness
    src/error.rs                     # ApiError, problem responses, mappings
    src/convert.rs                   # rows to wire, wire enums to domain
    src/input.rs                     # ApiJson, ApiPath, ApiQuery, PageParams
    src/layers/mod.rs                # request id, trace, headers, CORS, limits, normalizer, panics
    src/layers/client_ip.rs          # ClientIp, resolution
    src/layers/rate_limit.rs         # RateLimiters, key extractors, 429 problems
    src/auth/mod.rs                  # authentication middleware, credential reading
    src/auth/extract.rs              # Auth, ActiveUser, RequireAdmin, GatewayAuth
    src/auth/scope.rs                # Scope, TeamScope
    src/routes/{health,auth_config,me,tokens,admin,teams,invites}.rs
    src/openapi.rs                   # ApiDoc, document(), served spec, Swagger UI
    src/testkit.rs                   # TestApp, TestOptions, TestResponse, test routes
    tests/api/main.rs                # mod support, basics, layers, limits, auth, me_tokens, admin, teams, openapi, journey
  crates/server/
    Cargo.toml
    src/lib.rs                       # serve_main, healthcheck_main, serve, start, Running, ServerConfig
    src/role.rs                      # Role
    src/boot.rs                      # services, OIDC, api_key, ApiParts
    src/listen.rs                    # listeners, TLS
    src/worker.rs                    # Worker, TaskSpec, TaskReport, WorkerHandle
    src/audit_retention.rs
    src/healthcheck.rs
    src/logging.rs                   # init_tracing
    tests/server/main.rs             # mod support, worker, serve
  crates/core/tests/constructor_guard.rs  # the api entry narrowed to auth/scope.rs, its self-test too
  crates/axon/src/main.rs            # serve, healthcheck subcommands
  crates/axon/tests/cli.rs           # `serve` leaves unknown_argument_exits_2
  xtask/src/main.rs                  # openapi [--check]
docs/contracts/02. Foundation.md     # 503 row
docs/plans/2026-12-12-f4-data-deferred.md -> -deferred-done.md; 2026-12-12-f2-configuration-and-http-deferred.md
docs/plans/2026-12-13-f6-api-server-and-worker-verification.md
```

---

### Task 1: Wire types in `axon-core`

**Files:**

- Modify: `backend/Cargo.toml` (`utoipa` entry), `backend/crates/core/Cargo.toml` (`serde_json`; `time` with `serde`, `formatting`, `parsing`; optional `utoipa`; `[features] openapi = ["dep:utoipa"]`), `backend/crates/core/src/lib.rs` (`pub mod wire;`), `backend/crates/core/src/ids.rs` (`#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]`, `#[cfg_attr(feature = "openapi", schema(value_type = String, format = Uuid))]`)
- Create: `backend/crates/core/src/wire/{mod,enums,account,teams,tokens,problem}.rs`, `backend/crates/core/tests/wire.rs`

**Interfaces:**

- Produces (every type `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]` and `#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]`; query types also `IntoParams` behind the feature; no `deny_unknown_fields`; timestamps `time::OffsetDateTime` with `#[serde(with = "time::serde::rfc3339")]` or `::option`; field names as written, snake case):
  - `wire::Secret(String)`: `#[serde(transparent)]`, `pub fn new(String) -> Self`, `#[must_use] pub fn expose(&self) -> &str`, hand-written `Debug` printing `Secret([REDACTED])`, schema `String`.
  - `wire::UnknownValue` (`thiserror`, `"unknown value"`).
  - Enums, `#[serde(rename_all = "snake_case")]`, each ending in `#[serde(other, skip_serializing)] Unknown`: `UserRole { Admin, Member }`, `UserStatus { Pending, Active, Disabled }`, `TeamRole { Owner, Member }`, `AuthMode { Oidc, ApiKey }`, `AuditKind` (the 18 kinds of contract 02's audit list, in that order), `ErrorCode` (every code of contract 02's error table). `impl From<crate::UserRole> for UserRole` and `impl TryFrom<UserRole> for crate::UserRole` (`Error = UnknownValue`), likewise for `UserStatus`, `TeamRole` and `AuditKind` (the domain `AuditKind` of `identity.rs`), each an exhaustive `match`.
  - `account.rs`: `AuthConfig { mode: AuthMode, web_url: Option<String>, oidc: Option<OidcConfig> }`; `OidcConfig { issuer: String, audiences: Vec<String>, scopes: Vec<String>, web_client_id: Option<String>, app_client_id: Option<String>, cli_client_id: Option<String> }`; `User { id: UserId, display_name: String, email: Option<String>, email_verified: bool, role: UserRole, status: UserStatus, last_seen_at: Option<OffsetDateTime>, created_at: OffsetDateTime }`; `Me { user: User, teams: Vec<TeamMembership>, account_url: Option<String> }`; `DeleteMeRequest { confirm_display_name: String }`; `UserListQuery { search: Option<String>, status: Option<UserStatus>, page: Option<u64>, page_size: Option<u64> }`; `UserPage { items: Vec<User>, total: u64, page: u64, page_size: u64 }`; `UserDetail { user: User, teams: Vec<TeamMembership> }`; `UserPatch { role: Option<UserRole>, status: Option<UserStatus> }`; `AuditQuery { kind: Option<AuditKind>, from: Option<OffsetDateTime>, to: Option<OffsetDateTime>, user: Option<UserId>, page: Option<u64>, page_size: Option<u64> }`; `AuditEvent { id: AuditEventId, occurred_at: OffsetDateTime, kind: AuditKind, actor_id: UserId, subject_user_id: Option<UserId>, subject_team_id: Option<TeamId>, subject_id: Option<Uuid>, details: serde_json::Value }`; `AuditPage { items: Vec<AuditEvent>, total: u64, page: u64, page_size: u64 }`.
  - `teams.rs`: `Team { id: TeamId, name: String, created_at: OffsetDateTime }`; `TeamMembership { team: Team, role: TeamRole, invited_by: Option<UserId> }`; `TeamMember { user_id: UserId, display_name: String, email: Option<String>, status: UserStatus, role: TeamRole, joined_at: OffsetDateTime }`; `TeamDetail { team: Team, role: TeamRole, members: Vec<TeamMember> }`; `CreateTeamRequest { name: String }`; `RenameTeamRequest { name: String }`; `DeleteTeamRequest { confirm_name: String }`; `Invite { id: TeamInviteId, team_id: TeamId, email: Option<String>, created_by: UserId, expires_at: OffsetDateTime, created_at: OffsetDateTime }`; `CreateInviteRequest { email: Option<String> }`; `CreatedInvite { invite: Invite, code: Secret }`; `InviteCodeRequest { code: Secret }`; `InvitePreview { team_id: TeamId, team_name: String, expires_at: OffsetDateTime }`; `SetMemberRoleRequest { role: TeamRole }`.
  - `tokens.rs`: `Token { id: GatewayTokenId, name: String, prefix: String, expires_at: Option<OffsetDateTime>, last_used_at: Option<OffsetDateTime>, created_at: OffsetDateTime }`; `CreateTokenRequest { name: String, expires_at: Option<OffsetDateTime> }`; `CreatedToken { token: Token, secret: Secret }`.
  - `problem.rs`: `Problem { #[serde(rename = "type")] kind: String, title: String, status: u16, code: ErrorCode, request_id: Option<String>, detail: Option<String>, teams: Option<Vec<TeamId>> }` (optional fields `skip_serializing_if = "Option::is_none"`); `Health { status: String }`.

- [ ] **Step 1: Write the failing tests in `crates/core/tests/wire.rs`**
  - `unknown_enum_values_read_as_unknown`: `"auditor"` as `UserRole`, `"archived"` as `UserStatus`, `"future_kind"` as `AuditKind`, `"teapot"` as `ErrorCode` each deserialize to `Unknown`.
  - `unknown_is_never_written`: `serde_json::to_string(&UserRole::Unknown)` is `Err`.
  - `known_values_round_trip`: every variant but `Unknown` of each enum survives `to_string` then `from_str`, and `UserRole::Admin` is written `"admin"`, `AuthMode::ApiKey` `"api_key"`, `ErrorCode::LastTeamOwner` `"last_team_owner"`.
  - `request_values_convert_or_refuse_unknown`: `axon_core::UserRole::try_from(wire::UserRole::Member)` is `Ok(Member)`; `Unknown` gives `Err(UnknownValue)`.
  - `wire_enums_spell_like_the_domain_enums`: for every value of each pair (`UserRole`, `UserStatus`, `TeamRole`, and the 18 audit kinds of contract 02 listed in the test), `axon_core::<Enum>::from_str(name)` converted with `From` serializes as `"<name>"`, and the wire value parsed from `"<name>"` converts back with `TryFrom` to the same domain value.
  - `secrets_are_redacted_in_debug`: `format!("{:?}", CreatedToken { …, secret: Secret::new("axk_SECRET…".into()) })` lacks `SECRET`; the JSON holds it as a plain string.
  - `timestamps_are_rfc3339`: a `Token` with `created_at = 2026-12-13T10:00:00Z` serializes `"created_at":"2026-12-13T10:00:00Z"`.
  - `responses_ignore_unknown_fields`: a `User` JSON with an extra `"nickname"` field deserializes.

- [ ] **Step 2: Run them to see them fail**

  Run: `cargo test -p axon-core --test wire`
  Expected: compile errors (no `wire` module).

- [ ] **Step 3: Implement the `wire` module as listed in Interfaces**

- [ ] **Step 4: Run the tests and the feature build**

  Run: `cargo test -p axon-core && cargo check -p axon-core --features openapi && cargo clippy -p axon-core --all-targets --all-features -- -D warnings`
  Expected: all pass (the constructor guard included).

- [ ] **Step 5: Commit**

  `git add backend/Cargo.toml backend/Cargo.lock backend/crates/core && git commit -m "feat(core): add the /api/v1 wire types" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"`

---

### Task 2: What `axon-auth` must add for F6

**Files:**

- Modify: `backend/crates/auth/src/error.rs`, `authenticate.rs`, `oidc/discovery.rs`, `listener.rs`, `lib.rs` (re-export `ListenerWatch`; the "What F6 wires" section names `authenticate_gated`, says the gate is for unknown subjects only, and has readiness report `ListenerWatch::is_running` in place of `ListenerHandle::is_running`)
- Test: `backend/crates/auth/tests/services/identity.rs`, `cache_listener.rs`; `backend/crates/auth/tests/verifier.rs`

**Interfaces:**

- Produces:
  - `AuthError::RateLimited { retry_after: std::time::Duration }` (`"too many sign-ins; try again later"`).
  - `pub async fn authenticate_gated(&self, credential: &Credential, group: RouteGroup, gate: &(dyn Fn() -> Result<(), Duration> + Send + Sync)) -> Result<Principal, AuthError>`: the gate is called at most once, only when a verified access token's subject misses the principal cache and `users::find_by_subject` finds no user for it, before userinfo and before the insert; `Err(wait)` returns `RateLimited { retry_after: wait }`. `load` therefore reads the user by subject before `read_sign_in` (today it reads after), then calls `update_known` or, once the gate admits, `provision`; a provisioning race is still settled by `provision`'s `ON CONFLICT`. `authenticate` calls `authenticate_gated` with a gate that always admits.
  - `OidcDiscovery::loaded(&self) -> Option<&DiscoveryDocument>`: the document if fetched, never fetching.
  - `ListenerHandle::watch(&self) -> ListenerWatch`; `#[derive(Clone, Debug)] pub struct ListenerWatch` (holds the task's `tokio::task::AbortHandle`) with `#[must_use] pub fn is_running(&self) -> bool`.

- [ ] **Step 1: Write the failing tests**
  - `identity::the_gate_is_asked_only_for_an_unknown_subject`: a counting gate; a first JWT request of a new subject asks it once; a second request of the same subject (cached) does not; after `cache.clear()`, a third request of that subject (known, not cached) does not either, and still answers; a gateway token and a malformed JWT never ask it.
  - `identity::a_refused_gate_provisions_nobody`: gate returns `Err(Duration::from_secs(7))` → `RateLimited { retry_after: 7 s }`, `users` has no row for that subject, and the test issuer counted no userinfo request.
  - `verifier::loaded_is_none_until_the_document_is_fetched`: `None` after `new`, `Some` with the test issuer's `token_endpoint` after `document().await`.
  - `cache_listener::a_watch_sees_the_listener_stop`: `watch().is_running()` is true after `spawn_listener`, false after `stop().await`.

- [ ] **Step 2: Run them to see them fail**

  Run: `cargo test -p axon-auth --test services -- identity cache_listener && cargo test -p axon-auth --test verifier loaded`
  Expected: compile errors.

- [ ] **Step 3: Implement the four additions in the files above**

- [ ] **Step 4: Run the tests**

  Run: the commands of Step 2, then `cargo clippy -p axon-auth --all-targets --all-features -- -D warnings`.
  Expected: pass.

- [ ] **Step 5: Commit**

  `git commit -m "feat(auth): gate sign-ins of new subjects and expose the discovery and listener state"` (with the co-author line).

---

### Task 3: `axon-api` foundation: errors, input, health, router skeleton

**Files:**

- Modify: `backend/Cargo.toml` (`axum`, `tower`, `tower-http`, `utoipa-axum`, `anyhow`, `http-body-util`; `axon-api = { path = "crates/api" }`), `backend/crates/api/Cargo.toml` (dependencies `axon-core` with `openapi`, `axon-config`, `axon-data`, `axon-auth`, `axum`, `tower`, `tower-http` with `cors`, `request-id`, `trace`, `timeout`, `limit`, `set-header`, `catch-panic`, `util`, `utoipa`, `utoipa-axum`, `serde`, `serde_json`, `secrecy`, `sqlx`, `thiserror`, `time`, `tokio`, `tracing`, `uuid`; feature `testkit = ["axon-auth/testkit"]`; dev-dependencies `axon-api` with `testkit`, `http-body-util`, `tokio` with `macros`, `rt-multi-thread`, `test-util`), `backend/crates/data/src/page.rs` and `lib.rs` (`limit_offset` becomes `pub fn page_bounds`, re-exported at the crate root; its unit tests move with it), `docs/contracts/02. Foundation.md` (503 row: "…the database is unreachable, the pool timed out, or a lock kept changing (`Retry-After: 1`)…")
- Create: `src/{lib,state,error,convert,input}.rs`, `src/routes/health.rs`, `tests/api/{main,support,basics}.rs`

**Interfaces:**

- Produces:
  - `pub struct ApiError { status: StatusCode, code: ErrorCode, detail: Option<&'static str>, teams: Option<Vec<TeamId>>, retry_after: Option<Duration> }` with `impl IntoResponse` (problem+json, `WWW-Authenticate` on 401, `Retry-After` on 429 and 503; `request_id` filled from the `x-request-id` request header through a request extension set by the request-id layer of Task 4, `None` until then) and `pub fn new(code: ErrorCode) -> Self` (status and title from the code).
  - `impl From<AuthError> for ApiError` and `impl From<ServiceError> for ApiError`, exactly:

    | Error                                                                                  | Status, code                                                                                                         |
    | -------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------- |
    | `AuthError::Unauthenticated(_)`                                                        | 401 `unauthenticated`                                                                                                |
    | `GatewayTokenNotAllowed`                                                               | 403 `gateway_token_not_allowed`                                                                                      |
    | `AccountPending`, `AccountDisabled` (both enums)                                       | 403 `account_pending`, `account_disabled`                                                                            |
    | `RateLimited { retry_after }`                                                          | 429 `rate_limited`, `Retry-After` = ceil seconds, at least 1                                                         |
    | `Unavailable` (both enums)                                                             | 503 `service_unavailable`, `Retry-After: 5`                                                                          |
    | `ServiceError::Busy`                                                                   | 503 `service_unavailable`, `Retry-After: 1`                                                                          |
    | `Forbidden`, `NotFound`, `Conflict`, `LastAdmin`, `LastTeamOwner`, `TokenLimitReached` | 403 `forbidden`, 404 `not_found`, 409 `conflict`, 409 `last_admin`, 409 `last_team_owner`, 409 `token_limit_reached` |
    | `SoleTeamOwner { teams }`                                                              | 409 `sole_team_owner`, `teams` set                                                                                   |
    | `Validation(text)`                                                                     | 422 `validation_failed`, `detail` = text                                                                             |
    | `InviteInvalid`                                                                        | 422 `invite_invalid`                                                                                                 |
    | `Internal(_)`, `Code(_)` (both enums)                                                  | 500 `internal`; the source is logged at `error` with the request id, never put in the body                           |

  - `pub(crate) struct ApiJson<T>(pub T)`, `ApiPath<T>`, `ApiQuery<T>`: axum's extractors with rejections mapped as the decisions say. `pub(crate) struct PageParams { page: u64, page_size: u64 }` with `fn from_query(page: Option<u64>, page_size: Option<u64>) -> Result<Pagination, ApiError>` (defaults 1 and 50; 422 `validation_failed` whenever `axon_data::page_bounds` refuses the page: `page` 0, `page_size` outside 1..=100, or an offset `(page - 1) * page_size` past `i64::MAX`).
  - `pub struct Readiness { pool: PgPool, verifier: Option<Arc<OidcVerifier>>, listener: Option<ListenerWatch> }` with `pub async fn check(&self) -> Result<(), ApiError>`.
  - `pub struct ApiParts { pub settings: Arc<Settings>, pub environment: Environment, pub pool: PgPool, pub authenticator: Arc<Authenticator>, pub users: Users, pub teams: Teams, pub tokens: Tokens, pub verifier: Option<Arc<OidcVerifier>>, pub discovery: Option<Arc<OidcDiscovery>>, pub listener: Option<ListenerWatch> }`; `pub struct Api { pub router: Router, pub limiters: RateLimiters }` (Task 5 fills `RateLimiters`); `pub fn router(parts: ApiParts) -> Result<Api, ApiBuildError>`; `pub fn worker_router(pool: PgPool) -> Router` (`/health`, `/ready` with the ping only; Task 4 gives it the outer layers named in the decisions). `ApiBuildError` (`thiserror`): a CORS origin or a limiter that cannot be built, with fixed text.
  - `pub(crate) struct ApiState(Arc<ApiParts>)` (`Clone`), the router state.
  - Routes are registered through `utoipa_axum::router::OpenApiRouter<ApiState>` with `routes!`, so each handler's `#[utoipa::path]` lands in the spec; Task 10 completes the document.

- [ ] **Step 1: Write the failing tests**
  - Unit, `src/error.rs`: `service_errors_have_their_status_and_code` and `auth_errors_have_their_status_and_code` (the table above, one assertion per row, including the headers); `internal_errors_say_nothing_but_the_request_id` (body has only `type`, `title`, `status`, `code`, `request_id`).
  - Unit, `src/input.rs` (a small router of test handlers): `malformed_json_is_400`, `json_of_the_wrong_shape_is_422`, `missing_json_content_type_is_415`, `a_bad_path_id_is_400`, `a_bad_query_is_400`, `page_params_default_and_bound`.
  - `tests/api/basics.rs`: `health_answers_ok` (`{"status":"ok"}`); `ready_is_503_while_the_database_is_down` (pool from `PgPoolOptions::new().acquire_timeout(1 s).connect_lazy("postgres://127.0.0.1:1/none")`, `Retry-After: 5`); `ready_is_503_until_the_keys_load` (`#[sqlx::test]`, `oidc` mode, verifier never refreshed); `unknown_paths_and_methods_are_problems` (`GET /api/v1/nope` 404 `not_found`, `PUT /health` 405 `method_not_allowed`, both `application/problem+json`); `panics_become_internal`.

  `tests/api/support.rs` holds what the binary shares; until Task 6's `TestApp`, it builds `ApiParts` directly from `axon_auth::testkit` and `PgPool`.

- [ ] **Step 2: Run them to see them fail**

  Run: `cargo test -p axon-api --lib && cargo test -p axon-api --test api basics`
  Expected: compile errors. After the `page_bounds` change, `cargo test -p axon-data --lib page` passes as before.

- [ ] **Step 3: Implement `error.rs`, `input.rs`, `state.rs`, `routes/health.rs`, `router`, `worker_router`, the fallback, the 405 handler, the normalizer and `CatchPanicLayer`; edit the contract's 503 row**

- [ ] **Step 4: Run the tests**

  Run: the commands of Step 2, `cargo clippy -p axon-api --all-targets --all-features -- -D warnings`.
  Expected: pass.

- [ ] **Step 5: Commit**

  `git commit -m "feat(api): add problem+json errors, input extractors and health routes"`.

---

### Task 4: Middleware: request ids, tracing, headers, CORS, limits

**Files:**

- Create: `backend/crates/api/src/layers/mod.rs`, `backend/crates/api/tests/api/layers.rs`
- Modify: `src/lib.rs` (apply the stack), `src/error.rs` (read the request id)

**Interfaces:**

- Produces: `pub struct Limits { pub request_timeout: Duration, pub body_limit: usize }` with `pub const API: Limits` (30 s, 65_536 bytes); `pub(crate) fn apply_limits(router: Router<S>, limits: Limits) -> Router<S>` (`DefaultBodyLimit::max`, `TimeoutLayer::with_status_code(StatusCode::GATEWAY_TIMEOUT)`; applied after the authentication `route_layer` of Task 6, so the timeout wraps it); `pub(crate) fn common_layers(router: Router) -> Router` applying, outermost first: request-id sanitize and set (UUIDv7, `x-request-id`), propagate, trace span, normalizer, catch panic, `X-Content-Type-Options: nosniff` and `Cache-Control: no-store` (overriding), used by `worker_router` as is; `pub(crate) fn outer_layers(router: Router, settings: &Settings) -> Result<Router, ApiBuildError>`: `common_layers` plus, innermost, CORS (`Settings::cors_origins`; methods `GET POST PATCH DELETE`; headers `authorization`, `content-type`, `x-api-key`, `x-request-id`; exposed `x-request-id`, `retry-after`; no credentials; max age 600 s).

- [ ] **Step 1: Write the failing tests in `tests/api/layers.rs`**
  - `request_ids_are_kept_or_made`: `x-request-id: abc-123` comes back; none sent gives a UUID; the problem of a 404 carries the same id as the header.
  - `invalid_request_ids_are_replaced`: 65 characters, a space, or `ü` are replaced.
  - `api_responses_are_nosniff_and_no_store`: on `/health` and on a 404 problem.
  - `worker_answers_problems_too`: `worker_router` over the unreachable pool of `ready_is_503_while_the_database_is_down`: `/ready` is 503 `application/problem+json` with a `request_id` equal to the `x-request-id` header, and `nosniff`; `GET /nope` is a 404 problem.
  - `cors_allows_the_web_origin_without_credentials`: preflight from `server.web_url`'s origin returns that origin, no `access-control-allow-credentials`.
  - `cors_refuses_other_origins`: no `access-control-allow-origin`.
  - `slow_requests_get_504` and `large_bodies_get_413`: a test router under `apply_limits(Limits { request_timeout: 50 ms, body_limit: 16 })`: a handler sleeping 200 ms gives 504 `request_timeout`; a 17-byte JSON body gives 413 `payload_too_large`.
  - `logs_never_hold_credentials`: a `tracing` subscriber at `TRACE` writing to a buffer, installed with `tracing::subscriber::set_default` on the test's current-thread runtime; requests carrying `Authorization: Bearer <s1>`, `x-api-key: <s2>` and `?access_token=<s3>` to `/api/v1/me` (a matched route; 401) and to `/api/v1/nope`; the buffer holds the route template `/api/v1/me`, the route `unmatched`, and both request ids, and none of `s1`, `s2`, `s3`, nor the raw path `/api/v1/nope`.

- [ ] **Step 2: Run them to see them fail**

  Run: `cargo test -p axon-api --test api layers`
  Expected: FAIL (headers missing, ids not sanitized, 408 instead of 504).

- [ ] **Step 3: Implement `layers/mod.rs` and wire it into `router`**

- [ ] **Step 4: Run the tests** (Step 2's command, then `--test api basics`). Expected: pass.

- [ ] **Step 5: Commit**

  `git commit -m "feat(api): add request ids, redacted spans, security headers, CORS and limits"`.

---

### Task 5: Client IP and the IP and provisioning rate limits

**Files:**

- Create: `backend/crates/api/src/layers/{client_ip,rate_limit}.rs`, `backend/crates/api/tests/api/limits.rs`
- Modify: `backend/Cargo.toml` (`tower_governor`, maybe `governor`), `backend/deny.toml`, `crates/api/Cargo.toml`, `src/lib.rs`

**Interfaces:**

- Produces:
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub(crate) struct ClientIp(pub IpAddr)`, set as a request extension by a layer; `pub(crate) fn resolve_client_ip(peer: IpAddr, forwarded_for: &[&str], trusted: &[IpNet]) -> IpAddr` (the walk of the decisions, canonical addresses in and out); `pub(crate) fn rate_key(ip: IpAddr) -> IpAddr` (IPv4 as is, IPv6 masked to its `/64`).
  - `#[derive(Clone)] pub struct RateLimiters { … }` with `pub fn retain_recent(&self)`; `pub(crate) fn ip_layer`, `provisioning_layer`, `user_layer` (key extractors `ClientIpKey`, keyed by `rate_key`, and `UserKey`, the latter reading the `Principal` extension of Task 6); `provisioning_layer` inserts the `ProvisioningAdmitted` extension into each request it lets through; `pub(crate) fn provisioning_gate(&self, ip: IpAddr) -> Result<(), Duration>` (keyed by `rate_key` too). Every 429 is the problem `rate_limited` with `Retry-After` from the limiter's wait time.

- [ ] **Step 1: Write the failing tests**
  - Unit `client_ip_resolution`, table over `resolve_client_ip`: untrusted peer with a header → peer; trusted peer, `"203.0.113.9"` → that; trusted peer, `"198.51.100.7, 10.0.0.2"` with `10.0.0.0/8` trusted → `198.51.100.7`; trusted peer, header missing → peer; trusted peer, `"garbage, 10.0.0.2"` → `10.0.0.2`; trusted peer, `"10.0.0.3, 10.0.0.2"` (every entry trusted) → `10.0.0.3`; two header values `"198.51.100.7"` and `"10.0.0.2"` read as one list → `198.51.100.7`; peer `::ffff:10.0.0.1` with `10.0.0.0/8` trusted and `"203.0.113.9"` → `203.0.113.9`; entry `::ffff:203.0.113.9` → `203.0.113.9`; IPv6 peer and entries.
  - Unit `rate_keys_group_ipv6_by_64`: `2001:db8:1:2::1` and `2001:db8:1:2:ffff::9` give one key, `2001:db8:1:3::1` another; `192.0.2.1` is its own key.
  - `limits::forged_forwarded_for_is_ignored`: `rate_limit.ip` burst 1, no trusted proxy; two requests from peer `192.0.2.1` with different `X-Forwarded-For` values: the second is 429.
  - `limits::health_is_not_rate_limited`: burst 1, five `/health` requests all 200.

- [ ] **Step 2: Run them to see them fail**

  Run: `cargo test -p axon-api --lib -- client_ip rate_keys && cargo test -p axon-api --test api limits`
  Expected: compile errors.

- [ ] **Step 3: Implement the two modules; wire the IP layer onto the groups the decisions name; add the `deny.toml` skips `cargo deny check` asks for, each with its reason**

- [ ] **Step 4: Run the tests and `cargo deny check`**. Expected: pass.

- [ ] **Step 5: Commit**

  `git commit -m "feat(api): limit requests per client IP behind trusted proxies"`.

---

### Task 6: Authentication, extractors, auth config, `GET /me` and the test kit

**Files:**

- Create: `backend/crates/api/src/auth/{mod,extract,scope}.rs`, `src/routes/{auth_config,me}.rs`, `src/testkit.rs`, `tests/api/auth.rs`
- Modify: `src/lib.rs`, `src/convert.rs`, `tests/api/support.rs` (use `TestApp`), `backend/crates/core/tests/constructor_guard.rs` (`crates/api/src/` becomes `crates/api/src/auth/scope.rs`; in the self-test `guard_allows_owning_crates_comments_and_test_code`, the allowed fixture path `crates/api/src/extract.rs` becomes `crates/api/src/auth/scope.rs`, and `guard_flags_lint_names_and_direct_calls_outside_allowed_crates` gains one assertion: the same `expect` in `crates/api/src/auth/extract.rs` is a violation)

**Interfaces:**

- Consumes: `Authenticator::authenticate_gated`, `RateLimiters::provisioning_gate` (Tasks 2, 5).
- Produces:
  - `pub(crate) async fn authenticate(group: RouteGroup, …)` middleware inserting `Principal`; `/api/v1` routes other than `auth/config` sit behind it with `RouteGroup::Api`, `/v1` behind it with `RouteGroup::Gateway`; the user layer runs inside it. It passes `authenticate_gated` the gate `|| limiters.provisioning_gate(client_ip)`, or one that always admits when the request carries `ProvisioningAdmitted`.
  - Extractors (`FromRequestParts<ApiState>`, rejection `ApiError`): `pub struct Auth(pub Principal)`, `ActiveUser(pub Principal)`, `RequireAdmin(pub Principal)`, `GatewayAuth(pub Principal)`, `Scope(pub OwnerScope)`, `TeamScope<R: NeededTeamRole>(pub OwnerScope, PhantomData<R>)` with markers `TeamOwner`, `TeamMemberRole` (`trait NeededTeamRole { const ROLE: TeamRole; }`). `TeamScope` reads `teams::member_role` with a pooled connection.
  - `GET /api/v1/auth/config` (no auth) → `wire::AuthConfig`; `GET /api/v1/me` (`Auth`) → `wire::Me` (`account_url` from `auth.oidc.account_url` in `oidc` mode).
  - `convert.rs`: `user(&UserRow) -> wire::User`, `membership(&Membership) -> wire::TeamMembership`, `team(&TeamRow) -> wire::Team`, `without_root_slash(&Url) -> String`.
  - `testkit` (feature): `pub struct TestOptions { pub mode: AuthMode, pub environment: Environment, pub rate_limit: RateLimitSettings, pub bootstrap_email: Option<String>, pub trusted_proxies: Vec<IpNet>, pub web_url: Option<Url>, pub public_url: Option<Url> }` with `Default` (`oidc`, `development`, limits high enough never to trip, `web_url` `https://web.test`); `pub struct TestApp { pub router: Router, pub pool: PgPool, pub issuer: TestIssuer, pub clock: Arc<ManualClock>, pub limiters: RateLimiters, pub cache: Arc<PrincipalCache> }`; `pub async fn start(pool: PgPool, options: TestOptions) -> Result<TestApp, TestkitError>` (the verifier refreshed, the clock a `ManualClock` at `t0`, the listener spawned; in `api_key` mode the local key from `axon_auth::testkit::auth_settings`); `#[must_use] pub fn local_key(&self) -> Option<&str>` (the local key in `api_key` mode, `None` in `oidc` mode); `pub fn token(&self, subject: &str, email: Option<&str>, verified: bool) -> Result<String, TestkitError>` (issued at `clock.now()`, so a test that moves the clock still signs in); `pub async fn call(&self, method: Method, path: &str, bearer: Option<&str>, body: Option<Value>) -> TestResponse`, `call_from(&self, peer: IpAddr, request: Request<Body>) -> TestResponse`, and `pub async fn call_until(&self, expected: StatusCode, method: Method, path: &str, bearer: Option<&str>, body: Option<Value>) -> TestResponse` (repeats `call` every 20 ms until the status is `expected`, for up to 2 s, and returns the last response, so the assertion that follows reports what came back); `pub struct TestResponse { pub status: StatusCode, pub headers: HeaderMap, pub body: Value }` (`Value::Null` for an empty body). Every request gets `ConnectInfo(127.0.0.1:40000)` unless `call_from` names a peer. The test routes `GET /v1/testkit/whoami` (→ `wire::User` of the `GatewayAuth` principal) and `GET /api/v1/testkit/teams/{id}/scope` (`TeamScope<TeamOwner>`, → `{"owner": <uuid>}`) are mounted only under the feature.

- [ ] **Step 1: Write the failing tests in `tests/api/auth.rs`** (`#[sqlx::test]`)
  - `auth_config_in_each_mode`: `oidc` lists the issuer, audiences, scopes, `web_client_id`; `api_key` has `oidc: null`; `mode` values `"oidc"`, `"api_key"`.
  - `auth_config_urls_have_no_trailing_slash`: `web_url` `https://web.test` and a host-only issuer come back without a final `/`.
  - `a_new_user_is_pending_and_reaches_only_me`: a JWT of a new subject: `GET /me` 200 with `status: "pending"`; the scope test route 403 `account_pending` (`TeamScope` requires an active user before it looks at membership).
  - `missing_or_bad_credentials_are_401`: no header, `Bearer` with garbage, `Basic …`: 401 `unauthenticated` with `WWW-Authenticate: Bearer error="invalid_token"`.
  - `x_api_key_is_read_only_on_v1`: in `api_key` mode, `local_key()` in `x-api-key` on `/api/v1/me` is 401, on `/v1/testkit/whoami` 200.
  - `gateway_tokens_are_refused_on_api_v1`: 403 `gateway_token_not_allowed` in `oidc` mode, 401 `unauthenticated` in `api_key` mode.
  - `gateway_tokens_work_on_v1_from_either_header`: a token created through `axon_auth::Tokens` for an active user; `Authorization` and `x-api-key` both 200.
  - `api_key_mode_end_to_end`: the local key on `/api/v1/me` gives the local admin; a wrong key of the same length 401; a JWT from the test issuer 401.
  - `pending_users_are_refused_on_v1`: 403 `account_pending`.
  - `team_scope_needs_membership_and_role`: non-member 404 `not_found`, member 403 `forbidden`, owner 200 with the team's id as owner.
  - `the_user_limit_applies_after_authentication`: `rate_limit.user` burst 1, two `GET /me` of one user: second 429; another user's first request 200.
  - `sign_ins_are_limited_like_provisioning`: `rate_limit.provisioning` burst 1; two new subjects from one IP: the second 429, and no user row for it.
  - `known_users_are_not_gated`: `rate_limit.provisioning` burst 1 and a period of a minute; three users signed in from three IPs; `app.cache.clear()`; each of them calls `GET /me` from one shared IP: all three 200.
  - `invite_routes_charge_once`: `rate_limit.provisioning` burst 1; a new subject's first request is `POST /invites/inspect` with a bad code: 422 `invite_invalid` (the layer admitted it and the gate did not charge it again), and the user row exists.
  - `limits::ip_limit_applies_before_credentials` (in `tests/api/limits.rs`; `oidc` mode, `rate_limit.ip` burst 1; after setup the test calls `app.pool.close()` and drops the future without awaiting it: sqlx marks the pool closed at the call, while awaiting would wait for the connection the `LISTEN` task holds): a `/v1/testkit/whoami` request with an `axk_` credential of the right shape gets 503 (it reached the database); the next one gets 429 with `Retry-After`, without touching it.

- [ ] **Step 2: Run them to see them fail**

  Run: `cargo test -p axon-api --test api -- auth limits`
  Expected: compile errors.

- [ ] **Step 3: Implement the middleware, extractors, the two routes, `convert.rs`'s first functions, `testkit.rs`; narrow the constructor guard**

- [ ] **Step 4: Run the tests**, plus `cargo test -p axon-core --test constructor_guard` (the narrowed rule and its updated self-tests) and the `basics`, `layers` modules. Expected: pass.

- [ ] **Step 5: Commit**

  `git commit -m "feat(api): authenticate requests and add auth config, me and the test kit"`.

---

### Task 7: `DELETE /me` and gateway tokens

**Files:**

- Create: `backend/crates/api/src/routes/tokens.rs`, `tests/api/me_tokens.rs`
- Modify: `src/routes/me.rs`, `src/convert.rs` (`token(&TokenRow) -> wire::Token`), `src/lib.rs`

**Interfaces:**

- Produces: `DELETE /api/v1/me` (`ActiveUser`, body `DeleteMeRequest`) → 204 via `Users::delete_me`; `GET /api/v1/tokens` (`ActiveUser`) → `Vec<wire::Token>`; `POST /api/v1/tokens` (`ActiveUser`, `CreateTokenRequest`) → 201 `CreatedToken`; `DELETE /api/v1/tokens/{id}` (`ActiveUser`) → 204.

- [ ] **Step 1: Write the failing tests in `tests/api/me_tokens.rs`**
  - `tokens_are_shown_once_and_listed_without_secret`: the 201 body's `secret` has length 47 and starts `axk_`; `GET /tokens` lists `prefix` (12 characters, the secret's first 12) and no field holds the secret; `gateway_tokens.token_hash` (runtime query) is not the secret's bytes.
  - `token_cap_is_409`: after 50 creations, the 51st is 409 `token_limit_reached`.
  - `revoked_and_expired_tokens_fail_at_once`: revoke → next `/v1/testkit/whoami` 401 (no `call_until`: the token is looked up in the database on every request); a token created with `expires_at` = `t0 + 1 min`, the app's clock moved 2 min → 401.
  - `a_past_expiry_is_422`.
  - `delete_me_requires_the_display_name`: mismatch 422, match 204, then the same JWT on `GET /me` (`call_until` 200 with `status: "pending"` and a new id: the deleted principal leaves the cache through `LISTEN`) is provisioned as a new `pending` user.
  - `delete_me_is_refused_in_api_key_mode` (403 `forbidden`) and `delete_me_is_refused_for_a_pending_user` (403 `account_pending`).
  - `a_sole_team_owner_cannot_delete_themselves`: 409 `sole_team_owner`, `teams` lists the team.

- [ ] **Step 2: Run them to see them fail** (`cargo test -p axon-api --test api me_tokens`). Expected: 404s or compile errors.

- [ ] **Step 3: Implement the routes with `#[utoipa::path]` (tag `tokens`, `me`; security `oidc`, `bearer`; every problem status they can answer)**

- [ ] **Step 4: Run the tests.** Expected: pass.

- [ ] **Step 5: Commit**

  `git commit -m "feat(api): add account deletion and gateway token routes"`.

---

### Task 8: User administration and the audit log

**Files:**

- Create: `backend/crates/api/src/routes/admin.rs`, `tests/api/admin.rs`
- Modify: `src/convert.rs` (`audit_event(&AuditRecord) -> wire::AuditEvent`, using Task 1's `From<axon_core::AuditKind>`; `UserListQuery` → `UserFilter`; `AuditQuery` → `AuditFilter`, its `kind` through `TryFrom`), `src/lib.rs`

**Interfaces:**

- Produces: `GET /api/v1/admin/users` (`RequireAdmin`, `ApiQuery<UserListQuery>`) → `UserPage`; `GET /api/v1/admin/users/{id}` → `UserDetail`; `PATCH /api/v1/admin/users/{id}` (`UserPatch`; both fields absent is 422 "nothing to change"; an `Unknown` value 422) → `User`; `DELETE /api/v1/admin/users/{id}` → 204; `GET /api/v1/admin/audit` (`ApiQuery<AuditQuery>`) → `AuditPage`.

- [ ] **Step 1: Write the failing tests in `tests/api/admin.rs`**
  - `pending_users_are_listed_with_a_total`: `?status=pending` returns them, `total` counts all pending users, `page`, `page_size` echo the request.
  - `page_bounds_are_422`: the four values of the Review Focus, on both list routes.
  - `approval_opens_the_api`: pending user 403 on `/tokens`; admin `PATCH {"status":"active"}`; the same token now 200 through `call_until` (the `LISTEN` eviction).
  - `refused_transitions_are_422`: `active → pending`, `pending → pending`.
  - `unknown_request_values_are_422`: `{"role":"auditor"}` 422 `validation_failed`, the row unchanged; `{}` 422.
  - `the_last_admin_is_guarded`: demote, disable or delete the only admin: 409 `last_admin`.
  - `tombstone_and_local_user_are_404`: `GET`, `PATCH`, `DELETE` on `TOMBSTONE_USER_ID` and on the local user's id (created by an `api_key` start in the same database).
  - `detail_shows_teams_and_the_inviter`.
  - `a_disabled_users_tokens_fail_at_once`: gateway token works; admin disables the user; the `/v1` request answers 403 `account_disabled` through `call_until` (the owner's principal is cached until the `LISTEN` eviction; "at once" is that eviction).
  - `members_get_403_on_admin_routes`.
  - `the_audit_log_filters_and_pages`: by `kind=user_approved`, by `user`, by `from`/`to` (UTC with `Z`, and one with an offset whose `+` is sent as `%2B`: a bare `+` in a query string decodes as a space and gives 400), `page_size=1` paging; an unknown `kind` is 422.

- [ ] **Step 2: Run them to see them fail** (`cargo test -p axon-api --test api admin`).

- [ ] **Step 3: Implement the routes with their `#[utoipa::path]` (tag `admin`)**

- [ ] **Step 4: Run the tests.** Expected: pass.

- [ ] **Step 5: Commit**

  `git commit -m "feat(api): add user administration and audit routes"`.

---

### Task 9: Teams, invites and members

**Files:**

- Create: `backend/crates/api/src/routes/{teams,invites}.rs`, `tests/api/teams.rs`
- Modify: `src/convert.rs` (`team_detail`, `member`, `invite`, `invite_preview`), `src/lib.rs`

**Interfaces:**

- Produces, each through the `Teams` service with `ActiveUser` unless noted: `GET /api/v1/teams` → `Vec<TeamMembership>`; `POST /api/v1/teams` → 201 `Team`; `GET /api/v1/teams/{id}` → `TeamDetail`; `PATCH /api/v1/teams/{id}` (`RenameTeamRequest`) → `Team`; `DELETE /api/v1/teams/{id}` (`DeleteTeamRequest`) → 204; `GET /api/v1/teams/{id}/invites` → `Vec<Invite>`; `POST /api/v1/teams/{id}/invites` (`CreateInviteRequest`) → 201 `CreatedInvite`; `DELETE /api/v1/teams/{id}/invites/{invite_id}` → 204; `POST /api/v1/invites/inspect` (`Auth`, `InviteCodeRequest`) → `InvitePreview`; `POST /api/v1/invites/redeem` (`Auth`) → `TeamMembership`; `PATCH /api/v1/teams/{id}/members/{user_id}` (`SetMemberRoleRequest`) → 204; `DELETE /api/v1/teams/{id}/members/{user_id}` → 204. The two invite routes sit inside `provisioning_layer`, outside authentication. Each code is read into `SecretString` from `Secret::expose` and dropped with the request.

- [ ] **Step 1: Write the failing tests in `tests/api/teams.rs`**
  - `team_lifecycle`: create (201, caller `owner`), list, rename, invite, redeem by a second active user (joins as `member`), set role, remove, delete with the matching name (mismatch 422).
  - `outsiders_get_404_and_members_403`: every `/teams/{id}/…` route by a non-member is 404; owner-only routes by a member are 403 `forbidden`.
  - `invite_codes_are_shown_once`: `code` has length 37 and starts `axi_`; `GET …/invites` has no code.
  - `invalid_invites_have_one_code`: unknown, expired (clock moved 8 days), used, revoked, and email-mismatch codes all 422 `invite_invalid` on both `inspect` and `redeem`.
  - `redeeming_as_a_member_is_409_and_keeps_the_code`: then a third user redeems it.
  - `a_pending_redeemer_joins_but_stays_pending`: `/me` lists the team; `GET /teams/{id}` 403 `account_pending`; after approval 200 through `call_until`.
  - `a_pending_member_cannot_be_made_owner`: 422.
  - `a_disabled_user_cannot_redeem`: 403 `account_disabled`.
  - `leaving_revokes_the_leavers_invites`: an owner who created an invite leaves; the invite is no longer listed and redeeming it is 422.
  - `invite_routes_are_limited_like_provisioning`: provisioning burst 1, two `inspect` calls from one IP with bad codes: the second 429.
  - `refused_bodies_are_not_echoed`: the buffer subscriber of `logs_never_hold_credentials`; bodies of the wrong shape carrying a secret `<s4>` (`POST /invites/inspect` with `{"code": ["axi_<s4>"]}`, `POST /tokens` with `{"name": "t", "expires_at": "axk_<s4>"}`, `POST /invites/redeem` with `{"code": 1, "note": "axi_<s4>"}`): each is 422 `validation_failed` without `detail`, and neither the problem body nor the buffer holds `<s4>`.
  - `the_last_owner_cannot_leave`: 409 `last_team_owner`.

- [ ] **Step 2: Run them to see them fail** (`cargo test -p axon-api --test api teams`).

- [ ] **Step 3: Implement the routes with their `#[utoipa::path]` (tags `teams`, `invites`)**

- [ ] **Step 4: Run the tests.** Expected: pass.

- [ ] **Step 5: Commit**

  `git commit -m "feat(api): add team, invite and member routes"`.

---

### Task 10: OpenAPI, Swagger UI and `cargo xtask openapi`

**Files:**

- Create: `backend/crates/api/src/openapi.rs`, `tests/api/openapi.rs`, `backend/openapi.json`
- Modify: `backend/Cargo.toml` (`utoipa-swagger-ui`), `crates/api/Cargo.toml`, `src/lib.rs`, `backend/xtask/Cargo.toml` (`axon-api`, `anyhow`, `serde_json`), `backend/xtask/src/main.rs`

**Interfaces:**

- Produces: `#[must_use] pub fn document() -> utoipa::openapi::OpenApi` (title `axon`, version `CARGO_PKG_VERSION`, schemes `oidc` and `bearer` as the decisions say, every route of Tasks 3 and 6–9, none of `testkit`); `GET /api/openapi.json` (IP-limited, no auth) serving `document()` patched per the decisions; Swagger UI at `/docs` outside `production`; `pub(crate) fn swagger_redirect(public_url: &Url) -> Result<Url, url::ParseError>` (`join("docs/oauth2-redirect.html")`).
- `xtask`: `cargo xtask openapi` writes `serde_json::to_string_pretty(&document())` plus `"\n"` to `backend/openapi.json` (path from `CARGO_MANIFEST_DIR`'s parent); `--check` exits 1 with `backend/openapi.json is stale; run cargo xtask openapi` when the bytes differ; an unknown task prints the usage and exits 2.

- [ ] **Step 1: Write the failing tests in `tests/api/openapi.rs`**
  - `committed_openapi_is_current`: `include_str!("../../../../openapi.json")` equals `to_string_pretty(&document()) + "\n"` (built with the `testkit` feature, which proves test routes stay out).
  - `openapi_has_no_unknown_values`: no enum in the document lists `"unknown"`.
  - `the_spec_lists_every_operation`: the 23 `(method, path)` pairs of contract 02's endpoint table that are under `/api/v1`, plus `GET /health` and `GET /ready`, and nothing else.
  - `served_spec_uses_the_issuer_endpoints`: after the verifier loaded the test issuer's document, `GET /api/openapi.json` names `<issuer>/authorize` and `<issuer>/token`; the committed file names `https://idp.invalid/…`.
  - `docs_are_off_in_production`: `/docs` 404 in `production`, 200 (or a redirect to `/docs/`) in `development`; `/api/openapi.json` 200 in both.
  - Unit `swagger_redirect_joins_a_host_only_public_url`: `https://api.test` and `https://api.test/` both give `https://api.test/docs/oauth2-redirect.html`.

- [ ] **Step 2: Run them to see them fail** (`cargo test -p axon-api --test api openapi && cargo test -p axon-api --lib swagger`).

- [ ] **Step 3: Implement `openapi.rs` and the xtask; run `cargo xtask openapi` to write `backend/openapi.json`**

- [ ] **Step 4: Run the tests and `cargo xtask openapi --check`** (exit 0; after touching one byte of the file, exit 1; restore). Expected: pass.

- [ ] **Step 5: Commit**

  `git add backend/openapi.json …; git commit -m "feat(api): describe the API with OpenAPI and serve Swagger UI"`.

---

### Task 11: The worker and `audit_retention`

**Files:**

- Modify: `backend/crates/server/Cargo.toml` (`axon-core`, `axon-config`, `axon-data`, `anyhow`, `sqlx`, `time`, `tokio` with `rt-multi-thread`, `macros`, `time`, `signal`, `tokio-util`, `tracing`; dev: `tokio` `test-util`), `src/lib.rs`
- Create: `backend/crates/server/src/{worker,audit_retention}.rs`, `tests/server/{main,support,worker}.rs`

**Interfaces:**

- Produces:
  - `pub type TaskFuture = Pin<Box<dyn Future<Output = anyhow::Result<TaskReport>> + Send>>`; `pub struct TaskSpec { pub name: &'static str, pub interval: Duration, pub run: Arc<dyn Fn() -> TaskFuture + Send + Sync> }`; `#[derive(Debug, Default)] pub struct TaskReport { pub counts: Vec<(&'static str, u64)> }`.
  - `pub struct Worker`, `pub fn new(pool: PgPool, tasks: Vec<TaskSpec>, poll: Duration) -> Self`, `pub async fn register(&self) -> Result<(), DataError>`, `pub fn spawn(self, stop: CancellationToken) -> WorkerHandle`; `WorkerHandle::join(self) -> impl Future<Output = ()>` (every loop ended; each finishes its running tick first), `#[must_use] pub fn is_running(&self) -> bool` (every loop still runs), and `pub fn abort(self)` (aborts the loops and their running ticks, for a shutdown past its deadline).
  - `pub fn audit_retention(pool: PgPool, audit: Arc<AuditLog>, clock: Arc<dyn Clock>, retention: Duration, interval: Duration) -> TaskSpec` (name `"audit_retention"`, count `"deleted"`).

- [ ] **Step 1: Write the failing tests in `tests/server/worker.rs`** (`#[sqlx::test]`, real time)
  - `two_runners_run_each_interval_once`: one task with interval 500 ms recording `Instant`s; two workers on the same pool, poll 50 ms, the second started 25 ms later; after 1.6 s stop both: 3 or 4 runs in total, consecutive starts at least 450 ms apart.
  - `a_crashed_tick_runs_again_at_the_next_interval`: the first run panics, the second returns `Ok`; `worker_tasks.last_outcome` was `failed` after the first and is `succeeded` after the second, about one interval later.
  - `shutdown_waits_for_a_running_tick`: a tick sleeping 300 ms; cancel during it; `join` returns only after it ended and `last_outcome` is `succeeded`.
  - `a_failing_claim_keeps_the_loop_alive` (no database: a pool from `connect_lazy("postgres://127.0.0.1:1/none")` with `acquire_timeout` 100 ms, no `register`): after 500 ms of polling every 50 ms, the loop has not ended (the handle's loops are all running) and the log buffer holds a `warn` naming the task; cancel, and `join` returns.
  - `audit_retention_deletes_only_old_events`: events at `now - 400 days` and `now - 1 day` (inserted through `AuditLog::record`, then `occurred_at` moved with a runtime `UPDATE`), retention 365 days: one deleted, report `deleted = 1`.

- [ ] **Step 2: Run them to see them fail** (`cargo test -p axon-server --test server worker`).

- [ ] **Step 3: Implement `worker.rs` and `audit_retention.rs`**

- [ ] **Step 4: Run the tests.** Expected: pass.

- [ ] **Step 5: Commit**

  `git commit -m "feat(server): run periodic tasks once per interval across workers"`.

---

### Task 12: Server composition, TLS, shutdown, `healthcheck` and the subcommands

**Files:**

- Modify: `backend/Cargo.toml` (`axum-server`, `tokio-util`; the `tracing-subscriber` entry moves out of the `# Tests only.` block, since `axon-server` now uses it at run time, and keeps its features, the server adding `env-filter`, `json`, `ansi`), `crates/server/Cargo.toml` (`axon-api`, `axon-auth`, `axon-http`, `axum`, `axum-server`, `rustls`, `rustls-pki-types`, `tracing-subscriber`, `secrecy`; dev: `axon-auth` with `testkit`, `axon-http` with `testkit`, `rcgen`, `tempfile`), `src/lib.rs`, `crates/axon/Cargo.toml`, `crates/axon/src/main.rs`, `crates/axon/tests/cli.rs`
- Create: `crates/server/src/{role,boot,listen,healthcheck,logging}.rs`, `tests/server/serve.rs`

**Interfaces:**

- Consumes: `axon_api::{router, worker_router, ApiParts, Api, RateLimiters}`; `Worker`, `audit_retention` (Task 11); F5's boot items.
- Produces:
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Role { All, Api, Worker }`, `pub fn from_vars(vars: &BTreeMap<String, String>) -> Result<Role, RoleError>`.
  - `pub struct ServerConfig { pub environment: Environment, pub settings: Settings, pub role: Role }`.
  - `pub async fn start(config: ServerConfig, pool: PgPool, extra_tasks: Vec<TaskSpec>) -> anyhow::Result<Running>` (the pool is migrated; `serve` passes no extra task, tests pass one): `oidc` mode builds `HttpClient` from `settings.http.to_options()`, `OidcDiscovery`, `OidcVerifier` and spawns `keep_fresh`; runs `startup_admin_check`; one `Arc<PrincipalCache>` for `Authenticator::start` and `spawn_listener(UserChanges::listen(&pool))` (API roles only); builds `Users`, `Teams`, `Tokens`; binds the listeners of its role (TLS per `server.tls`); spawns the worker (worker roles) and the limiter pruning (API roles).
  - `pub struct Running` with `#[must_use] pub fn api_addr(&self) -> Option<SocketAddr>`, `worker_addr(&self) -> Option<SocketAddr>`, `pub async fn shutdown(self)` (the order and the single deadline of the decisions).
  - `pub async fn serve(vars: BTreeMap<String, String>) -> anyhow::Result<()>` (load, `init_tracing`, log warnings and the redacted settings, `connect`, `migrate`, `start`, wait for the signal, `shutdown`); `pub async fn healthcheck(vars: BTreeMap<String, String>) -> anyhow::Result<()>` (load, then `check_health`); `pub async fn check_health(server: &ServerSettings, role: Role) -> anyhow::Result<()>`; `pub fn serve_main() -> ExitCode`, `pub fn healthcheck_main() -> ExitCode`; `pub fn init_tracing(log: &LogSettings) -> anyhow::Result<()>`.
  - `axon` bin: `#[derive(Subcommand)]` with `Serve` and `Healthcheck` behind `#[cfg(feature = "server")]`; `main` returns `ExitCode`.

- [ ] **Step 1: Write the failing tests**
  - Unit `role::from_vars`: unset and `""` → `All`; `"api"`, `"worker"`, `"all"`; `"API"` and `"both"` → error naming `AXON_ROLE`.
  - `tests/server/serve.rs` (`#[sqlx::test]`, settings built in `support.rs` with binds `127.0.0.1:0`):
    - `role_all_serves_both_ports`: `api_mode` (`api_key`), `/health` 200 on both addresses, `/api/v1/me` with the local key 200 on the API port, `worker_tasks` holds `audit_retention`.
    - `role_api_runs_no_worker` (no worker address, no `worker_tasks` row) and `role_worker_serves_no_api` (no API address; worker `/ready` 200).
    - `tls_serves_https`: an `rcgen` CA and a server certificate with the IP SAN `127.0.0.1` (and the DNS SAN `localhost`) written to a temp dir; `server.tls.enabled`; an `axon-http` client with that CA in `extra_ca_files` gets 200 from `https://127.0.0.1:<port>/health` and negotiates `h2`. The test does not use `localhost`, which Windows resolves to `::1` first, where nothing listens.
    - `boots_without_the_identity_provider`: `oidc` mode with an issuer whose port refuses connections: `start` succeeds, `/ready` 503, a JWT request 503 with `Retry-After`.
    - `the_admin_check_refuses_production_without_an_admin`: `production`, `oidc`, no bootstrap rule, empty database: `start` fails with the `NoAdmin` message.
    - `shutdown_is_bounded`: `shutdown_timeout` 1 s, role `worker`, an extra task whose tick never ends (it holds a drop guard that sets a flag): `shutdown` returns within 2 s, and the flag is set, so the tick was aborted, not left running.
    - `healthcheck_reaches_its_role`: `check_health` with a running server's settings (binds set to the bound ports) succeeds for `All` and `Worker`; with nothing listening it errors; with `server.tls.enabled` it errors with the container message.
  - `crates/axon/tests/cli.rs`:
    - `unknown_argument_exits_2` today runs `serve` and `--bogus`; `serve` is now a subcommand of the `server` build, so the list becomes `--bogus` and `frobnicate`.
    - `serve_refuses_an_unknown_environment` (`AXON_ENV=staging`, exit 1, stderr names `AXON_ENV`).
    - `healthcheck_fails_when_nothing_listens` (exit 1): the command's environment is cleared of `AXON_*` (`env_clear` keeps `PATH` and `SystemRoot`), then given what `axon-config`'s `tests/common::base_vars` sets (development, database credentials, a test crypto key, the OIDC audience and web client id), `AXON_SECRETS_FILE` unset, and `AXON__SERVER__API_BIND` = `127.0.0.1:<port>` of a `TcpListener` the test bound and dropped. So neither a dev server on 44410 nor the vault file decides the result.
    - `the_cli_build_has_no_serve` (only in a `cli`-only build: `#[cfg(not(feature = "server"))]`): `axon serve` exits 2.

- [ ] **Step 2: Run them to see them fail**

  Run: `cargo test -p axon-server && cargo test -p axon --test cli`
  Expected: compile errors.

- [ ] **Step 3: Implement the modules and the subcommands. `start` follows `axon-auth`'s "What F6 wires at boot" item by item; `shutdown` stops the listener before closing the pool and bounds the close by what is left of the deadline**

- [ ] **Step 4: Run the tests, both single-feature builds and the `testkit` check**

  Run: `cargo test -p axon-server && cargo test -p axon --test cli && cargo test -p axon --no-default-features --features cli --test cli && cargo check -p axon --no-default-features --features server && cargo check -p axon --no-default-features --features cli && ! cargo tree -e normal,build,features -p axon --no-default-features --features server | grep testkit && ! cargo tree -e normal,build,features -p axon --no-default-features --features cli | grep testkit`.
  Expected: exit 0 (each `! … | grep testkit` succeeds because `grep` finds no line).

- [ ] **Step 5: Commit**

  `git commit -m "feat(server): serve the api and worker roles with TLS, shutdown and healthcheck"`.

---

### Task 13: The end-to-end journey

**Files:**

- Create: `backend/crates/api/tests/api/journey.rs`

- [ ] **Step 1: Write `journey::the_foundation_journey`** (`#[sqlx::test]`, `TestApp` in `oidc` mode with `bootstrap_email = "admin@example.test"`), the F6 exit scenario in order, asserting each status:
  1. The admin signs in (email verified): `/me` is `active` `admin`.
  2. Bob signs in: `pending`; 403 `account_pending` on `/tokens`, `/teams`, `/admin/users`; 200 on `/me`; `invites/inspect` with a bad code 422 (it is reachable).
  3. The admin lists pending users (Bob, `total` 1) and approves Bob.
  4. Bob's `GET /tokens` answers 200 through `call_until` (his pending principal leaves the cache through `LISTEN`); Bob creates a gateway token and uses it on `/v1/testkit/whoami`; creates team "Core"; invites the admin; the admin inspects and redeems.
  5. Carol signs in (`pending`), redeems a second invite to "Core": joins, `/me` lists "Core"; `GET /teams/{core}` 403 `account_pending`; the admin approves Carol; `GET /teams/{core}` 200 through `call_until`.
  6. Bob makes the admin an owner, then a member again; Carol leaves; Bob deletes "Core" (name confirmed).
  7. The admin deletes Bob: Bob's gateway token fails on the next request (401; the token row went with him, and the token path reads it from the database every time), and Bob's JWT on `GET /me` reaches 200 `pending` with a new id through `call_until` (provisioned again).
  8. The audit list, newest first, holds exactly these events in the counts given: `user_provisioned` (four: the admin, Bob, Carol, and Bob again after step 7), `bootstrap_admin_granted`, `user_approved` (two), `gateway_token_created`, `team_created`, `team_invite_created` (two), `team_member_joined` (two), `team_role_changed` (two), `team_member_left`, `team_deleted`, `user_deleted`.

- [ ] **Step 2: Run it** (`cargo test -p axon-api --test api journey`). Expected: pass. A failure here is fixed in the task that owns the code, then this test is rerun.

- [ ] **Step 3: Commit**

  `git commit -m "test(api): walk the foundation journey through the router"`.

---

### Task 14: Phase exit gate

**Files:** fixes go to the files they concern. Also:

- `backend/crates/api/src/lib.rs` and `backend/crates/server/src/lib.rs`: crate docs stating the route groups, the layer order, the limits, the roles and the shutdown order.
- `docs/plans/2026-12-12-f4-data-deferred.md`: mark "Bound `PgPool::close`" resolved (Task 12) and the `LockContended` entry fully resolved (Task 3), then `git mv` to `2026-12-12-f4-data-deferred-done.md`.
- `docs/plans/2026-12-12-f2-configuration-and-http-deferred.md`: mark the trailing-slash entry resolved (Tasks 6 and 10); keep the file name.
- Create `docs/plans/2026-12-13-f6-api-server-and-worker-verification.md` with one entry: against the dev stack of 03 I4, a Zitadel access token is accepted by `https://axongw.local:44410/api/v1/me`, `/docs` signs in through Zitadel with the web client, and the worker answers `/health` and `/ready` on 44411. Why an agent cannot: it needs the vault, the certificate, the hosts entry, Zitadel and a person signing in. Trigger: 03 I4 done (dev stack running and `local.toml` written).

- [ ] **Step 1: Run the F6 exit checks in `backend/`**

  ```bash
  cargo build --workspace
  cargo fmt --all --check
  cargo clippy --workspace --all-targets --all-features -- -D warnings
  cargo test -p axon-core -p axon-api -p axon-server -p axon
  cargo test -p axon --no-default-features --features cli --test cli
  cargo test -p axon-data --lib page
  cargo test -p axon-auth --test services -- identity cache_listener
  cargo test -p axon-auth --test verifier
  cargo check -p axon --no-default-features --features server
  cargo check -p axon --no-default-features --features cli
  ! cargo tree -e normal,build,features -p axon --no-default-features --features server | grep testkit
  ! cargo tree -e normal,build,features -p axon --no-default-features --features cli | grep testkit
  cargo xtask openapi --check
  cargo deny check
  cargo tree --workspace -i ring
  ```

  Expected: every command exits 0 (each `! … | grep testkit` because `grep` finds no line), except `cargo tree -i ring`, which reports that no package matches. F6 adds no query macro; confirm with `git diff --stat 557378b -- backend/.sqlx` (empty). This is the one full run of `axon-api`'s and `axon-server`'s binaries.

- [ ] **Step 2: Check the working tree and the plan files**

  `git status --short` is clean apart from files the user changed outside this plan; the F4 deferred file is renamed, the F2 one updated, the verification file present.

- [ ] **Step 3: Fix every issue found, then commit**

  Every issue found in this phase, minor ones included, is fixed here. Only an issue that cannot be fixed inside F6 goes to `docs/plans/2026-12-13-f6-api-server-and-worker-deferred-done.md` (issue, why not now, trigger). Commit the docs, the rename and the verification file: `git commit -m "docs: record the F6 deferred and verification items"`.

## Risks and checks at task start

- **`#[serde(other, skip_serializing)]` (Task 1).** Confirm serde accepts both on one unit variant; if it refuses, use `#[serde(other)]` plus `#[serde(skip_serializing)]` as two attributes, and as a last resort `#[schema(ignore)]` if `utoipa` 6 has it for variants (its changelog lists it for fields only).
- **`tower-http` 0.7 (Task 4).** Confirm `TimeoutLayer::with_status_code`; without it, wrap `tower::timeout::TimeoutLayer` in `HandleErrorLayer` and answer 504 there.
- **`tower_governor` 0.8 (Tasks 5, 6).** Confirm the `KeyExtractor` trait (it has a `name` method only under feature `tracing`), `GovernorConfigBuilder::period`/`burst_size`/`key_extractor`/`finish`, the `error_handler` hook for the problem body, and whether `GovernorConfig::limiter()` gives `check_key` for the gate without a direct `governor` dependency.
- **`utoipa-axum` 0.3 with `utoipa` 6 and `axum` 0.8 (Task 3).** The scratch probe resolved one `utoipa` (6.0.0) and one `axum` (0.8.9). If `routes!` cannot take handlers with custom extractors, register paths with `#[derive(OpenApi)] paths(...)` in `openapi.rs` instead and keep `the_spec_lists_every_operation` as the guard.
- **`utoipa-swagger-ui` `vendored` (Task 10).** Its build script must not download; confirm the build works with the network off (`CARGO_NET_OFFLINE=true cargo build -p axon-api` after one fetch).
- **`axum-server` 0.9 (Task 12).** Confirm `RustlsConfig::from_config(Arc<ServerConfig>)`, `Handle::graceful_shutdown(Option<Duration>)`, `Handle::listening()` for the bound address, and that `tls-rustls-no-provider` builds no `ring` (`cargo tree -i ring`).
- **`PgPool::close` without awaiting (Task 6).** Confirm in `sqlx` 0.9 that `close()` marks the pool closed when called, before its future is polled (`PoolInner::close` calls `mark_closed` first). If it does not, `ip_limit_applies_before_credentials` stops the `LISTEN` task first (`TestApp` keeps its `ListenerHandle` for that) and then awaits `close()`.
- **`IpAddr::to_canonical` (Task 5).** Stable since Rust 1.75; nothing to check beyond using it on both the peer and the header entries.
- **`#[sqlx::test]` load on Windows.** As in F4 and F5: `--test-threads 4` if `too many clients` appears, recorded in the task report. Task 12's tests each hold a pool, a listener connection and the server's own connections.
- **Duplicates (Task 5).** `governor` 0.10 pulls `rand` 0.9 and `getrandom` 0.3; `cargo deny` decides whether more appear (`quanta`, `hashbrown`). Each gets a `skip` with its reason.
