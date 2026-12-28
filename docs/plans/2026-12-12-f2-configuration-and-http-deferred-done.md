# F2 deferred work

## Replace `humantime-serde` (RUSTSEC-2026-0542)

- **Issue:** `cargo deny check advisories` reports `humantime` as unmaintained (RUSTSEC-2026-0542, no vulnerability, no upgrade) because it wraps `chrono`. `humantime-serde` reads every duration setting through it; `backend/deny.toml` ignores the advisory with a reason.
- **Why not now:** the F2 plan fixes `humantime_serde` for the duration settings, and the replacement should follow the `chrono` decision (see `2026-12-12-f1-workspace-and-core-deferred-done.md`), so the workspace picks one date-time library.
- **Trigger:** F4 (date-time crate choice). Replace `humantime-serde` in `axon-config` and remove the ignore from `deny.toml`.
- **Resolved:** F4 Task 1 (`docs/plans/2026-12-12-f4-data.md`): `axon-config`'s own `duration` serde module replaced `humantime-serde`, and `backend/deny.toml` no longer ignores RUSTSEC-2026-0542.

## Handle the URL type's trailing slash in the public and issuer URLs

- **Issue:** `auth.oidc.issuer` is a `Url`, which adds a trailing slash to a host-only URL: `https://axongw.local:44400` reads back as `https://axongw.local:44400/`. Comparing `issuer.as_str()` with a token's `iss` claim or the discovery document's `issuer` would fail. `server.public_url` and `server.web_url` get the same slash, so appending a path as text would give `//`.
- **Why not now:** F2 only checks that these URLs are present and well formed; the comparison and the links are written with the code that uses them.
- **Trigger:** F5 (`axon-auth`, discovery and token validation): compare normalized values and test a host-only issuer. F6 (`<public_url>/docs/oauth2-redirect.html` and invite links): build URLs with `Url::join` or normalize first.
- **F5 part resolved:** F5 Task 3 (`docs/plans/2026-12-13-f5-auth.md`): `normalize_issuer`, test `a_host_only_issuer_matches_with_or_without_slash`.
- **F6 part resolved:** F6 Tasks 6 and 10 (`docs/plans/2026-12-13-f6-api-server-and-worker.md`): `GET /api/v1/auth/config` returns `web_url` and the issuer without the trailing slash of a host-only URL (test `auth_config_urls_have_no_trailing_slash`), and the Swagger redirect is built with `Url::join` (test `swagger_redirect_joins_a_host_only_public_url`).

## Build `aws-lc-sys` in the server image and for mobile targets

- **Issue:** `aws-lc-sys` compiles C. It builds natively on Windows without NASM, but it has not been built in the `rust:<version>-slim-trixie` builder of `server.Dockerfile`, nor for Android or iOS through the Flutter bridge, which may need CMake or NDK settings.
- **Why not now:** neither the Dockerfile nor the bridge crate exists yet.
- **Trigger:** 03 I6 (`server.Dockerfile`) and 04 C5 (the Rust bridge). Build for each target and add any tool the build needs to the image, `doctor` and CI.
- **Server-image part resolved:** I6 Task 3 (`docs/plans/2026-12-24-i6-images-qa-and-production.md`): `aws-lc-sys` builds in `rust:1.100.1-slim-trixie` with no extra OS packages.
- **Android part resolved:** C5 Tasks 3–4 (`docs/plans/2026-12-27-c5-flutter-scaffold-and-bridge.md`): Cargokit cross-built `axon_app_bridge` and `aws-lc-sys` for Android through the NDK in debug and release APKs. The iOS half moved to `docs/plans/2026-12-27-c5-flutter-scaffold-and-bridge-verification-deferred.md` because it needs a Mac. Every entry is resolved.
