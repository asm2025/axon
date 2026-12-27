# C3 verification complete (2026-12-27)

The C3 component tests, the automated browser pass with mock data and the C3 exit gate are done. These
checks need real account passwords, the vault's local key, a running development stack or a real
Zitadel session, so an agent cannot do them.

## Member approval, tokens, teams, invites, and audit (`oidc` mode)

- **Item:** sign in as `member@axongw.dev` (landing on `/pending`, or after resetting the member row),
  approve them as `admin@axongw.dev` in `/admin/users` (checking joined teams and inviter on the pending
  detail), confirm the member enters the shell on "Check status", creates and revokes a gateway token in
  `/tokens` (verifying the one-time reveal and the `axk_...••••` mask), creates a team and an invite link
  in `/teams`, and `admin@axongw.dev` joins through `/invite#<code>`; confirm the events appear in
  `/admin/audit` with the kind, time and user filters working.
- **Why an agent cannot:** it needs the seeded account passwords and a real Zitadel session against the
  running development stack.
- **Trigger:** the C3 exit.

- **Partial (2026-12-27).** In a clean Playwright Chrome session the running development web app
  redirected to Zitadel and the seeded member reached `/pending` with “Waiting for approval”.
  The member remains pending. Approval, token and team changes, invite redemption, recovery and
  audit filters still need a live run.

- **Partial (2026-12-27, smoke run).** The smoke run below covered approval, "Check status", the token
  reveal, mask and revocation, team creation, the invite link and the admin joining through it.
  `audit_log` holds the seven matching events, and `/admin/audit` listed events. The member is now
  active. Still open: joined teams and inviter on the pending detail (they need a pending user who
  joined through an invite), and the audit kind, time and user filters.

- **Audit filters passed (2026-12-27, rebuilt development stack).** Chromium displayed four
  `gateway_token_created` events. Selecting 1h and applying the member's user ID kept four matching
  events. With only the user filter, 16 events matched. The API returned 200 for each selection,
  the rows met the requested criteria and the rendered counts matched the responses.

- **Pending detail still open (2026-12-27).** The live admin filters returned zero pending users
  and two active users after cleanup. The mock test for joined teams and inviter names passed.
  The live check needs a pending invite recipient.

- **Pending detail passed (2026-12-27).** In a signed-in admin browser on the development stack,
  filtered Users to Pending and opened Details for “C3 pending 4520”. The dialog showed the joined
  team “C3 sample 4520” and “Invited by Axon Member”. This display check used a temporary database
  fixture with a redeemed invite. The separate signed-out test below covered actual redemption.
  Removed the test records, verified zero remained and refreshed the empty Pending list.

## Signed-out invite link through Zitadel

- **Item:** open a fresh invite link `/invite#<code>` in a signed-out browser, sign in through Zitadel,
  confirm `#<code>` survives the redirect, confirm and redeem the invite, and verify that "Open in the
  app" carries `io.github.asm2025.axon.dev:/invite/<code>`.
- **Why an agent cannot:** it needs a real Zitadel login round trip and a valid invite code from the
  running development stack.
- **Trigger:** the C3 exit.

- **Partial (2026-12-27, rebuilt images).** In a signed-out Chromium session, `/invite#axi_fakecode`
  went through a member sign-in at Zitadel and returned with its fragment intact. The page refused
  the made-up code with `invite_invalid`. A valid code, the redemption and the "Open in the app" link
  remain open.

- **Passed (2026-12-27).** A signed-out Chromium context opened a fresh member-created invite
  and signed in as admin. The URL retained the exact fragment and “Open in the app” contained
  the same code in the development deep link. Joining opened the expected team.

## Ownerless team recovery and `sole_team_owner`

- **Item:** attempt to delete a user who is the sole owner of a team and verify the team name and
  recovery guidance; disable the user; settle the team in "Teams without an active owner" with "Make
  owner", "Remove as owner" and "Delete team"; then delete or re-enable the user.
- **Why an agent cannot:** it needs real users, teams and an active Zitadel session on the development
  stack.
- **Trigger:** the C3 exit.

- **Passed (2026-12-27).** Deleting the seeded member returned HTTP 409 with `sole_team_owner`,
  both test team names and recovery guidance. Disabling the member put both teams in the recovery
  section. Removing the owner from one showed “No owner” and the admin deleted that team.
  Making the admin owner of the other removed it from recovery. Re-enabled the member and
  deleted the remaining test team. A fresh member login reached Home.

## `api_key` mode Profile

- **Item:** verify `/profile` in `api_key` mode explains the local key and hides the IdP fields, the
  account link and account deletion.
- **Why an agent cannot:** it needs the vault's local key to sign in to an `api_key` mode instance.
- **Trigger:** the C3 exit.

- **Passed (2026-12-27, f5d11f5).** Ran the API in `api_key` mode on loopback port 44510 and the
  checkout's Vite client on 44515 with its runtime API URL pointed there. Chrome signed in with
  the development key and `/api/v1/me` returned 200. Profile explained the single local key and
  showed role, status, membership date, teams and sign-out. No IdP fields, account link or
  account deletion control appeared.

## Opt-in Playwright smoke run

- **Item:** with the development stack running and `AXON_E2E_ADMIN_EMAIL`, `AXON_E2E_ADMIN_PASSWORD`,
  `AXON_E2E_MEMBER_EMAIL`, `AXON_E2E_MEMBER_PASSWORD` (and optionally `AXON_E2E_BASE_URL`) set, run
  `pnpm run test:e2e` in `web/` and confirm the smoke flow passes.
- **Why an agent cannot:** it needs the real seeded account passwords and a trusted browser session
  against the running stack.
- **Trigger:** the C3 exit.

- **Blocked (2026-12-27).** The admin password was unavailable and automatic approval review
  blocked the state-changing run. The running web bundle redirected straight to the Zitadel email
  form. The smoke helper expects an axon “Sign in” button first. Verify the deployed bundle before
  retrying. Playwright's default Chromium headless shell was absent. The separate checks used
  installed Chrome with certificate validation enabled.

- **Unblocked except for the admin password (2026-12-27).** The `axon-web` container predated the C3
  screens, so the development images were rebuilt and restarted. Zitadel v4.23.2 answers a signed-out
  `prompt=none` request with its own login form instead of `login_required`, which skips axon's sign-in
  screen. The smoke helper now accepts both paths, and contract 04 describes the behavior. Playwright's
  Chromium is installed. The fixed helper signed the member in and reached `/pending`. The full flow
  has not run: it needs the current admin password in `AXON_E2E_ADMIN_PASSWORD`. It approves the
  member for good, creates and revokes a token, and creates and deletes a team.

- **Resolved (2026-12-27).** The user ran it against the rebuilt development stack and it passed in
  13.9 s. An earlier run failed because the member was given the admin's password. The helper now
  names a refused password, waits until Zitadel's form is interactive, and keeps passwords out of
  saved files (the HTML report, which stores every filled value, is off). The test limit is 120 s.

- **Separate mock coverage (2026-12-27).** All 59 tests in six page suites passed. MSW reported
  an unhandled `GET /api/v1/teams/t-platform/invites` during the team creation test.
  **Resolved (2026-12-27):** that test and two others with the same gap, in `App.test.tsx` and
  `sidebar-layout.test.tsx`, now mock and await their requests. All 156 tests of the affected
  suites passed with no unhandled request.

- **Retest (2026-12-27).** With the updated seed credentials and installed Chromium,
  `pnpm run test:e2e` passed in 12.0 s against the rebuilt development stack. The member was
  already active. The three affected mock suites passed all 53 tests without the MSW warning.
  The admin user and audit suites passed another 23 tests. The full Vitest run passed all
  192 tests across 22 files. All 15 development doctor checks passed.
