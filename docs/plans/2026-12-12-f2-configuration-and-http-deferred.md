# F2 deferred work

## Replace `humantime-serde` (RUSTSEC-2026-0542)

- **Issue:** `cargo deny check advisories` reports `humantime` as unmaintained (RUSTSEC-2026-0542, no vulnerability, no upgrade) because it wraps `chrono`. `humantime-serde` reads every duration setting through it; `backend/deny.toml` ignores the advisory with a reason.
- **Why not now:** the F2 plan fixes `humantime_serde` for the duration settings, and the replacement should follow the `chrono` decision (see `2026-12-12-f1-workspace-and-core-deferred.md`), so the workspace picks one date-time library.
- **Trigger:** F4 (date-time crate choice). Replace `humantime-serde` in `axon-config` and remove the ignore from `deny.toml`.

## Compare the OIDC issuer without the URL type's trailing slash

- **Issue:** `auth.oidc.issuer` is a `Url`, which adds a trailing slash to a host-only URL: `https://axon.local:44400` reads back as `https://axon.local:44400/`. Comparing `issuer.as_str()` with a token's `iss` claim or the discovery document's `issuer` would fail.
- **Why not now:** F2 only checks the issuer's presence and scheme; the comparison is written with token validation.
- **Trigger:** F5 (`axon-auth`, discovery and token validation). Compare normalized values and test a host-only issuer.
