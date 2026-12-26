# I5: Database Script and Doctor Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give operators matching Bash and PowerShell commands for database maintenance, SQLx development and read-only readiness checks, and prove that resetting development leaves Zitadel intact.

**Architecture:** Keep argument handling and policy in the root twins. Build on the shared script library for paths, vault reads, Docker, confirmation and the development endpoint. Keep the reset statement in one SQL file and exercise both implementations through the existing sandbox and fake tools before using disposable Postgres 18 data.

**Tech Stack:** Bash 3.2, PowerShell 7, Docker Compose v2+, PostgreSQL 18 clients, OpenSSL, curl, Rust 1.100.1, SQLx 0.9 (currently locked at 0.9.1).

**Spec:** [Contract 03 I5](../contracts/03.%20Infrastructure%20and%20tooling.md#i5-database-script-and-doctor), especially [operator scripts](../contracts/03.%20Infrastructure%20and%20tooling.md#operator-scripts), [vault layout](../contracts/03.%20Infrastructure%20and%20tooling.md#layout), [Docker](../contracts/03.%20Infrastructure%20and%20tooling.md#docker) and [phase risks](../contracts/03.%20Infrastructure%20and%20tooling.md#risks-and-checks-at-phase-start). Read [01 ownership](../contracts/01.%20Vision%20and%20architecture.md#dry-and-ownership) and [02 Foundation](../contracts/02.%20Foundation.md) on configuration, migrations and offline builds.

I4 recorded its exit at `fbc6d20`. F4 supplies `backend/crates/data/migrations/0001_InitialSchema.sql`. The [I3 proxy follow-up](2026-12-21-i3-compose-and-postgres-deferred-done.md) falls due in Task 4. Postgres still publishes only IPv4 in `docker/docker-compose.development.yml`. The dual loopback binding is for nginx. I4's human trust and sign-in checks remain separate. I6 owns deployment overlays, I7 CI, I8 operator docs and `js`, and 04 the clients. No migration edits, `db migrate`, new images or client scaffolding here.

## Global Constraints

- Run script commands from the root in Git Bash on Windows, with `pwsh` available for both halves. Run direct Cargo commands from `backend/`. Root scripts work from any caller directory.
- Follow `compose.{sh,ps1}` for strict mode, US English, aligned help (`USAGE`, `COMMANDS`, `OPTIONS`, `EXAMPLES`, `EXIT CODES`, `MORE`), and flag spellings. Help, `-h`, `--help` and no arguments print help and exit 0. Success 0, failure or refusal 1, usage 2. Treat the doctor table's default as the default environment of `check`. Reconcile that wording in Task 7.
- Keep Bash 3.2 compatibility including empty arrays under nounset. Use PowerShell 7.0-compatible APIs, literal paths, case-sensitive comparisons for data, and restore location and process environment in `finally`. Match shared library changes in each commit. Scope `MSYS_NO_PATHCONV=1` per call where MSYS would rewrite arguments (`docker exec`, `docker run`, `openssl`, `icacls`/`whoami`, `certutil`).
- Treat vault files as data. No secret in argv, traces, errors, test logs or git. Use synthetic markers and assert absence from both streams and the normalized tool log. Never print a connection URL containing credentials. Never let tests inherit a real admin target.
- Each test below is a named `t_case` in the indicated file, using `t_sandbox`, `twin`, `each_half` and the existing assertions. Test exact calls and ordering as well as parity. Include missing-tool cases with a restricted PATH. No real Docker, database, downloads, privilege changes or trust-store changes in the harness.
- Stage only each task's files. Use LF and `git add --chmod=+x` for new executable Bash scripts and extensionless fakes. Preserve unrelated work. The I4 follow-ups under `backend/xtask/` and `cert.*` are already committed (`47a9be5`, `d6c9ded`).

## Review Focus

1. A stale environment label or a leftover `ADMIN_DATABASE_URL` must stop a destructive operation before the first mutation. The label describes only the local container, never an external target (Tasks 1–3).
2. An interrupted backup or a PowerShell text pipeline can leave a plausible but unreadable dump (Task 2).
3. A partial stop, SQL failure or failed restart must leave a truthful exit status and recover only the services originally running (Task 3).
4. A concurrent prepare, a failed migration or a changed development port must never put the application database or another run's scratch data at risk (Task 4).
5. Missing dependencies, an offline run and a fresh empty database must remain distinguishable from a genuine checksum mismatch (Tasks 5–6).

## File map and decisions

| Owner                                                                                                        | Responsibility                                                                                         |
| ------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------ |
| `db.sh`, `db.ps1`, `scripts/lib/db-reset.sql`                                                                | Six commands, guarded service lifecycle, archive streams, one shared reset statement                   |
| `scripts/lib/common.sh`, `scripts/lib/common.ps1`                                                            | Reusable endpoint, Docker and read-only Postgres access alongside existing helpers                     |
| `doctor.sh`, `doctor.ps1`                                                                                    | Row selection, probes, fixes and aggregate status                                                      |
| `tests/scripts/lib.sh`, `tests/scripts/fakes/`, `tests/scripts/test_db*.sh`, `tests/scripts/test_doctor*.sh` | Isolated inputs, scripted failures, call parity, behavioral assertions                                 |
| `backend/crates/data/tests/repos/user_changes.rs`                                                            | I3 loopback regression only: the proxy, `pool_for_the_listener` and the listener reconnect/probe tests |

The following choices fill gaps in 03. Keep their tests and help together. Honor `ADMIN_DATABASE_URL` for `psql`, `backup` and `restore` only, as 03 says. `drop` refuses with 1 whenever it is set, even to an empty value, because the label check cannot vouch for a remote server and every environment's database is named `axon`. `restore` to an admin target always asks for a typed `<host>/<database>`. Run external clients in an ephemeral `docker run --rm -i` container on `postgres:18` (with `-t` for interactive `psql`), so admin mode needs only Docker and works against managed Postgres or from a workstation running another environment's local stack, with no `axon-postgres` container or label check. Leave `prepare`, `test` and development diagnostics on the configured development server. For restore, require observable stopped app containers and remind the operator to stop native or remote writers. Only drop accepts `--no-stop` as the qa/production assertion. A live destructive check needs disposable data. Never redirect an existing developer stack to make a test pass.

---

### Task 1: Establish database routing and interactive psql

**Files** — Create `db.{sh,ps1}` and `tests/scripts/test_db_cli.sh`. Modify `scripts/lib/common.{sh,ps1}`, `tests/scripts/lib.sh`, `tests/scripts/fakes/_core.sh`, `tests/scripts/test_harness.sh`, `tests/scripts/test_common.sh` and `tests/scripts/fixtures/call-common.{sh,ps1}`.

**Interfaces** — Reuse `axon_parse_env`, `axon_docker_exec`, `axon_check_postgres_env` and their PowerShell peers. Add a strict mode to the label check (`axon_check_postgres_env ENV [required]`, `Test-AxonPostgresEnvironment -Expected ENV [-Required]`, success/boolean): keep `compose`'s existing non-required `docker inspect` format untouched, and in strict mode inspect both `.State.Running` and the `axon.env` label so absent, unlabeled, wrong-env and stopped containers fail before prompts, service stops or `exec`. Add `axon_pg_local DB TOOL [ARG...]` / `Invoke-AxonLocalPostgres -Database NAME -Tool NAME -Arguments STRING[]` returning the native status via Bash or `$LASTEXITCODE` (taking `DB` so Task 4 reuses it against `postgres`). The db-local dispatcher `db_pg TOOL [ARG...]` / `Invoke-DbPostgres -Tool NAME -Arguments STRING[]` selects local (`axon`) or admin settings. Keep secrets out of function output.

- [ ] **1. Write the CLI and harness cases.** Clear inherited `ADMIN_DATABASE_URL`, `PGPASSWORD`, `DATABASE_URL`, `AXON_HOSTS_FILE`, `AXON_DOCTOR_*` and all 13 `deployment` env vars (`AXON__SERVER__*`, `AXON__AUTH__*`, `AXON_WEB_*`, `AXON_SERVER_IMAGE`) in both halves unless explicitly seeded. Add per-call fake replies by invocation number stored in a per-half state directory reset on every `twin_run` (never writing counters into shared `AXON_FAKE_DIR`), checking `<tool>.<subcommand>.<N>` then `<tool>.<N>` before falling back to current subcommand/tool behavior. Record only synthetic equality checks for expected environment values. Verify unchanged legacy behavior in `test_harness.sh`, and add direct `test_common.sh` coverage for strict vs non-strict `axon_check_postgres_env` and `axon_pg_local`.

```bash
# help_and_usage, from the harness's unrelated cwd
twin db
t_eq 0 "$SH_RC" help
twin db psql
t_eq 2 "$SH_RC" missing_env
t_eq "" "$(cat "$SH_LOG")" no_docker
twin db psql staging
t_eq 2 "$SH_RC" bad_env
```

Cover extra arguments, all help spellings, all three environments, Docker unavailable, failed inspect, absent/wrong label, stopped container, stdin preserved, and nonzero `psql` exits (including `2` and `3`, both mapped to script exit `1`, never `2`). For admin URLs test percent-encoded credentials including `@` and `:`, empty/missing password rejection, percent-encoded NUL and control bytes (`%00`–`%1F`, `%7F`), leading-hyphen usernames, port, bracketed IPv6, valid and invalid `sslmode`, missing database, malformed escapes, multiple path segments, conninfo-like names containing `=`, reserved names including encoded and mixed-case forms, and unsupported parameters. Reject loopback hosts (case-insensitive `localhost`, `localhost.`, `127.0.0.0/8`, `[::1]`, `[0:0:0:0:0:0:0:1]`, `[::ffff:127.0.0.1]`) and unspecified addresses (`0.0.0.0`, `[::]`, `[0:0:0:0:0:0:0:0]`), and assert the hint. Assert admin mode succeeds without inspecting `axon-postgres`, and no rejected case can reach `docker run`.

- [ ] **2. Run** `bash tests/scripts/run.sh db_cli`. Expect missing twins. Run `bash tests/scripts/run.sh harness` and `bash tests/scripts/run.sh common` to check the new fake controls and helper cases.
- [ ] **3. Implement the common path and psql.** Parse the verb before its arguments (`db.ps1` from `$args`, see Task 4). Require explicit `development|qa|production` for maintenance. For local mode inspect with closed stdin and require the running container and exact label even with force. For local execution use a fixed container-side `sh -c` script expanding the container's own `POSTGRES_USER`, socket default, the passed database name, and positional arguments. Use `psql -X -v ON_ERROR_STOP=1`, `docker exec -i`, adding `-t` only when both stdin and stdout are interactive terminals. Preserve piped input and map any nonzero child status to exit `1`.
- [ ] **4. Implement admin routing.** Accept a single `postgres[ql]://user:password@host[:port]/database` target with optional validated `sslmode` (`disable`, `allow`, `prefer`, `require`, `verify-ca`, `verify-full`). Parse components and reject empty/missing password and percent-encoded control bytes (`%00`–`%1F`, `%7F`) before decoding once. Refuse malformed or empty overrides, controls, ambiguous targets and unsupported options without echoing input. Validate the decoded database as a plain identifier (letters, digits, underscore and hyphen, at most 63 ASCII bytes, no leading hyphen), reject `postgres`, `zitadel` and `template*` case-insensitively. Run via `docker run --rm -i` (adding `-t` only for an interactive `psql` terminal) on `postgres:18`, with no local `axon-postgres` label check. Pass credentials and SSL mode through scoped `PGPASSWORD` (and `PGSSLMODE` when present) using Docker `--env NAME` by name only, and pass host/port/user/database via explicit libpq fields safe against leading-hyphen usernames (`PGUSER` or `--username=...`). Never interpolate data into shell source. Refuse loopback or unspecified hosts (including case-insensitive `localhost`, `localhost.`, expanded and IPv4-mapped IPv6 loopback) with `1`: inside the container they mean the container, not the operator's machine. The hint names `host.docker.internal` for Docker Desktop, or else an address the container can reach. Expose the decoded host and database, never the credentials, for `restore`'s confirmation. Keep host credentials out of unrelated children.
- [ ] **5. Run** `bash tests/scripts/run.sh db_cli`, `bash tests/scripts/run.sh harness`, `bash tests/scripts/run.sh common` and `bash tests/scripts/run.sh compose`. Expect zero failures and identical calls.
- [ ] **6. Commit** `feat(scripts): route guarded database sessions through Postgres`.

### Task 2: Back up and restore without corrupting bytes

**Files** — Modify `db.{sh,ps1}`, `scripts/lib/common.{sh,ps1}` for stream support, and `tests/scripts/fakes/_core.sh` / `tests/scripts/fakes/docker{,.ps1}` for raw streams and stdin capture. Create `tests/scripts/test_db_archive.sh`.

**Interfaces** — Extend Task 1's `exec`/`run` path with optional binary input or output file streams. Add `db_running_apps ENV` / `Get-DbRunningApps -Environment ENV` returning one active service name per line in canonical order, with a distinct failure status for an unsuccessful query. Task 3 reuses this snapshot.

- [ ] **1. Write** `backup_bytes_and_permissions`, `backup_failure_and_collision`, `restore_transaction` and `restore_refuses_writers`. Use a file fixture, never a shell variable for bytes.

```bash
printf 'PGDMP\000\377\r\n' > "$T_TMP/archive"
# In each_half after backup, with dump set to the sole new file
t_match '^axon-development-[0-9]{8}T[0-9]{6}Z\.dump$' "$(basename "$dump")" name
t_true bytes cmp "$T_TMP/archive" "$dump"
```

Assert owner-only access, no overwrite (collision exits 1 without replacing the existing dump), no partial dump on error, stderr passthrough alongside binary output, and an actionable unencrypted-data deletion warning. Feed the same bytes back from a caller-relative path containing spaces, capture fake stdin to a file and assert byte-for-byte equality with `cmp`. Assert missing input, running or restarting writers, failed status queries and wrong environment (local mode) all prevent restore. With an admin target assert that EOF, a blank answer, the bare database name and a wrong host each give 1 with no `pg_restore` invocation, and that the exact `<host>/<database>` proceeds. Verify native failure maps to 1.

- [ ] **2. Run** `bash tests/scripts/run.sh db_archive`. Expect unsupported commands.
- [ ] **3. Implement backup.** Use `pg_dump --format=custom` without TTY to a private temporary file under ignored `!ref/backups/`. Enforce owner-only access before writing (Unix `umask 077` / mode `0600`; on Windows restrict the ACL to the current user's SID via `FileSystemAccessRule` in PowerShell and `MSYS_NO_PATHCONV=1` `whoami /user /fo csv /nh` + `icacls /inheritance:r /grant:r "*<SID>:(F)"` in Git Bash). Publish only a successful, nonempty dump as `axon-<env>-<yyyyMMddTHHmmssZ>.dump` in UTC atomically with no clobber (`ln "$tmp" "$dst" && rm -f "$tmp"` in Bash—never `mv -n`, which exits 0 silently on collision—and 2-argument `[System.IO.File]::Move` in PowerShell). Clean up on failure or interruption. On PowerShell 7.0 use redirected process base streams, starting `CopyToAsync` / `ReadToEndAsync` for stdout, stderr and (for restore) stdin concurrently before `WaitForExit` and closing `StandardInput` after feeding, avoiding text conversion and pipe deadlocks. Exercise the native path by launching the Bash fake through `AXON_TEST_BASH` when the resolved tool is the test shim. Test permissions with native ACL inspection on Windows and mode checks on Unix.
- [ ] **4. Implement service discovery and restore.** Query active containers via `docker ps` (without `-a` and without `--filter status=running`, so crash-looping `restarting` writers are also detected) filtered by Compose project `axon` and formatted by service label. Intersect in canonical order with development's `axon-server axon-web axon-nginx-app` or qa/production's `axon-api axon-worker axon-web`. Empty success means stopped. Refuse on query failure or any active app. For an admin target, warn that local service checks cannot see remote writers, print the host and database, and require the typed `<host>/<database>` through `axon_confirm` / `Confirm-AxonAction` before streaming. There is no force flag for it. Resolve the file before changing directory. Stream it via `-i` to `pg_restore --single-transaction --exit-on-error --clean --if-exists --no-owner --dbname <target>`. Never use `--create`. Explain that restore replaces archived objects, requires trusted dumps and stopped writers, and leaves unrelated objects alone.
- [ ] **5. Run** `bash tests/scripts/run.sh db`. Expect both halves to round-trip the binary fixture byte for byte with zero failures.
- [ ] **6. Commit** `feat(scripts): protect database backups and restore atomically`.

### Task 3: Reset schemas in place and recover the app

**Files** — Modify `db.{sh,ps1}`. Create `scripts/lib/db-reset.sql` and `tests/scripts/test_db_drop.sh`.

**Interfaces** — Consume Tasks 1–2, `axon_confirm PROMPT EXPECTED` / `Confirm-AxonAction`, and `axon_compose development --profile app stop|start SERVICE...` / `Invoke-AxonCompose`. No new public compose commands.

- [ ] **1. Write** `drop_guard_matrix`, `drop_one_statement` and `drop_recovery`. For each row assert status, prompt, ordered log and SQL input. Reject duplicate flags, unknown options and misplaced flags with 2.

| Environment | Arguments and stdin                                                                                               | Expected                                                        |
| ----------- | ----------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------- |
| development | EOF, blank, environment name, wrong case                                                                          | 1, no stop or SQL                                               |
| development | exact database name, or `--force` with EOF                                                                        | 0, stop only running subset, reset, restart subset              |
| development | `--no-stop`                                                                                                       | 2, unsupported                                                  |
| qa          | missing `--no-stop`, even with force                                                                              | 1, print stop instruction                                       |
| qa          | `--no-stop` with name or `--no-stop --force`                                                                      | 0, no service mutation                                          |
| production  | `--force` (alone or with `--no-stop` in either order), even with correct name                                     | 1, no mutation                                                  |
| production  | `--no-stop`, EOF or wrong name                                                                                    | 1, no SQL                                                       |
| production  | `--no-stop`, exact name                                                                                           | 0, SQL only, fakes exclusively                                  |
| any         | `ADMIN_DATABASE_URL` set (valid, malformed or empty), with every flag combination above that is not a usage error | 1, names the variable without its value, no prompt, stop or SQL |

Repeat refusal with a stopped foreign stack and with restarting app containers in qa/production. Include `drop development --force` with a remote admin URL ending in `/axon` as its own named case. Inject failed stop, SQL and start separately. Assert no SQL after stop failure, recovery attempted on partial stop and SQL failure, nonzero status for each failure, no start of initially stopped services, canonical service ordering, no changes to infrastructure.

- [ ] **2. Run** `bash tests/scripts/run.sh db_drop`. Expect missing reset behavior.
- [ ] **3. Implement the guards and recovery.** Refuse a set `ADMIN_DATABASE_URL` right after argument parsing and tell the operator to unset it. Reset always uses the local path and the database `axon`. Print the native-server reminder for development and the required stop instruction elsewhere. Complete validation and typed confirmation before stopping anything. Refuse observed active/restarting writers in qa/production even with the assertion. Snapshot development services in canonical order (`axon-server`, `axon-web`, `axon-nginx-app`), install cleanup before stop, and attempt start of the saved subset on success, error and catchable interruption. Skip compose completely for an empty snapshot. Report restart failures and list the affected services. Recheck target ownership before executing SQL.
- [ ] **4. Implement the single reset statement.** Feed the shared file to noninteractive psql with error-stop enabled. In one `DO` block assert `current_database() = 'axon'` (rejecting `postgres`, `zitadel`, `template*` and any other database), enumerate `pg_catalog.pg_namespace` excluding `information_schema` and the literal prefix `pg_` (never unescaped `LIKE 'pg_%'`), and use `format('DROP SCHEMA IF EXISTS %I CASCADE', ...)`. Recreate `public` with `CREATE SCHEMA public AUTHORIZATION pg_database_owner; GRANT USAGE ON SCHEMA public TO PUBLIC; REVOKE CREATE ON SCHEMA public FROM PUBLIC;` matching a fresh Postgres 18 `public` ACL. Never issue database-level drop/create in reset. Verify quoted names, a schema named `pgx`, rollback on a forced error and a repeat reset in Task 7.
- [ ] **5. Run** `bash tests/scripts/run.sh db`. Expect zero failures including restart and production refusal cases.
- [ ] **6. Commit** `feat(scripts): reset axon schemas with typed guards and service recovery`.

### Task 4: Prepare the offline cache and forward Cargo tests

**Files** — Modify `db.{sh,ps1}`, `scripts/lib/common.{sh,ps1}`, `tests/scripts/lib.sh`, `tests/scripts/test_common.sh`, `tests/scripts/fixtures/call-common.{sh,ps1}` and `backend/crates/data/tests/repos/user_changes.rs`. Create `tests/scripts/test_db_sqlx.sh`. Close `docs/plans/2026-12-21-i3-compose-and-postgres-deferred.md` as `2026-12-21-i3-compose-and-postgres-deferred-done.md` after live verification, updating the link above.

**Interfaces** — `axon_dev_db_url` / `Get-AxonDevDbUrl` returns the credential-free URL from `[database].url` in `backend/config/development.toml` or fails. Add `axon_check_dev_port PORT` / `Test-AxonDevPort -Port PORT` (status/boolean). Share its validated host, port and database extraction with doctor. Use `axon_vault_get` / `Get-AxonVaultValue` for `!ref/vault/development/postgres.env`. Limit secret construction to db.

- [ ] **1. Write** `test_forwards_verbatim`, `prepare_uses_scratch`, `prepare_cleans_up` and `missing_config_and_secrets`, plus direct `test_common.sh` coverage for `axon_dev_db_url` and `axon_check_dev_port`. Teach `twin_run` to bypass `twin_translate_arg` after `db test` only. Prove exact argv including the literal separator, a filter with spaces and help. The `twin` runner starts `pwsh -File`, which keeps `--`, so add `test_forwards_in_session` for the PowerShell half: run `./db.ps1` through `pwsh -Command` with `test -p axon-data`, `test --no-fail-fast -v` and `test --workspace '--' 'two words' --nocapture`, and compare the logged argv. Check cwd and synthetic child URL by equality inside fakes, emitting only pass/fail.

```bash
twin db test --workspace -- 'two words' --nocapture
t_eq 0 "$SH_RC" forwarded
t_eq $'cargo\ttest\t--workspace\t--\ttwo words\t--nocapture' "$(cat "$SH_LOG")" argv
```

Seed a different loopback port, a decoy URL in another section, embedded credentials in `[database].url` (must reject), CRLF, missing keys, reserved characters in synthetic credentials, caller-set `DATABASE_URL` and `SQLX_OFFLINE=false` (must not leak into `db test`), and a failing Cargo. Check scratch creation failure, already existing scratch, migration failure, prepare failure, cleanup failure and success. Never pass a URL argument. Never drop a database this run did not create.

- [ ] **2. Set up the disposable stack for Tasks 4 and 7.** Use an isolated Docker context, or a verified clean Docker engine with no existing `axon-*` containers or volumes, and a scratch checkout of this branch. In the scratch checkout run `./vault.sh init development --force` (without `--force` it refuses, because `!ref/vault.7z` is committed and the environment is not unpacked) and `./cert.sh gen`. Never pack that vault. If 5433 is taken on Cargo's host, change the port in the scratch copies of both `backend/config/development.toml` and `docker/docker-compose.development.yml`. Clear admin and database overrides. Run `./compose.sh up development` without the app profile. Verify the Docker context, label, published port and new volume identities. Run every live command of Tasks 4 and 7 from this checkout, moved to the branch commit under test. If isolation is unavailable, keep the live gate open and record the specific missing condition. Do not remove or reuse existing volumes.
- [ ] **3. Run** `bash tests/scripts/run.sh db_sqlx`. Expect missing wrappers. Against the disposable stack, record the I3 baseline by running the five named tests using the configured localhost host and again with IPv4, keeping credentials in the environment.
- [ ] **4. Implement test.** Parse the checked-in TOML section and quoted URL, rejecting missing, ambiguous, credential-bearing or non-loopback endpoints. Percent-encode username and password separately. Scope `DATABASE_URL` to the child in `backend/`, overriding inherited values, and unset `SQLX_OFFLINE` (or set `SQLX_OFFLINE=true`) so Cargo's offline default applies even if the caller exported `SQLX_OFFLINE=false`. Pass every token after `test` unchanged to `cargo test`, with no implicit `--workspace`. Give `db.ps1` no `param` block or `[CmdletBinding()]` from Task 1 on, and parse `$args` by hand: the `compose.ps1` pattern rejects `-p` and `--` as ambiguous and swallows `-v` as a common parameter. At a PowerShell prompt an unquoted `--` is dropped before the script sees it, so the PowerShell help and example show `'--'`. Preserve the child failure as script exit 1.
- [ ] **5. Implement prepare.** Require the running development container and label, and verify the configured host port maps to that container's `5432/tcp` before creating anything. Reuse `axon_pg_local postgres psql ...` for a plain exclusive `CREATE DATABASE axon_prepare`. A collision fails without reuse or deletion, and the error explains that another prepare may be running or an earlier one was killed. It prints the exact recovery for the second case: `./db.sh psql development`, then `DROP DATABASE axon_prepare;` (`./db.ps1` in the PowerShell half; no `WITH (FORCE)` in the manual hint). Assert that text in the existing-scratch case. Arm cleanup on successful creation, including normal exit, failed children and catchable interrupts. With only the database component replaced by `axon_prepare`, run `sqlx migrate run --source crates/data/migrations`, then `SQLX_OFFLINE=false cargo sqlx prepare --workspace` in `backend/`. Drop only the owned scratch database via `DROP DATABASE IF EXISTS axon_prepare WITH (FORCE);` on the same maintenance connection in cleanup so lingering backends after an interrupt cannot block teardown. Report cleanup failures even after a successful build. Never edit cache JSON manually.
- [ ] **6. Resolve I3 in the tests.** Add one test helper that maps only the host `localhost` to `127.0.0.1` in `PgConnectOptions`, preserving the port, database and other hosts. Use it in `Proxy::to` around line 287, in `pool_for_the_listener`, in the reconnect `set_connect_options` calls of `a_failed_reconnection_is_retried`, `an_abandoned_reconnection_is_still_reported`, and `failed_reconnections_back_off_even_when_abandoned` (including its `axon_no_such_database` options), and in `a_probe_abandoned_at_any_point_loses_nothing` (listen on a pool built from the mapped options, not on the injected one). On Windows a `localhost` connection to an IPv4-only listener first spends about 2 s on `::1`, longer than the 500 ms those waits allow and cutting into 5 s reconnect timeouts. Do not lengthen the timeouts. Add a unit assertion for localhost and a non-loopback host. Keep server config and production Rust unchanged. If the baseline passes, record that evidence and still exercise an IPv4-only listener.
- [ ] **7. Run** `bash tests/scripts/run.sh db`, `bash tests/scripts/run.sh common`, `./db.sh test -p axon-data` and `./db.sh prepare` against the disposable development stack. Expect zero failures, all five I3 cases green, no scratch database and no unexpected `backend/.sqlx/` diff. Record the exact results in the I3 companion before renaming it.
- [ ] **8. Commit** `feat(scripts): prepare SQLx on a scratch database and run development tests` and `test(data): use IPv4 for localhost connections in the listener tests` with their respective files.

### Task 5: Report tools, vault and deployment readiness

**Files** — Create `doctor.{sh,ps1}`, `tests/scripts/test_doctor_cli.sh`, `tests/scripts/test_doctor_vault.sh` and `tests/scripts/fakes/flutter{,.ps1}`. Modify `tests/scripts/lib.sh` for isolated fixtures and `tests/scripts/test_harness.sh` (`fakes_exist` includes `flutter`).

**Interfaces** — `doctor_row NAME STATUS DETAIL` / `Write-DoctorRow -Name NAME -Status STATUS -Detail TEXT` emits one line beginning `STATUS NAME` and latches any FAIL. `doctor_selected NAME` / `Test-DoctorSelected -Name NAME` is a predicate. Use existing tool finders and vault accessors. Keep every check read-only.

- [ ] **1. Write** `doctor_cli`, `tool_matrix`, `selection_and_exit`, `vault_matrix` and `deployment_matrix`. Assert help parity, invalid arguments (2), unknown or env-inapplicable `AXON_DOCTOR_ONLY` entries (2), empty/malformed filter items (2), invalid `AXON_DOCTOR_OFFLINE` values (2), order, fixes, continued checks after failures, and exit 0 with only warnings/skips. In missing-tool cases override `PROGRAMFILES`, `ProgramFiles` and `ProgramW6432` to an empty temp directory (as `test_common.sh` does) so Windows does not resolve real `7z`/`openssl` from Program Files. Seed from the contract's full key list, blank or omit each in turn and break each copied pair independently. Test missing `docker/.env` both when required vars are unset (FAIL pointing to `docker/.env.example`) and when all required vars are supplied via process env (PASS). Include a shell-looking value that stays inert. Check no value appears even on mismatch.

```bash
# In a complete sandbox with one missing required production image
twin doctor check production
t_eq 1 "$SH_RC" required_image
t_match 'FAIL .*AXON_SERVER_IMAGE' "$(cat "$SH_OUT")" fix_names_key
t_eq "" "$(cat "$SH_LOG")" no_dev_probes
```

- [ ] **2. Run** `bash tests/scripts/run.sh doctor`. Expect missing doctor twins.
- [ ] **3. Implement selection and reporting.** `check [env]` defaults to development. Use comma-separated exact check names for `AXON_DOCTOR_ONLY` (no empty items), including group `tools` or individual tool names in `development`, and `vault` or `deployment` in `qa`/`production`. Reject unknown or env-inapplicable names with 2. Preserve spec order and omit unselected rows. For `AXON_DOCTOR_OFFLINE`, empty or `0` means online, `1` marks selected live probes (`postgres`, `migration`, `identity`) `SKIP` without calling them, and any other value exits 2. Every WARN/FAIL supplies a concrete fix. Capture probe diagnostics privately and continue after failures.
- [ ] **4. Implement tools in order.** Docker with Compose (`docker --version` and `docker compose version`, client-only so a stopped daemon still passes `tools`), `cargo --version`, `sqlx --version`, `7z i` (never `7z --version`, which exits 7 on Windows `7z.exe`), and `openssl version` (never `openssl --version`, which fails on macOS LibreSSL) required; `pnpm --version` and `flutter --version --suppress-analytics` optional. Use existing overrides (`AXON_DOCKER`, `AXON_7Z`, `AXON_OPENSSL`). Compare `sqlx --version` with the exact `[[package]]` where `name = "sqlx"` in `backend/Cargo.lock` (ignoring `sqlx-*`), now 0.9.1, and include `cargo install sqlx-cli --version <version> --locked` as the fix. Include OS-appropriate install commands (using effective OS) for every tool. Missing optional tools or a Flutter release differing from the exact `environment.flutter` pin in `app/pubspec.yaml` give WARN. Without `app/pubspec.yaml` (before 04) there is no version comparison, whether or not an empty `app/` exists. Use fakes for matching, different and missing versions. Avoid tool auto-installation and update checks.
- [ ] **5. Implement vault and deployment.** Check all keys in the 03 vault table, including the auth API key and development-only Zitadel file. Compare both axon credentials and development's Zitadel admin pair with Postgres byte-for-byte. Name only file/key and repair action. For qa/production run only `vault` then `deployment`. Read non-secret `docker/.env` when present, with process variables taking precedence including explicit blanks; a missing `docker/.env` fails with `cp docker/.env.example docker/.env` guidance if any required key is unset, and passes if all required keys come from the process environment. Require `AXON__SERVER__PUBLIC_URL`, `AXON__SERVER__WEB_URL`, `AXON__SERVER__TRUSTED_PROXIES`, `AXON__AUTH__OIDC__ISSUER`, `AXON__AUTH__OIDC__AUDIENCES`, `AXON_WEB_API_BASE_URL`, at least one `AXON__AUTH__OIDC__{WEB,APP,CLI}_CLIENT_ID`, and production-only `AXON_SERVER_IMAGE` and `AXON_WEB_IMAGE`. Reject simultaneous bootstrap email and subject. Allow both blank. Test against `docker/.env.example` now and cross-check I6 overlays when they land.
- [ ] **6. Run** `bash tests/scripts/run.sh doctor` and `bash tests/scripts/run.sh harness`. Expect zero failures, including qa without images, production with overrides, missing optional tools and combined failures.
- [ ] **7. Commit** `feat(scripts): report tool, vault and deployment readiness`.

### Task 6: Diagnose the development stack without changing it

**Files** — Modify `doctor.{sh,ps1}` and `tests/scripts/lib.sh`. Create `tests/scripts/test_doctor_stack.sh`. Reuse the existing Docker, curl and OpenSSL fakes and `twin_fake` for platform tools.

**Interfaces** — Use Task 5's selector and reporter, Task 4's development URL, Task 1's guarded read-only psql path, `axon_cert_dir` / `Get-AxonCertDir` and `AXON_OS`. Supply a sandbox hosts path (`AXON_HOSTS_FILE`) for both halves. No public db subcommand for diagnostics.

- [ ] **1. Write** `development_order`, `offline_no_live_calls`, `certificate_and_hosts`, `migration_states`, `trusted_discovery`, `bootstrap_shapes` and `web_packages`. Assert this exact sequence after tools and vault. Check each fix with one failing fixture at a time. For filters run a selected probe alone with its prerequisites, emitting only selected rows.

```bash
# With fake version 1 applied successfully but with a different digest
twin doctor check development
t_eq 1 "$SH_RC" drift
t_match 'FAIL migration .*db\.sh drop development' "$(cat "$SH_OUT")" remedy
t_not_contains 'DROP SCHEMA' "$(cat "$SH_LOG")" read_only
```

Cover a different configured port, failing inspect/query, missing `_sqlx_migrations` table, empty `_sqlx_migrations` table (no version 1 row), unsuccessful version, matching digest, missing `curl`, wrong issuer, invalid TLS, missing CA on `certificate-trusted`, a stale CA with the same subject, commented hosts entries, inline comments (`127.0.0.1 axongw.local # dev`), multi-alias lines (`127.0.0.1 localhost axongw.local`), partial hostname substrings (`myaxongw.local`), missing `local.toml`, `audiences = [""]`, multi-line `audiences`, single-quoted TOML strings, `#` inside quoted TOML values, partial ids, a missing web directory, an empty one, and missing packages. Assert `curl --disable` is the first argument and `--ssl-revoke-best-effort` appears only when effective OS is Windows. Assert no insecure curl option (`-k`, `--insecure`, `--ssl-no-revoke`), write, compose startup, bootstrap invocation or secret output.

- [ ] **2. Run** `bash tests/scripts/run.sh doctor_stack`. Expect missing stack rows.
- [ ] **3. Implement local checks in order.** `certificate` checks I4's five nonempty files, leaf chain against the generated CA, server purpose, hostname and expiry, with a renewal warning inside 30 days. `certificate-trusted` checks the current CA against the OS store independently of discovery: fail with `cert gen`/`cert setup` if the required local cert file is absent; on Windows compute the CA's SHA-1 fingerprint via `openssl x509 -noout -fingerprint -sha1` and match the normalized 40-hex-char digest in `certutil -store Root "Axon Development CA"` output (no locale-dependent label matching); on macOS run `security verify-cert -L` (local-only, no network revocation check) on the leaf; on Linux run system `openssl verify` without `-CAfile`. Fix with `cert gen` or `cert trust` as appropriate. `hosts` reads `AXON_HOSTS_FILE` (or the OS hosts file), strips `\r` and `#` comments, splits on whitespace, and checks exact alias token `axongw.local` for both `127.0.0.1` and `::1`. Show both required entries. Never edit the file.
- [ ] **4. Implement postgres and migration.** For `postgres` verify running development ownership, the published port from config (handling loopback equivalence without substring matches like `:54330`) and a successful `SELECT 1` in axon. Reuse Task 4's port check. For `migration`, query `to_regclass('public._sqlx_migrations')` before reading version 1, success and `encode(checksum,'hex')`. Compare the successful row with the 96 hex digits from `openssl dgst -sha384` (parsing both OpenSSL 3 and LibreSSL output formats, with `MSYS_NO_PATHCONV=1` on Windows) on the exact LF bytes of `0001_InitialSchema.sql` (SQLx 0.9.1 `sqlx-core/src/migrate/migration.rs`). An empty, never-migrated database—either missing `_sqlx_migrations` or present with no version 1 row—gives `SKIP` with `cargo serve` guidance. A failed or mismatched applied migration gives `FAIL` with the guarded `db drop development` fix and a data-loss warning. Unexpected query failure gives `FAIL` with a connectivity/permission fix. Skip dependent work if Postgres already failed. A standalone migration check must surface an unavailable database. Offline skips both rows.
- [ ] **5. Implement identity, zitadel-bootstrap and web-packages.** Skip `identity` offline. Otherwise require `curl` and a bounded (`--connect-timeout`, `--max-time`), successful HTTPS discovery response at `https://axongw.local:44400/.well-known/openid-configuration` with the expected issuer, normal system trust and `--disable` as the **first** argument so curlrc is never read. When effective OS (`AXON_OS` if set, else detected host OS) is `windows`, add `--ssl-revoke-best-effort`: Schannel otherwise fails a trusted private CA that publishes no CRL with `CRYPT_E_NO_REVOCATION_CHECK`. It relaxes only the missing revocation source. Chain and hostname checks stay on. Fix via `compose up development`, hosts and trust. Check `backend/config/local.toml` for a nonempty audience (rejecting `[]` and `[""]`), all three client ids under `auth.oidc` and exactly one nonempty bootstrap email or subject. Exercise fresh, dotted, quoted, single-quoted, multi-line array and inline forms supported by I4, ignoring comments (while keeping `#` inside quoted strings) and unrelated sections. Point missing `local.toml` or ids to `cargo xtask zitadel-bootstrap` and invalid existing bootstrap rules to manual correction since I4 preserves them. `web-packages` emits `SKIP` while `web/package.json` is absent (before 04), even when an empty `web/` exists; when present, check `web/node_modules/.modules.yaml` (or non-empty `web/node_modules`) without invoking `pnpm`, giving `WARN` with `pnpm --dir web install` when missing and `PASS` when installed. Never install anything.
- [ ] **6. Run** `bash tests/scripts/run.sh doctor` and `bash tests/scripts/run.sh bash32`. Expect zero failures, equal row order and exit codes across twins.
- [ ] **7. Commit** `feat(scripts): diagnose development TLS, migrations and identity`.

### Task 7: Verify the phase exit and document the interface

**Files** — Update `AGENTS.md`, `docs/contracts/03. Infrastructure and tooling.md` and this plan. Record leftovers only if needed, each with a concrete trigger: agent work in `docs/plans/2026-12-22-i5-database-script-and-doctor-deferred.md`, human checks in the matching `-verification.md`, and human checks waiting on an outside condition in `-verification-deferred.md`.

**Interfaces** — Use the shipped command lines. Never run destructive checks against qa, production or a developer's existing volume.

- [ ] **1. Check the guide against actual help.** Add both new commands and filters to AGENTS. In 03 clarify doctor no-argument help versus `check [env]`, filter syntax, force/no-stop applicability and archive handling. For admin routing state that `drop` refuses `ADMIN_DATABASE_URL`, that `restore` confirms `<host>/<database>`, that loopback hosts are refused, and that admin mode runs in an ephemeral `postgres:18` container without requiring a local `axon-postgres` container. Keep full scripts documentation for I8, including deletion of unencrypted dumps and the requirement to stop external writers. Carry the I6 variable parity check forward.
- [ ] **2. Run the complete harness.** From Git Bash run `bash tests/scripts/run.sh` with PowerShell 7, real 7-Zip and OpenSSL available for I2/I4. Expect zero skips and failures. Check `git diff --check`, executable modes and `git check-ignore '!ref/backups/axon-development-test.dump'`. Run `cargo fmt --check` and `cargo clippy --workspace --all-targets --all-features -- -D warnings` from backend. Record any baseline issue separately.
- [ ] **3. Recheck the disposable stack.** Reuse the stack from Task 4, step 2, with its scratch checkout moved to the current branch commit. Verify the Docker context, label, published port and volume identities again before any reset. If it is gone, repeat that step.
- [ ] **4. Verify SQLx and doctor.** Run Task 4's live checks, `./db.sh test --workspace --exclude axon-server` and separately `./db.sh test -p axon-server`. A combined run turns on `axon-api`'s `testkit` and fails `serve::role_all_serves_both_ports` by design (F6 deferred). Expect all green. Run doctor in both shells offline and with `AXON_DOCTOR_ONLY=postgres,migration`. Check the empty state, then run `sqlx migrate run --source crates/data/migrations` from the disposable backend with its development URL supplied privately through the child environment as in Task 4. Verify PASS, change only a comment in the scratch checkout's migration, verify FAIL with the reset fix, then revert that scratch edit. Keep human trust and IdP setup separate from SQL verification.
- [ ] **5. Prove reset and restoration.** In the disposable stack verify no app writers are running and the target is axon. Create a marker table and data, a quoted schema and `pgx`. Record axon's database OID and Zitadel's OID, schema inventory and a stable existing identity record using read-only queries without printing secrets. Back up, verify permissions and retain the path. Inject an exception immediately before the reset block ends in a scratch copy of the SQL, feed it through psql and check rollback preserved the markers. Then run the exact exit command.

```bash
./db.sh drop development --force
```

Expect 0, the same axon OID, exactly one non-system schema named `public`, no user relations, no migration table and unchanged Zitadel evidence. Confirm Zitadel remains healthy. Repeat on empty axon via PowerShell. Restore the Bash dump via PowerShell and verify the marker data. Reverse the archive direction and compare again. Delete only the disposable dumps. Check production refusal with the fake suite only.

- [ ] **6. Record evidence and clean up.** Tear down only the verified disposable stack via `./compose.sh down development --volumes --force`. Record commit, platforms, tool versions, pass/skip counts, SQL checks and outstanding human checks here without secrets. Confirm tracked cache, migration and developer files remain unchanged. Mark I5 complete only when the harness, empty-public and untouched-Zitadel checks, and forced-production refusal all pass.
- [ ] **7. Commit** `docs: document database and doctor commands and record the I5 exit gate`.

## Execution record

### Commits

- Task 1: `0a1b32d` feat(scripts): route guarded database sessions through Postgres
- Task 2: `7093983` feat(scripts): protect database backups and restore atomically
- Task 2 architecture note: stream and stdin-capture support lives in `scripts/lib/common.{sh,ps1}` and `tests/scripts/fakes/_core.sh`; the existing `fakes/docker` wrapper needed no behavioral change because the binary stream path launches the Bash fake through `AXON_TEST_BASH`.
- Task 3: `f99c1c3` feat(scripts): reset axon schemas with typed guards and service recovery
- Task 4: `78b39e2` feat(scripts): prepare SQLx on a scratch database and run development tests
- Task 4 data test: `a321a12` test(data): use IPv4 for localhost connections in the listener tests
- Task 5 (doctor implementation, including Task 6 checks): `17381aa` feat(scripts): report tool, vault and deployment readiness
- Task 6 (stack test suite): `1286e3a` feat(scripts): diagnose development TLS, migrations and identity

### Environment and checks

- Host: Windows 11, Git Bash, PowerShell 7; Rust and Cargo 1.100.1; 7-Zip 26.02 and OpenSSL 3.5.7 available.
- `cargo fmt --check`: passed.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: passed.
- `cargo test -p axon-data --test repos listener_options`: passed (1 test).
- `git check-ignore '!ref/backups/axon-development-test.dump'`: ignored.
- Baseline note: the installed `sqlx-cli` is 0.9.0 while `backend/Cargo.lock` pins `sqlx` 0.9.1; `doctor` reports that mismatch as intended. Install `sqlx-cli` 0.9.1 for a clean machine-ready state.

### Script tests run

- `tests/scripts/test_harness.sh` both halves: passed after Task 1 harness changes (flutter added to `fakes_exist` in Task 5).
- `tests/scripts/test_common.sh` Bash-only run: passed, including `dev_db_helpers`; PowerShell parity is covered by the twin tool tests.
- `tests/scripts/test_db_cli.sh` Bash-only run: passed all 9 cases; PowerShell half smoke-tested for help, local psql, stdin, and admin success.
- `tests/scripts/test_compose.sh` Bash-only run: passed all 14 cases.
- `tests/scripts/test_db_archive.sh` both halves: passed all 4 cases.
- `tests/scripts/test_db_drop.sh` both halves: passed all 3 cases (guard matrix, one statement, recovery) after the PowerShell flag spelling fix.
- `tests/scripts/test_db_sqlx.sh` both halves: passed all 5 cases.
- `tests/scripts/test_doctor_cli.sh` both halves: passed all 3 cases.
- `tests/scripts/test_doctor_vault.sh` both halves: passed both matrices (every vault key blank/omitted, copied pairs, schema-looking values, deployment variables and precedence).
- `tests/scripts/test_doctor_stack.sh` both halves: passed all 7 cases.
- The first session did not complete the full `bash tests/scripts/run.sh` harness. The follow-up review below did.

### Follow-up review and live gate (2026-12-22)

Reviewed at `18db150`; the fixes below are on top of it. Tools: Docker 29, PostgreSQL 18, `sqlx-cli` 0.9.1 (installed in a scratch folder), Rust 1.100.1, PowerShell 7, Git Bash on Windows 11.

**Isolation.** The live checks ran in a throwaway `docker:dind` engine with its own volumes, against a scratch clone with a fresh `vault init` and `cert gen`. The host engine's `axon-development-*` volumes were never used, and the engine was removed afterwards.

**Found and fixed:**

- `db test` failed on Windows: the URL said `localhost`, Postgres is published on IPv4 loopback only, and each connection first lost about two seconds on `::1`. Seven `axon-api` tests failed. `db test` and `db prepare` now write `localhost` as `127.0.0.1`.
- `db.ps1 drop` exited 0 after a failed stop or a failed reset when compose wrote to standard output, because that output joined the function's return value.
- `Invoke-AxonProcessStream` added a broken-pipe exception to the child's own error when a child failed without reading its input.
- `doctor`'s `zitadel-bootstrap` row failed on the inline-table and quoted-key forms of `local.toml` that `cargo xtask zitadel-bootstrap` preserves. The Bash `identity` row also misread an issuer followed by a comment.
- `doctor` help showed `[check] [env]` although `check` is required, and the PowerShell help showed Bash environment syntax.
- The backup collision test covered only 18 seconds, so it failed on a loaded machine. It now covers three minutes.

**Results:**

- Harness: all 15 `test_*.sh` files passed with both halves and no skips, one process per file in parallel. `test_doctor_cli.sh` was rerun after its help comparison was adjusted. The new cases fail against the old code.
- `./db.sh test --workspace --exclude axon-server`: 727 passed, 0 failed, including the five I3 tests. `./db.ps1 test -p axon-server`: 43 passed, 0 failed.
- `prepare` in both halves: exit 0, no `backend/.sqlx/` difference, no `axon_prepare` left.
- `doctor` in both halves: `SKIP` on an empty database, `PASS` after migrating, `FAIL` with the reset fix after a comment was added to the migration, `PASS` after reverting it. The offline rows match.
- Reset: an exception at the end of the block rolled everything back. `drop development --force` exited 0 in both halves, kept the axon database OID and left only a `public` schema with a fresh database's owner and grants. Zitadel's OID, schemas and users were unchanged and it stayed healthy.
- Dumps: the Bash dump restored through PowerShell and the PowerShell dump through Bash, with equal marker data. A truncated dump exited 1 and rolled back.
- `drop production --force` was refused.

The I5 exit gate is met. Certificate trust, the hosts entry and sign-in stay with the I4 human checks.
