# F6 deferred work

## Deployment guide: proxies must send bare addresses in `X-Forwarded-For` (resolved)

- **Issue:** the client IP walk (`resolve_client_ip` in `axon-api`) read each `X-Forwarded-For` entry as a bare IP address, so an entry with a port or brackets (`203.0.113.9:443`, `[2001:db8::1]`) stopped the walk and every client behind such a proxy shared the proxy's rate-limit quota.
- **Resolved:** in the F6 review fixes, in code rather than in the guide. The walk now accepts `ip:port`, `[ipv6]` and `[ipv6]:port` entries (`parse_entry` in `crates/api/src/layers/client_ip.rs`, cases in `client_ip_resolution`). Reading them is safe: the walk stops at the first untrusted address from the right, which a trusted proxy appended, so it never reaches what the client wrote. The deployment guide needs no note.

## Deployment guide: DELETE bodies and the Swagger redirect URL

- **Issue:** two items the plan already names as out of scope, tracked here so they are not lost. (1) DELETE requests with a body through the reverse proxy: some proxies drop or refuse them, and `DELETE /api/v1/me` (`confirm_display_name`) and `DELETE /api/v1/teams/{id}` (`confirm_name`) carry a confirmation body, so the proxy must pass it. (2) The redirect URL to register with the identity provider for `/docs` sign-in: `<server.public_url>/docs/oauth2-redirect.html`.
- **Why not now:** same as above, `docs/deployment.md` is owned by 03 I8 and F8.
- **Trigger:** 03 I8 / F8, when `docs/deployment.md` is written.
- **Resolved:** F8 Task 7 (docs/plans/2026-12-20-f8-hardening.md): docs/deployment.md, sections "Reverse proxy" and "Identity provider redirects".

## CI: run the `axon-server` tests in their own `cargo test` invocation

- **Issue:** the CI test job must run `cargo test -p axon-server` on its own. `cargo test -p axon-api -p axon-server` unifies the `testkit` feature that `axon-api` enables on itself through its self dev-dependency into the `axon-api` library the server tests link, so the server tests then run against a router built with the test routes instead of the router a release ships. Since the F6 review fixes, `serve::role_all_serves_both_ports` asserts that the test route `/v1/testkit/whoami` answers 404, so such a combined run fails with a message that names the fix instead of passing silently. (The F6 exit gate ran the combined command; the server binary was rerun alone during the review and passed.) `axon-client` (F7) also enables `axon-api/testkit` through its dev-dependency, so `cargo test -p axon-client` must not share an invocation with `-p axon-server` either.
- **Why not now:** there is no CI job yet; the jobs are 03 I6 and I7.
- **Trigger:** 03 I6 / I7, when the CI test jobs are written.
- **Resolved:** I7 Task 3 (`docs/plans/2026-12-24-i7-ci.md`): `.github/workflows/ci.yml` runs `cargo test --workspace --exclude axon-server` and `cargo test -p axon-server` in separate invocations, guarded by `ci_tests_the_server_alone` in `tests/scripts/test_ci.sh`.
