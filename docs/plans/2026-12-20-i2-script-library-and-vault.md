# I2: Script library, test harness and vault Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give the repository its shared script library, a plain-Bash test harness that runs the Bash and PowerShell halves of every operator script against fake tools and compares them, and the first operator script, `vault`, which creates, packs, unpacks and checks the encrypted secrets archive `!ref/vault.7z`.

**Architecture:** `scripts/lib/common.{sh,ps1}` hold the helpers every script shares (paths, environment parsing, reading a vault value as data, random values, SHA-256, finding 7-Zip, reading a password without echo). `tests/scripts/` holds the runner, `lib.sh` (assertions, sandboxes and the `twin` runner) and seven fakes, each a Bash script plus a `.ps1` shim. Every test copies the scripts into a throwaway sandbox repository, so no test ever touches the real `!ref/`. `vault.{sh,ps1}` call 7-Zip with relative paths from a fixed working directory, hand it the password only on standard input, and do their extraction and packing in `!tmp/vault-work/`, which every exit path removes.

**Tech Stack:** Bash 3.2 (the macOS floor; Git Bash and Linux in practice), PowerShell 7, 7-Zip (`7z`, `7zz` or Windows' `7z.exe`), coreutils (`sha256sum` or `shasum`, `od`, `base64`).

**Spec:** `docs/contracts/03. Infrastructure and tooling.md`: phase I2, [Vault](../contracts/03.%20Infrastructure%20and%20tooling.md#vault) (layout, archive, `vault` script), [Operator scripts](../contracts/03.%20Infrastructure%20and%20tooling.md#operator-scripts) (rules every script keeps, shared library and tests), [Risks and checks at phase start](../contracts/03.%20Infrastructure%20and%20tooling.md#risks-and-checks-at-phase-start) (7-Zip on standard input, Git Bash path conversion). Value shapes from `docs/contracts/02. Foundation.md` (`crypto.keys`, the gateway-token shape of `auth.api_key`).

**Prerequisite:** I1 is done (`ea45be3`, with the vault `.gitkeep` change of `4242142`/`33035f4`).

**Carried-over work:** scanned every `docs/plans/*-deferred.md` and `*-verification.md`. No open entry has an I2 trigger: the open deferred entries wait for 03 I6/I7, 04 C5 and contract 05; the open verification entries wait for 03 I4. Nothing is pulled in.

**Phase-start check (done while planning, 2026-12-20):** 7-Zip reads the password from a pipe, with one rule that the scripts must keep:

- For `t`, `x` and `l`, the `-p` switch is **left out**: 7-Zip then prompts and reads the password from standard input. A bare `-p` on these commands means an _empty_ password and fails with "Wrong password?".
- For `a`, a **bare** `-p` turns encryption on and reads the password once from standard input (no second "verify" read from a pipe).
- With standard input at EOF, `t` exits 255 (Linux) or 2 (Windows) without hanging.
- Confirmed with Windows `7z.exe` 26.02, Debian trixie `7z` (7-Zip 25.01) and Debian bookworm `7z` (26.02). `7zz` (the upstream Linux and macOS binary, same source) was not run: downloading it was blocked here. It goes to the `-verification-deferred.md` of Task 5 together with stock macOS Bash 3.2.
- 7-Zip is installed on this machine at `C:\Program Files\7-Zip\7z.exe` but is not on `PATH`, which is why the lookup in Task 2 falls back to that folder.

## Global Constraints

- **Twins.** Every operator script is `<name>.sh` plus `<name>.ps1` with the same commands, exit codes, help and tool calls, apart from flag spellings (`--force` / `-Force`, `--new-password` / `-NewPassword`). A change to one half of `common` or `vault` is matched in the other in the same commit.
- **Bash 3.2.** No associative arrays, `mapfile`/`readarray`, `${var,,}`/`${var^^}`, `declare -n`/`local -n`, `coproc`, `|&`, `&>>`, `printf -v` with arrays, negative array indices, or `"${arr[@]}"` of a possibly empty array under `set -u` (use `${arr[@]+"${arr[@]}"}`). Applies to `scripts/`, the root `*.sh` and everything under `tests/scripts/`.
- **PowerShell 7.** Each `.ps1` starts with `#Requires -Version 7.0`, `Set-StrictMode -Version Latest` and `$ErrorActionPreference = 'Stop'`, except the three-line fake shims of Task 1, which must not change the caller's settings. Helper functions use Verb-Noun names that no built-in alias shadows. Every path goes through `-LiteralPath` (`Push-Location`, `Get-ChildItem`, `Remove-Item`, `Test-Path`, `Move-Item`), so a `[` in the clone's path is never read as a wildcard.
- **Bash pipes.** `vault.sh` runs with `set -euo pipefail`. A `printf … | 7z …` pipe is judged by `${PIPESTATUS[1]}` (7-Zip's status), never by the pipe's status, so a `SIGPIPE` in `printf` when 7-Zip does not read its input is not a failure. Cleanup runs from `trap cleanup EXIT INT TERM HUP`.
- **Help layout.** Sections `USAGE`, `COMMANDS`, `OPTIONS`, `EXAMPLES`, `EXIT CODES`, `MORE`, in that order, printed to stdout with exit 0 for `help`, `-h`, `--help` or no command.
- **Exit codes.** `0` success; `1` refused guard, wrong password or failure; `2` usage error; `3` `vault check` found a difference.
- **No secret reaches the terminal or a command line.** Scripts name files and keys, never values. The password goes to 7-Zip only on standard input; no `-p<value>` anywhere. No password in an environment variable.
- **Passwords are printable ASCII** (`0x20` to `0x7E`, spaces included and kept: Bash reads with `IFS= read -r`). Anything else is refused at the prompt, because Bash pipes UTF-8 bytes while Windows `7z.exe` may decode its standard input with the console code page, so the two halves would derive different keys from the same non-ASCII password. 7-Zip must derive the same key from both halves: Bash sends the password plus LF, while PowerShell's `$password | & $sevenZip` appends CRLF on Windows. The phase-start check only covered the Bash pipe, so the cross-half `z7` checks of Task 4 are the proof; if they show that Windows `7z.exe` keeps the `\r`, the PowerShell half changes how it writes standard input (for example a `[byte[]]` of the password plus LF) until they pass, and Task 5 records the finding in the contract.
- **Permissions.** `vault.sh` sets `umask 077` at its top, before any command. On Linux and macOS both halves leave every vault file at mode `600` and every folder they create (`!ref/vault/<env>/`, `!tmp/vault-work/`) at `700`: Bash through the umask plus an explicit `chmod` after moving extracted files, PowerShell through `[System.IO.File]::SetUnixFileMode` (skipped when `$IsWindows`).
- **Never source a vault file.** Values are read as data, line by line.
- **Vault values.** Passwords 43 base62 characters; `ZITADEL_MASTERKEY` exactly 32 base62 characters; `AXON__CRYPTO__KEYS` `v1:` plus standard base64 of 32 random bytes (44 characters, one `=`); `AXON__AUTH__API_KEY` `axk_` plus 43 base62 characters. Base62 alphabet `0-9A-Za-z`, each character drawn alone by rejection sampling: Bash reads bytes from `/dev/urandom`, discards any byte `>= 248` and maps the rest with `% 62`; PowerShell uses `[System.Security.Cryptography.RandomNumberGenerator]::GetInt32(62)`.
- **Vault files** the scripts write are `KEY=value` lines, LF endings, UTF-8 without BOM, final newline. Reading tolerates a hand-edited file: a leading UTF-8 BOM and trailing `\r` are ignored, and a missing final newline still yields the last line. `init` leaves a complete file byte for byte as it is, CRLF included; it normalizes only a file it rewrites. `!ref/vault/<env>/` for `development`, `qa`, `production` only.
- **Scratch.** Only `!tmp/vault-work/` (fixed name, git-ignored); removed at the start of every archive command and on every exit path.
- **Executable bit.** Every `*.sh` (`_core.sh` included) and every extensionless fake is added with `git add --chmod=+x`.
- US English everywhere. Commit messages are Conventional Commits ending with `-m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"`; each commit stages only its task's **Files** list.
- On Windows, run the tests from Git Bash (`bash` in PowerShell can resolve to the WSL launcher in `System32`).

## Review Focus

- **Running `init` or `pack` before `unpack` must not replace the shared secrets.** On a fresh clone, `init` would generate new random values and `pack` (the password is right, so `7z t` passes) would replace the archive with them; packing a disk that holds only `development/` would drop qa and production. `init` refuses an environment whose folder is missing while `!ref/vault.7z` exists, and `pack` refuses when a file is only in the archive, both unless `--force`. Tests `init_refuses_before_unpack` (Task 3) and `pack_refuses_files_only_in_archive` (Task 4).
- **The two halves must make archives the other half opens.** Each twin case packs and tests within one half's sandbox, so a half that hands 7-Zip a different password (CRLF, trimmed spaces, another encoding) would still pass its own round trip. Every archive the PowerShell half writes is also opened with the password piped from Bash by `z7`, run per half through `each_half`. Tests `pack_first_archive`, `pack_password_with_spaces` and `new_password` in Task 4.
- **A password prompt with nothing on standard input.** In CI, a pipe or a test, `vault pack` with stdin at EOF must exit 1 with "no password given", not hang or pack with an empty password. Test `pack_without_input_fails` in Task 4.
- **A vault file edited in Notepad.** CRLF line endings, a missing final newline or a UTF-8 BOM must not corrupt a value or duplicate a key: `axon_vault_get` strips the `\r` and a leading BOM, and `init` adding a key to such a file writes it back with LF endings, no BOM and each key on its own line. Tests `init_repairs_crlf_and_missing_newline` and `init_strips_bom` in Task 3.
- **A run killed halfway leaves decrypted secrets in `!tmp/vault-work/`.** The next archive command removes the leftover before it starts, and a failing command removes its own. Test `stale_scratch_is_removed` in Task 4.
- **Dotfiles in an environment folder.** PowerShell on Linux treats `.name` as hidden and `Get-ChildItem` skips it without `-Force`, so the halves would disagree about a `.note` file. Test `check_sees_dotfiles` in Task 4.
- **The PowerShell fake shim runs the wrong Bash.** On Windows `bash` on `PATH` from pwsh may be WSL's launcher, and MSYS would rewrite `/var/lib/postgresql` in the arguments. The shim runs `$env:AXON_TEST_BASH` with `MSYS_NO_PATHCONV=1`, and the PowerShell half's fake log must equal the Bash half's. Test `fakes_log_alike_from_both_halves` in Task 1.

## Out of scope (owned elsewhere)

- The compose `-f` chain, the `docker` command (`AXON_DOCKER`), the typed confirmation and `MSYS_NO_PATHCONV` around `docker exec`: I3 adds them to `common` with `compose`, their first consumer.
- `doctor`'s 7-Zip row and install commands: I5 (it reuses `axon_find_7z` / `Find-Axon7Zip`).
- `docs/scripts.md` (named in the help's `MORE` section), the README and the scripts skill: I8.
- CI wiring of `bash tests/scripts/run.sh`: I7.

## File structure

```text
scripts/lib/common.sh, common.ps1          # shared helpers (Task 2)
vault.sh, vault.ps1                        # the vault script (Tasks 3, 4)
tests/scripts/run.sh                       # runs every tests/scripts/test_*.sh (Task 1)
tests/scripts/lib.sh                       # assertions, sandboxes, twin runner (Task 1)
tests/scripts/fakes/_core.sh               # shared fake behavior (Task 1)
tests/scripts/fakes/{docker,sqlx,cargo,psql,pnpm,7z,curl}       # Bash fakes (Task 1)
tests/scripts/fakes/{docker,sqlx,cargo,psql,pnpm,7z,curl}.ps1   # PowerShell shims (Task 1)
tests/scripts/fixtures/calls-tools.{sh,ps1}, mismatch.{sh,ps1}  # harness self-test (Task 1)
tests/scripts/fixtures/call-common.{sh,ps1}                     # common-library driver (Task 2)
tests/scripts/test_harness.sh, test_bash32.sh                   # (Task 1)
tests/scripts/test_common.sh                                    # (Task 2)
tests/scripts/test_vault_cli.sh                                 # help, usage, init (Task 3)
tests/scripts/test_vault_archive.sh                             # pack, check, unpack (Task 4)
```

---

### Task 0: Commit this plan

**Files:**

- Create: `docs/plans/2026-12-20-i2-script-library-and-vault.md`

- [x] **Step 1: Commit**

```bash
git add docs/plans/2026-12-20-i2-script-library-and-vault.md
git commit -m "docs: add the I2 plan" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

Expected: `git status --short` prints nothing.

---

### Task 1: Test harness and fakes

**Files:**

- Create: `tests/scripts/run.sh`, `tests/scripts/lib.sh`, `tests/scripts/fakes/_core.sh`, the seven fakes and their `.ps1` shims, `tests/scripts/fixtures/calls-tools.{sh,ps1}`, `tests/scripts/fixtures/mismatch.{sh,ps1}`, `tests/scripts/test_harness.sh`, `tests/scripts/test_bash32.sh`

**Interfaces:**

- Produces (`tests/scripts/lib.sh`, sourced by every test file; all names below are what Tasks 2 to 4 use):
  - `REPO`: absolute path of the repository. `T_TMP`: a per-file temp dir (`mktemp -d`), removed on exit. `HAVE_PWSH`: `1` when `pwsh` is on `PATH`. `AXON_TEST_BASH`: exported; the running Bash as a native path (`cygpath -w "$BASH"` when `cygpath` exists, else `$BASH`).
  - `t_case <name> <function>`: runs the function in a subshell, prints `ok <name>` or `FAIL <name>` plus the messages its assertions printed. A case fails when any assertion inside it failed (assertions append to `$T_TMP/failures`; they do not stop the case).
  - Assertions, each printing `expected`/`actual` on failure: `t_eq <expected> <actual> <message>`, `t_match <ERE> <actual> <message>`, `t_not_contains <needle> <haystack> <message>`, `t_true <message> <command...>`, `t_file <path>`, `t_no_file <path>`.
  - `t_skip <reason>`: exit 77 from the file. `t_done`: exit 1 if any case failed, else 0.
  - `t_sandbox`: sets `SEED` to a fresh dir holding copies of the root `*.sh` and `*.ps1`, `scripts/`, `tests/scripts/fixtures/` and an empty `!tmp/.gitkeep`. Tests may add files to `$SEED` before calling `twin`.
  - `twin <script> [args...]`: `<script>` is a path relative to the sandbox without extension (`vault`, `tests/scripts/fixtures/calls-tools`). Copies `$SEED` to fresh `$SB_SH` and `$SB_PS`, then runs `bash "$SB_SH/<script>.sh" args` and, when `HAVE_PWSH=1`, `pwsh -NoProfile -NonInteractive -File <native path of $SB_PS/<script>.ps1> <translated args>`. Translation: an argument `--kebab-name` becomes `-KebabName`; `--help` and `-h` pass unchanged. Both halves get: stdin from `$TWIN_STDIN` (its bytes as they are, written with `printf '%s'`; tests build it with `$'…'` so `\n` is a newline; empty means `/dev/null`), cwd `$T_TMP/cwd` (outside the sandbox, so "runs from any directory" is always exercised), `PATH` with `$REPO/tests/scripts/fakes` first, `AXON_FAKE_LOG` set to the half's own log, every `AXON_FAKE_*` variable the test exported. `AXON_7Z` is unset for both halves unless the test sets `TWIN_AXON_7Z` (passed on as `AXON_7Z`), so a developer's own override never bypasses the fakes. When `timeout` is on `PATH` (Git Bash, Linux; not stock macOS), each half runs under `timeout 120`, and exit `124` records the failure `<half> timed out`, so a script waiting on a prompt fails the case instead of stalling the suite. Sets `SH_RC`, `PS_RC`, and the files `SH_OUT`, `SH_ERR`, `SH_LOG`, `PS_OUT`, `PS_ERR`, `PS_LOG`. Records a failure in the current case when the exit codes differ or the two logs differ after each half's sandbox root is replaced by `<root>` in its POSIX, `cygpath -w` and `cygpath -m` forms (literal replacement, not a regex).
  - `twin_continue <script> [args...]`: as `twin`, on the existing `$SB_SH` and `$SB_PS` (no re-copy); the logs are truncated first.
  - `each_half <function>`: calls the function once per half that ran, with `HALF` (`sh` or `ps`), `SB`, `RC`, `OUT`, `ERR` set to that half's values.
- Produces (fakes): `tests/scripts/fakes/<name>` is `exec bash "$(dirname "$0")/_core.sh" <name> "$@"`. `_core.sh` appends one line to `$AXON_FAKE_LOG` (the name, then each argument, separated by TAB), then: if `AXON_FAKE_REAL_<NAME>` is set, `exec`s that program with the same arguments and stdin (a spy); else prints `$AXON_FAKE_DIR/<name>.stdout` if that file exists and exits with `AXON_FAKE_EXIT_<NAME>` (default 0). `<NAME>` is the name upper-cased, non-alphanumerics as `_` (`7z` gives `AXON_FAKE_EXIT_7Z`). `<name>.ps1` is: set `$env:MSYS_NO_PATHCONV = '1'`, then `$input | & $env:AXON_TEST_BASH (Join-Path $PSScriptRoot '<name>') @args; exit $LASTEXITCODE`.

- [x] **Step 1: Write `tests/scripts/test_harness.sh` and `test_bash32.sh` (the failing tests)**

Fixtures: `calls-tools.sh` and `.ps1` both run `docker compose -f "/var/lib/postgresql" ps`, `curl -s "http://x/a b"` and `7z t archive`, then exit 4. `mismatch.sh` runs `docker ps -a`, `mismatch.ps1` runs `docker ps`; both exit 0.

Cases in `test_harness.sh`:

```bash
fakes_exist() {           # every fake and shim is present
  for n in docker sqlx cargo psql pnpm 7z curl; do
    t_file "$REPO/tests/scripts/fakes/$n"; t_file "$REPO/tests/scripts/fakes/$n.ps1"; done; }
fakes_log_alike_from_both_halves() {
  t_sandbox; twin tests/scripts/fixtures/calls-tools
  t_eq 4 "$SH_RC" "bash half exit"
  t_eq "$(printf 'docker\tcompose\t-f\t/var/lib/postgresql\tps\ncurl\t-s\thttp://x/a b\n7z\tt\tarchive')" \
       "$(cat "$SH_LOG")" "bash half log"
  # twin itself fails the case if PS_RC or PS_LOG differ (pwsh present)
}
fake_exit_code_is_configurable() {
  t_sandbox; AXON_FAKE_EXIT_DOCKER=5 twin tests/scripts/fixtures/calls-tools
  t_eq 5 "$SH_RC" "the fixture stops at the failing docker call"; }
twin_reports_a_mismatch() {   # with pwsh: twin, run with its failures sent to a separate file, records one
  t_sandbox; ( T_FAILURES="$T_TMP/inner-failures"; twin tests/scripts/fixtures/mismatch ) >/dev/null 2>&1
  t_true "twin flags different tool calls" test "$HAVE_PWSH" = 0 -o -s "$T_TMP/inner-failures"; }
twin_runs_outside_the_repo() {
  t_sandbox; twin tests/scripts/fixtures/calls-tools
  t_eq "$T_TMP/cwd" "$(cd "$T_TMP/cwd" && pwd)" "cwd exists"; }
```

`lib.sh` therefore keeps the failure file in `T_FAILURES` (default `$T_TMP/failures`), which a test may override.

`test_bash32.sh`: one case, `no_bash4_constructs`, that greps the root `*.sh`, `scripts/**/*.sh`, `tests/scripts/**/*.sh` and the extensionless fakes for `declare -A`, `local -A`, `mapfile`, `readarray`, `,,}`, `^^}`, `declare -n`, `local -n`, `coproc`, `|&` and `&>>`, and fails naming each hit.

- [x] **Step 2: Run it to see it fail**

Run (Git Bash): `bash tests/scripts/test_harness.sh`
Expected: fails at once (`lib.sh` does not exist).

- [x] **Step 3: Write `lib.sh`, `_core.sh`, the fakes, the shims and `run.sh`**

`run.sh [filter]`: runs each `tests/scripts/test_*.sh` whose name contains `filter` (all when none) in its own `bash` process, in name order; prints `PASS`, `SKIP (<reason>)` (exit 77) or `FAIL` per file with the file's output for failures; ends with `<n> passed, <n> skipped, <n> failed`; exits 1 when any failed. When `pwsh` is missing it prints once `note: pwsh not found; PowerShell halves skipped`.

- [x] **Step 4: Run the tests**

Run: `bash tests/scripts/run.sh`
Expected: `test_bash32.sh` and `test_harness.sh` PASS, `0 failed`. Then run once with `pwsh` hidden (`PATH` without its folder) and expect PASS with the note.

- [x] **Step 5: Commit**

```bash
git add --chmod=+x tests/scripts/run.sh tests/scripts/lib.sh tests/scripts/test_harness.sh tests/scripts/test_bash32.sh \
  tests/scripts/fakes/_core.sh tests/scripts/fakes/docker tests/scripts/fakes/sqlx tests/scripts/fakes/cargo \
  tests/scripts/fakes/psql tests/scripts/fakes/pnpm tests/scripts/fakes/7z tests/scripts/fakes/curl \
  tests/scripts/fixtures/calls-tools.sh tests/scripts/fixtures/mismatch.sh
git add tests/scripts/fakes/*.ps1 tests/scripts/fixtures/*.ps1
git commit -m "test(scripts): add the twin test harness and the fake tools" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 2: The shared script library

**Files:**

- Create: `scripts/lib/common.sh`, `scripts/lib/common.ps1`, `tests/scripts/fixtures/call-common.{sh,ps1}`, `tests/scripts/test_common.sh`

**Interfaces:**

- Consumes: `lib.sh` (Task 1).
- Produces (Bash / PowerShell; Bash functions print results on stdout and return a status, PowerShell functions return values):

| Purpose     | Bash                                                                                                                                                                                                                                                                                                                                                                                                         | PowerShell                                                                                                                                                                                     |
| ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Paths       | `AXON_ROOT`, `AXON_VAULT_DIR` (`$AXON_ROOT/!ref/vault`), `AXON_VAULT_ARCHIVE` (`$AXON_ROOT/!ref/vault.7z`), `AXON_TMP_DIR` (`$AXON_ROOT/!tmp`), `AXON_ENVIRONMENTS` (`"development qa production"`)                                                                                                                                                                                                          | `$AxonRoot`, `$AxonVaultDir`, `$AxonVaultArchive`, `$AxonTmpDir`, `$AxonEnvironments` (array)                                                                                                  |
| Messages    | `axon_err <msg>`: stderr `error: <msg>`. `axon_usage_error <script> <msg>`: stderr `error: <msg>` and `Run '<script> help' for usage.`, returns 2                                                                                                                                                                                                                                                            | `Write-AxonError`, `Exit-AxonUsage -Script -Message` (exits 2)                                                                                                                                 |
| Environment | `axon_parse_env <value>`: prints it when it is one of the three, else usage error naming them (`unknown environment 'x'; expected development, qa or production`), status 2                                                                                                                                                                                                                                  | `Resolve-AxonEnvironment -Value`                                                                                                                                                               |
| Vault value | `axon_vault_get <file> <key>`: value after the first `=` of the first line starting `<key>=`, a UTF-8 BOM at the start of the file and a trailing `\r` removed, the last line read even without a final newline; status 1 when the file or key is missing                                                                                                                                                    | `Get-AxonVaultValue -Path -Key` (`$null` when missing)                                                                                                                                         |
| Random      | `axon_random_base62 <n>`, `axon_random_base64 <bytes>`                                                                                                                                                                                                                                                                                                                                                       | `New-AxonRandomBase62 -Length`, `New-AxonRandomBase64 -Bytes`                                                                                                                                  |
| SHA-256     | `axon_sha256 <file>`: lowercase hex; `sha256sum`, else `shasum -a 256`                                                                                                                                                                                                                                                                                                                                       | `Get-AxonSha256 -Path`                                                                                                                                                                         |
| 7-Zip       | `axon_find_7z`: first of `$AXON_7Z`, `7z` on `PATH`, `7zz` on `PATH`, `$PROGRAMFILES/7-Zip/7z.exe` (via `cygpath -u`, Windows only); else stderr `7-Zip not found: install it (winget install 7zip.7zip, brew install sevenzip, apt install 7zip) or set AXON_7Z` and status 1                                                                                                                               | `Find-Axon7Zip` (`$env:ProgramFiles\7-Zip\7z.exe`; same message)                                                                                                                               |
| Password    | `axon_read_password <prompt>`: prompt on stderr; reads one line from stdin with `IFS= read -r` (plus `-s` when stdin is a terminal, then a newline on stderr), so leading and trailing spaces are kept; strips one trailing `\r`. On EOF or an empty line: stderr `error: no password given`, status 1. On a character outside `0x20`–`0x7E`: stderr `error: the password must be printable ASCII`, status 1 | `Read-AxonPassword -Prompt`: `[Console]::In.ReadLine()` with the prompt on stderr when input is redirected, else `Read-Host -AsSecureString`; same checks and messages; `$null` on any of them |

Root: `common.sh` sets `AXON_ROOT` from `${BASH_SOURCE[0]}/../..`; `common.ps1` from `$PSScriptRoot/../..`. Nothing reads a root override from the environment.

`call-common.sh <op> [args]` and `.ps1` source the library and map `env`, `vault-get`, `base62`, `base64`, `sha256`, `find-7z`, `password` to the function above, print the result and exit with its status (PowerShell: 1 for `$null`).

- [x] **Step 1: Write `test_common.sh`**

Each case uses `twin tests/scripts/fixtures/call-common <op> …` and asserts per half with `each_half`:

```bash
env_accepts_the_three()   # for e in development qa production: RC 0, OUT == e
env_rejects_others()      # for e in dev Production staging '': RC 2, ERR matches "unknown environment"
vault_get_reads_data()    # seed file: $'# KEY=c\nOTHERKEY=x\nKEY=a=b\r\nKEY=second\nEVIL=$(touch pwned)\nLAST=end'
                          # KEY -> "a=b"; EVIL -> '$(touch pwned)' literally and no file "pwned" in cwd or sandbox;
                          # LAST (no final newline) -> "end"; MISSING -> RC 1; missing file -> RC 1
vault_get_skips_bom()     # seed file: $'\xEF\xBB\xBFKEY=bom\n' -> KEY -> "bom"
base62_shape()            # base62 43 -> ^[0-9A-Za-z]{43}$; base62 32 -> 32 chars; two draws differ
base62_covers_alphabet()  # base62 4000 -> all 62 symbols appear
base64_shape()            # base64 32 -> 44 chars, decodes (base64 -d) to 32 bytes
sha256_known_vector()     # file "abc" without newline -> ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad
find_7z_prefers_override()# TWIN_AXON_7Z=/some/7z -> prints it; without it and with the fakes on PATH -> path ends in fakes/7z or fakes/7z.ps1
find_7z_ignores_user_override()  # AXON_7Z=/some/7z exported by the test, no TWIN_AXON_7Z -> path ends in fakes/7z or fakes/7z.ps1
password_from_pipe()      # TWIN_STDIN=$'s3cret\r\n' -> OUT "s3cret"; TWIN_STDIN=$'  two words \n' -> OUT "  two words ";
                          # empty stdin -> RC 1, ERR "no password given"; TWIN_STDIN=$'\n' -> RC 1;
                          # TWIN_STDIN=$'p\xC3\xA4ss\n' -> RC 1, ERR "printable ASCII"
```

- [x] **Step 2: Run it to see it fail**

Run: `bash tests/scripts/run.sh common`
Expected: FAIL (`scripts/lib/common.sh` missing).

- [x] **Step 3: Write `common.sh`, `common.ps1` and the drivers**

Random in Bash: draw with `od -An -N64 -tu1 /dev/urandom` in a loop, keep bytes `< 248`, map with `% 62` into `0-9A-Za-z`; base64 with `head -c <n> /dev/urandom | base64 | tr -d '\n'`. PowerShell: `GetInt32(62)` per character; `RandomNumberGenerator::GetBytes` and `[Convert]::ToBase64String`.

- [x] **Step 4: Run the tests**

Run: `bash tests/scripts/run.sh`
Expected: all files PASS, `0 failed`.

- [x] **Step 5: Commit**

```bash
git add --chmod=+x scripts/lib/common.sh tests/scripts/fixtures/call-common.sh tests/scripts/test_common.sh
git add scripts/lib/common.ps1 tests/scripts/fixtures/call-common.ps1
git commit -m "feat(scripts): add the shared script library" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 3: `vault` help, usage and `init`

**Files:**

- Create: `vault.sh`, `vault.ps1`, `tests/scripts/test_vault_cli.sh`

**Interfaces:**

- Consumes: `common.{sh,ps1}` (Task 2).
- Produces: the `vault` command parser used by Task 4 (`vault <command> [args]`; PowerShell: `[CmdletBinding(PositionalBinding = $false)]` with `[Parameter(ValueFromRemainingArguments)] [string[]]$Rest`, `[switch]$Force`, `[switch]$NewPassword`, so `--help` and `-h` arrive in `$Rest`, as checked while planning).

Parsing: first word is the command (`init`, `unpack`, `pack`, `check`, `help`; `-h`, `--help` and none mean help). `init` takes at most one environment and `--force`. `unpack` accepts only `--force`, `pack` `--new-password` and `--force`, `check` nothing. Anything else is a usage error (exit 2) naming the problem: `unknown command 'x'`, `unknown option '--new-password' for unpack`, `unexpected argument 'extra'`.

Help (Bash text; the PowerShell help is the same with `./vault.ps1`, `-Force` and `-NewPassword`):

```text
vault: the encrypted secrets archive !ref/vault.7z and the folders !ref/vault/<env>/ extracted from it.

USAGE
  ./vault.sh <command> [options]

COMMANDS
  init [env] [--force]    Write every missing vault file and key; all environments when env is left out.
  unpack [--force]        Extract !ref/vault.7z into !ref/vault/.
  pack [--new-password] [--force]
                          Pack !ref/vault/ into !ref/vault.7z.
  check                   Compare !ref/vault.7z with !ref/vault/ by SHA-256.
  help                    Show this help.

OPTIONS
  --force                 init: write an environment that the archive holds but that is not unpacked.
                          unpack: replace extracted files that differ from the archive or exist only on disk.
                          pack: drop files that are in the archive but no longer on disk.
  --new-password          pack: change the archive password (asked twice).

EXAMPLES
  ./vault.sh init development
  ./vault.sh unpack
  ./vault.sh pack
  ./vault.sh check

EXIT CODES
  0  success
  1  refused, wrong password or failure
  2  usage error
  3  check found a difference between the archive and the extracted files

MORE
  docs/scripts.md
```

`init [env]` writes, per environment in the order `development`, `qa`, `production`, the files `postgres.env`, `axon.env` and (development only) `zitadel.env`, with keys in this order:

| File           | Key                                        | Value                       |
| -------------- | ------------------------------------------ | --------------------------- |
| `postgres.env` | `POSTGRES_USER`                            | `postgres`                  |
|                | `POSTGRES_PASSWORD`                        | 43 base62                   |
| `axon.env`     | `AXON__DATABASE__USERNAME`                 | copy of `POSTGRES_USER`     |
|                | `AXON__DATABASE__PASSWORD`                 | copy of `POSTGRES_PASSWORD` |
|                | `AXON__CRYPTO__KEYS`                       | `v1:` + base64 of 32 bytes  |
|                | `AXON__AUTH__API_KEY`                      | `axk_` + 43 base62          |
| `zitadel.env`  | `ZITADEL_MASTERKEY`                        | 32 base62                   |
|                | `ZITADEL_DATABASE_POSTGRES_USER_USERNAME`  | `zitadel`                   |
|                | `ZITADEL_DATABASE_POSTGRES_USER_PASSWORD`  | 43 base62                   |
|                | `ZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME` | copy of `POSTGRES_USER`     |
|                | `ZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD` | copy of `POSTGRES_PASSWORD` |

Copies are read from `postgres.env` after it is complete, so an existing custom value is what gets copied. A key that is present with a non-empty value is never changed; a key that is missing or present with an empty value is filled. A file that gains a key is rewritten in full: same lines and order, LF endings, no BOM, final newline, the filled empty keys in place and the missing keys appended in table order. It is written to a temporary file in the same folder and then moved over the old one, so an interrupted `init` never leaves half a file. A complete file is never rewritten. Output, one line per change, never a value: `created development/postgres.env`, `updated development/axon.env: AXON__AUTH__API_KEY`, and `development: complete` for an environment that needed nothing.

Guard: when `!ref/vault.7z` exists and the folder `!ref/vault/<env>/` of an environment in scope does not, `init` refuses before writing anything: `error: !ref/vault.7z exists but !ref/vault/<env>/ does not: run vault unpack first, or pass --force to create new values` (PowerShell `-Force`), exit 1. Without this, a fresh clone's `init` followed by `pack` would replace every shared secret with new random values. The guard needs no password and no 7-Zip: it looks only at the archive's existence and the folders.

- [x] **Step 1: Write `test_vault_cli.sh`**

These cases need no 7-Zip. `vault_files <SB> <env>` is a test helper that reads values with `axon_vault_get` from the sandbox's `common.sh`.

```bash
help_everywhere()      # for a in help -h --help '': twin vault $a -> RC 0; OUT has USAGE, COMMANDS, OPTIONS,
                       # EXAMPLES, EXIT CODES, MORE as lines in that order; PS_OUT with ./vault.ps1 -> ./vault.sh,
                       # -Force -> --force, -NewPassword -> --new-password and runs of spaces squeezed equals SH_OUT likewise
usage_errors()         # bogus | init staging | init qa extra | unpack --new-password | check --force | check extra
                       # -> RC 2 and ERR contains "help' for usage"
init_all_shapes()      # twin vault init -> RC 0; 7 files (3 dev, 2 qa, 2 production), no zitadel.env in qa or production;
                       # per env: POSTGRES_USER=postgres; POSTGRES_PASSWORD ^[0-9A-Za-z]{43}$;
                       # AXON__DATABASE__USERNAME == POSTGRES_USER; AXON__DATABASE__PASSWORD == POSTGRES_PASSWORD;
                       # AXON__CRYPTO__KEYS ^v1:[A-Za-z0-9+/]{43}=$ and decodes to 32 bytes;
                       # AXON__AUTH__API_KEY ^axk_[0-9A-Za-z]{43}$; dev ZITADEL_MASTERKEY ^[0-9A-Za-z]{32}$;
                       # ZITADEL_..._USER_USERNAME=zitadel; ..._USER_PASSWORD 43 base62 and != POSTGRES_PASSWORD;
                       # ..._ADMIN_USERNAME == POSTGRES_USER; ..._ADMIN_PASSWORD == POSTGRES_PASSWORD;
                       # POSTGRES_PASSWORD differs between environments; every file: no \r, no BOM, ends in \n,
                       # keys in table order; OUT and ERR contain none of the generated values
init_is_idempotent()   # init, then twin_continue vault init -> every file byte-identical; OUT has three "complete" lines
init_fills_gaps()      # seed development/postgres.env "POSTGRES_USER=custom\nPOSTGRES_PASSWORD=keep-me\n" and
                       # development/axon.env "AXON__DATABASE__PASSWORD=other\nAXON__AUTH__API_KEY=\n";
                       # init development -> postgres.env unchanged; AXON__DATABASE__USERNAME=custom;
                       # AXON__DATABASE__PASSWORD stays "other"; API key filled in place on line 2;
                       # ZITADEL_..._ADMIN_PASSWORD=keep-me; OUT names "updated development/axon.env" and the keys
init_repairs_crlf_and_missing_newline()  # seed qa/postgres.env "POSTGRES_USER=postgres\r\nPOSTGRES_PASSWORD=abc\r\n"
                       # and qa/axon.env "AXON__DATABASE__USERNAME=postgres\r\nAXON__DATABASE__PASSWORD=abc" (no final
                       # newline); init qa -> postgres.env byte-identical (complete, so not rewritten);
                       # axon.env: no \r, ends in \n, 4 lines, USERNAME "postgres", PASSWORD "abc", the two new keys
                       # on lines 3 and 4
init_strips_bom()      # seed development/postgres.env $'\xEF\xBB\xBFPOSTGRES_USER=custom\n'; init development ->
                       # postgres.env has no BOM, exactly one POSTGRES_USER line (value "custom"), then POSTGRES_PASSWORD
init_one_env()         # init qa -> only !ref/vault/qa/ exists
init_refuses_before_unpack()  # seed an empty file !ref/vault.7z and nothing else; init -> RC 1, ERR "run vault unpack first",
                       # no !ref/vault/ folder; init qa -> RC 1 likewise
init_force_without_unpack()   # same seed; init qa --force -> RC 0, qa files written; seed also !ref/vault/development/
                       # postgres.env and init development (no --force) -> RC 0 (the folder exists, so no guard)
init_permissions()     # not on MINGW/MSYS/CYGWIN (uname): in both halves' sandboxes every vault file is mode 600 and
                       # every !ref/vault/<env>/ folder 700 (stat), so the PowerShell half on Linux and macOS is covered
```

- [x] **Step 2: Run it to see it fail**

Run: `bash tests/scripts/run.sh vault_cli`
Expected: FAIL (`vault.sh` missing).

- [x] **Step 3: Write `vault.sh` and `vault.ps1`: parser, help and `init`**

`unpack`, `pack` and `check` parse their options and, until Task 4, exit 1 with `error: not implemented yet` (Task 4 replaces this).

- [x] **Step 4: Run the tests**

Run: `bash tests/scripts/run.sh`
Expected: all PASS.

- [x] **Step 5: Commit**

```bash
git add --chmod=+x vault.sh tests/scripts/test_vault_cli.sh
git add vault.ps1
git commit -m "feat(scripts): add vault init" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 4: `vault pack`, `check` and `unpack`

**Files:**

- Modify: `vault.sh`, `vault.ps1`
- Create: `tests/scripts/test_vault_archive.sh`

**Interfaces:**

- Consumes: `axon_find_7z`, `axon_read_password`, `axon_sha256` and their PowerShell twins (Task 2); the parser (Task 3).

7-Zip calls, exactly (paths relative, forward slashes, so both halves log the same arguments and no path crosses MSYS conversion; stdout and stderr of 7-Zip discarded, the script prints its own message):

| Step                                                                                                                                                       | Working directory | Command                                                                                  | Standard input     |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------- | ---------------------------------------------------------------------------------------- | ------------------ |
| Extract the current archive (`check`, `unpack`, and `pack` when an archive exists; for `pack` this is also the password check, so no separate `7z t` runs) | `$AXON_ROOT`      | `7z x -y -o!tmp/vault-work/archive !ref/vault.7z`                                        | password + newline |
| Pack                                                                                                                                                       | `$AXON_VAULT_DIR` | `7z a -t7z -mhe=on -p ../../!tmp/vault-work/vault.7z <env folders that exist, in order>` | password + newline |
| Test the new archive                                                                                                                                       | `$AXON_ROOT`      | `7z t !tmp/vault-work/vault.7z`                                                          | password + newline |

(`7z` stands for the path `axon_find_7z` returned.) Bash pipes with `printf '%s\n' "$password" |` and reads 7-Zip's status from `${PIPESTATUS[1]}`; PowerShell pipes to `& $sevenZip …` inside `Push-Location -LiteralPath`/`Pop-Location` (see the password rule in Global Constraints for the line ending). Any nonzero 7-Zip exit on `t` or `x` of `!ref/vault.7z` is `error: wrong password or damaged archive: !ref/vault.7z`, exit 1.

Every archive command first removes `!tmp/vault-work/` (creating `!tmp/` if missing), creates it again with mode `700` on Linux and macOS, and removes it on every exit (Bash `trap cleanup EXIT INT TERM HUP`, PowerShell `try`/`finally`).

Comparison (used by `check`, `unpack` and `pack`): the files under `development/`, `qa/` and `production/` on each side, dotfiles included (PowerShell `Get-ChildItem -LiteralPath … -Recurse -File -Force`), as relative paths with `/`; by SHA-256. One line per file, `differs: <path>`, `only in archive: <path>` or `only on disk: <path>`, and the lines are sorted by `<path>` alone with a byte-order (ordinal) sort (Bash `LC_ALL=C sort` on a `<path><TAB><line>` key, then the key dropped; PowerShell `Sort-Object` with `[StringComparer]::Ordinal`), not by the whole line.

- **`pack [--new-password] [--force]`**: refuse (exit 1, `nothing to pack: run vault init`) when no environment folder exists. With an archive and no `--new-password`: read `Vault password` once, extract the current archive with it (the password check), compare, pack, test the new archive, move it over `!ref/vault.7z`. With `--new-password` and an archive: read `Current vault password`, extract and compare with it, then `New vault password` and `Repeat new vault password`. Without an archive (flag or not): `New vault password` and `Repeat new vault password`, no comparison. The comparison guard: lines `only in archive:` without `--force` are printed, then `error: refusing to drop files that are only in the archive; run vault unpack first or pass --force` (PowerShell `-Force`), exit 1, archive untouched; `differs:` and `only on disk:` lines are the changes being packed and are printed as information. Different repeats: `error: the passwords differ`, exit 1. Any prompt that `axon_read_password` rejects: its message, exit 1. On success: `packed <n> files into !ref/vault.7z`.
- **`check`**: no archive: `error: no archive at !ref/vault.7z`, exit 1. Read `Vault password`, extract, compare. No difference: `the vault matches !ref/vault.7z`, exit 0; else the lines, exit 3.
- **`unpack [--force]`**: no archive: exit 1 as above. Read the password, extract, compare, print every comparison line. Lines `differs:` or `only on disk:` without `--force`: then `error: refusing to overwrite; pack these changes first or pass --force` (PowerShell `-Force`), exit 1, disk untouched. Otherwise replace each of the three environment folders with the extracted one (removing it when the archive has none), so the disk matches the archive exactly; other content of `!ref/vault/` is left alone. On Linux and macOS the replaced folders get mode `700` and their files `600`. `unpacked <n> files into !ref/vault/`.

- [x] **Step 1: Write `test_vault_archive.sh`**

Setup at the top of the file: `REAL_7Z=$(axon_find_7z)` with `AXON_7Z` and the fakes off `PATH`; when none is found, `t_skip "7-Zip not found"` unless `CI` is set, in which case the file fails. Then `export AXON_FAKE_REAL_7Z="$REAL_7Z"`, so the `7z` fake (first on `PATH`, picked by `axon_find_7z` before `7zz`) logs every call and runs the real 7-Zip. `PW=Vault-Test-Pass-7731`, `PW2=Vault-Test-Next-1189`, `PW3=' Spaced pass 42 '` (leading, inner and trailing spaces). Helper `z7 <sandbox> <password> <args>` runs the real 7-Zip in a sandbox from Bash, with `printf '%s\n' "$password"` on stdin, the reference way of feeding a password. Every `z7` assertion runs per half through `each_half` (on `$SB`), so an archive the PowerShell half wrote must open with the password as Bash pipes it; this is what proves the halves agree on the key (Review Focus).

```bash
pack_first_archive()          # twin vault init; printf -v TWIN_STDIN '%s\n' "$PW" "$PW"; twin_continue vault pack -> RC 0;
                              # each half: archive exists; z7 with "" -> `l` fails and output lacks "postgres.env";
                              # z7 with $PW `l -slt` lists development/postgres.env, qa/axon.env, production/axon.env;
                              # no line of SH_LOG/PS_LOG, OUT or ERR contains $PW; only !tmp/.gitkeep left in !tmp/
pack_password_with_spaces()   # as pack_first_archive with $PW3 -> RC 0; each half: z7 with $PW3 `t` succeeds,
                              # z7 with "Spaced pass 42" (trimmed) `t` fails
pack_first_mismatch()         # stdin $PW, other -> RC 1, ERR "passwords differ", no archive
pack_without_input_fails()    # TWIN_STDIN empty -> RC 1, ERR "no password given", no archive, returns (no hang; twin's timeout)
pack_refuses_non_ascii()      # stdin $'p\xC3\xA4ss\n' twice -> RC 1, ERR "printable ASCII", no archive
pack_nothing()                # no init, stdin $PW, $PW -> RC 1, ERR "nothing to pack"
pack_only_development()       # init development; pack -> RC 0 (an empty-array bug under set -u shows here)
pack_wrong_password_keeps_archive()  # after init and a first pack: edit a value; stdin "wrong" -> RC 1; archive sha256 unchanged
repack_then_check()           # edit a value; stdin $PW pack -> RC 0, OUT "differs: development/axon.env";
                              # stdin $PW check -> RC 0, OUT "the vault matches"
pack_refuses_files_only_in_archive()  # after a first pack: rm qa/postgres.env and rm -rf production; stdin $PW pack -> RC 1,
                              # OUT names "only in archive: production/axon.env", "only in archive: qa/postgres.env",
                              # ERR "run vault unpack first"; archive sha256 unchanged
pack_force_drops_them()       # same, pack --force -> RC 0; check -> RC 0; z7 $PW `l -slt` lacks qa/postgres.env
init_then_pack_after_clone()  # after a first pack: rm -rf !ref/vault (a fresh clone); init -> RC 1 (guard of Task 3);
                              # init development --force then pack -> RC 1 (qa and production only in archive)
new_password()                # stdin $PW, $PW2, $PW2 pack --new-password -> RC 0; each half: z7 $PW t fails; z7 $PW2 t succeeds
new_password_mismatch()       # stdin $PW, $PW2, other -> RC 1; archive sha256 unchanged
check_reports_differences()   # after pack: change development/axon.env, delete qa/postgres.env, add production/extra.env
                              # -> RC 3, OUT exactly (sorted by path, not by line)
                              # "differs: development/axon.env\nonly on disk: production/extra.env\nonly in archive: qa/postgres.env"
check_sees_dotfiles()         # add development/.note -> RC 3, OUT "only on disk: development/.note" in both halves
check_wrong_password()        # stdin "wrong" -> RC 1; and with no archive -> RC 1, ERR "no archive"
unpack_into_empty()           # after pack: rm -rf !ref/vault; unpack -> RC 0; check -> RC 0
unpack_refuses_local_changes()# change one file, add one file -> unpack RC 1, both named, disk sha256s unchanged
unpack_force()                # same, plus a file !ref/vault/notes.txt outside the environments; unpack --force -> RC 0;
                              # the added environment file is gone; notes.txt unchanged; check -> RC 0
unpack_permissions()          # not on MINGW/MSYS/CYGWIN: after unpack_into_empty, in both halves every file 600, folder 700
stale_scratch_is_removed()    # seed !tmp/vault-work/stale.env; check with a wrong password -> RC 1 and !tmp/vault-work absent
```

The sketches write stdin as a list of lines; the tests build `TWIN_STDIN` with `printf -v TWIN_STDIN '%s\n' …` (Bash 3.1 and later; `$(printf …)` would drop the last newline) or `$'…'`, one password per line. Each scenario builds its state with `twin` + `twin_continue`, so both halves run every step from the same seed.

- [x] **Step 2: Run it to see it fail**

Run: `bash tests/scripts/run.sh vault_archive`
Expected: FAIL (`not implemented yet`).

- [x] **Step 3: Implement `pack`, `check` and `unpack` in both halves**

- [x] **Step 4: Run the tests**

Run: `bash tests/scripts/run.sh`
Expected: every file PASS (none SKIP on this machine: 7-Zip is found in `C:\Program Files\7-Zip`), `0 failed`.

- [x] **Step 5: Commit**

```bash
git add --chmod=+x tests/scripts/test_vault_archive.sh
git add vault.sh vault.ps1
git commit -m "feat(scripts): add vault pack, check and unpack" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 5: Contract, agent guide and the human checks

**Files:**

- Modify: `docs/contracts/03. Infrastructure and tooling.md`, `AGENTS.md`
- Create: `docs/plans/2026-12-20-i2-script-library-and-vault-verification.md`, `docs/plans/2026-12-20-i2-script-library-and-vault-verification-deferred.md`

- [x] **Step 1: Align contract 03 with the decisions of this plan**

1. `vault` table, `unpack` row: after `unless \`--force\``, add `, which makes the extracted folders match the archive exactly (a file only on disk is removed)`.
2. `vault` table, `pack` row: replace `(\`7z t\`)`with`(by extracting it, which also yields the comparison below)`; after `never as an argument.`, add `Passwords are printable ASCII, because Bash and PowerShell would otherwise hand 7-Zip different bytes for the same text. Like \`check\`, it compares the archive with the disk first and refuses to drop a file that is only in the archive unless \`--force\`, so packing before unpacking cannot lose an environment. Work files live in \`!tmp/vault-work/\`, removed on every exit; on Linux and macOS vault files are mode 600 and their folders 700.`Change the command cell to`pack [--new-password] [--force]`.
3. `vault` table, `init` row: change the command cell to `init [env] [--force]`; replace `Never overwrites an existing value.` with `Never overwrites a non-empty value; a key present with an empty value is filled. Refuses an environment whose folder is missing while \`!ref/vault.7z\` exists, unless \`--force\`, because new values packed over the archive would replace the shared secrets: unpack first.`
4. If the cross-half `z7` checks of Task 4 showed that Windows `7z.exe` keeps a `\r` from PowerShell's pipe, add that finding and the chosen way of writing the password to the 7-Zip bullet of [Risks](../contracts/03.%20Infrastructure%20and%20tooling.md#risks-and-checks-at-phase-start) (item 6 below).
5. [Shared library and tests](../contracts/03.%20Infrastructure%20and%20tooling.md#shared-library-and-tests), first bullet: after `the \`docker\` command (\`AXON_DOCKER\` overrides it)`, add `, and finding 7-Zip (\`AXON_7Z\`, then \`7z\` and \`7zz\` on \`PATH\`, then the default Windows install folder)`.
6. [Risks](../contracts/03.%20Infrastructure%20and%20tooling.md#risks-and-checks-at-phase-start), the 7-Zip standard-input bullet: append `Checked at I2 with Windows \`7z.exe\` 26.02 and Linux \`7z\` 25.01 and 26.02: they read the password from a pipe when \`-p\` is left out of \`t\`, \`x\` and \`l\` (a bare \`-p\` there means an empty password) and when \`a\` gets a bare \`-p\`; \`7zz\` waits for a macOS check.`

- [x] **Step 2: Update `AGENTS.md`**

1. Under **Commands**, after the `backend/` block: `Script tests run from the repository root, in Git Bash on Windows:` and a `bash` block with `bash tests/scripts/run.sh` and `bash tests/scripts/run.sh vault`.
2. **Operator scripts**: add one sentence: `vault` (`./vault.sh` or `./vault.ps1`) is the first: `init`, `unpack`, `pack`, `check`; the scripts share `scripts/lib/common.{sh,ps1}`, and their tests run each half against the fakes in `tests/scripts/fakes/`.

- [x] **Step 3: Write the two verification files**

`-verification.md`, one entry, **Create the first vault archive**: the item (choose the password and store it in the password manager; `./vault.sh init`; `./vault.sh pack`; `./vault.sh check` prints `the vault matches`; commit `!ref/vault.7z` alone), why an agent cannot (the password is a person's secret, shared out of band), trigger: I2 exit.

`-verification-deferred.md`, one entry, **Run the script tests on macOS**: the item (`bash tests/scripts/run.sh` with stock `/bin/bash` 3.2 and Homebrew's `sevenzip` (`7zz`) only, `7z` not installed, all PASS), why an agent cannot (no macOS machine here; downloading the `7zz` binary into a container was refused), trigger: a macOS machine is available, at the latest the I8 README walk-through.

- [x] **Step 4: Verify links and spelling**

Run: `grep -n -i 'colour\|behaviour\|licence\|organis' AGENTS.md docs/plans/2026-12-20-i2-*; grep -c '7zz' "docs/contracts/03. Infrastructure and tooling.md"`
Expected: no match from the first; at least `2` from the second.

- [x] **Step 5: Commit**

```bash
git add "docs/contracts/03. Infrastructure and tooling.md" AGENTS.md \
  docs/plans/2026-12-20-i2-script-library-and-vault-verification.md \
  docs/plans/2026-12-20-i2-script-library-and-vault-verification-deferred.md
git commit -m "docs: record the vault script in the contract and the agent guide" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 6: Exit gate

**Files:**

- Modify: `docs/plans/2026-12-20-i2-script-library-and-vault.md` (tick the steps, add the result under this task)

No Rust changes in I2, so no `cargo` run.

- [x] **Step 1: Run the suite in a fresh clone, with both halves**

```bash
clone="$(mktemp -d)/i2-clone"; git clone -q . "$clone"
(cd "$clone" && bash tests/scripts/run.sh)
git -C "$clone" status --short --untracked-files=all
```

Expected: every file PASS, `0 skipped, 0 failed`, no `pwsh not found` note; `git status` prints nothing (no test leaves a file in the clone).

- [x] **Step 2: Check the modes**

Run: `git ls-files -s -- '*.sh' 'tests/scripts/fakes/*' | grep -v '\.ps1$' | grep -v '^100755'`
Expected: no output. And `git ls-files -s -- '*.sh' 'tests/scripts/fakes/*' | grep -v '\.ps1$' | wc -l` is `20` (`vault.sh`, `common.sh`, `run.sh`, `lib.sh`, 5 test files, 3 fixtures, `_core.sh`, 7 fakes; adjust the count only if a task added or dropped a file, and say so in the result).

- [x] **Step 3: Run the Bash halves under Bash 3.2 and on Linux**

```bash
MSYS_NO_PATHCONV=1 docker run --rm -v "$(cygpath -w "$clone"):/repo" -w /repo bash:3.2 \
  sh -c 'apk add -q 7zip && cp -r /repo /work && cd /work && bash --version | head -1 && bash tests/scripts/run.sh'
```

The copy matters: `chmod` has no effect on a bind mount of a Windows folder, so `init_permissions` and `unpack_permissions` would fail on `/repo` itself.

Expected: `version 3.2.57`, every file PASS, the `pwsh not found` note (no pwsh in that image). If this machine cannot pull the image or install the package, say so in the result and rely on `test_bash32.sh`; do not skip silently.

- [x] **Step 4: Remove the clone, record the result, commit**

Under this task add a `**Result:**` line naming the commit the gate ran on and what each step printed.

```bash
git add docs/plans/2026-12-20-i2-script-library-and-vault.md
git commit -m "docs: record the I2 exit gate" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

The human entry of `-verification.md` (the first archive) completes the contract's I2 exit; remind the user of it in the final report. Any issue found that cannot be fixed within I2 goes to `docs/plans/2026-12-20-i2-script-library-and-vault-deferred.md` with a trigger.

**Result:** Exit gate rerun after the final review fixes on commit `657f544` in a fresh clone: Step 1 printed every file PASS (`5 passed, 0 skipped, 0 failed`, no `pwsh not found` note) and `git status --short --untracked-files=all` printed nothing; Step 2 printed no non-`100755` entries and a count of `20`; Step 3 in `bash:3.2` printed `GNU bash, version 3.2.57(1)-release (x86_64-pc-linux-musl)`, the `pwsh not found` note and every file PASS (`5 passed, 0 skipped, 0 failed`). The first gate on `36be1ce` passed the same checks; `36be1ce` fixes the base62 alphabet test for BusyBox grep's interval limit, and `657f544` adds the review regression cases and fixes. Re-verified on commit `9c44bfa`: `bash tests/scripts/run.sh` (`5 passed, 0 skipped, 0 failed`, both halves), `git ls-files` modes (`20` entries, `0` non-`100755`), and `bash:3.2` (`GNU bash, version 3.2.57(1)-release (x86_64-pc-linux-musl)`, `5 passed, 0 skipped, 0 failed`, including nested-directory Unix modes).
