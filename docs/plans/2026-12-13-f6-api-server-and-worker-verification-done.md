# F6 verification (human checks)

## The API and the worker against the dev stack (resolved)

- **Item:** against the dev stack of 03 I4, a Zitadel access token is accepted by `https://axongw.local:44410/api/v1/me`, `/docs` signs in through Zitadel with the web client, and the worker answers `/health` and `/ready` on 44411.
- **Why an agent cannot:** it needs the vault, the certificate, the hosts entry, Zitadel and a person signing in.
- **Trigger:** 03 I4 done (the dev stack running and `local.toml` written).

- **Resolved (2026-12-26).** Chrome completed Swagger UI OAuth with PKCE through Zitadel on the Docker development stack. GET /api/v1/me returned 200 for the admin. Both /health and /ready returned status ok over trusted HTTPS on port 44411.

## The Unix signal branch of `axon serve` (resolved)

- **Item:** the Unix branch of `axon serve` (SIGTERM and SIGINT stop the server, and a second signal during the shutdown exits 1) was never compiled or run on the Windows development host. On Linux, run `cargo test -p axon-server`, then start `axon serve` by hand, send it `kill -TERM`, and confirm a clean stop and exit code 0; send a second signal during the shutdown and confirm exit code 1.
- **Why an agent cannot:** there is no Linux host in this environment, and the branch is behind `#[cfg(unix)]`, so even a type check on Windows skips it.
- **Trigger:** the first Linux CI run (03 I6 and I7) or the first container smoke test, whichever comes first.
- **Resolved (2026-12-14, F6 review, at the user's request through WSL):** on Ubuntu 24.04 under WSL 2, `cargo test -p axon-server` passed (14 unit, 23 integration tests) and `cargo clippy -p axon-server --all-targets --all-features -- -D warnings` was clean with the `#[cfg(unix)]` code compiled. The Linux `axon` binary, run as `axon serve` in a `debian:trixie-slim` container against a throwaway Postgres container (`api_key` mode, `AXON_ROLE` unset), exited 0 after `docker kill --signal TERM` and 0 after `--signal INT`. With a request whose body never finished holding the graceful shutdown, a second SIGTERM made it exit 1 with `error: the shutdown was cut short by a second signal`.

## `axon healthcheck` on a Linux image without CA certificates (resolved)

- **Item:** on a Linux image that has no `ca-certificates` (a slim runtime image), `axon healthcheck` against a running plain-HTTP server exits 0. The client reads no root store (`RootSource::Empty`), and the unit tests cover the option, but no test ran it on such an image.
- **Why an agent cannot:** there is no Linux image or host in this environment, and the Windows and macOS verifiers do not fail on an empty store the way the Linux ones do.
- **Trigger:** the first container smoke test (03 I6 and I7).
- **Resolved (2026-12-14, F6 review, at the user's request through WSL and Docker):** in a `debian:trixie-slim` container (no `ca-certificates` package, `/etc/ssl/certs` empty) running `axon serve` on plain HTTP, `axon healthcheck` exited 0, and `AXON_ROLE=worker axon healthcheck` exited 0 as well.
