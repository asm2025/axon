# F6 deferred work

## Deployment guide: proxies must send bare addresses in `X-Forwarded-For`

- **Issue:** the client IP walk (`resolve_client_ip` in `axon-api`) reads each `X-Forwarded-For` entry as a bare IP address. An entry that carries a port or brackets (`203.0.113.9:443`, `[2001:db8::1]`) does not parse, and the walk stops at the last trusted hop, so every client behind such a proxy shares the proxy's rate-limit quota. The deployment guide must say that proxies send bare addresses (and how to configure the common ones to do so).
- **Why not now:** `docs/deployment.md` does not exist yet; it belongs to 03 I8 and F8 (see the plan's "Out of scope").
- **Trigger:** 03 I8 / F8, when `docs/deployment.md` is written.

## Deployment guide: DELETE bodies and the Swagger redirect URL

- **Issue:** two items the plan already names as out of scope, tracked here so they are not lost. (1) DELETE requests with a body through the reverse proxy: some proxies drop or refuse them, and `DELETE /api/v1/me` (`confirm_display_name`) and `DELETE /api/v1/teams/{id}` (`confirm_name`) carry a confirmation body, so the proxy must pass it. (2) The redirect URL to register with the identity provider for `/docs` sign-in: `<server.public_url>/docs/oauth2-redirect.html`.
- **Why not now:** same as above, `docs/deployment.md` is owned by 03 I8 and F8.
- **Trigger:** 03 I8 / F8, when `docs/deployment.md` is written.

## CI: run the `axon-server` tests in their own `cargo test` invocation

- **Issue:** the CI test job must run `cargo test -p axon-server` on its own. `cargo test -p axon-api -p axon-server` unifies the `testkit` feature that `axon-api` enables on itself through its self dev-dependency into the `axon-api` library the server tests link, so the server tests then run against a router built with the test routes instead of the router a release ships.
- **Why not now:** there is no CI job yet; the jobs are 03 I6 and I7.
- **Trigger:** 03 I6 / I7, when the CI test jobs are written.
