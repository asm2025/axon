# Zitadel v4.22.1 to v4.23.2 Upgrade Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Run the development Zitadel and Login V2 on `v4.23.2`, keep the two versions equal, and give existing instances the two safer defaults that new ones get: no public organization registration, and verified organization domains.

**Architecture:** Both image tags move together in `docker/docker-compose.development.yml`, and a static test keeps them equal. The bootstrap's existing `PUT admin/v1/restrictions` also sends `disallowPublicOrgRegistration`, and a new `PUT admin/v1/policies/domain` requires domain verification, so an upgraded instance gets both new defaults. The running stack is then upgraded in place and smoke tested.

**Tech Stack:** Docker Compose, Zitadel and Login V2 `v4.23.2`, PostgreSQL 18, nginx overlays, Rust `xtask`, Bash script tests.

**Spec:** [Contract 03, Development and Zitadel bootstrap](../contracts/03.%20Infrastructure%20and%20tooling.md#development), and the upstream releases [`v4.23.0`](https://github.com/zitadel/zitadel/releases/tag/v4.23.0), [`v4.23.1`](https://github.com/zitadel/zitadel/releases/tag/v4.23.1) and [`v4.23.2`](https://github.com/zitadel/zitadel/releases/tag/v4.23.2).

## What changes upstream

| Release | Change | Effect on axon |
| --- | --- | --- |
| `v4.23.0` | `GHSA-g7q4-vwjg-vxcq` (high), `GHSA-2xh6-jqcg-mh5j`: organization domain claims. New instances require domain verification. Existing ones keep their setting. | The development instance does not require it (`validate_org_domains` was false on 2026-12-26). The risk is low, because it has one organization and no custom domain. Task 1 turns it on. |
| `v4.23.0` | `GHSA-mprv-mpwx-9prc`, `GHSA-4m83-xhx8-mmqq`: a required password change is no longer skipped by reusing a session, and the second factor is asked before it. | `admin@axongw.dev` must change its password at first sign-in. Human check on a fresh instance. |
| `v4.23.1` | `GHSA-mvhg-4765-h2p5`: new instances close `/ui/login/register/org`. Existing ones keep their setting. | The development instance still serves the form (HTTP 200 on 2026-12-26). Task 1 closes it. |
| `v4.23.2` | `GHSA-96c5-qgp8-vc5r` (high): Login V2 email links return to the app only in the browser that asked, within one hour. Otherwise the user continues to the default redirect URI. Login and API must be upgraded together. | Both tags move together, and Task 1 adds a test for it. The link change has no effect today: development has no SMTP server, so Zitadel sends no email. A plan that adds one must also set a default redirect URI, which is empty now. |
| `v4.23.2` | `GHSA-p245-g2qx-8h8p` (high): return addresses of external identity provider sign-ins are validated. | None. Development has no external identity provider. |

## Already verified (2026-12-26)

Do not repeat these checks.

- **Upstream source, `v4.22.1` against `v4.23.2`:** these are identical: the numbered setup steps (`cmd/setup`), `internal/api/oidc`, the restrictions command, the login's session cookie signing, and its input, theme, language picker, alert and style files. The change-password form changed its submit logic, not its markup. In the console only two dialog stylesheets changed.
- **Restrictions request:** Zitadel leaves a field unchanged when the request omits it.
- **Domain policy request:** `PUT admin/v1/policies/domain` replaces all three of its fields. When nothing changes, it answers 400 with "Organization Domain Policy has not been changed". On the development instance all three fields are false.
- **Password forms:** the change-password form is the only login form with a password field whose component changed.
- **Dump check:** `pg_restore --list` accepts a truncated dump, because it reads only the table of contents. `pg_restore -f -` reads all of it and fails.
- **Images:** Zitadel still runs as 1000:1000, and `/app/healthcheck.mjs` is still in the login image.
- **Fresh instance:** a disposable Zitadel `v4.23.2` on PostgreSQL 18 started from `docker/zitadel/steps.yaml`. `zitadel-bootstrap` created everything on its first run and reported `existing` for everything on its second. The instance had `validateOrgDomains: true`, `disallowPublicOrgRegistration: true` and a verified organization domain, and `/ui/login/register/org` answered 404.

## Global Constraints

- Run the stack only through `./compose.sh`. Never run `compose down --volumes`, `db drop` or `db restore`.
- Never print vault values, tokens, machine keys or `DATABASE_URL`.
- US English everywhere. Commits are Conventional Commits.
- Run only the tests named here. qa and production bundle no Zitadel and are out of scope.
- On Windows, Git Bash `curl` needs `--ssl-revoke-best-effort`, because the development CA publishes no revocation list. Leave the flag out on Linux and macOS.
- No open `-deferred.md` or `-verification.md` entry has a trigger that matches this plan.

## Review Focus

- One image is bumped without the other: the script tests fail (Task 1, `zitadel_and_login_versions_match`).
- An instance created before `v4.23.1` is bootstrapped: the public registration form closes and organization domains must be verified (Task 1 unit tests, Task 2 Step 4).
- The bootstrap runs again, or runs on a new instance: the unchanged domain policy is not an error (Task 1 unit test, Task 2 Step 4).
- The in-place upgrade fails: the `zitadel` database can be restored from a dump that was read to its end (Task 2 Step 1).

---

### Task 1: Pin both images and apply the safer defaults

**Files:**
- Modify: `docker/docker-compose.development.yml:21,67`
- Modify: `backend/xtask/src/zitadel/branding.rs`
- Test: `tests/scripts/test_docker_files.sh`, `backend/xtask/src/zitadel/tests.rs`

**Interfaces:**
- Produces: a Compose file on `v4.23.2`, and a bootstrap that sends `{"disallowPublicOrgRegistration": true, "allowedLanguages": {"list": [...]}}` to `admin/v1/restrictions` and `{"userLoginMustBeDomain": false, "validateOrgDomains": true, "smtpSenderAddressMatchesInstanceDomain": false}` to `admin/v1/policies/domain`.

- [ ] **Step 1: Write the version test**

Add to `tests/scripts/test_docker_files.sh`, and register it with `t_case` before `t_done`:

```bash
# Login V2 fixes security problems together with the API, so the two images must share a version.
zitadel_and_login_versions_match() {
  local compose zitadel login
  compose=$(tr -d '\r' < "$REPO/docker/docker-compose.development.yml")
  zitadel=$(sed -n 's#^ *image: ghcr.io/zitadel/zitadel:##p' <<< "$compose")
  login=$(sed -n 's#^ *image: ghcr.io/zitadel/zitadel-login:##p' <<< "$compose")
  t_match '^v[0-9]+\.[0-9]+\.[0-9]+$' "$zitadel" "axon-zitadel image tag"
  t_eq "$zitadel" "$login" "axon-zitadel-login image tag"
}
```

- [ ] **Step 2: Bump only `axon-zitadel` to `v4.23.2` and see the test fail**

Run: `AXON_TEST_JOBS=8 bash tests/scripts/run.sh test_docker_files`

Expected: FAIL with `axon-zitadel-login image tag: expected 'v4.23.2', actual 'v4.22.1'`.

- [ ] **Step 3: Bump `axon-zitadel-login` to `v4.23.2` and see it pass**

Run the command of Step 2 again, then `./compose.sh config development > /dev/null`.

Expected: both exit 0.

- [ ] **Step 4: Change the bootstrap tests first**

In `backend/xtask/src/zitadel/tests.rs`:

1. Rename `bootstrap_limits_the_login_to_the_web_locales_and_renames_its_field` to `bootstrap_restricts_the_instance_and_renames_the_login_field`. Expect these requests, and keep its translation check:

   ```rust
   assert_eq!(
       recorded(&state, "restrictions"),
       [json!({
           "disallowPublicOrgRegistration": true,
           "allowedLanguages": {"list": ["en"]},
       })]
   );
   assert_eq!(
       recorded(&state, "domain_policy"),
       [json!({
           "userLoginMustBeDomain": false,
           "validateOrgDomains": true,
           "smtpSenderAddressMatchesInstanceDomain": false,
       })]
   );
   ```

2. Add `domain_policy: Option<Value>` to `FakeState`, starting as `None`, and this route to the fake server. It answers a repeated policy as Zitadel does:

   ```rust
   ("PUT", ["admin", "v1", "policies", "domain"]) => {
       state.calls.push("PUT domain policy".to_owned());
       let body = body_of(request);
       state
           .requests
           .push(("domain_policy".to_owned(), body.clone()));
       if state.domain_policy.as_ref() == Some(&body) {
           return ResponseTemplate::new(400).set_body_json(json!({
               "code": 9,
               "message": "Organization Domain Policy has not been changed",
           }));
       }
       state.domain_policy = Some(body);
       ResponseTemplate::new(200).set_body_json(json!({"details": {}}))
   }
   ```

3. In `bootstrap_brands_the_default_organization` and `rerun_accepts_an_unchanged_label_policy`, expect `"PUT domain policy"` between `"PUT restrictions"` and `"PUT translation"`. The second test now also covers the unchanged domain policy, so rename it to `rerun_accepts_unchanged_policies`.
4. Add `"policies/domain"` to the refused calls in `refused_branding_fails_the_bootstrap`.

Run in `backend/`: `cargo test -p xtask zitadel`

Expected: the four tests above FAIL, because the bootstrap sends neither `disallowPublicOrgRegistration` nor a domain policy.

- [ ] **Step 5: Send both settings**

In `backend/xtask/src/zitadel/branding.rs`:

- Add `"disallowPublicOrgRegistration": true` to the `restrictions` JSON in `apply_branding`, with a comment that instances created before `v4.23.1` leave the form open.
- Add the method below, and call it in `apply_branding` right after the restrictions:

  ```rust
  /// Instances created before v4.23.0 let an organization claim a domain without proving control of it.
  async fn require_domain_verification(&self) -> Result<()> {
      // The request replaces the whole policy. The other two values are Zitadel's defaults.
      let policy = serde_json::json!({
          "userLoginMustBeDomain": false,
          "validateOrgDomains": true,
          "smtpSenderAddressMatchesInstanceDomain": false,
      });
      let response = self
          .send_raw(Method::PUT, DOMAIN_POLICY_PATH, &policy)
          .await?;
      if response.status() == StatusCode::BAD_REQUEST {
          if !is_unchanged(response, "has not been changed").await {
              bail!("{REFUSED}: it answered 400 to the domain policy");
          }
          return Ok(());
      }
      accept(response)
  }
  ```

- Add `const DOMAIN_POLICY_PATH: &str = "admin/v1/policies/domain";`, and change `REFUSED` to `"Zitadel refused the login branding or the instance settings"`.
- Mention both settings in the module's `//!` comment.

- [ ] **Step 6: Run the checks**

In `backend/`:

```bash
cargo fmt --check
cargo clippy -p xtask --all-targets -- -D warnings
cargo test -p xtask
```

Expected: all pass.

- [ ] **Step 7: Commit**

```bash
git add docker/docker-compose.development.yml tests/scripts/test_docker_files.sh backend/xtask/src/zitadel/branding.rs backend/xtask/src/zitadel/tests.rs
git commit -m "chore(docker): upgrade development Zitadel and Login V2 to v4.23.2"
```

---

### Task 2: Upgrade the running stack and update the documents

**Files:**
- Modify: `docs/contracts/03. Infrastructure and tooling.md`, `docs/design/Home/README.md`, `docs/plans/2026-12-21-i4-certificate-and-development-stack-verification.md`
- Create: `docs/plans/2026-12-26-zitadel-v4-23-2-upgrade-deferred.md`, `docs/plans/2026-12-26-zitadel-v4-23-2-upgrade-verification-deferred.md`
- Modify only if Step 5 finds a regression: `docker/shared/nginx/infra.conf`, `docker/shared/nginx/theme.js`, `docker/shared/nginx/password.js` and its mirror `docs/design/Home/password.js`

**Interfaces:**
- Consumes: the Compose file and bootstrap of Task 1.

- [ ] **Step 1: Dump the `zitadel` database**

`db.sh backup` covers only `axon`. Recreating the Zitadel database instead would give its users and clients new ids, which existing axon users would no longer match.

The dump holds password hashes, so restrict the file before writing to it, as `db.sh backup` does. On Windows, in Git Bash:

```bash
dump='!ref/backups/zitadel-before-v4.23.2.dump'
: > "$dump"
MSYS_NO_PATHCONV=1 icacls "$(cygpath -w "$dump")" /inheritance:r /grant:r "$USERNAME:(F)"
docker exec axon-postgres sh -c 'pg_dump -U "$POSTGRES_USER" -Fc zitadel' > "$dump" && echo "dump written"
docker exec -i axon-postgres pg_restore -f - < "$dump" > /dev/null && echo "dump readable"
```

On Linux and macOS, run `chmod 600 "$dump"` instead of `icacls`.

Expected: `dump written` and `dump readable`. Do not continue without both.

If the upgrade fails later, stop and report. Do not restore without asking the user: a restore replaces the `zitadel` database and also needs both image tags back on `v4.22.1`.

- [ ] **Step 2: Upgrade in place**

```bash
./compose.sh up
./compose.sh ps
```

Expected: `axon-zitadel` and `axon-zitadel-login` run `v4.23.2`, and both are `healthy`, as are `axon-postgres` and `axon-nginx-infra`.

- [ ] **Step 3: Read the logs**

`compose logs` follows and never returns, so read them directly:

```bash
docker logs --tail 120 axon-zitadel
docker logs --tail 120 axon-zitadel-login
docker inspect -f '{{.Name}} {{.RestartCount}}' axon-zitadel axon-zitadel-login
```

Expected: no `fatal` line, no `start-from-init command failed`, no failed setup or migration step, and a restart count of 0 for both.

Known noise, not a failure:
- `unable to rollback tx` from `stream=event_handler`. `v4.22.1` logs it too.
- The login's warning about an unset `ZITADEL_SESSION_COOKIE_SECRET`. Step 8 records it as deferred work.

Report any other error line, and find its cause before you continue.

- [ ] **Step 4: Bootstrap twice and check the instance**

In `backend/`, run `cargo xtask zitadel-bootstrap` twice. Then, from the repository root:

```bash
./doctor.sh check
curl -s --ssl-revoke-best-effort --cacert docker/shared/nginx/certs/axon-dev-ca.crt \
  -w '\n%{http_code}\n' https://axongw.local:44400/ui/login/register/org | tail -1
docker exec axon-postgres sh -c 'psql -U "$POSTGRES_USER" -d zitadel -Atc "select validate_org_domains from projections.domain_policies2"'
```

Expected: both runs report `existing` for every item, `doctor` has no `FAIL` row, `curl` prints `404` (it printed `200` before the upgrade), and the last command prints `t` (it printed `f`).

- [ ] **Step 5: Sign in once in a real browser**

The app must run: `./compose.sh up --app`. Sign in at `https://axongw.local:44415` as `member@axongw.dev`, whose password is in the README. If it was changed, ask the user to sign in.

Check:
- The login shows the axon logo and colors, its first field says "Email", and the language picker is hidden.
- The theme switcher is in the top right corner, and a theme chosen there survives the step from email to password.
- The eye button on the password field shows and hides the text, by mouse and by keyboard.
- The browser returns to the app signed in, or to the approval page, so the API accepted the token.
- While still signed in, open `https://axongw.local:44400/ui/v2/login/password/change?loginName=member@axongw.dev`. Each of its three password fields has its own eye button, which works by mouse and by keyboard. Do not submit the form.
- Sign out returns to the app.

If an overlay broke, fix the file listed above with the smallest change, keep both copies of `password.js` equal, run `./compose.sh restart` and the script test of Task 1, and repeat this step.

- [ ] **Step 6: Delete the dump**

Once Steps 2 to 5 pass, delete `!ref/backups/zitadel-before-v4.23.2.dump`. It holds unencrypted user data.

- [ ] **Step 7: Update the documents**

- **Contract 03, "Always on":** set both image tags to `v4.23.2`, and say that they must be equal and that `tests/scripts/test_docker_files.sh` checks it. Change "Login V2 v4.22.1 warns" to "Login V2 warns".
- **Contract 03, "Zitadel bootstrap":** change "In v4.22.1 its colors" to "Its colors", and "Zitadel v4.22.1 puts" to "Zitadel puts". Add a sub-item next to "Languages": the bootstrap closes public organization registration, which instances created before `v4.23.1` leave open, and requires verified organization domains, which instances created before `v4.23.0` do not.
- **Contract 03, "Zitadel (I4)":** keep the I4 result, and append: "Rechecked at v4.23.2: a fresh first instance, the in-place upgrade, the bootstrap, browser sign-in and the login overlays work unchanged."
- **`docs/design/Home/README.md`:** change "Zitadel Login v4.22.1" to "Zitadel Login V2".
- **I4 verification file, step 5 of its first entry:** change "Zitadel v4.22.1 puts" to "Zitadel puts". That entry is still open.

- [ ] **Step 8: Write the deferred work and the deferred human checks**

Create `docs/plans/2026-12-26-zitadel-v4-23-2-upgrade-deferred.md` with one entry:

1. **Login session cookie secret.**
   - Issue: `axon-zitadel-login` has no `ZITADEL_SESSION_COOKIE_SECRET`, so it derives its cookie key from the login client's token. Zitadel calls this fallback deprecated and will remove it in a future release. Without a secret, that login will report not ready.
   - Why not now: the fallback still works in `v4.23.2`. The secret (at least 32 characters) needs its own vault file, because `zitadel.env` also holds the master key and the database passwords, which the login must not receive. That changes both twins of `vault` and `doctor`, their tests and Contract 03, and the user must repack `!ref/vault.7z` with its password.
   - Trigger: the next plan that changes the Zitadel or Login V2 image tag.

Create `docs/plans/2026-12-26-zitadel-v4-23-2-upgrade-verification-deferred.md`. Neither entry blocks a merge:

1. **Forced password change.**
   - Item: on a fresh instance, sign in as `admin@axongw.dev` with the initial password. Zitadel asks for a new password, and the change completes and signs in. Step 5 already checked the form's eye buttons.
   - Why an agent cannot: it needs a new development volume, which deletes local data, and a person to choose the new password.
   - Trigger: the next time the development volume is reset, or the fresh-machine entry in the I4 verification file, whichever comes first.
2. **Device sign-in.**
   - Item: approve a device code against `v4.23.2`, whose login changed its device action, and confirm that `/api/v1/me` accepts the token.
   - Why an agent cannot: a person approves the code.
   - Trigger: the C4 exit. Item 1 of the C4 verification list (`cargo cli login`) settles this entry when it runs on `v4.23.2`.

- [ ] **Step 9: Check for leftover versions and commit**

This commit also adds this plan, which is not tracked yet.

Run: `git grep -n "4\.22\.1" -- ':!docs/plans/*'`

Expected: exactly two lines, both history: `backend/xtask/src/local_toml.rs` and the "Zitadel (I4)" note in Contract 03.

```bash
git add "docs/contracts/03. Infrastructure and tooling.md" docs/design/Home/README.md docs/plans/2026-12-21-i4-certificate-and-development-stack-verification.md docs/plans/2026-12-26-zitadel-v4-23-2-upgrade.md docs/plans/2026-12-26-zitadel-v4-23-2-upgrade-deferred.md docs/plans/2026-12-26-zitadel-v4-23-2-upgrade-verification-deferred.md
git commit -m "docs: record the Zitadel v4.23.2 upgrade"
```

If Step 5 changed an overlay, commit those files first as `fix(docker): adapt the login overlays to Zitadel v4.23.2`.
