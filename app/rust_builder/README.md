# rust_builder

Glue package that builds `app/rust/` (`axon_app_bridge`) with Cargokit when Flutter builds the
app on Windows, macOS, Linux, Android and iOS. The files are copied from the
`flutter_rust_bridge_codegen` 2.13.0 integration template, which vendors Cargokit at the
`fzyzcjy/flutter_rust_bridge` `v2.13.0` tag commit
`8631db91a90c699439c9ce2a1fb4164ae8661da9` (upstream Cargokit:
<https://github.com/irondash/cargokit>). `cargokit/LICENSE` is kept.

## Local patch

Cargokit upstream runs `rustup run stable` and lists only `stable`, `beta` and `nightly`
toolchains, so it ignores the repository's Rust pin. Two small changes make it follow
`app/rust/rust-toolchain.toml`:

- `cargokit/build_tool/lib/src/builder.dart`: `_toolchain` reads `[toolchain].channel` from the
  crate's `rust-toolchain.toml` with the already bundled `toml` package, falling back to `stable`
  when the file or channel is absent.
- `cargokit/build_tool/lib/src/rustup.dart`: the installed-toolchain filter also accepts names
  that start with a digit, so a version such as `1.100.1` resolves and its missing target is
  installed.

Tests for both live in `cargokit/build_tool/test/`. Run them with:

```sh
cd app/rust_builder/cargokit/build_tool
dart pub get
dart test
```
