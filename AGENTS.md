# axon

axon is a self-hosted AI gateway and agent-CLI manager: one server speaks the OpenAI Chat Completions, OpenAI Responses and Anthropic Messages wire formats and routes across providers, and its CLI manages the agent CLIs installed on a machine. Domain terms are defined in `CONTEXT.md`.

## Layout

- `backend/`: the Rust workspace, `config/`, `catalog/` (the synced model catalog `models.json`, `reasoning_efforts.json`, `overrides.toml` and `aliases.toml`), the SQLx offline cache and the generated `openapi.json`. Gateway providers live in `backend/crates/providers/{generic,groq}`; `axon-data` owns `usage_events`, the metrics-only row each admitted gateway call records. Rust is pinned in `rust-toolchain.toml` (edition 2024); tokio, axum, sqlx on PostgreSQL 18, utoipa.
- `web/`: the web client: React, strict TypeScript, Vite, Tailwind CSS, shadcn/ui. Agent guide: [`web/AGENTS.md`](web/AGENTS.md).
- `app/`: the Flutter client (Windows, macOS, Linux, Android, iOS), its `rust/` bridge crate (`axon_app_bridge`), `rust_builder/` (vendored Cargokit), configs, l10n, assets and generated bridge/theme files. Agent guide: [`app/AGENTS.md`](app/AGENTS.md).
- `docs/design/system/`: the design system. `assets/` and `web/src/assets/fonts/` are copies of its files, checked by `cargo xtask tokens --check`.
- `docker/`: Compose files, images, nginx (whose `/v1/` location mirrors the gateway limits) and the Zitadel seed.
- `scripts/lib/`: helpers shared by the root scripts. `scripts/ci/`: CI checks. `tests/scripts/`: tests of the root scripts, run against `fakes/`.
- `!ref/`: the vault. `!tmp/`: git-ignored scratch space.

The [target layout](docs/contracts/01.%20Vision%20and%20architecture.md#repository-layout) also lists folders that do not exist yet.

## Commands

In `backend/`:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo deny check
cargo check -p axon --no-default-features --features server
cargo check -p axon --no-default-features --features cli
cargo xtask openapi [--check] [--rust-only]   # needs Node and ./js.sh install, except with --rust-only
cargo xtask catalog [--check] [--source <path>]
cargo xtask catalog --efforts [--source <path>]
cargo xtask tokens [--check]
cargo xtask bridge [--check]
cargo xtask zitadel-bootstrap
cargo serve
cargo cli <args>
```

From the repository root (Git Bash on Windows for the `bash` lines):

```bash
# Rust tests that use the database: db.sh sets DATABASE_URL from the vault.
./db.sh test --workspace --exclude axon-server
# On its own: a combined run would unify axon-api's testkit feature into axon-server.
./db.sh test -p axon-server
# Regenerate backend/.sqlx after changing a query.
./db.sh prepare
./db.sh test -p axon-server --all-features

./js.sh install
./js.sh check   # typecheck, lint, format, all tests, build
./js.sh audit

# Script tests take minutes: pass a file name part to run only the matching files.
AXON_TEST_JOBS=8 bash tests/scripts/run.sh [name]
bash scripts/ci/clippy.sh
bash scripts/ci/testkit-free.sh
bash scripts/ci/rust-toolchain-sync.sh
bash scripts/ci/bridge-clippy.sh
bash scripts/ci/openapi-breaking.sh
bash app/tool/check-android-release.sh <apk>
bash docker/ci/check.sh
bash docker/ci/smoke.sh
```

Scoped web tests, in `web/`: `pnpm exec vitest run <path>`.

Scoped Flutter and bridge commands:

```bash
cd app
dart --suppress-analytics format --output=none --set-exit-if-changed lib test integration_test
flutter analyze --suppress-analytics
flutter test test/<file>.dart --suppress-analytics
flutter test integration_test/smoke_test.dart -d <device> --dart-define-from-file=config/development.json --suppress-analytics
cd rust
cargo clippy --all-targets --all-features -- -D warnings
cargo clippy --lib -- -D warnings
cargo test --lib
# From the repository root, with the development database:
./db.sh test --manifest-path ../app/rust/Cargo.toml --features testkit --test bridge
```

## Rules

- Before writing or starting any plan that touches UI, read the [design system](docs/design/system/README.md) and relevant component examples. Reuse tokens and shared components. Plan visual, responsive and accessibility checks.
- US English in everything, including identifiers and wire values.
- Every concern has one owner: read the [ownership table](docs/contracts/01.%20Vision%20and%20architecture.md#dry-and-ownership) before adding a helper.
- Generated files are regenerated, never edited by hand: `backend/openapi.json`, `backend/catalog/models.json`, `backend/catalog/reasoning_efforts.json`, `backend/.sqlx/`, `web/src/api/schema.d.ts`, `web/src/styles/tokens.css`, `app/lib/ui/theme/tokens.g.dart`, `app/lib/bridge/`, `app/rust/src/frb_generated.rs`, `app/lib/l10n/generated/`.
- `0001_InitialSchema.sql` is edited in place until the first release ([Data model](docs/contracts/01.%20Vision%20and%20architecture.md#data-model)).
- `.dockerignore` is an allowlist: a new build input outside `backend/`, `web/` and `docker/web/` must be allowed there.
- Commits are Conventional Commits.

Rust ([Rust practices](docs/contracts/01.%20Vision%20and%20architecture.md#rust-practices)):

- `reqwest` only through [`axon-http`](docs/contracts/02.%20Foundation.md#axon-http).
- Library errors are `thiserror`; only `axon-server`, `axon-cli`, the `axon` bin and `xtask` use `anyhow`.
- No `unwrap`, `expect` or `panic!` outside tests, and no blocking calls on runtime threads.
- Secrets are `secrecy` types, every `#[instrument]` uses `skip_all`, and new secret handling gets a redaction test.
- Silence a lint that cannot be fixed with a scoped `#[expect(…, reason = "…")]`, not `#[allow]`. Generated code keeps the `#[allow]` its generator writes.
- `[profile.dev] debug = "line-tables-only"` stays the committed default.

## Development identity

- Hosts are `axongw.local`; seeded accounts are `@axongw.dev`. The README lists their initial passwords.
- `docker/zitadel/steps.yaml` creates the admin, and only when the Zitadel database is empty: editing it does not change an existing instance.
- `cargo xtask zitadel-bootstrap` creates the member and writes `backend/config/local.toml`, but keeps an existing `auth.bootstrap` there.

## Contracts, specs and plans

- Contracts: `docs/contracts/NN. Title.md`. They are one consistent set: a disagreement is fixed in the contracts.
- Specs: `docs/specs/`, and plans: `docs/plans/`, both named `YYYY-MM-DD-kebab-name.md`. ADRs: `docs/adr/`.
- A plan's companions: `-deferred.md` (agent work with a trigger), `-verification.md` (human checks), `-verification-deferred.md` (human checks waiting on an outside condition), and their `-done` forms.

## Operator scripts

Six root scripts, each a `.sh` and `.ps1` twin, own every operator task: `vault`, `cert`, `compose`, `db`, `doctor`, `js`. Run `<script> help` for usage. Read [docs/scripts.md](docs/scripts.md) before using `--force`, `--no-stop`, `ADMIN_DATABASE_URL` or any qa or production command. PowerShell spells flags `-Force`, not `--force`.

- Run the stack only through `compose`, never a hand-written `docker compose -f` chain, which skips its guards.
- Run one environment per host: container names are shared.
- Ask the user before `compose down --volumes`, `db drop` or `db restore`: they delete or overwrite data.
- `compose up` never builds in qa and production. Run `compose build qa` before `compose up qa`. Never run `compose build production` on a deployment host: it moves the pinned image tag to whatever is checked out.
- Never print vault values or `DATABASE_URL`, and never pass a secret on a command line.
- Backups in `!ref/backups/` are unencrypted user data: delete them when done.
