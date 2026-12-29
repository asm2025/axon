# axon Flutter client

The Flutter client for Windows, macOS, Linux, Android and iOS. Root rules, stack and operator scripts: [AGENTS.md](../AGENTS.md). Domain terms: [CONTEXT.md](../CONTEXT.md).

## Ownership

Logic belongs in `axon-client`, not in Dart or `app/rust/`. Flutter draws the UI, wires state, and provides platform glue (secure storage, system browser). `app/rust/src/api/` is a thin Dart-facing bridge over `axon-client` with exhaustive DTO conversions; anything shared by the CLI and Flutter goes in `axon-client`.

## Toolchain

- Flutter's exact release and the Dart range are pinned in `pubspec.yaml`.
- `material_ui` (never the deprecated `package:flutter/material.dart`), `flutter_riverpod` (`ProviderScope(retry: noProviderRetry)`), `go_router`, `gen_l10n` (`en-US` in `lib/l10n/app_en.arb`), `lucide_icons_flutter`, `flutter_secure_storage`, and `flutter_web_auth_2`.
- `axon_app_bridge` (`app/rust/`) through `flutter_rust_bridge`, pinned to the same release in `pubspec.yaml` and `rust/Cargo.toml`; vendored Cargokit lives in `app/rust_builder/`.
- Targets: Windows, macOS, Linux, Android (`minSdk` 29; flavors `development`, `qa`, `production`) and iOS. Flutter web is not a target.

## Commands

Pass `--suppress-analytics` to every `flutter` and `dart` command.

In `app/`:

```bash
flutter pub get --suppress-analytics
dart --suppress-analytics format --output=none --set-exit-if-changed lib test integration_test
flutter analyze --suppress-analytics
flutter test test/<file>.dart --suppress-analytics
flutter run -d <device> [--flavor <env>] --dart-define-from-file=config/<env>.json --suppress-analytics
flutter test integration_test/smoke_test.dart -d <device> --dart-define-from-file=config/development.json --suppress-analytics
```

The `integration_test` smoke flow is opt-in and not part of CI.

Bridge, in `app/rust/`:

```bash
cargo fmt --check
cargo deny check
cargo test --lib
```

From the repository root:

```bash
bash scripts/ci/rust-toolchain-sync.sh
bash scripts/ci/bridge-clippy.sh
./db.sh test --manifest-path ../app/rust/Cargo.toml --features testkit --test bridge
```

Codegen, in `backend/`:

```bash
cargo xtask bridge [--check]   # needs the releases pinned in backend/xtask/src/bridge.rs; prints the install command when one is missing
cargo xtask tokens [--check]
```

Android and Cargokit:

```bash
app/tool/android-dev.sh        # or .ps1
bash app/tool/check-android-release.sh <apk>
cd app/rust_builder/cargokit/build_tool && dart --suppress-analytics pub get && dart --suppress-analytics test
```

## Generated and synced files

Never edit these by hand: `lib/ui/theme/tokens.g.dart` (`cargo xtask tokens`), `lib/bridge/**` and `rust/src/frb_generated.rs` (`cargo xtask bridge`), `lib/l10n/generated/**` (`flutter gen-l10n` or `flutter pub get`), `assets/fonts/*.ttf` with `SHA256SUMS`, and `assets/icon/axon-app-icon.{png,svg.sha256,png.sha256}` (checked by `cargo xtask tokens --check`).

## Rules

- Before any UI work, read the [design system](../docs/design/system/README.md) and its component READMEs. Reuse `AxonThemeTokens` and the shared widgets in `lib/ui/widgets/`.
- Warm neutrals, 1 px hairlines, no shadowed cards, no emoji, US English sentence case, all copy in `lib/l10n/app_en.arb`, at least 44 px touch targets where `isTouchLayout` is true, `AxonFocusRing` on focusable controls, `excludeFromSemantics: true` on every `Tooltip`, and layouts down to 360 px.
- Keep `app/rust/rust-toolchain.toml` equal to `backend/rust-toolchain.toml`.
- No hand-written `unsafe` in `app/rust/` outside the Android JNI TLS hook.
- Never ship dev trust in `qa` or `production` Android builds: they keep the TLS verifier AAR's own `networkSecurityConfig`, which trusts only system CAs and allows the cleartext revocation-list downloads that public certificates need. Keep the R8 rules for `org.rustls.platformverifier.**` and `AxonTlsInit`.
- One-time token and invite secrets stay in local widget state only, never in Riverpod providers or storage, and every storage and preferences key is scoped by `ENV`.
