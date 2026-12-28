# axon Flutter client

The Flutter client for Windows, macOS, Linux, Android and iOS. Its Rust bridge is `app/rust/` (`axon_app_bridge`), built by the vendored Cargokit package in `app/rust_builder/`.

See the repository root `README.md` for build prerequisites, the Windows and Android run commands, and `cargo xtask bridge`. Generated files under `lib/bridge/`, `lib/ui/theme/tokens.g.dart` and `lib/l10n/generated/` are never edited by hand.
