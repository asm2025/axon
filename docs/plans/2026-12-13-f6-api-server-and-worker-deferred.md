# F6 deferred work

## Deployment guide: proxies must send bare addresses in `X-Forwarded-For`

- **Issue:** the client IP walk (`resolve_client_ip` in `axon-api`) reads each `X-Forwarded-For` entry as a bare IP address. An entry that carries a port or brackets (`203.0.113.9:443`, `[2001:db8::1]`) does not parse, and the walk stops at the last trusted hop, so every client behind such a proxy shares the proxy's rate-limit quota. The deployment guide must say that proxies send bare addresses (and how to configure the common ones to do so).
- **Why not now:** `docs/deployment.md` does not exist yet; it belongs to 03 I8 and F8 (see the plan's "Out of scope").
- **Trigger:** 03 I8 / F8, when `docs/deployment.md` is written.

## Deployment guide: DELETE bodies and the Swagger redirect URL

- **Issue:** two items the plan already names as out of scope, tracked here so they are not lost. (1) DELETE requests with a body through the reverse proxy: some proxies drop or refuse them, and `DELETE /api/v1/me` (`confirm_display_name`) and `DELETE /api/v1/teams/{id}` (`confirm_name`) carry a confirmation body, so the proxy must pass it. (2) The redirect URL to register with the identity provider for `/docs` sign-in: `<server.public_url>/docs/oauth2-redirect.html`.
- **Why not now:** same as above, `docs/deployment.md` is owned by 03 I8 and F8.
- **Trigger:** 03 I8 / F8, when `docs/deployment.md` is written.

## Contract 02: the `database.max_connections` minimum

- **Issue:** `axon-config` validation refuses `database.max_connections` below 3 (`MIN_MAX_CONNECTIONS` in `backend/crates/config/src/validate.rs`: the user-change listener holds one connection for the life of the process, one spare is needed while it replaces a silent one, and requests need the rest). Contract 02's settings section lists `max_connections` (the `database` line) but its Validation list has no rule for it.
- **Why not now:** a contract change is made in a contract pass, not inside a code phase's exit gate; no behavior depends on it.
- **Trigger:** the next edit of contract 02's settings section (Settings tree or Validation list): add the rule "`database.max_connections` is at least 3".
