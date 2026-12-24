# I3: Compose and Postgres Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Deliver the `compose` operator script (`compose.{sh,ps1}`), the Docker/compose/confirmation helpers in `scripts/lib/common.{sh,ps1}`, the base Docker Compose file (`docker/docker-compose.yml`), the development overlay exposing `axon-postgres` on port 5433 (`docker/docker-compose.development.yml`), and the non-secret deployment template (`docker/.env.example`), so `./compose.sh up` (or `./compose.ps1 up`) starts a healthy Postgres 18 database with the vault's credentials.

**Architecture:** `scripts/lib/common.{sh,ps1}` gain the shared Docker/compose layer (`axon_docker`, `axon_compose_files`, `axon_compose`, `axon_docker_exec`, `axon_confirm`, `axon_check_postgres_env` and their PowerShell twins), which `compose.{sh,ps1}` consume now and `db.{sh,ps1}` / `doctor.{sh,ps1}` reuse in I5. Every compose invocation runs from `$AXON_ROOT` with explicit `-f docker/docker-compose.yml -f docker/docker-compose.<env>.yml` and `AXON_ENV=<env>` exported for the child process, so relative paths resolve against `docker/` and there is no `docker-compose.override.yml`. `axon-postgres` carries label `axon.env` so destructive commands refuse when a running or existing `axon-postgres` belongs to another environment. `compose config` passes `--no-env-resolution` so vault files stay paths and secrets never reach the terminal.

**Tech Stack:** Bash 3.2 (macOS floor; Git Bash and Linux in practice), PowerShell 7, Docker Compose v2, PostgreSQL 18 (`postgres:18`).

**Spec:** `docs/contracts/03. Infrastructure and tooling.md`: phase I3, [Docker](../contracts/03.%20Infrastructure%20and%20tooling.md#docker) (files, development, QA and production), [Operator scripts](../contracts/03.%20Infrastructure%20and%20tooling.md#operator-scripts) (`compose` row, rules every script keeps, shared library and tests), [Risks and checks at phase start](../contracts/03.%20Infrastructure%20and%20tooling.md#risks-and-checks-at-phase-start) (Postgres on 5433, Git Bash path conversion). Non-secret deployment variables match `backend/crates/config/src/{settings,sources}.rs` and `backend/config/{development,qa,production}.toml`.

**Prerequisite:** I2 is done (`2fa1b0f`), and the human I2 verification is resolved (`a9c067a`: `!ref/vault.7z` committed in `2d96f70` and `!ref/vault/development/postgres.env` unpacked on this machine).

**Carried-over work:** scanned every `docs/plans/*-deferred.md` and `*-verification*.md`. No open entry has an I3 trigger: `f1-deferred` (unresolved `clippy.toml` path) waits for I7; `f2-deferred` (`aws-lc-sys`) waits for I6 and 04 C5; `f6-deferred` (separate `cargo test -p axon-server`) waits for I6/I7; `f6-verification` and `f7-verification` wait for I4; `f8-deferred` waits for contract 05; `i2-verification-deferred` waits for macOS (I8) and Linux/macOS with PowerShell (I7). Nothing is pulled in.

## Global Constraints

- **Twins.** `compose.sh` and `compose.ps1` have the same commands, exit codes, help and tool calls apart from flag spellings (`--app` / `-App`, `--volumes` / `-Volumes`, `--force` / `-Force`). Every change to `common.sh` is matched in `common.ps1` in the same commit.
- **Bash 3.2.** No associative arrays, `mapfile`/`readarray`, `${var,,}`/`${var^^}`, `declare -n`/`local -n`, `coproc`, `|&`, `&>>`, or `"${arr[@]}"` of a possibly empty array under `set -u` (use `${arr[@]+"${arr[@]}"}`). Applies to `compose.sh`, `scripts/lib/common.sh`, and everything under `tests/scripts/`.
- **PowerShell 7.** `#Requires -Version 7.0`, `Set-StrictMode -Version Latest`, `$ErrorActionPreference = 'Stop'`. Use `-LiteralPath` for all filesystem operations and Verb-Noun helper names not shadowed by built-in aliases. Save and restore `$env:AXON_ENV` and cwd (`Push-Location` / `Pop-Location`) inside `try`/`finally`.
- **Help layout.** Sections `USAGE`, `COMMANDS`, `OPTIONS`, `EXAMPLES`, `EXIT CODES`, `MORE`, in that order, printed to stdout with exit 0 for `help`, `-h`, `--help` or no command.
- **Exit codes.** `0` success; `1` refused guard, unconfirmed prompt or missing file/tool; `2` usage error; otherwise `compose` returns `docker compose`'s exact exit code.
- **No secret reaches the terminal or a command line.** `compose config` passes `--no-env-resolution` so `env_file:` stays a path and no vault value is printed. No test or gate command ever echoes a password from `!ref/vault/` or passes one as a process argument (for example as a `grep` pattern): a secret travels through standard input, a pipe or an environment variable only.
- **No `docker-compose.override.yml`.** Every invocation passes `-f docker/docker-compose.yml -f docker/docker-compose.<env>.yml` explicitly from `$AXON_ROOT`.
- **Destructive guards.** `compose down --volumes` checks `axon-postgres`'s `axon.env` label before prompting or calling `docker compose down`, and refuses when it belongs to another environment. In `development` and `qa`, `--volumes` requires typing the environment name unless `--force` is given. In `production`, `--volumes` requires `--force` (refusing before calling Docker or prompting without it) AND still requires typing `production`. Empty input or EOF is a refusal.
- **Line endings & executable bit.** LF for all `*.sh`, `*.yml` and fixtures (`.gitattributes` enforces `eol=lf`). Every new `*.sh` is staged with `git add --chmod=+x`.
- **US English & Conventional Commits.** Each commit stages only its task's **Files** list.
- On Windows, run script tests from Git Bash (`bash` in PowerShell may resolve to the WSL launcher in `System32`).

## Review Focus

- **`compose config` must never print vault secrets.** Default `docker compose config` flattens `env_file:` into `environment:` on stdout. Passing `--no-env-resolution` keeps `env_file:` as paths while still interpolating `${AXON_ENV:?}` and required deployment variables. Verified in `test_compose.sh` (fake log) and against real Docker Compose in Task 4 and Task 6 (confirming the value of `POSTGRES_PASSWORD` does not appear in stdout while `postgres.env` does). If the installed Docker Compose behaves unexpectedly with `--no-env-resolution`, stop and resolve it in Task 4 before continuing.
- **Production `down --volumes` cannot be bypassed by `--force` alone.** Without `--force`, `compose down production --volumes` must exit 1 before touching Docker or reading stdin. With `--force`, it checks `axon-postgres` and still requires typing `production` verbatim; empty stdin, EOF, or wrong text exits 1 without calling `docker compose down`. Test `down_volumes_production_rules` in Task 3.
- **Cross-environment `axon-postgres` guard blocks volume deletion.** If `axon-postgres` carries label `axon.env=qa`, `compose down development --volumes --force` refuses with exit 1 before prompting or calling `docker compose down`. If `axon-postgres` does not exist (`docker inspect` exits 1), `down --volumes` proceeds so orphaned volumes can still be removed. Test `down_volumes_refuses_other_env_pg` in Task 3.
- **`development` profile `app` stays off on `up`, on for `up --app`, and covered by all other dev commands.** `compose up` omits `--profile app` so ports 44410/44411/44415 remain free for native runs; `compose up --app` passes `--profile app`; `down`, `restart`, `ps`, `logs`, `config` and `build` in `development` pass `--profile app` so `app`-profile containers are never orphaned when tearing down or inspecting dev (and avoid `--profile '*'`, which triggers MSYS2 `crt0` globbing on Windows when PowerShell invokes `bash.exe` fakes). `qa` and `production` never pass `--profile app` and reject `--app` with exit 2. Tests `up_default_and_app`, `dev_commands_include_app_profile`, `qa_and_prod_omit_app_profile` in Task 3.
- **Ambient `AXON_ENV` never leaks into `docker compose`, and callers' `AXON_ENV` and cwd are restored.** Exporting `AXON_ENV=production` in the caller's shell and running `compose ps development` still invokes `docker compose` with `AXON_ENV=development` and restores the caller's `$env:AXON_ENV` (both previously set and previously unset) and cwd in PowerShell (important for I5's `db`/`doctor`, which call `Invoke-AxonCompose` mid-script). Tests `compose_runs_with_env_and_cwd`, `compose_restores_env_and_cwd` (Task 2) and `sets_axon_env_over_ambient` (Task 3).
- **PowerShell helpers never capture Docker's output.** A native command's stdout inside a PowerShell function joins the function's return value, so a helper that ends with `return $LASTEXITCODE` would swallow every line of `ps`, `logs -f` or `config` into the caller's `$rc`. `Invoke-AxonCompose` and `Invoke-AxonDockerExec` run Docker as a plain statement, return nothing, and leave the exit code in `$LASTEXITCODE` (set to `1` when a file or Docker is missing); callers run them as statements and then read `$LASTEXITCODE`. Tests `compose_passes_stdout_through` and `docker_exec_passes_stdout_through` (Task 2) and `ps_output_reaches_stdout` (Task 3).
- **Quoting of `docker inspect --format` and MSYS path conversion.** Both halves must log identical `docker inspect --type container --format '{{index .Config.Labels "axon.env"}}' axon-postgres` calls (`--type container`, so an image, volume or network named `axon-postgres` is never inspected instead) (verifying PowerShell native argument passing preserves embedded double quotes). Because MSYS2 only converts paths when spawning a native Windows binary (not when `bash` spawns the Bash fake), `docker_exec_preserves_paths` also asserts via `spy-docker-env.sh` that `axon_docker_exec` sets `MSYS_NO_PATHCONV=1` in the Bash half while `axon_compose` leaves it unset, in addition to verifying `/var/lib/postgresql` arrives unmangled in both halves. Tests `check_postgres_env_guards`, `compose_runs_with_env_and_cwd` and `docker_exec_preserves_paths` in Task 2.
- **Postgres 18 volume mount and loopback binding.** `axon-postgres` mounts named volume `axon-development-pgdata` at `/var/lib/postgresql` (Postgres 18 layout, not `/var/lib/postgresql/data`) and publishes `127.0.0.1:5433:5432` (never LAN-exposed). Live connection on `localhost:5433` is verified in Task 4 and Task 6.
- **Health check cannot report healthy during initialization.** The health check is `CMD-SHELL` (so `$$POSTGRES_USER` expands inside the container) and runs `pg_isready -h 127.0.0.1`: while the image's entrypoint initializes a new volume it runs a temporary server on the Unix socket only, so a socket check would pass before initialization (and I4's `postgres/init/` scripts) finishes and `up --wait` would return early.

## Out of scope (owned elsewhere)

- `axon-zitadel`, `axon-nginx-infra`, `postgres/init/`, the `app` profile services (`axon-server`, `axon-web`, `axon-nginx-app`) in `docker-compose.development.yml`, and `cert.{sh,ps1}`: I4.
- `db.{sh,ps1}` and `doctor.{sh,ps1}` (consumers of `axon_docker_exec`, `axon_confirm`, `axon_check_postgres_env` and `axon_compose`): I5.
- `docker-compose.qa.yml`, `docker-compose.production.yml`, `server.Dockerfile`, `web.Dockerfile`, `.dockerignore`, `deploy/env/<env>.env.example`, and `docker/ci/`: I6.
- CI wiring of `bash tests/scripts/run.sh`: I7.
- `README.md`, `docs/scripts.md`, `docs/configuration.md`, `.claude/skills/scripts/SKILL.md`: I8.

## File structure

```text
tests/scripts/fakes/_core.sh               # per-subcommand fake stdout/stderr/exit (Task 1)
tests/scripts/lib.sh                       # AXON_DOCKER & AXON_ENV isolation in twin (Task 1)
tests/scripts/test_harness.sh              # tests for subcommand fakes & isolation (Task 1)
tests/scripts/fixtures/spy-docker-env.sh   # prints AXON_DOCKER, AXON_ENV and CWD when used as AXON_FAKE_REAL_DOCKER (Task 1)
scripts/lib/common.sh, common.ps1          # docker, compose, docker_exec, confirm, postgres_env (Task 2)
tests/scripts/fixtures/call-common.{sh,ps1}# driver ops for the new common helpers (Task 2)
tests/scripts/test_common.sh               # tests for the new common helpers (Task 2)
compose.sh, compose.ps1                    # the compose operator script (Task 3)
tests/scripts/test_compose.sh              # unit & twin tests for compose (Task 3)
docker/docker-compose.yml                  # base: axon-postgres, axon-net, axon-<env>-pgdata (Task 4)
docker/docker-compose.development.yml      # development overlay: axon-postgres on 127.0.0.1:5433 (Task 4)
docker/.env.example                        # committed non-secret deployment settings template (Task 4)
docs/contracts/03. Infrastructure and tooling.md  # align compose details (Task 5)
AGENTS.md                                  # add compose to operator scripts & test commands (Task 5)
```

---

### Task 0: Commit this plan

**Files:**
- Create: `docs/plans/2026-12-21-i3-compose-and-postgres.md`

- [x] **Step 1: Commit**

```bash
git add docs/plans/2026-12-21-i3-compose-and-postgres.md
git commit -m "docs: add the I3 plan"
git status --short
```

Expected: `git status --short` prints nothing.

---

### Task 1: Harness subcommand fakes and environment isolation

**Files:**
- Modify: `tests/scripts/fakes/_core.sh`, `tests/scripts/lib.sh`, `tests/scripts/test_harness.sh`
- Create: `tests/scripts/fixtures/spy-docker-env.sh`

**Interfaces:**
- `_core.sh`: when `AXON_FAKE_DIR` is set and `$1` is a plain subcommand token (non-empty, does not start with `-`, contains no `/` or `\`), sanitize `$1` to `[A-Za-z0-9_-]` as `sub` and require `[ -n "$sub" ]` after sanitizing (so an arg like `..` never probes `$name..stdout`):
  - stdout: `$AXON_FAKE_DIR/$name.$sub.stdout` if present, else `$AXON_FAKE_DIR/$name.stdout`.
  - stderr: `$AXON_FAKE_DIR/$name.$sub.stderr` if present, else `$AXON_FAKE_DIR/$name.stderr`.
  - exit code: contents of `$AXON_FAKE_DIR/$name.$sub.exit` if present, else `$AXON_FAKE_DIR/$name.exit` if present (stripping `\r`, `\n` and whitespace), else `AXON_FAKE_EXIT_<NAME>` (default `0`).
  - Existing `AXON_FAKE_REAL_<NAME>` spy check stays first (unchanged).
- `lib.sh` (`twin_run`): in both Bash and PowerShell subshells, mirror `AXON_7Z` for `AXON_DOCKER` and `AXON_ENV`:
  - `unset AXON_DOCKER`; if `${TWIN_AXON_DOCKER+x}` is set, export `AXON_DOCKER=$TWIN_AXON_DOCKER`.
  - `unset AXON_ENV`; if `${TWIN_AXON_ENV+x}` is set, export `AXON_ENV=$TWIN_AXON_ENV`.
- `tests/scripts/fixtures/spy-docker-env.sh` (a spy for `AXON_FAKE_REAL_DOCKER`; Task 2 and Task 3 reuse it). It prints the physical working directory; tests compare it through `canon_path` below, never raw, because the PowerShell half's Bash child sees a working directory converted from a Windows path and macOS resolves `/var` to `/private/var`:

```bash
#!/usr/bin/env bash
# Spy for AXON_FAKE_REAL_DOCKER: prints the environment and working directory docker runs with.
printf 'AXON_DOCKER=%s\n' "${AXON_DOCKER-}"
printf 'AXON_ENV=%s\n' "${AXON_ENV-}"
printf 'MSYS_NO_PATHCONV=%s\n' "${MSYS_NO_PATHCONV-}"
printf 'CWD=%s\n' "$(pwd -P)"
```

- `lib.sh` gains `canon_path <path>`: resolves `p=$(cd "$1" && pwd -P)` first (following symlinks/junctions on every platform), then prints `cygpath -m "$p"` when `cygpath` exists (one spelling for `/tmp/...`, `/c/...` and `C:\...`), else `printf '%s\n' "$p"`. Test files compare every working directory through it.

- [x] **Step 1: Write `spy-docker-env.sh` (`chmod +x` it so `exec "$real"` works on Linux/macOS before commit) and add failing cases to `tests/scripts/test_harness.sh`**

```bash
fake_subcommand_responses() {
  local d out rc
  d="$T_TMP/fake-dir"
  mkdir -p "$d"
  printf 'qa\n' > "$d/docker.inspect.stdout"
  printf '0' > "$d/docker.inspect.exit"
  printf 'boom\n' > "$d/docker.compose.stderr"
  printf '9' > "$d/docker.compose.exit"
  printf 'generic\n' > "$d/docker.stdout"

  rc=0
  out=$(AXON_FAKE_DIR="$d" bash "$REPO/tests/scripts/fakes/docker" inspect axon-postgres 2>/dev/null) || rc=$?
  t_eq 0 "$rc" "inspect exit from docker.inspect.exit"
  t_eq qa "$out" "inspect stdout from docker.inspect.stdout"

  rc=0
  out=$(AXON_FAKE_DIR="$d" bash "$REPO/tests/scripts/fakes/docker" compose ps 2>&1 >/dev/null) || rc=$?
  t_eq 9 "$rc" "compose exit from docker.compose.exit"
  t_eq boom "$out" "compose stderr from docker.compose.stderr"

  rc=0
  out=$(AXON_FAKE_DIR="$d" bash "$REPO/tests/scripts/fakes/docker" version 2>/dev/null) || rc=$?
  t_eq 0 "$rc" "a subcommand without files falls back to the default exit"
  t_eq generic "$out" "a subcommand without files falls back to docker.stdout"

  rc=0
  out=$(AXON_FAKE_DIR="$d" bash "$REPO/tests/scripts/fakes/docker" --version 2>/dev/null) || rc=$?
  t_eq generic "$out" "a flag is never treated as a subcommand"

  # Both halves see the same per-subcommand exit: calls-tools stops at its docker compose call.
  t_sandbox
  AXON_FAKE_DIR="$d" twin tests/scripts/fixtures/calls-tools
  t_eq 9 "$SH_RC" "bash half stops at docker compose"
  t_match boom "$(cat "$SH_ERR")" "bash half stderr"
  if [ "$T_PS_RAN" = 1 ]; then
    t_match boom "$(cat "$PS_ERR")" "PowerShell half stderr"
  fi
}

twin_isolates_docker_and_env() {
  local spy="$REPO/tests/scripts/fixtures/spy-docker-env.sh"
  t_sandbox
  AXON_DOCKER=/ambient/docker AXON_ENV=production AXON_FAKE_REAL_DOCKER="$spy" \
    twin tests/scripts/fixtures/calls-tools
  each_half check_ambient_cleared
  AXON_DOCKER=/ambient/docker AXON_ENV=production AXON_FAKE_REAL_DOCKER="$spy" \
    TWIN_AXON_DOCKER=/twin/docker TWIN_AXON_ENV=qa \
    twin tests/scripts/fixtures/calls-tools
  each_half check_twin_values
}

check_ambient_cleared() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_match '^AXON_DOCKER=$' "$out" "$HALF ambient AXON_DOCKER is cleared"
  t_match '^AXON_ENV=$' "$out" "$HALF ambient AXON_ENV is cleared"
}

check_twin_values() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_match '^AXON_DOCKER=/twin/docker$' "$out" "$HALF TWIN_AXON_DOCKER is exported"
  t_match '^AXON_ENV=qa$' "$out" "$HALF TWIN_AXON_ENV is exported"
}
```

Register both with `t_case`.

- [x] **Step 2: Run to see them fail**

Run (Git Bash): `bash tests/scripts/run.sh harness`
Expected: FAIL on the new cases.

- [x] **Step 3: Implement `_core.sh`, `lib.sh` (`twin_run` isolation and `canon_path`) updates**

Keep both files strictly Bash 3.2 compatible (`test_bash32.sh` covers them).

- [x] **Step 4: Verify**

Run: `bash tests/scripts/run.sh`
Expected: all files PASS, `0 failed`.

- [x] **Step 5: Commit**

```bash
git add --chmod=+x tests/scripts/fakes/_core.sh tests/scripts/lib.sh tests/scripts/test_harness.sh tests/scripts/fixtures/spy-docker-env.sh
git commit -m "test(scripts): add per-subcommand fake responses and AXON_DOCKER isolation"
```

---

### Task 2: Shared Docker, compose and confirmation helpers in `common.{sh,ps1}`

**Files:**
- Modify: `scripts/lib/common.sh`, `scripts/lib/common.ps1`, `tests/scripts/fixtures/call-common.sh`, `tests/scripts/fixtures/call-common.ps1`, `tests/scripts/test_common.sh`

**Interfaces:**
- Consumes: `lib.sh` (`twin_run` isolation, `canon_path`), `_core.sh` and `fixtures/spy-docker-env.sh` (Task 1).
- Produces (Bash / PowerShell):

| Purpose | Bash (`scripts/lib/common.sh`) | PowerShell (`scripts/lib/common.ps1`) |
| --- | --- | --- |
| Docker folder | `AXON_DOCKER_DIR="$AXON_ROOT/docker"` | `$AxonDockerDir = "$AxonRoot/docker"` |
| Docker binary | `axon_docker`: prints `$AXON_DOCKER` when non-empty, else `command -v docker`; else `axon_err "docker not found: install Docker or set AXON_DOCKER"`, returns 1 | `Find-AxonDocker`: same (`Application` or `ExternalScript` from `Get-Command`); returns `$null` on failure |
| Compose `-f` chain | `axon_compose_files <env>`: checks `$AXON_DOCKER_DIR/docker-compose.yml` and `$AXON_DOCKER_DIR/docker-compose.$env.yml`; if missing, `axon_err "compose file not found: docker/<file>"`, returns 1; else prints `-f`, `docker/docker-compose.yml`, `-f`, `docker/docker-compose.$env.yml` (one per line) | `Get-AxonComposeFiles -Environment <env>`: same check and message; returns `@('-f', 'docker/docker-compose.yml', '-f', "docker/docker-compose.$Environment.yml")` or `$null` |
| Run compose | `axon_compose <env> [args...]`: validates files via `axon_compose_files "$env" >/dev/null \|\| return 1` (suppressing stdout so `-f` lines never leak), finds docker via `axon_docker`, runs `( cd "$AXON_ROOT" && AXON_ENV="$env" "$docker" compose -f docker/docker-compose.yml -f "docker/docker-compose.$env.yml" ${@+"$@"} )` (`${@+"$@"}` for Bash 3.2 `set -u` safety when no extra args are given); returns docker's exit code | `Invoke-AxonCompose -Environment <env> -Arguments <string[]>`: same; saves/restores `$env:AXON_ENV` (preserving set vs. unset) and cwd in `try`/`finally`; runs `& $docker compose ...` as a plain statement (never assigned, piped or returned, so Docker's stdout, TTY and colors reach the terminal) and **returns nothing**: the exit code is left in `$LASTEXITCODE` (the helper sets `$global:LASTEXITCODE = 1` on a missing file or Docker). Callers invoke it as a statement and then read `$LASTEXITCODE` |
| Run `docker exec` | `axon_docker_exec [args...]`: finds docker via `axon_docker`, runs `MSYS_NO_PATHCONV=1 "$docker" exec ${@+"$@"}`; returns docker's exit code | `Invoke-AxonDockerExec -Arguments <string[]>`: finds docker via `Find-AxonDocker`, runs `& $docker 'exec' @Arguments` as a plain statement and **returns nothing**; the exit code is in `$LASTEXITCODE` (`1` on missing Docker), as for `Invoke-AxonCompose` (I5's interactive `psql` needs the terminal) |
| Typed confirmation | `axon_confirm <prompt> <expected>`: prints `<prompt>: ` to stderr; reads one line with `if IFS= read -r answer; then :; fi` (so EOF does not abort under `set -e`), strips one trailing `\r`; returns 0 iff `[ "$answer" = "$expected" ]`; else `axon_err "confirmation did not match; aborted"`, returns 1 | `Confirm-AxonAction -Prompt <string> -Expected <string>`: `[Console]::In.ReadLine()` with stderr `${Prompt}: ` when redirected else `Read-Host -Prompt $Prompt`; if `$null -eq $line`, treats as mismatch before trimming; strips one trailing `\r`; returns `$true` iff `-ceq $Expected`; else `Write-AxonError 'confirmation did not match; aborted'` and returns `$false` |
| Postgres env check | `axon_check_postgres_env <expected>`: finds docker via `axon_docker` (returning 1 if missing); runs `"$docker" inspect --type container --format '{{index .Config.Labels "axon.env"}}' axon-postgres </dev/null 2>/dev/null` (`--type container`, so an image, volume or network of that name is never matched; `</dev/null` so `docker` can never consume a piped confirmation line meant for `axon_confirm`); if inspect returns non-zero, returns 0 (container absent); strips trailing `\r`/`\n`; if non-empty and not `<no value>` and `!= $expected`, prints `axon_err "axon-postgres belongs to '$actual', not '$expected'; stop that stack first"` and returns 1; else returns 0 | `Test-AxonPostgresEnvironment -Expected <string>`: finds docker via `Find-AxonDocker` (returning `$false` if missing); captures stdout (suppressing stderr) and checks `$LASTEXITCODE`; normalizes `$null` or array output safely under `Set-StrictMode -Version Latest` (`(@($out) -join "`n").TrimEnd("`r", "`n")`); returns `$true` / `$false` |

Extend `call-common.{sh,ps1}` with ops: `find-docker`, `compose-files <env>`, `compose <env> [args...]`, `compose-restore <env> [args...]` (invokes `axon_compose` / `Invoke-AxonCompose`, preserves its exit code, and prints `AFTER_ENV=<AXON_ENV or __UNSET__>` and `AFTER_CWD=<cwd>` afterward so tests verify restoration), `docker-exec [args...]`, `confirm <expected>` (prompt `Type '<expected>' to confirm`), `check-postgres-env <expected>`. In `call-common.ps1`, the `compose` and `docker-exec` ops call the helper as a statement and then `exit $LASTEXITCODE`, never `$rc = Invoke-...`.

- [x] **Step 1: Extend `call-common.{sh,ps1}` and add failing cases to `tests/scripts/test_common.sh`**

Cases to add to `test_common.sh`:
```bash
find_docker_prefers_override()       # TWIN_AXON_DOCKER=/some/docker -> prints it; without it -> fakes/docker(.ps1)
find_docker_ignores_user_override()  # ambient AXON_DOCKER=/some/docker -> still fakes/docker(.ps1)
compose_files_checks_existence()     # missing base -> RC 1, ERR "compose file not found";
                                     # base only, missing qa -> RC 1, ERR "compose file not found: docker/docker-compose.qa.yml";
                                     # both present -> RC 0, 4 lines (-f, docker/docker-compose.yml, -f, docker/docker-compose.qa.yml)
compose_runs_with_env_and_cwd()      # seed docker/docker-compose.{yml,development.yml}; TWIN_AXON_ENV=production;
                                     # AXON_FAKE_REAL_DOCKER="$REPO/tests/scripts/fixtures/spy-docker-env.sh";
                                     # twin call-common compose development ps -> RC 0;
                                     # each half: OUT has "AXON_ENV=development"; the CWD= value, through
                                     # canon_path, equals canon_path "$SB" (never compare raw paths);
                                     # Bash half: OUT has "MSYS_NO_PATHCONV=" (not set by axon_compose);
                                     # log has "docker\tcompose\t-f\tdocker/docker-compose.yml\t-f\tdocker/docker-compose.development.yml\tps"
compose_restores_env_and_cwd()       # seed compose files;
                                     # (a) TWIN_AXON_ENV=production: twin call-common compose-restore development ps -> RC 0;
                                     #     each half: OUT has "AFTER_ENV=production" and canon_path(AFTER_CWD) == canon_path("$T_TMP/cwd");
                                     # (b) TWIN_AXON_ENV unset: twin call-common compose-restore development ps -> RC 0;
                                     #     each half: OUT has "AFTER_ENV=__UNSET__" and canon_path(AFTER_CWD) == canon_path("$T_TMP/cwd")
compose_passes_stdout_through()      # seed compose files; docker.compose.stdout=$'NAME axon-postgres\nrow 2\n';
                                     # twin call-common compose development ps -> RC 0;
                                     # each half: OUT (CR stripped) equals exactly "NAME axon-postgres\nrow 2"
                                     # (catches a PowerShell helper that captures Docker's output);
                                     # docker.compose.exit=17 -> RC 17 in both halves, stdout still passed through
docker_exec_preserves_paths()        # AXON_FAKE_REAL_DOCKER="$REPO/tests/scripts/fixtures/spy-docker-env.sh"
                                     # twin call-common docker-exec axon-postgres ls /var/lib/postgresql -> RC 0;
                                     # log has literal "/var/lib/postgresql" in both halves (no MSYS rewrite);
                                     # Bash half OUT has "MSYS_NO_PATHCONV=1" (proves axon_docker_exec sets it,
                                     # since MSYS2 does not convert paths when bash spawns the Bash fake)
docker_exec_passes_stdout_through()  # docker.exec.stdout="pg-output" -> OUT is exactly "pg-output" in both halves;
                                     # docker.exec.exit=3 -> RC 3 in both halves
confirm_matches_exact_text()         # TWIN_STDIN=$'development\r\n' -> RC 0, ERR "Type 'development' to confirm: ";
                                     # TWIN_STDIN='development' (no newline) -> RC 0;
                                     # TWIN_STDIN=$'Development\n' -> RC 1, ERR "confirmation did not match";
                                     # TWIN_STDIN=$' development \n' -> RC 1;
                                     # TWIN_STDIN=$'\n' -> RC 1;
                                     # TWIN_STDIN='' -> RC 1 (no hang)
check_postgres_env_guards()          # docker.inspect.exit=1 -> RC 0 (absent);
                                     # docker.inspect.stdout="development" -> RC 0;
                                     # docker.inspect.stdout="" -> RC 0;
                                     # docker.inspect.stdout="<no value>" -> RC 0;
                                     # docker.inspect.stdout="qa" (expecting development) -> RC 1,
                                     # ERR "axon-postgres belongs to 'qa', not 'development'";
                                     # log in both halves matches 'docker\tinspect\t--type\tcontainer\t--format\t{{index .Config.Labels "axon.env"}}\taxon-postgres'
```

- [x] **Step 2: Run to see them fail**

Run: `bash tests/scripts/run.sh common`
Expected: FAIL (helpers not implemented yet).

- [x] **Step 3: Implement the helpers in `scripts/lib/common.sh` and `scripts/lib/common.ps1`**

Ensure in `common.ps1` that `Invoke-AxonCompose` and `Invoke-AxonDockerExec` emit nothing to the success stream themselves and never assign, pipe or `return` Docker's output (see Review Focus), that `Invoke-AxonCompose` does not pass an empty array weirdly when `$Arguments` is empty, and that `Test-AxonPostgresEnvironment` does not throw on nonzero `$LASTEXITCODE` under `$ErrorActionPreference = 'Stop'` (suppress stderr carefully: `2>$null` on native command in PowerShell 7 without tripping `$ErrorActionPreference` by capturing stdout with `& $docker ... 2>$null` or checking `$LASTEXITCODE` — verify in tests!).

- [x] **Step 4: Verify**

Run: `bash tests/scripts/run.sh`
Expected: all files PASS, `0 failed`.

- [x] **Step 5: Commit**

```bash
git add --chmod=+x scripts/lib/common.sh tests/scripts/fixtures/call-common.sh tests/scripts/test_common.sh
git add scripts/lib/common.ps1 tests/scripts/fixtures/call-common.ps1
git commit -m "feat(scripts): add Docker, compose and confirmation helpers to common"
```

---

### Task 3: The `compose` operator script (`compose.{sh,ps1}`) and its tests

**Files:**
- Create: `compose.sh`, `compose.ps1`, `tests/scripts/test_compose.sh`

**Interfaces:**
- Consumes: `axon_parse_env`, `axon_usage_error`, `axon_err`, `axon_compose`, `axon_compose_files`, `axon_confirm`, `axon_check_postgres_env` and their PowerShell twins (Task 2).
- PowerShell signature: `[CmdletBinding(PositionalBinding = $false)]` with `[Parameter(ValueFromRemainingArguments = $true)][string[]]$Rest`, `[switch]$App`, `[switch]$Volumes`, `[switch]$Force`.

**Commands and argument rules:**
- `help`, `-h`, `--help`, or no arguments (with no flags): print help to stdout, exit 0. Flags with no command (e.g. `./compose.sh --force`, `--app`, `--volumes`; in `compose.ps1`, check all three switches `$App`, `$Volumes`, `$Force` when `$Rest` is empty, mirroring `vault.ps1`): usage error `unknown command '<flag>'`, exit 2.
- Every command accepts an optional positional `[env]` defaulting to `development`, validated with `axon_parse_env` / `Resolve-AxonEnvironment`. Flags may appear before or after `[env]`. Any unknown flag or extra positional argument is a usage error (exit 2).
- Profile handling: in `development`, every command EXCEPT `up` without `--app` passes `--profile app` before the Docker Compose subcommand. `up development --app` passes `--profile app`; `up development` omits it. `qa` and `production` never pass `--profile app`.

| Command | Accepted options | Guards & Docker Compose args |
| --- | --- | --- |
| `up [env] [--app]` | `--app` (development only; exit 2 on `qa`/`production`) | `[--profile app] up -d --wait` |
| `down [env] [--volumes] [--force]` | `--volumes`, `--force` (`--force` without `--volumes` is exit 2) | Without `--volumes`: `[--profile app] down`. With `--volumes`: (1) check compose files exist first via `axon_compose_files "$env" >/dev/null` (`if ($null -eq (Get-AxonComposeFiles ...))` in PS, never emitting `-f` lines to stdout; exit 1); (2) if `production` and no `--force`, exit 1 (`refusing to remove production volumes without --force`, PS `-Force`) without calling docker or prompting; (3) `axon_check_postgres_env "$env"` (exit 1 on mismatch, before prompting); (4) if `production` OR no `--force`, `axon_confirm "This removes the $env volumes. Type '$env' to confirm" "$env"` (exit 1 on mismatch/EOF); (5) `[--profile app] down --volumes`. |
| `restart [env]` | none | `[--profile app] restart` |
| `ps [env]` | none | `[--profile app] ps` |
| `logs [env] [service]` | none (second positional optional `service`; cannot start with `-`) | `[--profile app] logs -f [service]` |
| `config [env]` | none | `[--profile app] config --no-env-resolution` |
| `build [env]` | none | `[--profile app] build` |

Help text (Bash; PowerShell replaces `./compose.sh` with `./compose.ps1`, `--app` with `-App`, `--volumes` with `-Volumes`, `--force` with `-Force`):
```text
compose: run Docker Compose for one environment (base file plus one overlay).

USAGE
  ./compose.sh <command> [env] [options]

COMMANDS
  up [env] [--app]        Start the stack in the background and wait until healthy.
  down [env] [--volumes] [--force]
                          Stop and remove the stack's containers (and volumes with --volumes).
  restart [env]           Restart running containers of the stack.
  ps [env]                List containers of the stack.
  logs [env] [service]    Follow container logs (one service, or all).
  config [env]            Print the resolved compose configuration without expanding vault files.
  build [env]             Build the stack's images.
  help                    Show this help.

OPTIONS
  env                     development (default), qa or production.
  --app                   up (development only): also start the app profile (axon-server, axon-web, axon-nginx-app).
  --volumes               down: also remove named volumes; asks you to type the environment name.
  --force                 down --volumes: skip the confirmation in development and qa; required in production (which still asks).

EXAMPLES
  ./compose.sh up
  ./compose.sh up development --app
  ./compose.sh logs development axon-postgres
  ./compose.sh down development --volumes
  ./compose.sh config development

EXIT CODES
  0  success
  1  refused guard, unconfirmed prompt or failure
  2  usage error
  *  exit code returned by docker compose

MORE
  docs/scripts.md
```

- [x] **Step 1: Write `tests/scripts/test_compose.sh` (the failing tests)**

Helper `seed_compose_files`: creates empty stub files `$SEED/docker/docker-compose.yml` and `$SEED/docker/docker-compose.{development,qa,production}.yml`.

Cases:
```bash
help_everywhere()                     # help, -h, --help, '' -> RC 0; all 6 sections in order; normalized PS_OUT == SH_OUT
usage_errors()                        # bogus | --app | --volumes | --force | up staging | up development extra |
                                      # up qa --app | up production --app | down development --force |
                                      # down development --app | restart qa --force | ps development extra |
                                      # logs staging | logs development axon-postgres extra | logs development --app |
                                      # config development --volumes | build qa --app
                                      # -> RC 2, ERR "help' for usage", empty fake log
missing_overlay_refuses()             # seed only base + development; compose up qa -> RC 1, ERR "compose file not found", empty log
up_default_and_app()                  # up -> no --profile app, up -d --wait; up development -> same;
                                      # up --app, up development --app, up --app development -> --profile app up -d --wait;
                                      # up qa -> docker-compose.qa.yml up -d --wait (no --profile app)
dev_commands_include_app_profile()    # down, restart, ps, logs, logs development axon-postgres, config, build
                                      # -> each passes --profile app; config passes --no-env-resolution; logs passes logs -f
qa_and_prod_omit_app_profile()        # down qa, restart qa, ps production, logs qa axon-api, config production, build qa
                                      # -> no --profile app, exact -f pair for env, config passes --no-env-resolution
propagates_docker_exit_code()         # docker.compose.exit=17 on compose ps development -> RC 17 in both halves
ps_output_reaches_stdout()            # docker.compose.stdout=$'NAME axon-postgres\n' on compose ps, logs development and config
                                      # -> OUT (CR stripped) is exactly "NAME axon-postgres" in both halves
sets_axon_env_over_ambient()          # TWIN_AXON_ENV=production + AXON_FAKE_REAL_DOCKER=spy-docker-env.sh + compose ps development
                                      # -> OUT has AXON_ENV=development in both halves
down_volumes_dev_and_qa()             # dev without --force: empty stdin -> RC 1 (no compose down); wrong text -> RC 1;
                                      # "development\n" -> RC 0 (inspect + compose down --volumes, empty OUT);
                                      # dev --force with empty stdin -> RC 0 (inspect + compose down --volumes, empty OUT);
                                      # down --volumes --force development -> RC 0 (flipped flag order, empty OUT);
                                      # qa --force with empty stdin -> RC 0 (inspect + compose down --volumes, empty OUT)
down_volumes_production_rules()       # without --force (even with "production\n") -> RC 1,
                                      # ERR "refusing to remove production volumes without", empty OUT, empty log (no docker call);
                                      # with --force and empty stdin -> RC 1 (inspect only, no compose down);
                                      # with --force and "development\n" -> RC 1 (inspect only);
                                      # with --force and "production\n" -> RC 0 (inspect + compose down --volumes, empty OUT)
down_volumes_refuses_other_env_pg()   # docker.inspect.stdout="qa" + down development --volumes --force -> RC 1,
                                      # ERR "axon-postgres belongs to 'qa', not 'development'", no compose down;
                                      # docker.inspect.stdout="development" + down production --volumes --force with
                                      # stdin "production\n" -> RC 1, ERR "belongs to 'development'", no compose down;
                                      # docker.inspect.exit=1 + down development --volumes --force -> RC 0, compose down runs
```

- [x] **Step 2: Run to see it fail**

Run: `bash tests/scripts/run.sh compose`
Expected: FAIL (`compose.sh` missing).

- [x] **Step 3: Implement `compose.sh` and `compose.ps1`**

In `compose.ps1`, call `Invoke-AxonCompose` as a statement and finish with `exit $LASTEXITCODE`; never `$rc = Invoke-AxonCompose ...`, which would swallow Docker's output (Review Focus).

- [x] **Step 4: Verify**

Run: `bash tests/scripts/run.sh`
Expected: all files PASS, `0 failed`.

- [x] **Step 5: Commit**

```bash
git add --chmod=+x compose.sh tests/scripts/test_compose.sh
git add compose.ps1
git commit -m "feat(scripts): add the compose operator script"
```

---

### Task 4: Base compose file, development Postgres overlay and `docker/.env.example`

**Files:**
- Create: `docker/docker-compose.yml`, `docker/docker-compose.development.yml`, `docker/.env.example`

**Interfaces:**
- Consumes: `compose.{sh,ps1}` (Task 3), `!ref/vault/<env>/postgres.env` (I2).
- Produces:
  - `docker/docker-compose.yml`:
    - `name: axon`
    - Service `axon-postgres`: `image: postgres:18`, `container_name: axon-postgres`, `shm_size: 256m`, `env_file: ["../!ref/vault/${AXON_ENV:?AXON_ENV must be set (use ./compose.sh or ./compose.ps1)}/postgres.env"]`, `environment: { POSTGRES_DB: axon }`, `labels: { axon.env: "${AXON_ENV:?AXON_ENV must be set (use ./compose.sh or ./compose.ps1)}" }`, `volumes: ["pgdata:/var/lib/postgresql"]`, `healthcheck` (`test: ["CMD-SHELL", "pg_isready -h 127.0.0.1 -U \"$$POSTGRES_USER\" -d \"$$POSTGRES_DB\""]`, interval 5s, timeout 5s, retries 10, start_period 10s; `CMD-SHELL` so the container's shell expands the variables, `-h 127.0.0.1` so the socket-only server of first-start initialization never counts as ready), `networks: [axon-net]`.
    - Network `axon-net`: `name: axon-net`, `driver: bridge`, `ipam.config`: `subnet: 172.31.0.0/24`, `gateway: 172.31.0.1`.
    - Volume `pgdata`: `name: "axon-${AXON_ENV:?AXON_ENV must be set (use ./compose.sh or ./compose.ps1)}-pgdata"`.
  - `docker/docker-compose.development.yml`:
    - Service `axon-postgres`: `ports: ["127.0.0.1:5433:5432"]`.
    - Comment noting I4 adds Zitadel, nginx front doors, Postgres init and the `app` profile.
  - `docker/.env.example`:
    - Header explaining it is copied to `docker/.env` for `qa` or `production` (`development` needs no `docker/.env`), holds non-secret deployment settings only (secrets live in `!ref/vault/<env>/`), and must not set `AXON_ENV` (`compose` sets it). It also says that Docker Compose reads `docker/.env` only to fill in `${VAR}` references in the compose files, never as container environment: the qa and production compose files (I6) pass required values to the containers as `${VAR:?…}` (so compose refuses to resolve until each required one is set) and optional ones as `${VAR:-}` (so blank values count as unset).
    - Sections for: public URLs & CORS (`AXON__SERVER__PUBLIC_URL`, `AXON__SERVER__WEB_URL`, optional `AXON__SERVER__CORS__ALLOWED_ORIGINS`, which falls back to `web_url`'s origin when blank), reverse proxy (`AXON__SERVER__TRUSTED_PROXIES=172.31.0.1/32`), auth/OIDC (`AXON__AUTH__OIDC__ISSUER`, `AXON__AUTH__OIDC__AUDIENCES`, `AXON__AUTH__OIDC__WEB_CLIENT_ID`, `AXON__AUTH__OIDC__APP_CLIENT_ID`, `AXON__AUTH__OIDC__CLI_CLIENT_ID` — noting at least one client id is required — and the mutually exclusive, first-boot-only `AXON__AUTH__BOOTSTRAP__ADMIN_EMAIL` / `AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT`, left blank and annotated so copying `.env.example` never sets both), web container (`AXON_WEB_API_BASE_URL`, optional `AXON_WEB_IDP_ORIGIN`, blank in `api_key` mode), and production-only images (`AXON_SERVER_IMAGE`, `AXON_WEB_IMAGE`).
    - Not in the template: `AXON__AUTH__MODE` (`oidc` is already the default in `default.toml`) and `AXON__DATABASE__URL` (`postgres://axon-postgres:5432/axon` is fixed inside `axon-net`, so the I6 compose files set it inline, as the development `app` profile does; it is not a value the contract lists for the operator to set).

- [x] **Step 1: Write the three files**

Ensure LF line endings (`*.yml` is `eol=lf` in `.gitattributes`) and 2-space YAML indentation (`.editorconfig`).

- [x] **Step 2: Verify `compose config` and secret redaction against real Docker Compose**

Run (Git Bash, from the repository root where `!ref/vault/development/postgres.env` is unpacked). The password is never printed and never a process argument: `grep -f -` reads it as a pattern from standard input (`printf` is a builtin, so it spawns no process).
```bash
docker compose version
check_config() {
  local cfg=$1 pw
  printf '%s\n' "$cfg" | grep -q 'axon-development-pgdata' || return 1
  printf '%s\n' "$cfg" | grep -q 'postgres.env' || return 1
  pw=$(. ./scripts/lib/common.sh && axon_vault_get '!ref/vault/development/postgres.env' POSTGRES_PASSWORD) || return 1
  [ -n "$pw" ] || return 1
  ! printf '%s\n' "$pw" | grep -Fqf - <(printf '%s\n' "$cfg")
}
cfg=$(./compose.sh config development) && check_config "$cfg" && echo sh-ok
cfg=$(pwsh -NoProfile -File ./compose.ps1 config development) && check_config "$cfg" && echo ps-ok
```
Expected: `sh-ok` and `ps-ok` (`axon-development-pgdata` and `postgres.env` present, password non-empty and absent). Record the `docker compose version` output in this task's commit message body and in the Task 6 result (`--no-env-resolution` was first checked on Docker Compose v5.7.1 while reviewing this plan).

- [x] **Step 3: Verify `compose up` starts a healthy `axon-postgres` on 5433 and accepts the vault's credentials**

Run:
```bash
./compose.sh up
docker inspect --type container --format '{{.State.Health.Status}} {{index .Config.Labels "axon.env"}}' axon-postgres
docker port axon-postgres 5432/tcp
# Connect through the published host port with the vault's credentials. The password goes
# through the environment (PGPASSWORD, passed by name with -e), never on a command line.
# host.docker.internal reaches the host's loopback-published port from a container
# (Docker Desktop; on Linux Engine add --add-host=host.docker.internal:host-gateway).
(
  . ./scripts/lib/common.sh
  vault='!ref/vault/development/postgres.env'
  PGUSER=$(axon_vault_get "$vault" POSTGRES_USER) || exit 1
  PGPASSWORD=$(axon_vault_get "$vault" POSTGRES_PASSWORD) || exit 1
  export PGUSER PGPASSWORD
  MSYS_NO_PATHCONV=1 docker run --rm -e PGUSER -e PGPASSWORD postgres:18 \
    psql -h host.docker.internal -p 5433 -d axon -tAc 'select current_database()'
)
./compose.sh ps
./compose.sh down
```
Expected: `healthy development`; `docker port` prints only `127.0.0.1:5433`; the `psql` subshell prints `axon` and exits 0 (credentials from `!ref/vault/development/postgres.env` accepted over TCP on 5433); `./compose.sh down` stops and removes the container cleanly. Task 6 Step 4 repeats the host-side check with `#[sqlx::test]`.

- [x] **Step 4: Verify `git ls-files --eol`**

```bash
git add docker/docker-compose.yml docker/docker-compose.development.yml docker/.env.example
git ls-files --eol docker/docker-compose.yml docker/docker-compose.development.yml docker/.env.example
```
Expected: `i/lf` for both `*.yml` files.

- [x] **Step 5: Commit**

```bash
git commit -m "feat(docker): add base compose file, dev postgres overlay and env example" \
  -m "compose config --no-env-resolution checked on Docker Compose <version from Step 2>."
```

---

### Task 5: Align contract 03 and update `AGENTS.md`

**Files:**
- Modify: `docs/contracts/03. Infrastructure and tooling.md`, `AGENTS.md`

- [x] **Step 1: Align contract 03 with the decisions of I3**

1. [Docker -> Names](../contracts/03.%20Infrastructure%20and%20tooling.md#files): note that `axon-postgres` carries the label `axon.env` set to `${AXON_ENV:?}`, which destructive scripts inspect to reject cross-environment operations.
2. [Operator scripts](../contracts/03.%20Infrastructure%20and%20tooling.md#operator-scripts) table, `compose` row: update `down [env] [--volumes]` to `down [env] [--volumes] [--force]` (matching "Rules every script keeps").
3. [Rules every script keeps](../contracts/03.%20Infrastructure%20and%20tooling.md#rules-every-script-keeps): after `` `compose config` shows vault files as paths ``, note `(`--no-env-resolution`)` (Task 4 confirmed it on the Docker Compose version recorded there; otherwise record what was verified).
4. Same section, the guard sentence: change "Both refuse when the running `axon-postgres` belongs to another environment than the one named" to "an existing `axon-postgres`, running or stopped,", since I3's guard (and I5's `db`, which reuses `axon_check_postgres_env`) inspects the container whatever its state, which also protects a stopped stack of another environment.

- [x] **Step 2: Update `AGENTS.md`**

1. Under **Commands** (Script tests): add `bash tests/scripts/run.sh compose` alongside `vault`.
2. Under **Operator scripts**: update the sentence to name `compose` (`./compose.sh` or `./compose.ps1`: `up`, `down`, `restart`, `ps`, `logs`, `config`, `build`) alongside `vault`, reinforcing that nobody types the `docker compose -f` chain by hand.

- [x] **Step 3: Verify links and spelling**

Run: `grep -n -i 'colour\|behaviour\|licence\|organis' AGENTS.md "docs/contracts/03. Infrastructure and tooling.md" docs/plans/2026-12-21-i3-*`
Expected: no match.

- [x] **Step 4: Commit**

```bash
git add "docs/contracts/03. Infrastructure and tooling.md" AGENTS.md
git commit -m "docs: record the compose script in the contract and the agent guide"
```

---

### Task 6: Exit gate

**Files:**
- Modify: `docs/plans/2026-12-21-i3-compose-and-postgres.md` (tick the steps, record the gate result under this task)

No Rust code changes in I3, though Step 4 exercises `#[sqlx::test]` against the running dev Postgres to prove the contract's claim ("This is all 02 F4 needs for `#[sqlx::test]`").

- [x] **Step 1: Run the full script suite in a fresh clone, with both halves**

```bash
clone="$(mktemp -d)/i3-clone"; git clone -q . "$clone"
(cd "$clone" && bash tests/scripts/run.sh)
git -C "$clone" status --short --untracked-files=all
```
Expected: every file PASS (`6 passed, 0 skipped, 0 failed`), no `pwsh not found` note; `git status` prints nothing.

- [x] **Step 2: Check executable modes**

```bash
git ls-files -s -- '*.sh' 'tests/scripts/fakes/*' | grep -v '\.ps1$' | grep -v '^100755'
git ls-files -s -- '*.sh' 'tests/scripts/fakes/*' | grep -v '\.ps1$' | wc -l
```
Expected: no output from the first; `23` from the second (I2's 20 plus `compose.sh`, `tests/scripts/test_compose.sh`, `tests/scripts/fixtures/spy-docker-env.sh`).

- [x] **Step 3: Run the Bash halves under Bash 3.2 on Linux**

```bash
MSYS_NO_PATHCONV=1 docker run --rm -v "$(cygpath -w "$clone"):/repo" -w /repo bash:3.2 \
  sh -c 'apk add -q 7zip && cp -r /repo /work && cd /work && bash --version | head -1 && bash tests/scripts/run.sh'
```
Expected: `version 3.2.57`, `6 passed, 0 skipped, 0 failed` (with the `pwsh not found` note). Remove `$clone` afterwards.

- [x] **Step 4: Live stack check (`compose up`, healthy Postgres on 5433, vault credentials, `#[sqlx::test]`, `compose config` redaction, `compose down`)**

From the main working tree (where `!ref/vault/development/postgres.env` is unpacked; never echo any secret):
1. `./compose.sh up` -> exits 0; `docker inspect --type container --format '{{.State.Health.Status}} {{index .Config.Labels "axon.env"}}' axon-postgres` prints `healthy development`.
2. `./compose.sh config development` and `./compose.ps1 config development` both exit 0, contain `postgres.env` and `axon-development-pgdata`, and contain no password from `!ref/vault/development/postgres.env`: rerun Task 4 Step 2's `check_config` (the password goes to `grep -f -` on standard input, never as an argument), and record the `docker compose version` output.
3. Run a focused `#[sqlx::test]` check against `postgres://localhost:5433/axon` using `POSTGRES_USER` and `POSTGRES_PASSWORD` read in a subshell via `axon_vault_get` (for example `cargo test -p axon-data` in `backend/` with `DATABASE_URL` exported only inside the subshell, never printed) -> PASS.
4. `./compose.ps1 ps` lists `axon-postgres` as healthy; `./compose.sh down` stops and removes the container cleanly.

- [x] **Step 5: Record the result and commit**

Under this task add a `**Result:**` line naming the commit the gate ran on and what each step printed.

```bash
git add docs/plans/2026-12-21-i3-compose-and-postgres.md
git commit -m "docs: record the I3 exit gate"
```

I3 needs no `-verification.md` or `-verification-deferred.md`: every check runs here, and cross-platform macOS / Linux-PowerShell script verification is already tracked in `docs/plans/2026-12-20-i2-script-library-and-vault-verification-deferred-done.md`. Any issue found that cannot be fixed within I3 goes to `docs/plans/2026-12-21-i3-compose-and-postgres-deferred.md` with a trigger.

**Result:** Gate ran on 884df31. Step 1: fresh clone `bash tests/scripts/run.sh` printed `6 passed, 0 skipped, 0 failed`, all six files PASS, `git status --short --untracked-files=all` empty. Step 2: no non-755 script modes; count `23`. Step 3: Linux `bash:3.2` reported `GNU bash, version 3.2.57(1)-release`, `note: pwsh not found; PowerShell halves skipped`, `6 passed, 0 skipped, 0 failed`. Step 4: `./compose.sh up` started `axon-postgres`; inspect printed `healthy development`; both `compose config` halves passed redaction with `sh-config-ok` and `ps-config-ok` on `Docker Compose version v5.7.1`; `cargo test -p axon-data` with `DATABASE_URL` at `127.0.0.1:5433` printed 11, 9 and 83 passed with 0 failed (the same suite with `localhost:5433` fails five pre-existing `user_changes` proxy tests, recorded in the deferred file); `pwsh -NoProfile -File ./compose.ps1 ps` (Git Bash cannot execute a `.ps1` directly) listed `axon-postgres` healthy; `./compose.sh down` removed the container and network cleanly.

**Follow-up review:** the gate above ran on 884df31; two commits followed it, `01ffab6` (contract 03 wording for required and optional deployment settings, no code) and `59b350e` (tests for missing Docker). A review after the gate fixed four points in one commit: the `compose.ps1` help descriptions now align (the twin help test squeezed spaces, so a new check asserts one description column in each half); `Test-AxonPostgresEnvironment` gives `docker inspect` an empty stdin like `</dev/null` in `common.sh`, and the `docker.ps1` fake now inherits stdin as native Docker does, so `inspect_never_reads_confirmation` catches a leak in both halves; `compose up`, `down` and `restart` now refuse when `axon-postgres` belongs to another environment (`state_commands_refuse_other_env_pg`, recorded in contract 03); and this note. After the fix, `bash tests/scripts/run.sh` printed `6 passed, 0 skipped, 0 failed` with both halves, and `run.sh compose` failed on the old code in the new cases.
