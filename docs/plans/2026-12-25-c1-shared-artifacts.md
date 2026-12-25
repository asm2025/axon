# C1: Shared Artifacts Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the single generated source for shared client artifacts: the TypeScript step of `cargo xtask openapi`, `cargo xtask tokens` (CSS and Dart design tokens, web WOFF2 fonts, Flutter static TTF verification, synced logos, and the 1024 px PNG app icon check), and keep the CI `contract` job green with them.

**Architecture:** `backend/xtask/` gains two focused modules, `openapi.rs` and `tokens/` (`mod.rs`, `schema.rs`, `css.rs`, `dart.rs`, `assets.rs`), all taking an injectable repository root so every generator and check runs hermetically in `tempfile` unit tests. `openapi` runs `web/`'s pinned `openapi-typescript` directly through `node` (avoiding `.cmd` wrappers and network checks) against a temporary JSON file so `--check` never mutates workspace files. `tokens` reads `docs/design/system/tokens.json` once, emits `web/src/styles/tokens.css` and `app/lib/ui/theme/tokens.g.dart` (already formatted for Dart 3.14), mirrors WOFF2 and SVG assets, and verifies the committed static TTFs and 1024 px PNG export with `emixcrypto`'s SHA-256.

**Tech Stack:** Rust 1.100.1 (edition 2024, `serde_json`, `emixcrypto`, `tempfile`, `anyhow` — no new external crate in `Cargo.lock`), Node 26.15.0, pnpm 12.30.1, `openapi-typescript` 7.13.0 with `typescript` 5.9.3, Dart 3.14 (`dart format` 3.1.14), GitHub Actions.

**Spec:** [Contract 04 C1](../contracts/04.%20Client%20shells.md#c1-shared-artifacts), with its [Shared artifacts](../contracts/04.%20Client%20shells.md#shared-artifacts), [Fonts for Flutter](../contracts/04.%20Client%20shells.md#risks-and-checks-at-phase-start) and [Order](../contracts/04.%20Client%20shells.md#order) sections. Read also [01 Engineering standards](../contracts/01.%20Vision%20and%20architecture.md#engineering-standards) and [03 CI](../contracts/03.%20Infrastructure%20and%20tooling.md#ci-githubworkflowsciyml).

## Carried-over work

Every `docs/plans/*-deferred.md` and `*-verification*.md` was scanned on 2026-12-25.

- **Pulled in:** none. No open `-deferred.md` entry has a C1 trigger.
- **Not C1:** `f2-deferred` (mobile half of `aws-lc-sys`) waits for 04 C5; `f8-deferred` and `i8-deferred` (master key rotation text) wait for contract 05; `i8-deferred` (rollback without restore) waits for the first release.
- **Waiting for the user, trigger met:** `i4-verification`, `f6-verification`, `f7-verification`, and `i8-verification`. Agents do not do these, and they do not block C1.

## Checked before planning

Checked on 2026-12-25 at `3ab5c84`, on Windows:

- Local tool versions: `rustc 1.100.1`, `node v26.15.0`, `pnpm 12.30.1`, Flutter `3.50.1` with Dart SDK `3.14.0` (`dart format 3.1.14`).
- `web/` and `app/` have no tracked files yet. `assets/` holds the 7 SVGs from `docs/design/system/assets/Logos/`, currently byte-identical to the design system.
- `docs/design/system/tokens.json` uses 17 color tokens (14 dark/light pairs, 2 aliases `{ink}` and `{accent}`, 1 theme-independent constant `signal: "#f04f1c"`), 1 shadow (`shadow-float`), 8 spacing tokens, 5 radius tokens, 6 layout tokens, 3 variable WOFF2 fonts, and 14 type styles.
- Rounded down to static multiples of 100 (`550 -> 500`, `650 -> 600`), the exact static weights Flutter uses are:
  - `Bricolage Grotesque`: `600` (`heading-2`, `heading-3`), `700` (`display-xl`, `display-lg`, `heading-1`) -> 2 files
  - `Onest`: `400` (`body-lg`, `body`, `caption`), `500` (`body-strong`) -> 2 files
  - `JetBrains Mono`: `400` (`code`), `500` (`eyebrow`, `label-mono`, `metric`), `600` (`metric-lg`) -> 3 files
  Total: 7 static TTF files. All three upstream repositories ship them under SIL OFL 1.1, and each of the 7 was checked: no `fvar` table, and the expected `usWeightClass`.
  - `JetBrains/JetBrainsMono`: release `v2.304`.
  - `simpals/onest`: release `2.001` (`onest-2.001.zip`, folder `onest-2.001/fonts/ttf/`).
  - `ateliertriay/bricolage`: no release and no tag; `fonts/ttf/` at commit `84745e5b96261ae5f8c6c856e262fe78d1d6efdd` (font version 1.001).
- `openapi-typescript` 7.13.0 needs `typescript` `^5.x`. With `typescript` 7.1.2 (npm's `latest`) it crashes at startup (`Cannot read properties of undefined (reading 'createKeywordTypeNode')`); with 5.9.3 it works and `pnpm peers check` reports no issue. Without an explicit pin, pnpm silently picks a 5.x for the peer.
- `node <cli.js> <absolute path>` works on Windows with a `C:\...` path: the output for two input paths is byte-identical, has no `\r` and does not echo the path.
- `backend/openapi.json` has 20 paths and 29 operations.
- Flutter 3.50.1 deprecates `package:flutter/material.dart` in favor of the pub.dev package `material_ui` (1.14.0), and `flutter analyze` exits `1` on that notice. A `ThemeExtension` importing `package:material_ui/material_ui.dart` analyzes clean.
- The `server` CI job runs `cargo test --workspace --exclude axon-server`, `xtask` included, with neither a pinned Node nor `web/node_modules`, so no `xtask` test may need either.
- `docker/server.Dockerfile` builds with `--locked`. Adding `emixcrypto` to `xtask` changes `xtask`'s entry in `backend/Cargo.lock`; moving `tempfile` between its dependency tables does not.
- `docs/design/system/assets/Logos/axon-app-icon.svg` is pure geometry (one 1024×1024 `rx="224"` rounded rect, two paths, four circles; no text or CSS variables), so any SVG renderer (headless Chrome/Edge, Playwright, or `rsvg-convert`) draws the same image: a 1024×1024 RGBA PNG with transparent outer corners. The bytes differ between renderers, so the export is committed and hashed, never regenerated by a check.
- `emixcrypto` 0.7 (`sha2`) and `tempfile` 3.27 are already in `backend/Cargo.toml` `[workspace.dependencies]` and `Cargo.lock`.
- `.gitattributes` already sets `text eol=lf` on `*.svg`, `backend/openapi.json`, `web/src/api/schema.d.ts`, `web/src/styles/tokens.css`, and `app/lib/ui/theme/tokens.g.dart`.
- `.github/workflows/ci.yml` already runs `cargo xtask openapi --check` in the `contract` job without Node or `web/node_modules` installed; Task 4 updates that job so `stage` CI stays green when C1 lands.
- `docker/web.Dockerfile` still serves `docker/web/placeholder/` until C2, so adding minimal `web/package.json` in C1 does not disturb `docker/ci/check.sh` or `docker/ci/smoke.sh`. `doctor` flips `web-packages` from `SKIP` to `PASS` once `./js.sh install` has run.

## Decisions

- **Minimal `web/` pin in C1.** `cargo xtask openapi` must run `web/`'s pinned `openapi-typescript`, so C1 commits `web/.nvmrc` (`26.15.0`), `web/package.json` (`private: true`, `packageManager: "pnpm@12.30.1"`, `engines.node: ">=26.15.0 <27"`, exact `openapi-typescript` and `typescript` devDependencies), and `web/pnpm-lock.yaml`. The React/Vite/Tailwind toolchain and the five `js check` scripts (`typecheck`, `lint`, `format:check`, `test`, `build`) stay in C2.
- **`typescript` stays on 5.x.** C1 pins `typescript` 5.9.3 explicitly instead of relying on pnpm's automatic peer, so C2 cannot move it to 7.x by adding "the latest TypeScript". Contract 04 records the limit (Task 4).
- **Direct `node` invocation for `openapi-typescript`.** `xtask` resolves the CLI entrypoint from `web/node_modules/openapi-typescript/package.json` (`bin`) and spawns `node <entrypoint> <temp-openapi.json>` with `current_dir(web/)`, capturing stdout and normalizing `\r\n` to `\n`. This works identically on Windows, Linux and macOS without `cmd.exe` shims or `pnpm` network checks, and never writes to `web/src/api/schema.d.ts` during `--check`.
- **`cargo test` never needs Node.** The write, check and normalize logic takes the TypeScript renderer as a closure, so unit tests pass a fake one. The real `openapi-typescript` runs in `cargo xtask openapi --check` in the `contract` job. That run also proves determinism: it compares output made on Linux from a random temporary path with the committed file.
- **Committed PNG and checksum locations.**
  - `app/assets/icon/axon-app-icon.png` (1024×1024 RGBA PNG), `app/assets/icon/axon-app-icon.svg.sha256` (`<64-hex>  axon-app-icon.svg\n`) and `app/assets/icon/axon-app-icon.png.sha256` (`<64-hex>  axon-app-icon.png\n`). The SVG hash catches an icon change without a new export; the PNG hash catches an edit to the export itself. Keeping them under `app/assets/icon/` leaves `assets/` 100% identical to `docs/design/system/assets/Logos/` (the 7 SVGs only) and puts the PNG where `flutter_launcher_icons` reads it in C5.
  - `app/assets/fonts/SHA256SUMS` (`<64-hex>  <Filename>.ttf\n`, sorted by filename, LF, standard `sha256sum` format).
- **Logos in `web/public/`.** `cargo xtask tokens` syncs all 7 `axon-*.svg` files from `docs/design/system/assets/Logos/` into `web/public/` (the same filenames as `assets/`). It only manages `axon-*.svg` there and never deletes or rejects non-logo files in `web/public/` (such as C2's `config.json` and `theme-init.js`).
- **Dart token surface.** `app/lib/ui/theme/tokens.g.dart` defines `AxonThemeTokens extends ThemeExtension<AxonThemeTokens>` (the 17 `Color` tokens with aliases resolved and `BoxShadow shadowFloat`, `dark`, `light`, `copyWith`, `lerp`), plus `AxonSpacing`, `AxonRadius`, `AxonLayout`, `AxonFonts`, and `AxonTypography`. It imports `package:material_ui/material_ui.dart`, not the deprecated `package:flutter/material.dart`; C5 adds `material_ui` to `app/pubspec.yaml`. Each `AxonTypography` style sets `fontFamily` and `fontFamilyFallback` from `type.families`: the first family is primary, and the rest are fallbacks without the CSS-only keywords (`system-ui`, `-apple-system`, `ui-monospace`, `sans-serif`, `monospace`), which name no font in Flutter. Colors use non-deprecated `const Color(0xAARRGGBB)` literals; weights round down to multiples of 100 (`550 -> FontWeight.w500`, `650 -> FontWeight.w600`); `opticalSize` is omitted; `letterSpacing` converts `em` to logical pixels (`em * fontSize`); `height` is `lineHeight / fontSize`. The generator emits Dart 3.14 formatted output directly so `cargo xtask tokens --check` never needs Dart installed while `dart format --output=none --set-exit-if-changed` passes.
- **CI `contract` job in C1.** Because `.github/workflows/ci.yml` already runs `cargo xtask openapi --check` on every push to `stage` and Contract 04 forbids `--rust-only` in CI, C1 adds Node + pnpm setup, `pnpm install --frozen-lockfile` in `web/`, and `cargo xtask tokens --check` to the `contract` job now instead of leaving `stage` red until C7. C7 still adds `bridge --check` plus the `web` and `app` jobs.

## Global Constraints

- US English everywhere. Conventional Commits. Work and commit directly on local `stage`; create no work branch. Never merge to `main`; do not push without the user's word.
- No `unwrap`, `expect` or `panic!` outside tests. `xtask` uses `anyhow`.
- `schema.d.ts`, `tokens.css` and `tokens.g.dart` carry a "generated, do not edit" header. `openapi.json` (JSON has no comments) and the copied WOFF2 and SVG files cannot. Every generated text file uses LF line endings with a trailing newline. Never edit generated files by hand.
- `pnpm install`, `pnpm add`, `flutter pub` and downloads need the network, so run them outside the sandbox where one is active; all other commands run sandboxed first.
- Every GitHub Action `uses:` in `.github/workflows/*.yml` is pinned to a full 40-character commit SHA verified via `gh api` with `# v<version>` in a comment.
- Zero new external crates in `backend/Cargo.lock`; reuse workspace `emixcrypto` and `tempfile`. The only lockfile change is `emixcrypto` in `xtask`'s own entry, committed with Task 3.
- Never stop, restart or remove running `axon-*` containers or volumes.

## Review Focus

1. **CRLF or temp-path leakage in `schema.d.ts`:** `openapi-typescript` on Windows may emit `\r\n`, or a future version might echo the input path; `xtask` must normalize line endings to `\n`, and the `contract` job must reproduce the committed file on Linux from a random temporary path. (Tasks 1 & 4)
2. **Non-logo files in `web/public/`:** C2 adds `config.json` and `theme-init.js` to `web/public/`; `cargo xtask tokens` and `--check` must preserve them while still failing on stale, missing, or edited `axon-*.svg` files. (Task 3)
3. **Token weight drift:** adding or changing a style's `fontWeight` in `tokens.json` changes the required static TTF set; `cargo xtask tokens` must derive the exact required filenames from `tokens.json` and fail when `app/assets/fonts/SHA256SUMS` or `app/assets/fonts/` is missing a required weight or keeps an unused one. (Task 3)
4. **Bad upstream font binary or corrupt PNG:** a downloaded TTF might be a variable font (`fvar` table) or wrong weight class, or `axon-app-icon.png` might be truncated, edited or the wrong size; Task 2 verifies OpenType `OS/2.usWeightClass` and absence of `fvar`, and Task 3 verifies the PNG signature and IHDR dimensions `1024×1024` alongside the SHA-256 of both the SVG and the PNG. (Tasks 2 & 3)
5. **Missing Node or uninstalled `web/node_modules`:** `cargo xtask openapi` (with or without `--check`) must never silently skip TypeScript when `--rust-only` is absent; it must exit nonzero with a message naming `./js.sh install` and `--rust-only`, and `--check` must never modify workspace files. (Task 1)
6. **Dart that formats but does not compile:** `dart format` only parses, and `app/` has no pubspec until C5, so a wrong `lerp` or `copyWith` signature would stay hidden; Task 3 runs `flutter analyze` on the generated file in a throwaway package. (Task 3)

## File Structure

| File | Responsibility |
| --- | --- |
| `web/.nvmrc` | Exact Node LTS pin (`26.15.0`) |
| `web/package.json`, `web/pnpm-lock.yaml` | pnpm pin (`packageManager`), `engines.node`, pinned `openapi-typescript` and `typescript` |
| `web/src/api/schema.d.ts` | Generated TypeScript API types from `backend/openapi.json` |
| `web/src/styles/tokens.css` | Generated CSS custom properties, typography classes and `@font-face` rules |
| `web/src/assets/fonts/*.woff2` | Copied variable WOFF2 fonts (3 files) |
| `web/public/axon-*.svg` | Copied logo SVGs (7 files) |
| `app/lib/ui/theme/tokens.g.dart` | Generated Flutter `ThemeExtension` and token constants |
| `app/assets/fonts/*.ttf`, `app/assets/fonts/SHA256SUMS` | Upstream static TTF weights (7 files) and committed SHA-256 manifest |
| `app/assets/icon/axon-app-icon.png`, `app/assets/icon/axon-app-icon.{svg,png}.sha256` | Exported 1024×1024 PNG app icon, and the SHA-256 of its source SVG and of the PNG |
| `backend/Cargo.toml`, `backend/Cargo.lock`, `backend/xtask/Cargo.toml` | Wire workspace `emixcrypto` and `tempfile` into `xtask` |
| `backend/xtask/src/main.rs` | CLI dispatch for `openapi`, `tokens`, `zitadel-bootstrap` |
| `backend/xtask/src/openapi.rs` | `openapi [--check] [--rust-only]` and unit tests |
| `backend/xtask/src/tokens/{mod,schema,css,dart,assets}.rs` | `tokens [--check]` parser, CSS/Dart emitters, asset/checksum verifier, unit tests |
| `.gitattributes`, `THIRD_PARTY_NOTICES.md`, `AGENTS.md`, `README.md`, `.github/pull_request_template.md`, `.github/workflows/ci.yml`, `docs/contracts/03. Infrastructure and tooling.md`, `docs/contracts/04. Client shells.md` | LF/binary attributes, font attributions, command docs, quality gate, `contract` CI job |

---

### Task 1: Web package pin and the TypeScript step of `cargo xtask openapi`

**Files:**
- Create: `web/.nvmrc`, `web/package.json`, `web/pnpm-lock.yaml`, `web/src/api/schema.d.ts`
- Create: `backend/xtask/src/openapi.rs`
- Modify: `backend/Cargo.toml`, `backend/xtask/Cargo.toml`, `backend/xtask/src/main.rs`

**Interfaces:**
- Consumes: `axon_api::document()`, `tempfile::NamedTempFile`, `web/node_modules/openapi-typescript`.
- Produces, in `backend/xtask/src/openapi.rs`:

```rust
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct OpenApiOptions {
    pub check: bool,
    pub rust_only: bool,
}

pub(crate) fn parse_args(args: &[&str]) -> Result<OpenApiOptions, String>;
/// Runs `run_with` with the real `openapi-typescript`, started through `node_bin`.
pub(crate) fn run(root: &Path, options: &OpenApiOptions, node_bin: &OsStr) -> Result<bool>;
/// Takes the document and returns the raw TypeScript. Never called with `rust_only`.
fn run_with(
    root: &Path,
    options: &OpenApiOptions,
    render_ts: impl FnOnce(&str) -> Result<String>,
) -> Result<bool>;
```

- CLI contract: `cargo xtask openapi [--check] [--rust-only]` (flags in either order; unknown, duplicate, or positional args exit `2` with usage; stale/missing output on `--check` exits `1`; missing `node` or uninstalled `openapi-typescript` exits `1` naming `./js.sh install` and `--rust-only`).

- [ ] **Step 1: Pin `web/` toolchain and install `openapi-typescript`**

Create `web/.nvmrc` containing `26.15.0\n` and `web/package.json`:

```json
{
  "name": "axon-web",
  "private": true,
  "version": "0.1.0",
  "packageManager": "pnpm@12.30.1",
  "engines": {
    "node": ">=26.15.0 <27"
  }
}
```

In `web/`, run `pnpm add -D -E openapi-typescript@7.13.0 typescript@5.9.3`. Never install `typescript` without a version: npm's `latest` is 7.x, which crashes `openapi-typescript`. Run `pnpm peers check` and expect `No peer dependency issues found`. Verify `web/node_modules/openapi-typescript/package.json` exists and inspect its `bin` entry.

- [ ] **Step 2: Move `tempfile` in manifests**

In `backend/Cargo.toml`, move `tempfile = "3.27"` above `# Tests only.` (it is now used by `xtask` at runtime). In `backend/xtask/Cargo.toml`, move `tempfile.workspace = true` from `[dev-dependencies]` to `[dependencies]`.

- [ ] **Step 3: Write failing unit tests in `backend/xtask/src/openapi.rs`**

Create `backend/xtask/src/openapi.rs` with stub `parse_args` / `run` (returning `Err` / `todo`-free `bail!("not implemented")`) and a `#[cfg(test)] mod tests` block covering:

| Test | Asserts |
| --- | --- |
| `parse_args_accepts_flags_in_any_order` | `[]`, `["--check"]`, `["--rust-only"]`, `["--check", "--rust-only"]`, `["--rust-only", "--check"]` parse to the matching `OpenApiOptions` |
| `parse_args_rejects_unknown_duplicate_and_positional` | `["--bogus"]`, `["--check", "--check"]`, `["--rust-only", "--rust-only"]`, `["extra"]` all return `Err` |
| `rust_only_writes_and_checks_without_node` | With `node_bin = OsStr::new("axon-no-such-node")` and `rust_only: true`: write creates `backend/openapi.json` (LF, trailing newline) and returns `Ok(true)`; `--check` returns `Ok(true)`; editing `backend/openapi.json` makes `--check` return `Ok(false)` without modifying it |
| `missing_node_modules_fails_with_guidance` | In a tempdir without `web/node_modules/openapi-typescript`, `run` with `rust_only: false` returns `Err` whose message mentions `./js.sh install` and `--rust-only` |
| `missing_node_binary_fails_with_guidance` | No Node is started: in a tempdir with a stub `web/node_modules/openapi-typescript/package.json` (`"bin": "bin/cli.js"`) and `bin/cli.js`, calling `run` with `node_bin = OsStr::new("axon-no-such-node")` returns `Err` naming `--rust-only` |
| `typescript_step_normalizes_crlf_and_detects_staleness` | Through `run_with` in a tempdir, with a closure that asserts its input is valid JSON and returns `"/** generated */\r\nexport interface paths {}\r\n"`: write mode writes `web/src/api/schema.d.ts` with `\n` only (no `\r`), returns `Ok(true)`; check mode returns `Ok(true)`; hand-editing `web/src/api/schema.d.ts` makes check mode return `Ok(false)` and leaves the edited file untouched |
| `check_leaves_stale_openapi_json_untouched_and_fails` | Through `run_with` with the same closure: editing `backend/openapi.json` while `web/src/api/schema.d.ts` is current makes check mode return `Ok(false)` and leaves `backend/openapi.json` unchanged |

No test starts Node or reads `web/node_modules`, because the `server` CI job has neither (see [Decisions](#decisions)).

Wire `mod openapi;` in `backend/xtask/src/main.rs`.

- [ ] **Step 4: Run the tests to verify they fail**

Run in `backend/`: `cargo test -p xtask openapi`.
Expected: FAIL ("not implemented").

- [ ] **Step 5: Implement `backend/xtask/src/openapi.rs` and update `backend/xtask/src/main.rs`**

Implementation details:
- `render_openapi_json() -> Result<String>`: `serde_json::to_string_pretty(&axon_api::document())` + `'\n'`.
- `resolve_openapi_ts_bin(web_dir: &Path) -> Result<PathBuf>`: reads `web/node_modules/openapi-typescript/package.json`, extracts `bin` (handling either a string or an object keyed `"openapi-typescript"`), joins with `web/node_modules/openapi-typescript`, and verifies the target file exists. When `package.json` or the bin is missing, bails with `"web/node_modules/openapi-typescript is missing; run ./js.sh install (or pass --rust-only)"`.
- `render_typescript(web_dir: &Path, openapi_json: &str, node_bin: &OsStr) -> Result<String>`: writes `openapi_json` to a `tempfile::Builder::new().suffix(".json").tempfile()`, spawns `Command::new(node_bin).arg(&cli_js).arg(temp.path()).current_dir(web_dir)` with stdout/stderr captured. Maps `ErrorKind::NotFound` to a clear message naming `node` and `--rust-only`. On nonzero exit, bails with the captured stderr. Returns stdout as is.
- `normalize(text: &str) -> String`: turns `\r\n` into `\n` and ensures a single trailing `\n`.
- `run(root, options, node_bin)`: calls `run_with` with a closure around `render_typescript`.
- `run_with(root, options, render_ts)`:
  1. Checks or writes `root.join("backend/openapi.json")`. In `--check` mode, never writes; records whether `openapi.json` was stale/missing (printing `backend/openapi.json is missing or unreadable; run cargo xtask openapi` or `backend/openapi.json is stale; run cargo xtask openapi`).
  2. If `!options.rust_only`, calls `render_ts` with `expected_json` and passes the result through `normalize`, then checks or writes `root.join("web/src/api/schema.d.ts")` (creating parent directories on write; printing `web/src/api/schema.d.ts is missing or unreadable; run cargo xtask openapi` or `web/src/api/schema.d.ts is stale; run cargo xtask openapi` on `--check` mismatch).
  3. Returns `Ok(true)` only when every checked file matches (or write succeeded).
- In `backend/xtask/src/main.rs`: route `"openapi"` through `openapi::parse_args(&rest[1..])` and `openapi::run(&repo_root()?, &options, OsStr::new("node"))`, updating `USAGE`.

- [ ] **Step 6: Run tests and generate `web/src/api/schema.d.ts`**

```bash
(cd backend && cargo test -p xtask)
(cd backend && cargo xtask openapi)
(cd backend && cargo xtask openapi --check)
(cd backend && cargo xtask openapi --check --rust-only)
```

Expected: all tests PASS, `web/src/api/schema.d.ts` is created with the `openapi-typescript` generated header and all 20 API paths (29 operations), and both `--check` commands exit `0`. Verify `./doctor.sh check` (with `AXON_DOCTOR_ONLY=web-packages`) reports `PASS`.

- [ ] **Step 7: Lint and commit**

Run in `backend/`: `cargo fmt --check`, `cargo clippy -p xtask --all-targets --all-features -- -D warnings`, `cargo deny check`.
Commit: `feat(xtask): generate TypeScript API types with cargo xtask openapi` (staging `web/.nvmrc`, `web/package.json`, `web/pnpm-lock.yaml`, `web/src/api/schema.d.ts`, `backend/Cargo.toml`, `backend/xtask/`).

---

### Task 2: Upstream static TTF fonts and 1024 px PNG app icon export

**Files:**
- Create: `app/assets/fonts/BricolageGrotesque-SemiBold.ttf`, `app/assets/fonts/BricolageGrotesque-Bold.ttf`, `app/assets/fonts/Onest-Regular.ttf`, `app/assets/fonts/Onest-Medium.ttf`, `app/assets/fonts/JetBrainsMono-Regular.ttf`, `app/assets/fonts/JetBrainsMono-Medium.ttf`, `app/assets/fonts/JetBrainsMono-SemiBold.ttf`, `app/assets/fonts/SHA256SUMS`
- Create: `app/assets/icon/axon-app-icon.png`, `app/assets/icon/axon-app-icon.svg.sha256`, `app/assets/icon/axon-app-icon.png.sha256`
- Modify: `THIRD_PARTY_NOTICES.md`, `.gitattributes`

**Interfaces:**
- Produces:
  - `app/assets/fonts/SHA256SUMS`: sorted lines `<64 lowercase hex>  <Filename>.ttf\n` (LF), covering the exact 7 static TTFs Task 3 derives from `tokens.json`.
  - `app/assets/icon/axon-app-icon.png`: 1024×1024 RGBA PNG with transparent outer corners matching `docs/design/system/assets/Logos/axon-app-icon.svg`.
  - `app/assets/icon/axon-app-icon.svg.sha256`: single line `<64 lowercase hex>  axon-app-icon.svg\n` (LF), matching the SHA-256 of `docs/design/system/assets/Logos/axon-app-icon.svg`.
  - `app/assets/icon/axon-app-icon.png.sha256`: single line `<64 lowercase hex>  axon-app-icon.png\n` (LF), matching the SHA-256 of the committed PNG.

- [ ] **Step 1: Acquire the 7 upstream static TTF files**

Download each family's static TTF files (SIL OFL 1.1) from its own upstream repository into `!tmp/fonts/`. Contract 04 requires upstream files, so do not use Google Fonts packages:
- **JetBrains Mono** (`JetBrains/JetBrainsMono`, release `v2.304`, `JetBrainsMono-2.304.zip`): `JetBrainsMono-Regular.ttf`, `JetBrainsMono-Medium.ttf`, `JetBrainsMono-SemiBold.ttf`.
- **Onest** (`simpals/onest`, release `2.001`, `onest-2.001.zip`, folder `onest-2.001/fonts/ttf/`): `Onest-Regular.ttf` (400), `Onest-Medium.ttf` (500).
- **Bricolage Grotesque** (`ateliertriay/bricolage`, which has no release or tag; `fonts/ttf/` at commit `84745e5b96261ae5f8c6c856e262fe78d1d6efdd`): `BricolageGrotesque-SemiBold.ttf` (600), `BricolageGrotesque-Bold.ttf` (700). Take the files without a size in the name, not the `12pt`, `96pt` or `Condensed` ones.

Copy the 7 files into `app/assets/fonts/`. `THIRD_PARTY_NOTICES.md` records the two release tags, and the commit with font version 1.001 for Bricolage Grotesque.

- [ ] **Step 2: Verify every TTF is a true static font at its exact weight**

Run a short Python check against all 7 files in `app/assets/fonts/` parsing the SFNT table directory (`sfntVersion` in `0x00010000` / `OTTO`), asserting:
1. No `fvar` table is present (not a variable font).
2. The `OS/2` table's `usWeightClass` equals the expected weight:
   - `BricolageGrotesque-SemiBold.ttf` == `600`
   - `BricolageGrotesque-Bold.ttf` == `700`
   - `Onest-Regular.ttf` == `400`
   - `Onest-Medium.ttf` == `500`
   - `JetBrainsMono-Regular.ttf` == `400`
   - `JetBrainsMono-Medium.ttf` == `500`
   - `JetBrainsMono-SemiBold.ttf` == `600`

Expected: all 7 pass. If any downloaded file has an `fvar` table or wrong `usWeightClass`, replace it from the upstream source of Step 1 before continuing.

- [ ] **Step 3: Write `app/assets/fonts/SHA256SUMS`**

Compute lowercase SHA-256 for each of the 7 `.ttf` files sorted alphabetically by filename and write `app/assets/fonts/SHA256SUMS` (LF, two spaces between digest and filename, trailing newline).

- [ ] **Step 4: Export `app/assets/icon/axon-app-icon.png` (1024×1024) and both SHA-256 files**

Render `docs/design/system/assets/Logos/axon-app-icon.svg` to `app/assets/icon/axon-app-icon.png` at exact 1024×1024 RGBA with transparent corners outside the `rx="224"` rounded rect (for example using headless Chrome/Edge with `--headless=new --default-background-color=00000000 --window-size=1024,1024 --force-device-scale-factor=1 --screenshot=...` on a minimal HTML wrapper with zero margin and transparent background, or `rsvg-convert -w 1024 -h 1024`).

Verify the PNG programmatically and visually:
1. Check PNG magic (`89 50 4E 47 0D 0A 1A 0A`), IHDR width `1024`, height `1024`, color type `6` (RGBA), pixel `(0, 0)` alpha `0` (transparent corner), pixel `(512, 512)` opaque `#121012` background or `#f04f1c` / `#f4eff1` mark.
2. Inspect `app/assets/icon/axon-app-icon.png` by opening the image to confirm crisp anti-aliased rendering with no clipping or white matte.
3. Compute lowercase SHA-256 of `docs/design/system/assets/Logos/axon-app-icon.svg` (which is LF per `.gitattributes`) and write `app/assets/icon/axon-app-icon.svg.sha256` as `<sha256>  axon-app-icon.svg\n`. Then hash the final PNG and write `app/assets/icon/axon-app-icon.png.sha256` as `<sha256>  axon-app-icon.png\n`.

- [ ] **Step 5: Update `THIRD_PARTY_NOTICES.md` and `.gitattributes`**

- In `THIRD_PARTY_NOTICES.md` (`## Fonts`), keep the three SIL OFL 1.1 entries and note for each family its upstream release (for Bricolage Grotesque, the commit and font version) and that axon ships both the variable WOFF2 file (`web/src/assets/fonts/`, from `docs/design/system/fonts/`) and the static TTF weights (`app/assets/fonts/`).
- In `.gitattributes`, add:
  ```gitattributes
  app/assets/fonts/SHA256SUMS text eol=lf
  app/assets/icon/*.sha256 text eol=lf
  *.png binary
  *.ttf binary
  *.woff2 binary
  ```
- Remove `!tmp/fonts/` scratch files.

- [ ] **Step 6: Commit**

Commit: `chore(assets): add Flutter static TTF fonts and 1024 px PNG app icon` (staging `app/assets/fonts/`, `app/assets/icon/`, `THIRD_PARTY_NOTICES.md`, `.gitattributes`).

---

### Task 3: `cargo xtask tokens [--check]` generator and verifier

**Files:**
- Modify: `backend/xtask/Cargo.toml`, `backend/Cargo.lock`, `backend/xtask/src/main.rs`
- Create: `backend/xtask/src/tokens/mod.rs`, `backend/xtask/src/tokens/schema.rs`, `backend/xtask/src/tokens/css.rs`, `backend/xtask/src/tokens/dart.rs`, `backend/xtask/src/tokens/assets.rs`
- Generate: `web/src/styles/tokens.css`, `web/src/assets/fonts/*.woff2`, `web/public/axon-*.svg`, `app/lib/ui/theme/tokens.g.dart`

**Interfaces:**
- Consumes: `docs/design/system/tokens.json`, `docs/design/system/fonts/*.woff2`, `docs/design/system/assets/Logos/*.svg`, `app/assets/fonts/{*.ttf,SHA256SUMS}`, `app/assets/icon/axon-app-icon.{png,svg.sha256,png.sha256}`, `emixcrypto::Sha256Hash`.
- Produces, in `backend/xtask/src/tokens/mod.rs`:

```rust
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct TokensOptions {
    pub check: bool,
}

pub(crate) fn parse_args(args: &[&str]) -> Result<TokensOptions, String>;
pub(crate) fn run(root: &Path, options: &TokensOptions) -> Result<bool>;
```

- Produces generated files:
  - `web/src/styles/tokens.css`: starts with `/* Generated from docs/design/system/tokens.json — do not edit. */`, defines `:root, [data-theme="dark"]`, `[data-theme="light"]`, `:root` spacing/radius/layout/font/text variables, `.display-xl`..`.code` classes (with `font-variation-settings: "opsz" <N>;` when `opticalSize` is present), and `@font-face` rules pointing at `url("../assets/fonts/<basename>") format("woff2")`.
  - `app/lib/ui/theme/tokens.g.dart`: starts with `// Generated from docs/design/system/tokens.json — do not edit.`, imports `package:material_ui/material_ui.dart`, defines `AxonThemeTokens extends ThemeExtension<AxonThemeTokens>` (`dark`, `light`, `copyWith`, `lerp`), `AxonSpacing`, `AxonRadius`, `AxonLayout`, `AxonFonts`, and `AxonTypography`.

- [ ] **Step 1: Add `emixcrypto.workspace = true` to `backend/xtask/Cargo.toml`**

Add `emixcrypto.workspace = true` to `[dependencies]` in `backend/xtask/Cargo.toml` (alphabetical order). Then run `cargo metadata --offline --format-version 1 > /dev/null` in `backend/` and check with `git diff backend/Cargo.lock` that the only change is one `emixcrypto` line in `xtask`'s entry.

- [ ] **Step 2: Write failing unit tests across `backend/xtask/src/tokens/`**

Create the `tokens/` module files with minimal stubs and unit tests covering every contract rule and Review Focus item:

| Module | Test | Asserts |
| --- | --- | --- |
| `tokens::mod` | `parse_args_accepts_check_and_rejects_bad_args` | `[]`, `["--check"]` succeed; `["--bogus"]`, `["--check", "--check"]`, `["extra"]` fail |
| `tokens::schema` | `parses_real_design_system_tokens_json` | Parses `docs/design/system/tokens.json`: 17 colors, 1 shadow, 8 spacing, 5 radius, 6 layout, 3 fonts, 14 type styles; resolves `{ink}` and `{accent}` to dark/light hexes; keeps `signal` identical in dark and light; computes exact 7 required Flutter TTF filenames |
| `tokens::schema` | `rejects_an_unknown_field` | An unexpected key in a color token or a type style returns `Err` naming the key |
| `tokens::schema` | `rejects_unknown_and_cyclic_color_aliases` | Unknown `{nope}` and cycle `{a} -> {b} -> {a}` both return `Err` |
| `tokens::schema` | `rounds_flutter_weights_down_and_rejects_out_of_range` | `550 -> 500`, `650 -> 600`, `400 -> 400`, `700 -> 700`; `50` and `1000` return `Err` |
| `tokens::css` | `renders_css_tokens_classes_and_font_faces` | Output starts with the generated header, uses LF only, defines `--ground` in dark (`#121012`) and light (`#f6f3f1`), emits `--ink-logo: var(--ink)` and `--focus: var(--accent)`, emits `--signal: #f04f1c`, emits `.display-xl` with `font-variation-settings: "opsz" 96;`, omits `font-variation-settings` on `.body`, and points `@font-face` at `url("../assets/fonts/BricolageGrotesque-Variable.woff2")` |
| `tokens::dart` | `renders_dart_theme_extension_and_rounded_weights` | Output starts with the generated header, uses LF only, declares `class AxonThemeTokens extends ThemeExtension<AxonThemeTokens>`, resolves `inkLogo` and `focus` to exact `Color(0xFF...)` in both `dark` and `light`, encodes `shadowFloat` as `BoxShadow(color: Color(0x80000000), offset: Offset(0, 12), blurRadius: 32)` (dark) and `Color(0x1F1D1A1C)` (light), rounds `bodyStrong` to `FontWeight.w500` and `heading2`/`heading3` to `FontWeight.w600`, computes `displayXl` `height: 60 / 56` and `letterSpacing: -1.68`, sets `fontFamilyFallback` to `['Onest']` for display, `['Segoe UI']` for sans and `['SF Mono', 'Menlo', 'Consolas']` for mono styles, imports `package:material_ui/material_ui.dart`, and never mentions `opticalSize`, `FontVariation` or `package:flutter/material.dart` |
| `tokens::assets` | `syncs_woff2_and_svgs_while_preserving_other_web_public_files` | In a seeded tempdir containing `web/public/config.json` and `web/public/theme-init.js`: generate copies WOFF2 and SVGs, preserves `config.json` and `theme-init.js`, and removes a stale `web/public/axon-old.svg` and `assets/old.svg`; `--check` passes; editing any copied SVG or WOFF2 makes `--check` return `Ok(false)` |
| `tokens::assets` | `ttf_checksum_verification_catches_drift_and_tampering` | In a seeded tempdir: passes when `SHA256SUMS` matches the derived 7 TTFs; returns `Ok(false)` when (a) a TTF byte is flipped, (b) a required TTF is missing from `SHA256SUMS`, (c) an unused extra TTF is listed in `SHA256SUMS`, or (d) an untracked `.ttf` sits in `app/assets/fonts/` |
| `tokens::assets` | `app_icon_verification_checks_both_hashes_and_png_dimensions` | In a seeded tempdir: passes for a valid 1024×1024 PNG header and matching `axon-app-icon.svg.sha256` and `axon-app-icon.png.sha256`; returns `Ok(false)` when (a) `axon-app-icon.svg` changes, (b) `axon-app-icon.png` is missing, (c) the PNG is 512×512 with a matching hash, (d) the PNG magic bytes are invalid with a matching hash, or (e) a byte is appended to the PNG |
| `tokens::mod` | `end_to_end_generate_and_check_round_trip` | Full tempdir run: generate succeeds, `--check` succeeds, hand-editing `tokens.css` or `tokens.g.dart` makes `--check` return `Ok(false)` without modifying the file |

Wire `mod tokens;` in `backend/xtask/src/main.rs`.

- [ ] **Step 3: Run tests to verify they fail**

Run in `backend/`: `cargo test -p xtask tokens`.
Expected: FAIL.

- [ ] **Step 4: Implement `backend/xtask/src/tokens/{schema,css,dart,assets,mod}.rs` and wire `main.rs`**

Key rules for each submodule:
- **`schema.rs`**:
  - Strongly typed `serde::Deserialize` structs matching `docs/design/system/tokens.json`, every one with `deny_unknown_fields`, so a structural change fails instead of being ignored. The prose fields (`note`, `usage`, `sample`) are declared as optional strings.
  - Color value enum (`#[serde(untagged)]`): `Themed { dark: String, light: String }` or `Single(String)` (if wrapped in `{...}`, resolve alias recursively with cycle detection; otherwise hex color `#RRGGBB`).
  - Parse `px` (`"56px" -> 56.0`), `em` (`"-0.03em" -> -0.03`), and CSS box-shadow (`"0 12px 32px rgba(r,g,b,a)"` -> offset `(x, y)`, blur, ARGB with `alpha = (a * 255.0).round() as u8`).
  - Weight rounding: `(weight / 100) * 100`, requiring `100..=999`. Standard weight names: `100 => "Thin"`, `200 => "ExtraLight"`, `300 => "Light"`, `400 => "Regular"`, `500 => "Medium"`, `600 => "SemiBold"`, `700 => "Bold"`, `800 => "ExtraBold"`, `900 => "Black"`.
  - Required Flutter TTF list: `BTreeSet<String>` of `<FamilyNoSpaces>-<WeightName>.ttf` derived from every style in `type.groups`. `family` is a field of the group, not of the style: resolve `group.family` -> primary family name (the first quoted family in `type.families[key]`, matched against `type.fonts`).
- **`css.rs`**:
  - Emits 2-space indented LF CSS matching `docs/design/system/tokens.css` structure: generated header, `:root,\n[data-theme="dark"]`, `[data-theme="light"]`, `:root` (spacing, radius, layout, font families, `--text-*` shorthands), `.display-xl`..`.code` classes, and `@font-face` blocks with `src: url("../assets/fonts/<basename>") format("woff2");`.
- **`dart.rs`**:
  - Emits 2-space indented LF Dart formatted to match Dart 3.14 (`dart format 3.1.14`, 80-char line limit, single quotes, trailing commas where tall-style expects them).
  - `AxonThemeTokens extends ThemeExtension<AxonThemeTokens>` with `const AxonThemeTokens({required this.ground, ...})`, `static const AxonThemeTokens dark = ...`, `static const AxonThemeTokens light = ...`, `copyWith`, and `lerp`.
  - `abstract final class AxonSpacing`, `AxonRadius` (stripping `radius-` prefix: `xs`, `sm`, `md`, `lg`, `full`), `AxonLayout`, `AxonFonts`, `AxonTypography`.
  - Split each `type.families` list on commas and strip the quotes. The first name is `fontFamily`; the rest, without the CSS-only keywords listed in [Decisions](#decisions), are `fontFamilyFallback`.
- **`assets.rs`**:
  - Uses `emixcrypto::{HashAlgorithm, Sha256Hash}` to compute lowercase hex SHA-256.
  - `sync_woff2`: copies every font in `tokens.json` `type.fonts` from `docs/design/system/<file>` to `web/src/assets/fonts/<basename>`. In `--check`, verifies exact set of `.woff2` files and byte equality; in generate, writes and removes stale `.woff2`.
  - `sync_logos`: reads every `*.svg` in `docs/design/system/assets/Logos/`. Mirrors exact `*.svg` set into `assets/` (removing stale `*.svg` on generate; checking exact set on `--check`). Syncs every `axon-*.svg` into `web/public/` (removing only stale `axon-*.svg` on generate; leaving non-`axon-*.svg` files untouched).
  - `verify_flutter_ttfs`: parses `app/assets/fonts/SHA256SUMS` (`<64-hex>  <name>` per line, rejecting malformed/duplicate entries), compares the filename set against the derived required TTF set, checks on-disk `*.ttf` set matches exactly, and verifies every file's SHA-256. Runs in BOTH generate and `--check` modes (never rewrites `SHA256SUMS`).
  - `verify_app_icon`: hashes `docs/design/system/assets/Logos/axon-app-icon.svg`, compares with `app/assets/icon/axon-app-icon.svg.sha256` (`<64-hex>  axon-app-icon.svg`), does the same for `app/assets/icon/axon-app-icon.png` and `axon-app-icon.png.sha256`, and verifies `app/assets/icon/axon-app-icon.png` starts with the 8-byte PNG signature followed by an `IHDR` chunk with big-endian width `1024` and height `1024`. Runs in BOTH generate and `--check` modes (never rewrites either `.sha256` file).
- **`mod.rs`** & **`main.rs`**:
  - `tokens::run` checks all items and reports every failure clearly to stderr before returning `Ok(false)` (never stopping silently at the first one).
  - Update `USAGE` in `main.rs` to include `cargo xtask tokens [--check]`.

- [ ] **Step 5: Run unit tests, generate the real artifacts, and verify the Dart file**

```bash
(cd backend && cargo test -p xtask)
(cd backend && cargo xtask tokens)
(cd backend && cargo xtask tokens --check)
```

Then check `app/lib/ui/theme/tokens.g.dart` against Dart 3.14's formatter (using a local `APPDATA` under `!tmp/` if running inside the sandbox):

```powershell
$env:APPDATA = "D:\Work\rust\axon\!tmp\dart-appdata"
& "D:\flutter\bin\cache\dart-sdk\bin\dart.exe" format --output=none --set-exit-if-changed app/lib/ui/theme/tokens.g.dart
```

If `dart format` reports any formatting difference, adjust `dart.rs`'s whitespace/line-wrapping until `cargo xtask tokens` produces byte-identical output to `dart format` (and re-run `cargo test -p xtask` and `cargo xtask tokens --check`). Clean up `!tmp/dart-appdata`.

`dart format` only parses, so compile-check the file too. Create `!tmp/tokens_check/pubspec.yaml`:

```yaml
name: tokens_check
publish_to: none
environment:
  sdk: ^3.14.0
dependencies:
  flutter:
    sdk: flutter
  material_ui: ^1.14.0
```

Copy `app/lib/ui/theme/tokens.g.dart` to `!tmp/tokens_check/lib/tokens.g.dart`, then run in `!tmp/tokens_check/` (`flutter pub get` needs the network):

```powershell
& "D:\flutter\bin\flutter.bat" pub get
& "D:\flutter\bin\flutter.bat" analyze --no-pub
```

Expected: `No issues found!`. Fix every finding in `dart.rs`, never in the copy, then regenerate, copy and analyze again. Remove `!tmp/tokens_check/`.

- [ ] **Step 6: Lint and commit**

Run in `backend/`: `cargo fmt --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo deny check`.
Commit: `feat(xtask): add cargo xtask tokens for web and Flutter design artifacts` (staging `backend/xtask/`, `backend/Cargo.lock`, `web/src/styles/tokens.css`, `web/src/assets/fonts/`, `web/public/`, `app/lib/ui/theme/tokens.g.dart`). `backend/Cargo.lock` must be in this commit: `docker/server.Dockerfile` builds with `--locked` and fails on a stale one. Check with `cargo metadata --locked --offline --format-version 1 > /dev/null` in `backend/`.

---

### Task 4: CI `contract` job, docs, and C1 exit gate

**Files:**
- Modify: `.github/workflows/ci.yml`, `.github/pull_request_template.md`, `AGENTS.md`, `README.md`, `docs/contracts/03. Infrastructure and tooling.md`, `docs/contracts/04. Client shells.md`

**Interfaces:**
- Consumes: `web/.nvmrc`, `web/pnpm-lock.yaml`, `cargo xtask openapi --check`, `cargo xtask tokens --check`.

- [ ] **Step 1: Verify exact commit SHAs and inputs for `pnpm/action-setup` and `actions/setup-node`**

Before editing `.github/workflows/ci.yml`, query GitHub (`gh api repos/pnpm/action-setup/releases/latest` and `gh api repos/actions/setup-node/releases/latest`, plus their tag commit SHAs via `gh api repos/.../git/ref/tags/<tag>` and `pnpm/action-setup`'s `action.yml` to confirm the subdirectory input name, `package_json_file`) so both `uses:` lines carry verified 40-character commit SHAs and exact `# vX.Y.Z` comments.

- [ ] **Step 2: Update `.github/workflows/ci.yml` (`contract` job)**

In the `contract` job, right before `Check OpenAPI document`:
1. Add `pnpm/action-setup@<verified-sha> # v<version>` with `package_json_file: web/package.json` (verified in Step 1, so pnpm's version comes from `web/package.json` with no duplicate pin; `actionlint` also checks the input name).
2. Add `actions/setup-node@<verified-sha> # v<version>` with `node-version-file: web/.nvmrc`, `cache: pnpm`, `cache-dependency-path: web/pnpm-lock.yaml`.
3. Add `Install web packages` (`working-directory: web`, `run: pnpm install --frozen-lockfile`).
4. Keep `Check OpenAPI document` (`working-directory: backend`, `run: cargo xtask openapi --check` — never `--rust-only`).
5. Add `Check design tokens and shared assets` (`working-directory: backend`, `run: cargo xtask tokens --check`).

- [ ] **Step 3: Update the docs, the pull request template and contracts 03 and 04**

- `AGENTS.md`:
  - Commands: document `cargo xtask openapi [--check] [--rust-only]` and `cargo xtask tokens [--check]`.
  - Rules: add `web/src/api/schema.d.ts`, `web/src/styles/tokens.css`, `app/lib/ui/theme/tokens.g.dart` to the generated-files rule.
- `README.md`:
  - The `xtask` row: name the TypeScript types (`openapi`) and the design tokens (`tokens`).
  - Development checks: add `cargo xtask tokens --check`, and say that `cargo xtask openapi --check` needs Node and `./js.sh install`, or `--rust-only` on a machine without Node.
- `.github/pull_request_template.md`: the quality-gate line covers `cargo xtask openapi --check` and `cargo xtask tokens --check`.
- `docs/contracts/03. Infrastructure and tooling.md`, the `.gitattributes` entry of [Repository files](../contracts/03.%20Infrastructure%20and%20tooling.md#repository-files): add the two kinds of checksum file (`app/assets/fonts/SHA256SUMS`, `app/assets/icon/*.sha256`) to the LF list, and `binary` for `*.png`, `*.ttf` and `*.woff2`.
- `docs/contracts/04. Client shells.md`:
  - In [Shared artifacts](../contracts/04.%20Client%20shells.md#shared-artifacts): note the committed checksum path (`app/assets/fonts/SHA256SUMS`) and icon export paths (`app/assets/icon/axon-app-icon.png`, `axon-app-icon.svg.sha256` and `axon-app-icon.png.sha256`), and that the check also fails when the PNG differs from its recorded hash.
  - In [Toolchain and stack](../contracts/04.%20Client%20shells.md#toolchain-and-stack): TypeScript is the latest 5.x, pinned exactly, not the latest stable, while `openapi-typescript`'s peer range is `^5.x` (7.x crashes it).
  - In [Stack and configuration](../contracts/04.%20Client%20shells.md#stack-and-configuration): the app uses Material through the `material_ui` package, which `tokens.g.dart` imports, because Flutter deprecated `package:flutter/material.dart`.
  - In [C7](../contracts/04.%20Client%20shells.md#c7-ci-and-guides): note that C1 already wired the TypeScript step of `openapi` and `tokens` into the `contract` job, so C7 adds `bridge` to `contract` plus the `web` and `app` jobs, the dev-trust absence check, CodeQL JS/TS, and the agent guides.

- [ ] **Step 4: Run the C1 exit gate (tamper tests + full validation)**

Prove every `--check` fails on a hand edit and passes again after reverting:
1. Append a blank line to `backend/openapi.json` -> `cargo xtask openapi --check` exits `1`; revert.
2. Append a comment to `web/src/api/schema.d.ts` -> `cargo xtask openapi --check` exits `1`, while `cargo xtask openapi --check --rust-only` exits `0`; revert.
3. Append a comment to `web/src/styles/tokens.css` -> `cargo xtask tokens --check` exits `1`; revert.
4. Append a comment to `app/lib/ui/theme/tokens.g.dart` -> `cargo xtask tokens --check` exits `1`; revert.
5. Modify `assets/axon-mark.svg` -> `cargo xtask tokens --check` exits `1`; revert.
6. Modify `web/public/axon-mark.svg` -> `cargo xtask tokens --check` exits `1`; revert.
7. Modify `app/assets/icon/axon-app-icon.svg.sha256` -> `cargo xtask tokens --check` exits `1`; revert.
8. Modify `app/assets/fonts/SHA256SUMS` -> `cargo xtask tokens --check` exits `1`; revert.
9. Append a byte to `web/src/assets/fonts/Onest-Variable.woff2` -> `cargo xtask tokens --check` exits `1`; revert.
10. Append a byte to `app/assets/fonts/Onest-Regular.ttf` -> `cargo xtask tokens --check` exits `1`; revert.
11. Append a byte to `app/assets/icon/axon-app-icon.png` -> `cargo xtask tokens --check` exits `1`; revert.

Revert each with `git restore <file>` on that file alone, because this task's own edits are not committed yet.

Then run the final clean verification suite:

```bash
(cd backend && cargo fmt --check)
bash scripts/ci/clippy.sh
(cd backend && cargo deny check)
(cd backend && cargo check -p axon --no-default-features --features server && cargo check -p axon --no-default-features --features cli)
bash scripts/ci/testkit-free.sh
(cd backend && cargo test -p xtask)
(cd backend && cargo xtask openapi --check && cargo xtask tokens --check)
bash tests/scripts/run.sh test_ci.sh
bash tests/scripts/run.sh test_docs.sh
MSYS_NO_PATHCONV=1 docker run --rm -v "$(pwd -W):/repo:ro" -w /repo rhysd/actionlint:1.7.12 -color=false -ignore 'label "ubuntu-26.04" is unknown' .github/workflows/ci.yml .github/workflows/codeql.yml
MSYS_NO_PATHCONV=1 docker run --rm -v "$(pwd -W):/repo:ro" -w /repo lycheeverse/lychee:0.24.2 --offline --include-fragments --no-progress 'docs/*.md' 'docs/contracts/*.md'
```

Expected: every command exits `0`, `git status` shows only the planned changes, and `lychee` reports `0 Errors`.

- [ ] **Step 5: Commit**

Commit: `ci: check generated TypeScript types and design tokens in contract job` (staging `.github/workflows/ci.yml`, `.github/pull_request_template.md`, `AGENTS.md`, `README.md`, `docs/contracts/03. Infrastructure and tooling.md`, `docs/contracts/04. Client shells.md`). No `-deferred.md` or `-verification.md` is expected; the next phase is 04 C2 (or 04 C4 in parallel).

## Out of scope

- React, Vite, Tailwind, shadcn/ui, `web.Dockerfile` Node build, and the five `js check` scripts (`typecheck`, `lint`, `format:check`, `test`, `build`): 04 C2.
- `app/pubspec.yaml`, `flutter_launcher_icons`, `app/rust/` bridge, and `cargo xtask bridge [--check]`: 04 C5.
- The `web` and `app` CI jobs, CodeQL JavaScript/TypeScript, and `web/AGENTS.md` / `app/AGENTS.md`: 04 C7.
