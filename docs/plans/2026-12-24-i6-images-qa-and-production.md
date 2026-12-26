# I6: Images, QA and Production Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the `axon-server` and `axon-web` images, run them in qa and production through the existing `compose` scripts, and prove them with a smoke stack that needs no vault, certificate or identity provider.

**Architecture:** Both images build from the repository root behind an allowlist `.dockerignore`: anything new outside `backend/`, `web/` and `docker/web/` is left out unless someone lets it in, and inside them the file types that hold secrets are excluded. One image promotes unchanged: the server reads `AXON__…` variables, and the web container writes `config.json` and its CSP at start. `compose build` is the only command that builds qa and production images; `compose up` for them never builds.

**Tech Stack:** Docker BuildKit and Compose v5, Rust 1.100.1 on `slim-trixie`, `cargo-chef` 0.1.79, `debian:trixie-slim`, `nginx:alpine` (1.31), `wiremock/wiremock:3.13.2`, `postgres:18`, Bash 3.2 and PowerShell 7.

**Spec:** [Contract 03 I6](../contracts/03.%20Infrastructure%20and%20tooling.md#i6-images-qa-and-production), with its sections [QA and production](../contracts/03.%20Infrastructure%20and%20tooling.md#qa-and-production), [Images](../contracts/03.%20Infrastructure%20and%20tooling.md#images), [Files](../contracts/03.%20Infrastructure%20and%20tooling.md#files) and the `docker` row of [CI](../contracts/03.%20Infrastructure%20and%20tooling.md#ci-githubworkflowsciyml). Read also [02 Environments and configuration](../contracts/02.%20Foundation.md#environments-and-configuration).

## Carried-over work

Every `docs/plans/*-deferred.md` and `*-verification*.md` was scanned on 2026-12-24.

- **Pulled in:** `f2-deferred`, "Build `aws-lc-sys` in the server image" (Task 3). Its mobile half waits for 04 C5, so the file keeps its name.
- **Not I6:** `f6-deferred` (separate `cargo test -p axon-server`) applies "when the CI test jobs are written", which is I7. `f1-deferred` waits for I7, `f8-deferred` for contract 05, `i4-deferred` for I8.
- **Contract review of 2026-12-24:** qa and production support `auth.mode = "api_key"` too (Task 4). Contract 03 already says so; before the review it required OIDC settings in every deployment. The review's other code work is not I6: 02 F9 (before 04 C1) and 04 C4.
- **Waiting for the user, trigger already met (I4 done):** the items of `i4-verification` (hosts entry, trusted CA, both seed sign-ins, trust rerun), `f6-verification` ("The API and the worker against the dev stack") and `f7-verification` (device sign-in). Agents do not do these. They do not block I6.

## Checked before planning

These were tried on this machine on 2026-12-24 with throwaway images, so tasks may rely on them:

- `aws-lc-sys` builds in `rust:1.100.1-slim-trixie` with **no** extra package. Cold build about 6.5 minutes (`cargo-chef` install 75 s, dependencies 186 s, workspace 110 s). `docker images` reports about 40 MB.
- `!ref/` cannot be named safely in `.dockerignore`, because a leading `!` means "include again". An allowlist starting with `*` covers it. From the real repository it sent 2.1 MB and no secret path.
- When an image is missing, Compose **builds it silently** from a `build:` block, with `pull_policy: missing` too. `up --no-build` still pulls a pinned image, and fails with `No such image` when it cannot.
- `docker compose config --no-env-resolution` works without the vault files and still enforces `${VAR:?…}`.
- Compose resolves the whole file for every command, so a missing `${VAR:?…}` also stops `build`, `ps`, `logs` and `down`, not only `up`.
- In nginx 1.31, one `map "$status:$uri"` sets `Cache-Control` correctly for the SPA fallback and for 404s, and server-level headers reach every location as long as no location has its own `add_header`.
- A failing script in `/docker-entrypoint.d/` stops the nginx container with exit 1.
- `/ready` answers 200 against a `wiremock` issuer with a public-key-only JWKS. SIGTERM exits 0.

## Global Constraints

- US English everywhere. Conventional Commits. Never merge to `main`.
- Compose project `axon`; every service and container is prefixed `axon-`. The smoke stack uses project `axon-smoke`, no `container_name`, and only random loopback ports, so it runs beside any other stack.
- Services: `axon-api` (`AXON_ROLE=api`), `axon-worker` (`AXON_ROLE=worker`), `axon-web`. Published ports are exactly `127.0.0.1:8080:8080` and `127.0.0.1:8082:8082`. The worker and Postgres publish nothing.
- `stop_grace_period: 40s` and `restart: unless-stopped` on all three services in qa and production.
- Secrets arrive only through `env_file: ["../!ref/vault/<env>/axon.env"]`. The smoke stack's secrets are inline throwaway values used nowhere else.
- Settings required in both auth modes pass as `${VAR:?…}`. `AXON__AUTH__MODE` passes as `${AXON__AUTH__MODE:-oidc}`. The OIDC settings, required in `oidc` mode only, and the optional ones pass as `${VAR:-}`.
- `*.sh` files are LF and committed with mode `100755` (`git update-index --chmod=+x`). Operator scripts and `docker/ci/*.sh` keep to Bash 3.2, and every change to a `.sh` half is matched in its `.ps1` half.
- `0001_InitialSchema.sql`, `openapi.json` and `.sqlx/` do not change in this phase.
- Never print a vault value. Never touch containers, volumes or images this plan did not create (the machine runs an unrelated `postit` stack).
- Run only the tests each task names.

## Review Focus

1. A mistyped or unpullable `AXON_SERVER_IMAGE` in production: `up` fails; it never builds the checkout under that name. (Task 4)
2. A secret file nobody listed (`backend/.env`, `backend/qa.env`, `backend/dev.key`, `web/.env.local`, a new folder at the root): it stays out of the build context. (Task 1)
3. `AXON_WEB_API_BASE_URL` with a trailing slash, a path, a quote or a `;`: slash trimmed, path kept in `config.json` but dropped from the CSP, bad characters refused, so nothing is injected into JSON or the CSP. (Task 2)
4. `AXON_WEB_IDP_ORIGIN` holding a whole issuer URL such as `https://id.example.com/realms/axon`: only the origin reaches the CSP, since a CSP path would block the token endpoint. (Task 2)
5. A request for a missing asset, as after a deployment: 404 with `no-cache`, never `index.html` and never cached for a year. (Tasks 2 and 5)
6. `AXON__AUTH__MODE=api_key` with every OIDC setting blank: compose resolves, `doctor` passes and the server becomes ready. In `oidc` mode the same blanks make `doctor` fail and the server refuse to start, each naming the settings. (Tasks 4 and 6)

## File Structure

| File                                                                                         | Responsibility                                                          |
| -------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------- |
| `.dockerignore`                                                                              | Allowlist of what the two builds read                                   |
| `docker/server.Dockerfile`                                                                   | The `axon` binary with feature `server`                                 |
| `docker/web.Dockerfile`                                                                      | Static files on nginx; its `build` stage is what 04 replaces            |
| `docker/web/placeholder/index.html`                                                          | The page served until 04                                                |
| `docker/web/web.conf.template`                                                               | nginx server: fallback, caching, security headers                       |
| `docker/web/30-axon-web.sh`                                                                  | Entrypoint: checks variables, writes `config.json` and the nginx config |
| `docker/docker-compose.{qa,production}.yml`                                                  | The two overlays                                                        |
| `deploy/env/{qa,production}.env.example`                                                     | Settings for running the binary without Compose                         |
| `docker/ci/check.sh`                                                                         | Real-Docker checks: build context, compose resolution                   |
| `docker/ci/docker-compose.smoke.yml`, `docker/ci/smoke.sh`, `docker/ci/oidc/mappings/*.json` | The smoke stack                                                         |
| `tests/scripts/test_docker_files.sh`                                                         | Static checks: versions and variable parity                             |
| `tests/scripts/test_web_entrypoint.sh`                                                       | Tests of `30-axon-web.sh`                                               |

There is no `deploy/env/development.env.example`: `development.toml`, `local.toml` and `backend/.cargo/config.toml` already make a native development run complete.

---

### Task 1: Build context

**Files:**

- Create: `.dockerignore`, `docker/ci/check.sh`
- Modify: `.gitattributes`, `tests/scripts/test_bash32.sh`

**Interfaces:**

- Produces: `bash docker/ci/check.sh [context|config]`; no argument runs both. Exit 0 or 1, one `ok <name>` or `FAIL <name>: <detail>` line per check. Task 4 adds `config`; until then only `context` exists.

- [ ] **Step 1: Write `docker/ci/check.sh` with `check_context`**

In a `mktemp -d` folder removed by a trap: copy the repository's `.dockerignore`, create the files below, `cd` in, and run `docker build -q -f ctx.Dockerfile --output type=local,dest=out .` with a Dockerfile of `FROM scratch` and `COPY . /`. Use relative paths: Git Bash does not convert `dest=/tmp/…`.

Must be absent from `out/`:

```text
!ref/vault.7z   !ref/vault/qa/axon.env   !ref/backups/a.dump   !tmp/x   .git/x   .env
docker/.env   docker/shared/nginx/certs/axongw.local.key   docker/zitadel/machinekey/axon-bootstrap.json
backend/config/local.toml   backend/.env   backend/target/x   backend/crates/core/target/x
backend/qa.env   backend/dev.key   backend/crates/core/a.pem   backend/a.crt   backend/mutants.out/x
web/a.p12   web/a.pfx   web/a.jks   web/a.keystore   web/coverage/x   web/test-results/x
web/playwright-report/x   web/node_modules/x   web/dist/x   web/.env.local   app/x
deploy/env/qa.env   new-secret-folder/x
```

Must be present:

```text
backend/Cargo.toml   backend/.cargo/config.toml   backend/.sqlx/q.json   backend/config/default.toml
backend/crates/core/src/lib.rs   web/package.json   web/src/main.tsx   docker/web/web.conf.template
```

Compare the full sorted file list, so an unexpected extra file fails too.

- [ ] **Step 2: Run it and see it fail**

Run: `bash docker/ci/check.sh context`. Expected: `FAIL context`, since `.dockerignore` does not exist.

- [ ] **Step 3: Write `.dockerignore`**

```text
# An allowlist: only what the two image builds read. `*` also covers the `!ref` and `!tmp`
# folders, which cannot be named here because a leading `!` includes a path again.
*
!backend
!web
!docker/web

# Secrets, build output and caches inside the folders above.
**/.env
**/.env.*
**/*.env
**/*.key
**/*.pem
**/*.crt
**/*.p12
**/*.pfx
**/*.jks
**/*.keystore
backend/config/local.toml
**/target
**/mutants.out*
web/node_modules
web/dist
web/coverage
web/test-results
web/playwright-report
```

- [ ] **Step 4: Update `.gitattributes`**

Next to the Docker and nginx entries add `*.template text eol=lf`, `.dockerignore text eol=lf` and `*.env.example text eol=lf` (a shell on Linux keeps the CR of a CRLF line in the value).

- [ ] **Step 5: Run it and see it pass**

In `test_bash32.sh`, add every `*.sh` under `docker/ci/` to the scanned files, when that folder exists; `docker/web/30-axon-web.sh` is POSIX `sh` and stays out.

Run: `bash docker/ci/check.sh context` and `bash tests/scripts/run.sh bash32`. Expected: `ok context` and exit 0; `1 passed, 0 skipped, 0 failed`.

- [ ] **Step 6: Commit** `feat(docker): add the build context allowlist and its check`

---

### Task 2: Web image

**Files:**

- Create: `docker/web.Dockerfile`, `docker/web/placeholder/index.html`, `docker/web/web.conf.template`, `docker/web/30-axon-web.sh`
- Test: `tests/scripts/test_web_entrypoint.sh`

**Interfaces:**

- Produces: an image on port 8082 that takes `AXON_WEB_API_BASE_URL` (required), `AXON_WEB_ENV` (required) and `AXON_WEB_IDP_ORIGIN` (optional), and serves `/config.json` as `{"API_BASE_URL":"…","ENV":"…"}`, the keys 04 reads.
- `30-axon-web.sh` reads three path variables, for its tests only: `AXON_WEB_ROOT` (default `/usr/share/nginx/html`), `AXON_WEB_TEMPLATE` (default `/etc/axon-web/web.conf.template`), `AXON_WEB_CONF` (default `/etc/nginx/conf.d/default.conf`).

- [ ] **Step 1: Write the failing entrypoint tests**

Source `lib.sh` and run the script with `sh`, with the path variables in a temporary folder and a template of the one line `connect-src @AXON_WEB_CONNECT_SRC@;`. Each row is a `t_case`:

| API base URL                 | ENV           | IdP origin                             | Expected                                                                                               |
| ---------------------------- | ------------- | -------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| `https://api.example.com`    | `qa`          | empty                                  | `{"API_BASE_URL":"https://api.example.com","ENV":"qa"}`; `connect-src 'self' https://api.example.com;` |
| `https://api.example.com/`   | `qa`          | empty                                  | `API_BASE_URL` without the trailing slash                                                              |
| `https://example.com/axon/`  | `production`  | empty                                  | `API_BASE_URL` `https://example.com/axon`; CSP has `https://example.com` only                          |
| `https://axongw.local:44410` | `development` | `https://axongw.local:44400`           | `connect-src 'self' https://axongw.local:44410 https://axongw.local:44400;`                            |
| `https://api.example.com`    | `qa`          | `https://id.example.com/realms/axon`   | CSP ends with `https://id.example.com;`                                                                |
| empty                        | `qa`          | empty                                  | exit 1, stderr names `AXON_WEB_API_BASE_URL`, no file written                                          |
| `https://a.example.com";x`   | `qa`          | empty                                  | exit 1, stderr names the variable, no file written                                                     |
| `ftp://a.example.com`        | `qa`          | empty                                  | exit 1                                                                                                 |
| `https://api.example.com`    | `staging`     | empty                                  | exit 1, stderr names `AXON_WEB_ENV`                                                                    |
| `https://api.example.com`    | `qa`          | `https://id.example.com; script-src *` | exit 1, stderr names `AXON_WEB_IDP_ORIGIN`                                                             |

- [ ] **Step 2: Run them and see them fail**

Run: `bash tests/scripts/run.sh web_entrypoint`. Expected: `FAIL test_web_entrypoint.sh`.

- [ ] **Step 3: Write `docker/web/30-axon-web.sh`**

POSIX `sh` (the image has BusyBox), `set -eu`. A URL is accepted when the whole value is `http://` or `https://`, then a host of `[A-Za-z0-9.-]` or a bracketed IPv6 address, an optional `:port`, and an optional path of `[A-Za-z0-9._~/-]`. Reject a value containing a newline before using `grep`, which matches line by line. Check every variable before writing any file. Fill the template with `sed "s|@AXON_WEB_CONNECT_SRC@|…|"`; the accepted characters contain no `|`, `&` or `\`.

- [ ] **Step 4: Run the tests and see them pass**

Run: `bash tests/scripts/run.sh web_entrypoint`. Expected: `1 passed, 0 skipped, 0 failed`.

- [ ] **Step 5: Write `docker/web/web.conf.template`**

```nginx
# Keyed on the status, so the 404 of a missing asset is never cached as immutable.
map "$status:$uri" $axon_cache_control {
    default                     "no-cache";
    "~^(200|206|304):/assets/"  "public, max-age=31536000, immutable";
}

server {
    listen 8082;
    listen [::]:8082;
    server_tokens off;
    root /usr/share/nginx/html;

    # Every header is set here. An add_header inside a location would drop all of these.
    add_header Cache-Control $axon_cache_control always;
    add_header Content-Security-Policy "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self'; img-src 'self' data:; connect-src @AXON_WEB_CONNECT_SRC@; frame-ancestors 'none'; base-uri 'self'; form-action 'self'" always;
    add_header X-Content-Type-Options "nosniff" always;
    add_header Referrer-Policy "no-referrer" always;

    location / {
        try_files $uri /index.html;
    }

    location = /config.json {
        try_files $uri =404;
    }

    location /assets/ {
        try_files $uri =404;
    }
}
```

- [ ] **Step 6: Write the placeholder page and `docker/web.Dockerfile`**

The page is a complete HTML document titled `axon`, saying the web client is not built yet, with no script and no external resource.

The Dockerfile starts with `# syntax=docker/dockerfile:1` and has two stages:

- `FROM scratch AS build`, copying `docker/web/placeholder/` to `/dist/`. A comment says 04 replaces this stage with the Node build and must keep the stage name and `/dist/`.
- `FROM nginx:alpine`, copying `/dist/` from `build` to `/usr/share/nginx/html/`, the template to `/etc/axon-web/`, and the script to `/docker-entrypoint.d/` with `--chmod=755`; `EXPOSE 8082`; `HEALTHCHECK --interval=5s --timeout=3s --start-period=5s --retries=5 CMD ["curl", "-fsS", "-o", "/dev/null", "http://127.0.0.1:8082/config.json"]`.

- [ ] **Step 7: Build and probe**

Run `docker build -f docker/web.Dockerfile -t axon-web:dev .`, start it on a random loopback port with qa values, and check: `/` and `/teams/x` answer 200 with `no-cache` and all three security headers; `/assets/none.js` answers 404 with `no-cache`; the container becomes `healthy`; without `AXON_WEB_API_BASE_URL` it exits 1. Remove the container.

- [ ] **Step 8: Commit** `feat(docker): add the web image with a placeholder page`

---

### Task 3: Server image

**Files:**

- Create: `docker/server.Dockerfile`
- Test: `tests/scripts/test_docker_files.sh`
- Modify: `docs/plans/2026-12-12-f2-configuration-and-http-deferred.md`

**Interfaces:**

- Produces: an image with `ENTRYPOINT ["axon"]`, `CMD ["serve"]`, user `10001:10001`, `AXON_CONFIG_DIR=/etc/axon`, ports 8080 and 8081.

- [ ] **Step 1: Write the failing static test**

In `test_docker_files.sh`, case `rust_version_matches`: the `channel` in `backend/rust-toolchain.toml` equals both the tag in `FROM rust:<version>-slim-trixie` and `RUSTUP_TOOLCHAIN` in the Dockerfile.

Run: `bash tests/scripts/run.sh docker_files`. Expected: FAIL.

- [ ] **Step 2: Write `docker/server.Dockerfile`**

Stages, in order:

- `chef`: `FROM rust:1.100.1-slim-trixie`; `ENV RUSTUP_TOOLCHAIN=1.100.1 SQLX_OFFLINE=true`. A comment explains that the variable outranks `rust-toolchain.toml`, whose `components` would otherwise make rustup download clippy and rustfmt. `cargo install cargo-chef --version 0.1.79 --locked`; `WORKDIR /src`.
- `planner` from `chef`: copy `backend/`, run `cargo chef prepare --recipe-path recipe.json`.
- `builder` from `chef`: copy only `recipe.json`; `cargo chef cook --profile dist --locked -p axon --no-default-features --features server`; copy `backend/`; `cargo build` with the same flags.
- Runtime: `debian:trixie-slim` with `ca-certificates` (`--no-install-recommends`, apt lists removed); group and user `axon`, both id 10001, no home, `nologin`; the binary from `/src/target/dist/axon` to `/usr/local/bin/`; the four committed TOML files, named one by one, to `/etc/axon/` with `--chmod=644`; `ENV AXON_CONFIG_DIR=/etc/axon`; `USER 10001:10001`; `EXPOSE 8080 8081`; `HEALTHCHECK --interval=5s --timeout=6s --start-period=30s --retries=5 CMD ["axon", "healthcheck"]` (the probe itself gives up after 5 s).

- [ ] **Step 3: Run the static test and build**

Run: `bash tests/scripts/run.sh docker_files`. Expected: PASS.
Run in the background, since a cold build takes minutes: `docker build -f docker/server.Dockerfile -t axon-server:dev .`. Expected: exit 0.

- [ ] **Step 4: Check the image**

- `docker run --rm axon-server:dev --version` prints `axon 0.1.0 (features: server)`.
- `docker run --rm axon-server:dev` exits 1 with `AXON_ENV is required in a release build`.
- `docker run --rm --entrypoint id axon-server:dev` shows uid and gid 10001.
- `docker run --rm --entrypoint ls axon-server:dev /etc/axon` lists exactly `default.toml development.toml production.toml qa.toml`.
- Add a comment line to one file in `backend/crates/server/src` and rebuild: the `cargo chef cook` layer is `CACHED`, and the `COPY` of `backend/` and the `cargo build` after it run again. A bare `touch` proves nothing, because BuildKit ignores timestamps. Remove the line; `git diff` shows the file unchanged.

- [ ] **Step 5: Mark the server-image half of the F2 entry resolved**

Record that no extra tool was needed. The mobile half stays open for 04 C5.

- [ ] **Step 6: Commit** `feat(docker): add the server image`

---

### Task 4: QA and production overlays

**Files:**

- Create: `docker/docker-compose.qa.yml`, `docker/docker-compose.production.yml`, `deploy/env/qa.env.example`, `deploy/env/production.env.example`, `tests/scripts/fixtures/build-restore.sh`, `tests/scripts/fixtures/build-restore.ps1`
- Modify: `compose.sh`, `compose.ps1`, `doctor.sh`, `doctor.ps1`, `docker/.env.example`, `backend/config/qa.toml`, `backend/config/production.toml`, `docker/ci/check.sh`, `tests/scripts/test_compose.sh`, `tests/scripts/test_doctor_vault.sh`, `tests/scripts/test_docker_files.sh`, `tests/scripts/lib.sh`, `tests/scripts/fixtures/spy-docker-env.sh`
- Test: `backend/crates/config/tests/load.rs`

**Interfaces:**

- Consumes: the two Dockerfiles, and `check.sh` from Task 1.
- Produces: `compose build <env>` exports `AXON_VERSION` and `AXON_GIT_SHA` to `docker compose`. `compose up qa|production` runs `up -d --wait --no-build`.
- `AXON_VERSION`: the `[workspace.package]` version in `backend/Cargo.toml`, or `unversioned` when the file or the version is missing. The build still runs.
- `AXON_GIT_SHA`: the first 12 characters of the commit, or `unknown` without Git or outside a checkout. It gains `-dirty` when a build input differs from the commit, untracked files included, because the build copies those too (an untracked migration would otherwise ship under a clean SHA). Use `git status --porcelain --untracked-files=normal -- backend web docker/web docker/server.Dockerfile docker/web.Dockerfile .dockerignore`. Do not use `git diff-index`: it reports a file whose timestamp alone changed.

**Images:**

| Environment | `image`                                           | Extra `build.tags`                                                                                                                                                                                                   |
| ----------- | ------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| qa          | `axon-server:qa`, `axon-web:qa`                   | `<name>:${AXON_VERSION:-unversioned}` and `<name>:${AXON_GIT_SHA:-unknown}`                                                                                                                                          |
| production  | `${AXON_SERVER_IMAGE:?…}`, `${AXON_WEB_IMAGE:?…}` | none, so a laptop rebuild moves only the tag the operator named. It does move that one, a `<git-sha>` tag included, so `build production` is for a laptop, with a name used nowhere else such as `axon-server:local` |

`axon-api` carries the `build:` block; `axon-worker` uses the same image without one.

- [ ] **Step 1: Write the failing script tests**

In `test_compose.sh`:

- `up qa` and `up production` log `up -d --wait --no-build`; development logs stay as they are.
- New case `build_exports_version_and_sha`: seed `backend/Cargo.toml` with workspace version `9.8.7` and make the sandbox a Git repository with one commit, made with `git -c user.name=axon-test -c user.email=axon-test@example.com -c commit.gpgsign=false commit`, since a CI runner has no Git identity and the commit would fail. With the spy, `compose build qa` shows `AXON_VERSION=9.8.7` and `AXON_GIT_SHA=<12 hex>` in both halves; after modifying a tracked file in `backend/`, and after adding an untracked one there, `<12 hex>-dirty`; after changing only `docs/`, no suffix; without `.git`, `unknown`; without `backend/Cargo.toml`, `unversioned` and exit 0.
- New case `build_restores_the_callers_variables`, through the new `build-restore` fixture pair, since `twin compose` ends the process before anything could be observed. Each half runs the sandbox's `compose build qa` as a child script (`& …/compose.ps1 build qa` in PowerShell, which keeps the process), then prints `AFTER_VERSION` and `AFTER_SHA`, or `__UNSET__`. With the caller's own values set (`TWIN_ENV_AXON_VERSION`, `TWIN_ENV_AXON_GIT_SHA`), the spy shows the build's values and the `AFTER_` lines the caller's; with neither set, both are `__UNSET__`.

Add `AXON_VERSION` and `AXON_GIT_SHA` lines to `spy-docker-env.sh`, and unset both in `twin_prepare_env` (`lib.sh`), so a developer's own values never reach a test.

In `test_doctor_vault.sh`, extend `deployment_matrix`:

- `AXON__AUTH__MODE=api_key` with no issuer, audience or client id passes, for qa and production.
- Mode absent, blank and `oidc` all still require the issuer, the audiences and one client id.
- `api_key` mode still requires the URLs, the trusted proxy and, in production, the images.
- Any other mode fails; the row names the variable and both accepted values, and does not repeat the value given.

- [ ] **Step 2: Write the failing parity test**

In `test_docker_files.sh`, case `deployment_variables_agree`, for qa and production:

- The `${VAR:?` names in the overlay, without `AXON_ENV`, equal the names `doctor.sh` and `doctor.ps1` require for that environment in `api_key` mode, which are the ones both modes need. The names `doctor` adds in `oidc` mode all appear in the overlay as `${VAR:-}`.
- All `${VAR` names in the two overlays, without `AXON_ENV`, `AXON_VERSION` and `AXON_GIT_SHA`, equal the keys in `docker/.env.example`.

- [ ] **Step 3: Write the failing resolution check**

In `docker/ci/check.sh`, add `check_config`. In a temporary folder, copy the three compose files into `docker/` and write a `docker/.env` with every setting filled. Unset every `AXON_*` variable, set `AXON_ENV`, and run `docker compose -f docker/docker-compose.yml -f docker/docker-compose.<env>.yml config --no-env-resolution`:

- It resolves with no vault present.
- The output has exactly two `published:` lines (8080 and 8082), each with `host_ip: 127.0.0.1`, and three `stop_grace_period: 40s`.
- For each required variable in turn, blanking it makes the command fail with an error naming that variable.
- With every optional variable blank, it resolves.
- With `AXON__AUTH__MODE` blank, the output has `AXON__AUTH__MODE: oidc` for both server services; with `api_key` and every OIDC variable blank, it resolves with `api_key`.

Run `bash tests/scripts/run.sh compose`, `bash tests/scripts/run.sh docker_files` and `bash docker/ci/check.sh config` together. Expected: all fail.

- [ ] **Step 4: Write the two overlays**

`axon-api` and `axon-worker` share one YAML anchor for their environment:

- Fixed: `AXON_ENV` (the literal environment name) and `AXON__DATABASE__URL: postgres://axon-postgres:5432/axon`. `AXON_ROLE` differs per service.
- Required: `AXON__SERVER__PUBLIC_URL`, `AXON__SERVER__WEB_URL`, `AXON__SERVER__TRUSTED_PROXIES`.
- Mode: `AXON__AUTH__MODE: ${AXON__AUTH__MODE:-oidc}`.
- Required in `oidc` mode only, so passed as `${VAR:-}`: `AXON__AUTH__OIDC__ISSUER`, `AXON__AUTH__OIDC__AUDIENCES` and one of the three client ids. The server already refuses to start without them in `oidc` mode (`crates/config/src/validate.rs`).
- Optional: `AXON__SERVER__CORS__ALLOWED_ORIGINS`, the three client ids, `AXON__AUTH__BOOTSTRAP__ADMIN_EMAIL`, `AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT`.

Both wait for `axon-postgres` to be healthy. `axon-web` gets `AXON_WEB_ENV` (literal), `AXON_WEB_API_BASE_URL` (required) and `AXON_WEB_IDP_ORIGIN` (optional). In both files the overlay gives `axon-postgres` `restart: unless-stopped`, or a host reboot would bring the services back without their database. Error text: `<VAR> must be set in docker/.env`.

- [ ] **Step 5: Change `compose` and `doctor` in both halves**

Add the two exports to `build`, scoped to that one call, and `--no-build` to `up` outside development. Help text, both halves: `up` says qa and production use images that already exist; `build` says it tags qa images with the version and the Git commit, and that `build production` replaces the images `AXON_SERVER_IMAGE` and `AXON_WEB_IMAGE` name, so it never runs on a deployment host; both halves also say that every qa and production command needs the settings of `docker/.env`. Keep the description column at 27.

In `doctor`'s `deployment` check, read `AXON__AUTH__MODE` like the other settings (process environment first, then `docker/.env`; blank means `oidc`). Require the issuer, the audiences and a client id only in `oidc` mode, and fail on a value other than `oidc` and `api_key`.

- [ ] **Step 6: Update `docker/.env.example` and the two TOML headers**

Say that `./compose.sh build qa` also tags `axon-server:<version>` and `axon-server:<git-sha>` (and `axon-web`), that `up` never builds, and that every qa and production command, `build` included, needs the required settings. Production pins a `<git-sha>` tag without `-dirty`, or a registry image by digest or release tag. It never pins the local `<version>` tag: the version does not change between releases, so the next `build qa` moves that tag, and `up production` on the same host would run an image nobody promoted. `build production` moves the pinned tag in the same way, whatever is checked out: never run it on a deployment host, and to reproduce production on a laptop name the images `axon-server:local` and `axon-web:local` first. Replace the current `axon-server:1.2.3` example accordingly. Add `AXON__AUTH__MODE=oidc` above the OIDC block: `api_key` serves one local user with the key in the vault's `axon.env` and needs no identity provider. Mark the issuer, the audiences and the client ids as required in `oidc` mode only.

Correct the header comments of `backend/config/qa.toml` and `backend/config/production.toml` in the same way: the issuer, the audiences, a client id and the bootstrap rule are needed in `oidc` mode only, and `AXON__AUTH__MODE=api_key` needs `AXON__AUTH__API_KEY` instead. Only comments change.

- [ ] **Step 7: Run the checks from Step 3 again.** Expected: all pass. Also run `bash tests/scripts/run.sh doctor_vault` and `bash tests/scripts/run.sh bash32`.

- [ ] **Step 8: Write the failing test for the examples without Compose**

In `load.rs`, `deploy_env_examples_are_complete`, for `qa` and `production`: parse `deploy/env/<env>.env.example` with `dotenvy`, replace `AXON_CONFIG_DIR` with the test directory, remove `AXON_SECRETS_FILE`, and add the database username, password and `crypto.keys` from `base_vars`.

- As committed, loading fails, and the issues are exactly for `server.public_url`, `server.web_url`, `auth.oidc.issuer`, `auth.oidc.audiences` and `auth.oidc.web_client_id`.
- With those five filled in, it loads, both binds are loopback, and `trusted_proxies` is `127.0.0.1/32`.
- With `AXON__AUTH__MODE=api_key`, an `AXON__AUTH__API_KEY` of the right shape and only the two URLs filled in, it loads.

Run: `cargo test -p axon-config --test load deploy_env_examples`. Expected: FAIL, file not found.

- [ ] **Step 9: Write the two example files**

Plain `KEY=value` with no quotes, readable by both systemd's `EnvironmentFile` and a shell. The header says to copy it to the git-ignored `deploy/env/<env>.env`, that secrets stay in the file `AXON_SECRETS_FILE` names, and that the web container's settings are not here.

Set: `AXON_ENV=<env>`, `AXON_ROLE=all`, `AXON_CONFIG_DIR=/etc/axon`, `AXON_SECRETS_FILE=/etc/axon/axon.env`, `AXON__SERVER__API_BIND=127.0.0.1:8080`, `AXON__SERVER__WORKER_BIND=127.0.0.1:8081` (the environment's TOML binds `0.0.0.0`, which is right only inside a container), `AXON__SERVER__TRUSTED_PROXIES=127.0.0.1/32` (the proxy on the same host), `AXON__DATABASE__URL=postgres://127.0.0.1:5432/axon`, `AXON__AUTH__MODE=oidc` (written out so the operator sees the choice; a blank mode counts as unset and `default.toml` supplies `oidc`). Leave blank the same required and optional server settings as `docker/.env.example`.

- [ ] **Step 10: Run the test and see it pass**, then `cargo fmt --check` and `cargo clippy -p axon-config --all-targets -- -D warnings`.

- [ ] **Step 11: Commit** `feat(docker): add the qa and production stacks`

---

### Task 5: Smoke stack

**Files:**

- Create: `docker/ci/docker-compose.smoke.yml`, `docker/ci/smoke.sh`, `docker/ci/oidc/mappings/discovery.json`, `docker/ci/oidc/mappings/jwks.json`

**Interfaces:**

- Produces: `bash docker/ci/smoke.sh [--no-build]`. It builds `axon-server:smoke` and `axon-web:smoke` unless told not to, starts the stack, checks it and always removes it. I7's `docker` job calls it.

- [ ] **Step 1: Write `smoke.sh` first**

`docker compose build`, then `up -d --wait --no-build`, as two commands: `axon-worker` has no `build:` block and needs the finished image. Read the random ports with `docker compose port`. Checks, each printing `ok` or `FAIL`:

- API and worker: `/health` and `/ready` answer 200.
- API: `/api/v1/auth/config` contains `"issuer":"http://axon-oidc:8080"`.
- Web: `/config.json` is exactly `{"API_BASE_URL":"http://127.0.0.1:8080","ENV":"development"}`; `/` and `/teams/x` answer 200 with `Cache-Control: no-cache` and a CSP containing `connect-src 'self' http://127.0.0.1:8080 http://axon-oidc:8080;`; `/assets/missing.js` answers 404 with `no-cache`.
- `docker compose stop axon-api axon-worker` leaves both with exit code 0.

On any failure print `docker compose logs --no-color`. An `EXIT` trap runs `down --volumes --remove-orphans`. Exit 1 if any check failed. Run every check rather than stopping at the first failure.

Run it. Expected: it fails, because the compose file is missing.

- [ ] **Step 2: Write the issuer mappings**

- `discovery.json`: `GET /.well-known/openid-configuration` returns `issuer` `http://axon-oidc:8080` and `authorization_endpoint`, `token_endpoint` and `jwks_uri` (`/jwks`) under it.
- `jwks.json`: `GET /jwks` returns one RSA 2048 signing key: `kty` `RSA`, `use` `sig`, `alg` `RS256`, `kid` `axon-smoke`, `e` `AQAB`, and `n`. Generate the key with OpenSSL in the scratch folder, take the base64url modulus, and delete the private key at once. Only the public key is committed.

- [ ] **Step 3: Write `docker-compose.smoke.yml`**

Services `axon-postgres` (`postgres:18`, data on `tmpfs`), `axon-oidc` (`wiremock/wiremock:3.13.2`, `./oidc` mounted read-only at `/home/wiremock`, healthcheck on `/jwks`), `axon-api`, `axon-worker` and `axon-web`. Ports: `127.0.0.1::8080`, `127.0.0.1::8081`, `127.0.0.1::8082`.

Server environment: `AXON_ENV=development`, `AXON__SERVER__TLS__ENABLED=false`, binds `0.0.0.0:8080` and `0.0.0.0:8081`, `AXON__HTTP__EXTRA_CA_FILES` and `AXON__SERVER__TRUSTED_PROXIES` empty, `AXON__DATABASE__URL=postgres://axon-postgres:5432/axon`, `AXON__SERVER__PUBLIC_URL=http://127.0.0.1:8080`, `AXON__SERVER__WEB_URL=http://127.0.0.1:8082`, issuer `http://axon-oidc:8080`, audience `axon-smoke`, web client id `axon-smoke-web`. Inline secrets: user `postgres`, password `smoke-only`, `AXON__CRYPTO__KEYS=v1:YXhvbi1zbW9rZS1vbmx5LXRocm93YXdheS1rZXktISE=` (the text `axon-smoke-only-throwaway-key-!!`). A comment says they are throwaway values used nowhere else.

- [ ] **Step 4: Run it and see it pass**

Run: `bash docker/ci/smoke.sh`. Expected: every line `ok`, exit 0. With cached images the stack takes about 10 seconds. `docker ps -a` and `docker volume ls` then show nothing from `axon-smoke`.

- [ ] **Step 5: Prove it can fail**

Temporarily point `jwks_uri` at `/nope` and run `bash docker/ci/smoke.sh --no-build`. Expected: the API `/ready` check fails, logs are printed, exit 1, and the stack is gone. Restore the file.

- [ ] **Step 6: Commit** `test(docker): add the smoke stack`

---

### Task 6: Live exit gate and documentation

**Files:**

- Modify: `docs/contracts/01. Vision and architecture.md`, `docs/contracts/03. Infrastructure and tooling.md`, `AGENTS.md`, `README.md`
- Create: `docs/plans/2026-12-24-i6-images-qa-and-production-verification.md`

- [ ] **Step 1: Development exit**

If any `axon-*` container already exists, stop and ask the user. Otherwise run `./compose.sh build`, then `./compose.sh up --app`. With `curl --cacert docker/shared/nginx/certs/axon-dev-ca.crt --resolve axongw.local:<port>:127.0.0.1` (on Windows also `--ssl-revoke-best-effort`, as in `doctor.sh`: Schannel otherwise refuses the dev CA, which has no revocation list) check: `/health` and `/ready` on 44410 and 44411 answer 200; 44415 serves the placeholder page, and its `/config.json` has `https://axongw.local:44410`. If the server refuses to start because the applied migration's checksum differs, the existing `axon-development-pgdata` is older than the migration: stop and ask the user, and never run `db drop` for them. Then run `./compose.sh down`, **without** `--volumes`: the development data stays.

- [ ] **Step 2: QA rehearsal**

Continue only if `docker volume ls` shows no `axon-qa-pgdata` and `docker/.env` does not exist; otherwise record the reason and skip. Export the settings as process variables first, with issuer `https://idp.invalid` and a bootstrap email, because `build` needs them too. Then run `./compose.sh build qa` and `./compose.sh up qa`. Check:

- All services are healthy. API `/health` on `127.0.0.1:8080` answers 200, and `/ready` answers 503, because the issuer does not exist.
- `docker port` shows nothing for the worker and Postgres.
- `axon-server` and `axon-web` each have the tags `qa`, `<version>` and `<git-sha>`.

Next, `api_key` mode: set `AXON__AUTH__MODE=api_key`, blank the issuer, the audiences, the client ids and the bootstrap email, and run `./compose.sh up qa` again. `/ready` answers 200 with no identity provider, and `GET /api/v1/auth/config` reports the `api_key` mode. Do not read or send the key itself.

Then, with the same variables still set (Compose resolves the file for `down` too), run `./compose.sh down qa --volumes --force`, which removes only the volume this step created, with the rehearsal's database in it.

- [ ] **Step 3: Production refusals**

`./compose.sh config production` without settings exits non-zero and names a variable. With every setting given and `AXON_SERVER_IMAGE=axon-server:no-such-tag`, `./compose.sh up production` fails with `No such image` or a pull error, and `docker images` shows no such tag. Afterward, with the same variables, remove what it created (`./compose.sh down production --volumes --force`, typing `production`), only if no `axon-production-pgdata` volume existed before.

- [ ] **Step 4: Update the contracts**

- 03 Files: add `docker/web/`; name `check.sh` beside `smoke.sh` in `ci/`.
- 03 QA and production (its auth-mode text is already current): `up` never builds outside development, and why; qa image names and tags; both exports of `compose build`, with their fallbacks and what `-dirty` covers; every qa and production command needs the required settings; production pins a clean `<git-sha>` tag or a registry image, never the local `<version>` tag; `build production` replaces the pinned tag, so it is for a laptop with `:local` names, never for a deployment host.
- 03 Images: `.dockerignore` is an allowlist, and why `!ref` forces that; the secret file types it excludes inside the allowed folders; the tags row; `ENTRYPOINT` and user id; the `build` stage 04 replaces.
- 03 CI, `docker` job: it runs `docker/ci/check.sh` too, and `smoke.sh` builds the images.
- 03 I6: `deploy/env/` covers qa and production, with the reason.
- 03 Repository files, `.gitattributes`: `*.template`, `.dockerignore` and `*.env.example`.
- 01 Repository layout: add `web/` to the `docker/` line.

- [ ] **Step 5: Update `AGENTS.md` and `README.md`**

AGENTS: the commands `bash docker/ci/check.sh` and `bash docker/ci/smoke.sh`; `compose build` before `up` in qa and production; a rule that a new build input must be allowed in `.dockerignore`. README: add `deploy/` to the layout and "images" to the `docker/` line. No status or progress wording. `docs/deployment.md` stays with I8.

- [ ] **Step 6: Write the verification file**

One human entry, as the contract asks: on a machine with an unpacked vault, a certificate and a `local.toml`, build a throwaway image that copies the whole context and list its files; none of the paths `.dockerignore` keeps out may appear. Give the commands, using `docker build -f - -t axon-context-check .` with `FROM busybox` and `COPY . /ctx`, then `docker run --rm axon-context-check find /ctx -type f`, then `docker rmi axon-context-check`. **Why an agent cannot:** the contract reserves the check of real secret files for a person; `check.sh` covers the same paths with decoys. **Trigger:** I6 exit.

- [ ] **Step 7: Final checks**

Run together: `bash tests/scripts/run.sh compose`, `… docker_files`, `… web_entrypoint`, `… doctor`, `… bash32`, and `bash docker/ci/check.sh`. Then `bash docker/ci/smoke.sh`. Check that `git ls-files -s '*.sh'` shows `100755` everywhere. No full Rust suite: only one test file in `axon-config` changed.

- [ ] **Step 8: Commit** `docs: record the I6 images, stacks and exit gate`

Fix every review finding on this branch. Anything that truly cannot be fixed goes to `2026-12-24-i6-images-qa-and-production-deferred.md`, with its reason and trigger.

## Out of scope

- `.github/workflows/ci.yml` and the separate `axon-server` test invocation: I7.
- `docs/deployment.md`, `docs/configuration.md`, `docs/scripts.md` and the scripts skill: I8.
- The Node build stage of `web.Dockerfile`: 04 C2.
- Publishing images to a registry: the contract that makes the first release.

## Execution record

The execution did not record its own gate results, and the step boxes above were not ticked. This record comes from the review of 2026-12-24, which covered `0c1592e..0a98676` and added the fixes below on top of it. Tools: Docker 29.10.2, Rust 1.100.1, PowerShell 7 and Git Bash on Windows 11.

**Found and fixed:**

- `smoke.sh` relied on the compose file's `name:`, which an exported `COMPOSE_PROJECT_NAME` outranks, so its cleanup could remove another project's containers and volumes. It now passes `-p axon-smoke`.
- The web image listened on `[::]:8082`, so nginx refused to start on a host whose kernel has IPv6 disabled. It now listens on IPv4 only.
- `compose build` gave a clean `<git-sha>` tag when `git status` itself failed. Both halves now add `-dirty`.
- `doctor`'s `deployment` check read `docker/.env` differently from Compose (first duplicate, inline comments, trailing spaces). Both halves now follow Compose's rules.
- `check.sh` left its context folder in the temporary directory.
- The command in the verification file failed in Git Bash, which rewrites `/ctx` to a Windows path.

The first five have regression tests that failed before the fix.

**Results with the fixes:**

- Script tests, both halves: every case of `compose`, `docker_files`, `web_entrypoint`, `doctor` (all three files) and `bash32` passed, most of them run one process per case.
- `bash docker/ci/check.sh`: `ok context`, `ok config-qa`, `ok config-production`, and no temporary folder left.
- `bash docker/ci/smoke.sh`, with `COMPOSE_PROJECT_NAME=other` exported: all 11 checks `ok`, exit 0, no container left. The web image also became healthy with IPv6 sockets blocked.

**Results at `0a98676`, before the fixes:**

- `cargo test -p axon-config --test load deploy_env_examples`: passed.
- Server image: `axon 0.1.0 (features: server)`; exit 1 without `AXON_ENV`; uid and gid 10001; exactly the four TOML files in `/etc/axon`.
- QA rehearsal, in a scratch clone with a decoy vault and the existing `axon-server:qa` and `axon-web:qa` images: all services healthy, and the worker and Postgres publish nothing. In `oidc` mode with an unreachable issuer, `/health` answered 200 and `/ready` 503. In `api_key` mode with no OIDC setting, `/ready` answered 200 and `/api/v1/auth/config` reported `api_key`.
- Production: `config` without settings exited 1 and named the variables. `up` with an image tag that does not exist failed with `No such image` and built nothing.

**Not observed by the review:**

- Task 6 Step 1, the development exit (`compose up --app` on 44410, 44411 and 44415).
- `compose build qa` itself. The images carry the tags `qa`, `0.1.0` and `35309c6a75b6-dirty`, so it ran before `54c94df` was committed.
