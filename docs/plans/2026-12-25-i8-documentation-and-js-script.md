# I8: Documentation and the `js` Script Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add the last operator script, `js`, and finish the operator documentation, so a fresh clone gets to a running development stack from `README.md` alone. This closes contract 03.

**Architecture:** `js.{sh,ps1}` is a thin twin over `pnpm`, run inside `web/`. Two guards keep the documents true: a test in `axon-config` compares `docs/configuration.md` with the real settings tree, and `tests/scripts/test_docs.sh` compares `docs/scripts.md` with each script's own help and checks that every relative link resolves.

**Tech Stack:** Bash 3.2, PowerShell 7, pnpm 12, Rust 1.100.1, Markdown.

**Spec:** [Contract 03 I8](../contracts/03.%20Infrastructure%20and%20tooling.md#i8-documentation-and-the-js-script), with its [Operator scripts](../contracts/03.%20Infrastructure%20and%20tooling.md#operator-scripts) and [Repository files](../contracts/03.%20Infrastructure%20and%20tooling.md#repository-files) sections. Read also [02 Environments and configuration](../contracts/02.%20Foundation.md#environments-and-configuration).

## Carried-over work

Every `docs/plans/*-deferred.md` and `*-verification*.md` was scanned on 2026-12-25.

- **Pulled in:** both entries of `i4-deferred`: the p11-kit and Firefox notes (Task 3), and the README's seed credentials and hosts entry, which `README.md` already carries (Task 5 checks and closes it). Task 5 renames the file to `-deferred-done.md`.
- **Not I8:** `f2-deferred` (mobile half) waits for 04 C5, `f8-deferred` for contract 05.
- **Waiting for the user, trigger met:** all of `i4-verification`, `f6-verification` ("The API and the worker against the dev stack") and `f7-verification`. Agents do not do these.
- **`i4-verification-deferred`:** "Linux first run" and the Linux half of "Linux and macOS trust" wait for the first Linux developer machine. The macOS half names I8 as its trigger, but the user has no Mac and gave no date (2026-12-24), so Task 5 changes that trigger to "a macOS machine is available".
- **After this phase:** 02 F9 (teams without an active owner) has not landed and must land before 04 C1.

## Checked before planning

Tried on 2026-12-25 at `5b01b10`, on Windows:

- pnpm 12.29.0 follows `packageManager` in `web/package.json`: with `pnpm@12.28.0` pinned there, it runs 12.28.0.
- `pnpm self-update` inside a project changes that project's `packageManager` pin. `pnpm update` moves the ranges in `package.json`.
- `pnpm run <script>` exits with the script's own code (3 for a script that exits 3), so a code of 2 from a tool would look like a usage error. `pnpm outdated` exits 1 when something is outdated.
- `pnpm clean` runs a `clean` script when `package.json` has one, otherwise it only empties `node_modules`. `js clean` therefore deletes a fixed list itself.
- `rm -rf` (Git Bash) and `Remove-Item -Recurse -Force` (PowerShell 7.7) remove a junction without touching its target, both for a junction inside `web/node_modules` and for one that is `web/dist` itself.
- `web/` is an empty, untracked folder. A fresh clone does not have it.
- `./doctor.sh check` here, run again at `c606dea`, exits 0 with no `FAIL` row: the hosts entry and the trusted CA are in place. Only `web-packages` is `SKIP`.
- `lycheeverse/lychee` 0.24.2 with `--offline --include-fragments` finds no broken link or anchor in the current documents.
- Keycloak 26.8.4 documentation: **Valid Redirect URIs** match exactly, with a wildcard only at the end; `http://127.0.0.1` allows any port; the device flow toggle is **OAuth 2.0 Device Authorization Grant**; **PKCE method** can require `S256`; the audience comes from an Audience mapper; **Revoke Refresh Token** in the realm settings turns on rotation; `offline_access` is an optional client scope by default. It does not say whether `http://127.0.0.1` with a path also allows any port.

## Global Constraints

- US English everywhere. Conventional Commits. Work and commit directly on local `stage`; create no work branch. Never merge to `main`. Do not push or open a pull request without the user's word.
- `*.sh` files are LF, mode `100755` (`git update-index --chmod=+x`), and Bash 3.2 only. A change to a `.sh` operator script is matched in its `.ps1` half: same commands, exit codes and help, apart from flag spellings.
- Help sections, in order: `USAGE`, `COMMANDS`, `OPTIONS`, `EXAMPLES`, `EXIT CODES`, `MORE`. Every description in `COMMANDS` and `OPTIONS` starts in column 27.
- Exit codes: `0` success, `1` refusal or failure, `2` usage error.
- `README.md` describes the product. It never tracks progress: no status, no "planned", no "arrives with contract NN".
- Documents state facts from the code, compose files and scripts, never from memory. Name keys, never real secret values. The development seed credentials already in `README.md` are the only exception.
- The user builds and deploys no qa or production for now. No step here does either; the commands in `docs/deployment.md` are checked against the files they use, and Task 5 records that nobody has run them.
- Never stop, restart or remove the running `axon-*` containers or their volumes. Their names are shared by every checkout, so never run `compose up`, `down` or `restart` from a second clone.
- Run only the tests each task names, several files at once with `AXON_TEST_JOBS=8`.

## Review Focus

1. A tool behind `js check` that exits 2 or more: `js` must exit 1, because 2 means a usage error. (Task 1)
2. An early gate step that fails: `js check` must stop there, never run the rest and end green. (Task 1)
3. `js` called from another folder that has its own `package.json`: it must act on this repository's `web/`. (Task 1)
4. `js clean` with source files beside the build output: only the five generated folders go. (Task 1)
5. A setting, command or flag added or renamed later: the document must turn a test red, in both directions for settings. (Tasks 2 and 3)

## File Structure

| File                                  | Responsibility                                                     |
| ------------------------------------- | ------------------------------------------------------------------ |
| `js.sh`, `js.ps1`                     | The web client's packages and gate                                 |
| `tests/scripts/test_js.sh`            | Tests of both halves                                               |
| `tests/scripts/fixtures/print-cwd.sh` | A `pnpm` stand-in that prints the folder it runs in                |
| `docs/configuration.md`               | Every setting and variable, the layers and the rules               |
| `backend/crates/config/tests/load.rs` | Gains the test that guards `docs/configuration.md`                 |
| `docs/scripts.md`                     | Every script, the first-run order, trust-store notes               |
| `.claude/skills/scripts/SKILL.md`     | Teaches agents the scripts and the compose layout                  |
| `tests/scripts/test_docs.sh`          | Guards `docs/scripts.md` and all relative links                    |
| `docs/deployment.md`                  | qa and production, identity provider, database, upgrades, rotation |
| `docs/security.md`                    | Gains the vault, the backups and the development CA                |

---

### Task 1: The `js` script

**Files:**

- Create: `js.sh`, `js.ps1`, `tests/scripts/test_js.sh`, `tests/scripts/fixtures/print-cwd.sh`
- Modify: `doctor.sh:189,1198`, `doctor.ps1:182,1255`, `tests/scripts/test_doctor_stack.sh:707`, `docs/contracts/03. Infrastructure and tooling.md`, `docs/contracts/04. Client shells.md`

**Interfaces:**

- Consumes: `axon_err`, `axon_usage_error`, `AXON_ROOT`; `Write-AxonError`, `Exit-AxonUsage`, `$AxonRoot`.
- Produces: the commands below, which Tasks 3 and 5 document, and the `package.json` script names `typecheck`, `lint`, `format:check`, `test` and `build`, which 04 C2 must provide.

| Command       | Runs in `web/`                                                                                                     |
| ------------- | ------------------------------------------------------------------------------------------------------------------ |
| `install`     | `pnpm install`                                                                                                     |
| `update`      | `pnpm update`                                                                                                      |
| `self-update` | `pnpm self-update`                                                                                                 |
| `build`       | `pnpm run build`                                                                                                   |
| `check`       | `pnpm run` with `typecheck`, `lint`, `format:check`, `test`, `build`, in this order, stopping at the first failure |
| `clean`       | No pnpm: removes `web/node_modules`, `web/dist`, `web/coverage`, `web/test-results`, `web/playwright-report`       |
| `list`        | `pnpm list`                                                                                                        |
| `audit`       | `pnpm audit --audit-level high`, the level CI uses                                                                 |
| `outdated`    | `pnpm outdated`                                                                                                    |

- [ ] **Step 1: Write `tests/scripts/test_js.sh`**, with the `twin` runner and the existing `pnpm` fake, modeled on `test_compose.sh`. `seed_web` creates `$SEED/web/package.json`. `print-cwd.sh` prints `cwd=<basename of $PWD>`; use it through `AXON_FAKE_REAL_PNPM`.

| Case                                   | Setup                                                                   | Expected in both halves                                                                    |
| -------------------------------------- | ----------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ |
| `help_everywhere`                      | `help`, `-h`, `--help`, no argument                                     | exit 0, the six sections in order, one description column, same text in both halves        |
| `usage_errors`                         | `bogus`; `install extra`; `check --force`; `--force`                    | exit 2, `Run './js.sh help' for usage.` (`./js.ps1`), no tool call                         |
| `commands_call_pnpm`                   | each command of the table except `check` and `clean`                    | exit 0; the log is exactly the call in the table                                           |
| `check_runs_the_gate_in_order`         | all succeed                                                             | exit 0; five `pnpm run` calls in the table's order                                         |
| `check_stops_at_the_first_failure`     | `pnpm.run.2.exit` = 1                                                   | exit 1; the log ends with `pnpm run lint`                                                  |
| `tool_codes_become_1`                  | `pnpm.run.exit` = 2, `build`                                            | exit 1                                                                                     |
| `runs_in_web`                          | `print-cwd.sh`; `install` from the harness's own folder                 | stdout holds `cwd=web`                                                                     |
| `clean_removes_only_generated_folders` | the five folders with files, plus `web/src/keep`, `web/pnpm-lock.yaml`  | exit 0; the five are gone, the rest stays, `pnpm` not called                               |
| `clean_twice_is_fine`                  | `clean`, then `twin_continue js clean`                                  | exit 0 both times                                                                          |
| `no_web_client`                        | no `web/package.json`; every command                                    | exit 1, `error: web/package.json not found; this checkout has no web client`, no tool call |
| `missing_pnpm`                         | `PATH` from `twin_sysbin` without `pnpm` (as `test_common.sh:633` does) | exit 1, stderr starts `error: pnpm not found: install it`                                  |

- [ ] **Step 2: Run it.** `bash tests/scripts/run.sh test_js.sh`. Expected: `FAIL test_js.sh`, since `js.sh` does not exist.

- [ ] **Step 3: Write both halves**

Structure and naming follow `compose.{sh,ps1}` (`js_*` functions; `Verb-Js*` functions). Decisions:

- Order of checks: usage, then `web/package.json`, then `pnpm`. `clean` needs no `pnpm`.
- Run `pnpm` with `web/` as the working directory, not with `--dir`, so version managers that read the current folder also see the pin. In PowerShell restore the location in `finally`.
- Find `pnpm` with `command -v pnpm`, and in PowerShell the way `Find-AxonDocker` finds Docker (`Application` or `ExternalScript`). The missing-tool message ends with `(winget install pnpm.pnpm, brew install pnpm, npm install -g pnpm)`; Node ships no Corepack since v25.
- Any nonzero code from `pnpm` becomes `1`. The help says for `outdated` and `audit` that `1` also means something was found.
- No command takes an option or a second argument. The `OPTIONS` section holds the line `none`.
- `clean` prints `removed web/<name>` for each folder it removes.

- [ ] **Step 4: Point `doctor` at `js`.** The `web-packages` fix becomes `./js.sh install` in `doctor.sh` and `./js.ps1 install` in `doctor.ps1`. The Linux install hint for `pnpm` (`doctor.sh:189`, `doctor.ps1:182`) becomes `npm install -g pnpm`, because Node ships no Corepack since v25. In `test_doctor_stack.sh:707` the pattern becomes `fix: \./js\.(sh|ps1) install`.

- [ ] **Step 5: Run the tests**

```bash
git update-index --add --chmod=+x js.sh tests/scripts/test_js.sh tests/scripts/fixtures/print-cwd.sh
bash tests/scripts/run.sh test_js.sh
bash tests/scripts/run.sh test_doctor_stack.sh
bash tests/scripts/run.sh test_bash32.sh
```

Run the three at the same time. Expected: `1 passed, 0 skipped, 0 failed` from each.

- [ ] **Step 6: Update the contracts.** 03: a `### js details` section after `db` details with the command table, the exit-code rule, the five folders and the five `package.json` script names. 04, Toolchain and stack: `web/package.json` defines those five scripts, and `test` runs once and never watches (`vitest run`).

- [ ] **Step 7: Commit** `feat(scripts): add the js script for the web packages`

### Task 2: `docs/configuration.md`

**Files:**

- Create: `docs/configuration.md`
- Test: `backend/crates/config/tests/load.rs`

**Interfaces:**

- Consumes: `base_vars`, `config_dir`, `loaded` from `tests/common`, and `Settings::redacted()`, which serializes every setting, unset ones as `null`.
- Produces: `docs/configuration.md`, linked from Tasks 3, 4 and 5. Each setting is a table row whose first cell is the key and second cell the variable, both in backticks: ``| `log.level` | `AXON__LOG__LEVEL` | `info` | … |``.

- [ ] **Step 1: Write the failing test** in `load.rs`

```rust
/// Adds the variable of every setting under `value`: a table is a level, anything else a setting.
fn variables(value: &serde_json::Value, name: &str, into: &mut BTreeSet<String>) {
    match value.as_object() {
        Some(table) => {
            for (key, value) in table {
                variables(
                    value,
                    &format!("{name}__{}", key.to_ascii_uppercase()),
                    into,
                );
            }
        }
        None => {
            into.insert(name.to_owned());
        }
    }
}

#[test]
fn configuration_md_lists_every_setting() {
    let settings = loaded(&base_vars(&config_dir())).settings;
    let mut expected = BTreeSet::new();
    variables(&settings.redacted(), "AXON", &mut expected);

    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../docs/configuration.md"
    );
    let text = fs::read_to_string(path).unwrap();
    // The key and the variable are the first two cells of a row.
    let rows: Vec<(String, String)> = text
        .lines()
        .filter_map(|line| {
            let mut cells = line
                .strip_prefix('|')?
                .split('|')
                .map(|cell| cell.trim().trim_matches('`'));
            let (key, variable) = (cells.next()?, cells.next()?);
            variable
                .starts_with("AXON__")
                .then(|| (key.to_owned(), variable.to_owned()))
        })
        .collect();
    for (key, variable) in &rows {
        let spelled = format!("AXON__{}", key.replace('.', "__").to_ascii_uppercase());
        assert_eq!(&spelled, variable, "the row of {key}");
    }
    let documented: BTreeSet<String> = rows.into_iter().map(|(_, variable)| variable).collect();
    assert_eq!(documented, expected);
}
```

Import `std::collections::BTreeSet`. Cells are trimmed because the repository's Markdown tables are padded to align.

- [ ] **Step 2: Run it.** In `backend/`: `cargo test -p axon-config --test load configuration_md`. Expected: FAIL, the file cannot be read.

- [ ] **Step 3: Write `docs/configuration.md`**, in this order:

1. **Process variables:** `AXON_ENV`, `AXON_ROLE`, `AXON_CONFIG_DIR`, `AXON_SECRETS_FILE`: values, default, and that a release build refuses to start without `AXON_ENV`.
2. **Layers:** the six of contract 02, lowest first; `local.toml` in development only.
3. **Writing values:** `__` separates levels; the seven list settings (`LIST_KEYS` in `sources.rs`) are comma-separated and an empty variable is an empty list; any other empty variable counts as unset; `__FILE` reads the value from a file, trims one trailing newline and works in the process environment only, not in the secrets file; durations are whole numbers with `ms`, `s`, `m`, `h` or `d`, such as `1h 30m`; relative paths resolve against the TOML file that sets them, and paths in variables must be absolute.
4. **Settings:** one table per top-level section, columns Setting, Variable, Default, Notes. Defaults come from `default.toml`; write "none" where it has none. Notes carry each rule of `validate.rs` that touches the setting, its allowed values from `settings.rs`, and mark the four secrets (`database.username`, `database.password`, `auth.api_key`, `crypto.keys`).
5. **Per environment:** what `development.toml`, `qa.toml` and `production.toml` change, and Swagger UI off in production.
6. **Web container:** `AXON_WEB_ENV`, `AXON_WEB_API_BASE_URL`, `AXON_WEB_IDP_ORIGIN`, from `docker/web/30-axon-web.sh`.
7. **Where to set them:** development (`local.toml`, the vault), Compose (`docker/.env` for the settings the overlays pass, the vault for secrets), without Compose (`deploy/env/<env>.env`). Invalid configuration stops the start with the key and the layer it came from; the effective configuration is logged with secrets redacted. Under Compose, `docker/.env` only fills the `${VAR}` references of the compose files, so list the `AXON__…` variables that `x-axon-server-env` in the qa and production overlays takes from it, and say that any other one (`AXON__LOG__LEVEL`, `AXON__RATE_LIMIT__…`) is silently ignored there and needs a line in the overlay.

- [ ] **Step 4: Run the test**, then `cargo fmt`, `cargo fmt --check` and `cargo clippy -p axon-config --all-targets -- -D warnings`. Expected: PASS and no output. Then prove the guard: rename one variable in the document, see the test fail and name it, and restore it.

- [ ] **Step 5: Commit** `docs: document every setting and guard the list with a test`

### Task 3: `docs/scripts.md`, the scripts skill and the documentation test

**Files:**

- Create: `docs/scripts.md`, `.claude/skills/scripts/SKILL.md`, `tests/scripts/test_docs.sh`

**Interfaces:**

- Consumes: the six scripts' `help` output; `docs/configuration.md`.
- Produces: `docs/scripts.md` with one section per script, headed ``## `<name>` ``, whose command rows start with ``| `<command>``. Every script's help already names this file under `MORE`.

- [ ] **Step 1: Write `tests/scripts/test_docs.sh`**, sourcing `lib.sh`. It only reads, so it needs no sandbox and no `twin`.

| Case                              | Asserts                                                                                                                                                                                                                                           |
| --------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `scripts_md_covers_every_command` | For `compose`, `db`, `vault`, `doctor`, `cert`, `js`: each command in the `COMMANDS` section of `bash ./<name>.sh help`, except `help`, has a row in that script's section                                                                        |
| `scripts_md_covers_every_flag`    | Each `--flag` in that help output occurs in the same section                                                                                                                                                                                      |
| `relative_links_resolve`          | In `README.md`, `AGENTS.md`, `CONTEXT.md`, `docs/*.md`, `docs/contracts/*.md` and the skill: every Markdown link target that is not `http`, `https`, `mailto` or a bare `#…` exists, relative to its file, after dropping `#…` and decoding `%20` |
| `every_script_is_covered`         | Each `*.sh` at the repository root is one of the six names and has a `.ps1` twin                                                                                                                                                                  |

Collect all misses of a case into one message, as `test_bash32.sh` does. A command line in the help starts with exactly two spaces; its first word is the command.

- [ ] **Step 2: Run it.** `bash tests/scripts/run.sh test_docs.sh`. Expected: FAIL naming `docs/scripts.md`.

- [ ] **Step 3: Write `docs/scripts.md`**

- **Conventions:** the twins and flag spellings, exit codes, running from any folder, no secret on screen or on a command line, and what asks for confirmation.
- **First run:** the README's order in one line each, linking there instead of repeating it.
- **One section per script:** purpose, command table, flags, guards, and one or two examples. `db` covers `ADMIN_DATABASE_URL`; `doctor` covers `AXON_DOCTOR_ONLY` and `AXON_DOCTOR_OFFLINE`, and every row name; `vault` covers `check`'s exit 3; `js` states its exit-code rule.
- **Tool overrides:** `AXON_DOCKER`, `AXON_7Z`, `AXON_OPENSSL`.
- **Trust stores** (under `cert`), from `i4-deferred`:
  - p11-kit distributions: `trust anchor --store` keeps the older CA after `./cert.sh setup --force`. Find it with `trust list --filter=ca-anchors`, remove it with `sudo trust anchor --remove '<its pkcs11: URI>'`, then run `./cert.sh trust`. Two entries carry the same label, so remove both.
  - Firefox: on Windows and macOS, `security.enterprise_roots.enabled` in `about:config` makes it read the system store. On Linux, add the CA to the profile: `certutil -d "sql:<profile folder>" -A -t "C,," -n "Axon Development CA" -i docker/shared/nginx/certs/axon-dev-ca.crt`; profiles are under `~/.mozilla/firefox/` where that folder exists, under `~/.config/mozilla/firefox/` for new profiles since Firefox 147, and for the snap under `~/snap/firefox/common/.mozilla/firefox/`.
- **Tests:** `bash tests/scripts/run.sh`, a name filter, `AXON_TEST_JOBS`, `AXON_TEST_SHARD`.

- [ ] **Step 4: Write the skill.** Front matter: `name: scripts`, and a `description` that triggers on running, stopping, building or inspecting the stack, the database, the vault, certificates, machine checks or web packages in this repository. Under 80 lines of body: which script owns what, the one-line form of each common command, and these rules, each with its reason: never type `docker compose -f`; one environment per host, because container names are shared; ask the user before `down --volumes`, `db drop` or `db restore`; never print vault values; use `db test` and `db prepare` instead of setting `DATABASE_URL`; use `pnpm exec vitest run <path>` in `web/` for a scoped test, because `js check` runs the whole gate. Name the compose files and the `axon-` naming, and link `docs/scripts.md` for the rest.

- [ ] **Step 5: Run the test.** `bash tests/scripts/run.sh test_docs.sh` and `bash tests/scripts/run.sh test_bash32.sh`. Expected: `1 passed, 0 skipped, 0 failed` from each. `git status --short .claude` shows the skill, so no ignore rule hides it.

- [ ] **Step 6: Commit** `docs: document the operator scripts and add the scripts skill`

### Task 4: `docs/deployment.md` and `docs/security.md`

**Files:**

- Modify: `docs/deployment.md`, `docs/security.md`

**Interfaces:**

- Consumes: `docker/docker-compose.{yml,qa.yml,production.yml}`, `docker/.env.example`, `deploy/env/*.example`, `docs/configuration.md`, `docs/scripts.md`.

- [ ] **Step 1: Complete `docs/deployment.md`.** Replace its opening paragraph, keep the three existing sections' facts, and use this order:

1. **What runs:** `axon-postgres`, `axon-api`, `axon-worker`, `axon-web`; loopback ports 8080 and 8082; no database port, no TLS, no identity provider; one environment per host.
2. **Prepare the host:** Docker with Compose, 7-Zip, the repository checkout; unpack the vault (it unpacks every environment, so link the accepted risk in `security.md`); copy `docker/.env.example` to `docker/.env`; `./doctor.sh check <env>`.
3. **qa:** `./compose.sh build qa`, `./compose.sh up qa`, then `curl http://127.0.0.1:8080/ready`. `up` never builds.
4. **Production:** pin `AXON_SERVER_IMAGE` and `AXON_WEB_IMAGE` to a clean `<git-sha>` tag or a registry digest; move images with a registry or `docker save` and `docker load`; `./compose.sh up production`. Never pin `<version>`, and never run `build production` on a deployment host, each with its reason from contract 03.
5. **Auth modes:** what `oidc` requires, what `api_key` requires, blank `AXON_WEB_IDP_ORIGIN` in `api_key` mode, and what happens to users and tokens when the mode changes (01, Authentication).
6. **First admin:** one of the two bootstrap settings, applied only while no active admin exists; `admin_email` needs `email_verified`; qa and production refuse to start in `oidc` mode with neither an admin nor a rule.
7. **Reverse proxy:** the existing text, plus a second Caddy site for the web app on `127.0.0.1:8082`.
8. **Trusted proxy address:** the existing text.
9. **Identity provider:** requirements for any provider: discovery, `https` issuer, asymmetrically signed JWT access tokens with the configured audience, public clients with PKCE `S256`, refresh tokens with rotation, `offline_access`, the device grant for the CLI, `email` and `email_verified` from the token or userinfo. Then the redirect table:

   | Client       | Redirect                                                                                          | Post-logout redirect                     |
   | ------------ | ------------------------------------------------------------------------------------------------- | ---------------------------------------- |
   | Web          | `<server.web_url>/auth/callback`; in qa also `<server.public_url>/docs/oauth2-redirect.html`      | `<server.web_url>`                       |
   | App, desktop | `http://127.0.0.1/auth/callback`, any port                                                        | `http://127.0.0.1/auth/logout`, any port |
   | App, mobile  | qa `io.github.asm2025.axon.qa:/auth/callback`; production `io.github.asm2025.axon:/auth/callback` | the same schemes with `:/auth/logout`    |
   | CLI          | none, device grant                                                                                | none                                     |
   - **Zitadel:** one project whose id is the audience; user-agent app for the web, native apps for the app and the CLI, auth method "none", access token type JWT; the device code grant on the CLI's app. `backend/xtask/src/zitadel.rs` is the working example.
   - **Keycloak:** issuer `https://<host>/realms/<realm>`; three public clients; **PKCE method** `S256` for web and app; **OAuth 2.0 Device Authorization Grant** for the CLI; an Audience mapper that adds the audience to the access token, because Keycloak does not add the client itself; **Revoke Refresh Token** for rotation; **Valid Redirect URIs** and **Valid Post Logout Redirect URIs** from the table. Keycloak documents any port for `http://127.0.0.1` without a path, so say that the path form must be tried first.

10. **Database:** the bundled Postgres runs as its superuser. A managed Postgres needs a role that owns the `axon` database and, only if axon should create that database, `CREATEDB`; give the `CREATE ROLE` and `CREATE DATABASE … OWNER` statements with a placeholder password. The compose files fix `AXON__DATABASE__URL` to `axon-postgres`, so a managed database means running without Compose.
11. **Without Compose:** build with `cargo build --locked --profile dist -p axon --no-default-features --features server`; copy the four TOML files to `/etc/axon`; fill `deploy/env/<env>.env.example`; put the secrets in the file `AXON_SECRETS_FILE` names, readable by the service user only; a short systemd unit with `EnvironmentFile=`, `ExecStart=… serve` and `TimeoutStopSec=40`.
12. **Backups:** `db backup`, off-host and encrypted storage, deleting the local dump. A backup is useless without the `crypto.keys` that sealed its values, so keep the vault with it. Restore: `docker stop axon-api axon-worker axon-web`, `db restore`, `compose up`.
13. **Upgrades:** back up, build or pin the new images, `compose up`. Every role migrates at startup under one lock. Releases expand, then contract, so a process of the previous release that is already running keeps working on the new schema. It cannot start again there: `MIGRATOR` keeps sqlx's `ignore_missing: false`, so a binary that lacks an applied migration stops with `VersionMissing`. A rollback is therefore: stop the app services, check that the backup made before the upgrade is there, `db drop <env> --no-stop` (`db restore` leaves objects that are not in the dump, so the new release's tables would stay), `db restore` that backup, set the old pin, `compose up`; what was written since that backup is lost. Until the first `v*` tag the schema file is edited in place instead: a checksum mismatch stops the start, and the fix is `db drop <env>`, which deletes all data.
14. **Rotating secrets:** a numbered procedure for each of these.
    - **Master key:** put a new highest version in front (`v2:…,v1:…`), pack the vault, `compose up`. Keep every older version until the re-wrap task has re-sealed the stored values; this server has no such task yet, so never remove a version now. Removing one early makes its values unreadable for good.
    - **Database password:** Postgres ignores a new `POSTGRES_PASSWORD` on an existing volume, so first change it with `\password postgres` in `db psql <env>`, then in `postgres.env` and `axon.env`, pack, `compose up`.
    - **Local key** and **vault password** (`vault pack --new-password`; committed archives stay readable with the old one).

- [ ] **Step 2: Extend `docs/security.md`** with three short entries under Credentials, and change nothing else:

- **Vault:** AES-256 with encrypted names; a leaked value is rotated by changing the value; a leaked password exposes every committed version, so rotate every secret, then `pack --new-password`.
- **Database backups:** unencrypted user data with owner-only permissions; delete them when done.
- **Development CA:** its private key in `docker/shared/nginx/certs/` can sign a certificate for any host that a machine trusting it will accept. Each machine makes its own; never share or reuse the key, and remove the CA from the trust store when the machine stops being used for development.

- [ ] **Step 3: Check every claim against its source.** For each command, variable, port, path and service name in the file, find it in the compose files, `docker/.env.example`, the scripts' help or the code, and fix what does not match. Then run:

```bash
bash tests/scripts/run.sh test_docs.sh
bash docker/ci/check.sh
```

Expected: both pass.

- [ ] **Step 4: Commit** `docs: complete the deployment and security guides`

### Task 5: README, agent guide, companion files and the exit

**Files:**

- Modify: `README.md`, `AGENTS.md`, `docs/contracts/03. Infrastructure and tooling.md`, `docs/plans/2026-12-21-i4-certificate-and-development-stack-verification-deferred.md`
- Rename: `docs/plans/2026-12-21-i4-certificate-and-development-stack-deferred.md`
- Create: this plan's `-deferred.md`, `-verification.md` and `-verification-deferred.md`

- [ ] **Step 1: Update `README.md`**

- After Prerequisites: check the tools first with `AXON_DOCTOR_ONLY=tools ./doctor.sh check` (PowerShell: `$env:AXON_DOCTOR_ONLY = 'tools'` first, then remove it); each `FAIL` row prints its install command.
- Step 6: no row may be `FAIL`; `WARN` or `SKIP` for `pnpm`, `flutter` and `web-packages` is fine on a machine that does not build those clients.
- Operator scripts: a `js` row, and a link to `docs/scripts.md`.
- Documentation: rows for `docs/scripts.md` and `docs/configuration.md`; the `docs/deployment.md` row now covers qa and production, identity providers, backups, upgrades and key rotation.
- Confirm the hosts entry and both seed accounts match `i4-verification` and `docker/zitadel/steps.yaml`.

- [ ] **Step 2: Update `AGENTS.md`.** Replace the "arrive with contract 03 phases" opening of Operator scripts with the six scripts as they are, add `js` with its commands, and link `docs/scripts.md`. Move detail that `docs/scripts.md` now holds out of that paragraph; keep the rules an agent must not break (the `db` and `compose` guards, backups are unencrypted, nobody types the `-f` chain).

- [ ] **Step 3: Update contract 03.** Shared library and tests: `test_docs.sh` and what it guards. Repository files: `docs/configuration.md` is guarded by a test in `axon-config`.

- [ ] **Step 4: Companion files**

- `i4-deferred`: mark both entries **Resolved** with this plan's task numbers, `git mv` it to `…-deferred-done.md`, and correct the links that `git grep -l` finds.
- `i4-verification-deferred`: split "Linux and macOS trust" into a Linux entry (trigger: the first Linux developer machine) and a macOS entry (trigger: a macOS machine is available).
- `…-i8-…-deferred.md`: **Master key rotation text.** `docs/deployment.md` says never to remove an old key version, because the re-wrap task does not exist. Trigger: the contract 05 plan that adds the task.
- `…-i8-…-deferred.md`: **Rollback without a restore.** After an upgrade that adds a migration, the previous release does not start on the new schema (`VersionMissing`), so a rollback needs the backup. Decide whether `axon-data` sets `ignore_missing`, and update `docs/deployment.md`. Why not now: there is one migration and no release, and it changes server code. Trigger: the contract that makes the first release.
- `…-i8-…-verification.md`: **Follow the README on this Windows machine** (the I8 exit): `./doctor.ps1 check` shows no `FAIL` row, and with `cargo serve` running, `https://axongw.local:44410/ready` answers in the browser without a certificate warning. The hosts entry and the trusted CA are already in place. An agent cannot, because a person must confirm the README reads through and the browser trusts the page. It shares steps with `i4-verification`, so name that file. Trigger: I8 exit.
- `…-i8-…-verification-deferred.md`: **Follow `docs/deployment.md` on a real host**, once per auth mode, and try the Keycloak loopback redirect with a path. Trigger: the user can deploy qa.

- [ ] **Step 5: Walk through what a fresh clone can do.** Clone local `stage`, with the commits of this plan, into a new folder in the scratchpad and follow `README.md` there, without touching Docker:

```bash
./vault.sh init development --force
./cert.sh gen
AXON_DOCTOR_ONLY=tools,vault,certificate ./doctor.sh check
```

Expected: exit 0 and no `FAIL` row. Repeat the last two with the `.ps1` halves. Then read the README top to bottom in that clone and confirm that every path and command it names exists. Fix what does not, and delete the clone.

- [ ] **Step 6: Final checks**, in parallel:

```bash
MSYS_NO_PATHCONV=1 docker run --rm -v "$(pwd -W):/repo:ro" -w /repo lycheeverse/lychee:0.24.2 --offline --include-fragments --no-progress README.md AGENTS.md CONTEXT.md 'docs/*.md' 'docs/contracts/*.md' '.claude/skills/scripts/SKILL.md'
AXON_TEST_JOBS=8 bash tests/scripts/run.sh test_d
bash tests/scripts/run.sh test_js.sh
(cd backend && cargo test -p axon-config --test load && cargo fmt --check)
```

Expected: lychee reports `0 Errors`; every test passes (`test_d` selects the `db`, `docker_files`, `docs` and `doctor` files). If tag `0.24.2` does not exist, use the tag the registry lists for that version.

- [ ] **Step 7: Commit** `docs: finish the README and record the I8 exit`

- [ ] **Step 8: Report** the open companion entries to the user, human checks apart from agent work. The commits are already on local `stage`, so there is nothing to merge. The `scripts` CI job runs `test_js.sh` and `test_docs.sh` on Linux and macOS for the first time after the user pushes `stage`; say so.

## Out of scope

- `web/` itself, its `package.json`, `web/AGENTS.md` and the `web` CI job: contract 04.
- Building or deploying qa or production.
- 02 F9, whose sentence on what an admin can do to a team goes into `docs/security.md` with that phase.
