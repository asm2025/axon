## What and why

## Quality gate

- [ ] Formatting (`cargo fmt --check`), clippy (`bash scripts/ci/clippy.sh`) and `cargo deny check` pass
- [ ] Tests of the affected areas pass, with `cargo test -p axon-server` in its own invocation
- [ ] `cargo xtask openapi --check`, `cargo xtask catalog --check`, `cargo xtask tokens --check` and `cargo xtask bridge --check` pass
- [ ] `cargo sqlx prepare --workspace --check` passes
- [ ] Script tests (`bash tests/scripts/run.sh`) pass when an operator script changed
- [ ] Web checks pass when `web/` changed: `./js.sh check` and `./js.sh audit`
- [ ] Flutter and bridge checks pass when `app/` changed: `dart --suppress-analytics format --output=none --set-exit-if-changed lib test integration_test`, `flutter analyze --suppress-analytics`, `flutter test --suppress-analytics`, `bash scripts/ci/rust-toolchain-sync.sh`, `bash scripts/ci/bridge-clippy.sh`, `app/rust` `cargo test --lib` and `./db.sh test --manifest-path ../app/rust/Cargo.toml --features testkit --test bridge`, and `bash app/tool/check-android-release.sh <apk>`
- [ ] Redaction test added for any new secret handling
- [ ] Docs describe the new state
- [ ] Every open issue is recorded in a `-deferred.md` or `-verification.md` file with a trigger

## Migration (delete if the schema did not change)

Until the first `v*` tag, `0001_InitialSchema.sql` is edited in place, so only the last two items apply.

- [ ] Only adds schema objects
- [ ] No drop or rename of anything the previous release reads
- [ ] No new `NOT NULL` column without a default
- [ ] No superuser right beyond the owner role
- [ ] `.sqlx` caches regenerated
