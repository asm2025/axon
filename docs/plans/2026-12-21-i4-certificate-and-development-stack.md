# I4: Certificate and Development Stack Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver the `cert` operator script (`cert.{sh,ps1}`), the OpenSSL and certificate-directory helpers in `scripts/lib/common.{sh,ps1}`, the rest of the development Docker Compose stack (Zitadel v4, Login V2, nginx TLS front doors, and the `app` profile in `docker/docker-compose.development.yml`), the nginx configs (`docker/shared/nginx/{nginx,infra,app}.conf`), Zitadel first-instance setup (`docker/zitadel/steps.yaml`), and `cargo xtask zitadel-bootstrap` (over `axon-http`), so a developer can generate and trust a dev certificate, bring up `https://axongw.local:44400`, and populate `backend/config/local.toml` idempotently.

**Architecture:** `scripts/lib/common.{sh,ps1}` gain `axon_cert_dir` / `Get-AxonCertDir` and `axon_find_openssl` / `Find-AxonOpenSsl` (finding Git for Windows' OpenSSL automatically on Windows). `cert.{sh,ps1}` generates an idempotent dev CA (`axon-dev-ca.{crt,key}`) and server certificate (`axongw.local.{crt,key,pfx}`, SAN `DNS:axongw.local, DNS:*.axongw.local, IP:127.0.0.1, IP:::1`, `extendedKeyUsage = serverAuth`, 800-day validity `<= 825`) via a temporary OpenSSL config in `!tmp/cert-work/`, and trusts the CA in the OS root store (plus Linux NSS `~/.pki/nssdb` when available). `docker/docker-compose.development.yml` adds Zitadel v4 (`axon-zitadel`, `start-from-init --masterkeyFromEnv`), its standalone Login V2 container (`axon-zitadel-login`), a named volume for the login-client PAT so no secret lands in git (made writable for Zitadel's non-root user by a one-shot `axon-zitadel-volume-init` service), and `axon-nginx-infra` on `44400` with the `axongw.local` network alias so both host and containerized `axon-server` reach the exact same issuer URL; the `app` profile defines `axon-server`, `axon-web`, and `axon-nginx-app` at fixed IP `172.31.0.250`, outside the network's dynamic `ip_range`. `cargo xtask zitadel-bootstrap` signs an RS256 JWT profile assertion from `docker/zitadel/machinekey/axon-bootstrap.json`, calls Zitadel strictly through `axon-http` (trusting `axon-dev-ca.crt` via `extra_ca_files`), idempotently creates project `axon`, apps `axon-web`, `axon-app`, `axon-cli`, and seed user `member@axongw.local`, and writes `backend/config/local.toml` through `toml_edit`, setting only the keys it owns and preserving user-edited keys and `[auth.bootstrap]` (Zitadel's project audience scope goes into `auth.oidc.scopes` only if Task 4's live check shows tokens lack the project id in `aud` without it).

**Tech Stack:** Bash 3.2 (macOS floor; Git Bash and Linux in practice), PowerShell 7, OpenSSL 3, Docker Compose v2, Zitadel v4 (`ghcr.io/zitadel/zitadel`, `ghcr.io/zitadel/zitadel-login`), nginx (`nginx:alpine`), Rust (edition 2024, `xtask` over `axon-http`, `jsonwebtoken`, `secrecy`, `tokio`, `toml_edit`).

**Spec:** `docs/contracts/03. Infrastructure and tooling.md`: phase I4, [Docker](../contracts/03.%20Infrastructure%20and%20tooling.md#docker) (files, development, Zitadel bootstrap), [TLS certificate](../contracts/03.%20Infrastructure%20and%20tooling.md#tls-certificate), [Operator scripts](../contracts/03.%20Infrastructure%20and%20tooling.md#operator-scripts) (`cert` row, rules every script keeps, shared library and tests), [Risks and checks at phase start](../contracts/03.%20Infrastructure%20and%20tooling.md#risks-and-checks-at-phase-start) (Zitadel, OpenSSL, Git Bash path conversion). `docs/contracts/02. Foundation.md`: [Environments and configuration](../contracts/02.%20Foundation.md#environments-and-configuration) (`local.toml`, `extra_ca_files`, `auth.oidc`, `auth.bootstrap`), [`axon-http`](../contracts/02.%20Foundation.md#axon-http), [`xtask`](../contracts/02.%20Foundation.md#xtask).

**Prerequisite:** I3 is done (`1f58abc`: `compose.{sh,ps1}`, `docker/docker-compose.yml`, `docker/docker-compose.development.yml` with `axon-postgres` on 5433, and `!ref/vault/development/{postgres,axon,zitadel}.env` unpacked on this machine); 02 F2 (`axon-http`, `axon-config`) and F1–F8 are done.

**Carried-over work:** scanned every `docs/plans/*-deferred.md` and `*-verification*.md`.

- **Unblocked by I4 completion (human checks):** `docs/plans/2026-12-13-f6-api-server-and-worker-verification.md` ("The API and the worker against the dev stack", trigger: `03 I4 done`) and `docs/plans/2026-12-20-f7-client-verification.md` ("Device sign-in against the dev stack", trigger: `03 I4 done`). Both are referenced in I4's `-verification.md` (Task 5) so the human can run them together with the I4 sign-in check once I4 exits.
- **Not triggered in I4:** `f1-deferred` (unresolved `clippy.toml` path) waits for I7; `f2-deferred` (`aws-lc-sys`) waits for I6 and 04 C5; `f6-deferred` (separate `cargo test -p axon-server`) waits for I6/I7; `f8-deferred` (body limit per call) waits for contract 05; `i2-verification-deferred` waits for macOS (I8) and Linux/macOS with PowerShell (I7); `i3-deferred` (`user_changes` proxy tests on `localhost:5433`) waits for I5 `db test`. Nothing is pulled into I4 code.

## Global Constraints

- **Twins.** `cert.sh` and `cert.ps1` have the same commands, exit codes, help and tool calls apart from flag spellings (`--force` / `-Force`). Every change to `common.sh` is matched in `common.ps1` in the same commit.
- **Bash 3.2.** No associative arrays, `mapfile`/`readarray`, `${var,,}`/`${var^^}`, `declare -n`/`local -n`, `coproc`, `|&`, `&>>`, or `"${arr[@]}"` of a possibly empty array under `set -u` (use `${arr[@]+"${arr[@]}"}`). Applies to `cert.sh`, `scripts/lib/common.sh`, and everything under `tests/scripts/`.
- **PowerShell 7.** `#Requires -Version 7.0`, `Set-StrictMode -Version Latest`, `$ErrorActionPreference = 'Stop'`. Use `-LiteralPath` for all filesystem operations and Verb-Noun helper names not shadowed by built-in aliases.
- **Help layout.** Sections `USAGE`, `COMMANDS`, `OPTIONS`, `EXAMPLES`, `EXIT CODES`, `MORE`, in that order, printed to stdout with exit 0 for `help`, `-h`, `--help` or no command, with all descriptions in `COMMANDS` and `OPTIONS` aligned to one column.
- **Exit codes.** Scripts: `0` success; `1` failure or refused guard; `2` usage error. `xtask`: `0` success, `1` failure, `2` usage error.
- **No secret reaches the terminal, a command line, or git.**
  - Zitadel reads `ZITADEL_MASTERKEY` from `env_file` via `--masterkeyFromEnv`, never as `--masterkey "$ZITADEL_MASTERKEY"` in `command:`.
  - `compose config development` (with `--no-env-resolution`) prints vault files as paths and never leaks values from `postgres.env`, `axon.env`, or `zitadel.env`.
  - The Login V2 PAT lives in a named Docker volume (`axon-development-zitadel-login`), never inside a tracked directory.
  - `docker/zitadel/machinekey/` and `docker/shared/nginx/certs/*` (except `.gitkeep`) stay git-ignored.
  - In `xtask`, the machine key PEM, signed JWT assertion, and bearer access token are held in `secrecy::SecretString` and covered by redaction tests.
- **Rust standards (01 & 02).**
  - `reqwest` only through `axon-http` (enforced by `clippy.toml` and `crates/core/tests/constructor_guard.rs`).
  - No `unwrap`, `expect`, or `panic!` outside tests. `xtask` uses `anyhow`.
  - No blocking calls on runtime threads (read/write local files before entering async or via `tokio::fs`, or keep file I/O synchronous outside the Tokio runtime).
  - Every `#[instrument]` uses `skip_all`.
  - No new crate in `Cargo.lock` (`deny.toml` enforces `multiple-versions = "deny"` and license allow-lists). `xtask` reuses existing workspace crates (`axon-auth`, `axon-http`, `base64`, `jsonwebtoken`, `secrecy`, `serde`, `serde_json`, `time`, `tokio`, `url`) and adds one direct dependency, `toml_edit`, as a workspace entry `toml_edit = "0.22"`: it is already in `Cargo.lock` at 0.22.27 through `figment` -> `toml` 0.8, so `cargo deny check` stays green with no `deny.toml` change. If `cargo update` would resolve a second `toml_edit`, pin the workspace entry to the version already locked instead.
  - `reqwest` is built with `default-features = false` and without its `form` and `query` features, so `RequestBuilder::form` does not exist. Form bodies (the token request) are encoded with `url::form_urlencoded::Serializer` and sent with an explicit `Content-Type: application/x-www-form-urlencoded`, as `crates/client/src/oidc` already does. Enabling the feature is out of scope.
  - `tokio` has no features in the workspace entry; `xtask` names the ones it uses (`rt`, `macros`) in its own `Cargo.toml`.
  - One owner per concern: the PKCS#8-to-PKCS#1 unwrap that `axon-auth`'s testkit holds (`testkit/keys.rs`, `pkcs1_from_pkcs8`) moves to a public, non-test `axon_auth::keys` module, which both the testkit and `xtask` call. No second copy.
- **Script tests never touch the real machine.** Every `cert` test runs with a sandbox `HOME` per half, `AXON_SUDO` pointing at a fake, and, where a tool must be absent, a restricted `PATH` (`TWIN_PATH`) instead of the ambient one. Prepending fakes to the ambient `PATH` cannot hide a real tool (`System32\certutil.exe` on Windows; `update-ca-certificates`, NSS `certutil` or `sudo` on Linux), so no test may rely on a tool being absent from the ambient `PATH`, and no test may be able to reach a real `sudo`, `certutil`, `update-ca-certificates`, `trust` or `security`.
- **Line endings & executable bit.** LF for all `*.sh`, `*.yml`, `*.yaml`, `*.conf`, `*.sql` and extensionless fakes (`.gitattributes` enforces `eol=lf`). Every new `*.sh` and extensionless fake is staged with `git add --chmod=+x`.
- **US English & Conventional Commits.** Each commit stages only its task's **Files** list.
- On Windows, run script tests from Git Bash (`bash` in PowerShell may resolve to the WSL launcher in `System32`).

## Review Focus

- **Zitadel v4 risk checks (from Contract 03) must be verified live in Task 3 and Task 4, not assumed.** Task 3 confirms the pinned v4 image tags (`ghcr.io/zitadel/zitadel` and `ghcr.io/zitadel/zitadel-login`), Postgres 18 compatibility, whether `start-from-init` creates the `zitadel` database and `zitadel` user itself (dropping `docker/postgres/init/` if so, per Contract 03), `steps.yaml` key names, `axon-bootstrap.json` key fields, the image's user (so the init service makes the PAT volume writable for it), the Login V2 wiring variables, and nginx `grpc_pass` + `/ui/v2/login` routing on port `44400`. Task 4 Step 0 (before any test is written) pins the management API endpoints and payloads and checks whether a JWT access token of an app in project `axon` carries the project id in `aud` with or without the scope `urn:zitadel:iam:org:project:id:<project_id>:aud`; later steps confirm the device authorization grant on `axon-cli` and RFC 8252 arbitrary-port loopback redirects (`http://127.0.0.1:<port>/auth/callback`) on `axon-app` both with `devMode: true` and without it. Any discrepancy from Contract 03 is recorded in Task 5.
- **`cert gen` idempotency and macOS/iOS compliance.** Re-running `cert gen` (or `cert setup`) without `--force` must never replace an existing CA (which would break OS, browser, and Android trust). If the CA exists and only server cert files are missing, or the server certificate expires within 30 days (`openssl x509 -checkend 2592000`), it re-signs the server cert using the existing CA, so renewal never needs `--force`. If only one half of the CA exists without `--force`, it refuses with exit 1. Every generated server cert must carry `extendedKeyUsage = serverAuth`, SAN `DNS:axongw.local, DNS:*.axongw.local, IP:127.0.0.1, IP:::1`, and validity `<= 825` days (`800` days leaves margin against rounding). No `.srl` file or `!tmp/cert-work/` directory may remain after exit.
- **MSYS path conversion and OpenSSL/certutil arguments on Windows.** Passing `-subj /CN=...` to OpenSSL under Git Bash is corrupted by MSYS2 path conversion. `cert.{sh,ps1}` puts `distinguished_name` inside `!tmp/cert-work/openssl.cnf` (so no `/CN=...` argument is ever passed on the command line) and sets `MSYS_NO_PATHCONV=1` on OpenSSL and Windows `certutil` calls in `cert.sh`. `cert.sh` converts the CA path with `cygpath -w` before passing it to Windows `certutil` when `cygpath` exists (it does not in the Linux container where Task 6 runs the Bash halves with `AXON_OS=windows`).
- **`cert` help on no command vs. Contract 03 line 126.** Contract 03 says both "Each prints help for `help`, `-h`, `--help` or no command" (line 135) and "`cert` takes `setup` (the default), `gen` and `trust`" (line 126). Having `./cert.sh` with no arguments run `setup` would mutate files and attempt root-store elevation unexpectedly, and breaks parity with `vault` and `compose`. `cert.{sh,ps1}` print help on no command (exit 0), and Task 5 removes `(the default)` from line 126 so Contract 03 is internally consistent.
- **Zitadel `aud` scope in `local.toml` is a hypothesis, not a fact.** Zitadel is expected (per its reserved-scopes docs, unverified on v4.22.1) to put the project id (and the project's client ids) in the `aud` of an access token issued to an app of that project, with the scope `urn:zitadel:iam:org:project:id:<project_id>:aud` adding the id of another project. Task 4 Step 0 decodes a real access token (device flow on `axon-cli`) and settles it. Only if the project id is missing without the scope does `cargo xtask zitadel-bootstrap` write `scopes = ["openid", "profile", "email", "offline_access", "urn:zitadel:iam:org:project:id:<project_id>:aud"]` under `[auth.oidc]`, and only then does Task 5 add the note to Contract 03. Otherwise `local.toml` carries no `scopes` key and `default.toml`'s list applies. Step 0 records the outcome in this plan before the tests are written.
- **`jsonwebtoken` without `use_pem` feature.** Workspace `Cargo.toml` pins `jsonwebtoken` with `default-features = false, features = ["aws_lc_rs"]` (no `use_pem`). `xtask` decodes the PEM private key from `axon-bootstrap.json` with workspace `base64`, supporting PKCS#1 (`BEGIN RSA PRIVATE KEY`, what Zitadel writes) and PKCS#8 (`BEGIN PRIVATE KEY`, unwrapped by `axon_auth::keys::pkcs1_from_pkcs8`, moved out of the testkit so it has one owner) before passing DER to `EncodingKey::from_rsa_der`. `xtask` already depends on `axon-auth` through `axon-api`, so the direct dependency adds nothing to the build; it must not enable `axon-auth/testkit`.
- **`local.toml` update preserves user edits.** `xtask` edits the document with `toml_edit`, never by line matching. A rerun sets only the keys it owns under `[auth.oidc]` (`issuer`, `audiences`, `web_client_id`, `app_client_id`, `cli_client_id`, and `scopes` only if Step 0 requires it), keeps every other key the developer set there (`leeway`, `userinfo`, `account_url`, `[auth.oidc.claims]`), keeps comments and unrelated tables (e.g. `[log]`), and writes `[auth.bootstrap]\nadmin_email = "admin@axongw.dev"` ONLY when the parsed document has no `auth.bootstrap` table in any spelling (`[auth.bootstrap]`, `[ auth . bootstrap ]`, `[auth."bootstrap"]`, or dotted `bootstrap.admin_subject = …` under `[auth]`), so a developer's `admin_subject` (or emptied table) survives. A `local.toml` that does not parse is an error naming the file; it is never overwritten. A unit test loads the generated `local.toml` layered over `default.toml` + `development.toml` through `axon-config` to prove schema validity.
- **Zitadel writes into mounts owned by someone else.** Zitadel's image runs as a non-root user. A named volume mounted at a path the image lacks (`/login-client`) is created owned by root, so Zitadel cannot write the PAT and first-instance setup fails. A one-shot `axon-zitadel-volume-init` service (image `postgres:18`, already pulled, `user: "0"`, `entrypoint: ["chown", "<uid>:<gid>", "/login-client"]` with the UID and GID read from the Zitadel image in Task 3's pre-checks) runs first, and `axon-zitadel` waits for it with `condition: service_completed_successfully`. The bind-mounted `docker/zitadel/machinekey/` is tracked through a `.gitkeep` so it exists, owned by the developer, before Docker would create it as root. Docker Desktop (Windows, macOS) ignores bind-mount ownership; on Linux, a developer whose UID differs from Zitadel's may still be refused, which is recorded for a Linux machine in `-verification-deferred.md` (Task 5).
- **nginx keeps working when an upstream restarts.** Both nginx configs use Docker's resolver (`resolver 127.0.0.11 valid=10s ipv6=off;`) and variables in `proxy_pass` / `grpc_pass`, so a restarted `axon-zitadel`, `axon-zitadel-login`, `axon-server` or `axon-web` with a new address is found again, and `nginx -t` passes without the upstreams running.
- **The fixed address `172.31.0.250` can never be taken.** The base file's IPAM gets `ip_range: 172.31.0.0/25`, so dynamic addresses come from `.1`–`.127` and `axon-nginx-app`'s static `.250` cannot collide.
- **Published ports and the `::1` hosts entry.** Contract 03 documents `::1 axongw.local` as well as `127.0.0.1 axongw.local`, so every published port is published on both `127.0.0.1` and `[::1]`. Task 3 confirms Docker Desktop on this machine binds `[::1]`; if it cannot, the ports stay IPv4-only and Task 5 drops `::1 axongw.local` from Contract 03 and from `cert`'s hosts reminder instead, so no documented name resolves to a refused address.
- **Zitadel sends sign-in to Login V2.** `axon-zitadel` sets the Login V2 variables Zitadel's own v4 compose example sets (`ZITADEL_DEFAULTINSTANCE_FEATURES_LOGINV2_REQUIRED=true`, `ZITADEL_DEFAULTINSTANCE_FEATURES_LOGINV2_BASEURI=https://axongw.local:44400/ui/v2/login`, `ZITADEL_OIDC_DEFAULTLOGINURLV2=https://axongw.local:44400/ui/v2/login/login?authRequest=`, `ZITADEL_OIDC_DEFAULTLOGOUTURLV2=https://axongw.local:44400/ui/v2/login/logout?post_logout_redirect=`), names confirmed against v4.22.1 in Task 3, and Task 4 checks that `/oauth/v2/authorize` redirects to `/ui/v2/login/…`.
- **Re-trusting replaces the old CA.** `cert setup --force` makes a new CA; `trust` first removes any certificate named `Axon Development CA` from the store it writes to (Windows `certutil -delstore Root`, NSS `certutil -D -n`, macOS `security delete-certificate -c`; a failure because none exists is ignored), so stores do not collect stale CAs and NSS never refuses a second certificate under the same nickname. `update-ca-certificates` overwrites its file by name; p11-kit's `trust anchor --store` cannot remove an anchor it was not given, which `docs/scripts.md` (I8) documents (recorded in `-deferred.md`).
- **Compose config secret redaction across all three dev vault files.** `docker-compose.development.yml` adds `zitadel.env` and `axon.env` (in the `app` profile) alongside `postgres.env`. Task 3 and Task 6 verify `compose config development` (both halves) contains none of the secret values from `postgres.env`, `axon.env`, or `zitadel.env` (passed via `grep -Fqf -` on stdin, never as process arguments).

## Out of scope (owned elsewhere)

- `db.{sh,ps1}` and `doctor.{sh,ps1}` (including `certificate`, `certificate-trusted`, `hosts`, `identity`, `zitadel-bootstrap` checks): I5.
- `server.Dockerfile`, `web.Dockerfile`, `.dockerignore`, `docker-compose.qa.yml`, `docker-compose.production.yml`, `deploy/env/<env>.env.example`, `docker/ci/`, and running `compose up --app` against built images: I6.
- CI workflow wiring for `test_cert_*.sh` and `xtask`: I7.
- `README.md`, `docs/scripts.md`, `docs/configuration.md`, `.claude/skills/scripts/SKILL.md`: I8. (Seed credentials and hosts-entry steps are recorded in I4's `-verification.md` now and carried into `README.md` in I8.)

## File structure

```text
tests/scripts/lib.sh                                          # AXON_OPENSSL, AXON_CERT_DIR, AXON_OS, AXON_SUDO isolation; sandbox HOME; TWIN_PATH; twin_fake, twin_sysbin (Task 1)
tests/scripts/fakes/openssl, openssl.ps1                      # OpenSSL fake with AXON_FAKE_REAL_OPENSSL pass-through (Task 1)
scripts/lib/common.sh, common.ps1                             # axon_cert_dir, axon_find_openssl and PS twins (Task 1)
tests/scripts/fixtures/call-common.{sh,ps1}                   # driver ops for cert-dir and find-openssl (Task 1)
tests/scripts/test_common.sh, test_harness.sh                 # tests for new harness isolation and common helpers (Task 1)
cert.sh, cert.ps1                                             # the cert operator script: setup, gen, trust, help (Task 2)
tests/scripts/test_cert_cli.sh                                # CLI, help, guard, and cross-OS trust twin tests (Task 2)
tests/scripts/test_cert_gen.sh                                # real-OpenSSL cert generation & verification twin tests (Task 2)
docker/zitadel/steps.yaml                                     # Zitadel first-instance setup (org, admin, bootstrap machine, login client) (Task 3)
docker/zitadel/machinekey/.gitkeep                            # the bind-mount folder exists, developer-owned, before Docker would create it as root (Task 3)
.gitignore                                                    # docker/zitadel/machinekey/* + !docker/zitadel/machinekey/.gitkeep (Task 3)
docker/shared/nginx/nginx.conf                                # shared base nginx config (Task 3)
docker/shared/nginx/infra.conf                                # port 44400 TLS front door for Zitadel + Login V2 (Task 3)
docker/shared/nginx/app.conf                                  # ports 44410/44411/44415 TLS front doors for app profile (Task 3)
docker/docker-compose.yml                                     # ip_range 172.31.0.0/25 so the fixed .250 is never handed out (Task 3)
docker/docker-compose.development.yml                         # add volume init, Zitadel, Login V2, nginx-infra, and app profile (Task 3)
backend/Cargo.toml                                            # workspace entry toml_edit = "0.22" (already locked) (Task 4)
backend/crates/auth/src/keys.rs, lib.rs                       # public pkcs1_from_pkcs8, moved out of the testkit (Task 4)
backend/crates/auth/src/testkit/keys.rs                       # calls axon_auth::keys::pkcs1_from_pkcs8 (Task 4)
backend/xtask/Cargo.toml                                      # workspace deps for zitadel-bootstrap (Task 4)
backend/xtask/src/main.rs                                     # subcommand dispatch: openapi, zitadel-bootstrap (Task 4)
backend/xtask/src/zitadel.rs                                  # JWT profile auth + idempotent Zitadel API client over axon-http (Task 4)
backend/xtask/src/local_toml.rs                               # idempotent backend/config/local.toml updater (Task 4)
docs/contracts/03. Infrastructure and tooling.md              # align cert default/flags & record verified Zitadel v4 details (Task 5)
AGENTS.md                                                     # add cert script, test command, and xtask zitadel-bootstrap (Task 5)
docs/plans/2026-12-21-i4-certificate-and-development-stack-verification.md  # human I4 (+ F6/F7) live checks (Task 5)
docs/plans/2026-12-21-i4-certificate-and-development-stack-verification-deferred.md  # Linux-only human checks (Task 5)
docs/plans/2026-12-21-i4-certificate-and-development-stack-deferred.md  # I8 docs items with triggers (Task 5)
```

---

### Task 0: Commit this plan

**Files:**

- Create: `docs/plans/2026-12-21-i4-certificate-and-development-stack.md`

- [x] **Step 1: Commit**

```bash
git add docs/plans/2026-12-21-i4-certificate-and-development-stack.md
git commit -m "docs: add the I4 plan"
git status --short
```

Expected: `git status --short` prints nothing.

---

### Task 1: Harness OpenSSL/cert isolation, fake `openssl`, and `common.{sh,ps1}` helpers

**Files:**

- Modify: `tests/scripts/lib.sh`, `tests/scripts/fakes/_core.sh`, `tests/scripts/test_harness.sh`, `scripts/lib/common.sh`, `scripts/lib/common.ps1`, `tests/scripts/fixtures/call-common.sh`, `tests/scripts/fixtures/call-common.ps1`, `tests/scripts/test_common.sh`
- Create: `tests/scripts/fakes/openssl`, `tests/scripts/fakes/openssl.ps1`, `tests/scripts/fixtures/probe-env.sh`, `tests/scripts/fixtures/probe-env.ps1` (prints `HOME` and whether `certutil` is found, for the harness tests)

**Interfaces:**

- `tests/scripts/fakes/openssl` and `tests/scripts/fakes/openssl.ps1`: mirror `tests/scripts/fakes/7z` and `7z.ps1` (calls `_core.sh` with `openssl`, honoring `AXON_FAKE_REAL_OPENSSL` pass-through so `test_cert_gen.sh` logs every OpenSSL invocation and forwards it to the real binary).
- `tests/scripts/lib.sh` (`twin_run`): in both Bash and PowerShell subshells, isolate `AXON_OPENSSL`, `AXON_CERT_DIR`, `AXON_OS`, and `AXON_SUDO` (matching `AXON_7Z` / `AXON_DOCKER` / `AXON_ENV`):
  - `unset AXON_OPENSSL`; export `AXON_OPENSSL=$TWIN_AXON_OPENSSL` when `${TWIN_AXON_OPENSSL+x}` is set.
  - `unset AXON_CERT_DIR`; export `AXON_CERT_DIR=$TWIN_AXON_CERT_DIR` when `${TWIN_AXON_CERT_DIR+x}` is set.
  - `unset AXON_OS`; export `AXON_OS=$TWIN_AXON_OS` when `${TWIN_AXON_OS+x}` is set.
  - `unset AXON_SUDO`; export `AXON_SUDO=$TWIN_AXON_SUDO` when `${TWIN_AXON_SUDO+x}` is set (an empty value means "no privilege prefix").
  - Also: if `TWIN_CERT_DIR_REL` is set (a relative path under each sandbox, e.g. `custom-certs`), export `AXON_CERT_DIR="$SB_SH/$TWIN_CERT_DIR_REL"` in the Bash subshell and `AXON_CERT_DIR="$(twin_native_path "$SB_PS/$TWIN_CERT_DIR_REL")"` in the PowerShell subshell, so twin tests can test `AXON_CERT_DIR` override without both halves colliding on one directory.
  - **Sandbox `HOME`.** Every twin run creates `$T_TMP/home-sh` and `$T_TMP/home-ps` and exports `HOME="$T_TMP/home-sh"` for the Bash half and `HOME="$(twin_native_path "$T_TMP/home-ps")"` for the PowerShell half, so no script under test ever writes into the real home. `twin_norm_log` rewrites both home paths (POSIX and native spelling, either separator) to `<HOME>`, like it does for the sandboxes, so NSS `certutil -d sql:<HOME>/.pki/nssdb` logs compare equal.
  - **`TWIN_PATH`.** When set, the subshells export `PATH="$TWIN_PATH"` exactly (no fakes directory, no ambient `PATH`), so a test controls which tools exist. `twin_run` therefore runs `bash` and `pwsh` by absolute path, captured once when `lib.sh` loads (`TWIN_BASH_BIN=$BASH`, `TWIN_PWSH_BIN=$(command -v pwsh)`), never by name.
  - **`twin_fake <dir> <name>`** writes a per-test fake into `<dir>`: an extensionless Bash script that runs `tests/scripts/fakes/_core.sh <name> "$@"` and a `<name>.ps1` shim like `fakes/7z.ps1`, so both halves find it (PowerShell on Windows cannot run the extensionless file). Used for `certutil`, `sudo`, `update-ca-certificates`, `trust`, `security`, and `id`.
  - **`fakes/_core.sh` flag responses.** Today a first argument starting with `-` selects no per-subcommand file. Windows `certutil` takes its verb as a flag (`-delstore`, `-addstore`), so `_core.sh` also looks for `<name>.<flag without leading dashes>.{stdout,stderr,exit}` (e.g. `certutil.addstore.exit`) when the first argument is a flag. Only a file that exists changes anything, so existing fakes behave as before.
  - **`twin_sysbin <dir> <tool>...`** fills `<dir>` with one wrapper per named tool found on the ambient `PATH`: `#!<absolute bash>` + `exec '<absolute path of the tool>' "$@"`. It never copies an executable (an MSYS `.exe` copied out of `/usr/bin` cannot find `msys-2.0.dll`; run by absolute path it can). Tests build `TWIN_PATH="<per-test fakes>:<sysbin>"` from it with exactly the coreutils `cert.sh` and `common.sh` call; a missing one shows up as `command not found` in the half's stderr.
- `scripts/lib/common.{sh,ps1}`:

| Purpose        | Bash (`scripts/lib/common.sh`)                                                                                                                                                                                                                                                                                                               | PowerShell (`scripts/lib/common.ps1`)                                                                                                                                                                                                           |
| -------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Cert directory | `axon_cert_dir`: prints `$AXON_CERT_DIR` when non-empty, else `$AXON_DOCKER_DIR/shared/nginx/certs`                                                                                                                                                                                                                                          | `Get-AxonCertDir`: returns `$env:AXON_CERT_DIR` when non-empty, else `Join-Path $AxonDockerDir 'shared/nginx/certs'`                                                                                                                            |
| OpenSSL binary | `axon_find_openssl`: prints `$AXON_OPENSSL` when non-empty; else `command -v openssl`; else on Windows (`PROGRAMFILES` / `cygpath`) checks `$PROGRAMFILES/Git/usr/bin/openssl.exe` and `$PROGRAMFILES/Git/mingw64/bin/openssl.exe`; else `axon_err "openssl not found: install OpenSSL (or Git for Windows) or set AXON_OPENSSL"`, returns 1 | `Find-AxonOpenSsl`: same (`Application` or `ExternalScript` from `Get-Command`, then `$env:ProgramFiles/Git/usr/bin/openssl.exe` and `Git/mingw64/bin/openssl.exe`, also checking `$env:ProgramW6432` when present); returns `$null` on failure |

Extend `call-common.{sh,ps1}` with ops: `cert-dir`, `find-openssl`.

- [x] **Step 1: Create `tests/scripts/fakes/openssl` (`chmod +x`) and `openssl.ps1`, extend `call-common.{sh,ps1}`, and add failing tests to `test_harness.sh` and `test_common.sh`**

Cases to add:

- `test_harness.sh`:
  - `openssl` fake logs calls and obeys `AXON_FAKE_DIR` responses.
  - A fake called with a flag first (`certutil -addstore Root x`) uses `certutil.addstore.exit` when present and the plain `certutil.exit` otherwise.
  - `twin_run` clears ambient `AXON_OPENSSL`, `AXON_CERT_DIR`, `AXON_OS`, `AXON_SUDO` and honors `TWIN_AXON_*` and `TWIN_CERT_DIR_REL`.
  - Each half sees its own sandbox `HOME` (a fixture prints it), never the real one, and the normalized logs compare equal.
  - With `TWIN_PATH` set to a `twin_sysbin` directory without `certutil`, both halves report `certutil` absent (`command -v` / `Get-Command`) even on Windows, where `System32\certutil.exe` exists; a `twin_fake` `certutil` added to `TWIN_PATH` is found and logged by both halves.
- `test_common.sh`:
  - `cert_dir_default_and_override`: default resolves to `<sandbox>/docker/shared/nginx/certs` (compared via `canon_path`); with `TWIN_CERT_DIR_REL=alt/certs` resolves to `<sandbox>/alt/certs`.
  - `find_openssl_prefers_override`: `TWIN_AXON_OPENSSL=/some/openssl` prints `/some/openssl`; ambient `AXON_OPENSSL` is ignored and resolves to `tests/scripts/fakes/openssl(.ps1)`.
  - `find_openssl_missing_errors`: `TWIN_PATH` is a `twin_sysbin` directory holding only the coreutils `common.sh` needs (no `openssl`; `/usr/bin` and `mingw64/bin` are not on it), and `PROGRAMFILES` / `ProgramFiles` / `ProgramW6432` point at an empty temp dir; prints `openssl not found` on stderr and exits 1 in both halves. Do not use the `PATH="/usr/bin:/bin"` trick of `missing_docker_request`: Git Bash ships `openssl` in `/usr/bin`.

- [x] **Step 2: Run to see them fail**

Run (Git Bash): `bash tests/scripts/run.sh harness && bash tests/scripts/run.sh common`
Expected: FAIL on the new cases.

- [x] **Step 3: Implement `lib.sh`, `common.sh`, and `common.ps1` updates**

Keep every Bash file strictly Bash 3.2 compatible (`test_bash32.sh` verifies).

- [x] **Step 4: Verify**

Run: `bash tests/scripts/run.sh`
Expected: all files PASS, `0 failed`. Scope: the whole script suite, because `lib.sh`'s `twin_run` and `fakes/_core.sh` are used by every test file.

- [x] **Step 5: Commit**

```bash
git add --chmod=+x tests/scripts/fakes/openssl tests/scripts/fakes/_core.sh tests/scripts/lib.sh tests/scripts/test_harness.sh scripts/lib/common.sh tests/scripts/fixtures/call-common.sh tests/scripts/fixtures/probe-env.sh tests/scripts/test_common.sh
git add tests/scripts/fakes/openssl.ps1 scripts/lib/common.ps1 tests/scripts/fixtures/call-common.ps1 tests/scripts/fixtures/probe-env.ps1
git commit -m "feat(scripts): add OpenSSL and cert-dir helpers and openssl fake"
```

---

### Task 2: The `cert` operator script (`cert.{sh,ps1}`) and its tests

**Files:**

- Create: `cert.sh`, `cert.ps1`, `tests/scripts/test_cert_cli.sh`, `tests/scripts/test_cert_gen.sh`

**Interfaces:**

- Consumes: `axon_cert_dir`, `axon_find_openssl`, `axon_usage_error`, `axon_err` and their PowerShell twins (Task 1).
- PowerShell signature: `[CmdletBinding(PositionalBinding = $false)]` with `[Parameter(ValueFromRemainingArguments = $true)][string[]]$Rest`, `[switch]$Force`.

**Commands and argument rules:**

- `help`, `-h`, `--help`, or no arguments (with no `-Force`/`--force` flag): print help to stdout, exit 0. Bare `--force`/`-Force` with no command: usage error `unknown command '--force'` (`'-Force'`), exit 2.
- `gen [--force]`:
  - Uses `dir = axon_cert_dir`.
  - Files in `$dir`: CA `axon-dev-ca.crt` and `axon-dev-ca.key`; server `axongw.local.crt`, `axongw.local.key`, and `axongw.local.pfx`.
  - Idempotency (when `--force` is NOT set):
    - If all 5 files exist: run only `openssl x509 -checkend 2592000 -noout -in <dir>/axongw.local.crt`. Exit 0 (valid for 30 more days): print `certificates already exist in <dir>; pass --force to regenerate` (PS `-Force`) and exit 0 with no other OpenSSL call. Non-zero: print `server certificate expires within 30 days; re-signing it with the existing CA`, re-sign the server cert/key/pfx exactly as in the "server files missing" case below (CA untouched), and remind the developer that a running stack picks the new certificate up after `./compose.sh restart` (PS `./compose.ps1 restart`).
    - If only one of `axon-dev-ca.crt` / `axon-dev-ca.key` exists: `axon_err "incomplete CA in <dir>; pass --force to regenerate"`, exit 1.
    - If both CA files exist and one or more server files are missing: keep the existing CA untouched and generate only the server cert/key/pfx signed by it.
    - If neither CA file exists: generate CA, then server cert/key/pfx.
  - With `--force`: regenerate both CA and server cert/key/pfx.
  - OpenSSL generation (work dir `!tmp/cert-work/`, cleaned on every exit via `trap` / `try`/`finally`; `MSYS_NO_PATHCONV=1` on OpenSSL calls in Bash):
    - Write `!tmp/cert-work/ca.cnf` (`[req]` with `prompt = no`, `distinguished_name = dn`, `x509_extensions = v3_ca`; `[dn]` `CN = Axon Development CA`, `O = Axon`; `[v3_ca]` `basicConstraints = critical, CA:TRUE`, `keyUsage = critical, keyCertSign, cRLSign`, `subjectKeyIdentifier = hash`, `authorityKeyIdentifier = keyid:always,issuer`).
    - CA: `openssl req -x509 -newkey rsa:2048 -nodes -sha256 -days 3650 -config <work>/ca.cnf -keyout <work>/axon-dev-ca.key -out <work>/axon-dev-ca.crt`.
    - Write `!tmp/cert-work/server.cnf` (`[req]` with `prompt = no`, `distinguished_name = dn`, `req_extensions = v3_req`; `[dn]` `CN = axongw.local`, `O = Axon`; `[v3_req]` `basicConstraints = critical, CA:FALSE`, `keyUsage = critical, digitalSignature, keyEncipherment`, `extendedKeyUsage = serverAuth`, `subjectAltName = DNS:axongw.local, DNS:*.axongw.local, IP:127.0.0.1, IP:::1`, `subjectKeyIdentifier = hash`).
    - Server CSR + key: `openssl req -new -newkey rsa:2048 -nodes -config <work>/server.cnf -keyout <work>/axongw.local.key -out <work>/axongw.local.csr`.
    - Server cert signed by CA (validity `800` days `<= 825`, serial in `<work>/ca.srl` so no `.srl` file lands in `$dir`):
      `openssl x509 -req -in <work>/axongw.local.csr -CA <ca_crt> -CAkey <ca_key> -CAcreateserial -CAserial <work>/ca.srl -out <work>/axongw.local.crt -days 800 -sha256 -extfile <work>/server.cnf -extensions v3_req`.
    - PKCS#12 bundle (empty password via stdin, never on the command line):
      `openssl pkcs12 -export -inkey <work>/axongw.local.key -in <work>/axongw.local.crt -certfile <ca_crt> -out <work>/axongw.local.pfx -passout stdin` (piping one empty line).
    - Move generated files into `$dir` (creating `$dir` if absent). On Unix (Linux/macOS, not Windows/Git Bash), set `chmod 600` on `axon-dev-ca.key`, `axongw.local.key`, `axongw.local.pfx` and `chmod 644` on `axon-dev-ca.crt`, `axongw.local.crt`.
- `trust` (rejects `--force` with exit 2):
  - Requires `<dir>/axon-dev-ca.crt` to exist; else `axon_err "CA certificate not found: <path>; run './cert.sh gen' first"` (PS `./cert.ps1 gen`), exit 1.
  - Platform selected by `AXON_OS` (`windows`, `linux`, `macos`) when set (for twin tests), else detected (`uname -s` in Bash; `$IsWindows`/`$IsLinux`/`$IsMacOS` in PowerShell).
  - **Privilege prefix** (Linux and macOS only): `$AXON_SUDO` when the variable is set (empty means no prefix); otherwise `sudo`, unless `id -u` prints `0`. Both halves call the external `id` for that, so a twin test that leaves `AXON_SUDO` unset seeds a `twin_fake id`. Every trust test sets `TWIN_AXON_SUDO=sudo` with a `twin_fake sudo`, so the logs are the same whether the tests run as root (the `bash:3.2` container of Task 6) or not, and no real `sudo` is ever reached.
  - **Home:** `$HOME` in Bash; `$env:HOME` when set, else `$HOME`, in PowerShell (on Windows the automatic `$HOME` comes from `USERPROFILE` and would ignore the harness's sandbox).
  - Every store first removes any certificate named `Axon Development CA` (ignoring the failure when there is none), then adds the current CA, so a `--force` regeneration never leaves a stale CA trusted:
    - `windows`: `certutil -delstore Root "Axon Development CA"`, then `certutil -addstore Root <native-path-to-axon-dev-ca.crt>`. In Bash, `MSYS_NO_PATHCONV=1` on both calls and the path converted with `cygpath -w` when `cygpath` exists (it does not in the Linux container of Task 6, where the tests force `AXON_OS=windows` and the path is passed as is). If `-addstore` exits non-zero, prints a clear hint that trusting the machine Root store requires an elevated (Administrator) terminal, and exits 1.
    - `linux`:
      - System store: if `update-ca-certificates` is on `PATH`, runs `<prefix> install -m 0644 <ca_crt> /usr/local/share/ca-certificates/axon-dev-ca.crt` and `<prefix> update-ca-certificates` (the file name is fixed, so the old CA is overwritten). Else if `trust` is on `PATH`, runs `<prefix> trust anchor --store <ca_crt>` (p11-kit cannot remove an anchor it is not given; documented in I8). Else `axon_err "neither update-ca-certificates nor trust was found"`, exit 1.
      - NSS store: if `certutil` is on `PATH`, ensures `<home>/.pki/nssdb` exists (if `cert9.db` is missing, runs `certutil -d "sql:<home>/.pki/nssdb" -N --empty-password`), runs `certutil -d "sql:<home>/.pki/nssdb" -D -n "Axon Development CA"` (failure ignored), then `certutil -d "sql:<home>/.pki/nssdb" -A -t "C,," -n "Axon Development CA" -i <ca_crt>`. If `certutil` is not on `PATH`, prints a note to stdout with the exact `certutil -d sql:<home>/.pki/nssdb -A -t "C,," -n "Axon Development CA" -i <ca_crt>` command and the package that provides it (`libnss3-tools` / `nss-tools`), and mentions Firefox profiles in `docs/scripts.md`, still exiting 0.
    - `macos`: `<prefix> security delete-certificate -c "Axon Development CA" /Library/Keychains/System.keychain` (failure ignored), then `<prefix> security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain <ca_crt>`.
  - Prints a reminder of the hosts entry (`127.0.0.1 axongw.local` and `::1 axongw.local`, or only the first if Task 3 finds `[::1]` cannot be published) without modifying the hosts file.
- `setup [--force]`: runs `gen [--force]` followed by `trust`.

Help text (Bash; PowerShell replaces `./cert.sh` with `./cert.ps1` and `--force` with `-Force`; all descriptions in `COMMANDS` and `OPTIONS` aligned to column 27, matching `compose`):

```text
cert: generate and trust the development TLS certificate for axongw.local.

USAGE
  ./cert.sh <command> [options]

COMMANDS
  setup [--force]         Generate the dev CA and server certificate, then trust the CA.
  gen [--force]           Generate the dev CA and axongw.local server certificate; renew it when it expires within 30 days.
  trust                   Install the dev CA into the OS root store, replacing an older one.
  help                    Show this help.

OPTIONS
  --force                 gen, setup: replace the CA and server certificate; the new CA must be trusted again.

EXAMPLES
  ./cert.sh setup
  ./cert.sh gen
  ./cert.sh gen --force
  ./cert.sh trust

EXIT CODES
  0  success
  1  missing CA, missing tool or command failure
  2  usage error

MORE
  docs/scripts.md
```

- [x] **Step 1: Write `tests/scripts/test_cert_cli.sh` and `tests/scripts/test_cert_gen.sh` (the failing tests)**

`test_cert_cli.sh` cases:

- `help_everywhere`: `help`, `-h`, `--help`, no args -> exit 0, 6 sections in order, column alignment, normalized `PS_OUT == SH_OUT`.
- `usage_errors`: `bogus`, `--force`, `gen extra`, `gen --bogus`, `setup extra`, `trust --force`, `trust extra` -> exit 2, stderr matches `help' for usage`, empty tool log.
  Every trust case runs with `TWIN_PATH="$T_TMP/trust-bin:$T_TMP/sysbin"`: `trust-bin` holds only the `twin_fake`s the case names, `sysbin` comes from `twin_sysbin` with the coreutils `cert.sh` and `common.sh` call. So "no `certutil`" really means none, on Windows (`System32\certutil.exe`) and Linux alike, and nothing real can be run. Every case also sets `TWIN_AXON_SUDO=sudo` with a `twin_fake sudo`, and relies on the harness's sandbox `HOME`.
- `trust_missing_ca_refuses`: `cert trust` with no `axon-dev-ca.crt` -> exit 1, stderr names `gen`, no trust tool called.
- `trust_windows_calls_certutil`: `TWIN_AXON_OS=windows` with a seeded `axon-dev-ca.crt` and a fake `certutil` -> exit 0, both halves log `certutil -delstore Root Axon Development CA` then `certutil -addstore Root <path>`, stdout reminds of `127.0.0.1 axongw.local`; with `certutil.delstore.exit=1` (nothing to delete) -> still exit 0; with `certutil.addstore.exit=1` -> exit 1, stderr mentions Administrator/elevated terminal.
- `trust_linux_debian_with_and_without_nss`: `TWIN_AXON_OS=linux` with fake `update-ca-certificates` and (a) fake `certutil`: logs `sudo install …`, `sudo update-ca-certificates`, NSS `-N` (no `cert9.db` in the sandbox home), `-D -n`, `-A -t C,,` with `sql:<HOME>/.pki/nssdb`, and the real home is untouched; vs. (b) no `certutil`: exits 0 and prints the manual `certutil` command.
- `trust_linux_p11kit`: `TWIN_AXON_OS=linux` with fake `trust` (no `update-ca-certificates`) -> logs `sudo trust anchor --store <ca>`.
- `trust_linux_no_system_tool`: `TWIN_AXON_OS=linux` with neither `update-ca-certificates` nor `trust` -> exit 1, `neither update-ca-certificates nor trust was found`.
- `trust_linux_root_skips_sudo`: `TWIN_AXON_OS=linux`, `AXON_SUDO` left unset, `twin_fake id` printing `0` (`id.stdout`) -> the system-store calls are logged without `sudo`; with `id` printing `1000` -> with `sudo`.
- `trust_macos_calls_security`: `TWIN_AXON_OS=macos` with fake `security` -> logs `sudo security delete-certificate -c Axon Development CA /Library/Keychains/System.keychain` then `sudo security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain <ca>`.
- `gen_all_present_checks_expiry_only`: seeded 5 files, fake `openssl` exit 0 -> exit 0, the "already exist" message, and the log holds exactly one `openssl x509 -checkend 2592000 -noout -in <crt>` call.
- `setup_runs_gen_then_trust`: with seeded CA + server certs (so `gen` only checks expiry) and `TWIN_AXON_OS=windows` + fake `certutil`, `cert setup` succeeds and logs the `-checkend` call, then both `certutil` calls.

`test_cert_gen.sh` (resolves real OpenSSL via `axon_find_openssl`; skips with `t_skip "OpenSSL not found"` locally if missing, fails with exit 1 if `CI` is set; exports `AXON_FAKE_REAL_OPENSSL`):

- `gen_creates_valid_ca_and_server_cert`: runs `twin cert gen` with `TWIN_CERT_DIR_REL=certs`; verifies all 5 files exist, no `.srl`, no `!tmp/cert-work`; checks `openssl verify -CAfile axon-dev-ca.crt axongw.local.crt`; checks `openssl x509 -in axongw.local.crt -noout -text` has `DNS:axongw.local`, `DNS:\*\.axon\.local`, `IP Address:127.0.0.1`, `IP Address:0:0:0:0:0:0:0:1`, `TLS Web Server Authentication`, and `notAfter - notBefore <= 825` days; checks `openssl pkcs12 -in axongw.local.pfx -noout -passin pass:` exits 0; checks Unix modes (`600` on `.key`/`.pfx`, `644` on `.crt`) on non-Windows hosts.
- `gen_is_idempotent_and_preserves_ca`: re-running `twin_continue cert gen` leaves all 5 SHA-256 hashes unchanged; removing `axongw.local.*` and running `twin_continue cert gen` keeps `axon-dev-ca.crt` SHA-256 unchanged and re-signs a valid `axongw.local.crt` verified by that CA; `twin_continue cert gen --force` replaces the CA (new SHA-256) and produces a newly verified chain.
- `gen_renews_expiring_server_cert`: after a first `twin cert gen`, the test replaces `axongw.local.crt` in each half with one signed by that half's CA for 1 day (real OpenSSL, its own temp config); `twin_continue cert gen` prints the re-signing message, leaves `axon-dev-ca.crt`'s SHA-256 unchanged, and writes an `axongw.local.crt` valid for more than 30 days that verifies against the CA.
- `gen_refuses_incomplete_ca_without_force`: deleting only `axon-dev-ca.key` makes `cert gen` exit 1 (`incomplete CA`), and `cert gen --force` recovers cleanly.
- `gen_handles_spaces_and_brackets_in_path`: `TWIN_SANDBOX_TAG='repo [with] space'` -> `twin cert gen` succeeds in both halves.

- [x] **Step 2: Run to see them fail**

Run: `bash tests/scripts/run.sh cert`
Expected: FAIL (`cert.sh` missing).

- [x] **Step 3: Implement `cert.sh` and `cert.ps1`**

Keep `cert.sh` Bash 3.2 compatible (`test_bash32.sh` verifies) and match help column alignment exactly in both halves.

- [x] **Step 4: Verify**

Run: `bash tests/scripts/run.sh cert && bash tests/scripts/run.sh bash32`
Expected: `test_cert_cli.sh`, `test_cert_gen.sh` and `test_bash32.sh` PASS, `0 failed`. Scope: Task 2 adds files only; no shared harness or library code changes (the full suite runs in Task 6).

- [x] **Step 5: Commit**

```bash
git add --chmod=+x cert.sh tests/scripts/test_cert_cli.sh tests/scripts/test_cert_gen.sh
git add cert.ps1
git commit -m "feat(scripts): add the cert operator script and tests"
```

---

### Task 3: Development stack — Zitadel v4, Login V2, nginx front doors, and `app` profile

**Files:**

- Create: `docker/zitadel/steps.yaml`, `docker/shared/nginx/nginx.conf`, `docker/shared/nginx/infra.conf`, `docker/shared/nginx/app.conf`, `docker/zitadel/machinekey/.gitkeep`
- Possibly create: `docker/postgres/init/01-zitadel-db.sql` ONLY IF live verification shows `start-from-init` does not create its own database/user (expected: **not needed**, dropped per Contract 03)
- Modify: `docker/docker-compose.development.yml`, `docker/docker-compose.yml` (`ip_range`), `.gitignore` (`docker/zitadel/machinekey/` becomes `docker/zitadel/machinekey/*` + `!docker/zitadel/machinekey/.gitkeep`)

**Pre-implementation live checks (Contract 03 -> Risks and checks at phase start -> Zitadel):**

1. Confirm pinned Zitadel v4 tags: `ghcr.io/zitadel/zitadel:v4.22.1` and `ghcr.io/zitadel/zitadel-login:v4.22.1` (pull both and confirm exact digest/tag availability and healthcheck binaries inside each image: expected `/app/zitadel ready` for Zitadel and the login image's Node healthcheck script against `http://localhost:3000/ui/v2/login/healthy`).
2. Confirm `start-from-init --masterkeyFromEnv` against `postgres:18` creates the `zitadel` user (with `ZITADEL_DATABASE_POSTGRES_USER_PASSWORD` from `zitadel.env`) and `zitadel` database from `ZITADEL_DATABASE_POSTGRES_ADMIN_*`, leaving `axon` untouched. If confirmed, do NOT add `docker/postgres/init/` (per Contract 03).
3. Confirm `steps.yaml` field names in v4.22.1 (`FirstInstance.Org.Human` with `Email.Address` + `Email.Verified: true` + `PasswordChangeRequired: true`, `FirstInstance.Org.Machine` writing `/machinekey/axon-bootstrap.json`, `FirstInstance.Org.LoginClient` writing `/login-client/login-client.pat`), and that re-running after `compose down --volumes` cleanly overwrites `axon-bootstrap.json`.
4. Read the Zitadel image's user: `docker image inspect --format '{{.Config.User}}' ghcr.io/zitadel/zitadel:v4.22.1`. Write the numeric UID and GID into the `axon-zitadel-volume-init` `chown` (a name such as `zitadel` is resolved inside the image first: `docker run --rm --entrypoint id …` if the image has `id`, else the image's `/etc/passwd`).
5. Confirm the Login V2 wiring variable names for v4.22.1 against Zitadel's own v4 compose example: on Zitadel `ZITADEL_DEFAULTINSTANCE_FEATURES_LOGINV2_REQUIRED`, `ZITADEL_DEFAULTINSTANCE_FEATURES_LOGINV2_BASEURI`, `ZITADEL_OIDC_DEFAULTLOGINURLV2`, `ZITADEL_OIDC_DEFAULTLOGOUTURLV2`; on the login container `ZITADEL_API_URL`, `NEXT_PUBLIC_BASE_PATH`, `ZITADEL_SERVICE_USER_TOKEN_FILE`, `CUSTOM_REQUEST_HEADERS`. Use the names the release uses.
6. Confirm Docker Desktop on this machine can publish on `[::1]` (`docker run --rm -p "[::1]:44499:80" nginx:alpine` starts and `curl -g http://[::1]:44499/` answers). If not, publish IPv4 only and record it for Task 5 (drop `::1 axongw.local` from Contract 03 and `cert`'s reminder).

**Design of files:**

- `docker/zitadel/steps.yaml`:
  - `FirstInstance.InstanceName: "Axon"`
  - `FirstInstance.DefaultLanguage: "en"`
  - `FirstInstance.MachineKeyPath: "/machinekey/axon-bootstrap.json"`
  - `FirstInstance.LoginClientPatPath: "/login-client/login-client.pat"`
  - `FirstInstance.Org.Name: "Axon"`
  - `FirstInstance.Org.Human`:
    - `UserName: "admin@axongw.dev"`
    - `FirstName: "Axon"`, `LastName: "Admin"`
    - `Email: { Address: "admin@axongw.dev", Verified: true }`
    - `Password: "P@$$w0rd"`, `PasswordChangeRequired: true` (dev-only initial password; changed on first sign-in per Contract 03)
  - `FirstInstance.Org.Machine`:
    - `Machine: { Username: "axon-bootstrap", Name: "Axon Bootstrap" }`
    - `MachineKey: { Type: 1, ExpirationDate: "2099-01-01T00:00:00Z" }` (JSON key)
  - `FirstInstance.Org.LoginClient`:
    - `Machine: { Username: "login-client", Name: "Axon Login Client" }`
    - `Pat: { ExpirationDate: "2099-01-01T00:00:00Z" }`
      _(Verify exact YAML keys against Zitadel v4.22.1's `defaults.yaml` / `steps.yaml` schema during Step 1; Zitadel fails loudly on unknown/misnamed keys.)_
- `docker/shared/nginx/nginx.conf`:
  - Shared `worker_processes auto;`, `events`, `http` block with `server_tokens off;`, `ssl_protocols TLSv1.2 TLSv1.3;`, `resolver 127.0.0.11 valid=10s ipv6=off;` (Docker's embedded DNS), `include /etc/nginx/conf.d/*.conf;`.
- Upstreams are named through variables (`set $zitadel axon-zitadel:8080;` then `grpc_pass grpc://$zitadel;`, and likewise for every `proxy_pass`), so nginx resolves them per request through the resolver: it starts without its upstreams, `nginx -t` needs no `--add-host`, and a restarted upstream with a new address is found again. With a variable and no URI part, `proxy_pass` forwards the original request URI unchanged, which both configs rely on.
- `docker/shared/nginx/infra.conf`:
  - `server` listening on `44400 ssl` and `[::]:44400 ssl` with `http2 on;`, `server_name axongw.local;`, certs `/etc/nginx/certs/axongw.local.{crt,key}`.
  - `location /ui/v2/login` -> `proxy_pass http://$zitadel_login;` (`axon-zitadel-login:3000`) with `proxy_http_version 1.1;`, `Host $http_host`, `X-Real-IP`, `X-Forwarded-For`, `X-Forwarded-Proto https`.
  - `location /` -> `grpc_pass grpc://$zitadel;` (`axon-zitadel:8080`) with `grpc_set_header Host $http_host`, `X-Real-IP`, `X-Forwarded-For`, `X-Forwarded-Proto https`, and tuned `grpc_buffer_size` / timeouts.
- `docker/shared/nginx/app.conf` (each `server` also listens on `[::]:<port>`):
  - `server` on `44410 ssl; http2 on;` -> `proxy_pass http://$axon_api;` (`axon-server:8080`; `proxy_http_version 1.1`, `Host $http_host`, `X-Real-IP`, `X-Forwarded-For $proxy_add_x_forwarded_for`, `X-Forwarded-Proto https`, `proxy_buffering off;` on `/v1/` for future SSE streaming; passes `DELETE` bodies).
  - `server` on `44411 ssl; http2 on;` -> `proxy_pass http://$axon_worker;` (`axon-server:8081`; worker `/health` and `/ready`).
  - `server` on `44415 ssl; http2 on;` -> `proxy_pass http://$axon_web;` (`axon-web:8082`; web container).
- `docker/docker-compose.yml` (base): the `axon-net` IPAM entry gains `ip_range: 172.31.0.0/25`, so Docker hands out dynamic addresses only from `.1`–`.127` and the static `172.31.0.250` of `axon-nginx-app` can never be taken first. Subnet and gateway are unchanged.
- `docker/docker-compose.development.yml`:
  - `axon-postgres`: keeps `127.0.0.1:5433:5432`.
  - `axon-zitadel-volume-init`: `image: postgres:18` (already pulled for `axon-postgres`, so no extra image), `container_name: axon-zitadel-volume-init`, `user: "0"`, `entrypoint: ["chown", "<uid>:<gid>", "/login-client"]` (pre-check 4), mounts `zitadel-login-pat:/login-client`, `restart: "no"`, `networks: [axon-net]`. It exits 0 at once; a named volume mounted at a path the Zitadel image lacks would otherwise stay owned by root and Zitadel's non-root user could not write the PAT.
  - `axon-zitadel`: `ghcr.io/zitadel/zitadel:v4.22.1`, `container_name: axon-zitadel`, `command: ["start-from-init", "--masterkeyFromEnv", "--steps", "/config/steps.yaml", "--tlsMode", "external"]`, `env_file: ["../!ref/vault/development/zitadel.env"]`, `environment` (`ZITADEL_DATABASE_POSTGRES_HOST: axon-postgres`, `ZITADEL_DATABASE_POSTGRES_PORT: 5432`, `ZITADEL_DATABASE_POSTGRES_DATABASE: zitadel`, `ZITADEL_DATABASE_POSTGRES_USER_SSL_MODE: disable`, `ZITADEL_DATABASE_POSTGRES_ADMIN_SSL_MODE: disable`, `ZITADEL_EXTERNALDOMAIN: axongw.local`, `ZITADEL_EXTERNALPORT: 44400`, `ZITADEL_EXTERNALSECURE: "true"`, and the Login V2 wiring of pre-check 5: `ZITADEL_DEFAULTINSTANCE_FEATURES_LOGINV2_REQUIRED: "true"`, `ZITADEL_DEFAULTINSTANCE_FEATURES_LOGINV2_BASEURI: https://axongw.local:44400/ui/v2/login`, `ZITADEL_OIDC_DEFAULTLOGINURLV2: https://axongw.local:44400/ui/v2/login/login?authRequest=`, `ZITADEL_OIDC_DEFAULTLOGOUTURLV2: https://axongw.local:44400/ui/v2/login/logout?post_logout_redirect=`), mounts `./zitadel/steps.yaml:/config/steps.yaml:ro`, `./zitadel/machinekey:/machinekey`, `zitadel-login-pat:/login-client`, `depends_on: { axon-postgres: { condition: service_healthy }, axon-zitadel-volume-init: { condition: service_completed_successfully } }`, healthcheck on Zitadel readiness, `networks: [axon-net]`.
  - `axon-zitadel-login`: `ghcr.io/zitadel/zitadel-login:v4.22.1`, `container_name: axon-zitadel-login`, `environment` (`ZITADEL_API_URL: http://axon-zitadel:8080`, `NEXT_PUBLIC_BASE_PATH: /ui/v2/login`, `ZITADEL_SERVICE_USER_TOKEN_FILE: /login-client/login-client.pat`, `CUSTOM_REQUEST_HEADERS: "Host:axongw.local:44400,X-Forwarded-Proto:https"`), mounts `zitadel-login-pat:/login-client:ro`, `depends_on: { axon-zitadel: { condition: service_healthy } }`, healthcheck against port `3000`, `networks: [axon-net]`.
  - `axon-nginx-infra`: `nginx:alpine`, `container_name: axon-nginx-infra`, `ports: ["127.0.0.1:44400:44400", "[::1]:44400:44400"]` (the second only if pre-check 6 passed), mounts `./shared/nginx/nginx.conf:/etc/nginx/nginx.conf:ro`, `./shared/nginx/infra.conf:/etc/nginx/conf.d/default.conf:ro`, `./shared/nginx/certs:/etc/nginx/certs:ro`, `depends_on` (`axon-zitadel` and `axon-zitadel-login` healthy), healthcheck (checking nginx answers on 44400), `networks: { axon-net: { aliases: ["axongw.local"] } }`.
  - Named volume `zitadel-login-pat`: `name: "axon-${AXON_ENV:?AXON_ENV must be set (use ./compose.sh or ./compose.ps1)}-zitadel-login"`.
  - Profile `app`:
    - `axon-server`: `profiles: ["app"]`, `container_name: axon-server`, `image: axon-server:dev`, `build: { context: .., dockerfile: docker/server.Dockerfile }`, `env_file: ["../!ref/vault/development/axon.env"]`, `environment` (`AXON_ENV=development`, `AXON_ROLE=all`, `AXON_CONFIG_DIR=/etc/axon`, `AXON__SERVER__TLS__ENABLED=false`, `AXON__SERVER__API_BIND=0.0.0.0:8080`, `AXON__SERVER__WORKER_BIND=0.0.0.0:8081`, `AXON__DATABASE__URL=postgres://axon-postgres:5432/axon`, `AXON__SERVER__TRUSTED_PROXIES=172.31.0.250/32`, `AXON__HTTP__EXTRA_CA_FILES=/etc/axon-ca/axon-dev-ca.crt`), `volumes` (`../backend/config:/etc/axon:ro`, `./shared/nginx/certs/axon-dev-ca.crt:/etc/axon-ca/axon-dev-ca.crt:ro`). The CA is mounted outside `/etc/axon`: a mount nested in the read-only bind of `backend/config` would make Docker create `certs/` inside that host folder, which fails on a read-only bind or leaves `backend/config/certs/` on the host. `depends_on` (`axon-postgres`, `axon-nginx-infra` healthy), `networks: [axon-net]`.
    - `axon-web`: `profiles: ["app"]`, `container_name: axon-web`, `image: axon-web:dev`, `build: { context: .., dockerfile: docker/web.Dockerfile }`, `environment` (`AXON_WEB_API_BASE_URL=https://axongw.local:44410`, `AXON_WEB_ENV=development`, `AXON_WEB_IDP_ORIGIN=https://axongw.local:44400`), `networks: [axon-net]`.
    - `axon-nginx-app`: `profiles: ["app"]`, `container_name: axon-nginx-app`, `image: nginx:alpine`, `ports: ["127.0.0.1:44410:44410", "127.0.0.1:44411:44411", "127.0.0.1:44415:44415"]` plus the same three on `[::1]` if pre-check 6 passed, mounts `nginx.conf`, `app.conf`, `certs:ro`, `depends_on` (`axon-server`, `axon-web`), `networks: { axon-net: { ipv4_address: 172.31.0.250 } }`.

- [x] **Step 1: Write `steps.yaml`, nginx configs, and `docker/docker-compose.development.yml`**

Ensure LF line endings (`*.yml`, `*.yaml`, `*.conf` are `eol=lf` in `.gitattributes`).

- [x] **Step 2: Verify `compose config development` (both halves) and full vault secret redaction**

Run (Git Bash, from repo root):

```bash
check_config_redacted() {
  local cfg=$1 file key val
  printf '%s\n' "$cfg" | grep -q 'axon-zitadel' || return 1
  printf '%s\n' "$cfg" | grep -q 'axon-nginx-infra' || return 1
  printf '%s\n' "$cfg" | grep -q '172.31.0.250' || return 1
  printf '%s\n' "$cfg" | grep -q 'zitadel.env' || return 1
  for pair in \
    'postgres.env:POSTGRES_PASSWORD' \
    'axon.env:AXON__DATABASE__PASSWORD' \
    'axon.env:AXON__CRYPTO__KEYS' \
    'axon.env:AXON__AUTH__API_KEY' \
    'zitadel.env:ZITADEL_MASTERKEY' \
    'zitadel.env:ZITADEL_DATABASE_POSTGRES_USER_PASSWORD' \
    'zitadel.env:ZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD'; do
    file=${pair%%:*}
    key=${pair#*:}
    val=$(. ./scripts/lib/common.sh && axon_vault_get "!ref/vault/development/$file" "$key") || return 1
    [ -n "$val" ] || return 1
    ! printf '%s\n' "$val" | grep -Fqf - <(printf '%s\n' "$cfg") || return 1
  done
}
cfg=$(./compose.sh config development) && check_config_redacted "$cfg" && echo sh-ok
cfg=$(pwsh -NoProfile -File ./compose.ps1 config development) && check_config_redacted "$cfg" && echo ps-ok
```

Expected: `sh-ok` and `ps-ok`.

- [x] **Step 3: Live verification against Docker (`cert gen`, `compose up`, discovery, Login V2, Postgres 18, `axon-bootstrap.json`)**

Run (Git Bash):

```bash
./cert.sh gen
./compose.sh up
./compose.sh ps
# Verify discovery over TLS using the generated dev CA (works even before hosts entry / cert trust)
curl -fsS --resolve axongw.local:44400:127.0.0.1 \
  --cacert docker/shared/nginx/certs/axon-dev-ca.crt \
  https://axongw.local:44400/.well-known/openid-configuration | grep -q '"issuer":"https://axongw.local:44400"'
# Verify Login V2 responds behind nginx
curl -fsSI --resolve axongw.local:44400:127.0.0.1 \
  --cacert docker/shared/nginx/certs/axon-dev-ca.crt \
  https://axongw.local:44400/ui/v2/login/ | head -1
# Verify machinekey was written and inspect its top-level JSON keys only (never print private key!)
test -s docker/zitadel/machinekey/axon-bootstrap.json
python3 -c 'import json; print(sorted(json.load(open("docker/zitadel/machinekey/axon-bootstrap.json")).keys()))' \
  || jq -r 'keys | sort | join(",")' docker/zitadel/machinekey/axon-bootstrap.json
# Verify nginx syntax for app.conf too (variables resolve per request, so no --add-host is needed)
MSYS_NO_PATHCONV=1 docker run --rm \
  -v "$(cygpath -w "$PWD/docker/shared/nginx/nginx.conf"):/etc/nginx/nginx.conf:ro" \
  -v "$(cygpath -w "$PWD/docker/shared/nginx/app.conf"):/etc/nginx/conf.d/default.conf:ro" \
  -v "$(cygpath -w "$PWD/docker/shared/nginx/certs"):/etc/nginx/certs:ro" \
  nginx:alpine nginx -t
# Verify the fixed address lies outside the dynamic range, and the PAT volume belongs to Zitadel's user
docker network inspect axon-net --format '{{json .IPAM.Config}}'
MSYS_NO_PATHCONV=1 docker run --rm -v axon-development-zitadel-login:/v postgres:18 stat -c '%u:%g' /v
# If [::1] is published: discovery over IPv6 loopback too
curl -fsS --resolve 'axongw.local:44400:[::1]' \
  --cacert docker/shared/nginx/certs/axon-dev-ca.crt \
  https://axongw.local:44400/.well-known/openid-configuration >/dev/null && echo ipv6-ok
```

Expected: `./compose.sh up` (which waits with `--wait`) exits 0 with `axon-zitadel-volume-init` exited 0 (if `--wait` rejects the exited one-shot container on this Compose version, fix that before going on and record how in Task 5) and all four dev services (`axon-postgres`, `axon-zitadel`, `axon-zitadel-login`, `axon-nginx-infra`) healthy; discovery returns `"issuer":"https://axongw.local:44400"`; Login V2 responds (200/30x); `axon-bootstrap.json` exists with expected keys (`key`, `keyId`, `type`, `userId`); `nginx -t` passes for `app.conf`; IPAM shows `"IPRange":"172.31.0.0/25"`; the PAT volume's owner is the UID:GID of pre-check 4; `ipv6-ok` when `[::1]` is published. Verify `git status --short` shows neither `certs/*` nor `machinekey/*` (other than the tracked `.gitkeep`) as untracked, and `git check-ignore docker/zitadel/machinekey/axon-bootstrap.json` names the rule.

- [x] **Step 4: Verify restart, upstream restart, and clean volume wipe recovery**

1. `./compose.sh restart` -> services remain healthy.
2. `docker restart axon-zitadel axon-zitadel-login` alone (nginx keeps running) -> once both are healthy again, the Step 3 discovery and Login V2 `curl`s answer through the same `axon-nginx-infra` without restarting it (proves the resolver set-up).
3. `./compose.sh down development --volumes --force`, then `./compose.sh up` -> first-instance setup runs again, `axon-bootstrap.json` is rewritten, the init service chowns the new PAT volume, and all services are healthy.
4. Leave the stack running for Task 4. Verify `git ls-files --eol` shows `i/lf` for all new `*.yml`, `*.yaml`, `*.conf` files.

- [x] **Step 5: Commit**

```bash
git add docker/docker-compose.yml docker/docker-compose.development.yml docker/zitadel/steps.yaml docker/zitadel/machinekey/.gitkeep docker/shared/nginx/nginx.conf docker/shared/nginx/infra.conf docker/shared/nginx/app.conf .gitignore
# (plus docker/postgres/init/01-zitadel-db.sql only if pre-check 2 required it)
git commit -m "feat(docker): add Zitadel v4, nginx front doors and app profile to dev compose"
```

---

### Task 4: `cargo xtask zitadel-bootstrap` (over `axon-http`)

**Files:**

- Modify: `backend/Cargo.toml` (workspace entry `toml_edit = "0.22"`), `backend/Cargo.lock` (only the new edges of `xtask`; no new package), `backend/xtask/Cargo.toml`, `backend/xtask/src/main.rs`, `backend/crates/auth/src/lib.rs`, `backend/crates/auth/src/testkit/keys.rs`
- Create: `backend/crates/auth/src/keys.rs`, `backend/xtask/src/zitadel.rs`, `backend/xtask/src/local_toml.rs`

- [x] **Step 0: Pin the Zitadel API against the live stack (before any test)**

The stack from Task 3 is running and this machine's hosts file already maps `127.0.0.1 axongw.local` (if it does not, stop and ask the human to add it; do not edit the hosts file). Using the machine key (a throwaway script under `!tmp/`, never printing the key, the assertion or the token), exchange a JWT profile assertion at `/oauth/v2/token` and record in this plan, under this step:

1. Which API creates and searches projects, OIDC apps and human users on v4.22.1 (the v1 management API, e.g. `POST /management/v1/projects/_search`, `POST /management/v1/projects/{id}/apps/oidc`, or the v2 project/application/user services), with each request and response shape the code will use, including how a search by exact name is expressed and how "already exists" is reported (HTTP status and error code).
2. With a throwaway project and a native app that has the device grant: run the device flow, approving it as `admin@axongw.dev` in the browser (a human step if the agent cannot drive the browser; then ask the human to approve the code), decode the access token's payload (claims only, never print the token), and record whether `aud` holds the project id **without** the scope `urn:zitadel:iam:org:project:id:<project_id>:aud`. This decides whether `local.toml` gets a `scopes` key (Review Focus). Delete the throwaway project afterwards.
3. That `/oauth/v2/authorize` for a test app redirects to `https://axongw.local:44400/ui/v2/login/…` (Login V2 wiring).

The wiremock fixtures of Step 1 copy these recorded shapes; nothing in Step 1 may guess an endpoint.

**Step 0 recorded findings (Zitadel v4.22.1, live stack):**

1. Tokens and management API (base `https://axongw.local:44400`, form/JSON as noted):
   - `POST /oauth/v2/token` form `grant_type=urn:ietf:params:oauth:grant-type:jwt-bearer`, `scope=openid urn:zitadel:iam:org:project:id:zitadel:aud`, `assertion=<RS256 JWT kid=keyId iss=sub=userId aud=https://axongw.local:44400>` returns `{"access_token": "...", ...}`. The machine-user access token has 5 dot-separated segments (encrypted JWE), so only app JWT access tokens are decodable client-side.
   - Project search: `POST /management/v1/projects/_search` body `{"queries":[{"nameQuery":{"name":"axon","method":"TEXT_QUERY_METHOD_EQUALS"}}]}` -> `{"details":{...},"result":[{"id":"...","name":"axon",...}]}` (`result` omitted when empty). Create: `POST /management/v1/projects` body `{"name":"axon"}` -> `{"id":"..."}`; duplicate -> 409 code 6.
   - App search: `POST /management/v1/projects/{projectId}/apps/_search` body `{}` -> `{"result":[{"id":"...","name":"...","oidcConfig":{"clientId":"...", ...}}]}`. Create: `POST /management/v1/projects/{projectId}/apps/oidc` body with `name`, `redirectUris`, `postLogoutRedirectUris`, `responseTypes`, `grantTypes`, `appType`, `authMethodType`, `version:"OIDC_VERSION_1_0"`, `devMode`, `accessTokenType` -> `{"appId":"...","clientId":"..."}`. Update: `PUT /management/v1/projects/{projectId}/apps/{appId}/oidc_config` with the same fields minus `name` and `version` -> 200 `{"details":{...}}`; when nothing changed Zitadel answers 400 code 9 `FailedPrecondition` with message `No changes (COMMAND-...i)`, which the client treats as converged.
   - User search: `POST /management/v1/users/_search` body `{"queries":[{"emailQuery":{"emailAddress":"member@axongw.local","method":"TEXT_QUERY_METHOD_EQUALS"}}]}` (field is `emailAddress`, not `email`) -> `{"result":[{"id":"..."}]}`. Import: `POST /management/v1/users/human/_import` body `userName`, `profile{firstName,lastName,displayName,preferredLanguage}`, `email{email,isEmailVerified}`, `password`, `passwordChangeRequired` -> `{"userId":"..."}`; duplicate -> 409 code 6.
2. Device flow and `aud`: `POST /oauth/v2/device_authorization` form `client_id`, `scope` returns `device_code`, `user_code`, `verification_uri` (`https://axongw.local:44400/device`), `verification_uri_complete`, `expires_in`, `interval`. `GET /v2/oidc/device_authorization/{userCode}` with an `IAM_LOGIN_CLIENT` bearer token (the Login V2 PAT) returns `{"deviceAuthorizationRequest":{"id":"...","clientId":"...","appName":"...","projectName":"...","scope":[...]}}`; `POST /v2/oidc/device_authorization/{id}` body `{"session":{"sessionId":"...","sessionToken":"..."}}` with the same bearer authorizes it (a session is created by `POST /v2/sessions` with the machine-user bearer and `checks: {user:{loginName}, password:{password}}`). Polling `POST /oauth/v2/token` with `grant_type=urn:ietf:params:oauth:grant-type:device_code`, `device_code`, `client_id` returns `access_token`, `id_token`, `refresh_token`, `token_type`, `expires_in`. With the app's `accessTokenType: OIDC_TOKEN_TYPE_JWT`, the access token is a 3-segment RS256 JWT with `aud` already containing the project id **without** the scope `urn:zitadel:iam:org:project:id:<project_id>:aud`; adding that scope left `aud` unchanged. Therefore `local.toml` carries no `scopes` key and `default.toml`'s list applies.
3. `/oauth/v2/authorize` for a test app redirects 302 to `https://axongw.local:44400/ui/v2/login/login?authRequest=...` (Login V2 works with `LOGINV2_BASEURI` without a trailing slash).
4. Step 3 live checks: `POST /oauth/v2/device_authorization` for `axon-cli` returns the same six keys; a real `axon-cli` device-flow token for `member@axongw.local` (scopes `openid profile email offline_access`) has a 3-segment JWT whose `aud` contains the project id. `axon-app` accepts the ephemeral loopback redirect `http://127.0.0.1:54321/auth/callback` (and its custom scheme), and a native app with `devMode: false` also accepted that arbitrary loopback port on v4.22.1; `axon-web` accepts both registered redirects. Device `verification_uri` `/device` redirects to `/ui/login/device` (Zitadel's old login page, served by Zitadel) while `/ui/v2/login/device` serves Login V2's device page; Login V2's device route works behind nginx.

**Interfaces:**

- CLI (`backend/xtask/src/main.rs`):
  - `cargo xtask openapi [--check]` (unchanged)
  - `cargo xtask zitadel-bootstrap [--issuer <url>] [--key <path>] [--ca <path>] [--output <path>]`
    - Defaults (resolved relative to repo root, derived from `CARGO_MANIFEST_DIR/../..`):
      - `--issuer`: `https://axongw.local:44400`
      - `--key`: `docker/zitadel/machinekey/axon-bootstrap.json`
      - `--ca`: `docker/shared/nginx/certs/axon-dev-ca.crt` (added to `HttpOptions.extra_ca_files` when the file exists; explicit `--ca` fails if the file does not exist)
      - `--output`: `backend/config/local.toml`
  - Unknown command or option prints usage to stderr and exits 2.
  - `main` stays synchronous for `openapi`; `zitadel-bootstrap` reads the key file and `local.toml` synchronously, then builds a current-thread runtime (`tokio::runtime::Builder::new_current_thread().enable_all()`) for the HTTP part only, and writes `local.toml` after the runtime returns. `xtask/Cargo.toml`: `tokio = { workspace = true, features = ["rt"] }` (plus `macros` only for `#[tokio::test]` in dev-dependencies), `axon-auth`, `axon-http`, `base64`, `jsonwebtoken`, `secrecy`, `serde`, `time`, `toml_edit`, `url`; dev-dependencies `axon-config`, `aws-lc-rs`, `tempfile`, `wiremock`. None enables a `testkit` feature.
- `backend/crates/auth/src/keys.rs` (new, public, not behind `testkit`): `pub fn pkcs1_from_pkcs8(der: &[u8]) -> Result<&[u8], KeyError>` and its private `element` DER reader, moved unchanged from `testkit/keys.rs`, with `KeyError` a `thiserror` enum (`#[error("not a PKCS#8 RSA private key")] NotPkcs8`). `testkit/keys.rs` calls it and maps the error to `TestkitError::Key`; its existing tests move with the function. One owner, per 01's ownership rule.
- `backend/xtask/src/zitadel.rs`:
  - `MachineKey` struct (`user_id: String`, `key_id: String`, `key: SecretString`) with custom `Debug` that redacts `key`.
  - PEM-to-DER RSA private key decoder using workspace `base64`: accepts `-----BEGIN RSA PRIVATE KEY-----` (PKCS#1, what Zitadel writes) and `-----BEGIN PRIVATE KEY-----` (PKCS#8, unwrapped with `axon_auth::keys::pkcs1_from_pkcs8`), and returns `jsonwebtoken::EncodingKey::from_rsa_der`. Any other label is an error that names the label, never the body.
  - `sign_jwt_assertion(&MachineKey, issuer: &Url, now: OffsetDateTime) -> Result<SecretString>`: RS256 JWT with `kid = key_id`, `iss = user_id`, `sub = user_id`, `aud = normalized_issuer` (no trailing slash on host-only URL), `iat = now`, `exp = now + 300s`.
  - `ZitadelClient` holding `axon_http::HttpClient` (`RootSource::Native` + `extra_ca_files`, `user_agent = "axon-xtask"`), normalized `base_url: Url`, and `token: SecretString` (custom `Debug` redacting `token`). Every request goes through `HttpClient::send` and reads bodies via `axon_http::{error_for_status, read_json, read_text}` (zero direct `reqwest` calls).
  - Idempotent bootstrap operations (exact endpoints and payloads as Step 0 recorded them):
    1. Exchange JWT assertion at `POST /oauth/v2/token` (`grant_type=urn:ietf:params:oauth:grant-type:jwt-bearer`, `scope=openid urn:zitadel:iam:org:project:id:zitadel:aud`, `assertion=<jwt>`) -> bearer `SecretString`. The body is encoded with `url::form_urlencoded::Serializer` and sent with `Content-Type: application/x-www-form-urlencoded` (no `RequestBuilder::form`: `reqwest`'s `form` feature is off).
    2. Find or create project `axon` -> `project_id`.
    3. In project `axon`, find by name (or create; if existing, update OIDC config so reruns converge) each app and collect its `client_id`:
       - `axon-web`: `USER_AGENT`, `AUTH_METHOD_TYPE_NONE` (PKCE), `CODE`, `AUTHORIZATION_CODE` + `REFRESH_TOKEN`, `ACCESS_TOKEN_TYPE_JWT`, `devMode: false`, redirects `["https://axongw.local:44415/auth/callback", "https://axongw.local:44410/docs/oauth2-redirect.html"]`, post-logout `["https://axongw.local:44415"]`.
       - `axon-app`: `NATIVE`, `AUTH_METHOD_TYPE_NONE` (PKCE), `CODE`, `AUTHORIZATION_CODE` + `REFRESH_TOKEN`, `ACCESS_TOKEN_TYPE_JWT`, `devMode: true`, redirects `["io.github.asm2025.axon.dev:/auth/callback", "http://127.0.0.1/auth/callback"]`, post-logout `["io.github.asm2025.axon.dev:/auth/logout", "http://127.0.0.1/auth/logout"]`.
       - `axon-cli`: `NATIVE`, `AUTH_METHOD_TYPE_NONE`, `DEVICE_CODE` + `REFRESH_TOKEN` (and `CODE` response type if Zitadel requires it), `ACCESS_TOKEN_TYPE_JWT`, `devMode: false`.
    4. Find or create human user `member@axongw.local` (`givenName: "Axon"`, `familyName: "Member"`, `displayName: "Axon Member"`, verified email `member@axongw.local`, dev password `AxonDevMember1!`, `changeRequired: false`).
  - Returns `BootstrapResult { issuer, project_id, web_client_id, app_client_id, cli_client_id, created_flags }` (contains NO secrets).
- `backend/xtask/src/local_toml.rs`:
  - `render_local_toml(existing: Option<&str>, result: &BootstrapResult) -> Result<String>`, built on `toml_edit::DocumentMut` (never line matching):
    - An `existing` that does not parse is an error naming `backend/config/local.toml`; the file is left as it is.
    - Ensures the `[auth.oidc]` table and sets only the keys it owns, leaving every other key, sub-table (`[auth.oidc.claims]`) and comment as the developer wrote it:
      ```toml
      [auth.oidc]
      issuer = "https://axongw.local:44400"
      audiences = ["<project_id>"]
      web_client_id = "<web_client_id>"
      app_client_id = "<app_client_id>"
      cli_client_id = "<cli_client_id>"
      ```
      plus, ONLY if Step 0 found the project id missing from `aud` without the scope:
      ```toml
      scopes = ["openid", "profile", "email", "offline_access", "urn:zitadel:iam:org:project:id:<project_id>:aud"]
      ```
      Step 0's outcome is a constant in the code with a comment naming this plan, not a flag.
    - Preserves all other tables and comments.
    - If the parsed document has NO `auth.bootstrap` table in any spelling (`[auth.bootstrap]`, `[ auth . bootstrap ]`, `[auth."bootstrap"]`, or dotted `bootstrap.… = …` under `[auth]`), adds:
      ```toml
      [auth.bootstrap]
      admin_email = "admin@axongw.dev"
      ```
    - If `auth.bootstrap` already exists (whether `admin_subject = "..."`, `admin_email = "..."`, or empty), leaves it completely untouched.
    - Always writes LF line endings with a single trailing newline.

- [x] **Step 1: Move `pkcs1_from_pkcs8`, add dependencies to `backend/Cargo.toml` and `backend/xtask/Cargo.toml`, and write unit + wiremock tests first**

Move `pkcs1_from_pkcs8` and its tests to `axon_auth::keys` first (Step 2's `cargo test -p axon-auth` covers it). After adding `toml_edit`, `git diff backend/Cargo.lock` must show no new `[[package]]` entry.

Tests to include in `local_toml.rs` and `zitadel.rs`:

- `local_toml`:
  - `writes_fresh_file_with_oidc_and_bootstrap`: checks every owned key, `scopes` present or absent exactly as Step 0 decided, and `admin_email = "admin@axongw.dev"`.
  - `rerun_preserves_custom_bootstrap_admin_subject`: existing `[auth.bootstrap]\nadmin_subject = "sub-123"` survives unchanged while `[auth.oidc]` updates.
  - `rerun_preserves_empty_bootstrap_table_and_unrelated_sections`: existing empty `[auth.bootstrap]` and `[log]\nlevel = "trace"` survive unchanged.
  - `rerun_keeps_other_oidc_keys_and_comments`: existing `[auth.oidc]` with `userinfo = "always"`, `leeway = "90s"`, a comment, and `[auth.oidc.claims]` keeps all of them while the owned keys change.
  - `bootstrap_detected_in_every_spelling`: `[ auth . bootstrap ]`, `[auth."bootstrap"]`, and `[auth]\nbootstrap.admin_subject = "x"` each count as present (no `admin_email` added).
  - `unparsable_local_toml_is_an_error`: `[auth.oidc` returns an error naming the file, and `run_bootstrap` leaves the file byte-identical.
  - `generated_local_toml_validates_with_axon_config`: writes `default.toml` + `development.toml` + generated `local.toml` into a tempdir (with dummy cert files and vault env map) and confirms `axon_config::load` succeeds and yields the exact `issuer`, `audiences`, client ids, `scopes`, and `bootstrap.admin_email`.
- `zitadel`:
  - `pem_decoder_accepts_pkcs1_and_pkcs8`: generates an ephemeral RSA-2048 key with `aws-lc-rs`, wraps both PKCS#1 and PKCS#8 PEM, signs a JWT assertion, and verifies the JWT signature and claims (`iss`, `sub`, `aud` without trailing slash, `kid`, `exp > iat`).
  - `secrets_are_redacted_in_debug_and_errors`: checks `format!("{key:?}")`, `format!("{client:?}")`, and an HTTP 401/500 error never contain the PEM key body, the signed JWT assertion, or the bearer access token.
  - `bootstrap_creates_resources_and_is_idempotent_against_wiremock`: drives `run_bootstrap` twice against a stateful `wiremock` server (a custom `Respond` over shared state; the request and response shapes are the ones Step 0 recorded); first run creates project, 3 apps, and `member@axongw.local`, writes `local.toml`; second run finds all existing resources, issues zero duplicate create calls, and preserves an edited `[auth.bootstrap]` section.
  - `token_request_is_form_encoded`: the token call carries `Content-Type: application/x-www-form-urlencoded` and a body whose decoded pairs are `grant_type`, `scope` and `assertion`.

- [x] **Step 2: Implement `local_toml.rs`, `zitadel.rs`, and `main.rs`**

Run (in `backend/`):

```bash
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test -p xtask
cargo test -p axon-auth
cargo test -p axon-core --test constructor_guard
cargo deny check
```

Expected: all pass with zero warnings, zero `deny` issues, `constructor_guard` confirms `xtask` touches `reqwest` only through `axon-http`. (`cargo test -p axon-auth` because `keys.rs` moved out of its testkit; it needs `DATABASE_URL` for its `#[sqlx::test]` cases.)

- [x] **Step 3: Live verification against the running Zitadel v4 dev stack**

This machine's hosts file maps `127.0.0.1 axongw.local`, so run directly against `https://axongw.local:44400`.

1. Run `cargo xtask zitadel-bootstrap` (in `backend/`) -> exits 0, creates project `axon`, `axon-web`, `axon-app`, `axon-cli`, `member@axongw.local`, writes `backend/config/local.toml`.
2. Run `cargo xtask zitadel-bootstrap` a second time -> exits 0, reuses all existing IDs, produces identical `backend/config/local.toml`.
3. Verify the remaining Contract 03 Zitadel risk checks live:
   - Device authorization endpoint (`POST https://axongw.local:44400/oauth/v2/device_authorization` with `client_id=<cli_client_id>` and `scope` from `local.toml`) returns `device_code`, `user_code`, `verification_uri`.
   - `axon-app` accepts `redirect_uri=http://127.0.0.1:54321/auth/callback` (arbitrary ephemeral port) at `/oauth/v2/authorize` (and verify Zitadel's behavior on a native app with `devMode: false`, to document qa/production accurately in Task 5), and the authorize request redirects to `https://axongw.local:44400/ui/v2/login/…`.
   - Decode a real `axon-cli` device-flow access token's claims (never print the token) and confirm `aud` holds `<project_id>` with the scopes `local.toml` now lists, matching Step 0's decision.
   - `axon-web` accepts both `https://axongw.local:44415/auth/callback` and `https://axongw.local:44410/docs/oauth2-redirect.html`.
   - Native `cargo run -- serve` starts cleanly against the dev stack and `/health` + `/ready` answer 200 OK over TLS on `https://axongw.local:44410` and `https://axongw.local:44411` (with `--cacert docker/shared/nginx/certs/axon-dev-ca.crt`).
4. Remove the local untracked `backend/config/local.toml` only if desired; it is git-ignored so `git status` stays clean either way.

- [x] **Step 4: Commit**

```bash
git add backend/crates/auth/src/keys.rs backend/crates/auth/src/lib.rs backend/crates/auth/src/testkit/keys.rs
git commit -m "refactor(auth): move the PKCS#8 unwrap out of the test kit"
git add backend/Cargo.toml backend/Cargo.lock backend/xtask/Cargo.toml backend/xtask/src/main.rs backend/xtask/src/zitadel.rs backend/xtask/src/local_toml.rs
git commit -m "feat(xtask): add zitadel-bootstrap task over axon-http"
```

---

### Task 5: Align contract 03, update `AGENTS.md`, and write `-verification.md`

**Files:**

- Modify: `docs/contracts/03. Infrastructure and tooling.md`, `AGENTS.md`
- Create: `docs/plans/2026-12-21-i4-certificate-and-development-stack-verification.md`, `docs/plans/2026-12-21-i4-certificate-and-development-stack-verification-deferred.md`, `docs/plans/2026-12-21-i4-certificate-and-development-stack-deferred.md`

- [x] **Step 1: Align contract 03 with the verified findings of I4**

1. [TLS certificate](../contracts/03.%20Infrastructure%20and%20tooling.md#tls-certificate): remove `(the default)` from `` `cert` takes `setup` (the default), `gen` and `trust` `` (so every script prints help on no command, matching the Operator scripts rule), and note `--force` on `gen` and `setup` (idempotent by default so reruns preserve the trusted CA), that `gen` re-signs a server certificate expiring within 30 days with the existing CA, and that `trust` first removes an older `Axon Development CA` from the store it writes to. If Task 3 pre-check 6 failed, drop `::1 axongw.local` from the hosts entry here.
2. [Docker -> Files & Development](../contracts/03.%20Infrastructure%20and%20tooling.md#files): update for Zitadel v4's separate `axon-zitadel-login` container (sharing the login-client PAT through a named volume `axon-<env>-zitadel-login`, no `docker/zitadel/login/` directory on disk), the one-shot `axon-zitadel-volume-init` service and why it exists, the Login V2 wiring variables, the fixed IP `172.31.0.250` of `axon-nginx-app` outside the `ip_range` `172.31.0.0/25` (also in the **Names** bullet next to the subnet), the dev CA mounted at `/etc/axon-ca/axon-dev-ca.crt` (outside the read-only `/etc/axon`), ports published on `127.0.0.1` and `[::1]` (or IPv4 only, per pre-check 6), and — if confirmed in Task 3 — drop `postgres/init/` from the layout and development section because `start-from-init` creates the `zitadel` database and user itself.
3. [Docker -> Zitadel bootstrap](../contracts/03.%20Infrastructure%20and%20tooling.md#zitadel-bootstrap): note that a rerun sets only the keys it owns and keeps the developer's other `[auth.oidc]` keys. ONLY if Task 4 Step 0 found the scope necessary, note that `local.toml` also writes `auth.oidc.scopes` with `urn:zitadel:iam:org:project:id:<project_id>:aud`; otherwise note that Zitadel puts the project id in `aud` by default and `local.toml` sets no `scopes`.
4. [Risks and checks at phase start -> Zitadel (I4)](../contracts/03.%20Infrastructure%20and%20tooling.md#risks-and-checks-at-phase-start): append a concise "Checked at I4:" note recording the verified Zitadel version, separate `zitadel-login` container, the image's non-root user and the volume init, Postgres 18 compatibility, `start-from-init` DB/user creation, the `aud` finding, device grant, and loopback redirect findings (both `devMode: true` and `false`).
5. [Shared library and tests](../contracts/03.%20Infrastructure%20and%20tooling.md#shared-library-and-tests): note `openssl` alongside the other fakes and `axon_find_openssl` / `axon_cert_dir` in `common.{sh,ps1}`; that the `cert` trust tests use per-test fakes (`certutil`, `sudo`, `update-ca-certificates`, `trust`, `security`, `id`), a restricted `PATH`, a sandbox `HOME` and `AXON_SUDO`, so they never reach the real trust stores; and `AXON_OS` / `AXON_SUDO` beside `AXON_CERT_DIR` as test overrides.
6. [Repository files](../contracts/03.%20Infrastructure%20and%20tooling.md#repository-files): the `.gitignore` rule becomes `docker/zitadel/machinekey/*` with `!docker/zitadel/machinekey/.gitkeep`, and the I1 exit's tracked `.gitkeep` list includes it.

- [x] **Step 2: Update `AGENTS.md`**

1. Under **Commands** (`backend/`): add `cargo xtask zitadel-bootstrap`.
2. Under **Commands** (Script tests): add `bash tests/scripts/run.sh cert`.
3. Under **Operator scripts**: add `cert` (`./cert.sh` or `./cert.ps1`: `setup`, `gen`, `trust`) alongside `vault` and `compose`.

- [x] **Step 3: Write `docs/plans/2026-12-21-i4-certificate-and-development-stack-verification.md`**

Include the human checks required by Contract 03 I4 exit (and cross-reference the F6 and F7 checks whose trigger is `03 I4 done`):

1. **Dev certificate trust, hosts entry, and trusted Zitadel discovery (I4 exit):**
   - Add `127.0.0.1 axongw.local` and `::1 axongw.local` to the system hosts file (Administrator).
   - Run `./cert.sh setup` (or `./cert.ps1 setup` in an elevated terminal) so `axon-dev-ca.crt` is in the Windows Root store.
   - Run `./compose.sh up`, then `cd backend && cargo xtask zitadel-bootstrap`.
   - Open `https://axongw.local:44400/.well-known/openid-configuration` in a browser (or `curl https://axongw.local:44400/.well-known/openid-configuration` without `--cacert`) -> trusted TLS, valid JSON with `"issuer":"https://axongw.local:44400"`.
   - Verify `backend/config/local.toml` is populated with issuer, audience, all three client ids, scopes (including project `aud`), and `auth.bootstrap.admin_email = "admin@axongw.dev"`.
   - Sign into Zitadel (`https://axongw.local:44400/ui/console`) as `admin@axongw.dev` (initial password `P@$$w0rd`, prompted to change on first sign-in) and verify `member@axongw.local` (`AxonDevMember1!`) can sign in too.
2. **Unblocked F6 and F7 live checks (triggers: `03 I4 done`):**
   - Link to `docs/plans/2026-12-13-f6-api-server-and-worker-verification.md` (`axon serve` accepting a Zitadel access token on `https://axongw.local:44410/api/v1/me`, `/docs` OAuth2 sign-in with `axon-web`, worker `/health` & `/ready` on `44411`).
   - Link to `docs/plans/2026-12-20-f7-client-verification.md` (device flow with `axon-cli`, JWT `aud` holding project id, `/api/v1/me` accepting it, refresh token rotation).
3. **Trust on this Windows machine:** in an elevated terminal, `./cert.ps1 trust` twice -> the Root store holds exactly one `Axon Development CA` (`certutil -store Root "Axon Development CA"`); after `./cert.ps1 setup -Force`, still exactly one, the new one.

- [x] **Step 4: Write `docs/plans/2026-12-21-i4-certificate-and-development-stack-verification-deferred.md`**

Human checks that need a machine this one is not (same entry rules: the item, why an agent cannot do it here, the trigger):

1. **Linux first run:** on a Linux host whose user's UID differs from the Zitadel image's (pre-check 4), `./compose.sh up` writes `docker/zitadel/machinekey/axon-bootstrap.json` into the developer-owned folder and `cargo xtask zitadel-bootstrap` reads it; if Zitadel is refused, the fix (for example, running `axon-zitadel` as the developer's UID) goes into the plan that picks this up. Trigger: the first Linux developer machine, at the latest I8's README walk-through.
2. **Linux and macOS trust:** `./cert.sh trust` on Debian/Ubuntu (`update-ca-certificates` + NSS `certutil`), on a p11-kit distribution, and on macOS adds the CA, and Chrome trusts `https://axongw.local:44400`. Trigger: I8 (macOS) and the first Linux developer machine.

- [x] **Step 5: Write `docs/plans/2026-12-21-i4-certificate-and-development-stack-deferred.md`**

Agent work that belongs to a later phase (same entry rules):

1. `docs/scripts.md` explains that p11-kit's `trust anchor --store` keeps an older Axon CA after `cert setup --force`, and how to remove it (`trust anchor --remove`), plus Firefox profiles with their own NSS store. Why not now: `docs/scripts.md` is I8's file. Trigger: I8.
2. `README.md` carries the seed credentials (`admin@axongw.dev` / `P@$$w0rd`, changed at first sign-in; `member@axongw.local` / `AxonDevMember1!`) and the hosts-entry step as recorded in `-verification.md`. Why not now: `README.md` is I8's file. Trigger: I8.

- [x] **Step 6: Verify US English spelling**

Run (Git Bash): `grep -n -i 'colour\|behaviour\|licence\|organis' AGENTS.md "docs/contracts/03. Infrastructure and tooling.md" docs/plans/2026-12-21-i4-*`
Expected: no match.

- [x] **Step 7: Commit**

```bash
git add "docs/contracts/03. Infrastructure and tooling.md" AGENTS.md docs/plans/2026-12-21-i4-certificate-and-development-stack-verification.md docs/plans/2026-12-21-i4-certificate-and-development-stack-verification-deferred.md docs/plans/2026-12-21-i4-certificate-and-development-stack-deferred.md
git commit -m "docs: align contract 03, agent guide and I4 verification checklist"
```

---

### Task 6: Exit gate

**Result:** Gate ran on `7b38a67` (after final-review fixes `3f32f33` and `7b38a67`). Step 1: fresh clone suite printed `8 passed, 0 skipped, 0 failed`, no `pwsh not found` note, and empty `git status`. Step 2: no output (all 29 `*.sh` and extensionless fake entries are `100755`). Step 3: Bash 3.2.57 container printed the `pwsh not found` note and `8 passed, 0 skipped, 0 failed`, including `test_cert_gen.sh` Unix file-mode checks. Step 4: `cargo fmt --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test -p xtask` (17 passed), `cargo test -p axon-auth` (with `DATABASE_URL` from the development vault), `cargo test -p axon-core --test constructor_guard` (8 passed), `cargo deny check` (all ok), `cargo xtask openapi --check` (ok), and both `cargo check -p axon` feature checks exited 0 with no warnings; `cargo test -p axon-server` and the whole workspace suite were not run, per the scoped gate. Step 5: `./cert.sh gen` exited 0 with all five certificate files present and only this plan file modified; `check_config_redacted` printed `sh-ok` and `ps-ok`; `./compose.sh up` exited 0 with `axon-zitadel-volume-init` exited 0 and all four services healthy, discovery returned `"issuer":"https://axongw.local:44400"`, Login V2 answered `308`, and `axon-bootstrap.json` existed; `cargo xtask zitadel-bootstrap` ran twice with exit 0 and identical `local.toml`; `./compose.sh down` removed all containers cleanly.

**Files:**

- Modify: `docs/plans/2026-12-21-i4-certificate-and-development-stack.md` (tick the steps, record the gate result under this task)

- [x] **Step 1: Run the full script suite in a fresh clone, with both halves**

```bash
clone="$(mktemp -d)/i4-clone"; git clone -q . "$clone"
(cd "$clone" && bash tests/scripts/run.sh)
git -C "$clone" status --short --untracked-files=all
```

Expected: every file PASS (`8 passed, 0 skipped, 0 failed`), no `pwsh not found` note; `git status` prints nothing.

- [x] **Step 2: Check executable modes**

```bash
git ls-files -s -- '*.sh' 'tests/scripts/fakes/*' | grep -v '\.ps1$' | grep -v '^100755'
```

Expected: no output (every `*.sh` and extensionless fake is mode `100755`).

- [x] **Step 3: Run the Bash halves under Bash 3.2 on Linux (with `7zip` AND `openssl` installed)**

```bash
MSYS_NO_PATHCONV=1 docker run --rm -v "$(cygpath -w "$clone"):/repo" -w /repo bash:3.2 \
  sh -c 'apk add -q 7zip openssl && cp -r /repo /work && cd /work && bash --version | head -1 && bash tests/scripts/run.sh'
```

Expected: `version 3.2.57`, `8 passed, 0 skipped, 0 failed` (including `test_cert_gen.sh` and its Unix file-mode checks; with the `pwsh not found` note). The container runs as root: the trust tests still pass because they set `AXON_SUDO` and only `trust_linux_root_skips_sudo` relies on `id`, through its fake. Remove `$clone` afterwards.

- [x] **Step 4: Run Rust workspace checks (in `backend/`)**

```bash
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test -p xtask
cargo test -p axon-auth
cargo test -p axon-core --test constructor_guard
cargo deny check
cargo xtask openapi --check
cargo check -p axon --no-default-features --features server
cargo check -p axon --no-default-features --features cli
```

Expected: every command exits 0 with zero warnings. Scope: I4 changes `xtask` and moves one function within `axon-auth`; no server, API or config code changes, so `cargo test -p axon-server` and the whole workspace suite are not run (recorded with the result).

- [x] **Step 5: Live stack check (`cert gen`, `compose config` redaction, `compose up`, discovery + Login V2 + `zitadel-bootstrap` if `axongw.local` resolves, `compose down`)**

From the main working tree (never echo any secret):

1. `./cert.sh gen` -> exits 0; all 5 files present under `docker/shared/nginx/certs/`, `git status --short` clean.
2. Task 3 Step 2's `check_config_redacted` passes for both `./compose.sh config development` and `pwsh -NoProfile -File ./compose.ps1 config development`.
3. `./compose.sh up` -> exits 0; `axon-zitadel-volume-init` exited 0; `axon-postgres`, `axon-zitadel`, `axon-zitadel-login`, `axon-nginx-infra` all `healthy`; discovery returns `"issuer":"https://axongw.local:44400"` (and over `[::1]` if published); Login V2 responds; `docker/zitadel/machinekey/axon-bootstrap.json` exists.
4. Run `cargo xtask zitadel-bootstrap` twice and confirm idempotency and valid `backend/config/local.toml` (this machine maps `127.0.0.1 axongw.local`).
5. `./compose.sh down` -> stops and removes containers cleanly.

- [x] **Step 6: Record the result and commit**

Under this task add a `**Result:**` line naming the commit the gate ran on and what each step printed.

```bash
git add docs/plans/2026-12-21-i4-certificate-and-development-stack.md
git commit -m "docs: record the I4 exit gate"
```

Any issue found that cannot be fixed within I4 goes to `docs/plans/2026-12-21-i4-certificate-and-development-stack-deferred.md` with a trigger.
