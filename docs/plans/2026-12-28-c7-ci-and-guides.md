# C7: CI and Guides Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Complete Contract 04's CI gates and client agent guides: add the `web` and `app` jobs (including the Android QA/production dev-trust check and Rust bridge tests against Postgres 18), wire `cargo xtask bridge --check` into `contract`, add `javascript-typescript` to CodeQL, and write `web/AGENTS.md` and `app/AGENTS.md` with their `CLAUDE.md` pointers.

**Architecture:** `.github/workflows/ci.yml` only provisions runners and calls commands; every check with branching or output inspection lives in a Bash 3.2 script under `scripts/ci/` or `app/tool/` and is unit-tested against fakes in `tests/scripts/test_ci.sh`, so developers run the exact same checks locally. `contract` adds Flutter (from `app/pubspec.yaml`), pinned `cargo-expand` (`1.0.131`), and pinned `flutter_rust_bridge_codegen` (`2.13.0`) to run `cargo xtask bridge --check`. `app` uses `ubuntu-26.04` with a `postgres:18` service, Java 17 (required because `ubuntu-26.04` defaults to Java 25 while Gradle targets Java 17), and the runner's pre-installed Android SDK to test Dart, Cargokit, the `axon_app_bridge` crate, and both `qa` and `production` release APKs.

**Tech Stack:** GitHub Actions (`ubuntu-26.04`, `actions/checkout`, `Swatinem/rust-cache`, `taiki-e/install-action`, `pnpm/action-setup`, `actions/setup-node`, `subosito/flutter-action`, `actions/setup-java`, `github/codeql-action`), Rust `1.100.1`, `cargo-deny` `0.20.2`, `cargo-expand` `1.0.131`, `flutter_rust_bridge_codegen` `2.13.0`, Node `26.15.0`, pnpm `12.30.1`, Flutter `3.50.1` / Dart `3.14.0`, Java 17, `postgres:18`, Bash 3.2.

**Spec:** [Contract 04 C7](../contracts/04.%20Client%20shells.md#c7-ci-and-guides) and [Agent guides](../contracts/04.%20Client%20shells.md#agent-guides). Read also [03 CI](../contracts/03.%20Infrastructure%20and%20tooling.md#ci-githubworkflowsciyml) and [03 Repository files](../contracts/03.%20Infrastructure%20and%20tooling.md#repository-files).

## Carried-over work

Every open `docs/plans/*-deferred.md` and `*-verification*.md` was scanned on 2026-12-28:

- **Pulled in:** none. No open `-deferred.md` entry has a C7 trigger.
- **Small hygiene fix folded into Task 1:** four `*.sh` files are committed at mode `100644` instead of `100755` (Contract 03 requires `100755` for every `*.sh`): `app/tool/check-android-release.sh`, `app/tool/android-dev.sh`, and the vendored `app/rust_builder/cargokit/build_pod.sh` and `run_build_tool.sh`. No test guards the modes. `app/tool/check-android-release.sh` also does not yet reject empty stdout from `aapt2`. Task 1 fixes the modes, adds a test that guards them, and adds fake-SDK unit tests for `check-android-release.sh` in `tests/scripts/test_ci.sh`.
- **Not C7:**
  - `f8-deferred` (per-call body limit in `axon-http`) and `i8-deferred` (master key rotation text) wait for contract 05; `i8-deferred` (rollback without restore) waits for the first release.
  - `c2a-deferred` (*"Reach the development stack from a phone"*) waits for the user or a plan needing a real phone; C7 runs CI on GitHub runners and writes guides. Its trigger named C5 to C7, so it was reworded with this plan to outlive C7.
  - `zitadel-v4-23-2-upgrade-deferred` waits for the next Zitadel image upgrade.
  - Open human verifications (`i4-verification`, `c5-verification`, `c6-verification`, and `-verification-deferred` files for `i4`, `i8`, `c2a`, `zitadel`, `c5`, `c6`) wait on human checks, a Mac, a real phone, or a non-1000-UID Linux host; they do not block C7.

## Checked before planning

Checked on 2026-12-28 at `b342327`, on Windows (`stage` branch):

- **Current workflows:** `.github/workflows/ci.yml` already runs `server`, `server-windows`, `cli-macos`, `contract` (with Node/pnpm, `cargo xtask openapi --check`, `cargo xtask tokens --check`, and `scripts/ci/openapi-breaking.sh`), `docker`, and `scripts`. `.github/workflows/codeql.yml` runs `[actions, rust]` with `paths-ignore: [backend/**/tests/**]` and a comment noting to add `javascript-typescript` in contract 04.
- **Web gate:** `./js.ps1 check` passed locally (`tsc -b --noEmit`, `eslint .`, `prettier --check .`, `vitest run` — 22 test files / 192 tests, `vite build`).
- **Flutter & Dart formatting:** `dart --suppress-analytics format --output=none --set-exit-if-changed app/lib app/test app/integration_test` passed (`Formatted 87 files (0 changed)`), covering all hand-written and generated Dart files under `lib/`, `test/`, and `integration_test/` while leaving vendored `app/rust_builder/cargokit/` untouched. `app/test/visual_capture_test.dart` skips cleanly via `markTestSkipped('AXON_CAPTURE_DIR is not set')` when `flutter test` runs in CI. The same format check and `flutter test` (136 passed, 1 skipped) also passed on Linux, in a fresh WSL clone with Flutter 3.50.1.
- **Rust bridge crate (`app/rust/`):** `backend/rust-toolchain.toml` and `app/rust/rust-toolchain.toml` both pin `channel = "1.100.1"`. `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, and `cargo clippy --lib -- -D warnings` all passed with zero warnings (including zero unresolved `app/rust/clippy.toml` paths). `app/rust/.cargo/config.toml` sets `SQLX_OFFLINE = "true"` and `RUST_TEST_THREADS = "8"`. Every integration test in `app/rust/tests/bridge.rs` uses `#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]`, so it needs only a running `postgres:18` service and `DATABASE_URL` — no `sqlx-cli` or pre-run migration step.
- **Bridge codegen (`backend/xtask/src/bridge.rs`):** requires exact `flutter_rust_bridge_codegen` `2.13.0` and `cargo-expand` `1.0.131`, mirrors `app/flutter_rust_bridge.yaml`, `app/pubspec.yaml`, `app/pubspec.lock`, `app/rust/`, and `backend/` into `backend/target/bridge-check/src/`, and compares `app/lib/bridge/**` and `app/rust/src/frb_generated.rs` byte-for-byte after LF normalization. It does not require `flutter pub get` in `app/`, only `dart` on `PATH` plus the pinned Cargo tools. The committed bindings were generated on Windows, and no check has yet shown that Linux generates the same bytes; Task 4 Step 1 does that before the first push.
- **Pinned Cargo tools:** `taiki-e/install-action` `v2.91.8` has no manifest for `cargo-expand` or `flutter_rust_bridge_codegen`, so with `fallback: none` it cannot install either.
- **Android release build on `ubuntu-26.04`:** GitHub's `ubuntu-26.04` image pre-installs Android SDK at `/usr/local/lib/android/sdk` (`ANDROID_HOME`), `cmdline-tools` 20.0 (`apkanalyzer`), `build-tools` 34.0.0–37.0.0 (`aapt2`), platforms 34–37, and NDKs `27.3.13750724`, `29.0.14206865`, and `30.0.16248370`. Flutter 3.50.1 defaults `flutter.ndkVersion` to `28.2.13676358`, which the image lacks, so each `app` run downloads that NDK. Also, `ubuntu-26.04` defaults to **Java 25**, while `app/android/app/build.gradle.kts` targets **Java 17** (`sourceCompatibility = JavaVersion.VERSION_17`), so the `app` job must explicitly configure Java 17 via `actions/setup-java`. `app/android/app/build.gradle.kts` signs release builds with `signingConfigs.getByName("debug")`, so no keystore secret is needed in CI. `app/rust_builder/cargokit/build_tool/lib/src/rustup.dart` automatically installs missing Rust Android targets if absent, and pre-installing them with `rustup target add` avoids repeated `rustup` calls inside Gradle.
- **Agent guides:** none of `web/AGENTS.md`, `web/CLAUDE.md`, `app/AGENTS.md`, or `app/CLAUDE.md` exist yet.
- **Executable modes:** `git ls-files -s '*.sh'` showed `100755` for every script except `app/tool/android-dev.sh`, `app/tool/check-android-release.sh`, `app/rust_builder/cargokit/build_pod.sh` and `app/rust_builder/cargokit/run_build_tool.sh`. Cargokit's Gradle plugin and CMake file run `chmod +x` on `run_build_tool.sh` themselves, so its mode does not break a build. `tests/scripts/test_bash32.sh` already scans `scripts/**/*.sh` and `app/tool/*.sh`.

## Decisions

- **Dedicated scripts in `scripts/ci/` for bridge parity and clippy.** Add `scripts/ci/rust-toolchain-sync.sh` (parses `[toolchain].channel` from both `backend/rust-toolchain.toml` and `app/rust/rust-toolchain.toml`) and `scripts/ci/bridge-clippy.sh` (runs both `--all-targets --all-features` and `--lib` in `app/rust/` and fails on unresolved `app/rust/clippy.toml` paths, matching `scripts/ci/clippy.sh`). Leaving `scripts/ci/clippy.sh` untouched keeps `server`, `server-windows`, and existing docs/tests stable.
- **Flutter SDK pinned from `app/pubspec.yaml` via `subosito/flutter-action`.** Both `contract` and `app` use `subosito/flutter-action` with `channel: stable`, `flutter-version-file: app/pubspec.yaml`, and `cache: true`, so bumping the Flutter pin happens in one file (`app/pubspec.yaml`).
- **Pinned `cargo-expand` and `flutter_rust_bridge_codegen` in `contract`.** Install both with `cargo install`: `cargo install cargo-expand --version 1.0.131 --locked` and `cargo install flutter_rust_bridge_codegen --version 2.13.0 --locked`, because `taiki-e/install-action` has a manifest for neither. `Swatinem/rust-cache` caches them (`key: frb-2.13.0-expand-1.0.131`), matching how `server` caches `sqlx-cli`. Bump `contract`'s timeout from 30 to 45 minutes for cold-cache headroom.
- **Separate steps in `web` and `app` jobs.** Run `pnpm audit --audit-level high`, `typecheck`, `lint`, `format:check`, `test`, and `build` as distinct steps in `web` (rather than one `./js.sh check` call) so CI immediately highlights the failing gate. In `app`, run `cargo test --lib` (default features) and `cargo test --features testkit --test bridge` (integration tests against Postgres 18) separately so default-feature builds never accidentally depend on `testkit`, and also run the 2-second Cargokit `build_tool` Dart tests (`dart pub get && dart test`).
- **Localizations are checked for staleness.** `flutter pub get` regenerates `app/lib/l10n/generated/`, so analysis and tests pass even when the committed files are stale. The `app` job runs `flutter gen-l10n` and then `git diff --exit-code` on that folder.
- **CodeQL `paths-ignore` for web test fixtures.** Add `javascript-typescript` to `.github/workflows/codeql.yml` and ignore `web/src/**/*.test.ts`, `web/src/**/*.test.tsx`, and `web/src/test/**` (mirroring `backend/**/tests/**`, because web unit tests embed fake API keys, gateway tokens, and invite codes). Keep all production code (`web/src/**`, `web/public/theme-init.js`, `docker/shared/nginx/*.js`) and `web/e2e/**` analyzed.
- **Work branch for execution.** Planning stays on `stage`. Before the first code edit, create a work branch `ci/c7-ci-and-guides` from `stage` (unless the user explicitly approves editing on `stage` for C7).

## Global Constraints

- US English everywhere. Conventional Commits. Never merge to `main`. Do not commit code changes on `stage` without explicit user approval for C7; use work branch `ci/c7-ci-and-guides`. Do not push or open a pull request without the user's explicit go-ahead (Task 4).
- Every GitHub Action `uses:` in `.github/workflows/*.yml` MUST be pinned to a full 40-character commit SHA verified via `gh api` with `# v<version>` in a comment. Runner labels in `ci.yml` MUST be exact (`ubuntu-26.04`, `windows-2025`, `macos-26`), never `-latest`.
- Every workflow keeps `permissions: contents: read` at top level (CodeQL's `analyze` job keeps `security-events: write`), uses no repository secret, and sets `persist-credentials: false` on every `actions/checkout`. The database password `ci-only` is a throwaway.
- No CI step reads the vault, a certificate, an identity provider, a keystore, or a provider key.
- `*.sh` files are LF, mode `100755` (`git add --chmod=+x`, which also works on a new file; checked by `shell_scripts_are_executable`), and Bash 3.2 only (checked by `tests/scripts/test_bash32.sh`). `scripts/ci/*.sh` has no PowerShell half.
- Never edit generated files (`backend/openapi.json`, `backend/.sqlx/`, `web/src/api/schema.d.ts`, `web/src/styles/tokens.css`, `app/lib/ui/theme/tokens.g.dart`, `app/lib/bridge/`, `app/rust/src/frb_generated.rs`, `app/lib/l10n/generated/`).
- Pass `--suppress-analytics` to every `flutter` and `dart` command.
- Never touch running `axon-*` containers, volumes, or images this plan did not create.

## Review Focus

| Condition | Expected result | Test |
| --- | --- | --- |
| A `disallowed-methods` path in `app/rust/clippy.toml` stops resolving | `scripts/ci/bridge-clippy.sh` exits 1 and names `app/rust/clippy.toml`, even though `cargo clippy -- -D warnings` exits 0 | Task 1, `bridge_clippy_unresolved_path_fails` |
| `rust-toolchain.toml` has CRLF endings, inline comments, a missing/empty `channel`, or a version mismatch | `scripts/ci/rust-toolchain-sync.sh` accepts CRLF/comments when channels match, fails on missing/empty/duplicate `channel`, and fails naming both files and versions on mismatch | Task 1, `toolchain_sync_handles_crlf_and_comments`, `toolchain_sync_rejects_missing_or_empty_channel`, `toolchain_sync_fails_on_mismatch` |
| `aapt2` exits 0 with empty stdout on a corrupted or unreadable APK | `app/tool/check-android-release.sh` exits 1 instead of silently seeing no `networkSecurityConfig` | Task 1, `android_release_empty_aapt2_output_fails` |
| A `*.sh` file is committed without the executable bit | `tests/scripts/test_ci.sh` fails and names the file | Task 1, `shell_scripts_are_executable` |
| A job loses a step that another job also has (`pnpm install --frozen-lockfile`, `cargo fmt --check`, `cargo deny check`, the `postgres:18` service) | The static workflow test of that job fails, because it reads only that job's block | Task 2, `job_block_reads_one_job` |
| `ci.yml` passes `--allow-dev-trust` or checks only one of `qa`/`production` APKs | Static workflow test in `tests/scripts/test_ci.sh` fails | Task 2, `ci_app_checks_qa_and_production_apks_without_dev_trust` |
| A relative link in `web/AGENTS.md` or `app/AGENTS.md` breaks, or a `CLAUDE.md` pointer is missing or wrong | `tests/scripts/test_docs.sh` fails | Task 3, `relative_links_resolve` and `agent_guides_have_claude_pointers` |

## File Structure

| File | Responsibility |
| --- | --- |
| `scripts/ci/rust-toolchain-sync.sh` | Verifies `app/rust/rust-toolchain.toml` and `backend/rust-toolchain.toml` pin the same `[toolchain].channel` |
| `scripts/ci/bridge-clippy.sh` | Runs both bridge clippy passes in `app/rust/` and fails on unresolved `app/rust/clippy.toml` paths |
| `app/tool/check-android-release.sh` | Guards against empty `aapt2` output; executable mode `100755` (plus `app/tool/android-dev.sh` and Cargokit's `build_pod.sh` and `run_build_tool.sh`, mode only) |
| `tests/scripts/test_ci.sh` | Unit tests for the two new scripts and `check-android-release.sh`, a mode check of every `*.sh`, plus static checks for `web`, `app`, `contract` bridge, and CodeQL JS/TS |
| `.github/workflows/ci.yml` | Adds `bridge --check` to `contract`, adds `web` job, adds `app` job |
| `.github/workflows/codeql.yml` | Adds `javascript-typescript` to matrix, adds `paths-ignore` for web unit tests, adds `persist-credentials: false` |
| `web/AGENTS.md`, `web/CLAUDE.md` | Web client agent guide and `@AGENTS.md` pointer |
| `app/AGENTS.md`, `app/CLAUDE.md` | Flutter + bridge agent guide (including the `axon-client` ownership rule) and `@AGENTS.md` pointer |
| `tests/scripts/test_docs.sh` | Extends link check to `web/AGENTS.md` and `app/AGENTS.md` and checks their `CLAUDE.md` pointers |
| `AGENTS.md`, `.github/pull_request_template.md`, `docs/contracts/01. Vision and architecture.md`, `docs/contracts/03. Infrastructure and tooling.md`, `docs/contracts/04. Client shells.md` | Records new CI scripts, jobs, guides, and PR checklist items |

---

### Task 1: Bridge CI scripts and Android release check hardening

**Files:**
- Create: `scripts/ci/rust-toolchain-sync.sh`, `scripts/ci/bridge-clippy.sh`
- Modify: `app/tool/check-android-release.sh` (non-empty `aapt2` output guards + `100755`), `app/tool/android-dev.sh`, `app/rust_builder/cargokit/build_pod.sh`, `app/rust_builder/cargokit/run_build_tool.sh` (`100755` only)
- Test: `tests/scripts/test_ci.sh`

**Interfaces:**
- Produces:
  - `scripts/ci/rust-toolchain-sync.sh` (no arguments, runnable from any directory, exits 0 on matching `[toolchain].channel` or 1 with `error: …` on stderr).
  - `scripts/ci/bridge-clippy.sh` (no arguments, runnable from any directory, runs `cargo clippy --all-targets --all-features -- -D warnings` then `cargo clippy --lib -- -D warnings` in `app/rust/`, exits 0 or 1 with `error: …` on stderr).
  - Hardened `app/tool/check-android-release.sh` (rejects empty `aapt2` manifest/resource output).
- Task 2 calls all three from `.github/workflows/ci.yml`.

- [ ] **Step 1: Verify work branch**

Check `git branch --show-current`. On `stage`, switch to a work branch before making code edits: `git switch -c ci/c7-ci-and-guides`.

- [ ] **Step 2: Write failing tests in `tests/scripts/test_ci.sh`**

Add the following test cases to `tests/scripts/test_ci.sh` (using a sandbox copy of `scripts/ci/` for `rust-toolchain-sync.sh`, `tests/scripts/fakes` with `AXON_FAKE_DIR`/`AXON_FAKE_STATE`/`AXON_FAKE_LOG` for `bridge-clippy.sh`, and a temporary fake `ANDROID_HOME` containing executable Bash fakes for `build-tools/37.0.0/aapt2` and `cmdline-tools/latest/bin/apkanalyzer` for `app/tool/check-android-release.sh`):

| Case | Setup | Expected |
| --- | --- | --- |
| `toolchain_sync_matches_passes` | Both files have `[toolchain]` with `channel = "1.100.1"` | exit 0 |
| `toolchain_sync_handles_crlf_and_comments` | `backend` has LF + trailing `# pin` comment; `app/rust` has CRLF + spaces around `=` | exit 0 |
| `toolchain_sync_fails_on_mismatch` | `backend` pins `1.100.1`, `app/rust` pins `1.99.0` | exit 1; stderr matches `^error: app/rust/rust-toolchain\.toml pins 1\.99\.0, but backend/rust-toolchain\.toml pins 1\.100\.1$` |
| `toolchain_sync_rejects_missing_or_empty_channel` | One sub-case with missing `app/rust/rust-toolchain.toml`, one with `channel = ""`, one with `[toolchain]` and no `channel` | exit 1 each; stderr matches `^error: ` |
| `bridge_clippy_runs_both_passes` | `cargo` exits 0 | exit 0; log has line 1 `cargo\tclippy\t--all-targets\t--all-features\t--\t-D\twarnings` and line 2 `cargo\tclippy\t--lib\t--\t-D\twarnings` |
| `bridge_clippy_failure_is_kept` | `cargo.clippy.2.exit` = `101` (using `AXON_FAKE_STATE`) | exit 1; stderr matches `^error: ` |
| `bridge_clippy_unresolved_path_fails` | `cargo` exits 0, `cargo.clippy.2.stderr` has ``warning: `a::b` does not refer to a reachable function`` | exit 1; stderr matches `^error: .*app/rust/clippy\.toml` |
| `android_release_clean_apk_passes` | Fake `aapt2` prints non-empty manifest/resources without `networkSecurityConfig`; fake `apkanalyzer` prints both `org.rustls.platformverifier.CertificateVerifier` and `io.github.asm2025.axon.AxonTlsInit` | exit 0; stdout starts `ok: ` |
| `android_release_manifest_network_security_config_fails` | Fake `aapt2` manifest contains `networkSecurityConfig` | exit 1; stderr matches `^error: .*networkSecurityConfig` |
| `android_release_resource_network_security_config_fails` | Fake `aapt2` resources contain `xml/network_security_config` | exit 1; stderr matches `^error: .*xml/network_security_config` |
| `android_release_missing_verifier_class_fails` | Fake `apkanalyzer` omits `CertificateVerifier` | exit 1; stderr matches `^error: .*CertificateVerifier` |
| `android_release_missing_tls_init_class_fails` | Fake `apkanalyzer` omits `AxonTlsInit` | exit 1; stderr matches `^error: .*AxonTlsInit` |
| `android_release_allow_dev_trust_skips_config_but_keeps_dex_check` | `--allow-dev-trust` with `networkSecurityConfig` present passes when dex classes exist and fails when `AxonTlsInit` is absent | exit 0 then exit 1 |
| `android_release_empty_aapt2_output_fails` | Fake `aapt2` exits 0 with empty stdout on manifest, then non-empty manifest + empty resources | exit 1 each; stderr matches `^error: .*empty` |
| `shell_scripts_are_executable` | `git -C "$REPO" ls-files -s -- '*.sh'` | at least one file is listed, and every line starts with `100755`; the failure names each other file |

Register every new case with `t_case` before `t_done`.

- [ ] **Step 3: Run the new tests to verify they fail**

Run: `bash tests/scripts/run.sh test_ci.sh`
Expected: FAIL — `rust-toolchain-sync.sh` and `bridge-clippy.sh` do not exist, `android_release_empty_aapt2_output_fails` fails, and `shell_scripts_are_executable` names the four files at `100644`.

- [ ] **Step 4: Implement `scripts/ci/rust-toolchain-sync.sh`, `scripts/ci/bridge-clippy.sh`, and harden `app/tool/check-android-release.sh`**

- `scripts/ci/rust-toolchain-sync.sh`:
  - `set -euo pipefail`, resolve `REPO` from `BASH_SOURCE[0]`.
  - Helper `read_channel <file>` using POSIX `awk` (stripping trailing `\r`, tracking `[section]` headers so only `channel` under `[toolchain]` is read, stripping inline `# ...` comments outside quotes, extracting the quoted value, and failing on missing file, empty value, or duplicate `channel` key).
  - Read `backend/rust-toolchain.toml` and `app/rust/rust-toolchain.toml`. If they differ, print `error: app/rust/rust-toolchain.toml pins <app_channel>, but backend/rust-toolchain.toml pins <backend_channel>` to stderr and exit 1.
- `scripts/ci/bridge-clippy.sh`:
  - Mirror `scripts/ci/clippy.sh` (`set -euo pipefail`, temp file with `trap cleanup EXIT INT TERM HUP`).
  - Run a helper `run_clippy <args...>` inside `$REPO/app/rust` twice: first `--all-targets --all-features -- -D warnings`, then `--lib -- -D warnings`. For each pass, tee stderr+stdout to `$log`, preserve `cargo`'s exit code, fail on nonzero exit, and fail with `error: unresolved disallowed-methods path in app/rust/clippy.toml` if `grep -Fq 'does not refer to a reachable function' "$log"` matches.
- `app/tool/check-android-release.sh`:
  - Right after `manifest=...`, add `[ -n "$manifest" ] || fail "aapt2 returned an empty APK manifest"`.
  - Right after `resources=...`, add `[ -n "$resources" ] || fail "aapt2 returned empty APK resources"`.
- Ensure LF line endings, then stage the scripts with the executable mode. Use `git add --chmod=+x`, because `git update-index --chmod=+x` fails on the two untracked scripts:
  `git add --chmod=+x scripts/ci/rust-toolchain-sync.sh scripts/ci/bridge-clippy.sh app/tool/check-android-release.sh app/tool/android-dev.sh app/rust_builder/cargokit/build_pod.sh app/rust_builder/cargokit/run_build_tool.sh`

- [ ] **Step 5: Run tests and real local scripts**

Run:
```bash
bash tests/scripts/run.sh test_ci.sh
bash tests/scripts/run.sh test_bash32.sh
bash scripts/ci/rust-toolchain-sync.sh
bash scripts/ci/bridge-clippy.sh
```
Expected: `1 passed, 0 skipped, 0 failed` for both script test files; both real CI scripts exit 0.

- [ ] **Step 6: Commit**

```bash
git add --chmod=+x scripts/ci/rust-toolchain-sync.sh scripts/ci/bridge-clippy.sh app/tool/check-android-release.sh app/tool/android-dev.sh app/rust_builder/cargokit/build_pod.sh app/rust_builder/cargokit/run_build_tool.sh
git add tests/scripts/test_ci.sh
git commit -m "ci: add bridge toolchain parity, clippy, and Android release check tests"
```

---

### Task 2: Wire `contract` bridge check, `web`, `app`, and CodeQL JS/TS

**Files:**
- Modify: `.github/workflows/ci.yml`, `.github/workflows/codeql.yml`, `tests/scripts/test_ci.sh`

**Interfaces:**
- Consumes: `scripts/ci/rust-toolchain-sync.sh`, `scripts/ci/bridge-clippy.sh`, `app/tool/check-android-release.sh` (Task 1); `cargo xtask bridge --check` (`backend/xtask/src/bridge.rs`); `web/package.json` scripts (`typecheck`, `lint`, `format:check`, `test`, `build`); `app/pubspec.yaml` (`flutter: "3.50.1"`) and `app/config/{qa,production}.json`.
- Produces: complete `ci.yml` (`server`, `server-windows`, `cli-macos`, `contract`, `docker`, `scripts`, `web`, `app`) and `codeql.yml` (`actions`, `javascript-typescript`, `rust`).

- [ ] **Step 1: Verify exact 40-character commit SHAs for new actions**

Query GitHub via `gh api` (outside sandbox if network is needed) to confirm the latest release tag and dereferenced commit SHA for both new actions — never guess or copy an unverified SHA:
```bash
gh api repos/subosito/flutter-action/releases/latest --jq '.tag_name'
gh api repos/subosito/flutter-action/git/ref/tags/<tag> --jq '.object'
gh api repos/actions/setup-java/releases/latest --jq '.tag_name'
gh api repos/actions/setup-java/git/ref/tags/<tag> --jq '.object'
```
If `.object.type == "tag"` (annotated tag), dereference `.object.url` with `gh api` to get the commit SHA. On 2026-12-28 the latest releases were `subosito/flutter-action` `v2.24.0` (`65e5822761c45b7f5db6a348c78e39e77e3ff2dc`) and `actions/setup-java` `v6.3.0` (`d1374f8ac74474200d16ef8ecee22c7ae7a51880`), both lightweight tags; confirm them again.

- [ ] **Step 2: Add static workflow tests in `tests/scripts/test_ci.sh`**

Add a helper `job_block <name>` that prints only one job of `ci.yml`: with `awk`, from the line `  <name>:` under `jobs:` up to the next line indented by exactly two spaces. Every case below that names a job asserts against `job_block` of that job, never against the whole file, because `pnpm install --frozen-lockfile`, `cargo fmt --check`, `cargo deny check` and `postgres:18` also appear in other jobs.

Add these test cases to `tests/scripts/test_ci.sh`:

| Case | Asserts |
| --- | --- |
| `job_block_reads_one_job` | `job_block contract` is not empty, contains `cargo xtask openapi --check`, and contains neither `postgres:18` (job `server`) nor `docker/ci/smoke.sh` (job `docker`); `job_block` of an unknown name prints nothing |
| `ci_contract_checks_all_shared_artifacts` | `contract` job in `ci.yml` runs `cargo xtask openapi --check`, `cargo xtask tokens --check`, and `cargo xtask bridge --check`, sets up Flutter from `app/pubspec.yaml` (`flutter-version-file: app/pubspec.yaml`), and installs both pinned Cargo tools with `cargo install … --locked` |
| `ci_web_runs_audit_and_full_gate` | `web` job in `ci.yml` runs `pnpm install --frozen-lockfile`, `pnpm audit --audit-level high`, `pnpm run typecheck`, `pnpm run lint`, `pnpm run format:check`, `pnpm run test`, `pnpm run build` |
| `ci_app_runs_flutter_and_bridge_checks` | `app` job in `ci.yml` has a `postgres:18` service, sets `flutter-version-file: app/pubspec.yaml`, sets up Java 17, runs `bash scripts/ci/rust-toolchain-sync.sh`, `flutter gen-l10n --suppress-analytics` followed by `git diff --exit-code -- lib/l10n/generated`, `dart --suppress-analytics format --output=none --set-exit-if-changed lib test integration_test`, `flutter analyze --suppress-analytics`, `flutter test --suppress-analytics`, `dart test` (Cargokit), `cargo fmt --check`, `cargo deny check`, `bash scripts/ci/bridge-clippy.sh`, `cargo test --lib`, and `cargo test --features testkit --test bridge` |
| `ci_app_checks_qa_and_production_apks_without_dev_trust` | `app` job runs `bash app/tool/check-android-release.sh app/build/app/outputs/flutter-apk/app-qa-release.apk` and `bash app/tool/check-android-release.sh app/build/app/outputs/flutter-apk/app-production-release.apk`, and `ci.yml` contains zero occurrences of `--allow-dev-trust` |
| `codeql_covers_actions_js_ts_and_rust` | `codeql.yml` matrix includes `actions`, `javascript-typescript`, and `rust`, sets `persist-credentials: false` on checkout, and ignores `backend/**/tests/**` and web unit tests |

Run: `bash tests/scripts/run.sh test_ci.sh`
Expected: `job_block_reads_one_job` passes; FAIL on the other five new cases.

- [ ] **Step 3: Update `.github/workflows/ci.yml`**

Make three focused edits in `.github/workflows/ci.yml`:

1. **`contract` job:**
   - Raise `timeout-minutes` from `30` to `45`.
   - Add `key: frb-2.13.0-expand-1.0.131` on `Swatinem/rust-cache` so a future bump of either tool refreshes cached binaries cleanly.
   - Add `subosito/flutter-action@<verified-sha> # <tag>` with `channel: stable`, `flutter-version-file: app/pubspec.yaml`, `cache: true`.
   - Add step `Install bridge codegen tools` (`working-directory: backend`, so the pinned toolchain builds them): `cargo install cargo-expand --version 1.0.131 --locked`, then `cargo install flutter_rust_bridge_codegen --version 2.13.0 --locked`.
   - Add step `Check Flutter bridge bindings` (`working-directory: backend`, `run: cargo xtask bridge --check`) after `Check design tokens and shared assets`.

2. **New `web` job:**
   - `runs-on: ubuntu-26.04`, `timeout-minutes: 20`.
   - Steps: `actions/checkout` (`persist-credentials: false`), `pnpm/action-setup` (`package_json_file: web/package.json`), `actions/setup-node` (`node-version-file: web/.nvmrc`, `cache: pnpm`, `cache-dependency-path: web/pnpm-lock.yaml`), `pnpm install --frozen-lockfile`, `pnpm audit --audit-level high`, `pnpm run typecheck`, `pnpm run lint`, `pnpm run format:check`, `pnpm run test`, `pnpm run build` (all `working-directory: web`).

3. **New `app` job:**
   - `runs-on: ubuntu-26.04`, `timeout-minutes: 60`.
   - `services.postgres`: identical `postgres:18` block as `server` (`POSTGRES_PASSWORD: ci-only`, `POSTGRES_DB: axon`, `127.0.0.1:5432:5432`, `pg_isready` health check).
   - `env.DATABASE_URL`: `postgres://postgres:ci-only@127.0.0.1:5432/axon`.
   - Steps in order:
     1. `actions/checkout` (`persist-credentials: false`)
     2. `Check Rust toolchain parity`: `bash scripts/ci/rust-toolchain-sync.sh`
     3. `Install Rust toolchain and Android targets` (`working-directory: app/rust`):
        `rustup toolchain install --no-self-update`
        `rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android`
     4. `Swatinem/rust-cache` (`workspaces: app/rust`, `save-if: ${{ github.event_name == 'push' }}`)
     5. `subosito/flutter-action@<verified-sha> # <tag>` (`channel: stable`, `flutter-version-file: app/pubspec.yaml`, `cache: true`)
     6. `actions/setup-java@<verified-sha> # <tag>` (`distribution: temurin`, `java-version: "17"`)
     7. `Install Flutter packages` (`working-directory: app`): `flutter pub get --suppress-analytics`
     8. `Check generated localizations` (`working-directory: app`): `flutter gen-l10n --suppress-analytics`, then `git diff --exit-code -- lib/l10n/generated`
     9. `Check Dart formatting` (`working-directory: app`): `dart --suppress-analytics format --output=none --set-exit-if-changed lib test integration_test`
     10. `Analyze Flutter app` (`working-directory: app`): `flutter analyze --suppress-analytics`
     11. `Test Flutter app` (`working-directory: app`): `flutter test --suppress-analytics`
     12. `Test Cargokit toolchain patch` (`working-directory: app/rust_builder/cargokit/build_tool`): `dart --suppress-analytics pub get && dart --suppress-analytics test`
     13. `Check bridge Rust formatting` (`working-directory: app/rust`): `cargo fmt --check`
     14. `taiki-e/install-action` (`tool: cargo-deny@0.20.2`, `fallback: none`)
     15. `Check bridge dependencies with cargo-deny` (`working-directory: app/rust`): `cargo deny check`
     16. `Run bridge clippy`: `bash scripts/ci/bridge-clippy.sh`
     17. `Test bridge unit tests` (`working-directory: app/rust`): `cargo test --lib`
     18. `Test bridge integration tests` (`working-directory: app/rust`): `cargo test --features testkit --test bridge`
     19. `Build QA Android APK` (`working-directory: app`): `flutter build apk --release --flavor qa --dart-define-from-file=config/qa.json --suppress-analytics`
     20. `Check QA Android APK`: `bash app/tool/check-android-release.sh app/build/app/outputs/flutter-apk/app-qa-release.apk`
     21. `Build production Android APK` (`working-directory: app`): `flutter build apk --release --flavor production --dart-define-from-file=config/production.json --suppress-analytics`
     22. `Check production Android APK`: `bash app/tool/check-android-release.sh app/build/app/outputs/flutter-apk/app-production-release.apk`

- [ ] **Step 4: Update `.github/workflows/codeql.yml`**

- Add `persist-credentials: false` to `actions/checkout`.
- Update `matrix.language` to `[actions, javascript-typescript, rust]` and remove the obsolete `# Add javascript-typescript...` comment.
- Extend `paths-ignore` under `config:` with:
  ```yaml
            paths-ignore:
              - backend/**/tests/**
              - web/src/**/*.test.ts
              - web/src/**/*.test.tsx
              - web/src/test/**
  ```

- [ ] **Step 5: Validate workflows with `test_ci.sh` and `actionlint`**

Run:
```bash
bash tests/scripts/run.sh test_ci.sh
MSYS_NO_PATHCONV=1 docker run --rm -v "$(pwd -W):/repo:ro" -w /repo rhysd/actionlint:1.7.12 -color=false -ignore 'label "ubuntu-26.04" is unknown' .github/workflows/ci.yml .github/workflows/codeql.yml
```
Expected: `1 passed, 0 skipped, 0 failed` from `test_ci.sh`; zero output and exit 0 from `actionlint`.

- [ ] **Step 6: Commit**

```bash
git add .github/workflows/ci.yml .github/workflows/codeql.yml tests/scripts/test_ci.sh
git commit -m "ci: add web, app, bridge contract, and CodeQL JS/TS checks"
```

---

### Task 3: Client agent guides, PR template, and contract updates

**Files:**
- Create: `web/AGENTS.md`, `web/CLAUDE.md`, `app/AGENTS.md`, `app/CLAUDE.md`
- Modify: `tests/scripts/test_docs.sh`, `AGENTS.md`, `.github/pull_request_template.md`, `docs/contracts/01. Vision and architecture.md`, `docs/contracts/03. Infrastructure and tooling.md`, `docs/contracts/04. Client shells.md`

**Interfaces:**
- Consumes: root `AGENTS.md`, `docs/design/system/README.md`, Contract 04 ([Web](../contracts/04.%20Client%20shells.md#web-web), [Flutter](../contracts/04.%20Client%20shells.md#flutter-app), [Agent guides](../contracts/04.%20Client%20shells.md#agent-guides)).
- Produces: checked client agent guides and synchronized root docs, PR template, and contracts.

- [ ] **Step 1: Extend `tests/scripts/test_docs.sh` first**

- Add `web/AGENTS.md` and `app/AGENTS.md` to the `files` list in `relative_links_resolve` so every relative link inside both guides is verified.
- Add `agent_guides_have_claude_pointers`: verifies that `AGENTS.md`, `web/AGENTS.md`, `app/AGENTS.md`, `CLAUDE.md`, `web/CLAUDE.md`, and `app/CLAUDE.md` all exist, and that each `CLAUDE.md` contains `@AGENTS.md` (trimmed single line).

Run: `bash tests/scripts/run.sh test_docs.sh`
Expected: FAIL (`web/AGENTS.md`, `web/CLAUDE.md`, `app/AGENTS.md`, `app/CLAUDE.md` do not exist).

- [ ] **Step 2: Create `web/AGENTS.md` and `web/CLAUDE.md`**

- `web/CLAUDE.md`: exact single line `@AGENTS.md`.
- `web/AGENTS.md` (concise, matching root `AGENTS.md` style, with valid `../` relative links; name the file that pins a version instead of copying the number, which would go stale):
  - **Toolchain:** Node pinned in `.nvmrc`, pnpm pinned in `packageManager` of `package.json`, every package pinned exactly in `package.json`: React, strict TypeScript kept on the latest 5.x (`openapi-typescript`'s peer range is `^5.x` and 7.x crashes it; `typescript-eslint` requires `<6.1.0`), Vite, Tailwind CSS, shadcn/ui (Radix), TanStack Query, React Router, `openapi-fetch`, `oidc-client-ts`, Lucide icons (`16 px`, `20 px` on phones), i18next (`en-US` in `src/i18n/locales/en-US.json`).
  - **Commands:** `./js.sh install|check|audit|build|clean` from repo root; scoped `pnpm exec vitest run <path>`, `pnpm run typecheck|lint|format:check|test|build`, `pnpm run dev` (`https://axongw.local:44415` with dev cert), opt-in `pnpm run test:e2e`.
  - **Generated and synced files (never edit by hand):** `src/api/schema.d.ts` (`cargo xtask openapi`), `src/styles/tokens.css`, `src/assets/fonts/*.woff2`, and `public/axon-*.svg` (`cargo xtask tokens`).
  - **Design-system and engineering rules:** read [design system](../docs/design/system/README.md) and component READMEs before UI work; reuse tokens mapped in `src/styles/app.css` and shared components under `src/components/ui/`; warm neutrals, 1 px hairlines, no shadows except `shadow-float`, at most one accent primary button per screen, no emoji, US English sentence case, WCAG AA in light and dark themes, ≥ 44 px touch targets on `pointer: coarse`, layouts down to `360 px`; strict CSP (no inline `<script>`, theme via `public/theme-init.js`, no external origins, no hidden OIDC iframes); secret hygiene (OIDC tokens in `InMemoryWebStorage`, PKCE state and `api_key` local key in `sessionStorage` only, one-time token/invite secrets in local component state only — never in TanStack Query or storage); keep hooks/contexts separate from component-exporting files so `react-refresh` stays clean without rule suppressions.

- [ ] **Step 3: Create `app/AGENTS.md` and `app/CLAUDE.md`**

- `app/CLAUDE.md`: exact single line `@AGENTS.md`.
- `app/AGENTS.md` (concise, matching root `AGENTS.md` style, with valid `../` relative links and no copied version numbers, as in `web/AGENTS.md`):
  - **Ownership rule (prominent, near top):** logic belongs in `axon-client`, not in Dart or `app/rust/`. Flutter draws the UI, wires state, and provides platform glue (secure storage, system browser). `app/rust/src/api/` is a thin Dart-facing bridge over `axon-client` with exhaustive DTO conversions; anything shared by CLI and Flutter goes in `axon-client`.
  - **Toolchain:** Flutter exact release and Dart range pinned in `pubspec.yaml`, `material_ui` (never the deprecated `package:flutter/material.dart`), `flutter_riverpod` (`ProviderScope(retry: noProviderRetry)`), `go_router`, `gen_l10n` (`en-US` in `lib/l10n/app_en.arb`), `lucide_icons_flutter`, `flutter_secure_storage`, `flutter_web_auth_2`, `axon_app_bridge` (`app/rust/` via `flutter_rust_bridge`, pinned to the same release in `pubspec.yaml` and `rust/Cargo.toml`, and vendored Cargokit in `app/rust_builder/`). Targets: Windows, macOS, Linux, Android (`minSdk` 29; flavors `development`, `qa`, `production`), iOS; Flutter web is not a target.
  - **Commands:** Flutter (`--suppress-analytics` on every `flutter`/`dart` command): `flutter pub get`, `dart --suppress-analytics format --output=none --set-exit-if-changed lib test integration_test`, `flutter analyze`, `flutter test [test/<file>.dart]`, `flutter run -d <device> [--flavor <env>] --dart-define-from-file=config/<env>.json`, opt-in `flutter test integration_test/smoke_test.dart ...`. Bridge (`app/rust/`): `cargo fmt --check`, `bash scripts/ci/rust-toolchain-sync.sh`, `bash scripts/ci/bridge-clippy.sh`, `cargo deny check`, `cargo test --lib`, and from repo root `./db.sh test --manifest-path ../app/rust/Cargo.toml --features testkit --test bridge`. Codegen (from `backend/`): `cargo xtask bridge [--check]` (needs the `flutter_rust_bridge_codegen` and `cargo-expand` releases pinned in `backend/xtask/src/bridge.rs`; it prints the install command when one is missing), `cargo xtask tokens [--check]`. Android & Cargokit: `app/tool/android-dev.{sh,ps1}`, `bash app/tool/check-android-release.sh <apk>`, `cd app/rust_builder/cargokit/build_tool && dart pub get && dart test`.
  - **Generated and synced files (never edit by hand):** `lib/ui/theme/tokens.g.dart` (`cargo xtask tokens`), `lib/bridge/**` and `rust/src/frb_generated.rs` (`cargo xtask bridge`), `lib/l10n/generated/**` (`flutter gen-l10n` / `flutter pub get`), `assets/fonts/*.ttf` + `SHA256SUMS`, `assets/icon/axon-app-icon.{png,svg.sha256,png.sha256}` (checked by `cargo xtask tokens --check`).
  - **Design-system, bridge, and security rules:** read [design system](../docs/design/system/README.md) and component READMEs before UI work; reuse `AxonThemeTokens` and `lib/ui/widgets/`; warm neutrals, 1 px hairlines, no shadowed cards, no emoji, US English sentence case, all copy in `app_en.arb`, ≥ 44 px touch targets on touch/phone (`isTouchLayout`), `AxonFocusRing` on focusable controls, every `Tooltip` sets `excludeFromSemantics: true`, layouts down to `360 px`; keep `app/rust/rust-toolchain.toml` equal to `backend/rust-toolchain.toml`; no hand-written `unsafe` in `app/rust/` outside the Android JNI TLS hook; never ship `networkSecurityConfig` or dev trust in `qa`/`production` Android builds and keep R8 rules for `org.rustls.platformverifier.**` and `AxonTlsInit`; one-time token/invite secrets stay in local widget state only (never Riverpod providers or storage), and every storage/prefs key is scoped by `ENV`.

- [ ] **Step 4: Update root `AGENTS.md`, `.github/pull_request_template.md`, and contracts 01, 03, 04**

- `AGENTS.md`:
  - Under Layout (`web/` and `app/`), link `web/AGENTS.md` and `app/AGENTS.md`.
  - Under Commands, add `bash scripts/ci/rust-toolchain-sync.sh`, `bash scripts/ci/bridge-clippy.sh`, `dart --suppress-analytics format --output=none --set-exit-if-changed lib test integration_test`, and `bash app/tool/check-android-release.sh <apk>`.
- `.github/pull_request_template.md`:
  - Update the generated-artifact line to include `cargo xtask bridge --check`.
  - Add checkboxes for `./js.sh check` and `./js.sh audit` (when `web/` changed) and Flutter/bridge checks (`dart format`, `flutter analyze`, `flutter test`, `scripts/ci/rust-toolchain-sync.sh`, `scripts/ci/bridge-clippy.sh`, `app/rust` tests, and `app/tool/check-android-release.sh` when `app/` changed).
- `docs/contracts/01. Vision and architecture.md`:
  - Repository layout: add `rust-toolchain-sync.sh, bridge-clippy.sh` to the `scripts/ci/` comment and note `AGENTS.md` / `CLAUDE.md` under `web/` and `app/` if helpful.
- `docs/contracts/03. Infrastructure and tooling.md`:
  - CI table: remove future-tense "(from 04)" / "C7 adds..." wording; document `contract`'s `cargo xtask bridge --check` (with Flutter from `app/pubspec.yaml`, pinned `cargo-expand` and `flutter_rust_bridge_codegen`), `web`'s steps, `app`'s steps (including Java 17, the localization staleness check, `scripts/ci/rust-toolchain-sync.sh`, `scripts/ci/bridge-clippy.sh`, Cargokit `build_tool` tests, `cargo test --lib` + `--features testkit --test bridge`, and `app/tool/check-android-release.sh` on both `qa` and `production` release APKs), and `codeql.yml`'s `javascript-typescript` + web test `paths-ignore`.
- `docs/contracts/04. Client shells.md`:
  - Confirm the C7 section and Agent guides section match what shipped (no contradictions with Contract 03).

- [ ] **Step 5: Run doc, CI, and Bash 3.2 checks**

Run:
```bash
bash tests/scripts/run.sh test_docs.sh
bash tests/scripts/run.sh test_ci.sh
bash tests/scripts/run.sh test_bash32.sh
(cd web && pnpm run format:check)
```
Expected: `1 passed, 0 skipped, 0 failed` for all three script test files. `prettier --check` exits 0: it also reads `web/AGENTS.md` and `web/CLAUDE.md`, so an unformatted guide would turn the `web` job red. Fix a failure with `pnpm exec prettier --write AGENTS.md CLAUDE.md` in `web/`.

- [ ] **Step 6: Commit**

```bash
git add web/AGENTS.md web/CLAUDE.md app/AGENTS.md app/CLAUDE.md tests/scripts/test_docs.sh AGENTS.md .github/pull_request_template.md "docs/contracts/01. Vision and architecture.md" "docs/contracts/03. Infrastructure and tooling.md" "docs/contracts/04. Client shells.md"
git commit -m "docs: add web and app agent guides and update CI docs and PR template"
```

---

### Task 4: Green on GitHub and failure-proof check

**Files:**
- Modify: `docs/plans/2026-12-28-c7-ci-and-guides.md` (`## Execution record`)
- Create, only when the user declines the push: `docs/plans/2026-12-28-c7-ci-and-guides-verification.md`

- [ ] **Step 1: Check the bridge bindings on Linux before any push**

The committed bindings were generated on Windows and `contract` compares them byte for byte on Ubuntu. Run the check in a temporary WSL clone of the committed work branch, with the tools in a temporary root. The first run compiles both tools and takes several minutes, so run it in the background:

```bash
MSYS_NO_PATHCONV=1 wsl.exe -e bash -lc 'set -e
d=$(mktemp -d); trap "rm -rf $d" EXIT
git clone -q --depth 1 --branch ci/c7-ci-and-guides file:///mnt/d/Work/rust/axon "$d/axon"
cd "$d/axon/backend"
cargo install cargo-expand --version 1.0.131 --locked --root "$d/tools"
cargo install flutter_rust_bridge_codegen --version 2.13.0 --locked --root "$d/tools"
PATH="$d/tools/bin:$PATH" cargo xtask bridge --check'
```

Expected: exit 0 and no `is stale` line. If a file differs, find the platform-dependent input and fix it in `backend/xtask/src/bridge.rs` with a test. Do not commit bindings generated on Linux to get past it, because the check would then fail on Windows.

- [ ] **Step 2: Ask the user before pushing or opening any pull request**

Ask explicitly for both actions by name:
1. Push work branch `ci/c7-ci-and-guides` and open a pull request into `stage`.
2. (Optional, recommended) Push a throwaway draft PR to prove the new CI gates go red on real faults (`contract` on a stale bridge file, `web` on a formatting violation, `app` on an unresolved `app/rust/clippy.toml` path), then close the draft PR and delete the throwaway branch.

Wait for explicit user confirmation before running any `git push` or `gh pr create`.

If the user declines the push, skip Steps 3 and 4. The exit gate, every CI job green, needs GitHub, so C7 stays open. Write `docs/plans/2026-12-28-c7-ci-and-guides-verification.md` with one entry: the item (a green CI and CodeQL run of these commits, and the failure proof of Step 4), why an agent cannot do it (it needs the user's approval to push), and the trigger (the user pushes `stage` with C7 merged, or approves the pull request). Commit it with the branch, and tell the user that C7 is not finished.

- [ ] **Step 3: Watch every CI job on the pull request**

Run `gh pr checks --watch`. Every job must be green:
- `server`
- `server-windows`
- `cli-macos`
- `contract` (now including `cargo xtask openapi --check`, `cargo xtask tokens --check`, `cargo xtask bridge --check`, and `openapi-breaking.sh`)
- `docker`
- `scripts` (all 6 matrix jobs: `ubuntu-26.04`, `macos-26`, `windows-2025` shards `1/4`–`4/4`)
- `web`
- `app` (Dart format, analyze, Flutter tests, Cargokit tests, toolchain sync, bridge fmt/deny/clippy/unit/Postgres integration tests, QA + production Android release APKs + `check-android-release.sh`)
- `CodeQL / analyze (actions)`, `CodeQL / analyze (javascript-typescript)`, `CodeQL / analyze (rust)`

If any job goes red: inspect `gh run view <id> --log-failed`, diagnose the real root cause, fix it on the branch (with a regression test when our script/workflow logic was wrong), and push again. Never retry past a real failure, skip a test, or weaken a check. Most likely first-run issues to watch for on `ubuntu-26.04`:
1. `cargo xtask bridge --check` on the runner, if its environment differs from the WSL run of Step 1.
2. `flutter_rust_bridge_codegen` or `aws-lc-sys` Android NDK cross-compile environment (the download of NDK `28.2.13676358`, the runner's `ANDROID_NDK_HOME` pointing at NDK 27, SDK licenses, or `cmake`/host toolchain tools on `ubuntu-26.04`).
3. `apkanalyzer` path resolution or Java 17 compatibility in `app/tool/check-android-release.sh` on `ubuntu-26.04`.
4. Any genuine CodeQL alert in `web/` or `docker/shared/nginx/*.js` (fix the real code issue rather than suppressing it).

- [ ] **Step 4: Prove the new gates can fail (if approved in Step 2)**

On a throwaway branch created from `ci/c7-ci-and-guides` with a draft pull request into `stage`, make three tiny faults in one commit:
1. Change one word in a `///` comment of `app/lib/bridge/api.dart` -> `contract` must fail on `cargo xtask bridge --check`. Do not change whitespace: `dart format` would then stop the `app` job before it reaches fault 3.
2. Add an extra space in one `web/src/` file -> `web` must fail on `pnpm run format:check`.
3. Add a nonexistent `disallowed-methods` entry `{ path = "axon_core::does_not_exist", reason = "test" }` in `app/rust/clippy.toml` -> `app` must fail on `scripts/ci/bridge-clippy.sh` naming `app/rust/clippy.toml`.

Confirm all three jobs fail for those exact reasons via `gh run view <id> --log-failed`, then close the draft PR and delete both the remote and local throwaway branches.

- [ ] **Step 5: Record the execution record**

Add an `## Execution record` section to `docs/plans/2026-12-28-c7-ci-and-guides.md` recording:
- The green CI run URL and CodeQL run URL.
- Duration of every job (`server`, `server-windows`, `cli-macos`, `contract`, `docker`, `scripts`, `web`, `app`, `CodeQL`). Note if `app` exceeds 30 minutes (propose Cargokit Android target caching in a follow-up rather than expanding C7 scope).
- What was fixed during CI bring-up (if anything) and the failure-proof draft PR results.

- [ ] **Step 6: Commit**

```bash
git add docs/plans/2026-12-28-c7-ci-and-guides.md
git commit -m "docs: record the C7 exit gate"
```

## Out of scope

- Building macOS/iOS Flutter artifacts on CI (deferred until a Mac is available for verification; `cli-macos` covers only the Rust CLI side).
- Publishing Docker images, CLI binaries, or signed mobile installers/store builds (comes with the first-release contract).
- Enabling GitHub branch-protection required status checks on `main` and `stage` (a repository setting for the user to decide).
- Contract 05+ work (gateway front doors, providers, chat, key vault, usage).

## Execution record

Finished on 2026-12-29. The exit gate, every CI job green, is met by commit `33351f0`.

**First run.** The [CI run](https://github.com/asm2025/axon/actions/runs/52412478549) of `stage` at `a4d5084` failed. `app` stopped at `Check QA Android APK`, and `cli-macos` was canceled because GitHub had no macOS runner. CodeQL passed.

**Fixed during bring-up (`33351f0`).** The `rustls-platform-verifier` 0.2.0 AAR ships its own `xml/network_security_config`, which `check-android-release.sh` rejected by name. That config trusts only system CAs and allows cleartext to public CAs' revocation-list hosts. The `qa` and `production` manifests removed its manifest attribute, which upstream reports show can make the verifier report valid certificates as revoked ([issue 221](https://github.com/rustls/rustls-platform-verifier/issues/221)). Both manifests are gone, and the script now reads the config: it rejects a missing config, `debug-overrides` and any trust anchor other than the system CAs. This replaces the C5 and C6 plan steps that keep `tools:remove="android:networkSecurityConfig"`, and the two name-based test cases of Task 1.

**Green run.** [CI](https://github.com/asm2025/axon/actions/runs/52491598189) and [CodeQL](https://github.com/asm2025/axon/actions/runs/52491598245) of `33351f0`, on throwaway draft pull request [#1](https://github.com/asm2025/axon/pull/1):

| Job | Duration |
| --- | --- |
| `server` | 3m 3s |
| `server-windows` | 1m 56s |
| `cli-macos` | 1m 17s |
| `contract` (warm Cargo cache) | 1m 54s |
| `docker` | 4m 41s |
| `scripts` (`ubuntu-26.04`) | 4m 54s |
| `scripts` (`macos-26`) | 5m 39s |
| `scripts` (`windows-2025`, shards 1 to 4) | 3m 29s, 7m 57s, 4m 21s, 5m 9s |
| `web` | 48s |
| `app` | 14m 8s |
| CodeQL (`actions`, `javascript-typescript`, `rust`) | 39s, 43s, 8m 23s |

`app` stays under 30 minutes, so Android target caching is not needed.

**Failure proof.** A second commit on the same pull request added the three faults of Task 4 Step 4. In the [resulting run](https://github.com/asm2025/axon/actions/runs/52494019614), each job failed on its own fault:

| Job | Failed step | Message |
| --- | --- | --- |
| `contract` | `Check Flutter bridge bindings` | `app/lib/bridge/api.dart is stale; run cargo xtask bridge` |
| `web` | `Check web formatting` | `[warn] src/main.tsx` |
| `app` | `Run bridge clippy` | `error: unresolved disallowed-methods path in app/rust/clippy.toml` |

The rest of that run was canceled once the three jobs had failed. The pull request was closed unmerged and its branch deleted.

**Still waiting.** A release build against a public certificate, in `2026-12-28-c7-ci-and-guides-verification-deferred.md`.
