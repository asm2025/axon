# G2: Owners on the Gateway Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add team-scoped gateway tokens with cascading deletion and audit events, enforce `X-Axon-Owner` and `GatewayAuth` `OwnerScope` resolution on `/v1/*`, and expose team token creation and owner display across the CLI, web, and Flutter clients.

**Architecture:** `gateway_tokens` gains a nullable `team_id` with a composite foreign key `(team_id, user_id) REFERENCES team_members (team_id, user_id) ON DELETE CASCADE`, so PostgreSQL enforces membership at insert time and permanently deletes a member's team tokens on leave, removal, user deletion, or team deletion. `Tokens::create` (when `team_id` is `Some`) and `Teams::remove_member` both take `teams::lock` before touching the user row, matching `axon-data`'s global lock order (admin lock → team rows → user row) and guaranteeing that a concurrent creation and leave/removal never leaves an orphan live token or misses a `gateway_token_revoked` audit row. `Authenticator::authenticate_gated` returns `Authenticated { principal, token_scope }`, building `OwnerScope` for gateway tokens inside `axon-auth` without a second membership query; `GatewayAuth` moves into `axon-api/src/auth/scope.rs` (keeping `constructor_guard.rs` unchanged) to resolve `X-Axon-Owner` against live membership on every request for OIDC JWTs and the local key while refusing any gateway token that also sends `X-Axon-Owner` with 400 `header_not_allowed`.

**Tech Stack:** Rust 1.100.1 (edition 2024, `axum`, `sqlx` on PostgreSQL 18, `utoipa`, `clap`), React + strict TypeScript (`web/`), Flutter + `flutter_rust_bridge` 2.13.0 (`app/` and `app/rust/`). Zero new external dependencies.

**Spec:** [Contract 05 G2](../contracts/05.%20Gateway%20and%20providers.md#g2-owners-on-the-gateway), with [Owners on the gateway](../contracts/05.%20Gateway%20and%20providers.md#owners-on-the-gateway), [Front doors: Routes](../contracts/05.%20Gateway%20and%20providers.md#routes), [Errors](../contracts/05.%20Gateway%20and%20providers.md#errors), [Response headers](../contracts/05.%20Gateway%20and%20providers.md#response-headers), [Data model](../contracts/05.%20Gateway%20and%20providers.md#data-model), [Security](../contracts/05.%20Gateway%20and%20providers.md#security), and [Testing](../contracts/05.%20Gateway%20and%20providers.md#testing). UI follows the [design system](../design/system/README.md) (`Button`, `Input`, `StatusBadge`).

## Carried-over work

Every open `docs/plans/*-deferred.md` and `*-verification*.md` was scanned on 2026-12-31:

- **Pulled in:** None.
- **Not G2:**
  - `i8-deferred` (*"Master key rotation text"*) waits for G3 (`secrets_rewrap`); *"Rollback without a restore"* waits for the first release.
  - `c2a-deferred` (*"Reach the development stack from a phone"*) waits for the user or a plan needing a real phone.
  - `zitadel-v4-23-2-upgrade-deferred` waits for the next Zitadel image upgrade.
  - Open human verifications (`i4`, `i8`, `c2a`, `zitadel`, `c5`, `c6`, `c7` verification and `-verification-deferred` files) wait on human checks or outside hardware; they do not block G2.

## Checked before planning

Checked on 2026-12-31 at `2b2f727`, on Windows (`stage` branch):

- Local toolchain: `rustc 1.100.1`, `cargo 1.100.1`, Node `v26.15.0`, `flutter_rust_bridge_codegen 2.13.0`, `cargo-expand 1.0.131` (exact match with `backend/xtask/src/bridge.rs`).
- `backend/crates/core/tests/constructor_guard.rs` allows `clippy::disallowed_methods` in `crates/auth/src/` and `crates/api/src/auth/scope.rs` (not `crates/api/src/auth/extract.rs`). Moving `GatewayAuth` into `crates/api/src/auth/scope.rs` (while preserving its re-export at `axon_api::GatewayAuth`) lets `GatewayAuth` construct `OwnerScope::team` after live membership lookup without widening `RULES`.
- `backend/crates/api/src/layers/rate_limit.rs` (`UserKey`) reads `request.extensions().get::<axon_auth::Principal>()`, so the `authenticate` middleware keeps inserting `Principal` into extensions alongside a small `GatewayTokenScope(OwnerScope)` extension when the credential is a gateway token.
- `backend/crates/data/src/lib.rs` defines the workspace lock order: (1) `users::lock_admins`, (2) team rows in id order (`teams::lock_for_member`, `teams::lock`), (3) user row (`FOR NO KEY UPDATE` / `FOR UPDATE`), (4) other rows. Taking `teams::lock` before `tokens::insert_capped` obeys this order strictly and avoids deadlocks with `Teams::remove_member`, `Users::update`, and `Users::delete`.
- PostgreSQL composite foreign keys default to `MATCH SIMPLE`: `FOREIGN KEY (team_id, user_id) REFERENCES team_members (team_id, user_id) ON DELETE CASCADE` permits `team_id IS NULL` for personal tokens without checking `team_members` and enforces membership + cascading deletion whenever `team_id IS NOT NULL`.
- All existing callers of `GET /v1/testkit/whoami` check individual fields (`id`, `role`, `status`) rather than exact object equality, so flattening `User` alongside `owner` and `is_personal` stays backwards-compatible with every existing test.
- Both `TeamsPage` / `TeamDetailPage` (`web/`) and `TeamsScreen` / `TeamDetailScreen` (`app/`) already call `refreshMe()` on team create, rename, leave, delete, and invite redemption, so `me.teams` holds the user's memberships sorted by `name, id`. Invalidating `queryKeys.tokens` / `tokensProvider` on team rename, leave, and delete keeps cached token lists in sync with cascade deletions and renames.
- `0001_InitialSchema.sql` is edited in place until the first release. `./db.sh prepare` uses its own scratch database `axon_prepare`; any existing local `development` database needs `./db.sh drop development` after the schema edit (ask the user before running `db drop`).
- `./db.sh test` forces `SQLX_OFFLINE=true`, so a changed `query!` compiles only once `backend/.sqlx/` holds it, and `./db.sh prepare` runs `cargo check` over the whole workspace, so it needs every crate to compile. `committed_openapi_is_current` in `backend/crates/api/tests/api/openapi.rs` compares the committed `backend/openapi.json` with the wire types and route annotations.
- `TeamId` is a UUIDv7: its first 8 hex characters are the high bits of a millisecond timestamp and change only about every 65 seconds, so teams created close together share them. The last 8 characters are random.

## Decisions

- **Wire shapes follow existing `axon-core::wire` flat optional conventions.** `wire::Token` adds `team_id: Option<TeamId>` and `team_name: Option<String>` with `#[serde(default)]` (matching `InvitePreview`, `Token.expires_at`, and `AuditEvent.subject_team_id`). `wire::CreateTokenRequest` adds `team_id: Option<TeamId>` with `#[serde(default)]`. `wire::ErrorCode` adds `HeaderNotAllowed` (400 `header_not_allowed`, title `"Header not allowed"`).
- **Typed `RevokedToken` from `tokens::revoke`.** Returning `Result<Option<RevokedToken>, DataError>` where `RevokedToken { pub team_id: Option<TeamId> }` avoids `Option<Option<TeamId>>` and lets `Tokens::revoke` record `subject_team_id` accurately on manual revocation of a team token.
- **`AuditEvent` carries `team` on token creation and `actor` + `team` on token revocation.** `GatewayTokenCreated { user, team, token }` sets `actor_id = user`, `subject_user_id = Some(user)`, `subject_team_id = team`, `subject_id = Some(token)`. `GatewayTokenRevoked { actor, user, team, token }` sets `actor_id = actor`, `subject_user_id = Some(user)`, `subject_team_id = team`, `subject_id = Some(token)`. On leave, `actor == user`; on removal, `actor` is the removing team owner and `subject_user` is the removed member. Only *live* tokens (`revoked_at IS NULL AND (expires_at IS NULL OR expires_at > now)`) emit `gateway_token_revoked` on leave/removal; expired and already-revoked tokens are still cascade-deleted without extra events. Deleting a team or a user writes only `team_deleted` / `user_deleted`, as in Contract 02.
- **`Authenticated` struct in `axon-auth`.** `Authenticator::authenticate` and `authenticate_gated` return `Result<Authenticated, AuthError>` where `Authenticated { pub principal: Principal, pub token_scope: Option<OwnerScope> }`. Gateway tokens carry `Some(scope)` (built directly in `axon-auth`, zero extra membership query); OIDC JWTs and the local key carry `None`.
- **`GatewayAuth` owns `X-Axon-Owner` resolution in `axon-api/src/auth/scope.rs`.**
  - Runs after `authenticate` middleware (so invalid credentials still return 401 and pending/disabled accounts still return 403 before header inspection).
  - Gateway token + any `X-Axon-Owner` header (even matching the token's own owner, empty, malformed, non-UTF-8, or repeated) → 400 `header_not_allowed`.
  - OIDC JWT or local key + no `X-Axon-Owner` → `OwnerScope::personal(principal.actor())`.
  - OIDC JWT or local key + duplicate `X-Axon-Owner` headers, non-UTF-8, empty, or invalid UUID → 400 `bad_request`.
  - OIDC JWT or local key + `X-Axon-Owner == principal.user_id` → `OwnerScope::personal(principal.actor())` (no DB lookup).
  - OIDC JWT or local key + any other UUID → `teams::member_role` on every request; `Some(_)` (owner or member) → `OwnerScope::team(principal.actor(), team)`, `None` (non-member, admin non-member, another user's id, unknown UUID) → 404 `not_found`.
- **CORS allows `x-axon-owner` in G2.** `x-axon-conversation` and gateway response headers wait for G5/G9.
- **CLI `--team` resolves against `GET /api/v1/teams` before `POST /api/v1/tokens`.** Only called when `--team` is passed (zero extra calls for personal tokens). Matches `team.id` (UUID) or `team.name` case-insensitively (`to_lowercase()`), deduplicating by team id. Zero matches or empty value → exit 2 (`CliError::Usage`). More than one match → exit 2 (`CliError::Usage`) listing every matching team's id and name. `axon tokens create` stdout stays strictly the bare secret + newline; owner is shown in the stderr notice and in the new `OWNER` column of `axon tokens list`.
- **Web and Flutter pickers use `me.teams` with Personal as default.** Opening the create dialog calls `refreshMe()`, so a team the user joined in another client is offered. Both clients always render the Owner field (`SelectField` on web; `Wrap` of selectable `AxonButton`s on Flutter, matching the existing Expiry picker) with `"Personal"` selected by default. If two teams share the exact same name, both clients label each of them `<last 8 chars of id> · <name>`. The last characters are used because the first ones of a UUIDv7 are a timestamp, and they come first because a closed select and `AxonButton` cut off the end of a long label. Submitting a team token that returns 404 `not_found` triggers `refreshMe()` so a team the user was removed from drops from the picker, and invalidates `queryKeys.tokens` / `tokensProvider` because the removal deleted the user's tokens of that team too. The selection that is shown and submitted is derived from `me.teams`: a selected team that is no longer in it counts as Personal, so the picker never shows one owner and submits another.
- **Every commit of Tasks 1-4 keeps the backend workspace green.** A task that changes a shared type or signature also updates every caller in `backend/`, and regenerates `.sqlx/` (when a query changed) and `openapi.json` with `schema.d.ts` (when a wire type or a route annotation changed) in the same commit. `app/rust/` is a workspace of its own that mirrors the wire types exhaustively: it does not compile from Task 1 until Task 5 updates it, and nothing in Tasks 1-4 builds it.
- **Live tokens are locked before a removal deletes them.** `list_live_for_member` selects `FOR UPDATE`. `Tokens::revoke` takes no team lock, so without the row lock a removal could read a token as live while an uncommitted revoke holds it, and both would record `gateway_token_revoked` for it. With the lock the removal waits, PostgreSQL checks the row again, and the token revoked meanwhile is left out. Token rows are "other rows" in the lock order, after the team row.
- **Work branch for execution.** Planning stays on `stage`. Before the first code edit (Task 1 Step 1), switch to `feat/g2-owners-on-the-gateway` from `stage`.

## Global Constraints

- Tests are scoped to what a task touches. Whole web and Flutter suites run once, in Task 8. Every Rust task also runs `cargo fmt --check` and workspace clippy before its commit.
- US English everywhere, including identifiers, wire values, and UI copy (sentence case). Conventional Commits.
- Every code edit goes on work branch `feat/g2-owners-on-the-gateway`; never commit code directly on `stage` or `main`, and never push without user approval.
- Rust: `unsafe_code = "forbid"`; no `unwrap`, `expect`, or `panic!` outside tests; library crates use `thiserror`, never `anyhow`; scoped `#[expect(..., reason = "...")]`, never `#[allow]`; do not widen `constructor_guard.rs` `RULES`.
- Zero new external crates or npm/pub packages.
- Generated files (`backend/openapi.json`, `backend/.sqlx/`, `web/src/api/schema.d.ts`, `app/rust/src/frb_generated.rs`, `app/lib/bridge/**`, `app/lib/l10n/generated/**`) are regenerated by their tools, never edited by hand.
- Secret hygiene: one-time token secrets stay in local component/widget state only, never in TanStack Query, Riverpod, storage, logs, errors, or audit rows.
- UI: warm neutrals, 1 px hairlines, no shadowed cards, no emoji, WCAG AA in light and dark themes, 44 px minimum touch targets on coarse/touch layouts, `AxonFocusRing` on focusable Flutter controls, `excludeFromSemantics: true` on Flutter `Tooltip`s, and clean layouts from 360 px up.
- Never run `db drop` or `compose down --volumes` without explicit user consent.

## Review Focus

| Condition | Expected result | Test |
| --- | --- | --- |
| A request carries a valid personal or team gateway token AND `X-Axon-Owner` (set to the same owner id, another id, empty, malformed, non-UTF-8, or repeated) | Always refused with 400 `header_not_allowed`, even when both name the same owner or the header text is malformed | Task 3, `gateway_token_with_x_axon_owner_is_always_header_not_allowed` |
| A member is removed from a team (or leaves) while holding a cached principal, an active OIDC JWT, and a live team gateway token, then rejoins via a new invite | On the very next request, the team gateway token returns 401 `unauthenticated`, `X-Axon-Owner: <team>` returns 404 `not_found`, and after rejoining the old team token stays 401 `unauthenticated` | Task 3, `removed_member_loses_team_token_and_header_access_at_once_and_rejoin_does_not_restore_token` |
| `Tokens::create(..., Some(team), ...)` runs concurrently with `Teams::remove_member(..., team, user)` in both lock orders | No deadlock; when both finish, zero live team tokens remain and every created-then-deleted live token has a matching `gateway_token_revoked` audit row | Task 2, `concurrent_team_token_create_and_remove_member_leaves_no_orphan_token_or_missing_event` |
| A member with 1 live, 1 expired, and 1 already-revoked team token plus 1 personal token leaves or is removed from the team | All 3 team tokens are cascade-deleted, the personal token survives, and exactly 1 `gateway_token_revoked` event is recorded (for the live token only) with the leaver or removing owner as `actor` and the member as `subject_user` | Task 2, `leaving_or_removal_revokes_only_live_team_tokens_with_right_actor` |
| On `/v1/*`, an active `admin` who is not a member sends `X-Axon-Owner: <team>`, a user sends another user's id or duplicate `X-Axon-Owner` headers, or any caller sends `X-Axon-Owner` to `/api/v1/*` | Non-member admin and other user's id get 404 `not_found`; duplicate headers get 400 `bad_request`; `/api/v1/*` ignores `X-Axon-Owner` completely | Task 3, `x_axon_owner_enforces_membership_rejects_duplicates_and_is_ignored_on_api_v1` |
| `Tokens::revoke` of a live team token is uncommitted while `Teams::remove_member` ends that membership | The removal waits; exactly 1 `gateway_token_revoked` event exists for the token, by the user who revoked it | Task 2, `revoking_a_token_during_a_removal_records_one_event` |
| A user belongs to two teams whose names match case-insensitively (`"Core"` and `"core"`) and runs `axon tokens create ci --team CORE`, then retries with `--team <uuid>` | First call exits `2` (`ExitStatus::Usage`) without calling `POST /api/v1/tokens` and prints both team ids on stderr; second call succeeds with exit `0` | Task 4, `tokens_create_team_resolves_case_insensitively_and_exits_2_on_ambiguity` |
| A user belongs to two teams with the same name or a long team name, opens Create Token at 360 px / 1280 px in light and dark themes, or submits for a team they were just removed from (404) | Duplicate team names are told apart by the last 8 characters of the id, which stay visible when a long name is cut off; long names do not overflow at 360 px; 404 shows `ProblemAlert`, refreshes `me` and returns the picker to Personal, and a second submit sends no `team_id`; secret never leaks to caches or storage | Task 6, `tokens-page.test.tsx`; Task 7, `tokens_screen_test.dart` |

## File Structure

| File | Responsibility |
| --- | --- |
| `backend/crates/core/src/wire/enums.rs`, `tokens.rs`, `backend/crates/core/tests/wire.rs` | Adds `ErrorCode::HeaderNotAllowed`, `Token.{team_id, team_name}`, and `CreateTokenRequest.team_id` |
| `backend/crates/data/migrations/0001_InitialSchema.sql` | Adds nullable `team_id`, composite FK `(team_id, user_id) REFERENCES team_members ON DELETE CASCADE`, and `(team_id, user_id)` index on `gateway_tokens` |
| `backend/crates/data/src/tokens.rs`, `audit.rs` | Updates `TokenRow`, `NewToken`, `LiveToken`, `RevokedToken`, `insert_capped`, `list_for_user`, `revoke`, `find_live_by_hash`, adds `list_live_for_member`, and extends `AuditEvent::GatewayToken{Created,Revoked}` |
| `backend/crates/auth/src/authenticate.rs`, `tokens.rs`, `teams.rs`, `lib.rs` | Returns `Authenticated { principal, token_scope }`, coordinates `teams::lock` between team-token creation and member removal, and emits per-live-token `GatewayTokenRevoked` events on leave/removal |
| `backend/crates/api/src/error.rs`, `convert.rs`, `routes/tokens.rs`, `layers/mod.rs`, `testkit.rs`, `auth/{mod,extract,scope}.rs` | Maps `HeaderNotAllowed`, exposes `team_id`/`team_name` on `/api/v1/tokens`, allows `x-axon-owner` in CORS, implements `GatewayAuth { principal, scope }` with `X-Axon-Owner` rules in `scope.rs`, and extends `/v1/testkit/whoami` |
| `backend/crates/cli/src/args.rs`, `commands/tokens.rs`, `output.rs`, `tests/snapshots/tokens_*` | Adds `--team <id or name>` resolution (exit 2 on ambiguity/missing), `OWNER` column in `tokens list`, owner line in stderr notice, and updated snapshots |
| `app/rust/src/api/{types,mod}.rs`, `app/rust/src/tests.rs`, `app/rust/tests/bridge.rs` | Mirrors `HeaderNotAllowed`, adds `BridgeToken.{team_id, team_name}`, adds `team_id` parameter to `create_token`, and adds bridge integration coverage |
| `backend/openapi.json`, `backend/.sqlx/`, `web/src/api/schema.d.ts`, `app/rust/src/frb_generated.rs`, `app/lib/bridge/**` | Regenerated artifacts: `./db.sh prepare` in Task 1, `cargo xtask openapi` in Tasks 1 and 3, `cargo xtask bridge` in Task 5 |
| `web/src/pages/{tokens-page,team-detail-page}.tsx`, `web/src/i18n/locales/en-US.json`, `web/src/test/msw/handlers.ts`, `web/src/pages/tokens-page.test.tsx` | Web Owner column, Owner `SelectField` (default Personal), team-change token cache invalidation, i18n, and Vitest component tests |
| `app/lib/ui/screens/{tokens_screen,team_detail_screen}.dart`, `app/lib/ui/widgets/problem_alert.dart`, `app/lib/services/{axon_bridge,rust_axon_bridge}.dart`, `app/lib/l10n/app_en.arb`, `app/test/{fakes/fake_axon_bridge,tokens_screen_test,visual_capture_test}.dart` | Flutter Owner column (table) and metadata row (phone), Owner button wrap (default Personal), `HeaderNotAllowed` error text, team-change invalidation, widget/a11y/responsive tests |
| `docs/security.md`, `README.md`, `CONTEXT.md`, `docs/plans/2026-12-31-g2-owners-on-the-gateway-verification.md` | Documents gateway owners, team tokens and `--team`, verifies glossary alignment, and records human verification checks |

---

### Task 1: Wire types (`axon-core`), schema (`0001_InitialSchema.sql`), and repositories (`axon-data`)

**Files:**
- Modify: `backend/crates/core/src/wire/enums.rs`, `backend/crates/core/src/wire/tokens.rs`
- Modify: `backend/crates/data/migrations/0001_InitialSchema.sql`
- Modify: `backend/crates/data/src/tokens.rs`, `backend/crates/data/src/audit.rs`
- Modify (callers, no new behavior): `backend/crates/auth/src/tokens.rs`, `backend/crates/api/src/error.rs`, `backend/crates/api/src/convert.rs`, `backend/crates/cli/src/commands/tokens.rs`, `backend/crates/cli/src/output.rs` (test fixtures)
- Regenerate: `backend/.sqlx/**`, `backend/openapi.json`, `web/src/api/schema.d.ts`
- Test (callers): `backend/crates/auth/tests/services/support.rs`, `backend/crates/client/tests/client/api.rs`, `backend/crates/client/tests/client/journey.rs`, `backend/crates/cli/tests/snapshots/tokens_*_json.txt`
- Test: `backend/crates/core/tests/wire.rs`, `backend/crates/data/tests/repos/schema.rs`, `backend/crates/data/tests/repos/tokens.rs`, `backend/crates/data/tests/repos/audit.rs`, `backend/crates/data/tests/repos/users.rs`

**Interfaces:**
- Produces in `axon_core::wire`:
  - `ErrorCode::HeaderNotAllowed` (serializes as `"header_not_allowed"`).
  - `Token`: adds `#[serde(default)] pub team_id: Option<TeamId>` and `#[serde(default)] pub team_name: Option<String>`.
  - `CreateTokenRequest`: adds `#[serde(default)] pub team_id: Option<TeamId>`.
- Produces in `axon_data::tokens`:
  ```rust
  pub struct TokenRow {
      pub id: GatewayTokenId,
      pub user_id: UserId,
      pub team_id: Option<TeamId>,
      pub team_name: Option<String>,
      pub name: String,
      pub prefix: String,
      pub expires_at: Option<OffsetDateTime>,
      pub last_used_at: Option<OffsetDateTime>,
      pub revoked_at: Option<OffsetDateTime>,
      pub created_at: OffsetDateTime,
  }
  pub struct NewToken<'a> {
      pub id: GatewayTokenId,
      pub user_id: UserId,
      pub team_id: Option<TeamId>,
      pub name: &'a str,
      pub prefix: &'a str,
      pub hash: &'a [u8; 32],
      pub expires_at: Option<OffsetDateTime>,
  }
  pub struct LiveToken {
      pub id: GatewayTokenId,
      pub user_id: UserId,
      pub team_id: Option<TeamId>,
      pub owner_issuer: String,
  }
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub struct RevokedToken {
      pub team_id: Option<TeamId>,
  }
  pub async fn revoke(
      conn: &mut PgConnection,
      user: UserId,
      id: GatewayTokenId,
      now: OffsetDateTime,
  ) -> Result<Option<RevokedToken>, DataError>;
  /// Locks the rows it returns until the transaction ends (`FOR UPDATE`).
  pub async fn list_live_for_member(
      conn: &mut PgConnection,
      team: TeamId,
      user: UserId,
      now: OffsetDateTime,
  ) -> Result<Vec<GatewayTokenId>, DataError>;
  ```
- Produces in `axon_data::audit`:
  ```rust
  AuditEvent::GatewayTokenCreated { user: UserId, team: Option<TeamId>, token: GatewayTokenId }
  AuditEvent::GatewayTokenRevoked { actor: UserId, user: UserId, team: Option<TeamId>, token: GatewayTokenId }
  ```

- [ ] **Step 1: Verify and create the work branch**

Check `git branch --show-current`. On `stage`, switch to `feat/g2-owners-on-the-gateway`:
```bash
git switch -c feat/g2-owners-on-the-gateway
```

- [ ] **Step 2: Write failing tests in `axon-core` and `axon-data`**

In `backend/crates/core/tests/wire.rs`, add `team_id: None, team_name: None` to the two `Token` literals and `ErrorCode::HeaderNotAllowed` to the list in `known_values_round_trip`.

Add tests in `backend/crates/data/tests/repos/schema.rs`, `tokens.rs`, and `audit.rs` (updating existing struct literals in `tokens.rs`, `audit.rs`, and `users.rs` to supply `team_id: None` / `team: None` / `actor`):

| File / Test | Asserts |
| --- | --- |
| `schema.rs::team_token_fk_enforces_membership_and_cascades_on_member_and_team_delete` | Inserting into `gateway_tokens` with a non-member `(team_id, user_id)` fails with SQLSTATE `23503`; inserting with `team_id = NULL` succeeds without membership; deleting the `team_members` row cascade-deletes only that team's token and keeps personal tokens; deleting the team's `owners` row cascade-deletes its team tokens |
| `tokens.rs::team_tokens_store_team_name_count_toward_cap_and_list_live_for_member` | `insert_capped` with `team_id: Some(team)` returns `team_id` and `team_name`; renaming the team updates `team_name` returned by `list_for_user`; `find_live_by_hash` returns `team_id: Some(team)`; personal + team tokens share the cap; `revoke` returns `Some(RevokedToken { team_id: Some(team) })` once and `None` on repeat; `list_live_for_member` returns only non-revoked, non-expired tokens for `(team, user)` ordered by `created_at, id`, excluding personal tokens, other teams' tokens, expired tokens, and revoked tokens; while another transaction holds an uncommitted `revoke` of one of them it waits, and after that commit it leaves the token out |
| `audit.rs::gateway_token_events_record_team_and_distinct_actor` | `GatewayTokenCreated { user, team: Some(team), token }` stores `actor_id = user`, `subject_user_id = Some(user)`, `subject_team_id = Some(team)`, `subject_id = Some(token)`; `GatewayTokenRevoked { actor: owner, user: member, team: Some(team), token }` stores `actor_id = owner`, `subject_user_id = Some(member)`, `subject_team_id = Some(team)`, `subject_id = Some(token)` |

- [ ] **Step 3: Run tests to verify they fail**

Run from repo root:
```bash
./db.sh test -p axon-core -p axon-data
```
Expected: FAIL to compile (`team_id`, `team_name`, `RevokedToken`, `list_live_for_member`, `HeaderNotAllowed` not defined).

- [ ] **Step 4: Implement wire types, migration, and repository updates**

1. `backend/crates/core/src/wire/enums.rs`: add `HeaderNotAllowed` to `ErrorCode`.
2. `backend/crates/core/src/wire/tokens.rs`: add `team_id` and `team_name` to `Token`, and `team_id` to `CreateTokenRequest` (all `#[serde(default)]`).
3. `backend/crates/data/migrations/0001_InitialSchema.sql`: add `team_id uuid` to `gateway_tokens`, add `FOREIGN KEY (team_id, user_id) REFERENCES team_members (team_id, user_id) ON DELETE CASCADE`, and add `CREATE INDEX ON gateway_tokens (team_id, user_id);`.
4. `backend/crates/data/src/tokens.rs`:
   - Update `TokenRow`, `NewToken`, `LiveToken`, and `Record`.
   - In `insert_capped`: insert `team_id`, and return the team's name from the same statement, because `query_as!` needs every field of `Record`: `RETURNING id, user_id, team_id, (SELECT name FROM teams WHERE id = gateway_tokens.team_id) AS "team_name?", name, ...` (in an `r#"..."#` string).
   - In `list_for_user`: `LEFT JOIN teams t ON t.id = g.team_id` selecting `t.name AS "team_name?"`.
   - In `find_live_by_hash`: select `t.team_id`.
   - In `revoke`: `UPDATE gateway_tokens SET revoked_at = $3 WHERE id = $2 AND user_id = $1 AND revoked_at IS NULL RETURNING team_id`, mapping to `Option<RevokedToken>`.
   - Add `list_live_for_member`: `SELECT id FROM gateway_tokens WHERE team_id = $1 AND user_id = $2 AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > $3) ORDER BY created_at, id FOR UPDATE`.
5. `backend/crates/data/src/audit.rs`: update `GatewayTokenCreated` and `GatewayTokenRevoked` variants and `columns()`.

- [ ] **Step 5: Update the callers so that the workspace compiles**

Mechanical changes only; the behavior comes in Tasks 2-4:
1. `backend/crates/auth/src/tokens.rs`: `team_id: None` in `NewToken`; `team: None` in `GatewayTokenCreated`; in `revoke`, return `ServiceError::NotFound` for `None` and record `GatewayTokenRevoked { actor: p.user_id, user: p.user_id, team: revoked.team_id, token: id }`.
2. `backend/crates/api/src/error.rs`: `ErrorCode::HeaderNotAllowed => (S::BAD_REQUEST, "Header not allowed")` in `describe`.
3. `backend/crates/api/src/convert.rs`: copy `team_id` and `team_name` in `token`.
4. `backend/crates/cli/src/commands/tokens.rs`: `team_id: None` in `CreateTokenRequest`; `backend/crates/cli/src/output.rs`: `team_id: None, team_name: None` in the `Token` fixtures. The JSON snapshots of `tokens list` and `tokens create` gain the two `null` fields: refresh them with `AXON_UPDATE_SNAPSHOTS=1` and inspect the diff.
5. Tests: `team_id: None` in `support::grant_token` (`axon-auth`) and in the `CreateTokenRequest` literals of `axon-client`.

- [ ] **Step 6: Regenerate the query cache and the OpenAPI document**

Run from repo root:
```bash
./db.sh prepare
cd backend && cargo xtask openapi
```
Expected: exit 0; `backend/.sqlx/`, `backend/openapi.json` and `web/src/api/schema.d.ts` change.

- [ ] **Step 7: Run tests and lint to verify they pass**

Run from repo root:
```bash
./db.sh test -p axon-core -p axon-data
./db.sh test -p axon-auth --test services tokens
./db.sh test -p axon-api --test api openapi
./db.sh test -p axon-cli --lib output
cd backend && cargo fmt --check && cargo clippy --workspace --all-targets --all-features -- -D warnings
```
Expected: PASS (all unit and repo tests green, including `constructor_guard` and `committed_openapi_is_current`; no lint findings in the workspace).

- [ ] **Step 8: Commit**

```bash
git add backend/ web/src/api/schema.d.ts
git commit -m "feat(core,data): add team_id to gateway tokens and owner audit events"
```

---

### Task 2: Team token lifecycle, lock coordination, and `Authenticated` scope (`axon-auth`)

**Files:**
- Modify: `backend/crates/auth/src/authenticate.rs`, `backend/crates/auth/src/tokens.rs`, `backend/crates/auth/src/teams.rs`, `backend/crates/auth/src/lib.rs`
- Modify (callers, no new behavior): `backend/crates/api/src/auth/mod.rs`, `backend/crates/api/src/routes/tokens.rs`, `backend/crates/api/tests/api/support.rs`
- Test: `backend/crates/auth/tests/services/redaction.rs`, `backend/crates/auth/tests/services/tokens.rs`, `backend/crates/auth/tests/services/teams.rs`, `backend/crates/auth/tests/services/api_key.rs`, `backend/crates/auth/tests/services/identity.rs`, `backend/crates/auth/tests/services/support.rs`

**Interfaces:**
- Consumes: Task 1's `axon_data::tokens::{NewToken, TokenRow, LiveToken, RevokedToken, insert_capped, revoke, list_live_for_member}` and `AuditEvent::GatewayToken{Created,Revoked}`.
- Produces in `axon_auth`:
  ```rust
  #[derive(Clone, Debug, PartialEq, Eq)]
  pub struct Authenticated {
      pub principal: Principal,
      /// Fixed owner scope for a gateway token; `None` for an OIDC access token or the local key.
      pub token_scope: Option<OwnerScope>,
  }
  ```
  - `Authenticator::authenticate(&self, credential: &Credential, group: RouteGroup) -> Result<Authenticated, AuthError>`
  - `Authenticator::authenticate_gated(&self, credential: &Credential, group: RouteGroup, provisioning_gate: &ProvisioningGate<'_>) -> Result<Authenticated, AuthError>`
  - `Tokens::create(&self, p: &Principal, name: &str, team_id: Option<TeamId>, expires_at: Option<OffsetDateTime>) -> Result<CreatedToken, ServiceError>`

- [ ] **Step 1: Write failing tests in `axon-auth`**

Update existing `tokens.create(&p, name, expires_at)` callers in `backend/crates/auth/tests/` to pass `None` for `team_id`, update `Started::call` in `support.rs` and `call` in `identity.rs` (keep returning `Result<Principal, AuthError>` via `.map(|auth| auth.principal)` and add `Started::call_auth` returning `Result<Authenticated, AuthError>`), and add tests in `backend/crates/auth/tests/services/tokens.rs` and `teams.rs`:

| Test | Asserts |
| --- | --- |
| `team_token_creation_requires_active_membership_and_shares_cap` | Active team member (both `Member` and `Owner`) creates a team token returning `team_id`/`team_name` and `GatewayTokenCreated { user, team: Some(team), token }`; `authenticate` on `RouteGroup::Gateway` returns `token_scope = Some(OwnerScope::team(actor, team))` while a personal token returns `Some(OwnerScope::personal(actor))` and OIDC JWT / local key return `None`; non-member and nonexistent team return `ServiceError::NotFound`; pending/disabled caller returns `AccountPending`/`AccountDisabled`; a caller disabled in the database whose principal is still active gets `AccountDisabled` for a team they are in, with no token row left, and `NotFound` both for a team they are not in and for a nonexistent one; team + personal tokens together hit `TokenLimitReached` at 50; a team owner's `tokens.list` never includes another member's tokens |
| `leaving_or_removal_revokes_only_live_team_tokens_with_right_actor` | Member has 1 live team token, 1 expired team token, 1 already-revoked team token, 1 token in another team, and 1 personal token; on leave, all 3 tokens of the left team are deleted from `gateway_tokens`, the other team's and personal tokens survive, and `audit_log` gets exactly 1 `gateway_token_revoked` row with `actor_id = member`, `subject_user_id = member`, `subject_team_id = team`, `subject_id = live_id`; repeating for owner-removes-member sets `actor_id = owner` and `subject_user_id = member`; rejoining the team does not restore the deleted tokens |
| `deleting_team_or_user_deletes_team_tokens_without_per_token_audit_events` | Deleting a team removes its team tokens via cascade and writes `team_deleted` with zero `gateway_token_revoked` rows; deleting a user removes their personal and team tokens via cascade and writes `user_deleted` with zero `gateway_token_revoked` rows |
| `concurrent_team_token_create_and_remove_member_leaves_no_orphan_token_or_missing_event` | Using a dedicated multi-connection pool: (a) removal first: a test transaction holds `teams::lock`; spawn `Teams::remove_member(team, member)` and wait with `support::wait_for_lock_waiters(&pool, 1)`, then spawn `Tokens::create(Some(team))` and wait for 2 waiters, then release the lock → the removal commits first, `Tokens::create` returns `NotFound`, 0 team tokens remain and no `gateway_token_created` event exists; (b) creation first: the same with the two calls spawned in the other order → `Tokens::create` succeeds, 0 team tokens remain, and its token has one `gateway_token_created` and one `gateway_token_revoked` event; (c) run 20 concurrent iterations of `Tokens::create(Some(team))` vs `Teams::remove_member(team, member)` (re-adding the member between runs) and assert after every run: 0 rows remain in `gateway_tokens` for `(team, member)`, and every `gateway_token_created` for `(team, member)` in that run has a matching `gateway_token_revoked` with the same `subject_id` |
| `revoking_a_token_during_a_removal_records_one_event` | A test transaction runs `tokens::revoke` on the member's live team token, records its `GatewayTokenRevoked` event and stays open; spawn `Teams::remove_member(team, member)` and wait with `support::wait_for_lock_waiters(&pool, 1)`; commit the revoke → the removal succeeds, the token row is gone, and `audit_log` holds exactly 1 `gateway_token_revoked` row for that `subject_id` |
| `api_key_mode_local_user_team_token_scopes_to_team_and_fails_in_oidc_mode` | Local user in `api_key` mode creates a team and a team token; authenticating on `RouteGroup::Gateway` yields `OwnerScope::team(local_actor, team)`; switching to `oidc` mode refuses that token with `Unauthenticated::WrongMode` |

- [ ] **Step 2: Run tests to verify they fail**

Run from repo root:
```bash
./db.sh test -p axon-auth
```
Expected: FAIL to compile (`Authenticated` not defined, `Tokens::create` arity mismatch).

- [ ] **Step 3: Implement `Authenticated`, team-scoped `Tokens::create`/`revoke`, and `Teams::remove_member` token audit**

1. `backend/crates/auth/src/authenticate.rs` & `lib.rs`:
   - Define and re-export `Authenticated { pub principal: Principal, pub token_scope: Option<OwnerScope> }`.
   - In `with_access_token` and `with_local_key` (local key match): return `Authenticated { principal, token_scope: None }`.
   - In `with_gateway_token`: map `live.team_id` to `OwnerScope::personal` or `OwnerScope::team` (with scoped `#[expect(clippy::disallowed_methods, reason = "the composite foreign key binds the live token to an existing membership")]`) and return `Authenticated { principal, token_scope: Some(scope) }`.
2. `backend/crates/auth/src/tokens.rs`:
   - Update `Tokens::create` signature to take `team_id: Option<TeamId>`.
   - After `p.require_active()?`, `clean_name`, `expires_at` check, and token generation, inside the transaction:
     - If `let Some(team) = team_id`: call `teams::lock(&mut tx, team)` (`false` → `ServiceError::NotFound`), then `teams::member_role(&mut tx, team, p.user_id).await?.ok_or(ServiceError::NotFound)?`. Do not call `ensure_active_user` between them: a disabled user whose cached principal is still active would get 404 for a team that does not exist and 403 for one that does.
     - Call `tokens::insert_capped(&mut tx, &new, MAX_LIVE_TOKENS, now)` (locks `users FOR NO KEY UPDATE`, preserving lock order: team → user) and, as today, `ensure_active_user(&mut tx, p.user_id).await?` before matching its outcome, so a disabled member gets `AccountDisabled` and the insert is rolled back.
     - Record `AuditEvent::GatewayTokenCreated { user: p.user_id, team: team_id, token: row.id }`.
   - `Tokens::revoke` already records the token's team (Task 1).
3. `backend/crates/auth/src/teams.rs`:
   - In `Teams::remove_member`: after the last-owner check (while holding `teams::lock`), call `let live_tokens = tokens::list_live_for_member(&mut tx, team, user, self.ctx.clock.now()).await?;`, then `teams::remove_member(&mut tx, team, user).await?`, then for each `token` in `live_tokens` record `AuditEvent::GatewayTokenRevoked { actor: p.user_id, user, team: Some(team), token }`. The list locks the token rows, so a revoke under way is waited for and not recorded twice.
4. Callers in `axon-api`, so that the workspace compiles: `auth/mod.rs` stores `authenticated.principal` in the extensions (the token scope follows in Task 3), `routes/tokens.rs` passes `request.team_id` to `Tokens::create`, and `support::gateway_token` in `backend/crates/api/tests/api/support.rs` passes `None`.

- [ ] **Step 4: Run tests to verify they pass**

Run from repo root:
```bash
./db.sh test -p axon-auth
cd backend && cargo fmt --check && cargo clippy --workspace --all-targets --all-features -- -D warnings
```
Expected: PASS (all unit and integration tests green, including the redaction test `logs_never_show_credentials` and the concurrency race test).

- [ ] **Step 5: Commit**

```bash
git add backend/crates/auth/ backend/crates/api/
git commit -m "feat(auth): support team gateway tokens, lock coordination, and owner scopes"
```

---

### Task 3: `X-Axon-Owner`, `GatewayAuth` with `OwnerScope`, CORS, `/api/v1/tokens`, and `axon-client` tests (`axon-api`, `axon-client`)

**Files:**
- Modify: `backend/crates/api/src/error.rs`, `backend/crates/api/src/routes/tokens.rs`, `backend/crates/api/src/auth/mod.rs`, `backend/crates/api/src/auth/extract.rs`, `backend/crates/api/src/auth/scope.rs`, `backend/crates/api/src/layers/mod.rs`, `backend/crates/api/src/lib.rs`, `backend/crates/api/src/testkit.rs`
- Regenerate: `backend/openapi.json`, `web/src/api/schema.d.ts`
- Test: `backend/crates/api/tests/api/auth.rs`, `backend/crates/api/tests/api/me_tokens.rs`, `backend/crates/api/tests/api/layers.rs`, `backend/crates/api/tests/api/support.rs`, `backend/crates/client/tests/client/api.rs`

**Interfaces:**
- Consumes: Task 2's `axon_auth::Authenticated`, `Tokens::create(..., team_id, ...)`, and Task 1's `ErrorCode::HeaderNotAllowed`.
- Produces in `axon_api`:
  - `pub const AXON_OWNER_HEADER: HeaderName = HeaderName::from_static("x-axon-owner");` (defined in `auth/scope.rs`, re-exported at crate root).
  - `pub struct GatewayAuth { pub principal: Principal, pub scope: OwnerScope }` (defined in `auth/scope.rs`, re-exported at `axon_api::GatewayAuth`).
  - `GET /v1/testkit/whoami` (`testkit` feature only) returns `{ ...user fields..., "owner": "<uuid>", "is_personal": <bool> }`.
  - CORS `allow_headers` includes `x-axon-owner`.
  - `POST /api/v1/tokens` accepts optional `team_id`; `GET /api/v1/tokens` returns `team_id` and `team_name` on every `Token`.

- [ ] **Step 1: Write failing tests in `axon-api` and `axon-client`**

Add tests in `backend/crates/api/tests/api/auth.rs`, `me_tokens.rs`, `layers.rs`, and `backend/crates/client/tests/client/api.rs` (adding a `team_gateway_token` helper to `backend/crates/api/tests/api/support.rs`):

| File / Test | Asserts |
| --- | --- |
| `auth.rs::choosing_the_owner_table_in_oidc_and_api_key_modes` | Exercises every row of Contract 05's "Choosing the owner" table in both `oidc` and `api_key` modes across both `Authorization: Bearer` and `x-api-key`: personal gateway token → `owner = user.id, is_personal = true`; team gateway token → `owner = team.id, is_personal = false`; OIDC JWT / local key without `X-Axon-Owner` → `owner = user.id, is_personal = true`; with `X-Axon-Owner = user.id` → `owner = user.id, is_personal = true`; with `X-Axon-Owner = team.id` (tested for both `TeamRole::Owner` and `TeamRole::Member`) → `owner = team.id, is_personal = false` |
| `auth.rs::gateway_token_with_x_axon_owner_is_always_header_not_allowed` | Personal gateway token + `X-Axon-Owner` (own user id, team id, empty, malformed, non-UTF-8 bytes, two headers) and team gateway token + `X-Axon-Owner` (same team id, own user id, malformed, non-UTF-8 bytes, two headers) all return 400 `header_not_allowed` in both `oidc` and `api_key` modes |
| `auth.rs::x_axon_owner_enforces_membership_rejects_duplicates_and_is_ignored_on_api_v1` | With OIDC JWT and local key: `X-Axon-Owner` holding a team the caller is not in (tested for both regular member and active `admin`), another user's id, or a random UUID returns 404 `not_found`; malformed string, empty value, non-UTF-8 bytes, or two `X-Axon-Owner` headers returns 400 `bad_request`; sending `X-Axon-Owner` (valid team, non-member team, malformed) to `/api/v1/me`, `/api/v1/testkit/scope`, and `/api/v1/testkit/teams/{id}/scope` is completely ignored (200 with expected scope) |
| `auth.rs::authentication_is_checked_before_x_axon_owner` | With `X-Axon-Owner` set (valid id, malformed): an invalid gateway token and a revoked one return 401 `unauthenticated`, not 400 `header_not_allowed`; a pending and a disabled user with an OIDC JWT return 403 `account_pending` / `account_disabled`, not 400 or 404 |
| `auth.rs::a_malformed_x_axon_owner_is_never_echoed_or_logged` | A malformed `X-Axon-Owner` holding a sentinel text, sent with an OIDC JWT (400 `bad_request`) and with a gateway token (400 `header_not_allowed`): the sentinel is in neither the problem body nor the captured logs (capture them as `layers.rs::real_authentication_never_logs_credentials` does) |
| `auth.rs::removed_member_loses_team_token_and_header_access_at_once_and_rejoin_does_not_restore_token` | Member authenticates with both OIDC JWT and team gateway token (warming principal cache); owner removes member; the very next `/v1/testkit/whoami` call with the team gateway token is 401 `unauthenticated` and with OIDC JWT + `X-Axon-Owner: <team>` is 404 `not_found`; member rejoins via invite; old team token stays 401 `unauthenticated` while OIDC JWT + `X-Axon-Owner: <team>` succeeds again |
| `me_tokens.rs::team_tokens_create_list_reflect_rename_and_hide_from_other_members` | `POST /api/v1/tokens` with `team_id` returns 201 with `token.team_id` and `token.team_name`; non-member gets 404 `not_found`; malformed `team_id` gets 422 `validation_failed`, as for any JSON of the wrong shape; renaming the team updates `team_name` in `GET /api/v1/tokens`; team owner's `GET /api/v1/tokens` does not list another member's team token |
| `layers.rs::cors_allows_the_web_origin_without_credentials` | Assert `access-control-allow-headers` includes `x-axon-owner` |
| `client/tests/client/api.rs::team_tokens_round_trip` | `Session::create_token` with `team_id: Some(team)` and `Session::tokens` return matching `team_id` and `team_name` |

- [ ] **Step 2: Run tests to verify they fail**

Run from repo root:
```bash
./db.sh test -p axon-api -p axon-client
```
Expected: FAIL (`whoami` returns no `owner`, `X-Axon-Owner` is ignored, CORS lacks `x-axon-owner`). The `/api/v1/tokens` and `axon-client` tests can pass already, because Tasks 1 and 2 pass `team_id` through.

- [ ] **Step 3: Implement `GatewayAuth`, `X-Axon-Owner`, CORS, and `/api/v1/tokens` updates**

1. `backend/crates/api/src/error.rs`: the mapping exists since Task 1; add a unit test asserting 400 `header_not_allowed`.
2. `backend/crates/api/src/convert.rs`: no change; `team_id` and `team_name` are copied since Task 1.
3. `backend/crates/api/src/routes/tokens.rs`: update the 404 response description in `#[utoipa::path]` (the account is gone, or the caller is not a member of the team), then run `cargo xtask openapi` in `backend/`.
4. `backend/crates/api/src/auth/mod.rs`:
   - Keep storing `authenticated.principal` in `request.extensions_mut()` (Task 2).
   - When `let Some(scope) = authenticated.token_scope`, store `GatewayTokenScope(scope)` (`pub(super) struct GatewayTokenScope(pub OwnerScope);`) in `request.extensions_mut()`.
   - Re-export `GatewayAuth` and `AXON_OWNER_HEADER` from `scope`.
5. `backend/crates/api/src/auth/extract.rs`: remove `GatewayAuth` (moved to `scope.rs`).
6. `backend/crates/api/src/auth/scope.rs` & `lib.rs`:
   - Define `pub const AXON_OWNER_HEADER: HeaderName = HeaderName::from_static("x-axon-owner");` and `pub struct GatewayAuth { pub principal: Principal, pub scope: OwnerScope }`.
   - Implement `FromRequestParts<ApiState> for GatewayAuth` per the decision table above (active principal → check `GatewayTokenScope` vs `X-Axon-Owner` count → parse single UTF-8 `OwnerId` → personal shortcut or `teams::member_role` DB check → `OwnerScope::team` with scoped `#[expect(clippy::disallowed_methods, reason = "membership was checked on this request just above")]`).
   - Re-export `AXON_OWNER_HEADER` from `lib.rs`.
7. `backend/crates/api/src/layers/mod.rs`: add `crate::AXON_OWNER_HEADER` to CORS `.allow_headers([...])`.
8. `backend/crates/api/src/testkit.rs`: update `whoami` to take `GatewayAuth { principal, scope }` and return `GatewayWhoami { user, owner: scope.owner(), is_personal: scope.is_personal() }` with `#[serde(flatten)]` on `user`.

- [ ] **Step 4: Run tests to verify they pass**

Run from repo root:
```bash
./db.sh test -p axon-core -p axon-api -p axon-client
cd backend && cargo fmt --check && cargo clippy --workspace --all-targets --all-features -- -D warnings
```
Expected: PASS (all API, client, and `constructor_guard` tests green, including `committed_openapi_is_current`).

- [ ] **Step 5: Commit**

```bash
git add backend/crates/api/ backend/crates/client/ backend/openapi.json web/src/api/schema.d.ts
git commit -m "feat(api): resolve gateway owners via team tokens and X-Axon-Owner"
```

---

### Task 4: CLI `axon tokens create --team` and `OWNER` column (`axon-cli`)

**Files:**
- Modify: `backend/crates/cli/src/args.rs`, `backend/crates/cli/src/commands/tokens.rs`, `backend/crates/cli/src/commands/mod.rs` (test literal), `backend/crates/cli/src/output.rs`
- Update: `backend/crates/cli/tests/snapshots/tokens_*`
- Test: `backend/crates/cli/tests/cli/commands.rs`

**Interfaces:**
- Consumes: Task 1's `wire::{Token, CreateTokenRequest}`, `Session::teams()` and `Session::create_token(...)`.
- Produces in `axon_cli`:
  - `TokensCreateArgs.team: Option<String>` (`--team <TEAM>`).
  - `resolve_team_selector(selector: &str, memberships: &[TeamMembership]) -> Result<TeamId, CliError>` (pure helper, unit-tested).
  - `render_tokens_list`: 6-column aligned table `NAME  OWNER  TOKEN  EXPIRES  LAST USED  ID` (`"Personal"` or `team_name`, accent on `TOKEN`).
  - `render_token_created_notice`: adds `  Owner: <team_name or Personal>\n` on stderr; stdout remains solely `<secret>\n`.

- [ ] **Step 1: Write failing unit and integration tests in `axon-cli`**

Add `team: None` to the existing `TokensCreateArgs` literals in `src/args.rs`, `src/commands/mod.rs` and `tests/cli/commands.rs`.

1. In `backend/crates/cli/src/args.rs`: assert `axon tokens create ci --team Platform --expires 30` parses `team: Some("Platform")`.
2. In `backend/crates/cli/src/commands/tokens.rs` (`#[cfg(test)]`): unit-test `resolve_team_selector` for exact UUID (lower/upper), exact name, case-insensitive ASCII & Unicode name, ambiguous case-insensitive name (asserts `ExitStatus::Usage` and both team ids in error text), team name colliding with another team's UUID (ambiguous → exit 2 listing both ids), unknown selector (exit 2), and blank selector (exit 2).
3. In `backend/crates/cli/tests/cli/commands.rs`:

| Test | Asserts |
| --- | --- |
| `tokens_create_team_resolves_case_insensitively_and_exits_2_on_ambiguity` | User creates teams `"Core"` and `"core"`: `axon tokens create ci --team CORE` exits `ExitStatus::Usage` (2), stderr contains both team ids, and `axon tokens list --json` stays empty; `axon tokens create ci --team <id-of-Core>` exits `0`, stdout is bare `axk_...` secret, stderr mentions `"Core"`, `axon tokens list` shows `OWNER` = `"Core"`, `axon tokens list --json` includes `team_id` and `team_name`, and calling `/v1/testkit/whoami` with the printed secret returns `owner == <id-of-Core>` and `is_personal == false`; creating a uniquely named team `"Infra"` and passing `--team infra` succeeds and sets `team_name == "Infra"`; passing `--team nonexistent` exits `2` |
| `tokens_create_refuses_a_blank_team_before_opening_a_session` | Signed out, `axon tokens create ci --team ""` and `--team "   "` exit `ExitStatus::Usage` (2), not with the "not signed in" error |

- [ ] **Step 2: Run CLI tests to verify they fail**

Run from repo root:
```bash
./db.sh test -p axon-cli
```
Expected: FAIL to compile (`team` field missing on `TokensCreateArgs`).

- [ ] **Step 3: Implement `--team` resolution, `OWNER` column, and update snapshots**

1. `backend/crates/cli/src/args.rs`: add `#[arg(long)] pub team: Option<String>` to `TokensCreateArgs`.
2. `backend/crates/cli/src/commands/tokens.rs`:
   - Implement `resolve_team_selector(selector: &str, memberships: &[TeamMembership]) -> Result<TeamId, CliError>`: trim; refuse empty; parse optional `TeamId`; collect matching memberships where `parsed_id == Some(m.team.id) || m.team.name.to_lowercase() == needle.to_lowercase()`, deduplicated by `m.team.id`; 1 → `Ok(id)`, 0 → `Err(CliError::Usage(format!("no team matches {needle:?}")))`, >1 → `Err(CliError::Usage(...))` listing every matching `  {id}  {name}`.
   - In `create`: refuse a blank `--team` (`trim().is_empty()`) with `CliError::Usage` next to the `--expires` check, before the session is opened. Only call `session.teams().await?` when `args.team` is `Some`; pass resolved `team_id` in `CreateTokenRequest`.
3. `backend/crates/cli/src/output.rs`:
   - Extend `TOKEN_HEADERS` to `["NAME", "OWNER", "TOKEN", "EXPIRES", "LAST USED", "ID"]` (accent index `Some(2)`).
   - Add `  Owner: {}\n` line to `render_token_created_notice` (`token.team_name.as_deref().unwrap_or("Personal")`).
   - Update fixture `token_ci()` in `output.rs` tests to carry a sample team (`team_id: Some(...)`, `team_name: Some("Platform")`) and `token_laptop()` as personal (`team_id: None`, `team_name: None`), then refresh the `tokens_*` snapshots with `AXON_UPDATE_SNAPSHOTS=1` and inspect the diff.

- [ ] **Step 4: Run CLI tests to verify they pass**

Run from repo root:
```bash
./db.sh test -p axon-cli
cd backend && cargo fmt --check && cargo clippy --workspace --all-targets --all-features -- -D warnings
```
Expected: PASS (all unit, snapshot, and integration tests green).

- [ ] **Step 5: Commit**

```bash
git add backend/crates/cli/
git commit -m "feat(cli): add --team to axon tokens create and show token owner"
```

---

### Task 5: Update Rust bridge (`app/rust/`) and regenerate the FRB bindings

**Files:**
- Modify: `app/rust/src/api/types.rs`, `app/rust/src/api/mod.rs`, `app/rust/src/tests.rs`, `app/rust/tests/bridge.rs`
- Modify: `app/lib/l10n/app_en.arb`, `app/lib/ui/widgets/problem_alert.dart`
- Regenerate: `app/rust/src/frb_generated.rs`, `app/lib/bridge/**`, `app/lib/l10n/generated/**`

**Interfaces:**
- Consumes: Task 1–3 wire and API changes.
- Produces in `axon_app_bridge`:
  - `_ErrorCode::HeaderNotAllowed` (mirrored to Dart `ErrorCode.headerNotAllowed`).
  - `BridgeToken`: adds `pub team_id: Option<String>` and `pub team_name: Option<String>`.
  - `AxonSession::create_token(&self, name: String, team_id: Option<String>, expires_at: Option<String>) -> Result<BridgeCreatedToken, ApiError>`.

- [ ] **Step 1: Update `app/rust/src/api/types.rs`, `app/rust/src/api/mod.rs`, and add bridge test**

1. In `app/rust/src/api/types.rs`:
   - Add `HeaderNotAllowed` to `_ErrorCode`.
   - Add `pub team_id: Option<String>` and `pub team_name: Option<String>` to `BridgeToken` and map them exhaustively in `From<wire::Token> for BridgeToken`.
2. In `app/rust/src/api/mod.rs`:
   - Update `AxonSession::create_token` to accept `team_id: Option<String>`, parse via `team_id.as_deref().map(parse_id).transpose()?`, and pass `team_id` in `CreateTokenRequest`.
3. In `app/rust/src/tests.rs`: add `team_id: None, team_name: None` to the two `wire::Token` literals.
4. In `app/rust/tests/bridge.rs`:
   - Update existing `create_token` call sites to pass `None` for `team_id`.
   - Add test `create_and_list_team_token_through_bridge`: creates a team, creates a team token with `Some(team.id)`, asserts `BridgeCreatedToken.token.team_id == Some(team.id)` and `team_name == Some(team.name)`, lists via `session.tokens()` and asserts both personal and team tokens round-trip, and asserts invalid `team_id` UUID fails locally before HTTP while a non-member UUID returns `ApiErrorKind::Problem` / `ErrorCode::NotFound`.

- [ ] **Step 2: Regenerate the FRB bindings and cover the new error code in Dart**

1. Run `cargo xtask bridge` in `backend/`. Expected: exit 0; `app/rust/src/frb_generated.rs` and `app/lib/bridge/**` change.
2. The new `ErrorCode.headerNotAllowed` breaks the exhaustive `switch` of `errorCodeText`, so its text belongs to this commit:
   - `app/lib/l10n/app_en.arb`: add `"errorsHeaderNotAllowed": "That header cannot be used with this credential."`, then run `flutter gen-l10n --suppress-analytics` in `app/`.
   - `app/lib/ui/widgets/problem_alert.dart`: add `ErrorCode.headerNotAllowed => l10n.errorsHeaderNotAllowed,`.

- [ ] **Step 3: Verify bridge tests and codegen checks**

Run from repo root:
```bash
cd backend && cargo xtask openapi --check && cargo xtask bridge --check
cd ..
bash scripts/ci/bridge-clippy.sh
./db.sh test --manifest-path ../app/rust/Cargo.toml --features testkit --test bridge
(cd app/rust && cargo test --lib)
cd app && flutter analyze --suppress-analytics && flutter test test/widgets_test.dart --suppress-analytics
```
Expected: PASS on all checks, bridge unit and integration tests, and the Dart analyzer. The generated `createToken` takes `teamId` as an optional parameter, so the Flutter client compiles before Task 7 uses it.

- [ ] **Step 4: Commit**

```bash
git add app/rust/ app/lib/
git commit -m "feat(app): carry team tokens and header_not_allowed through the bridge"
```

---

### Task 6: Web client token owner picker and list column (`web/`)

**Files:**
- Modify: `web/src/i18n/locales/en-US.json`
- Modify: `web/src/pages/tokens-page.tsx`, `web/src/pages/team-detail-page.tsx`
- Modify: `web/src/test/msw/handlers.ts`, `web/src/pages/tokens-page.test.tsx`

**Interfaces:**
- Consumes: the `web/src/api/schema.d.ts` regenerated in Tasks 1 and 3 (`Token.{team_id, team_name}`, `CreateTokenRequest.team_id`, `ErrorCode` `"header_not_allowed"`).
- Produces:
  - `TokensPage` renders `Owner` column (`Personal` or `token.team_name`) and `SelectField` labeled `Owner` (`htmlFor="token-owner"`, default `""` = Personal, options for `state.me.teams` labeled `<id.slice(-8)> · <name>` when two teams share a name).
  - `TeamDetailPage` invalidates `queryKeys.tokens` on team rename, leave, and delete.

- [ ] **Step 1: Write failing component tests in `web/src/pages/tokens-page.test.tsx`**

Update `sampleToken` in `web/src/test/msw/handlers.ts` to default `team_id: null, team_name: null`, and add tests in `web/src/pages/tokens-page.test.tsx`:

| Test | Asserts |
| --- | --- |
| `tokens_list_shows_personal_and_team_owners` | Table renders column header `Owner`, displays `"Personal"` for a personal token and the team's name (`"Core platform"`) for a team token |
| `create_token_defaults_to_personal_and_submits_selected_team` | With two teams in `me.teams` (including two teams sharing `"Core"` whose ids differ only in the last 8 characters, so that their labels must differ), Owner select defaults to `"Personal"` and omits `team_id` on submit; choosing a team sends `team_id: <id>` in `POST /api/v1/tokens`, reveals the secret once, refreshes the list, and resets Owner back to `"Personal"` when reopened |
| `create_token_refreshes_me_when_selected_team_returns_404` | Submitting a team token whose `POST /api/v1/tokens` returns 404 `not_found` shows `ProblemAlert` (`not_found`) and calls `GET /api/v1/me`, which no longer lists the team; the token list is fetched again and no longer shows the tokens of that team; the Owner select then shows `"Personal"`, and a second submit sends a body without `team_id` |

- [ ] **Step 2: Run web tests to verify they fail**

Run in `web/`:
```bash
pnpm exec vitest run src/pages/tokens-page.test.tsx
```
Expected: FAIL (`Owner` column and `Owner` select not rendered).

- [ ] **Step 3: Implement web i18n, `TokensPage` owner column + picker, and `TeamDetailPage` invalidation**

1. `web/src/i18n/locales/en-US.json`:
   - Under `errors`: `"header_not_allowed": "That header cannot be used with this credential."`
   - Under `tokens`: `"columns_owner": "Owner"`, `"owner_label": "Owner"`, `"owner_personal": "Personal"`, and update `"create_description": "Choose an owner, give the token a name, and choose when it expires."`.
2. `web/src/pages/tokens-page.tsx`:
   - Read `const { apiClient, state, refreshMe } = useAuth();` and `const teams = state.status === "authenticated" ? state.me.teams : [];`.
   - Add `owner` state (`useState("")`, reset to `""` in `resetCreate()`), and derive `const selectedOwner = teams.some(({ team }) => team.id === owner) ? owner : "";`. The select's `value` and the request both use `selectedOwner`, never `owner`: a controlled select whose value has no option shows the first one, so a stale id would show Personal and submit the old team.
   - Helper `formatTeamOption(team, duplicateNames)` returns `duplicateNames.has(team.name) ? `${team.id.slice(-8)} · ${team.name}` : team.name`.
   - Add `Owner` `<th scope="col">` and `<td>` right after Name (`min-w-[640px]` on `<table>`, inside existing `data-scroll-region=""`). Render `token.team_name` in `body text-ink wrap-anywhere` or `t("tokens.owner_personal")` in `body text-ink-muted`.
   - Add `<SelectField label={t("tokens.owner_label")} htmlFor="token-owner" ...>` right after Name in the create form.
   - Build POST body omitting `team_id` when `selectedOwner === ""` and setting `team_id: selectedOwner` otherwise. In `catch`, if `problem.code === "not_found" && selectedOwner !== ""`, call `void refreshMe()` and `void queryClient.invalidateQueries({ queryKey: queryKeys.tokens })`.
3. `web/src/pages/team-detail-page.tsx`:
   - Call `void queryClient.invalidateQueries({ queryKey: queryKeys.tokens })` alongside `queryKeys.teams` on team rename, leave, and delete.

- [ ] **Step 4: Run web checks to verify they pass**

Run in `web/`:
```bash
pnpm exec vitest run src/pages/tokens-page.test.tsx src/pages/teams-pages.test.tsx
pnpm run typecheck
pnpm run lint
pnpm run format:check
pnpm run build
```
Expected: PASS, with only the two named test files run. The whole Vitest suite runs once, in Task 8.

- [ ] **Step 5: Commit**

```bash
git add web/
git commit -m "feat(web): add team owner selection and column to Tokens page"
```

---

### Task 7: Flutter client token owner picker and list (`app/`)

**Files:**
- Modify: `app/lib/l10n/app_en.arb` (and regenerate `app/lib/l10n/generated/**`)
- Modify: `app/lib/services/axon_bridge.dart`, `app/lib/services/rust_axon_bridge.dart`
- Modify: `app/lib/ui/screens/tokens_screen.dart`, `app/lib/ui/screens/team_detail_screen.dart`
- Modify: `app/test/fakes/fake_axon_bridge.dart`, `app/test/tokens_screen_test.dart`, `app/test/visual_capture_test.dart`

**Interfaces:**
- Consumes: Task 5's generated `app/lib/bridge/**` (`BridgeToken.{teamId, teamName}`, `ErrorCode.headerNotAllowed`, `AxonSession.createToken(name:, teamId:, expiresAt:)`).
- Produces:
  - `AxonBridge.createToken({required String name, String? teamId, String? expiresAt})`.
  - `TokensScreen`: `OWNER` column in `_TokenTable` (`>= 600px`), `Owner` metadata row in `_TokenListItem` (`< 600px`), and `Owner` button wrap in `_CreateTokenDialog` (default `Personal` + every team in `me.teams`, labeling duplicate names `<last 8 chars of id> · <name>`).

- [ ] **Step 1: Write failing widget tests in `app/test/tokens_screen_test.dart`**

Update `FakeAxonBridge.createToken` and `_token` helper in `app/test/tokens_screen_test.dart` to support `teamId`/`teamName` (recording every call as `createToken:$name:${teamId ?? ''}:${expiresAt ?? ''}`). In `closing_token_reveal_wipes_secret_and_never_persists`, change the two `'createToken:ci-runner:'` prefixes to `'createToken:ci-runner::'`. Add tests:

| Test | Asserts |
| --- | --- |
| `tokens_shows_personal_and_team_owners_in_table_and_phone_list` | At `1280x800`, `_TokenTable` renders `OWNER` header aligned with `token-owner-<id>` cells showing `"Personal"` and `"Core platform"`; at `360x800`, `_TokenList` shows `"OWNER"` + `"Personal"` / `"Core platform"` with no overflow in light and dark themes and passes `textContrastGuideline`, `labeledTapTargetGuideline`, and `iOSTapTargetGuideline` |
| `tokens_create_defaults_to_personal_submits_selected_team_and_refreshes_on_404` | With two teams in `me.teams` (plus duplicate-name disambiguation check), `Personal` starts selected (`Semantics(selected: true)`); selecting a team and submitting passes `teamId` to `bridge.createToken`; a 404 `not_found` error shows `ProblemAlert` and triggers a `bridge.me()` refresh that no longer lists the team and a second `bridge.tokens()` call, after which `Personal` is selected and a second submit passes `teamId: null`; two teams with the same long name and ids that differ only in the last 8 characters show different labels at `360x800`; long team names inside `_CreateTokenDialog` at `360x800` produce zero layout exceptions and pass accessibility guidelines |

- [ ] **Step 2: Run Flutter tests to verify they fail**

Run in `app/`:
```bash
flutter test test/tokens_screen_test.dart --suppress-analytics
```
Expected: FAIL to compile (`AxonBridge.createToken` has no `teamId`).

- [ ] **Step 3: Implement Flutter l10n, bridge adapter, `TokensScreen`, and `TeamDetailScreen` invalidation**

1. `app/lib/l10n/app_en.arb`:
   - Add `"tokensColumnsOwner": "Owner"`, `"tokensOwnerLabel": "Owner"`, `"tokensOwnerPersonal": "Personal"`.
   - Update `"tokensCreateDescription": "Choose an owner, give the token a name, and choose when it expires."`.
   - Run `cd app && flutter gen-l10n --suppress-analytics`.
2. `app/lib/services/axon_bridge.dart` and `app/lib/services/rust_axon_bridge.dart`: add optional `String? teamId` to `createToken` and forward `teamId: teamId` to `_active.createToken(...)`.
3. `app/lib/ui/screens/tokens_screen.dart`:
   - `_TokenTable`: widen minimum width to `math.max(constraints.maxWidth, 760.0)` (at least 744 keeps `EXPIRES` and `LAST USED` as wide as today) and add `OWNER` column (flex 2) after `NAME`, rendering `token.teamName ?? l10n.tokensOwnerPersonal` (`key: ValueKey('token-owner-${token.id}')`, `colors.ink` for team, `colors.inkMuted` for Personal).
   - `_TokenListItem`: add `Owner` metadata row above `Expires` (`AxonTypography.body` in `colors.ink` for team / `colors.inkMuted` for Personal, right-aligned, wrapping cleanly).
   - `_CreateTokenDialog`: in `build`, `ref.watch` `authControllerProvider` for `teams`, so that a refresh rebuilds the picker (`state is AuthAuthenticated ? state.me.teams : const <BridgeTeamMembership>[]`); add `String? _teamId;` (default `null` = Personal) and a helper `_selectedTeamId(teams)` that returns `_teamId` when `teams` still holds it and `null` otherwise; the selected state of the buttons and `_submit` (which gets `teams` with `ref.read`) both use the helper, never `_teamId` itself; render Owner label + `Wrap` of small `AxonButton`s (`Personal` + each team, labeling duplicate names `${team.id.substring(math.max(0, team.id.length - 8))} · ${team.name}`, id first because `AxonButton` cuts off the end); pass the selected team id as `teamId` to `createToken`; on `api.code == ErrorCode.notFound` for a submitted team id, call `unawaited(controller.refreshMe())` and `ref.invalidate(tokensProvider)`.
4. `app/lib/ui/screens/team_detail_screen.dart`: call `ref.invalidate(tokensProvider)` on team rename, leave, and delete.
5. `app/test/visual_capture_test.dart`: add a team token (`teamId: 'team-core', teamName: 'Core platform team'`) to `tokensBridge`.

- [ ] **Step 4: Run Flutter format, analyze, and tests**

Run in `app/`:
```bash
dart --suppress-analytics format --output=none --set-exit-if-changed lib test integration_test
flutter analyze --suppress-analytics
flutter test test/tokens_screen_test.dart test/teams_screens_test.dart test/services_test.dart test/session_fetch_test.dart test/visual_capture_test.dart --suppress-analytics
```
Expected: PASS (zero format diffs, zero analyzer issues, the named tests green). The whole Flutter suite runs once, in Task 8.

- [ ] **Step 5: Commit**

```bash
git add app/
git commit -m "feat(app): add team owner selection and display to Flutter Tokens screen"
```

---

### Task 8: Documentation, human verification checklist, and full gate run

**Files:**
- Modify: `docs/security.md`, `README.md`, `CONTEXT.md` (if any refinement needed)
- Create: `docs/plans/2026-12-31-g2-owners-on-the-gateway-verification.md`

**Interfaces:**
- Consumes: Tasks 1–7 complete and passing.
- Produces: Updated security guide covering gateway owners and team tokens, human verification companion for G2 exit, and green full-repository verification.

- [ ] **Step 1: Update `docs/security.md` and `README.md`, and check `CONTEXT.md`**

1. In `docs/security.md`:
   - Under `### Gateway tokens`, document team tokens: nullable `team_id` with composite foreign key `(team_id, user_id) REFERENCES team_members ON DELETE CASCADE`; permanent deletion on leave, removal, user deletion, or team deletion (rejoining never restores them); per-live-token `gateway_token_revoked` audit events on leave/removal coordinated under the team lock with token creation; team owners never view members' tokens; personal and team tokens share the 50-token cap; strict owner isolation (a token has one immutable owner and any request carrying both a gateway token and `X-Axon-Owner` is refused with 400 `header_not_allowed`).
   - Add a `### Gateway owners` subsection (under `## Trust boundary` or `## Credentials`) documenting `X-Axon-Owner`: accepted only on `/v1/*` with an OIDC access token or the local key; ignored on `/api/v1/*`; live membership read on every request; malformed/duplicate values are 400 `bad_request`; non-member teams (including for admins), other users' ids, and unknown ids all return 404 `not_found`.
2. In `README.md`, "Use the CLI": say in the `tokens create ci` bullet that the token acts for the user, and that `--team <id or name>` makes it act for one of their teams.
3. Review `CONTEXT.md` entries for `gateway token`, `owner`, and `owner scope` to confirm zero drift with Contract 05 G2.

- [ ] **Step 2: Create `docs/plans/2026-12-31-g2-owners-on-the-gateway-verification.md`**

Write the human verification checklist for G2 exit (checks requiring a running development stack with seeded accounts, Zitadel, or real devices). Each entry states the check, why an agent cannot do it (it needs the user's consent, their sign-in, or a person looking at a device or listening to a screen reader), and its trigger, which is the G2 exit for all of them:
1. Note that `0001_InitialSchema.sql` changed in place, so an existing local `development` database must be recreated (`./db.sh drop development`, with explicit user consent) before restarting the stack.
2. Live team-token round trip across all three clients against the running development stack (`oidc` mode):
   - **Web** (`/tokens`): create a personal token and a team token, verify Owner column in light and dark themes at 360 px and desktop, verify one-time reveal + copy + wipe on Done, verify leaving/removing deletes the team token and writes `gateway_token_revoked` in `/admin/audit`.
   - **Flutter** (Windows and Android emulator): create a personal token and a team token, verify Owner column (desktop) and Owner metadata row (phone 360 px) in light and dark themes, verify touch targets and screen-reader announcements (Narrator / TalkBack).
   - **CLI**: `axon tokens create ci --team <name>` (case-insensitive) and `--team <id>`, verify ambiguous name exits `2` listing ids, and verify `axon tokens list` shows `OWNER`. Calls to `/v1/*` are not a human check here: the integration tests of Task 3 cover them, and the front doors come with G5.

- [ ] **Step 3: Run the full repository verification suite**

Run every gate from `AGENTS.md`:
```bash
# In backend/:
cd backend
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo deny check
cargo check -p axon --no-default-features --features server
cargo check -p axon --no-default-features --features cli
cargo xtask openapi --check
cargo xtask tokens --check
cargo xtask bridge --check

# From repository root:
cd ..
./db.sh test --workspace --exclude axon-server
./db.sh test -p axon-server
./db.sh test --manifest-path ../app/rust/Cargo.toml --features testkit --test bridge
./js.sh check
bash scripts/ci/clippy.sh
bash scripts/ci/testkit-free.sh
bash scripts/ci/rust-toolchain-sync.sh
bash scripts/ci/bridge-clippy.sh
bash scripts/ci/openapi-breaking.sh
AXON_TEST_JOBS=8 bash tests/scripts/run.sh docs

# In app/:
cd app
dart --suppress-analytics format --output=none --set-exit-if-changed lib test integration_test
flutter analyze --suppress-analytics
flutter test --suppress-analytics
cd rust && cargo fmt --check && cargo deny check && cargo test --lib
```
Expected: Every single command exits `0` with zero warnings and zero failures.

- [ ] **Step 4: Commit**

```bash
git add docs/security.md README.md CONTEXT.md docs/plans/2026-12-31-g2-owners-on-the-gateway-verification.md
git commit -m "docs(security): document gateway owners and add G2 verification checklist"
```
