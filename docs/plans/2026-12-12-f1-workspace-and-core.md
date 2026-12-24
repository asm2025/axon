# F1: Workspace and core Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Create the `backend/` Cargo workspace with every crate of contract 02 as a compiling library, the core types of `axon-core`, and an `axon` binary with `server` and `cli` features whose `--version` names the features it carries.

**Architecture:** One workspace at `backend/` with an explicit member list (`crates/<name>` plus `xtask`). Shared package metadata, dependency versions, lints and profiles live in the root `Cargo.toml`; every crate inherits them. `axon-core` gets id newtypes, `Clock`, `IdGenerator`, the identity enums, `Actor` and `OwnerScope`. Every other library crate is empty until its phase fills it.

**Tech Stack:** Rust 1.100.1 (edition 2024, resolver 3), `uuid` (v7), `chrono`, `clap` (derive), `serde`, `thiserror`, `cargo-deny` 0.20.

**Spec:** `docs/contracts/02. Foundation.md` (phase F1), with `docs/contracts/01. Vision and architecture.md` ([Rust practices](../contracts/01.%20Vision%20and%20architecture.md#rust-practices), [Crate dependencies](../contracts/01.%20Vision%20and%20architecture.md#crate-dependencies), [Data model](../contracts/01.%20Vision%20and%20architecture.md#data-model)).

**Carried-over work:** `docs/plans/` holds no `*-deferred.md`, `*-verification.md` or `*-verification-deferred.md` file yet, so no entry is pulled into this plan. F1 itself writes one entry to `docs/plans/2026-12-12-f1-workspace-and-core-deferred-done.md` (the `chrono` advisory, Task 3).

## Global Constraints

- Every path below is relative to the repository root; every `cargo` command runs in `backend/`.
- `rust-toolchain.toml`: `channel = "1.100.1"` (the current stable release), `profile = "minimal"`, components `rustfmt` and `clippy`. `rust-version = "1.98"` (the contract's minimum supported version; clippy's `incompatible_msrv` lint flags any standard library API newer than it), `edition = "2024"`, `resolver = "3"`. Moving to a newer stable is its own deliberate change.
- `[workspace.package]`: `version = "0.1.0"`, `license = "MIT"`, `publish = false`, plus edition and rust-version. Every crate uses `x.workspace = true` for each of these and `[lints] workspace = true`.
- Every external dependency is declared once in `[workspace.dependencies]` and used with `dep.workspace = true`. Version specs are `"<major>.<minor>"` for 1.x crates and `"0.<minor>"` for 0.x crates. Internal crates are declared there as `{ path = "crates/<dir>" }`, each by the change that first depends on it: cargo's `unused_workspace_dependencies` lint warns about an entry no crate uses. In F1 only `axon` depends on internal crates, so only `axon-server` and `axon-cli` are declared.
- Lints: `unsafe_code = "forbid"`; `clippy::all` and `clippy::pedantic` at `warn` (priority `-1`); `clippy::unwrap_used`, `clippy::expect_used` and `clippy::panic` at `deny`. Tests may unwrap, expect and panic (`clippy.toml`). A pedantic warning is fixed, not silenced; where silencing is right, use a scoped `#[expect(lint, reason = "…")]`, never `#[allow]`. Two pedantic lints shape every public item below, so write them in from the start: `must_use_candidate` (every public function or method that returns a value and has no side effect gets `#[must_use]`: constructors, `from_uuid`, `as_uuid`, `generate`, `as_str`, the getters, `is_personal`) and `doc_markdown` (type, function and crate names in doc comments go in backticks).
- Library crates use `thiserror`; no `anyhow` in F1 (none of the four crates that may use it needs it yet).
- No `unwrap`, `expect` or `panic!` outside tests; a poisoned `Mutex` is recovered with `PoisonError::into_inner`.
- US English in every identifier, comment, doc and commit message.
- Commit messages are Conventional Commits and end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`; every commit command below passes it as a second `-m`, so copy the commands as written.

## Review Focus

- `axon` run with no arguments prints its help and exits 2 (usage error), not 0 with no output. Test: `no_arguments_prints_help_and_exits_2` (Task 2).
- An unknown argument or subcommand (for example `axon serve` before F6, or `axon --bogus`) exits 2. Test: `unknown_argument_exits_2` (Task 2).
- `OwnerScope` and `Actor` have private fields, so a scope is only ever built through `OwnerScope::personal` or `OwnerScope::team`, never by a struct literal in another crate. Tests: `personal_scope_owner_is_actor_user`, `team_scope_owner_is_team` (Task 5).
- Each single-feature build reports only its own feature in `--version`, and the `cli` build does not link `axon-server` (nor the `server` build `axon-cli`). Tests: `version_prints_version_and_features` run under each feature set, plus the `cargo tree` checks of Task 6.
- Ids parsed from user input never panic: malformed text is an error naming the id kind, and any valid UUID (uppercase, a non-v7 version, a fixed id such as the tombstone user's in F4) is accepted. Tests: `id_from_str_rejects_malformed_input`, `id_from_str_accepts_uppercase_and_non_v7` (Task 4).
- The test `IdGenerator` used from many threads at once never repeats an id. Test: `sequential_id_generator_is_unique_across_threads` (Task 3).
- `Actor::new` and `OwnerScope::team` are public, because `axon-core` sits below every crate that calls them and Rust cannot limit a public function to one downstream crate. `clippy.toml` disallows both (`disallowed-methods` resolves names, so a type alias, a renamed import, `<Actor>::new` or a function pointer is caught too), and each allowed call site carries a scoped `#[expect(clippy::disallowed_methods, reason = "…")]`. A guard test limits where that expect may appear (`axon-auth`, `axon-api`; `Actor::new` itself only in `axon-auth`), refuses `clippy::all` and `clippy::style` in code, keeps every crate on the workspace lints, and checks the `clippy.toml` paths against the sources. Tests: `restricted_constructors_and_their_lint_appear_only_where_allowed`, `every_crate_keeps_the_workspace_lints`, `clippy_toml_disallows_the_constructors_at_their_current_paths`, and three tests of the guard's own rules (Task 5).
- No build warns, cargo's own lints included: `-D warnings` covers rustc and clippy only, so the exit gate also reads the `cargo build` output (Task 6).

## Out of scope (owned elsewhere)

- `clippy.toml`'s `disallowed-methods` entries for `reqwest`: F2, together with `axon-http` and the `reqwest` dependency they name. F2 also adds the `axon-http` factory file (not the whole crate) to the guard's allowed places for `clippy::disallowed_methods`.
- The `wire` module, the `openapi` feature and the `Unknown` variants of wire enums: F6. The F1 identity enums are domain types without serde and without `Unknown`; F6's wire enums are separate and convert to them.
- `sqlx` mappings for ids and enums: F4 (the enums expose `as_str` and `FromStr` for it).
- `serve`, `healthcheck` and the "this build lacks the feature" message (exit 2): F6.
- `AGENTS.md`, `README.md` and the other repository files: contract 03, I1 and I8.

## File structure

```text
backend/
  Cargo.toml                 # workspace root: members, package, dependencies, lints, profiles
  Cargo.lock                 # committed (the workspace ships binaries)
  rust-toolchain.toml
  clippy.toml
  deny.toml
  .cargo/config.toml         # aliases, SQLX_OFFLINE, AXON_SECRETS_FILE
  crates/
    core/                    # axon-core
      src/lib.rs             # module declarations and re-exports
      src/clock.rs           # Clock, SystemClock, ManualClock
      src/id_generator.rs    # IdGenerator, SystemIdGenerator, SequentialIdGenerator
      src/ids.rs             # id newtypes, ParseIdError
      src/identity.rs        # UserRole, UserStatus, TeamRole, ParseEnumError, Actor
      src/scope.rs           # OwnerScope
      tests/constructor_guard.rs  # where the Actor and team OwnerScope constructors may be allowed
    config/ http/ crypto/ data/ auth/ api/ server/ client/ cli/
                             # axon-config … axon-cli: Cargo.toml + src/lib.rs (crate doc comment only)
    axon/                    # axon bin crate: src/main.rs, tests/cli.rs
  xtask/                     # xtask bin: src/main.rs
```

---

### Task 1: Workspace skeleton

**Files:**
- Create: `backend/Cargo.toml`, `backend/rust-toolchain.toml`, `backend/clippy.toml`, `backend/deny.toml`, `backend/.cargo/config.toml`
- Create: `backend/crates/{core,config,http,crypto,data,auth,api,server,client,cli}/Cargo.toml` and `src/lib.rs`
- Create: `backend/crates/axon/Cargo.toml`, `backend/crates/axon/src/main.rs`
- Create: `backend/xtask/Cargo.toml`, `backend/xtask/src/main.rs`

**Interfaces:**
- Produces: packages `axon-core`, `axon-config`, `axon-http`, `axon-crypto`, `axon-data`, `axon-auth`, `axon-api`, `axon-server`, `axon-client`, `axon-cli` (libraries), `axon` (bin, features `server` and `cli`) and `xtask` (bin); the workspace dependency names `uuid`, `chrono`, `clap`, `serde`, `serde_json`, `thiserror`.

- [x] **Step 1: Write `backend/Cargo.toml`**

  - `[workspace]`: `resolver = "3"`, `members` listed one by one (`crates/core`, `crates/config`, `crates/http`, `crates/crypto`, `crates/data`, `crates/auth`, `crates/api`, `crates/server`, `crates/client`, `crates/cli`, `crates/axon`, `xtask`). No glob: `crates/providers/` (05) will hold nested crates.
  - `[workspace.package]` and `[workspace.lints]` per Global Constraints.
  - `[workspace.dependencies]`: `axon-server` and `axon-cli` by path (the only internal crates a crate depends on in F1; see Global Constraints), and
    `uuid = { version = "1.29", features = ["v7", "serde"] }`,
    `chrono = { version = "0.4", default-features = false, features = ["now"] }` (`now` gives `Utc::now()` and implies `std`; `clock` would add local-timezone support and its `iana-time-zone`, `android-tzdata`, `core-foundation-sys` and `windows-link` dependencies, which nothing in F1 needs; 04 adds `clock` if the CLI shows local times),
    `clap = { version = "4.6", features = ["derive"] }`,
    `serde = { version = "1.0", features = ["derive"] }`,
    `serde_json = "1.0"`,
    `thiserror = "2.0"`.
  - Profiles:

    ```toml
    [profile.dev]
    debug = "line-tables-only"

    [profile.dev.package."*"]
    opt-level = 3

    [profile.release]
    lto = "fat"
    codegen-units = 1

    [profile.dist]
    inherits = "release"
    lto = "thin"
    ```

- [x] **Step 2: Write `rust-toolchain.toml`, `clippy.toml`, `deny.toml` and `.cargo/config.toml`**

  - `rust-toolchain.toml` per Global Constraints (`profile = "minimal"` keeps rustup from also downloading the docs component on CI, in Docker and on a new machine).
  - `clippy.toml`: `allow-unwrap-in-tests = true`, `allow-expect-in-tests = true`, `allow-panic-in-tests = true`. Task 5 adds `disallowed-methods`.
  - `deny.toml` (cargo-deny 0.20 format): `[graph] all-features = true`; `[advisories]` with defaults (no ignores; Task 3 adds the one `chrono` ignore, with a reason and a deferred entry); `[licenses]` with an `allow` list of permissive licenses only (start from `MIT`, `Apache-2.0`, `Unicode-3.0`; add another permissive SPDX id only when `cargo deny check licenses` names it for the current tree, never a copyleft one), `confidence-threshold = 0.93`, `[licenses.private] ignore = true`; `[bans] multiple-versions = "deny"`, `wildcards = "deny"`, `allow-wildcard-paths = true`; a duplicate that cannot be removed goes into `[bans] skip` with a `reason`; `[sources] unknown-registry = "deny"`, `unknown-git = "deny"`.
  - `.cargo/config.toml`:

    ```toml
    [alias]
    xtask = "run --package xtask --"
    serve = "run --package axon --no-default-features --features server -- serve"
    cli = "run --package axon --no-default-features --features cli --"

    [env]
    SQLX_OFFLINE = "true"
    AXON_SECRETS_FILE = { value = "../!ref/vault/development/axon.env", relative = true }
    ```

    No `force = true` anywhere (02, [Layering](../contracts/02.%20Foundation.md#layering)).

- [x] **Step 3: Create the ten library crates**

  Each `Cargo.toml` names the package (`axon-core`, …), inherits the workspace package fields and lints, and has no dependencies yet (Task 3 adds `axon-core`'s). Each `src/lib.rs` holds only a `//!` doc line naming the crate's concern from 01's ownership table, for example `//! Configuration: environments, layering, secrets file and the redacted dump.` and, for `axon-cli`, that contract 04 fills it.

- [x] **Step 4: Create the `axon` bin crate and `xtask`**

  - `crates/axon/Cargo.toml`: `[[bin]] name = "axon"`; dependencies `clap.workspace = true`, `axon-server = { workspace = true, optional = true }`, `axon-cli = { workspace = true, optional = true }`; `[features] default = ["server", "cli"]`, `server = ["dep:axon-server"]`, `cli = ["dep:axon-cli"]`. `src/main.rs` is `fn main() {}` until Task 2.
  - `xtask/Cargo.toml`: package `xtask`, no dependencies. `src/main.rs`: prints `usage: cargo xtask <task>` and `no tasks yet` to stderr and returns `ExitCode::from(2)`.

- [x] **Step 5: Verify the workspace builds and passes the gates**

  Run, in `backend/`:

  ```bash
  cargo build --workspace
  cargo fmt --all --check
  cargo clippy --workspace --all-targets --all-features -- -D warnings
  cargo test --workspace
  cargo deny check
  ```

  Expected: each exits 0; `Cargo.lock` is created; `cargo metadata --no-deps --format-version 1` lists 12 packages.

- [x] **Step 6: Commit**

  ```bash
  git add backend docs/plans/2026-12-12-f1-workspace-and-core.md
  git commit -m "build: add the backend workspace and its crates" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
  ```

### Task 2: `axon` binary with features and `--version`

**Files:**
- Modify: `backend/crates/axon/src/main.rs`
- Test: `backend/crates/axon/tests/cli.rs`

**Interfaces:**
- Consumes: the `axon` crate and its features from Task 1.
- Produces: `axon --version` printing `axon <version> (features: <list>)`, where `<list>` is `server, cli`, `server`, `cli` or `none`. F6 and 04 add subcommands to the same `clap` parser.

- [x] **Step 1: Write the failing tests in `tests/cli.rs`**

  ```rust
  use std::process::Command;

  fn axon() -> Command {
      Command::new(env!("CARGO_BIN_EXE_axon"))
  }

  fn expected_features() -> &'static str {
      if cfg!(all(feature = "server", feature = "cli")) {
          "server, cli"
      } else if cfg!(feature = "server") {
          "server"
      } else if cfg!(feature = "cli") {
          "cli"
      } else {
          "none"
      }
  }

  #[test]
  fn version_prints_version_and_features() {
      let out = axon().arg("--version").output().unwrap();
      assert!(out.status.success());
      assert_eq!(
          String::from_utf8(out.stdout).unwrap(),
          format!("axon {} (features: {})\n", env!("CARGO_PKG_VERSION"), expected_features())
      );
  }

  #[test]
  fn no_arguments_prints_help_and_exits_2() {
      let out = axon().output().unwrap();
      assert_eq!(out.status.code(), Some(2));
      let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
      assert!(text.contains("Usage: axon"), "{text}");
  }

  #[test]
  fn unknown_argument_exits_2() {
      for arg in ["serve", "--bogus"] {
          let out = axon().arg(arg).output().unwrap();
          assert_eq!(out.status.code(), Some(2), "{arg}");
      }
  }
  ```

- [x] **Step 2: Run them to verify they fail**

  Run: `cargo test -p axon --test cli`
  Expected: FAIL, all three tests: the empty `main` ignores its arguments and exits 0 with no output, so neither the version line, nor the help, nor exit code 2 appears.

- [x] **Step 3: Implement the parser in `main.rs`**

  A `#[derive(clap::Parser)] struct Cli` with `#[command(name = "axon", bin_name = "axon", version = VERSION, about = …, arg_required_else_help = true)]` and no arguments yet. `bin_name` is set because clap otherwise takes it from the program path, so the help would read `Usage: axon.exe` on Windows; with it, the help is the same on every OS. `const VERSION: &str` is chosen with the same four `cfg!` branches as the test, each a `concat!(env!("CARGO_PKG_VERSION"), " (features: …)")`. `main` calls `Cli::parse()` and returns. Each feature's crate is linked with `#[cfg(feature = "server")] use axon_server as _;` (and the same for `cli`), so cargo's `unused_dependencies` lint stays quiet and a single-feature build carries exactly its crate until F6 and 04 call into them.

- [x] **Step 4: Run the tests under every feature set**

  Run:

  ```bash
  cargo test -p axon --test cli
  cargo test -p axon --test cli --no-default-features --features server
  cargo test -p axon --test cli --no-default-features --features cli
  cargo test -p axon --test cli --no-default-features
  ```

  Expected: 3 tests pass in each run.

- [x] **Step 5: Commit**

  ```bash
  git add backend/crates/axon
  git commit -m "feat(axon): print the version and enabled features" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
  ```

### Task 3: `Clock` and `IdGenerator`

**Files:**
- Modify: `backend/crates/core/Cargo.toml` (dependencies `uuid`, `chrono`)
- Create: `backend/crates/core/src/clock.rs`, `backend/crates/core/src/id_generator.rs`
- Modify: `backend/crates/core/src/lib.rs` (modules, re-exports)
- Test: `#[cfg(test)] mod tests` in each new file

**Interfaces:**
- Produces, re-exported at the crate root:
  - `pub trait Clock: Send + Sync { fn now(&self) -> chrono::DateTime<chrono::Utc>; }`
  - `pub struct SystemClock;` (`Clone, Copy, Debug, Default`), `impl Clock`.
  - `pub struct ManualClock` (`Clone, Debug`; clones share one time): `pub fn new(start: DateTime<Utc>) -> Self`, `pub fn set(&self, now: DateTime<Utc>)`, `pub fn advance(&self, by: chrono::TimeDelta)`, `impl Clock`.
  - `pub trait IdGenerator: Send + Sync { fn next_uuid(&self) -> uuid::Uuid; }`
  - `pub struct SystemIdGenerator;` (`Clone, Copy, Debug, Default`): `Uuid::now_v7()`.
  - `pub struct SequentialIdGenerator` (`Debug, Default`): `pub fn new() -> Self`. The n-th call (n from 1) returns `uuid::Builder::from_unix_timestamp_millis(0, &bytes).into_uuid()`, where `bytes: [u8; 10]` holds `n` as a big-endian `u64` in its last 8 bytes, so ids are valid v7 and sort in call order. The counter is an `AtomicU64`.

- [x] **Step 1: Write the failing tests**

  - `system_clock_returns_current_time`: `SystemClock.now()` is within 5 s of `Utc::now()`.
  - `manual_clock_starts_at_given_time_and_advances`: `new(t)` then `now() == t`; `advance(TimeDelta::seconds(90))` gives `t + 90 s`; `set(u)` gives `u`.
  - `manual_clock_clones_share_time`: advancing one clone moves the other.
  - `system_id_generator_yields_v7`: two ids have `get_version_num() == 7`, differ, and the second is greater.
  - `sequential_id_generator_yields_increasing_v7_ids`: the first three ids are v7, strictly increasing, and the first equals `Builder::from_unix_timestamp_millis(0, &[0, 0, 0, 0, 0, 0, 0, 0, 0, 1]).into_uuid()`.
  - `sequential_id_generator_is_unique_across_threads`: 8 threads share one generator (`Arc`) and take 1 000 ids each; the `HashSet` of all ids has 8 000 entries.

- [x] **Step 2: Run them to verify they fail**

  Run: `cargo test -p axon-core`
  Expected: FAIL to compile (types not defined).

- [x] **Step 3: Implement `clock.rs` and `id_generator.rs` per the Interfaces block**

  `ManualClock` holds `Arc<Mutex<DateTime<Utc>>>` and recovers a poisoned lock with `PoisonError::into_inner`.

- [x] **Step 4: Run the tests to verify they pass**

  Run: `cargo test -p axon-core`, `cargo clippy -p axon-core --all-targets -- -D warnings` and `cargo deny check` (`uuid` and `chrono` enter the dependency graph here, so a new license or duplicate version shows up at this task, not at the exit gate)
  Expected: 6 tests pass; no warnings; `cargo deny check` exits 0.

  Outcome: `cargo deny check advisories` reported `chrono` as unmaintained (RUSTSEC-2026-0543; no vulnerability, no upgrade). The `Clock` interface fixes `chrono`, so `deny.toml` ignores that advisory with a reason, and `docs/plans/2026-12-12-f1-workspace-and-core-deferred-done.md` hands the choice of a date-time crate to F4.

- [x] **Step 5: Commit**

  ```bash
  git add backend/crates/core backend/Cargo.lock
  git commit -m "feat(core): add Clock and IdGenerator with system and test implementations" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
  ```

### Task 4: Id newtypes

**Files:**
- Modify: `backend/crates/core/Cargo.toml` (dependencies `serde`, `thiserror`; dev-dependency `serde_json`)
- Create: `backend/crates/core/src/ids.rs`
- Modify: `backend/crates/core/src/lib.rs`
- Test: `#[cfg(test)] mod tests` in `ids.rs`

**Interfaces:**
- Consumes: `IdGenerator` (Task 3).
- Produces, re-exported at the crate root, one newtype per entity of 01's data model that has a UUID id, generated by one `macro_rules!` taking the type name and its kind text:

  | Type | Kind text |
  | --- | --- |
  | `OwnerId` | `owner` |
  | `UserId` | `user` |
  | `TeamId` | `team` |
  | `TeamInviteId` | `team invite` |
  | `GatewayTokenId` | `gateway token` |
  | `DeviceId` | `device` |
  | `ProviderCredentialId` | `provider credential` |
  | `RouteId` | `route` |
  | `RouteStepId` | `route step` |
  | `ConversationId` | `conversation` |
  | `MessageId` | `message` |
  | `ProjectId` | `project` |
  | `AgentSessionId` | `agent session` |
  | `LimitPolicyId` | `limit policy` |
  | `KaggleSessionId` | `Kaggle session` |
  | `UsageEventId` | `usage event` |
  | `AuditEventId` | `audit event` |

  Each type: `pub struct XId(Uuid)` deriving `Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize` with `#[serde(transparent)]`; `pub const fn from_uuid(Uuid) -> Self`; `pub const fn as_uuid(self) -> Uuid`; `pub fn generate(ids: &(impl IdGenerator + ?Sized)) -> Self`; `Display` (hyphenated lowercase); `FromStr<Err = ParseIdError>` accepting any UUID text `uuid::Uuid::parse_str` accepts (any version, any case).
  `#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)] #[error("invalid {kind} id")] pub struct ParseIdError { pub kind: &'static str }`.
  `impl From<UserId> for OwnerId` and `impl From<TeamId> for OwnerId`, keeping the UUID (users and teams share their id with their `owners` row).

- [x] **Step 1: Write the failing tests**

  - `id_display_and_from_str_round_trip`: a generated `UserId` → `to_string()` → `parse::<UserId>()` gives the same id; the text is 36 lowercase characters.
  - `id_from_str_rejects_malformed_input`: `"not-a-uuid"` and `""` parsed as `TeamInviteId` give `Err(ParseIdError { kind: "team invite" })`, whose `to_string()` is `"invalid team invite id"`.
  - `id_from_str_accepts_uppercase_and_non_v7`: `"67E55044-10B1-426F-9247-BB680E5FE0C8"` (a v4 UUID) parses as `UserId` and displays as `"67e55044-10b1-426f-9247-bb680e5fe0c8"`.
  - `id_serializes_as_bare_string`: `serde_json::to_string(&id)` is the quoted `Display` text; deserializing it gives the id back; deserializing `123` and `"nope"` fails.
  - `generate_uses_the_generator`: with a fresh `SequentialIdGenerator`, `UserId::generate(&g).as_uuid()` equals the generator's first id as given in Task 3, and the next `TeamId::generate(&g)` is greater.
  - `user_and_team_ids_convert_to_owner_id_with_same_uuid`.

- [x] **Step 2: Run them to verify they fail**

  Run: `cargo test -p axon-core ids`
  Expected: FAIL to compile.

- [x] **Step 3: Implement `ids.rs` per the Interfaces block**

- [x] **Step 4: Run the tests to verify they pass**

  Run: `cargo test -p axon-core`, `cargo clippy -p axon-core --all-targets -- -D warnings` and `cargo deny check` (`serde`, `thiserror` and the `serde_json` dev-dependency enter the graph here)
  Expected: all tests pass; no warnings; `cargo deny check` exits 0.

- [x] **Step 5: Commit**

  ```bash
  git add backend/crates/core backend/Cargo.lock
  git commit -m "feat(core): add UUIDv7 id newtypes for every entity" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
  ```

### Task 5: Identity enums, `Actor` and `OwnerScope`

**Files:**
- Create: `backend/crates/core/src/identity.rs`, `backend/crates/core/src/scope.rs`, `backend/crates/core/tests/constructor_guard.rs`
- Modify: `backend/crates/core/src/lib.rs`
- Test: `#[cfg(test)] mod tests` in each new file

**Interfaces:**
- Consumes: `UserId`, `TeamId`, `OwnerId` (Task 4).
- Produces, re-exported at the crate root:
  - `pub enum UserRole { Admin, Member }`, `pub enum UserStatus { Pending, Active, Disabled }`, `pub enum TeamRole { Owner, Member }`, each deriving `Clone, Copy, Debug, PartialEq, Eq, Hash`, with `pub const fn as_str(self) -> &'static str`, `Display` (same text) and `FromStr<Err = ParseEnumError>`. The texts are exactly `admin`, `member`; `pending`, `active`, `disabled`; `owner`, `member`. Parsing is exact (case-sensitive, no trimming).
  - `#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)] #[error("unknown {kind}: {value:?}")] pub struct ParseEnumError { pub kind: &'static str, pub value: String }`, with kinds `user role`, `user status`, `team role`.
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct Actor { user_id: UserId, role: UserRole }`: the signed-in user a request acts as. Fields are private: `pub const fn new(user_id: UserId, role: UserRole) -> Self`, `pub const fn user_id(self) -> UserId`, `pub const fn role(self) -> UserRole`. The doc comment on `new` says that only `axon-auth` builds an `Actor`, from a verified `Principal` (F5).
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct OwnerScope { actor: Actor, owner: OwnerId }` with private fields, so another crate cannot build a scope with a struct literal and skip the constructors: `pub fn personal(actor: Actor) -> Self` (owner = the actor's own `OwnerId`), `pub fn team(actor: Actor, team: TeamId) -> Self`, the getters `pub const fn actor(self) -> Actor` and `pub const fn owner(self) -> OwnerId`, and `pub fn is_personal(self) -> bool`. The doc comment on `team` says that only the F6 `Scope` extractor and the services, after checking membership and team role, build a team scope. No other constructor, setter or `From` impl exists.
  - `clippy.toml` `disallowed-methods`: `axon_core::identity::Actor::new` and `axon_core::OwnerScope::team`, each with a reason. `Actor::new` is named by its module path because clippy does not resolve `axon_core::Actor::new` through the crate-root re-export (it does resolve `axon_core::OwnerScope::team`). Each allowed call site, tests included (clippy has no in-tests exemption for this lint), carries a scoped `#[expect(clippy::disallowed_methods, reason = "…")]`. The doc comments on `Actor::new` and `OwnerScope::team` say so and name the guard.
  - `tests/constructor_guard.rs`: walks `backend/` (skipping `target`, `tests`, `benches` and dot directories). In Rust files, as whole tokens on non-comment lines before a file's first `#[cfg(test)]`: `clippy::disallowed_methods` only under `crates/auth/src/` and `crates/api/src/`; `Actor::new` only under `crates/core/src/` and `crates/auth/src/`; `clippy::all` and `clippy::style` nowhere. Every member `Cargo.toml` has `[lints] workspace = true` and no `[lints.*]` table; the workspace `Cargo.toml` sets no `disallowed_methods` or `style` level. `clippy.toml` holds both paths, and the sources still show them (`impl Actor {` and `pub const fn new(` in `identity.rs`, `impl OwnerScope {` and `pub fn team(` in `scope.rs`, `pub use scope::OwnerScope;` in `lib.rs`), because clippy only warns about a path it cannot resolve. A phase that adds an allowed call site in another crate extends the rules in the same change, with the narrowest path prefix.

- [x] **Step 1: Write the failing tests**

  - `enum_strings_round_trip`: every variant of the three enums: `as_str()` is the text listed above, `to_string()` equals it, and parsing it gives the variant back.
  - `enum_from_str_rejects_other_case_and_unknown`: `"Admin"`, `"root"` and `""` fail as `UserRole`; `"root"` gives `ParseEnumError { kind: "user role", value: "root".into() }` displaying `unknown user role: "root"`; `" active"` fails as `UserStatus`.
  - `actor_getters_return_constructor_values`: `Actor::new(user, UserRole::Admin)` gives back `user` from `user_id()` and `UserRole::Admin` from `role()`.
  - `personal_scope_owner_is_actor_user`: `OwnerScope::personal(actor).owner() == OwnerId::from(actor.user_id())`, `actor()` is `actor`, and `is_personal()`.
  - `team_scope_owner_is_team`: `OwnerScope::team(actor, team).owner() == OwnerId::from(team)`, `actor()` is `actor`, and `!is_personal()`.
  - `restricted_constructors_and_their_lint_appear_only_where_allowed`: the scan reaches `crates/core/src/scope.rs` and finds no violation.
  - `every_crate_keeps_the_workspace_lints`: every member manifest inherits the workspace lints; the workspace manifest lowers neither lint.
  - `clippy_toml_disallows_the_constructors_at_their_current_paths`.
  - `guard_flags_lint_names_and_direct_calls_outside_allowed_crates`: in a `crates/data/src/` file, an expect of `clippy::disallowed_methods`, `axon_core::Actor::new(…)`, `#[allow(clippy::all)]` and `#![expect(clippy::style)]` are each reported with file and line; `Actor::new` in `crates/api/src/` and `clippy::all` in `crates/auth/src/` are reported.
  - `guard_allows_owning_crates_comments_and_test_code`: the expect and `Actor::new` in `crates/auth/src/`, the expect in `crates/api/src/`, a comment, `ReActor::new`, `clippy::all_things` and code after `#[cfg(test)]` are not reported.
  - `guard_checks_member_and_workspace_manifests`: a manifest with `[lints.clippy]` instead of `[lints] workspace = true` gives both violations; `style = "allow"` and `disallowed_methods = "allow"` in the workspace lints are reported.

- [x] **Step 2: Run them to verify they fail**

  Run: `cargo test -p axon-core`
  Expected: FAIL to compile.

- [x] **Step 3: Implement `identity.rs` and `scope.rs` per the Interfaces block**

- [x] **Step 4: Run the tests to verify they pass**

  Run: `cargo test -p axon-core` and `cargo clippy -p axon-core --all-targets -- -D warnings`; then plant each bypass and revert it: a type alias calling `Actor::new` in `crates/core/src/lib.rs` (clippy fails), an expect of `clippy::disallowed_methods` in `crates/data/src/lib.rs`, `[lints.clippy]` in place of `[lints] workspace = true` in `crates/data/Cargo.toml`, and the `OwnerScope::team` entry removed from `clippy.toml` (each fails the guard).
  Expected: all tests pass; no warnings; every planted bypass fails.

- [x] **Step 5: Commit**

  ```bash
  git add backend/crates/core
  git commit -m "feat(core): add identity enums, Actor and OwnerScope" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
  ```

### Task 6: Phase exit gate

**Files:** none new; fixes go to the files they concern.

- [x] **Step 1: Run the F1 exit checks in `backend/`**

  ```bash
  cargo build --workspace
  cargo fmt --all --check
  cargo clippy --workspace --all-targets --all-features -- -D warnings
  cargo test --workspace
  cargo check -p axon --no-default-features --features server
  cargo check -p axon --no-default-features --features cli
  cargo test -p axon --test cli --no-default-features --features server
  cargo test -p axon --test cli --no-default-features --features cli
  cargo deny check
  cargo run -p axon -- --version
  ```

  Expected: every command exits 0; `cargo build --workspace` prints no warning (cargo's `unused_dependencies` and `unused_workspace_dependencies` lints included); the last prints `axon 0.1.0 (features: server, cli)`.

- [x] **Step 2: Check the single-feature dependency trees**

  ```bash
  cargo tree -p axon --no-default-features --features cli -e normal,build --prefix none
  cargo tree -p axon --no-default-features --features server -e normal,build --prefix none
  ```

  Expected: the `cli` tree lists `axon-cli` and no `axon-server`; the `server` tree lists `axon-server` and no `axon-cli`.

- [x] **Step 3: Check the working tree**

  Run: `git status --short` from the repository root.
  Expected: clean; `backend/target/` is ignored and `backend/Cargo.lock` is tracked.

- [x] **Step 4: Fix every issue found, then commit any fixes**

  Every issue found in this phase, minor ones included, is fixed here. Only an issue that cannot be fixed inside F1 goes to `docs/plans/2026-12-12-f1-workspace-and-core-deferred-done.md` (issue, why not now, trigger). F1 has no human checks, so no `-verification.md` is expected.

  Outcome: the branch review found that cargo warned about the unused `axon-server` and `axon-cli` dependencies of `axon` and about eight unused internal workspace dependencies, and that any crate could build an `Actor` or a team `OwnerScope`. Fixed by the `use … as _` links (Task 2), the narrowed `[workspace.dependencies]` (Task 1), and the `disallowed-methods` entries with their guard test (Task 5); a first text-only guard missed type aliases and `<Actor>::new`, so clippy's name resolution replaced it. The deferred file keeps the `chrono` entry and adds one for I7: CI must fail when clippy reports a `clippy.toml` path it cannot resolve. All exit checks above pass.
