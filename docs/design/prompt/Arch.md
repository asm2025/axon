Set up the complete repository skeleton, infrastructure, tooling, and documentation for **axon** — a self-hosted, multi-client AI gateway and CLI coding agent. Everything must be completely self-contained under the `axon` namespace.

### 1. Monorepo Structure

Create the following layout:

- `backend/` — Rust (edition 2024, `rust-version = "1.98"`) Cargo workspace (`axon-*` crates):
    - `crates/config` (figment-based layered config: `default.toml` → `<env>.toml` → `local.toml` → env vars)
    - `crates/data` (SQLx + Postgres, offline `.sqlx` cache, single `0001_InitialSchema.sql` migration)
    - `crates/http` (Axum server, the **only** crate that builds `reqwest` clients—with retry, backoff+jitter, rate-limiting, redaction, and SSE streaming)
    - `crates/auth` (OIDC JWT verification via cached JWKS, `(issuer, sub)` user keying, `admin`/`member` roles, `pending`/`active` status, plus `auth.mode = "api_key"` for single-user local deployments)
    - `crates/keys` (AES-GCM encrypted provider API key CRUD using `secrecy` types)
    - `crates/router` (`Provider` trait, feature-gated provider registry, priority routing, transparent fallback chain, `X-Gateway-Provider` header)
    - `crates/providers/{groq,gemini,openrouter,cloudflare,cohere,aihorde,ollama,kaggle,generic}` (isolated crates; provider API types never leak outside)
    - `crates/agent` (CLI agent tool definitions and client-side agentic loop)
    - `crates/server` (default-run binary: `axon`)
    - `cli/` (binary: `axon-cli` supporting `axon chat` and `axon code`)
    - `xtask/` (`cargo xtask openapi` to regenerate `backend/openapi.json`, `web/src/api/schema.d.ts`, and `mobile/lib/api/`; `cargo xtask zitadel-bootstrap` for dev OIDC setup)
- `web/` — React web client (Vite, TypeScript, Tailwind CSS, shadcn/ui, OpenAPI-codegen, in-memory OIDC tokens with PKCE).
- `mobile/` — Flutter cross-platform client (Android, iOS, Windows, macOS, Linux; `development`, `qa`, `production` flavors; dev CA trust on Android debug builds).
- `docker/` — Compose & container setup (never auto-merged):
    - `docker-compose.yml` (base: `axon-postgres` on `postgres:18`, `axon-net`, `axon-pgdata` named volume)
    - `docker-compose.development.yml` (Zitadel, nginx TLS front doors, `app` profile for containerized server/web)
    - `docker-compose.qa.yml` and `docker-compose.production.yml` (`axon-api`, `axon-worker`, bound to `127.0.0.1` for external reverse proxy)
    - `server.Dockerfile` (multi-stage build on `rust:1-slim-trixie`, runtime on `debian:trixie-slim` as unprivileged `axon` user)
- `!ref/vault.7z` — Encrypted per-environment secrets archive (`!ref/vault/<env>/{postgres,axon,zitadel}.env`, git-ignored when extracted). Secrets only; no URLs or non-secret config.
- Root operator scripts (each a `.sh`/`.ps1` twin sharing `scripts/lib/common.{sh,ps1}`):
    - `compose` (`up`, `down`, `restart`, `ps`, `logs`, `config`, `build`)
    - `db` (`psql`, `backup`, `restore`, `drop`, `prepare`)
    - `vault` (`unpack`, `pack`, `check`)
    - `doctor` (read-only machine, cert, and vault checks)
    - `cert` (`setup`, `gen`, `trust` for `axon.local` and `*.axon.local`)
    - `js` (web `pnpm` wrapper)

### 2. Ports & Environments

- Development host: `https://axon.local`
    - `44400`: Zitadel (issuer, login UI, console)
    - `44410`: axon API (`/v1/*`, `/api/v1/*`, `/docs`, `/health`, `/ready`)
    - `44411`: Reserved / worker health
    - `44415`: React web app
    - `5433`: Postgres (non-default port)
- QA & Production: Plain HTTP on `127.0.0.1:8080` (API) and `127.0.0.1:8082` (web) behind an external reverse proxy (e.g., Caddy).

### 3. Documentation & Quality Gates

- Write `README.md` (prerequisites, hosts setup, vault/cert/compose/bootstrap getting-started steps, multi-env usage, troubleshooting), `CLAUDE.md` (repo state, commands, architectural invariants), and `docs/contracts/` (`01-vision-and-architecture.md`, `02-foundation.md`, `03-infrastructure-and-tooling.md`).
- Set up `.github/workflows/ci.yml` enforcing: `cargo fmt --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test --workspace`, `cargo xtask openapi --check`, web lint/typecheck/build, Flutter analyze/test, and script tests.
