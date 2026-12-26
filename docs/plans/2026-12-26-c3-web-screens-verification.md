# C3 verification (human checks)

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

## Signed-out invite link through Zitadel

- **Item:** open a fresh invite link `/invite#<code>` in a signed-out browser, sign in through Zitadel,
  confirm `#<code>` survives the redirect, confirm and redeem the invite, and verify that "Open in the
  app" carries `io.github.asm2025.axon.dev:/invite/<code>`.
- **Why an agent cannot:** it needs a real Zitadel login round trip and a valid invite code from the
  running development stack.
- **Trigger:** the C3 exit.

## Ownerless team recovery and `sole_team_owner`

- **Item:** attempt to delete a user who is the sole owner of a team and verify the team name and
  recovery guidance; disable the user; settle the team in "Teams without an active owner" with "Make
  owner", "Remove as owner" and "Delete team"; then delete or re-enable the user.
- **Why an agent cannot:** it needs real users, teams and an active Zitadel session on the development
  stack.
- **Trigger:** the C3 exit.

## `api_key` mode Profile

- **Item:** verify `/profile` in `api_key` mode explains the local key and hides the IdP fields, the
  account link and account deletion.
- **Why an agent cannot:** it needs the vault's local key to sign in to an `api_key` mode instance.
- **Trigger:** the C3 exit.

## Opt-in Playwright smoke run

- **Item:** with the development stack running and `AXON_E2E_ADMIN_EMAIL`, `AXON_E2E_ADMIN_PASSWORD`,
  `AXON_E2E_MEMBER_EMAIL`, `AXON_E2E_MEMBER_PASSWORD` (and optionally `AXON_E2E_BASE_URL`) set, run
  `pnpm run test:e2e` in `web/` and confirm the smoke flow passes.
- **Why an agent cannot:** it needs the real seeded account passwords and a trusted browser session
  against the running stack.
- **Trigger:** the C3 exit.
