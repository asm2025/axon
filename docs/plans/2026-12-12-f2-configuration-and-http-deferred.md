# F2 deferred work

## Replace `humantime-serde` (RUSTSEC-2026-0542)

- **Issue:** `cargo deny check advisories` reports `humantime` as unmaintained (RUSTSEC-2026-0542, no vulnerability, no upgrade) because it wraps `chrono`. `humantime-serde` reads every duration setting through it; `backend/deny.toml` ignores the advisory with a reason.
- **Why not now:** the F2 plan fixes `humantime_serde` for the duration settings, and the replacement should follow the `chrono` decision (see `2026-12-12-f1-workspace-and-core-deferred.md`), so the workspace picks one date-time library.
- **Trigger:** F4 (date-time crate choice). Replace `humantime-serde` in `axon-config` and remove the ignore from `deny.toml`.

## Handle the URL type's trailing slash in the public and issuer URLs

- **Issue:** `auth.oidc.issuer` is a `Url`, which adds a trailing slash to a host-only URL: `https://axon.local:44400` reads back as `https://axon.local:44400/`. Comparing `issuer.as_str()` with a token's `iss` claim or the discovery document's `issuer` would fail. `server.public_url` and `server.web_url` get the same slash, so appending a path as text would give `//`.
- **Why not now:** F2 only checks that these URLs are present and well formed; the comparison and the links are written with the code that uses them.
- **Trigger:** F5 (`axon-auth`, discovery and token validation): compare normalized values and test a host-only issuer. F6 (`<public_url>/docs/oauth2-redirect.html` and invite links): build URLs with `Url::join` or normalize first.
