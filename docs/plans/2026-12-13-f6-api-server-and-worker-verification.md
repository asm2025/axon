# F6 verification (human checks)

## The API and the worker against the dev stack

- **Item:** against the dev stack of 03 I4, a Zitadel access token is accepted by `https://axon.local:44410/api/v1/me`, `/docs` signs in through Zitadel with the web client, and the worker answers `/health` and `/ready` on 44411.
- **Why an agent cannot:** it needs the vault, the certificate, the hosts entry, Zitadel and a person signing in.
- **Trigger:** 03 I4 done (the dev stack running and `local.toml` written).

## The Unix signal branch of `axon serve`

- **Item:** the Unix branch of `axon serve` (SIGTERM and SIGINT stop the server, and a second signal during the shutdown exits 1) was never compiled or run on the Windows development host. On Linux, run `cargo test -p axon-server`, then start `axon serve` by hand, send it `kill -TERM`, and confirm a clean stop and exit code 0; send a second signal during the shutdown and confirm exit code 1.
- **Why an agent cannot:** there is no Linux host in this environment, and the branch is behind `#[cfg(unix)]`, so even a type check on Windows skips it.
- **Trigger:** the first Linux CI run (03 I6 and I7) or the first container smoke test, whichever comes first.

## `axon healthcheck` on a Linux image without CA certificates

- **Item:** on a Linux image that has no `ca-certificates` (a slim runtime image), `axon healthcheck` against a running plain-HTTP server exits 0. The client reads no root store (`HttpOptions::plain_http_only`), and the unit tests cover the option, but no test ran it on such an image.
- **Why an agent cannot:** there is no Linux image or host in this environment, and the Windows and macOS verifiers do not fail on an empty store the way the Linux ones do.
- **Trigger:** the first container smoke test (03 I6 and I7).
