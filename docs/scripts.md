# Operator scripts

Six scripts at the repository root drive the local stack and the operator tasks. Each is a twin: `<name>.sh` for Bash (Linux, macOS, Git Bash) and `<name>.ps1` for PowerShell 7. They take the same commands and return the same exit codes, with the same help apart from the script name and flag spellings.

## Conventions

- **Flag spellings.** Bash uses `--flag`, PowerShell uses `-Flag`: `--app` and `-App`, `--volumes` and `-Volumes`, `--force` and `-Force`, `--no-stop` and `-NoStop`, `--new-password` and `-NewPassword`.
- **Help.** Each script prints the same six sections, in order: `USAGE`, `COMMANDS`, `OPTIONS`, `EXAMPLES`, `EXIT CODES`, `MORE`. `help`, `-h`, `--help` and no argument print it and exit `0`. The Bash halves keep to Bash 3.2, the version macOS ships.
- **Exit codes.** `0` success, `1` refused guard, unconfirmed prompt or failure, `2` usage error. `compose` passes `docker compose`'s own code where it overlaps; `vault check` returns `3` on a difference; `js` turns any nonzero pnpm code into `1`.
- **Any folder.** Every script finds the repository root from its own location, so it runs from any directory.
- **No secret on screen or on a command line.** `compose config` shows vault files as paths (`--no-env-resolution`); `doctor` names keys, never values; `vault` reads passwords from standard input; `db` runs inside `axon-postgres` as the container's own user for a local target, runs in an ephemeral `postgres:18` container for `ADMIN_DATABASE_URL`, and passes no password as an argument.
- **Confirmation.** `compose down --volumes` asks you to type the environment name; `db drop` asks you to type `axon`; `db restore` against `ADMIN_DATABASE_URL` asks you to type `<host>/<database>`, and a local restore requires the app services stopped. An empty answer or no input is a no. `--force` skips the question in development and qa where the command allows it; production is stricter.
- **One environment per host.** The Compose project name `axon` and container names are shared across environments (for example `axon-postgres`, `axon-nginx-infra`, and in qa and production `axon-api`, `axon-worker` and `axon-web`), so one Docker host runs one environment at a time. The `compose up`, `down` and `restart` commands, and `db drop`, refuse when an existing `axon-postgres` belongs to another environment.

## First run

Follow the [First-run sequence](../README.md#first-run-sequence). In short: development secrets (`vault`, either `init` for new contributors or `unpack` for maintainers), the development certificate (`cert setup`), the `axongw.local` hosts entry, the development infrastructure (`compose up`), Zitadel bootstrap (`cargo xtask zitadel-bootstrap` in `backend/`), the readiness check (`doctor check`), and the native server (`cargo serve`).

## `compose`

Runs Docker Compose for one environment: `docker/docker-compose.yml` plus exactly one overlay, always passed with `-f` by the script. Project name `axon`; services and containers are prefixed `axon-`.

| Command   | Action                                                                                                                                                                              |
| --------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `up`      | Start the stack in the background and wait until healthy. Development also uses the `app` profile when `--app` is given; qa and production use existing images only (`--no-build`). |
| `down`    | Stop and remove the stack's containers. With `--volumes`, also remove named volumes after confirmation.                                                                             |
| `restart` | Restart running containers of the stack.                                                                                                                                            |
| `ps`      | List containers of the stack.                                                                                                                                                       |
| `logs`    | Follow container logs (one service, or all).                                                                                                                                        |
| `config`  | Print the resolved compose configuration without expanding vault files (`--no-env-resolution`).                                                                                     |
| `build`   | Build the stack's images. qa also tags the version and Git commit; production replaces `AXON_SERVER_IMAGE` and `AXON_WEB_IMAGE`, so never run it on a deployment host.              |

Every command takes an environment, default `development`; qa and production need the settings of `docker/.env`. Flags: `--app` (up, development only), `--volumes` (down), `--force` (down `--volumes`: skip confirmation in development and qa; required in production, which still asks). Destructive commands check the `axon-postgres` environment label first. Read-only commands (`ps`, `logs`, `config`) and `build` do not check for another environment.

```bash
./compose.sh up
./compose.sh up development --app
./compose.sh logs development axon-postgres
./compose.sh down development --volumes --force
./compose.sh build qa
```

## `db`

Owns the axon database.

| Command   | Action                                                                                                                   |
| --------- | ------------------------------------------------------------------------------------------------------------------------ |
| `psql`    | Open psql against the database (local container or `ADMIN_DATABASE_URL`).                                                |
| `backup`  | Write a custom-format dump to `!ref/backups/axon-<env>-<UTC>.dump` (owner-only, unencrypted).                            |
| `restore` | Restore a dump in one transaction; app services must be stopped.                                                         |
| `drop`    | Empty every non-system schema in place and recreate an empty `public`; development restarts the app services it stopped. |
| `prepare` | Refresh `backend/.sqlx/` from a scratch database `axon_prepare` on the development server.                               |
| `test`    | Run `cargo test` in `backend/` against the development database; every argument after `test` passes through unchanged.   |

`psql`, `backup` and `restore` take an explicit environment (`development`, `qa` or `production`); `drop` also takes `--no-stop` (required in qa and production, a usage error in development) and `--force` (development and qa only; refused in production). Duplicate, unknown or misplaced options are usage errors; `restore` has no force flag.

`ADMIN_DATABASE_URL` is honored only by `psql`, `backup` and `restore`. It must be one `postgres[ql]://user:password@host[:port]/database` target with a nonempty password, no percent-encoded control bytes, a plain database name (at most 63 ASCII bytes, not `zitadel`, `postgres` or `template*`) and an optional validated `sslmode`. Loopback and unspecified hosts are refused because inside the container they name the container itself. With it set, the client runs in an ephemeral `postgres:18` container instead of `axon-postgres`; credentials reach it through `--env` names, never arguments. `drop` refuses whenever `ADMIN_DATABASE_URL` is set, even empty. `restore` against an admin target prints the decoded host and database, warns that local service checks cannot see remote writers, and asks you to type `<host>/<database>`. Backups are unencrypted user data: store them safely and delete the local dump when done.

```bash
./db.sh psql development
./db.sh backup development
./db.sh restore development ./axon-development-20260101T000000Z.dump
./db.sh drop development
./db.sh prepare
./db.sh test -p axon-data
```

## `vault`

Manages the encrypted archive `!ref/vault.7z` and the extracted `!ref/vault/<env>/` folders. The archive is AES-256 with encrypted names.

| Command  | Action                                                                              |
| -------- | ----------------------------------------------------------------------------------- |
| `init`   | Write every missing vault file and key; all environments when `env` is left out.    |
| `unpack` | Extract `!ref/vault.7z` into `!ref/vault/`.                                         |
| `pack`   | Pack `!ref/vault/` into `!ref/vault.7z`.                                            |
| `check`  | Compare the archive with the extracted files by SHA-256; exit `3` when they differ. |

`--force` on `init` writes an environment that the archive holds but that is not unpacked; on `unpack` it replaces extracted files that differ from the archive or exist only on disk; on `pack` it drops files that are in the archive but no longer on disk. `--new-password` on `pack` changes the archive password and asks twice. Passwords are read from standard input and never on a command line.

```bash
./vault.sh init development --force
./vault.sh unpack
./vault.sh check
./vault.sh pack --new-password
```

## `doctor`

Read-only readiness check for a machine and an environment's vault. `check [env]` defaults to `development`.

| Command | Action                                                                                                            |
| ------- | ----------------------------------------------------------------------------------------------------------------- |
| `check` | Run the readiness checks for the chosen environment and print one `PASS`, `WARN`, `FAIL` or `SKIP` row per check. |

`AXON_DOCTOR_ONLY` is a comma-separated list of exact row names with no empty items. `tools` selects every tool row; individual tool names select one; qa and production accept only `vault` and `deployment`. Development rows, in order: `docker`, `cargo`, `sqlx`, `7z`, `openssl`, `pnpm`, `flutter`, `vault`, `certificate`, `certificate-trusted`, `hosts`, `postgres`, `migration`, `identity`, `zitadel-bootstrap`, `web-packages`. qa and production check `vault` then `deployment`. `AXON_DOCTOR_OFFLINE` accepts empty or `0` for online and `1` to mark the selected `postgres`, `migration` and `identity` probes `SKIP` without calling them; any other value is a usage error. Exit `0` when no row is `FAIL` (`WARN` and `SKIP` rows included), `1` when any row is `FAIL` or a guard fails, `2` for usage.

```bash
./doctor.sh check
./doctor.sh check qa
AXON_DOCTOR_ONLY=tools,vault ./doctor.sh check development
AXON_DOCTOR_OFFLINE=1 ./doctor.sh check development
```

## `cert`

Generates and trusts the development TLS certificate for `axongw.local`.

| Command | Action                                                                                                                  |
| ------- | ----------------------------------------------------------------------------------------------------------------------- |
| `setup` | Generate the dev CA and server certificate, then trust the CA.                                                          |
| `gen`   | Generate the dev CA and `axongw.local` server certificate; renew the server certificate when it expires within 30 days. |
| `trust` | Install the dev CA into the OS root store, replacing an older `Axon Development CA`.                                    |

`--force` on `gen` or `setup` replaces the CA and server certificate; the new CA must be trusted again. `gen` is idempotent by default so reruns preserve the trusted CA; an incomplete CA without `--force` is refused. The hosts entry `127.0.0.1 axongw.local` is documented in the [README](../README.md#first-run-sequence), not written by the script, because it needs an administrator. On Windows, `certutil -addstore Root` runs elevated; on Linux, `update-ca-certificates` or `trust anchor`, plus `~/.pki/nssdb` when NSS `certutil` is installed; on macOS, the System keychain.

```bash
./cert.sh setup
./cert.sh gen
./cert.sh gen --force
./cert.sh trust
```

**Windows curl.** If `curl.exe -V` lists Schannel, curl uses the Windows certificate store and checks revocation separately. The development CA signs the server certificate without publishing a revocation list. If `doctor.ps1 check` passes the certificate and trust checks but curl reports `CRYPT_E_NO_REVOCATION_CHECK`, pass `--ssl-revoke-best-effort` on the request or use PowerShell's `Invoke-RestMethod`:

```powershell
curl.exe --ssl-revoke-best-effort https://axongw.local:44400/.well-known/openid-configuration
Invoke-RestMethod https://axongw.local:44400/.well-known/openid-configuration
```

`--ssl-revoke-best-effort` keeps chain and hostname verification enabled while tolerating missing or offline revocation list distribution points. Keep the option local to the request rather than weakening Windows-wide curl settings. See [curl on Windows](https://curl.se/docs/sslcerts.html) and [the option reference](https://curl.se/docs/manpage.html#--ssl-revoke-best-effort).

**WSL.** WSL keeps its own Linux trust store, separate from Windows. After running `./cert.ps1 setup` on Windows, install the existing CA inside your WSL distribution without regenerating it:

```bash
./cert.sh trust
```

WSL mirrors the Windows `hosts` file automatically unless `generateHosts = false` is set in `/etc/wsl.conf`; if it is disabled, add `127.0.0.1 axongw.local` to `/etc/hosts` inside WSL as well.

**p11-kit trust stores.** `trust anchor --store` keeps an older Axon CA after `./cert.sh setup --force`: the old and new CA can both be present. Find them with `trust list --filter=ca-anchors`, remove each with `sudo trust anchor --remove '<its pkcs11: URI>'`, and then run `./cert.sh trust`. Two entries carry the same label, so remove both.

**Firefox.** On Windows and macOS, set `security.enterprise_roots.enabled` to `true` in `about:config` so Firefox reads the system store. On Linux, add the CA to the profile's own NSS store:

```bash
certutil -d "sql:<profile folder>" -A -t "C,," -n "Axon Development CA" -i docker/shared/nginx/certs/axon-dev-ca.crt
```

Profiles are under `~/.mozilla/firefox/` where that folder exists, under `~/.config/mozilla/firefox/` for new profiles since Firefox 147, and for the snap under `~/snap/firefox/common/.mozilla/firefox/`.

## `js`

Runs pnpm for the web client in `web/` and runs its gate. Every command but `help` needs `web/package.json`; a checkout without it fails with `web/package.json not found; this checkout has no web client`. Commands run pnpm with `web/` as the working directory so version managers see the pin. No command takes an option or a second argument.

| Command       | Action                                                                                                                                               |
| ------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `install`     | `pnpm install`.                                                                                                                                      |
| `update`      | `pnpm update`.                                                                                                                                       |
| `self-update` | `pnpm self-update`; updates pnpm itself and moves the `packageManager` pin in `web/package.json`.                                                    |
| `build`       | `pnpm run build`.                                                                                                                                    |
| `check`       | `pnpm run typecheck`, then `lint`, `format:check`, `test` and `build`, stopping at the first failure.                                                |
| `clean`       | Remove `web/node_modules`, `web/dist`, `web/coverage`, `web/test-results` and `web/playwright-report` without pnpm; leaves the rest of `web/` alone. |
| `list`        | `pnpm list`.                                                                                                                                         |
| `audit`       | `pnpm audit --audit-level high`, the level CI uses.                                                                                                  |
| `outdated`    | `pnpm outdated`.                                                                                                                                     |

Any nonzero code from pnpm becomes `1`, so a tool's own usage error (`2`) does not read as `js`'s usage error. For `audit` and `outdated`, exit `1` also means something was found. `clean` prints `removed web/<name>` for each folder it removes and needs no pnpm; every command besides `clean` and `help` fails with exit `1` when pnpm is missing.

```bash
./js.sh install
./js.sh check
./js.sh clean
```

## Tool overrides

The shared library (`scripts/lib/common.{sh,ps1}`) finds tools in this order:

- `AXON_DOCKER` overrides the `docker` executable; otherwise `docker` is found on `PATH`.
- `AXON_7Z` overrides 7-Zip; otherwise `7z` or `7zz` on `PATH`, then the default Windows install folder.
- `AXON_OPENSSL` overrides OpenSSL; otherwise `openssl` on `PATH`, then the Git for Windows locations.

## Tests

The script tests run each twin against the fakes in `tests/scripts/fakes/` and compare exit codes, output and tool calls.

```bash
bash tests/scripts/run.sh
bash tests/scripts/run.sh vault
AXON_TEST_JOBS=8 bash tests/scripts/run.sh
AXON_TEST_SHARD=1/4 bash tests/scripts/run.sh
```

A positional argument filters test files by name. `AXON_TEST_JOBS` sets the parallel worker count (default `1`). `AXON_TEST_SHARD=<i>/<n>` selects every `n`-th file in name order starting at `i` (default `1/1`). With `CI` set, a missing `pwsh` fails instead of skipping the PowerShell halves.
