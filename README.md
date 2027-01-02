<h1 align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/axon-lockup-on-dark.svg"><source media="(prefers-color-scheme: light)" srcset="assets/axon-lockup-on-light.svg"><img src="assets/axon-lockup-on-light.svg" alt="axon" height="56"></picture></h1>

<div align="center">
<p><strong>Self-hosted AI gateway and agent-CLI manager.</strong> One server speaks OpenAI and Anthropic wire formats across providers, and one CLI manages the agent CLIs on your machine so work never stops at a limit.</p>
<p><img src="https://img.shields.io/badge/Rust-API_%2B_worker_%2B_CLI-f04f1c?style=flat-square&amp;logo=rust&amp;logoColor=white&amp;labelColor=121012" alt="Rust: API + worker + CLI"> <img src="https://img.shields.io/badge/React-web-f04f1c?style=flat-square&amp;logo=react&amp;logoColor=white&amp;labelColor=121012" alt="React: web"> <img src="https://img.shields.io/badge/Flutter-desktop_%2B_mobile-f04f1c?style=flat-square&amp;logo=flutter&amp;logoColor=white&amp;labelColor=121012" alt="Flutter: desktop + mobile"> <img src="https://img.shields.io/badge/PostgreSQL-18-5f565b?style=flat-square&amp;logo=postgresql&amp;logoColor=white&amp;labelColor=121012" alt="PostgreSQL 18"> <img src="https://img.shields.io/badge/OpenAPI-3.1-5f565b?style=flat-square&amp;logo=openapiinitiative&amp;logoColor=white&amp;labelColor=121012" alt="OpenAPI 3.1"> <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-5f565b?style=flat-square&amp;labelColor=121012" alt="License: MIT"></a></p>
<p><a href="#what-axon-does">Overview</a> · <a href="#getting-started">Getting started</a> · <a href="#operator-scripts">Operator scripts</a> · <a href="#architecture">Architecture</a> · <a href="#documentation">Documentation</a></p>
</div>

## What axon does

axon is personal-first, open-source software (MIT) for individuals and flat teams sharing keys, routes, conversations, and agent sessions. The relay mark represents a single request arriving once and fanning out to whichever healthy provider or agent can fulfill it.

axon is under active development, and some of the features below are not available yet.

- **One gateway across wire formats.** Serves OpenAI Chat Completions (`/v1/chat/completions`), OpenAI Responses (`/v1/responses`), and Anthropic Messages (`/v1/messages`) over one normalized model, with capability-aware routing and fallback across providers (Groq, DeepSeek, Mistral, Together, Fireworks, Cerebras, Abacus and custom OpenAI-compatible endpoints, plus Google AI Studio, OpenRouter, Cloudflare Workers AI, Cohere, AI Horde, Ollama, and experimental Kaggle T4 compute, off by default). `GET /v1/models` lists the owner's aliases and usable provider models, and every admitted call records one metrics-only `usage_events` row.
- **A manager for installed agent CLIs.** Detects Claude Code, Codex, OpenCode, Gemini CLI, and Qwen Code on your machine, runs them side by side in PTY tabs with isolated git worktrees, tracks per-CLI login profiles, follows your limit policy on `usage_limited` threads, hands threads across CLIs with budgeted history, and teleports sessions between devices.
- **Native coding agent and chat clients.** `axon code` is a coding agent in the terminal. The React web client and the Flutter client (Windows, macOS, Linux, Android, iOS) are for chat, with a read-only view of coding sessions. The CLI and Flutter share the `axon-client` Rust crate; the web client is TypeScript.
- **Security by construction.** Authenticates with OIDC or local `api_key` mode, issues hashed `axk_` gateway tokens scoped to `/v1/*`, seals provider credentials and agent transcripts with versioned AES-256-GCM envelope encryption, and scopes every query on owned content through `OwnerScope`.

## Getting started

Every operator script ships as a Bash (`.sh`) and PowerShell 7 (`.ps1`) twin at the repository root. On PowerShell, use `.\<script>.ps1` for `./<script>.sh` below, and `-Flag` for `--flag` (`-App` for `--app`).

### Prerequisites

- Docker with Compose
- Rust (toolchain pinned in [`backend/rust-toolchain.toml`](backend/rust-toolchain.toml))
- `sqlx-cli` (matching the workspace's `sqlx` version)
- 7-Zip (`7z` or `7zz`)
- OpenSSL (Git for Windows bundles one and `cert` finds it automatically)
- Node.js 26 (26.15 or later, see [`web/.nvmrc`](web/.nvmrc)) and pnpm — only for the React web client and TypeScript OpenAPI generation (`doctor` reports a `WARN` if pnpm is absent)
- Flutter and platform toolchains (e.g., Android SDK) — only for the desktop and mobile client (`doctor` reports a `WARN` if absent)

Check the tools first with `AXON_DOCTOR_ONLY=tools ./doctor.sh check` (in PowerShell, set `$env:AXON_DOCTOR_ONLY = 'tools'` first and remove it afterward). Each `FAIL` row prints its install command.

### First-run sequence

1. **Set up the development secrets** in the git-ignored `!ref/vault/development/`, in one of two ways.

   New contributors, without the vault password, generate their own. `--force` is needed because the repository already contains an archive:

   ```bash
   ./vault.sh init development --force
   ```

   Maintainers, with the vault password, extract the committed `!ref/vault.7z`:

   ```bash
   ./vault.sh unpack
   ```

   `./vault.sh pack` asks for the existing archive's password. To keep your own secrets in an archive, move the committed `!ref/vault.7z` away first, then pack.

2. **Generate and trust the development TLS certificate** (run PowerShell elevated on Windows for the OS root store step):

   ```bash
   ./cert.sh setup
   ```

3. **Add the local hosts entry** pointing `axongw.local` to loopback in `/etc/hosts` (or `C:\Windows\System32\drivers\etc\hosts` on Windows):

   ```text
   127.0.0.1 axongw.local
   ```

4. **Start the development infrastructure** (Postgres 18, Zitadel v4, Login V2, and `axon-nginx-infra`):

   ```bash
   ./compose.sh up
   ```

5. **Bootstrap Zitadel** to create the `axon` project, OIDC clients (`axon-web`, `axon-app`, `axon-cli`), the `member@axongw.dev` test account, and `backend/config/local.toml`, to give the Zitadel login axon's colors, logo, font and languages, and to close public organization registration and require verified organization domains:

   ```bash
   cd backend
   cargo xtask zitadel-bootstrap
   cd ..
   ```

   Run the bootstrap again after every Zitadel upgrade: `./compose.sh up` upgrades the images, but an existing instance keeps its old registration and domain settings until the bootstrap changes them.

   The login page caches its branding for up to an hour. If it was already open before the bootstrap, run `./compose.sh restart` to see the change at once. If `axon-server` then stays stopped, its container predates its restart policy: run `./compose.sh up --app` once to recreate it. To undo the branding, reset it for the `Axon` organization in the Zitadel console; the next bootstrap applies it again.

   Development seed credentials (local stack only):

   | Role   | Email               | Initial password  | Notes                                                                                           |
   | ------ | ------------------- | ----------------- | ----------------------------------------------------------------------------------------------- |
   | Admin  | `admin@axongw.dev`  | `P@$$w0rd`        | Created with the Zitadel instance. Password change required on first sign-in.                   |
   | Member | `member@axongw.dev` | `P@$$w0rd`        | Created by `cargo xtask zitadel-bootstrap`. Stays pending in axon until an admin approves them. |

6. **Verify the environment** with the read-only diagnostics script:

   ```bash
   ./doctor.sh check
   ```

   No row may be `FAIL`. `WARN` or `SKIP` for `pnpm`, `flutter` and `web-packages` is fine on a machine that does not build those clients.

7. **Run the server** natively over TLS (default role `all` runs both API and worker):

   ```bash
   cd backend
   cargo serve
   ```

   To confirm that it works, open `https://axongw.local:44410/ready`, then browse the API at `https://axongw.local:44410/docs`.

8. **Run the web client** in development (after `./cert.sh setup` and `./js.sh install`):

   ```bash
   cd web
   pnpm dev
   ```

   Open `https://axongw.local:44415` and sign in with the admin account above.

To run the server and the web client as containers instead, stop the processes of steps 7 and 8, which use the same ports, then build the images and start the `app` profile:

```bash
./compose.sh build
./compose.sh up --app
```

### Run the Flutter app

The Flutter client lives in `app/`; its Rust bridge is `app/rust/` (`axon_app_bridge`), built through the vendored Cargokit package in `app/rust_builder/`. Flutter 3.50.1 is pinned in `app/pubspec.yaml`. Install the two pinned bridge tools when regenerating bindings:

```bash
cargo install flutter_rust_bridge_codegen --version 2.13.0 --locked
cargo install cargo-expand --version 1.0.131 --locked
cd backend && cargo xtask bridge        # or: cargo xtask bridge --check
```

- **Windows:** with the development stack running and the dev CA trusted (`./cert.sh setup`), run:

  ```bash
  cd app
  flutter run -d windows --dart-define-from-file=config/development.json --suppress-analytics
  ```

  The Windows desktop build needs Visual Studio's Desktop development with C++ workload (including CMake) and plugin symlink support (enable Developer Mode, or use directory junctions for the plugin cache). `flutter_secure_storage_windows`'s ATL dependency falls back to the small compatibility header in `app/windows/compat/` when ATL is absent.
- **Android:** use a Google APIs (no Google Play) emulator of API 29–35 started with `-writable-system` (for example `emulator -avd axon-c5 -writable-system`). Prepare it with `app/tool/android-dev.ps1` (or `app/tool/android-dev.sh`), then:

  ```bash
  cd app
  flutter run -d <emulator> --flavor development --dart-define-from-file=config/development.json --suppress-analytics
  ```

  The Android build needs the Android SDK (platform 36+, an NDK, CMake and Ninja), OpenJDK 17 or newer, and the Rust targets `aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android` (plus `i686-linux-android` when Cargokit builds all ABIs). The development flavor trusts the dev CA in the user store only; qa and production carry no dev trust.
- **iOS simulator:** run with the `development` scheme on a Mac with Xcode. Install `docker/shared/nginx/certs/axon-dev-ca.crt` as a configuration profile in the simulator and trust it under Settings → General → About → Certificate Trust Settings.

### Use the CLI

With the development stack running (step 4 above), run the CLI from `backend/`:

```bash
cargo cli login --server https://axongw.local:44410
cargo cli whoami
cargo cli tokens create ci > '../!tmp/ci-token.txt'
cargo cli logout
```

- `login` runs the device flow against the server's identity provider, prints the verification URL and code, opens the browser, and saves the session in the OS keyring.
- `whoami` shows the signed-in identity, role, status and teams.
- `tokens create ci` creates a named gateway token that acts for you and prints its secret once; keep the output where it is needed. `--team <id or name>` makes the token act for one of your teams instead.
- `logout` clears the stored session and revokes its refresh token at the identity provider.

### Development endpoints

| Service    | Address                      | Notes                                                                    |
| ---------- | ---------------------------- | ------------------------------------------------------------------------ |
| Zitadel    | `https://axongw.local:44400` | OIDC issuer, Login V2 UI, and management console.                        |
| API        | `https://axongw.local:44410` | `/api/v1/*`, `/v1/*`, `/docs`, `/api/openapi.json`, `/health`, `/ready`. |
| Worker     | `https://axongw.local:44411` | `/health` and `/ready` for background tasks.                             |
| Web app    | `https://axongw.local:44415` | React web client.                                                        |
| PostgreSQL | `localhost:5433`             | Database `axon` for native runs, SQLx, and `#[sqlx::test]`.              |

## Operator scripts

Run any script with no arguments or `--help` for its usage, options, examples, and exit codes. See [docs/scripts.md](docs/scripts.md) for every command, flag, guard and trust-store note. Never pass `docker compose -f` chains by hand.

| Script             | Purpose                          | Commands                                                                                   |
| ------------------ | -------------------------------- | ------------------------------------------------------------------------------------------ |
| `vault.{sh,ps1}`   | Manage encrypted `!ref/vault.7z` | `init`, `unpack`, `pack`, `check`                                                          |
| `cert.{sh,ps1}`    | Manage the `axongw.local` dev CA | `setup`, `gen`, `trust`                                                                    |
| `compose.{sh,ps1}` | Run one environment's stack      | `up`, `down`, `restart`, `ps`, `logs`, `config`, `build`                                   |
| `db.{sh,ps1}`      | Operate on the Postgres database | `psql`, `backup`, `restore`, `drop`, `prepare`, `test`                                     |
| `doctor.{sh,ps1}`  | Check tools, vault, and stack    | `check [env]` (`AXON_DOCTOR_ONLY`, `AXON_DOCTOR_OFFLINE=1`)                                |
| `js.{sh,ps1}`      | Run pnpm and the web gate        | `install`, `update`, `self-update`, `build`, `check`, `clean`, `list`, `audit`, `outdated` |

## Architecture

### Tech stack

| Layer            | Stack                                                                                                                                         |
| ---------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| Server & CLI     | Rust (edition 2024, pinned in [`backend/rust-toolchain.toml`](backend/rust-toolchain.toml)), Tokio, Axum, SQLx, PostgreSQL 18, `utoipa`, OIDC |
| Web client       | React, TypeScript (strict), Vite, Tailwind CSS, shadcn/ui, React Router, TanStack Query, `openapi-fetch`, `oidc-client-ts`, i18next, pnpm     |
| Desktop & mobile | Flutter (Windows, macOS, Linux, Android, iOS), `flutter_rust_bridge` over `axon-client`, Riverpod, GoRouter, `gen_l10n`                       |
| Infrastructure   | Docker Compose (explicit `-f` overlays), nginx TLS front doors and Zitadel v4 + Login V2 (dev), 7-Zip secrets vault, Bash + PowerShell twins  |

### Repository layout

```text
axon/
  app/          # Flutter client (Windows, macOS, Linux, Android, iOS), Rust bridge app/rust/, l10n and generated design tokens
  assets/       # Brand mark, lockups (-on-dark / -on-light), and app icon SVGs
  backend/      # Cargo workspace, config/<env>.toml, .sqlx/ offline cache, openapi.json
  deploy/       # Environment file templates for running the server without Compose
  docker/       # Base Compose file and environment overlays, images, nginx, Zitadel steps
  docs/         # Contracts, plans, design system, and the scripts, configuration, deployment and security guides
  scripts/      # lib/: Bash 3.2 and PowerShell 7 helpers of the operator scripts; ci/: CI checks
  tests/        # scripts/: cross-shell operator-script test suite and fake executables
  web/          # React web client: Vite, TypeScript, Tailwind CSS, shadcn/ui, and its API types
  !ref/         # Committed encrypted vault.7z; git-ignored extracted vault/ and backups/
  !tmp/         # Git-ignored scratch space
```

### Backend crates

Dependencies point strictly downward; each concern has a single owner.

| Crate         | Responsibility                                                                                                                          |
| ------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| `axon-core`   | Ids, `OwnerScope`, shared `/api/v1` wire types, capabilities.                                                                           |
| `axon-http`   | Sole `reqwest` client factory (rustls, retries, redaction).                                                                             |
| `axon-config` | Layered `default` / `<env>` / `local` / secrets config and redacted dump.                                                               |
| `axon-crypto` | Versioned AES-256-GCM envelope encryption for stored secrets.                                                                           |
| `axon-data`   | PostgreSQL 18 pool, migrations, repositories, and `AuditLog`.                                                                           |
| `axon-auth`   | OIDC JWT/JWKS verification, `axk_` gateway tokens, `api_key` mode, teams.                                                               |
| `axon-keys`   | Sealed provider keys: storage, hints, default keys, and the master-key re-wrap.                                                         |
| `axon-router` | `Provider` trait, provider registry, key checks, routing, the shared OpenAI Chat wire code, and the admin provider switches.             |
| `axon-api`    | Axum HTTP surface, RFC 9457 `problem+json`, rate limiting, `utoipa` OpenAPI.                                                            |
| `axon-server` | Server composition root (`api`, `worker`, or `all` process roles).                                                                      |
| `axon-client` | Shared typed API client, sign-in flows, and token storage contract.                                                                     |
| `axon-cli`    | CLI composition library.                                                                                                                |
| `axon-provider-generic` | DeepSeek, Mistral, Together, Fireworks, Cerebras, Abacus and custom OpenAI-compatible providers.                               |
| `axon-provider-groq` | Groq provider over the shared OpenAI Chat wire code.                                                                               |
| `axon`        | Unified binary with `server` and `cli` Cargo features.                                                                                  |
| `xtask`       | OpenAPI document and TypeScript types (`openapi`), model catalog (`catalog`), design tokens and shared assets (`tokens`), and dev IdP setup (`zitadel-bootstrap`). |

## Development checks

Run Rust checks from `backend/`, and script tests and Docker checks from the repository root:

```bash
# Formatting, lints, supply chain, and OpenAPI parity (in backend/)
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo check -p axon --no-default-features --features server
cargo check -p axon --no-default-features --features cli
cargo deny check
cargo xtask openapi --check
cargo xtask catalog --check
cargo xtask tokens --check

# SQLx offline cache check (in backend/, with DATABASE_URL set to a running Postgres)
cargo sqlx prepare --workspace --check

# Database-backed tests, and regenerating the SQLx offline cache (from repo root, with Postgres running)
./db.sh test --workspace --exclude axon-server
./db.sh test -p axon-server
./db.sh prepare

# Operator-script twin tests (Bash and PowerShell halves, from repo root in Git Bash / Bash)
bash tests/scripts/run.sh

# Docker build context and Compose checks, then a smoke test that builds and runs both images (from repo root in Git Bash / Bash)
bash docker/ci/check.sh
bash docker/ci/smoke.sh

# React web client (from the repository root; pnpm commands run in web/)
./js.sh install
./js.sh check
./js.sh audit
```

`axon-server` is tested in its own invocation so Cargo feature unification does not pull `axon-api`'s `testkit` feature into it. `cargo xtask openapi --check` needs Node and `./js.sh install`; pass `--rust-only` on a machine without Node (CI never passes it). The opt-in Zitadel smoke test runs from `web/` with `pnpm run test:e2e` against the running dev stack (`AXON_E2E_BASE_URL` optional) after `pnpm exec playwright install chromium`, with `AXON_E2E_ADMIN_EMAIL`, `AXON_E2E_ADMIN_PASSWORD`, `AXON_E2E_MEMBER_EMAIL` and `AXON_E2E_MEMBER_PASSWORD` set.

## Documentation

| Document                                                     | Contents                                                                   |
| ------------------------------------------------------------ | -------------------------------------------------------------------------- |
| [CONTEXT.md](CONTEXT.md)                                     | Domain glossary of identity, gateway, agent, and operations terms.         |
| [AGENTS.md](AGENTS.md)                                       | Agent guide: layout, commands, rules, and operator-script guardrails.      |
| [docs/contracts/](docs/contracts/)                           | Architecture, decisions, and design contracts.                             |
| [docs/scripts.md](docs/scripts.md)                           | Every operator script: commands, flags, exit codes and tests.              |
| [docs/configuration.md](docs/configuration.md)               | Every setting and variable, the layers and the validation rules.           |
| [docs/deployment.md](docs/deployment.md)                     | qa and production, identity providers, backups, upgrades and key rotation. |
| [docs/security.md](docs/security.md)                         | Trust boundary, credential handling, master keys, and accepted risks.      |
| [docs/design/system/README.md](docs/design/system/README.md) | Visual system: logo usage, warm-neutral + vermilion tokens, typography.    |
| [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)             | Third-party licenses and attributions.                                     |

## License

MIT — see [LICENSE](LICENSE).
