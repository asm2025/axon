# axon

axon is a self-hosted AI gateway and agent-CLI manager: one server speaks the OpenAI Chat Completions, OpenAI Responses and Anthropic Messages wire formats and routes across providers, and its CLI manages the agent CLIs installed on a machine. It exists so that work never stops when one provider, model, subscription or account hits a limit. See `CONTEXT.md` for the glossary of domain terms.

## Layout

- `backend/`: the Rust workspace, its SQLx offline cache, configuration, and the generated `openapi.json`.
- `web/`: the React web client: Vite, strict TypeScript, Tailwind CSS, shadcn/ui, and its generated API types and design tokens.
- `docs/`: the contracts, plans, design system and other documentation.
- `assets/`: the logo SVGs copied from the design system.
- `!ref/`: the vault; the extracted `!ref/vault/<env>/` folders are git-ignored and created by unpacking the vault.
- `!tmp/`: scratch space; git-ignored except `.gitkeep`.
- `docker/`: the container and proxy layout.

The full target layout is in [01 Repository layout](docs/contracts/01.%20Vision%20and%20architecture.md#repository-layout).

## Stack

Rust at the release pinned in `backend/rust-toolchain.toml` (edition 2024), tokio, axum, sqlx on PostgreSQL 18, utoipa. The web client is React, strict TypeScript, Vite, Tailwind CSS and shadcn/ui. The Flutter client still arrives with contract 04.

## Commands

All commands run in `backend/`:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
# Needs DATABASE_URL pointing at a Postgres server where the user may create databases, for #[sqlx::test]; never print it.
cargo test --workspace --exclude axon-server
# Run in its own invocation: a combined run unifies axon-api's testkit feature (docs/plans/2026-12-13-f6-api-server-and-worker-deferred-done.md).
cargo test -p axon-server
cargo deny check
# Also needs DATABASE_URL: it checks the queries against a live database.
cargo sqlx prepare --workspace --check
cargo xtask openapi [--check] [--rust-only]
cargo xtask tokens [--check]
cargo xtask zitadel-bootstrap
cargo serve
cargo cli <args>
cargo check -p axon --no-default-features --features server
cargo check -p axon --no-default-features --features cli
```

Web client commands run from the repository root and in `web/`:

```bash
./js.sh install
./js.sh check
./js.sh audit
# Scoped tests, from web/
pnpm exec vitest run <path>
```

Script tests and Docker checks run from the repository root, in Git Bash on Windows:

```bash
bash tests/scripts/run.sh
AXON_TEST_JOBS=8 bash tests/scripts/run.sh
bash tests/scripts/run.sh vault
bash tests/scripts/run.sh compose
bash tests/scripts/run.sh cert
bash scripts/ci/clippy.sh
bash scripts/ci/testkit-free.sh
bash scripts/ci/openapi-breaking.sh
bash docker/ci/check.sh
bash docker/ci/smoke.sh
```

## Rules

- US English in everything, including identifiers and wire values. ([01 Decisions: Product and deployment](docs/contracts/01.%20Vision%20and%20architecture.md#product-and-deployment))
- Every concern has one owner, so look at the ownership table before adding a helper. ([01 DRY and ownership](docs/contracts/01.%20Vision%20and%20architecture.md#dry-and-ownership))
- `reqwest` only through `axon-http`. ([02 `axon-http`](docs/contracts/02.%20Foundation.md#axon-http))
- Library errors are `thiserror`; only `axon-server`, `axon-cli`, the `axon` bin and `xtask` use `anyhow`. ([01 Rust practices](docs/contracts/01.%20Vision%20and%20architecture.md#rust-practices))
- No `unwrap`, `expect` or `panic!` outside tests. ([01 Rust practices](docs/contracts/01.%20Vision%20and%20architecture.md#rust-practices))
- As house practice, not a contract rule and not enforced by a lint, a lint that cannot be fixed is silenced with a scoped `#[expect(…, reason = "…")]` rather than `#[allow]`, except on generated code, which keeps the `#[allow]` its generator or contract requires (04's `frb_generated.rs`).
- Secrets are `secrecy` types, every `#[instrument]` uses `skip_all`, and new secret handling gets a redaction test. ([01 Rust practices](docs/contracts/01.%20Vision%20and%20architecture.md#rust-practices))
- No blocking calls on runtime threads. ([01 Rust practices](docs/contracts/01.%20Vision%20and%20architecture.md#rust-practices))
- `0001_InitialSchema.sql` is edited in place until the first release. ([01 Data model](docs/contracts/01.%20Vision%20and%20architecture.md#data-model))
- `[profile.dev] debug = "line-tables-only"` stays the committed default. ([01 Rust practices](docs/contracts/01.%20Vision%20and%20architecture.md#rust-practices))
- `.dockerignore` is an allowlist: any new build input outside `backend/`, `web/` and `docker/web/` must be explicitly allowed there. ([03 Images](docs/contracts/03.%20Infrastructure%20and%20tooling.md#images))
- Generated files (`backend/openapi.json`, `backend/.sqlx/`, `web/src/api/schema.d.ts`, `web/src/styles/tokens.css`, `app/lib/ui/theme/tokens.g.dart`) are regenerated, never edited by hand. ([01 Rust practices](docs/contracts/01.%20Vision%20and%20architecture.md#rust-practices))
- Commits are Conventional Commits.

## Contracts, specs and plans

Contracts live in `docs/contracts/`, named
`NN. Title.md`, and are treated as one consistent set: a disagreement is fixed in the contracts.

Specs live in `docs/specs/` and plans in `docs/plans/`, named
`YYYY-MM-DD-kebab-name.md`. A plan's companions are `-deferred.md` (agent work with a trigger),
`-verification.md` (human checks), `-verification-deferred.md` (human checks waiting on an
outside condition) and their `-done` forms. ADRs live in `docs/adr/`.

## Operator scripts

Six root scripts, each a `.sh` and `.ps1` twin, own every operator task and run from any folder: `vault` (`init`, `unpack`, `pack`, `check`), `cert` (`setup`, `gen`, `trust`), `compose` (`up`, `down`, `restart`, `ps`, `logs`, `config`, `build`), `db` (`psql`, `backup`, `restore`, `drop`, `prepare`, `test`), `doctor` (`check [env]`, default environment development) and `js` (`install`, `update`, `self-update`, `build`, `check`, `clean`, `list`, `audit`, `outdated`). See [docs/scripts.md](docs/scripts.md) for every command, flag, exit code, guard and trust-store note. The scripts share `scripts/lib/common.{sh,ps1}`, and their tests run each half against the fakes in `tests/scripts/fakes/`.

Rules an agent must not break: nobody types the `docker compose -f` chain by hand; run one environment per host because container names are shared; `compose up`, `down` and `restart`, and `db drop`, refuse when an existing `axon-postgres` belongs to another environment; `compose up` never builds in qa and production: run `compose build qa` before `compose up qa`, but never run `compose build production` on a deployment host, because it moves the pinned image tag to whatever is checked out, and production runs promoted images pinned with `AXON_SERVER_IMAGE` and `AXON_WEB_IMAGE`; `compose down --volumes` and `db drop` ask for a typed confirmation (development and qa `--force` skips it for `down --volumes` and for `db drop`; production refuses `--force` on `db drop` and still asks after `--force` on `down --volumes`); `db restore` requires all writers stopped and never accepts `--force`; `db drop` takes `--no-stop` only in qa and production and requires it there; `ADMIN_DATABASE_URL` is honored only by `db psql`, `db backup` and `db restore` and refused by `db drop`; `db test` and `db prepare` set `DATABASE_URL` from the vault; `doctor` never prints secret values, filters with `AXON_DOCTOR_ONLY` and skips live probes with `AXON_DOCTOR_OFFLINE=1`; never pass secrets on a command line; backups in `!ref/backups/` are unencrypted user data and must be deleted when done.
