# C5: Flutter Scaffold and Bridge Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Scaffold the five-platform Flutter client (`app/`) with its Rust bridge crate (`app/rust/`), `cargo xtask bridge [--check]`, `ENV`-isolated flavors and secure storage, OIDC PKCE (desktop loopback + mobile `flutter_web_auth_2`) and `api_key` sign-in, server URL switching, design-system theme and `en-US` l10n, status screens, and responsive shell (desktop sidebar, tablet rail, phone bottom navigation + More sheet), while verifying `aws-lc-sys` and `rustls-platform-verifier` on Android.

**Architecture:** Logic shared by the CLI and Flutter — canonical server URLs, the two-entry session codec (`primary` + `access` with hash binding and crash recovery), `FileLock` / `InProcessLock`, and sign-in with rollback — moves into `axon-client` so `app/rust/` (`axon_app_bridge`) stays a thin Dart-facing layer over `axon-client` and `axon-core` with zero business logic of its own. `flutter_rust_bridge` 2.13 generates Dart bindings (`app/lib/bridge/`) and `app/rust/src/frb_generated.rs` via Cargokit, checked by `cargo xtask bridge --check`. On Android, a fixed-package Kotlin JNI bootstrap initializes `rustls-platform-verifier` before any TLS call, and only the `development` flavor carries a `network_security_config` trusting user CAs. Flutter uses `material_ui` (never deprecated `package:flutter/material.dart`), Riverpod, `go_router`, `gen_l10n`, and C1's generated `AxonThemeTokens`, behind an injectable `AxonBridge` interface so every screen and redirect runs in widget tests with a fake bridge.

**Tech Stack:** Rust `1.100.1` (edition 2024, `rust-version = "1.98"`), `axon-client` (with `loopback`), `axon-core`, `flutter_rust_bridge` `2.13.0` (`flutter_rust_bridge_codegen` `2.13.0`, `cargo-expand` `1.0.131`), `rustls-platform-verifier` `0.7.1` (`rustls-platform-verifier-android` `0.2.0`), `jni` `0.22.4`, `aws-lc-rs` `1.18.1` / `aws-lc-sys` `0.45.0`; Flutter `3.50.1` / Dart `3.14.0`, `material_ui` `^1.14.0`, `flutter_riverpod` `^3.5.0`, `go_router` `^18.1.0`, `lucide_icons_flutter` `^4.0.5`, `flutter_secure_storage` `^11.1.1`, `flutter_web_auth_2` `^6.1.0`, `shared_preferences` `^2.5.5`, `url_launcher` `^6.3.2`, `path_provider` `^2.1.6`, `flutter_launcher_icons` `^0.14.4`, `flutter_lints` `^6.0.0`.

**Spec:** [Contract 04 C5](../contracts/04.%20Client%20shells.md#c5-flutter-scaffold-and-bridge), [Flutter (`app/`)](../contracts/04.%20Client%20shells.md#flutter-app), [Shared artifacts](../contracts/04.%20Client%20shells.md#shared-artifacts), and [Risks and checks at phase start](../contracts/04.%20Client%20shells.md#risks-and-checks-at-phase-start); [Contract 01 Engineering standards](../contracts/01.%20Vision%20and%20architecture.md#engineering-standards) and [Crate dependencies](../contracts/01.%20Vision%20and%20architecture.md#crate-dependencies); [Contract 02 `axon-client`](../contracts/02.%20Foundation.md#axon-client); [Contract 03 Zitadel bootstrap & `doctor`](../contracts/03.%20Infrastructure%20and%20tooling.md#zitadel-bootstrap); [Design system README](../design/system/README.md) plus `Sidebar`, `MobileApp`, `ThemeSwitcher`, `StatusBadge`, `Button`, and `Input` component READMEs.

## Carried-over work

Every open `docs/plans/*-deferred.md` and `*-verification*.md` was scanned on 2026-12-27:

- **Pulled in:** `docs/plans/2026-12-12-f2-configuration-and-http-deferred.md` — the mobile half of *"Build `aws-lc-sys` in the server image and for mobile targets"* has trigger `04 C5 (the Rust bridge)`. Task 4 builds and verifies `aws-lc-sys` for Android through Cargokit; Task 8 documents the tools that build needs in the README. `doctor` gets no new row: the Android toolchain is optional for everyone who does not build the app, and `flutter doctor` already reports it. The iOS half stays unverified until a Mac is available and is recorded in C5's `-verification-deferred.md`.
- **Not C5:**
  - `c2a-deferred` (*"Reach the development stack from a phone"*) and `c2a-verification-deferred` wait for the user or a real physical phone; C5's exit verifies Android on the Google APIs emulator via `10.0.2.2 axongw.local` (`app/tool/android-dev.{sh,ps1}`), not a physical phone.
  - `zitadel-v4-23-2-upgrade-deferred` waits for the next Zitadel image upgrade.
  - `f8-deferred` and `i8-deferred` wait for contract 05 or the first release.
  - `i4-verification-deferred` waits for a Linux host with non-1000 UID / macOS host.

## Checked before planning

Checked on 2026-12-27 at `f7298d0`, on Windows (`stage` branch), and rechecked against the plugin, Android and Flutter sources on 2026-12-28:

- **Local toolchain:** Flutter `3.50.1` (stable, Dart `3.14.0`) at `D:\flutter\bin`, Android SDK at `D:\Android\sdk` (`adb`, `emulator`, `sdkmanager`, NDKs `25.2`–`30.0`, platforms `android-24`–`android-37.2`), CMake, Ninja, OpenJDK 26, Rust `1.100.1` with the `x86_64-pc-windows-gnu` host; the `x86_64-pc-windows-msvc` target, which the Flutter Windows build needs, is installed only for the `stable` toolchain. Google APIs system images for API 29–33 and 35 are installed; one AVD exists (`Pixel_API_35`). Not yet installed: `flutter_rust_bridge_codegen` (`2.13.0`), `cargo-expand` (`1.0.131`) and Rust Android targets (`aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android`); Task 3 and Task 4 install them.
- **Existing `app/` files (from C1):** `app/lib/ui/theme/tokens.g.dart` (already imports `package:material_ui/material_ui.dart` and defines `AxonThemeTokens`, `AxonSpacing`, `AxonRadius`, `AxonLayout`, `AxonFonts`, `AxonTypography`), `app/assets/fonts/` (7 static TTFs + `SHA256SUMS`), and `app/assets/icon/` (`axon-app-icon.png` + `.svg.sha256` + `.png.sha256`). `.gitattributes` already sets `text eol=lf` on `app/lib/bridge/**` and `app/rust/src/frb_generated.rs`.
- **`doctor` Flutter pin check:** `doctor.sh` (`doctor_flutter_pin`, lines 381–432) and `doctor.ps1` compare `flutter --version --suppress-analytics` against the exact `environment.flutter` value in `app/pubspec.yaml`. Pinning `flutter: "3.50.1"` (exact string, no `^` or `>=`) makes `doctor` report `PASS`.
- **`backend/Cargo.lock` TLS & JNI versions:** already locks `rustls-platform-verifier = "0.7.1"`, `rustls-platform-verifier-android = "0.2.0"`, `jni = "0.22.4"`, `aws-lc-rs = "1.18.1"`, and `aws-lc-sys = "0.45.0"`. `backend/crates/http/src/tls.rs` already implements `RootSource::Platform` with `Verifier::new(provider)` on `target_os = "android"` and `Verifier::new_with_extra_roots` elsewhere.
- **`rustls-platform-verifier` 0.7 Android init:** companion Maven artifact `org.rustls:rustls-platform-verifier:0.2.0` is served from `https://github.com/rustls/rustls-platform-verifier/raw/maven-archive/android-release-support/maven/` (scoped to `includeGroup("org.rustls")`). With `jni` 0.22, Rust initializes the verifier via `rustls_platform_verifier::android::init_with_env(&mut env, &context)` called from Kotlin (`MainActivity` / `AxonApplication`) before the first TLS handshake; it then honors Android's `network_security_config.xml` (including `<certificates src="user" />` in the `development` flavor). The verifier's Kotlin classes are reached only through JNI, and Flutter's Gradle plugin turns R8 on for release builds, so the verifier's README requires `-keep, includedescriptorclasses class org.rustls.platformverifier.** { *; }`. Without the rule a release APK can lose the classes and fail every TLS call.
- **`axon_core::wire` and FRB mirroring:** `UserId`, `TeamId`, `GatewayTokenId`, `TeamInviteId` (`backend/crates/core/src/ids.rs`) and `Secret` (`backend/crates/core/src/wire/mod.rs`) have private tuple fields, and wire structs hold `time::OffsetDateTime`. `#[frb(mirror(...))]` works cleanly on all five public wire enums (`AuthMode`, `UserRole`, `UserStatus`, `TeamRole`, `ErrorCode`, including `#[serde(other)] Unknown`), while bridge DTO structs in `app/rust/src/api/types.rs` convert from `axon_core::wire::*` via exhaustive struct destructuring so adding or renaming any field in `axon_core::wire` causes a compile error in `app/rust/`.
- **Android single-slash RFC 8252 URIs:** `backend/xtask/src/zitadel.rs` already registers `axon-app` (native, PKCE, `devMode: true`, JWT access tokens, refresh tokens) with `io.github.asm2025.axon.dev:/auth/callback`, `http://127.0.0.1/auth/callback`, `io.github.asm2025.axon.dev:/auth/logout`, and `http://127.0.0.1/auth/logout`. A `scheme:/path` URI has a null host, and `IntentFilter` tests a path only after an authority matches: `android:host=""` declares an authority that a null host never matches, so a `host` + `pathPrefix` filter never fires. `android:sspPrefix` matches the text after `scheme:` and skips the authority: `android:scheme="${applicationId}"` with `android:sspPrefix="/auth/"` on `flutter_web_auth_2`'s `CallbackActivity` matches `:/auth/callback` and `:/auth/logout` without colliding with C6's `:/invite/<code>` on `MainActivity`, which needs `sspPrefix` too. `flutter_web_auth_2` 6.1 prefers Auth Tab, which returns the result without the filter, so only the Custom Tabs fallback shows a broken filter; Task 4 tests the filter itself.
- **End session without `id_token_hint`:** OIDC RP-Initiated Logout lets a provider accept `client_id` + `post_logout_redirect_uri` without `id_token_hint`, usually after a confirmation page. `axon-client` already builds that URL in `Session::sign_out_with_end_session`. That Zitadel and Keycloak do accept it is not confirmed yet: Task 0 tests both.
- **`flutter_secure_storage` on desktop:** `flutter_secure_storage_windows` 4.2.2 keeps every key of the app in one DPAPI-encrypted JSON file, `flutter_secure_storage.dat`, in the application support folder; values have no 2560-byte cap. Each operation reads the file again; each write rewrites the whole file, not atomically, under a lock that covers only its own process, and a load that cannot decrypt or parse the file **deletes it**. `flutter_secure_storage_linux` 3.0.3 likewise keeps all keys in one libsecret item that each write replaces. Desktop builds of every `ENV` share that folder and item. Without a lock across processes, two instances can overwrite each other's rotated refresh token, or read a half-written file and delete every session.
- **`shared_preferences` on Windows and Linux:** all keys live in one JSON file that each instance caches and rewrites whole, so prefixed keys alone do not isolate environments. `SharedPreferencesAsync` accepts `SharedPreferencesWindowsOptions(fileName: …)` and `SharedPreferencesLinuxOptions(fileName: …)`, so each `ENV` can have its own file.
- **`flutter_rust_bridge` callbacks:** a Dart callback declared `DartFnFuture<T>` panics in Rust when Dart throws (`expect("Dart throws exception but Rust side assume it is not failable")`); only `DartFnFuture<anyhow::Result<T>>` turns the exception into an error.
- **`flutter_rust_bridge_codegen` runs `cargo expand`** on the bridge crate, so it compiles the crate's dependencies and needs `cargo-expand`, which it installs by itself, unpinned, when missing. It also runs `dart format`, and only warns when that fails.
- **Cargokit builds by package name, on `stable`** (checked in `fzyzcjy/cargokit`, which `flutter_rust_bridge` 2.13 vendors):
  - It looks for `<package name>.dll`, `lib<package name>.so` and so on, with the name exactly as `Cargo.toml` writes it, and silently drops a file it does not find. Cargo writes `axon_app_bridge.*` for a package named `axon-app-bridge`, so a hyphen in the package name would leave the library out of the app.
  - It runs `rustup run <toolchain> cargo build`, where the toolchain can only be `stable`, `beta` or `nightly` and defaults to `stable`. `rustup run` overrides `rust-toolchain.toml`, so an unpatched Cargokit ignores the pin. On this machine `stable` is `1.100.1` too, which hides the problem.
- **`flutter_web_auth_2` on desktop:** 6.1 depends on `flutter_web_auth_2_desktop_webview`, which links WebKitGTK on Linux and WebView2 on Windows. Desktop sign-in uses the loopback receiver, so the app needs neither. The plugin's README documents a stub package that replaces it; tag `6.1.0` is commit `803e2a5fd6e9cea3f8e73f8b85be7d96dbded588`.
- **Desktop window title:** the Windows and Linux Flutter engines ignore `MaterialApp.title`, so the runner must set the title.
- **Web parity reference:** `web/src/i18n/locales/en-US.json`, `web/src/components/shell/{app-shell,sidebar,sidebar-frame,mobile-nav,status-layout}.tsx`, and `web/src/pages/{sign-in,pending,disabled,bootstrap-error}-page.tsx` define the copy (except text that is true only in a browser, such as `api_key_help`), breakpoints (`600 px`, `960 px`), sidebar pin/resize (`200`–`480 px`, default `248 px`), and brand SVG geometry (`AxonMark`, `AxonLockup`).
- **Task 0 phase-start results (2026-12-28):**
  - Zitadel `axon-app` with `dev_mode: false` accepted `http://127.0.0.1:<random>/auth/callback` for two random ports and `io.github.asm2025.axon.dev:/auth/callback` (each answered `302` to the login page, no `invalid_request`). After reverting and bootstrapping again, the same three requests still passed.
  - End session without `id_token_hint`: Zitadel accepted `client_id`, `post_logout_redirect_uri` and `state` for both registered post-logout URIs (`302` to `/ui/v2/login/logout` with `post_logout_redirect` preserving `state`); Keycloak `26.8.4` accepted both registered URIs without `id_token_hint` (`302` to the post-logout URI carrying `state`; no confirmation page appeared without a live browser session). No fallback is needed: the session keeps no ID token.

## Decisions made by this plan

- **Shared two-entry session store and locks live in `axon-client`.**
  - `axon-client` adds a `storage` module providing `canonical_server_url`, `canonical_url_string`, `server_key` (SHA-256 hex via `emixcrypto`), `ensure_private_dir`, `TwoEntryBackend` (async `get_secret`, `set_secret`, `delete_secret` with the backend's own error type), `RefreshLock` + `InProcessLock` + `FileLock` (`std::fs::File::lock` on `spawn_blocking`, mode `0700`/`0600` on Unix), and `TwoEntryStore<B, L>` implementing `TokenStore`.
  - Entry format is identical to C4 (`v: 1`, `k: "api_key"|"oidc"`, `i`, `t`, `a` SHA-256 hash of access token, `e` expiry; primary written first, access deleted first; missing/mismatched `a` recovers via refresh; differing issuers read as signed out). C4's cleanup after a failed write moves with it.
  - Key naming takes a `prefix` string (`<canonical_url>` for CLI; `<env>#<canonical_url>` for Flutter, enforcing Contract 04's `ENV` isolation).
  - `axon-cli`'s `KeyringStore` and `FileLock` become thin wrappers over `axon_client::storage`. The CLI prints the deepest error source, so every keyring message stays in the CLI: its backend adapter returns the CLI's own error type, and `KeyringStore` maps the shared `EntryError` to today's texts.
- **Sign-in with rollback lives in `axon-client`.** C4's `login.rs` checks a local key before saving it, and revokes a new refresh token that could not be saved. Both clients need that, so Task 1 moves it to `Session`, and the CLI and the bridge call it. What to do when `GET /api/v1/me` fails after sign-in stays with each client: the CLI signs out unless the failure is transient, and the app keeps the session and shows the disabled or retry screen.
- **Two locks on desktop.** The refresh lock is per `ENV` and server, and is held from the reload through the refresh to the save. A second, app-wide **storage lock** (`<support_dir>/secure-storage.lock`, the same file for every `ENV` and server) wraps each single Dart storage callback, because all of them share one file or item. `load`, `save` and `clear` run while the refresh lock is held, so the order is always refresh lock, then storage lock, and the storage lock is never held across two callbacks or a network call.
- **Desktop waits are cancelable.** A map entry owns the cancel sender for as long as the wait runs. Cancel removes the entry, the wait's `select!` sees the closed channel and drops the receiver, and the port closes. Sign-in waits at most 10 minutes, sign-out at most 2 minutes. Once the browser's callback has arrived, cancel does nothing and the sign-in completes.
- **Sign-out always works locally, and the logout redirect is checked.**
  - Desktop sign-out binds the logout receiver first. When the port cannot bind, it runs plain `Session::sign_out()` and returns no end-session URL, so the user is still signed out.
  - The pending entry keeps the `EndSession`. `wait_desktop_logout` and `complete_mobile_logout` check the returned `state` with `EndSession::verify_state`; a missing or wrong `state` gives kind `SignIn`. The local session is already cleared by then, so the app only treats the browser logout as unconfirmed and stays signed out.
- **The vendored Cargokit is patched to use the pinned Rust release.** It reads `channel` from `app/rust/rust-toolchain.toml` in place of the `stable` default, and its list of installed toolchains accepts version-numbered names. The patch is small, carries a comment that says what differs from upstream, and has tests in Cargokit's own `build_tool/test/`.
- **A session that ends in use goes back to sign-in.** Every bridge call the app makes while signed in passes its error through the auth controller, so an ended session, a disabled account and a pending account are handled in one place.
- **Local development builds only.** No `qa` or `production` app is built in C5. Task 4 checks their merged manifests, and proves R8 and TLS with a `development` **release** build, which can also reach the dev stack. `app/tool/check-android-release.sh` is ready for the `app` CI job to run on qa and production APKs later.
- **Full app API surface in `app/rust/src/api/` during C5.**
  - `app/rust/` exposes session lifecycle, auth discovery, desktop loopback PKCE (`start`/`wait`/`cancel`), mobile PKCE (`start`/`complete`), `api_key` sign-in (`axon-client`'s checked sign-in), sign-out (`sign_out` + optional desktop loopback logout wait and cancel, or `complete_mobile_logout`), and every `/api/v1` method Flutter uses in C5 and C6 (`me`, `delete_me`, `tokens`, `create_token`, `revoke_token`, `teams`, `create_team`, `team`, `rename_team`, `delete_team`, `invites`, `create_invite`, `revoke_invite`, `inspect_invite`, `redeem_invite`, `set_member_role`, `remove_member`, `users`, `user`, `update_user`, `delete_user`, `ownerless_teams`, `make_team_owner`, `remove_team_owner`, `delete_ownerless_team`; no `audit`).
  - Shipping the complete bridge surface in C5 validates all wire mirrors and keeps C6 purely Dart UI.
  - Task 3 also proves `StreamSink` with a throwaway function, so chat streaming in Contract 05 has no surprises; the function is not committed.
- **Android JNI init uses a fixed Kotlin package `io.github.asm2025.axon`.**
  - Gradle `namespace` stays `"io.github.asm2025.axon"` across all three flavors (`development`, `qa`, `production`), while `applicationId` varies (`.dev`, `.qa`, base). The Kotlin `AxonTlsInit` object in `package io.github.asm2025.axon` therefore maps to one stable JNI symbol `Java_io_github_asm2025_axon_AxonTlsInit_nativeInit` in every flavor.
  - `AxonApplication.onCreate` loads the Rust bridge library and calls `AxonTlsInit.init(applicationContext)` once; Rust guards initialization with `OnceLock` so repeated calls are harmless.
- **`cargo xtask bridge [--check]` runs hermetically without mutating committed files on `--check`.**
  - Checks that `flutter_rust_bridge_codegen --version` is `2.13.0` and `cargo expand --version` is `1.0.131`, and fails with the exact `cargo install <name> --version <version> --locked` command when either is missing or different. The second check stops the codegen from installing an unpinned `cargo-expand`.
  - For `--check`, mirrors the inputs into the git-ignored `backend/target/bridge-check/src/`, which keeps the repository's relative layout, so the path dependencies resolve: `app/{flutter_rust_bridge.yaml,pubspec.yaml,pubspec.lock}`, `app/rust/` and `backend/`, without any `target/`, `backend/config/local.toml` or `.env*` file. The mirror is a fixed folder: it writes only files whose content changed and deletes files that are gone, because Cargo identifies a path dependency by its absolute path and its file times. With `CARGO_TARGET_DIR` set to `backend/target/bridge-check/target`, repeated runs then recompile only what changed and leave no stale artifacts of earlier paths. An exclusive lock file in `backend/target/bridge-check/` serializes two runs. The check empties the copy's `app/lib/bridge/`, runs the codegen there, normalizes `\r\n` to `\n`, compares every file with the committed `app/lib/bridge/` and `app/rust/src/frb_generated.rs`, and reports stale, missing and extra files. The folder is outside `app/`, so `flutter analyze` never reads the copy.
  - `app/lib/bridge/` holds generated files only. The hand-written `AxonBridge` interface and its implementation live in `app/lib/services/`.
  - Unit tests in `backend/xtask/src/bridge.rs` inject a fake codegen closure so `cargo test --workspace` never requires `flutter_rust_bridge_codegen`.
- **Brand marks are pure `CustomPainter` widgets (`AxonMark`, `AxonLockup`).**
  - Exact SVG paths from `docs/design/system/assets/Logos/axon-mark.svg` and `axon-lockup.svg` painted with `tokens.inkLogo` and `tokens.signal` (`#F04F1C`), avoiding runtime SVG parsing dependencies while staying crisp at every DPI and switching themes live.
- **Injectable `AxonBridge` interface in Dart.**
  - All Dart code talks to an abstract `AxonBridge` interface (`RustAxonBridge` in production, `FakeAxonBridge` in widget tests). `flutter test` runs cleanly on every machine without building native Rust libraries.
- **C5 shell placeholders for C6 screens.**
  - C5 mounts clean design-system placeholder views at `/`, `/profile`, `/tokens`, `/teams`, and `/admin/users` (plus a 404 view) so every navigation item, guard, and responsive layout is verified in C5; C6 replaces them with full data-driven screens and invite deep links.

## Global Constraints

- US English in everything (UI copy, identifiers, comments, commit messages). Sentence case for UI labels, titles, and buttons; uppercase only in `eyebrow`. Zero emoji anywhere.
- Conventional Commits on local `stage`; create no work branch; never merge to `main` or push without explicit user confirmation.
- Generated files are never edited by hand: `app/lib/ui/theme/tokens.g.dart`, `app/lib/bridge/**`, `app/rust/src/frb_generated.rs`, `app/lib/l10n/generated/**`, `backend/openapi.json`, `backend/.sqlx/`.
- `app/rust/` carries its own `rust-toolchain.toml` (matching `backend/rust-toolchain.toml`), `clippy.toml` (disallowing `reqwest` constructors/methods), `deny.toml` (banning `ring` and `reqwest` `blocking`/`cookies`), and `.cargo/config.toml` (`SQLX_OFFLINE=true`, `RUST_TEST_THREADS=8`, as in `backend/`). `unsafe_code = "deny"`; only `frb_generated.rs` (`#[allow(unsafe_code, clippy::all, clippy::pedantic)]`) and `android_tls.rs` (scoped `#[expect(unsafe_code, reason = "…")]`) may use `unsafe`. No `unwrap`, `expect`, or `panic!` outside tests; no blocking calls on tokio runtime threads. `anyhow` appears only in the Dart callback signatures, where `flutter_rust_bridge` requires it; everything else uses `thiserror`.
- Flutter uses `package:material_ui/material_ui.dart` everywhere (never `package:flutter/material.dart`).
- Every secure-storage key, shared-preferences key, shared-preferences file on Windows and Linux, and refresh lock file name includes `ENV` so `development`, `qa`, and `production` builds never share state. The storage lock is the one deliberate exception: it guards a file that all environments share.
- Dart code reaches `flutter_secure_storage` only through the bridge's callbacks, so nothing bypasses the storage lock.
- Dev trust (`network_security_config.xml` trusting user CAs) lives ONLY under `app/android/app/src/development/` — never in `main/`, `qa/`, or `production/`.
- Both themes meet WCAG AA for text and focus rings; minimum `44 px` touch targets on touch/mobile; `34 px` / `28 px` buttons on desktop; reduced motion (`MediaQuery.disableAnimations`) respected; layouts work cleanly from `360 px` wide.
- Commands that need network (`cargo install`, `rustup target add`, `flutter pub get`, first Gradle Maven fetch) run outside the sandbox when the harness has one (in Claude Code, `dangerouslyDisableSandbox: true`); all other build, lint, and test commands run sandboxed first. Pass `--suppress-analytics` to `flutter` commands.
- Never stop, restart, or remove running `axon-*` containers or volumes.
- Do not build a `qa` or `production` app in this plan.

## Review Focus

| Condition | Expected result | Test |
| --- | --- | --- |
| Two desktop Flutter instances share the same `ENV` secure storage and lock file while an access token expires simultaneously | `FileLock` serializes refresh, the second session reloads the rotated tokens and skips refreshing, and `TestIssuer` sees exactly `1` refresh with `0` reuse attempts | Task 2, `two_sessions_sharing_store_and_file_lock_refresh_once` |
| A newer server adds a field to `axon_core::wire` or returns an unrecognized enum value (`AuthMode`, `UserRole`, `UserStatus`, `TeamRole`, `ErrorCode`) | Adding a field to a wire struct fails compilation of `app/rust/` (exhaustive destructuring); an unknown enum value decodes as `Unknown` and crosses the bridge without crashing | Task 2, `wire_enums_unknown_variants_round_trip_through_bridge` (plus compile-time exhaustive `From<wire::*>` conversions) |
| User enters an `http://` non-loopback server URL, a URL with credentials/query/fragment, or an unreachable server in "Change server" | Rejected by `axon-client`'s URL rule or failed `/api/v1/auth/config` probe; previous server URL and active session remain untouched and inline error displays | Task 6, `change_server_rejects_insecure_or_unreachable_url_without_clearing_session` and `change_server_clears_session_and_saves_only_after_discovery` |
| User enters a wrong local key in `api_key` mode, or `GET /api/v1/me` returns `403 account_disabled` vs transient `503 service_unavailable` | Wrong key shows `errors.wrongApiKey` without saving; `403 account_disabled` routes to `/disabled`; `503` shows retryable error view without signing out or claiming disabled | Task 6, `api_key_wrong_key_shows_wrong_key_message`, `disabled_account_403_routes_to_disabled_screen`, `transient_503_shows_retryable_error_without_signing_out` |
| Desktop instances of two environments, or two servers, write to secure storage at the same time | The storage lock serializes every callback; no entry is lost and no reader sees a half-written file | Task 2, `storage_lock_serializes_callbacks_across_env_and_server` and `storage_lock_excludes_a_second_process` |
| `qa` or `production` Android build inherits `development`'s `network_security_config.xml` | The merged `qa` and `production` release manifests carry no `networkSecurityConfig`, and the file exists only under `src/development/` | Task 4, Step 5, merged-manifest check and `app/tool/check-android-release.sh` |
| A release Android build goes through R8 | `org.rustls.platformverifier` classes stay in the APK and TLS works | Task 4, Step 5, `check-android-release.sh`; Task 8, Step 5, release build on the emulator |
| Dart's secure storage throws (locked keyring, denied Keychain) | The call returns `ApiError` of kind `Storage`; the bridge does not panic and no secret reaches the message | Task 2, `failing_storage_callback_returns_storage_error` |
| Desktop user cancels while the app waits for the browser on OIDC sign-in or end-session logout, or mobile user dismisses Custom Tab / ASWebAuthenticationSession | Cancellation returns cleanly to `/sign-in` without hanging loopback listener or leaking error; logout cancellation still leaves local session cleared | Task 2, `cancel_during_wait_closes_loopback_listener` and `cancel_during_logout_wait_closes_loopback_listener`; Task 6, `canceled_oidc_sign_in_returns_to_sign_in_cleanly`, `sign_out_clears_local_session_even_if_browser_logout_canceled` |
| The refresh is refused, or the account is disabled, at boot or while the user is in the shell | An ended session goes to `/sign-in` with the session-ended message; `account_disabled` goes to `/disabled`; nothing keeps retrying | Task 6, `boot_with_refused_refresh_routes_to_sign_in`, `session_that_ends_in_the_shell_routes_to_sign_in`, `account_disabled_during_use_routes_to_disabled_screen` |
| The logout redirect carries a wrong `state`, or the logout port cannot bind | The wrong `state` is refused; the local session is cleared and the refresh token revoked in both cases | Task 2, `logout_redirect_with_wrong_or_missing_state_is_refused` and `sign_out_without_a_logout_port_still_signs_out` |
| Non-admin navigates to `/admin/users`, or phone (`360 px`), tablet (`768 px`), and desktop (`1280 px`) render the shell | Non-admin redirects to `/`; phone shows top bar + 4-tab bottom bar + `More` sheet with ≥ 44 px targets and `ThemeSwitcher`; tablet shows `64 px` rail with tooltips; desktop supports pin/unpin and `200`–`480 px` resize with double-click reset to `248 px` | Task 7, `non_admin_redirects_from_admin_users`, `desktop_sidebar_pins_unpins_and_resizes`, `tablet_shows_64px_rail_with_tooltips`, `phone_shows_bottom_nav_and_more_sheet_with_44px_targets` |

## File Structure

| File | Responsibility |
| --- | --- |
| `backend/crates/client/Cargo.toml`, `src/{lib,error,session}.rs`, `src/storage/{mod,codec,lock}.rs` | Shared server URL helpers, two-entry session codec (`TwoEntryStore`), `RefreshLock`, `FileLock`, `InProcessLock`; checked sign-in with rollback on `Session` |
| `backend/crates/cli/src/{config.rs,commands/login.rs,store/{mod,lock,keyring,file}.rs}` | Delegate the keyring store, `FileLock` and sign-in rollback to `axon-client`; keep every CLI message |
| `app/rust/{Cargo.toml,Cargo.lock,rust-toolchain.toml,clippy.toml,deny.toml,.cargo/config.toml}` | Standalone bridge Cargo workspace, pinned toolchain, lints, supply-chain rules, offline SQLx |
| `app/rust/src/{lib,error,store,pending,android_tls,testkit}.rs`, `app/rust/src/api/{mod,types}.rs`, `app/rust/src/frb_generated.rs` | `axon_app_bridge` FRB API, wire enum mirrors, exhaustive DTO conversions, Dart callback `TokenStore` with the storage lock, cancelable desktop waits, Android TLS JNI init, test-only constructor (feature `testkit`), generated FRB Rust glue |
| `app/rust/tests/bridge.rs` | In-process `axon-api` + `TestIssuer` bridge integration tests (PKCE, `api_key`, sign-out, two-session concurrent `FileLock` refresh) |
| `backend/xtask/src/{main.rs,bridge.rs}` | `cargo xtask bridge [--check]` pinned codegen runner, LF normalization, staleness verifier, unit tests |
| `app/{pubspec.yaml,pubspec.lock,analysis_options.yaml,l10n.yaml,flutter_rust_bridge.yaml}` | Flutter project manifest (exact `flutter: "3.50.1"`), analyzer config, l10n config, FRB config |
| `app/config/{development,qa,production}.json` | Per-environment `--dart-define-from-file` defaults (`API_BASE_URL`, `ENV`) |
| `app/{android,ios,macos,windows,linux}/...` | Five-platform Flutter runners, flavors (`io.github.asm2025.axon{.dev,.qa,}`), Android `AxonTlsInit.kt`, `proguard-rules.pro` + `development`-only `network_security_config.xml`, iOS schemes and build configurations, macOS entitlements, window-title channel in the desktop runners, generated launcher icons |
| `app/rust_builder/**` | Vendored Cargokit plugin package (a `path:` dependency of `app/pubspec.yaml`) that builds `app/rust/` per target |
| `app/tool/android-dev.{sh,ps1}`, `app/tool/check-android-release.sh` | Twin helper scripts to configure a Google APIs emulator with `10.0.2.2 axongw.local` and the dev CA; check of a built APK for dev trust and the TLS verifier classes |
| `tests/scripts/test_bash32.sh` | The Bash 3.2 guard also scans `app/tool/` |
| `app/lib/l10n/app_en.arb` | `en-US` source translations matching web copy + server URL strings |
| `app/lib/config/app_config.dart`, `app/lib/bridge/**`, `app/lib/services/{axon_bridge,rust_axon_bridge,preferences,window_title}.dart` | Runtime `ENV` / default URL / scheme config; generated FRB bindings only; abstract `AxonBridge` + `RustAxonBridge`, per-`ENV` preferences, desktop window title |
| `app/lib/ui/theme/{axon_theme.dart,theme_controller.dart}`, `app/lib/ui/widgets/{axon_logo,axon_button,axon_input,status_badge,theme_switcher,problem_alert}.dart` | `material_ui` `ThemeData` over `AxonThemeTokens`, persisted `ThemeMode`, design-system UI primitives |
| `app/lib/auth/{auth_state,auth_controller}.dart`, `app/lib/router/app_router.dart` | Riverpod auth state machine, server URL probe/switch, OIDC desktop/mobile + `api_key` sign-in, `go_router` auth/role guards |
| `app/lib/ui/shell/{nav_items,sidebar_controller,user_menu,sidebar,rail,mobile_nav,app_shell}.dart` | Responsive desktop sidebar (pin/resize), tablet 64 px rail, phone top bar + bottom nav + More sheet |
| `app/lib/ui/screens/{status_layout,bootstrap_screens,sign_in_screen,pending_screen,disabled_screen,placeholders}.dart`, `app/lib/main.dart` | Status screens, C5 shell placeholders, app entrypoint |
| `app/test/**`, `app/integration_test/smoke_test.dart` | Widget tests with `FakeAxonBridge` covering theme, auth, redirects, status screens, responsive shell, accessibility guidelines and screenshot capture; opt-in smoke flow |
| `docs/plans/2026-12-12-f2-configuration-and-http-deferred.md`, `docs/plans/2026-12-27-c5-flutter-scaffold-and-bridge-verification{,-deferred}.md`, `docs/contracts/{01,02,04}*.md`, `THIRD_PARTY_NOTICES.md`, `README.md`, `AGENTS.md` | Resolved deferred file (renamed to `-deferred-done.md`), contracts, third-party notices, Flutter dev docs, agent guide, human checklists |

---

### Task 0: Phase-start checks that can change the design

The controller runs this task itself, before Task 1, against the running dev stack. It commits nothing except the results, which it writes into "Checked before planning" of this plan. Task 8 copies them into Contract 04. Do not print any credential or token.

- [ ] **Step 1: Zitadel loopback ports outside development mode**
  - Locally change `dev_mode` of `app_app_spec()` in `backend/xtask/src/zitadel.rs` to `false` and run `cargo xtask zitadel-bootstrap`, which updates the existing `axon-app`.
  - Request the authorization endpoint with `redirect_uri=http://127.0.0.1:<port>/auth/callback` for two random ports, and with `io.github.asm2025.axon.dev:/auth/callback`, each with a valid PKCE challenge.
  - Expected: a redirect to the login page, not an `invalid_request` error, for all three.
  - Revert the edit, run `cargo xtask zitadel-bootstrap` again, and confirm with `git status` that the file is unchanged and that the same three requests still pass.
  - If a random port is refused: stop and ask the user. The contract's fallback, a fixed port range with each port registered, changes `LoopbackReceiver::bind` and the xtask.
- [ ] **Step 2: End session without `id_token_hint`**
  - Zitadel: open the end-session URL (`client_id`, `post_logout_redirect_uri`, `state`) in a browser with a live login session, once for each registered post-logout URI. Record whether a confirmation page appears and whether the browser is sent back with `state`.
  - Keycloak: start a throwaway container (`docker run --rm --name c5-keycloak-probe -p 127.0.0.1:18080:8080 quay.io/keycloak/keycloak:<current> start-dev`, with a random admin password passed through the environment), create a public client with the same URIs, repeat the check, and stop the container.
  - If either refuses: keep the ID token in memory for the life of the app and send it as `id_token_hint`, as the contract says. Add that to Task 1 (`TokenSet` and `Session`) and Task 2 before starting them, and tell the user.
- [ ] **Step 3: Record the results and commit**
  ```bash
  git add docs/plans/2026-12-27-c5-flutter-scaffold-and-bridge.md
  git commit -m "docs: record the C5 phase-start checks"
  ```

---

### Task 1: Shared session store, refresh locks and sign-in rollback in `axon-client`

**Files:**
- Modify: `backend/crates/client/Cargo.toml`, `backend/crates/client/src/lib.rs`, `backend/crates/client/src/error.rs`, `backend/crates/client/src/session.rs`
- Create: `backend/crates/client/src/storage/mod.rs`, `backend/crates/client/src/storage/codec.rs`, `backend/crates/client/src/storage/lock.rs`
- Modify: `backend/crates/cli/src/config.rs`, `backend/crates/cli/src/commands/login.rs`, `backend/crates/cli/src/store/mod.rs`, `backend/crates/cli/src/store/lock.rs`, `backend/crates/cli/src/store/keyring.rs`

**Interfaces:**
- Consumes: `axon_client::{check_url, ClientError, MemoryStore, OidcClient, Session, StoreError, StoredSession, TokenSet, TokenStore, Url}`, `emixcrypto::Sha256Hash` (workspace dep), `secrecy::SecretString`, `serde`/`serde_json`, `time::OffsetDateTime`.
- Produces, in `axon_client::storage`:

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ServerUrlError { Invalid, Insecure }

pub fn canonical_server_url(raw: &str) -> Result<Url, ServerUrlError>;
pub fn canonical_url_string(url: &Url) -> String;
pub fn server_key(url: &Url) -> String; // the CLI's function, moved as it is
pub fn ensure_private_dir(path: &Path) -> io::Result<()>;

/// Why a stored entry cannot be read or written. It holds no secret.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EntryError {
    Decode { line: usize, column: usize },
    Version(u64),
    Kind,
    Incomplete,
    Encode,
    Hash,
    Expiry,
}

pub trait TwoEntryBackend: Send + Sync + 'static {
    /// Becomes the source of the `StoreError`, unchanged.
    type Error: std::error::Error + Send + Sync + 'static;
    fn get_secret(&self, key: &str) -> impl Future<Output = Result<Option<Vec<u8>>, Self::Error>> + Send;
    fn set_secret(&self, key: &str, value: &[u8]) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn delete_secret(&self, key: &str) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

pub trait RefreshLock: Send + Sync + 'static {
    type Guard: Send;
    fn lock(&self) -> impl Future<Output = Result<Self::Guard, StoreError>> + Send;
}

#[derive(Clone, Debug)]
pub struct FileLock { /* path: PathBuf */ } // new(PathBuf), Guard = FileLockGuard
#[derive(Clone, Debug, Default)]
pub struct InProcessLock { /* Arc<tokio::sync::Mutex<()>> */ } // Guard = OwnedMutexGuard<()>

#[derive(Clone)] // when B and L are Clone; Debug prints no field
pub struct TwoEntryStore<B, L> { /* ... */ }
impl<B: TwoEntryBackend, L: RefreshLock> TwoEntryStore<B, L> {
    /// Keys are `<key_prefix>#primary` and `<key_prefix>#access`.
    pub fn new(backend: B, key_prefix: &str, lock: L) -> Self;
    pub fn primary_key(&self) -> &str;
    pub fn access_key(&self) -> &str;
}
impl<B: TwoEntryBackend, L: RefreshLock> TokenStore for TwoEntryStore<B, L> { type Lock = L::Guard; /* ... */ }
```

- Produces, on the existing types:

```rust
impl<S: TokenStore> Session<S> {
    /// Checks `key` with `GET /api/v1/me` on a scratch session that shares this one's client, kind
    /// and clock, then saves it. A refused key changes nothing. When the save fails and the store
    /// holds the new key, the key is removed again.
    pub async fn sign_in_with_checked_api_key(&self, key: SecretString) -> Result<Me, ClientError>;

    /// Saves `tokens`. When the save fails, the new refresh token is revoked: by signing out when
    /// the store holds it, otherwise directly at `oidc`. When `tokens` has no refresh token and the
    /// store then loads as empty, it signs out too, which removes a half-written entry.
    pub async fn sign_in_with_tokens_or_revoke(&self, oidc: &OidcClient, tokens: TokenSet) -> Result<(), ClientError>;
}
impl ClientError {
    /// A network failure, a 429 or a 5xx, also inside `RefreshFailed`: the session may still be good.
    pub fn is_transient(&self) -> bool; // the CLI's `keep_session_on_me_error`, moved
}
```

- [ ] **Step 1: Write failing unit tests in `backend/crates/client/src/`**
  - In `storage/`:
    - `canonical_server_url_trims_trailing_slash_and_rejects_insecure` (`not a url` gives `Invalid`; `http://example.com`, credentials, a query and a fragment give `Insecure`)
    - `two_entry_store_round_trips_oidc_and_api_key_with_env_prefix` (keys are `development#https://axongw.local:44410#primary` and `…#access`)
    - `two_entry_store_reads_entries_written_by_the_cli_format` (fixed JSON literals of C4's entries)
    - `two_entry_store_recovers_when_access_entry_missing_or_hash_mismatched`
    - `two_entry_store_reads_signed_out_when_issuers_differ`
    - `two_entry_store_writes_primary_first_and_clears_access_first`
    - `failed_access_write_removes_the_old_access_entry` and `failed_access_delete_removes_a_new_api_key`
    - `backend_error_is_the_store_error_source` (downcast `StoreError::source()` to the backend's own error type)
    - `file_lock_is_exclusive_across_handles` and `in_process_lock_is_exclusive`
  - In `session.rs`, with `wiremock` and a store whose `save` fails on demand:
    - `checked_api_key_is_not_saved_when_the_server_refuses_it`
    - `checked_api_key_is_removed_when_the_save_fails_after_writing_it`
    - `failed_token_save_revokes_the_new_refresh_token` (the revocation endpoint gets exactly one request, with the new token, both when the store holds the token and when it does not)
    - `failed_token_save_without_a_refresh_token_clears_a_half_written_store` (and leaves an earlier session that still loads)
    - `is_transient_covers_network_429_5xx_and_refresh_failed`

- [ ] **Step 2: Run tests to verify they fail**
  Run (in `backend/`): `cargo test -p axon-client --lib storage`
  Expected: compile error (`storage` module does not exist).

- [ ] **Step 3: Implement the shared code and make `axon-cli` use it**
  - `backend/crates/client/Cargo.toml`: add `emixcrypto.workspace = true`, add `rt` to the `tokio` features (`FileLock` needs `spawn_blocking` without the `loopback` feature), and add `tempfile.workspace = true` to the dev-dependencies.
  - Move the codec, its failed-write cleanup, `ensure_private_dir`, `FileLock` and `InProcessLock` into `storage/`. `write_private_atomic` stays in the CLI's `config.rs` and calls the shared `ensure_private_dir`.
  - Keep every CLI message as it is:
    - `config.rs` keeps `canonical_server_url` as a wrapper that maps `ServerUrlError::Invalid` and `Insecure` to today's two usage texts, and re-exports `canonical_url_string` and `server_key`.
    - `SecretBackend`, `BackendError` and `StoreCause` stay in `keyring.rs`. An adapter implements `TwoEntryBackend` over `Arc<dyn SecretBackend>` with `spawn_blocking` and `type Error = StoreCause`.
    - `KeyringStore` wraps `TwoEntryStore<adapter, FileLock>`, stays `Clone`, and maps a `StoreError` whose source downcasts to `EntryError` to the matching `StoreCause`.
  - `login.rs`: call `sign_in_with_checked_api_key` and `sign_in_with_tokens_or_revoke`, and use `ClientError::is_transient` in place of `keep_session_on_me_error`. A 401 with `unauthenticated` from the first still becomes `CliError::ApiKeyRejected`.

- [ ] **Step 4: Pin the CLI messages**
  - Extend the tests in `keyring.rs` with `every_store_cause_keeps_its_message`: a store failure of each backend and entry variant ends in exactly today's text, read through the deepest `source()`. The `error_store` snapshot builds its own error, so it does not cover this.

- [ ] **Step 5: Run tests to verify `axon-client` and `axon-cli` pass**
  Run (from the repository root; the CLI's integration tests in `crates/cli/tests/cli` need the database): `./db.sh test -p axon-client -p axon-cli`
  Run (in `backend/`):
  - `cargo clippy -p axon-client -p axon-cli --all-targets --all-features -- -D warnings`
  - `cargo check -p axon-client --no-default-features` (proves that `storage` builds without `loopback`)
  - `cargo deny check`
  Expected: all tests pass with zero warnings, and no file under `crates/cli/tests/snapshots/` changes.

- [ ] **Step 6: Commit**
  ```bash
  git add backend/Cargo.lock backend/crates/client/ backend/crates/cli/
  git commit -m "refactor(client): share session store, file lock and sign-in rollback with Flutter"
  ```

---
### Task 2: `axon_app_bridge` Rust crate (`app/rust/`), wire mirrors, and bridge integration tests

**Files:**
- Create: `app/rust/Cargo.toml`, `app/rust/Cargo.lock`, `app/rust/rust-toolchain.toml`, `app/rust/clippy.toml`, `app/rust/deny.toml`, `app/rust/.cargo/config.toml`
- Create: `app/rust/src/lib.rs`, `app/rust/src/error.rs`, `app/rust/src/store.rs`, `app/rust/src/pending.rs`, `app/rust/src/testkit.rs`, `app/rust/src/android_tls.rs`, `app/rust/src/api/mod.rs`, `app/rust/src/api/types.rs`
- Create: `app/rust/tests/bridge.rs`

**Interfaces:**
- Consumes: `axon_client::{AxonClient, ClientError, ClientKind, EndSession, HttpOptions, LoopbackReceiver, OidcClient, PkcePending, Revocation, RootSource, Session, SignOutOutcome, Url, storage::{FileLock, InProcessLock, TwoEntryBackend, TwoEntryStore, canonical_server_url, canonical_url_string, server_key}}`, `Session::{sign_in_with_checked_api_key, sign_in_with_tokens_or_revoke}`, `axon_core::wire::*`, `flutter_rust_bridge` `2.13`.
- Produces, in `app/rust/src/api/`:
  - Mirrored enums (using `#[frb(mirror(...))]` on `axon_core::wire`): `AuthMode`, `UserRole`, `UserStatus`, `TeamRole`, `ErrorCode` (all carrying `Unknown`).
  - Bridge error type `ApiError { pub kind: ApiErrorKind, pub code: Option<ErrorCode>, pub title: String, pub detail: Option<String>, pub request_id: Option<String>, pub status: Option<u16>, pub retry_after_secs: Option<u64>, pub teams: Option<Vec<String>> }`. `title` and `detail` hold server text or fixed text, never a secret.
  - `enum ApiErrorKind`, mapped from `ClientError`:
    - `Problem`: `Api`.
    - `UnexpectedStatus`: `UnexpectedStatus`.
    - `Network`: `Http`, `Build`.
    - `InvalidUrl`: `InsecureUrl`, `ServerUrlError`.
    - `NotSignedIn`: `NotSignedIn`.
    - `Storage`: `Store`.
    - `Canceled`: a canceled desktop wait, and `wait_*` on an id that is no longer pending (the cancel came first).
    - `Timeout`: `LoopbackError::Timeout`.
    - `SignIn`: `OAuth`, `StateMismatch`, `IssuerMismatch`, `MissingEndpoint`, `ClientNotConfigured`, `UnsupportedAuthMode`, `DeviceDenied`, `DeviceExpired`, the other `LoopbackError`s.
    - `Internal`: `Random`, `Encode`, an unknown pending id in `complete_mobile_*`, and any variant added later (`ClientError` is `#[non_exhaustive]`).
    - `RefreshFailed` maps as the error it wraps.
  - Bridge DTO structs in `api/types.rs`: `BridgeAuthConfig`, `BridgeOidcConfig`, `BridgeHealth`, `BridgeUser`, `BridgeMe`, `BridgeTeam`, `BridgeTeamMembership`, `BridgeTeamDetail`, `BridgeTeamMember`, `BridgeToken`, `BridgeCreatedToken`, `BridgeInvite`, `BridgeCreatedInvite`, `BridgeInvitePreview`, `BridgeUserPage`, `BridgeUserDetail`, `BridgeOwnerlessTeam`, `BridgeOwnerlessTeamMember`, `BridgeOwnerlessTeamPage`, `BridgePkceStart`, `BridgeDesktopPkceStart`, `BridgeRevocation`, `BridgeSignOutResult`. Every struct that mirrors a wire type implements `From<axon_core::wire::*>` via exhaustive field destructuring (no `..` wildcard); `BridgePkceStart`, `BridgeDesktopPkceStart`, `BridgeRevocation` and `BridgeSignOutResult` have no wire type and are built from `axon-client`'s types. The conversions turn IDs into lowercase UUID strings and `OffsetDateTime` into RFC 3339 strings, and expose `Secret` only on `BridgeCreatedToken.secret` / `BridgeCreatedInvite.code` (with custom redacting `Debug`).
  - Opaque session handle `AxonSession` and top-level API functions:
    - `init_app()`
    - `validate_server_url(raw: String) -> Result<String, ApiError>`
    - `discover_auth_config(server_url: String) -> Result<BridgeAuthConfig, ApiError>`
    - `create_session(env: String, server_url: String, support_dir: String, get_secret: impl Fn(String) -> DartFnFuture<anyhow::Result<Option<String>>>, set_secret: impl Fn(String, String) -> DartFnFuture<anyhow::Result<()>>, delete_secret: impl Fn(String) -> DartFnFuture<anyhow::Result<()>>) -> Result<AxonSession, ApiError>`
    - Methods on `AxonSession`, all taking `&self` (a `&mut self` method would hold `flutter_rust_bridge`'s write lock through a wait and block cancel): `auth_config`, `health`, `ready`, `is_signed_in`, `sign_in_with_api_key`, `start_mobile_pkce`, `complete_mobile_pkce`, `start_desktop_pkce`, `wait_desktop_pkce`, `cancel_desktop_pkce`, `sign_out`, `wait_desktop_logout`, `cancel_desktop_logout`, `complete_mobile_logout`, `me`, `delete_me`, `tokens`, `create_token`, `revoke_token`, `teams`, `create_team`, `team`, `rename_team`, `delete_team`, `invites`, `create_invite`, `revoke_invite`, `inspect_invite`, `redeem_invite`, `set_member_role`, `remove_member`, `users`, `user`, `update_user`, `delete_user`, `ownerless_teams`, `make_team_owner`, `remove_team_owner`, `delete_ownerless_team`.
  - Android JNI symbol (compiled only under `#[cfg(target_os = "android")]`): `Java_io_github_asm2025_axon_AxonTlsInit_nativeInit`.

- [ ] **Step 1: Create the `app/rust/` workspace files and tool configs**
  - Copy `backend/rust-toolchain.toml` (`1.100.1`) and `backend/clippy.toml` into `app/rust/`.
  - Create `app/rust/.cargo/config.toml` setting `[env] SQLX_OFFLINE = "true"` and `RUST_TEST_THREADS = "8"` (with `backend/`'s comment on why: more threads time out the `sqlx::test` pools).
  - Create `app/rust/deny.toml` matching `backend/deny.toml` (banning `ring` and `reqwest` `blocking`/`cookies`; add only the minimal verified skips/license allowances required by `flutter_rust_bridge` 2.13 after running `cargo deny check` in `app/rust/`).
  - Create `app/rust/Cargo.toml` with `name = "axon_app_bridge"` (underscores: see "Cargokit builds by package name"), `publish = false`, `[workspace]` (standalone workspace), `crate-type = ["cdylib", "staticlib", "rlib"]` (keeping `rlib` so integration tests link cleanly), `[profile.dev] debug = "line-tables-only"`, `[lints.rust] unsafe_code = "deny"`, `[lints.clippy]` (`all`, `pedantic`, `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`).
  - Use `RootSource::Platform` in `HttpOptions` for real bridge sessions. Integration tests link the library without `cfg(test)`, so the constructor that accepts custom `HttpOptions`, timeouts and a backend lives in `src/testkit.rs`, outside `crate::api` (the codegen input), behind `#[cfg(any(test, feature = "testkit"))]`. Add `[features] testkit = []` and `[[test]] name = "bridge"`, `required-features = ["testkit"]`. No default feature and no Cargokit setting enables it.

- [ ] **Step 2: Write failing unit tests in `app/rust/src/` and integration tests in `app/rust/tests/bridge.rs`**
  - Unit tests (`--lib`):
    - `wire_enums_unknown_variants_round_trip_through_bridge`: deserializes unknown strings for all 5 wire enums into `Unknown` and verifies bridge conversion/mirroring preserves `Unknown`.
    - `api_error_maps_problem_network_store_and_redacts_secrets`: checks `ApiError` fields (`code`, `title`, `detail`, `request_id`, `teams`, `retry_after_secs`) and asserts no bearer/refresh/API key leaks into `Display` or `Debug`.
    - `bridge_created_token_and_invite_debug_redact_secrets`: asserts `Debug` prints `[REDACTED]`.
    - `env_scoped_storage_keys_isolate_environments`: `development`, `qa`, and `production` against the same URL produce distinct primary/access keys and lock filenames.
    - `cancel_during_wait_closes_loopback_listener`: starts desktop PKCE, spawns `wait_desktop_pkce`, requests a wrong path until it answers `404`, then cancels by `pending_id`. Only a running wait serves the `404`; the port alone accepts connections from `bind` on, so a plain connect proves nothing. The wait returns `Canceled` within 1 second, the port refuses connections within 1 second (the test polls it), and the map is empty.
    - `cancel_during_logout_wait_closes_loopback_listener`: the same for `wait_desktop_logout`.
    - `cancel_before_wait_and_unknown_pending_id_are_harmless` (a wait that starts after its cancel returns `Canceled`)
    - `sign_out_without_a_logout_port_still_signs_out`: the test kit makes the bind fail; the store is empty, and the result has no end-session URL.
    - `desktop_wait_times_out_and_frees_the_port` (with a 50 ms test timeout; kind `Timeout`)
    - `failing_storage_callback_returns_storage_error`: a callback that returns an error containing a fake token gives kind `Storage`, and the token is not in `Display` or `Debug`.
    - `storage_lock_serializes_callbacks_across_env_and_server`: two sessions of different `ENV`s and servers over one support folder, with a fake backend that copies `flutter_secure_storage_windows` (one JSON file, read, a short pause, rewrite); 50 interleaved saves each lose no entry.
    - `storage_lock_excludes_a_second_process`: the test starts its own binary again (`std::env::current_exe`, one helper test chosen by an environment variable) to hold the lock, and a callback waits until that process exits.
  - Integration tests (`app/rust/tests/bridge.rs` against in-process `axon-api` + `TestIssuer`, using Postgres via `DATABASE_URL`):
    - `desktop_loopback_pkce_sign_in_me_and_sign_out_revokes_token`
    - `mobile_pkce_sign_in_with_private_use_scheme_and_state_mismatch_rejection`
    - `logout_redirect_with_wrong_or_missing_state_is_refused`: for `wait_desktop_logout` and `complete_mobile_logout`; the right `state` succeeds, and the refresh token is revoked in every case.
    - `api_key_sign_in_validates_before_saving_and_rejects_wrong_key`
    - `failed_save_after_oidc_sign_in_revokes_the_new_refresh_token`: the set callback fails, sign-in returns `Storage`, and `TestIssuer` reports the refresh token as revoked.
    - `two_sessions_sharing_store_and_file_lock_refresh_once`: two `AxonSession` instances over one shared in-memory callback backend + one desktop `FileLock` path, starting with an expired access token; both call `me()` concurrently -> both succeed, `issuer.refresh_tokens_accepted().len() == 1`, `issuer.refresh_reuse_attempts() == 0`.

- [ ] **Step 3: Run tests to verify they fail**
  Run (in `app/rust/`): `cargo test --lib`
  Expected: compile errors (modules not implemented yet).

- [ ] **Step 4: Implement `error.rs`, `store.rs`, `pending.rs`, `testkit.rs`, `android_tls.rs`, `api/types.rs`, and `api/mod.rs`**
  - Implement `CallbackBackend` adapting the three Dart callbacks (`Option<String>` UTF-8 values via `String::from_utf8` since two-entry JSON is valid UTF-8, matching `flutter_secure_storage`'s `String` API). Its error type is a `thiserror` enum with fixed texts: the exception's own text is dropped, because it could carry a stored value.
  - On desktop, `CallbackBackend` takes `FileLock(<support_dir>/secure-storage.lock)` around each callback and releases it before it returns. The refresh lock is `FileLock(<support_dir>/<env>-<server_key>.lock)`. On Android and iOS there is no storage lock, and the refresh lock is an `InProcessLock` shared by every session of the process.
  - `pending.rs` holds the desktop waits in a map keyed by UUIDv7 `pending_id` inside `AxonSession`. An entry is `{ cancel: oneshot::Sender<()>, parts: Option<parts of the wait> }`, where the parts are the `oneshot::Receiver`, the `LoopbackReceiver` and, for sign-in, the `PkcePending` and its `OidcClient`, or, for logout, the `EndSession`.
    - `wait_*` takes the parts and leaves the entry and its sender in the map. It then runs `select!` over the cancel receiver and `LoopbackReceiver::wait_authorization` (10 minutes) or `wait_logout` (2 minutes), and removes the entry when that ends.
    - `cancel_*` removes the entry. That drops the sender, so the wait ends with kind `Canceled` and drops the receiver, which closes the port; without a wait in flight, the parts drop with the entry.
    - Cancel covers only the wait for the browser. Once the callback arrives, the exchange and the save run to the end, so no token is lost halfway.
  - `wait_desktop_pkce` and `complete_mobile_pkce` exchange the code and save through `Session::sign_in_with_tokens_or_revoke`.
  - `sign_out` follows "Sign-out always works locally": bind first, fall back to `Session::sign_out()` when the bind fails, and drop the receiver when there is no end-session URL. On mobile it takes the flavor's `:/auth/logout` URI and keeps the `EndSession` keyed by `pending_id`; `complete_mobile_logout` removes it and checks the `state` of the callback URL.
  - Mobile `start_mobile_pkce` stores `PkcePending` and its `OidcClient` keyed by `pending_id`; `complete_mobile_pkce` removes them.
  - `sign_in_with_api_key` calls `Session::sign_in_with_checked_api_key`; a wrong key returns `ApiError` with `ErrorCode::Unauthenticated` and leaves any existing session as it was.
  - Leave `frb_generated.rs` and its `mod` line to Task 3. The logic is generic over `TwoEntryBackend`, and only the exported `create_session` names `DartFnFuture`, so the crate builds and its tests run without generated code.

- [ ] **Step 5: Run bridge tests, clippy, and `cargo deny check`**
  Run (in `app/rust/`):
  - `cargo fmt --check`
  - `cargo deny check`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test --lib`
  Run (from repo root, with vault Postgres running):
  - `./db.sh test --manifest-path ../app/rust/Cargo.toml --features testkit --test bridge` (it runs in `backend/`, sets `DATABASE_URL` from the vault, and prints no secret)
  Expected: all unit and integration tests pass, zero warnings, `cargo deny check` passes.

- [ ] **Step 6: Commit**
  ```bash
  git add app/rust/
  git commit -m "feat(app): add axon_app_bridge crate with wire mirrors and bridge tests"
  ```

---

### Task 3: Flutter project scaffold, `flutter_rust_bridge` generation, launcher icons, and `cargo xtask bridge [--check]`

**Files:**
- Create: `app/pubspec.yaml`, `app/pubspec.lock`, `app/analysis_options.yaml`, `app/l10n.yaml`, `app/flutter_rust_bridge.yaml`, `app/flutter_launcher_icons.yaml`
- Create: `app/config/development.json`, `app/config/qa.json`, `app/config/production.json`
- Create: `app/lib/l10n/app_en.arb`, `app/lib/l10n/generated/**`
- Create: `app/lib/bridge/**`, `app/rust/src/frb_generated.rs` (generated by `flutter_rust_bridge_codegen`)
- Create: `app/{android,ios,macos,windows,linux}/...` (five-platform scaffold, generated platform icons)
- Create: `app/rust_builder/**` (the vendored Cargokit plugin package, with its license)
- Create: `backend/xtask/src/bridge.rs`
- Modify: `backend/xtask/src/main.rs`

**Interfaces:**
- Consumes: `app/rust/src/api/`, `app/assets/fonts/*.ttf`, `app/assets/icon/axon-app-icon.png`, `app/lib/ui/theme/tokens.g.dart`, `flutter_rust_bridge_codegen` `2.13.0`, `cargo-expand` `1.0.131`.
- Produces:
  - `cargo xtask bridge [--check]` in `backend/xtask/src/bridge.rs`:
    ```rust
    #[derive(Debug, Default, PartialEq, Eq)]
    pub(crate) struct BridgeOptions {
        pub check: bool,
    }
    pub(crate) fn parse_args(args: &[&str]) -> Result<BridgeOptions, String>;
    /// Checks the pinned tools, then calls `run_with` with the real codegen.
    pub(crate) fn run(root: &Path, options: &BridgeOptions) -> Result<bool>;
    /// `codegen` gets the `app/` directory to generate in: the real one, or the copy under `backend/target/bridge-check/src/`.
    fn run_with(root: &Path, options: &BridgeOptions, codegen: &dyn Fn(&Path) -> Result<()>) -> Result<bool>;
    /// `output` is what `<tool> --version` printed, or `None` when the tool is missing.
    fn check_tool_version(tool: &str, expected: &str, output: Option<&str>) -> Result<()>;
    ```
  - Generated `app/lib/bridge/` and `app/rust/src/frb_generated.rs` with LF endings and `#[allow(unsafe_code, clippy::all, clippy::pedantic)]` on the generated module in `app/rust/src/lib.rs`.
  - Generated platform icons in `android/`, `ios/`, `macos/`, `windows/`, `linux/`.

- [ ] **Step 1: Install the pinned codegen tools (outside the sandbox) and scaffold `app/`**
  - Run (outside the sandbox): `cargo install flutter_rust_bridge_codegen --version 2.13.0 --locked` and `cargo install cargo-expand --version 1.0.131 --locked`
  - Scaffold five platforms (`windows,macos,linux,android,ios`, NO `web`) into `app/` while preserving `app/assets/` and `app/lib/ui/theme/tokens.g.dart` (back up or verify untouched via `git status` and `cargo xtask tokens --check`).
  - Write `app/pubspec.yaml` pinning `environment: { sdk: ">=3.14.0 <4.0.0", flutter: "3.50.1" }`, all dependencies (`material_ui`, `flutter_localizations`, `flutter_riverpod`, `go_router`, `lucide_icons_flutter`, `flutter_secure_storage`, `flutter_web_auth_2`, `shared_preferences`, `url_launcher`, `path_provider`, `flutter_rust_bridge` (exactly `2.13.0`, the codegen's version), `intl`, and the `path:` package in `app/rust_builder`), a `dependency_overrides` entry that replaces `flutter_web_auth_2_desktop_webview` with the plugin's stub (`git` url `https://github.com/ThexXTURBOXx/flutter_web_auth_2`, `ref: 803e2a5fd6e9cea3f8e73f8b85be7d96dbded588`, `path: flutter_web_auth_2_desktop_webview_stub`), dev dependencies (`flutter_test`, `integration_test`, `flutter_lints`, `flutter_launcher_icons`), `flutter: { generate: true, assets: ..., fonts: ... }` mapping the 7 committed static TTFs (`Bricolage Grotesque` 600/700, `Onest` 400/500, `JetBrains Mono` 400/500/600).
  - Write `app/analysis_options.yaml` on `flutter_lints`, and exclude `rust_builder/cargokit/**` from the analyzer: its build tool is a Dart package of its own.
  - Create `app/config/development.json` (`{"API_BASE_URL": "https://axongw.local:44410", "ENV": "development"}`), `app/config/qa.json` (`{"API_BASE_URL": "https://api.qa.axon.example", "ENV": "qa"}`), `app/config/production.json` (`{"API_BASE_URL": "https://api.axon.example", "ENV": "production"}`).
  - Create `app/l10n.yaml` (`arb-dir: lib/l10n`, `template-arb-file: app_en.arb`, `output-localization-file: app_localizations.dart`, `output-dir: lib/l10n/generated`; no `synthetic-package`, which Flutter 3.50 warns about) and `app/lib/l10n/app_en.arb` with all `en-US` strings matching `web/src/i18n/locales/en-US.json` (all 21 API error codes + network/wrong_api_key/unknown + auth/server URL + shell + status screens + theme + common). Reword text that is true only in a browser: `api_key_help` becomes "The key is kept in this device's secure storage and is removed when you sign out."
  - Run `flutter pub get --suppress-analytics` (outside sandbox) and `flutter gen-l10n --suppress-analytics`.

- [ ] **Step 2: Configure `flutter_rust_bridge.yaml`, wire Cargokit, and generate bindings & launcher icons**
  - Create `app/flutter_rust_bridge.yaml` (`rust_root: rust`, `rust_input: crate::api`, `dart_output: lib/bridge`, `rust_output: rust/src/frb_generated.rs`, `web: false`, `rust_format: true`).
  - Wire Cargokit for Windows, Linux, Android, iOS, and macOS, with `axon_app_bridge` as the crate name, through `app/rust_builder/` (take the folder from `flutter_rust_bridge_codegen integrate` run on a scratch project, not on `app/`, because `integrate` also writes sample code). Keep its license file. Confirm that Cargokit passes no `--features`, so `testkit` stays out of the app.
  - Patch the vendored Cargokit as decided: `_toolchain` in `build_tool/lib/src/builder.dart` returns `channel` from `rust-toolchain.toml` in the crate's folder (Cargokit already depends on `toml`), and falls back to upstream's behavior without that file; the toolchain filter in `build_tool/lib/src/rustup.dart` also accepts names that start with a digit. Add tests for both to `build_tool/test/`, run `dart pub get` and `dart test` in `app/rust_builder/cargokit/build_tool/`, and note the patch and the upstream commit in `app/rust_builder/README.md`.
  - Run `flutter_rust_bridge_codegen generate --config-file flutter_rust_bridge.yaml` in `app/`, wire `#[allow(unsafe_code, clippy::all, clippy::pedantic)] mod frb_generated;` in `app/rust/src/lib.rs`, and verify `cargo clippy --all-targets --all-features -- -D warnings` passes in `app/rust/`. Also confirm that a throwaway API function with a `StreamSink` generates, compiles and delivers two events to Dart (async streams for Contract 05 chat), then remove it and generate again.
  - Confirm in the generated `frb_generated.rs` that the three storage callbacks decode as fallible: no `expect("Dart throws exception` in them.
  - Create `app/flutter_launcher_icons.yaml` pointing at `assets/icon/axon-app-icon.png` for Android, iOS, macOS, Windows, and Linux; run `dart run flutter_launcher_icons` in `app/`.

- [ ] **Step 3: Write failing unit tests for `cargo xtask bridge [--check]`**
  - In `backend/xtask/src/bridge.rs` tests:
    - `parse_args_accepts_check_and_rejects_unknown_or_duplicate`
    - `missing_tool_fails_with_install_command` (for `flutter_rust_bridge_codegen` `2.13.0` and `cargo-expand` `1.0.131`)
    - `wrong_tool_version_fails_with_expected_version`
    - `check_passes_when_generated_files_match_and_fails_on_stale_missing_or_extra_file` (uses a fake codegen closure; leaves the workspace files untouched on `--check`)
    - `check_copy_leaves_out_target_dirs_and_local_config` (no `target/`, `local.toml` or `.env*` in the copy)
    - `check_copy_rewrites_only_changed_files_and_removes_deleted_ones` (an unchanged file keeps its modification time)
    - `write_normalizes_crlf_to_lf`

- [ ] **Step 4: Run `xtask` tests to verify failure, then implement `backend/xtask/src/bridge.rs`**
  - Implement `bridge.rs` and dispatch `bridge` in `backend/xtask/src/main.rs` (updating `USAGE`).
  - Ensure `cargo xtask bridge` normalizes `\r\n` -> `\n` on all generated files in `app/lib/bridge/` and `app/rust/src/frb_generated.rs`, and `--check` follows the mirrored-copy design in "Decisions made by this plan".
  - Verify `cargo xtask bridge --check` passes on the real repo, fails after a hand edit to `app/lib/bridge/` or `app/rust/src/frb_generated.rs`, and passes again once restored.
  - Verify `cargo xtask tokens --check` still passes and `flutter analyze --suppress-analytics` reports zero issues on `tokens.g.dart` and generated files.

- [ ] **Step 5: Commit**
  ```bash
  git add app/ backend/xtask/
  git commit -m "feat(app): scaffold five-platform Flutter app, FRB bindings, icons, and xtask bridge"
  ```

---

### Task 4: Android & iOS flavors, `rustls-platform-verifier` + `aws-lc-sys` mobile builds, and dev-trust tooling

**Files:**
- Modify: `app/android/settings.gradle.kts`, `app/android/app/build.gradle.kts`, `app/android/app/src/main/AndroidManifest.xml`
- Create: `app/android/app/proguard-rules.pro`
- Create: `app/android/app/src/main/kotlin/io/github/asm2025/axon/AxonTlsInit.kt`, `app/android/app/src/main/kotlin/io/github/asm2025/axon/AxonApplication.kt`
- Create: `app/android/app/src/development/AndroidManifest.xml`, `app/android/app/src/development/res/xml/network_security_config.xml`
- Modify: `app/ios/Runner/Info.plist`, `app/ios/Runner.xcodeproj/project.pbxproj`, `app/macos/Runner/Configs/AppInfo.xcconfig`, `app/macos/Runner/DebugProfile.entitlements`, `app/macos/Runner/Release.entitlements`
- Create: `app/ios/Flutter/{development,qa,production}.xcconfig`, `app/ios/Runner.xcodeproj/xcshareddata/xcschemes/{development,qa,production}.xcscheme`, `app/ios/Runner/{DebugProfile,Release}.entitlements`
- Modify: `app/windows/runner/flutter_window.{h,cpp}`, `app/linux/runner/my_application.cc`, `app/macos/Runner/MainFlutterWindow.swift` (window-title channel)
- Create: `app/tool/android-dev.sh`, `app/tool/android-dev.ps1`, `app/tool/check-android-release.sh`
- Modify: `tests/scripts/test_bash32.sh`

**Interfaces:**
- Consumes: `app/rust/src/android_tls.rs` (`Java_io_github_asm2025_axon_AxonTlsInit_nativeInit`), `docker/shared/nginx/certs/axon-dev-ca.crt`.
- Produces:
  - Android flavors `development` (`io.github.asm2025.axon.dev`), `qa` (`io.github.asm2025.axon.qa`), `production` (`io.github.asm2025.axon`), `minSdk = 29`.
  - iOS flavors (`development`, `qa`, `production`): a scheme, build configurations and an xcconfig each, with matching `PRODUCT_BUNDLE_IDENTIFIER` and `CFBundleURLSchemes`. macOS has no flavors: like Windows and Linux it takes `ENV` from the dart-define, under the one bundle id `io.github.asm2025.axon`.
  - Method channel `io.github.asm2025.axon/window` with one method, `setTitle(String)`, on Windows, Linux and macOS.
  - Verified `aws-lc-sys` + `rustls-platform-verifier` Android cross-compile (closing Android half of F2 deferred).
  - Twin emulator setup scripts `app/tool/android-dev.{sh,ps1}`, and `app/tool/check-android-release.sh <apk>`.

- [ ] **Step 1: Add Rust Android targets (outside sandbox) and configure Android flavors, manifest, and TLS verifier**
  - Run (outside sandbox): `rustup target add --toolchain 1.100.1 aarch64-linux-android armv7-linux-androideabi x86_64-linux-android x86_64-pc-windows-msvc` (the last one for the Windows build)
  - Configure `app/android/app/build.gradle.kts`:
    - `namespace = "io.github.asm2025.axon"`, `minSdk = 29`.
    - `flavorDimensions += "env"` with `development` (`applicationId = "io.github.asm2025.axon.dev"`, `resValue("string", "app_name", "axon (dev)")`), `qa` (`applicationId = "io.github.asm2025.axon.qa"`, `resValue("string", "app_name", "axon (qa)")`), `production` (`applicationId = "io.github.asm2025.axon"`, `resValue("string", "app_name", "axon")`).
    - Add Maven repo `https://github.com/rustls/rustls-platform-verifier/raw/maven-archive/android-release-support/maven/` scoped to `includeGroup("org.rustls")`, and `implementation("org.rustls:rustls-platform-verifier:0.2.0")` (plus a Gradle check reading `app/rust/Cargo.lock` so version drift fails at build time).
    - The `release` build type uses `proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")`. `proguard-rules.pro` holds `-keep, includedescriptorclasses class org.rustls.platformverifier.** { *; }` and `-keep class io.github.asm2025.axon.AxonTlsInit { *; }`, because both are reached only through JNI.
  - Configure `app/android/app/src/main/AndroidManifest.xml`:
    - `android:name=".AxonApplication"`, `android:label="@string/app_name"`, `android:allowBackup="false"` (a restored backup cannot decrypt secure storage), `<uses-permission android:name="android.permission.INTERNET" />`.
    - Register `com.linusu.flutter_web_auth_2.CallbackActivity` (`android:exported="true"`, `android:taskAffinity=""`) with an `ACTION_VIEW` filter (`DEFAULT` and `BROWSABLE`) holding `<data android:scheme="${applicationId}" android:sspPrefix="/auth/" />`, with no `host` or `path` attribute, so both `:/auth/callback` and `:/auth/logout` route to `CallbackActivity` while `:/invite/` stays free for `MainActivity` in C6.
  - Create `AxonTlsInit.kt` (`System.loadLibrary("axon_app_bridge")`, `external fun nativeInit(context: Context)`) and `AxonApplication.kt` calling `AxonTlsInit.init(applicationContext)` in `onCreate()`.
  - Create `app/android/app/src/development/res/xml/network_security_config.xml` (trusting `system` and `user` CAs) and `app/android/app/src/development/AndroidManifest.xml` referencing `android:networkSecurityConfig="@xml/network_security_config"`. Ensure neither `main/`, `qa/`, nor `production/` references `network_security_config`.

- [ ] **Step 2: Configure iOS flavors, macOS entitlements and the desktop window title**
  - iOS (no Mac is available, so this stays unverified and goes to the `-verification-deferred.md`):
    - Build configurations `Debug-<flavor>`, `Profile-<flavor>` and `Release-<flavor>` for the three flavors in `project.pbxproj`, for the project and for each target. Each is based on the flavor's xcconfig, which includes `Generated.xcconfig` and sets `PRODUCT_BUNDLE_IDENTIFIER` (`io.github.asm2025.axon.dev`, `.qa`, `io.github.asm2025.axon`) and `APP_DISPLAY_NAME` (`axon (dev)`, `axon (qa)`, `axon`).
    - One shared scheme per flavor, named exactly as the flavor, that uses those configurations. `flutter build ios --flavor` looks both up by name.
    - `Info.plist`: `CFBundleDisplayName` is `$(APP_DISPLAY_NAME)`, and `CFBundleURLTypes` holds `$(PRODUCT_BUNDLE_IDENTIFIER)`.
    - `keychain-access-groups` with `$(AppIdentifierPrefix)$(PRODUCT_BUNDLE_IDENTIFIER)` in both entitlements files, set as `CODE_SIGN_ENTITLEMENTS`.
  - macOS: `com.apple.security.network.client` and `com.apple.security.network.server` (the loopback receiver) in **both** entitlements files; the template has the server entitlement only in the debug file. Task 5 turns the data protection keychain off, so macOS needs no Keychain Sharing entitlement and no provisioning profile.
  - Window title: handle `setTitle` on the channel with `SetWindowTextW` (Windows), `gtk_header_bar_set_title` or `gtk_window_set_title` (Linux, whichever the runner created) and `self.title` (macOS). The runners start with the title `axon`.

- [ ] **Step 3: Write the tools in `app/tool/`**
  - `android-dev.sh` and `android-dev.ps1` accept an optional `--serial` / `-Serial` (default: the single running emulator in `adb devices`) and do the following:
    1. Refuse any serial that does not start with `emulator-`: the script changes the system image, so it never touches a phone.
    2. Check that `docker/shared/nginx/certs/axon-dev-ca.crt` exists (else suggest `./cert.sh gen`).
    3. Run `adb root`. When it is refused, say that a Google APIs image without Google Play is needed.
    4. Run `adb remount`. When it asks for a reboot, reboot once, wait for the boot, and repeat `adb root` and `adb remount`. When the system stays read-only, stop and print the command that starts the emulator correctly: `emulator -avd <name> -writable-system`.
    5. Add `10.0.2.2 axongw.local` to `/system/etc/hosts` unless the line is there.
    6. Install the CA into the **user** store, never the system store, because only the user store tests the `development` flavor's `network_security_config`: push it to `/data/misc/user/0/cacerts-added/<hash>.0`, where `<hash>` is `openssl x509 -subject_hash_old -noout`, with owner `system:system`, mode `644`, and `restorecon`.
    7. Verify that `axongw.local` resolves to `10.0.2.2` on the device and that the CA file is there, and print the result.
  - Supported: Google APIs images of API 29 to 35, started with `-writable-system`. State this in the usage text, together with the API level the script was tested on.
  - `check-android-release.sh <apk>` fails when the manifest has a `networkSecurityConfig` attribute (`aapt2 dump xmltree --file AndroidManifest.xml`), when the resources contain `xml/network_security_config` (`aapt2 dump resources`), or when `org.rustls.platformverifier.CertificateVerifier` or `io.github.asm2025.axon.AxonTlsInit` is missing from the dex files (`apkanalyzer dex packages --defined-only`). `--allow-dev-trust` skips the first two checks. It finds the SDK through `ANDROID_HOME`.
  - Add `app/tool/` to the folders `tests/scripts/test_bash32.sh` scans.
  - Run: `bash tests/scripts/run.sh bash32` and `pwsh -NoProfile -Command '$e = $null; [void][Management.Automation.Language.Parser]::ParseFile((Resolve-Path app/tool/android-dev.ps1), [ref]$null, [ref]$e); $e.Count'`
  - Expected: the guard passes, and the parser prints `0`.

- [ ] **Step 4: Build Windows and Android to prove `aws-lc-sys` and Cargokit work**
  - Run in `app/` (the first Gradle build may need the network):
    - `flutter build windows --debug --dart-define-from-file=config/development.json --suppress-analytics`
    - `flutter build apk --flavor development --debug --dart-define-from-file=config/development.json --suppress-analytics`
    - `flutter build apk --flavor development --release --dart-define-from-file=config/development.json --suppress-analytics`
  - In the verbose build output (`-v`), confirm that Cargokit runs `rustup run 1.100.1-…`, not `stable`. Confirm that `axon_app_bridge.dll` is beside the Windows executable, that the APK holds `libaxon_app_bridge.so` for each ABI, and that the Windows build holds no WebView2 library.
  - If `aws-lc-sys` needs explicit NDK/CMake/Ninja configuration in Cargokit or Gradle, apply the minimal fix in `app/android/` or `app/rust/`, and note it for the README (Task 8).

- [ ] **Step 5: Check dev trust, R8 and the callback filter**
  - R8: `bash app/tool/check-android-release.sh --allow-dev-trust app/build/app/outputs/flutter-apk/app-development-release.apk` passes. Remove the `org.rustls` keep rule once, rebuild, and record whether the check fails; then put the rule back. If it still passes without the rule, keep the rule and say so in the task report.
  - The script's trust checks: without `--allow-dev-trust`, the same APK must fail and name `networkSecurityConfig`.
  - `qa` and `production` trust: in `app/android/`, run `./gradlew :app:processQaReleaseMainManifest :app:processProductionReleaseMainManifest` and confirm that neither merged manifest under `app/build/` contains `networkSecurityConfig`. Confirm with `git ls-files app/android` that `network_security_config.xml` exists only under `src/development/`.
  - Callback filter: start an API 29–35 Google APIs emulator with `emulator -avd <name> -writable-system` (create an AVD named `axon-c5` when none fits; leave the user's `Pixel_API_35` as it is), run `app/tool/android-dev.sh`, install the debug APK, and run:
    ```bash
    adb shell cmd package query-activities --brief -a android.intent.action.VIEW -c android.intent.category.BROWSABLE -d "io.github.asm2025.axon.dev:/auth/callback"
    ```
  - Expected: `CallbackActivity`, for `:/auth/callback` and for `:/auth/logout`; no activity for `:/invite/abc`.
- [ ] **Step 6: Commit**
  ```bash
  git add app/android/ app/ios/ app/macos/ app/windows/ app/linux/ app/tool/ app/rust/ app/rust_builder/ tests/scripts/test_bash32.sh
  git commit -m "feat(app): configure flavors, Android TLS verifier, aws-lc-sys cross-build, and emulator scripts"
  ```

---

### Task 5: Flutter config, `material_ui` theme, design-system widgets, and `AxonBridge` adapter

**Files:**
- Create: `app/lib/config/app_config.dart`
- Create: `app/lib/ui/theme/axon_theme.dart`, `app/lib/ui/theme/theme_controller.dart`
- Create: `app/lib/ui/widgets/axon_logo.dart`, `app/lib/ui/widgets/axon_button.dart`, `app/lib/ui/widgets/axon_input.dart`, `app/lib/ui/widgets/status_badge.dart`, `app/lib/ui/widgets/theme_switcher.dart`, `app/lib/ui/widgets/problem_alert.dart`
- Create: `app/lib/services/axon_bridge.dart`, `app/lib/services/rust_axon_bridge.dart`, `app/lib/services/preferences.dart`, `app/lib/services/window_title.dart`
- Create: `app/test/fakes/fake_axon_bridge.dart`
- Create: `app/test/config_and_theme_test.dart`, `app/test/widgets_test.dart`, `app/test/services_test.dart`

**Interfaces:**
- Consumes: `app/lib/ui/theme/tokens.g.dart` (`AxonThemeTokens`, `AxonSpacing`, `AxonRadius`, `AxonLayout`, `AxonTypography`), `app/lib/l10n/generated/app_localizations.dart`, `app/lib/bridge/` (generated FRB bindings).
- Produces:
  - `enum AppEnv { development, qa, production }` and `class AppConfig { final AppEnv env; final String defaultApiBaseUrl; String get urlScheme; String get windowTitle; String prefKey(String name); }`. `windowTitle` is `axon (dev)`, `axon (qa)` or `axon`, the same names as the Android and iOS labels.
  - `ThemeData buildAxonTheme(Brightness brightness)` (using `package:material_ui/material_ui.dart` and `AxonThemeTokens.dark` / `.light`, zero unrequested elevation/shadows, 1 px `line`/`lineStrong` borders, 2 px `focus` outline, `tabular-nums` helper).
  - `themeControllerProvider` (`NotifierProvider<ThemeController, ThemeMode>`, default `ThemeMode.system`, persisted through `preferencesProvider` under `config.prefKey('theme')`).
  - `preferencesProvider`: a `SharedPreferencesAsync` with `SharedPreferencesWindowsOptions` / `SharedPreferencesLinuxOptions` `fileName: 'preferences.<env>'`, so environments never rewrite each other's file. Two instances of the same `ENV` keep the last write, which is accepted.
  - `Future<void> setWindowTitle(String title)`: calls `setTitle` on `io.github.asm2025.axon/window` on Windows, Linux and macOS, and does nothing on Android and iOS.
  - Design-system widgets: `AxonMark`, `AxonLockup`, `AxonButton` (`primary`/`secondary`/`ghost`/`danger`, `small` flag, `loadingLabel`), `AxonTextField`, `AxonStatusBadge`, `AxonEnvChip`, `AxonEnvMark`, `ThemeSwitcher` (`compact` / `labeled`), `ProblemAlert`.
  - Abstract `AxonBridge` + `bridgeProvider` (overridable with `FakeAxonBridge` in every widget test).

- [ ] **Step 1: Write failing widget & unit tests in `app/test/{config_and_theme,widgets,services}_test.dart`**
  - `app_config_derives_flavor_schemes_window_titles_and_env_pref_keys` (`development` -> `io.github.asm2025.axon.dev`, `qa` -> `.qa`, `production` -> `io.github.asm2025.axon`; distinct `prefKey` per `ENV`).
  - `theme_controller_defaults_to_system_and_persists_per_env` (changing theme writes `axon.<env>.theme` and restores on reload without bleeding across `ENV`s).
  - `axon_theme_maps_design_tokens_for_light_and_dark` (`scaffoldBackgroundColor == tokens.ground`, `colorScheme.primary == tokens.accent`, `colorScheme.surface == tokens.surface`, `dividerColor == tokens.line`).
  - `env_chip_shows_warning_triangle_only_for_production`.
  - `problem_alert_translates_error_code_and_renders_code_and_request_id_in_mono`.
  - `theme_switcher_compact_and_labeled_toggle_theme_mode`.
  - `axon_button_meets_44px_min_height_on_touch_and_shows_loading_text`.
  - `text_and_focus_ring_tokens_meet_wcag_aa_in_both_themes`: computes the contrast ratio of each text and surface pair the widgets use (at least 4.5:1) and of `focus` on `ground` and `surface` (at least 3:1). When a token pair fails, stop and report it: tokens change only in the design system.
  - `design_system_widgets_meet_accessibility_guidelines`: in both themes, `meetsGuideline(textContrastGuideline)`, `meetsGuideline(labeledTapTargetGuideline)` and, on Android and iOS, `meetsGuideline(iOSTapTargetGuideline)` (44 px).
  - `widgets_show_a_2px_focus_outline_and_skip_motion_when_animations_are_disabled`.
  - In `services_test.dart`: `preferences_use_one_file_per_env`, `window_title_calls_the_channel_on_desktop_only`, and `storage_callbacks_pass_platform_exceptions_to_the_bridge` (a `PlatformException` from the plugin is rethrown, not turned into `null`).

- [ ] **Step 2: Run tests to verify they fail**
  Run (in `app/`): `flutter test test/config_and_theme_test.dart test/widgets_test.dart test/services_test.dart --suppress-analytics`
  Expected: fail (files do not exist).

- [ ] **Step 3: Implement config, theme, design-system primitives, `AxonBridge`, `RustAxonBridge`, and `FakeAxonBridge`**
  - Strictly import `package:material_ui/material_ui.dart` everywhere (zero `package:flutter/material.dart` imports).
  - Implement `RustAxonBridge` wiring `FlutterSecureStorage` callbacks (`get`/`set`/`delete`), with `MacOsOptions(usesDataProtectionKeychain: false)`, `getApplicationSupportDirectory()` for the desktop lock folder (it is the folder that holds the plugin's file, and it is the same for every `ENV`), `url_launcher` for desktop browser sign-in/logout, and `FlutterWebAuth2` for mobile sign-in/logout.
  - Respect `MediaQuery.disableAnimationsOf(context)` in any transitions (`Duration.zero` when reduced motion is on).

- [ ] **Step 4: Run tests and analyzer**
  Run (in `app/`):
  - `flutter analyze --suppress-analytics`
  - `flutter test test/config_and_theme_test.dart test/widgets_test.dart test/services_test.dart --suppress-analytics`
  Expected: zero analyzer issues, all tests pass.

- [ ] **Step 5: Commit**
  ```bash
  git add app/lib/ app/test/
  git commit -m "feat(app): add ENV config, material_ui design-system theme, widgets, and bridge adapter"
  ```

---

### Task 6: Auth state machine, server URL switching, `go_router` guards, and status screens

**Files:**
- Create: `app/lib/auth/auth_state.dart`, `app/lib/auth/auth_controller.dart`
- Create: `app/lib/router/app_router.dart`
- Create: `app/lib/ui/screens/status_layout.dart`, `app/lib/ui/screens/bootstrap_screens.dart`, `app/lib/ui/screens/sign_in_screen.dart`, `app/lib/ui/screens/pending_screen.dart`, `app/lib/ui/screens/disabled_screen.dart`
- Create: `app/test/auth_and_status_screens_test.dart`

**Interfaces:**
- Consumes: `AppConfig`, `AxonBridge`, `ThemeSwitcher`, `AxonLockup`, `AxonEnvChip`, `AxonButton`, `AxonTextField`, `ProblemAlert`, `AppLocalizations`.
- Produces:
  - `sealed class AuthState` (`AuthBootstrapping`, `AuthBootstrapError`, `AuthUnauthenticated`, `AuthSigningIn`, `AuthLoadingProfile`, `AuthAuthenticated`, `AuthPending`, `AuthDisabled`, `AuthSigningOut`) and `authControllerProvider`.
  - `routerProvider` (`Provider<GoRouter>`) with auth/role redirects covering `/loading`, `/error`, `/sign-in`, `/pending`, `/disabled`, `/`, `/profile`, `/tokens`, `/teams`, `/admin/users`.
  - `StatusLayout`, `BootstrapLoadingScreen`, `BootstrapErrorScreen`, `SignInScreen` (with inline server URL display and validated "Change" dialog), `PendingScreen` (teams list + "Check status" + "Sign out"), `DisabledScreen`.

- [ ] **Step 1: Write failing widget & controller tests in `app/test/auth_and_status_screens_test.dart`**
  - `boot_with_no_session_redirects_to_sign_in_showing_server_url_and_oidc_button`
  - `oidc_desktop_sign_in_opens_browser_waits_loopback_and_enters_shell`
  - `oidc_mobile_sign_in_uses_flavor_scheme_and_exchanges_code`
  - `canceled_oidc_sign_in_returns_to_sign_in_cleanly` (Cancel is pressed while the fake bridge's wait is pending; also covers kind `Timeout`)
  - `api_key_mode_shows_local_key_field_and_signs_in`
  - `api_key_wrong_key_shows_wrong_key_message`
  - `change_server_rejects_insecure_or_unreachable_url_without_clearing_session`
  - `change_server_clears_session_and_saves_only_after_discovery`
  - `pending_user_routes_to_pending_screen_lists_teams_and_refreshes_into_shell`
  - `disabled_account_403_routes_to_disabled_screen`
  - `transient_503_shows_retryable_error_without_signing_out`
  - `boot_with_refused_refresh_routes_to_sign_in`
  - `session_that_ends_in_the_shell_routes_to_sign_in` (kind `NotSignedIn`, and code `unauthenticated`; the sign-in screen shows the text of `errors.unauthenticated`)
  - `account_disabled_during_use_routes_to_disabled_screen` and `account_pending_during_use_routes_to_pending_screen`
  - `sign_out_clears_local_session_even_if_browser_logout_canceled`
  - `storage_error_shows_retryable_error_and_does_not_look_signed_out`
  - `status_screens_meet_accessibility_guidelines_in_both_themes` (the guidelines of Task 5, on every screen of this task, at `360×800` and `1280×800`)

- [ ] **Step 2: Run tests to verify they fail**
  Run (in `app/`): `flutter test test/auth_and_status_screens_test.dart --suppress-analytics`
  Expected: fail (files do not exist).

- [ ] **Step 3: Implement auth controller, `go_router` guards, and status screens**
  - Server URL change dialog validates via `bridge.validateServerUrl` and probes `bridge.discoverAuthConfig` BEFORE calling `signOut` (local clear) and writing `config.prefKey('server_url')` through `preferencesProvider`.
  - `PendingScreen` disables the button with `"Checking status…"` while refreshing and shows `"Your account is still waiting for approval."` if still pending.
  - `SignInScreen` shows `"Signing in…"` and a Cancel action while waiting on the desktop loopback browser flow. Cancel calls `cancelDesktopPkce`; the pending wait then ends with kind `Canceled`, which the controller treats as a return to `/sign-in`, not as an error. If the callback won the race, the sign-in completes.
  - A failed `me` after an OIDC sign-in keeps the session: `account_disabled` goes to `/disabled`, and a transient error to the retry screen.
  - The auth controller has one entry point for the errors of calls made while signed in, and every provider that calls the bridge uses it:
    - Kind `NotSignedIn` or code `unauthenticated`: `AuthUnauthenticated` with the text of `errors.unauthenticated`. The API key sign-in is the exception: there `unauthenticated` means a wrong key.
    - Code `account_disabled`: `AuthDisabled`. Code `account_pending`: `AuthPending`.
    - Any other error stays with the screen that made the call.
  - `BootstrapErrorScreen` offers both Retry and Change server URL (so a bad saved server URL is always recoverable).

- [ ] **Step 4: Run tests and analyzer**
  Run (in `app/`):
  - `flutter analyze --suppress-analytics`
  - `flutter test test/auth_and_status_screens_test.dart --suppress-analytics`
  Expected: zero analyzer issues, all tests pass.

- [ ] **Step 5: Commit**
  ```bash
  git add app/lib/auth/ app/lib/router/ app/lib/ui/screens/ app/test/auth_and_status_screens_test.dart
  git commit -m "feat(app): add auth controller, server URL switching, router guards, and status screens"
  ```

---

### Task 7: Responsive application shell (Sidebar, Rail, Phone bottom nav + More sheet), placeholders, and entrypoint

**Files:**
- Create: `app/lib/ui/shell/nav_items.dart`, `app/lib/ui/shell/sidebar_controller.dart`, `app/lib/ui/shell/user_menu.dart`, `app/lib/ui/shell/sidebar.dart`, `app/lib/ui/shell/rail.dart`, `app/lib/ui/shell/mobile_nav.dart`, `app/lib/ui/shell/app_shell.dart`
- Create: `app/lib/ui/screens/placeholders.dart`
- Modify: `app/lib/router/app_router.dart`, `app/lib/main.dart`
- Create: `app/test/shell_test.dart`, `app/test/visual_capture_test.dart`

**Interfaces:**
- Consumes: `AuthState`, `authControllerProvider`, `AxonBridge`, `AxonThemeTokens`, `AxonMark`, `AxonLockup`, `AxonEnvChip`, `AxonEnvMark`, `ThemeSwitcher`, `AppLocalizations`, `AppConfig`.
- Produces:
  - `sidebarLayoutProvider` (`pinned` default `true`, `width` default `248.0` clamped `200.0..480.0`, persisted through `preferencesProvider` under `config.prefKey('sidebar.pinned')` and `config.prefKey('sidebar.width')`).
  - `pendingUsersCountProvider` (fetches `session.users(status: UserStatus.pending, pageSize: 1).total` when `me.user.role == UserRole.admin`, else `0`; its errors go through the auth controller's entry point).
  - `AppShell` wrapping authenticated `ShellRoute` child pages across 3 breakpoints: `>= 960 px` desktop sidebar, `600–959 px` 64 px rail, `< 600 px` phone top bar + bottom bar + `More` modal bottom sheet (`radius-lg` 16 px).
  - Real `app/lib/main.dart` calling `RustLib.init()`, loading the preferences, calling `setWindowTitle(config.windowTitle)`, setting up `ProviderScope` + `MaterialApp.router` with `theme`, `darkTheme`, `themeMode`, and `localizationsDelegates`.

- [ ] **Step 1: Write failing widget tests in `app/test/shell_test.dart`**
  - `desktop_sidebar_shows_primary_nav_admin_users_badge_and_no_audit` (at `1280×800`, verifies Home/Tokens/Teams + Admin/Users with pending count badge for admin, zero Admin group for member, never shows Audit).
  - `desktop_sidebar_pins_unpins_and_resizes` (unpin hides docked sidebar and shows top-left open button; dragging resize handle clamps to `200..480 px` and persists; double-clicking resets to `248 px`; keyboard Left/Right on handle adjusts width).
  - `unpinned_sidebar_opens_from_the_left_screen_edge` (hovering the left edge with a mouse opens the overlay sidebar with `shadowFloat`; leaving it, Escape or a route change closes it; a pinned sidebar ignores the edge).
  - `desktop_user_card_opens_account_menu_with_profile_and_sign_out`
  - `tablet_shows_64px_rail_with_tooltips` (at `768×1024`, verifies 64 px rail, `AxonMark`, tooltips, `EnvMark` in production, compact `ThemeSwitcher` in workspace bar).
  - `phone_shows_bottom_nav_and_more_sheet_with_44px_targets` (at `360×800`, verifies top bar with `AxonMark` + title + `EnvChip`, 4 bottom tabs Home/Tokens/Teams/More with ≥ 44 px height, tapping More opens `radius-lg` sheet with Admin Users badge for admins, Profile, labeled `ThemeSwitcher`, and Sign out).
  - `non_admin_redirects_from_admin_users` (navigating to `/admin/users` as `member` redirects to `/`).
  - `shell_meets_accessibility_guidelines_in_both_themes` (the guidelines of Task 5 at `1280×800`, `768×1024` and `360×800`).
  - `active_nav_item_is_selected_in_semantics_and_navigation_works_by_keyboard` (Tab order follows the layout, Enter activates, Escape closes menus and the sheet and returns the focus).
- Also create `app/test/visual_capture_test.dart`: it renders the sign-in, pending, disabled, error and shell screens with `FakeAxonBridge` and the real fonts, in both themes, at the three sizes, and writes PNG files to the folder in the environment variable `AXON_CAPTURE_DIR`. Without that variable it skips itself. It compares nothing.

- [ ] **Step 2: Run tests to verify they fail**
  Run (in `app/`): `flutter test test/shell_test.dart --suppress-analytics`
  Expected: fail (files do not exist).

- [ ] **Step 3: Implement responsive shell, placeholder screens, router wiring, and `app/lib/main.dart`**
  - Match the design system's exact visual details: `accentSoft` active row fill + `2 px` leading `accent` indicator bar + `accent` icon + `ink` `bodyStrong` label; `1 px` `line` structural hairlines; user avatar `36×36` `accent` square with `radius-sm` and initials in `onAccent`; `shadowFloat` on floating menus and unpinned overlay sidebar only; `SafeArea` on phone top bar, bottom bar, and `More` sheet so nothing hides behind notches or home indicators.
  - Wire `AppShell` into `app_router.dart` `ShellRoute` with C5 placeholder screens for Home, Profile, Tokens, Teams, and Users.
  - Open the unpinned sidebar from the menu button at the top left and from the left screen edge, as the Sidebar README says, with the same resize handle.
  - Wire `app/lib/main.dart` cleanly (including `WidgetsFlutterBinding.ensureInitialized()` and `await RustLib.init()`).

- [ ] **Step 4: Run the affected Flutter tests and the analyzer**
  Run (in `app/`):
  - `flutter analyze --suppress-analytics`
  - `flutter test test/shell_test.dart test/auth_and_status_screens_test.dart --suppress-analytics` (the shell, and the router tests that consume it; the whole suite runs once, in Task 8)
  Expected: zero analyzer issues, all tests pass.

- [ ] **Step 5: Look at the screens**
  - Run `AXON_CAPTURE_DIR=<repo>/!tmp/c5-visual flutter test test/visual_capture_test.dart --suppress-analytics`, open every PNG, and compare it with the design system's `Sidebar`, `MobileApp`, `ThemeSwitcher`, `Button` and `Input` previews in light and dark: spacing, colors, fonts, clipped or overflowing text. Fix each difference and capture again.

- [ ] **Step 6: Commit**
  ```bash
  git add app/lib/ app/test/
  git commit -m "feat(app): add responsive application shell, placeholders, and app entrypoint"
  ```

---

### Task 8: Opt-in smoke test, docs/contracts/notices updates, full verification gate, and human checklists

The controller runs this task itself; it is not given to a subagent.

**Files:**
- Create: `app/integration_test/smoke_test.dart`
- Rename: `docs/plans/2026-12-12-f2-configuration-and-http-deferred.md` to `docs/plans/2026-12-12-f2-configuration-and-http-deferred-done.md`
- Modify: `docs/contracts/01. Vision and architecture.md`, `docs/contracts/02. Foundation.md`, `docs/contracts/04. Client shells.md`, `THIRD_PARTY_NOTICES.md`, `README.md`, `AGENTS.md`
- Create: `docs/plans/2026-12-27-c5-flutter-scaffold-and-bridge-verification.md`, `docs/plans/2026-12-27-c5-flutter-scaffold-and-bridge-verification-deferred.md`

**Interfaces:**
- Consumes: all backend, `app/rust/`, `app/`, and `xtask` outputs from Tasks 1–7.
- Produces: green verification gate across Rust, bridge, xtask, Windows Flutter, Android Flutter, and updated docs/checklists.

- [ ] **Step 1: Add opt-in `app/integration_test/smoke_test.dart`**
  - Boots the real app against `development` config (`https://axongw.local:44410`), confirms runtime discovery succeeds and the sign-in screen renders with the configured server URL (and in `api_key` mode can sign in end-to-end when `AXON_TEST_API_KEY` is provided via `--dart-define`). Not run by `flutter test` or CI.

- [ ] **Step 2: Update contracts, deferred work, notices, and README**
  - `docs/plans/2026-12-12-f2-configuration-and-http-deferred.md`: record the Android `aws-lc-sys` resolution in C5, and that the iOS check moved to C5's `-verification-deferred.md` because it needs a Mac. Every entry is then resolved, so `git mv` the file to `2026-12-12-f2-configuration-and-http-deferred-done.md`.
  - `docs/contracts/01. Vision and architecture.md`: in the ownership table, `axon-client` owns the shared session store, refresh locks and sign-in rollback, not only the token storage contract.
  - `docs/contracts/02. Foundation.md`: note `axon-client`'s shared two-entry session store, `FileLock`/`InProcessLock` and sign-in rollback, reused by CLI and Flutter. Replace the mirror test that compares fields ("`utoipa` and `flutter_rust_bridge` on the same types") with what C5 does: exhaustive destructuring, which fails the build of `app/rust/` when a wire struct gains a field.
  - `docs/contracts/04. Client shells.md`: update the text where C5 found it wrong or incomplete, and record the results in `Risks and checks at phase start`. Record only what was observed:
    - The crate is named `axon_app_bridge`, because Cargokit finds the library by the package name.
    - The vendored Cargokit is patched to build with the release in `app/rust/rust-toolchain.toml`.
    - `flutter_web_auth_2`'s desktop webview is replaced with its stub.
    - Sign-out checks the `state` of the logout redirect, and works without a logout port.
    - FRB 2.13 + Cargokit, the pinned `cargo-expand`, fallible `DartFnFuture` callbacks, streams, enum mirrors and exhaustive DTO conversions.
    - `rustls-platform-verifier` 0.7: Android JNI init, `network_security_config`, and the R8 keep rule.
    - The Android callback filter needs `android:sspPrefix` and no `host`; C6's invite link needs the same.
    - `flutter_secure_storage` on Windows and Linux keeps all entries in one file or item, so the bridge adds the app-wide storage lock ("Token storage" and "Refresh lock"). State what remains: the plugin's write is not atomic, so a crash or power loss during a write can still lose the stored sessions, and the user signs in again.
    - One preferences file per `ENV` on Windows and Linux.
    - Task 0's results for Zitadel loopback ports and for end session on Zitadel and Keycloak.
    - Mark the iOS and macOS parts as unverified.
  - `THIRD_PARTY_NOTICES.md`: add `lucide_icons_flutter` under `## Icons`, and a section for the vendored Cargokit in `app/rust_builder/` with its license text and a note that axon modified it.
  - `README.md`: add a concise "Run the Flutter app" subsection (Windows run command, `app/tool/android-dev.{sh,ps1}` + Android flavor run command, iOS simulator dev CA profile trust note, the tools an Android build needs as found in Task 4, and `cargo xtask bridge` with its two pinned tools). Describe the app as it is, with no status or progress notes. Update the `app/` line of the repository layout, which names only fonts, icon and tokens.
  - `AGENTS.md`: describe `app/` as it is now, add `cargo xtask bridge [--check]` and the `app/` and `app/rust/` commands (analyze, scoped tests, clippy, the bridge test through `./db.sh test`), and add `app/lib/bridge/`, `app/rust/src/frb_generated.rs` and `app/lib/l10n/generated/` to the generated files.

- [ ] **Step 3: Write the human verification checklists**
  - `docs/plans/2026-12-27-c5-flutter-scaffold-and-bridge-verification.md` (trigger: C5 exit):
    1. **Windows OIDC sign-in, shell, and sign-out:** `flutter run -d windows --dart-define-from-file=config/development.json` against dev stack; sign in as `admin@axongw.dev` through system browser loopback; confirm shell, Admin Users pending badge, sidebar pin/unpin & resize (`200–480 px`, double-click reset), theme switcher (System/Light/Dark + persistence across restart), the window title `axon (dev)`, Cancel during sign-in, and sign-out (refresh token revoked, browser returned to the app).
    2. **Windows `api_key` mode and server URL switch:** verify changing server URL rejects insecure/unreachable URLs, clears session on valid switch, and signs in with the vault local key in `api_key` mode (rejecting a wrong key cleanly).
    3. **Android emulator dev trust, OIDC sign-in, and phone shell:** run `app/tool/android-dev.ps1` (or `.sh`) against a Google APIs emulator, then `flutter run -d <emulator> --flavor development --dart-define-from-file=config/development.json`; sign in as `admin@axongw.dev` through Custom Tab (`io.github.asm2025.axon.dev:/auth/callback`), confirm TLS succeeds via `rustls-platform-verifier` + `network_security_config`, inspect top bar, bottom bar, More sheet, touch targets, theme switcher, and sign-out (`:/auth/logout`).
    4. **Linux desktop verification:** run on WSL2 with WSLg (or a Linux desktop) to verify Linux Cargokit build, `libsecret` secure storage, loopback sign-in, and shell.
    5. **Screen reader pass:** Narrator on Windows and TalkBack on the emulator read the sign-in screen, the navigation (with the selected item) and the More sheet in a sensible order.
    6. **Opt-in `integration_test` smoke run** on Windows and Android emulator.
  - `docs/plans/2026-12-27-c5-flutter-scaffold-and-bridge-verification-deferred.md` (trigger: a macOS machine is available):
    1. **macOS desktop build and sign-in** (Cargokit + `aws-lc-sys` + Keychain without data protection + sandbox network entitlements in a release build + window title + loopback OIDC sign-in/sign-out).
    2. **iOS simulator build, dev CA profile trust, and sign-in** (the hand-written schemes and build configurations of all three flavors open in Xcode + Cargokit + `aws-lc-sys` + Keychain + `ASWebAuthenticationSession` with `io.github.asm2025.axon.dev:/auth/callback` & `:/auth/logout`).

- [ ] **Step 4: Run the complete verification gate**
  This is the one full run for the plan, before finishing the branch.
  In `backend/`:
  ```bash
  cargo fmt --check
  cargo deny check
  cargo check -p axon --no-default-features --features server
  cargo check -p axon --no-default-features --features cli
  cargo xtask openapi --check
  cargo xtask tokens --check
  cargo xtask bridge --check
  ```
  In `app/rust/`:
  ```bash
  cargo fmt --check
  cargo deny check
  cargo clippy --all-targets --all-features -- -D warnings
  cargo clippy --lib -- -D warnings   # without testkit, as the app builds it
  cargo test --lib
  ```
  In `app/`:
  ```bash
  dart format --output=none --set-exit-if-changed lib test integration_test
  flutter analyze --suppress-analytics
  flutter test --suppress-analytics
  flutter build windows --debug --dart-define-from-file=config/development.json --suppress-analytics
  flutter build apk --flavor development --debug --dart-define-from-file=config/development.json --suppress-analytics
  flutter build apk --flavor development --release --dart-define-from-file=config/development.json --suppress-analytics
  ```
  In `app/android/`:
  ```bash
  ./gradlew :app:processQaReleaseMainManifest :app:processProductionReleaseMainManifest
  ```
  From the repository root:
  ```bash
  bash scripts/ci/clippy.sh
  bash scripts/ci/testkit-free.sh
  ./db.sh test -p axon-client -p axon-cli -p xtask
  ./db.sh test --manifest-path ../app/rust/Cargo.toml --features testkit --test bridge
  bash app/tool/check-android-release.sh --allow-dev-trust app/build/app/outputs/flutter-apk/app-development-release.apk
  ./doctor.sh check development
  bash tests/scripts/run.sh test_docs
  bash tests/scripts/run.sh bash32
  ```
  Expected: every command exits `0` with zero warnings; `doctor` reports `PASS` on `flutter`; the merged `qa` and `production` manifests contain no `networkSecurityConfig`; `backend/openapi.json` and `backend/.sqlx/` are unchanged.

- [ ] **Step 5: Run the built apps**
  - Android release and TLS: on the emulator that `app/tool/android-dev.sh` prepared, install the `development` **release** APK, start it, and take a screenshot (`adb exec-out screencap -p`). Expected: the sign-in screen with the sign-in button, which appears only after `GET /api/v1/auth/config` succeeded over TLS. Remove the CA from the user store, restart the app, and expect the retryable error screen; then run `android-dev` again. A pass proves the keep rule, the JNI init and the `network_security_config` together.
  - Windows title: start the Windows build and read its title with `(Get-Process axon).MainWindowTitle` (use the runner's binary name). Expected: `axon (dev)`. Close only the process this step started.

- [ ] **Step 6: Commit**
  ```bash
  git add app/integration_test/ docs/ THIRD_PARTY_NOTICES.md README.md AGENTS.md
  git commit -m "docs(app): update contracts, notices, dev guide, and add C5 verification checklists"
  ```
