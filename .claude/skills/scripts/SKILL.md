---
name: scripts
description: Use when running, stopping, building, or inspecting the stack, database, vault, certificates, machine checks, or web packages in this repository.
---

# Operator scripts

Six root scripts own every operation; run the `.sh` or `.ps1` twin from any folder. They carry the flags, guards and Windows/Linux tool lookup, so do not reimplement their commands.

## Ownership

- `compose` owns the Docker stack: `docker/docker-compose.yml` plus one of `docker/docker-compose.development.yml`, `docker/docker-compose.qa.yml` or `docker/docker-compose.production.yml`. Project `axon`; development runs `axon-postgres`, `axon-zitadel`, `axon-zitadel-login`, `axon-nginx-infra` and the app profile's `axon-server`, `axon-web`, `axon-nginx-app`; qa and production run `axon-postgres`, `axon-api`, `axon-worker`, `axon-web`; network `axon-net`; volume `axon-<env>-pgdata`.
- `db` owns the database: psql, backup, restore, drop, prepare and tests.
- `vault` owns the encrypted archive `!ref/vault.7z` and `!ref/vault/<env>/`.
- `cert` owns the development CA and `axongw.local` certificate under `docker/shared/nginx/certs/`.
- `doctor` owns read-only machine and deployment checks.
- `js` owns pnpm in `web/` and the web quality gate.

## Common commands

```bash
./compose.sh up                 # start the development infrastructure
./compose.sh up development --app   # also start axon-server, axon-web, axon-nginx-app
./compose.sh logs development axon-postgres
./compose.sh down               # stop containers; --volumes also removes data
./doctor.sh check               # readiness rows; no FAIL means ready
./cert.sh setup                 # generate and trust the development CA
./vault.sh unpack               # extract the committed vault
./vault.sh pack                 # pack !ref/vault/ back into the archive
./vault.sh check                # compare archive and extracted files; exit 3 differs
./db.sh psql development
./db.sh test -p axon-data       # cargo test against the development database
./db.sh prepare                 # refresh backend/.sqlx from a scratch database
./js.sh install                 # install web packages
./js.sh check                   # whole web gate: typecheck, lint, format, test, build
./js.sh clean                   # remove the five generated web folders
```

## Rules

- Never type `docker compose -f` by hand. The scripts pass the base file and exactly one overlay, pin `-p axon`, and check the `axon-postgres` environment label; a hand-written chain skips those guards.
- Run one environment per host. The Compose project name `axon` and container names such as `axon-postgres` and `axon-web` are shared across `development`, `qa` and `production`, so a second environment's `up`, `down` or `restart` would replace or stop the first one's stack.
- Never run `./compose.sh build production` on a deployment host. It moves the tag named by `AXON_SERVER_IMAGE` and `AXON_WEB_IMAGE` to whatever is checked out, so production would run an image nobody promoted. `up` never builds in qa and production: run `./compose.sh build qa` before `./compose.sh up qa`, and pin promoted images for production.
- Ask the user before `./compose.sh down --volumes`, `./db.sh drop` or `./db.sh restore`. These remove data or overwrite it; restore also requires all writers stopped, and production `down --volumes` needs `--force` and still asks.
- Never print vault values or pass secrets on a command line. Use `compose config`, `doctor`, and the scripts' own handling; backups in `!ref/backups/` are unencrypted user data and must be deleted when done.
- Use `./db.sh test` and `./db.sh prepare` instead of setting `DATABASE_URL` yourself. They build it from the vault, use the development server on IPv4 loopback, and `prepare` uses a throwaway scratch database so a stale development database cannot leak into `backend/.sqlx/`.
- For a scoped web test, run `pnpm exec vitest run <path>` in `web/`. `./js.sh check` runs the whole gate (typecheck, lint, format check, test, build) and stops at the first failure, so it is for the full check, not one file.

Full commands, flags, exit codes, trust-store notes and tests: [docs/scripts.md](../../../docs/scripts.md).
