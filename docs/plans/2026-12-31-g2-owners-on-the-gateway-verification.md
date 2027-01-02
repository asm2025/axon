# G2: Owners on the Gateway — Human Verification

Checks that need a running development stack, seeded accounts, a real device, or a person's consent or senses. Each entry names why an agent cannot do it and its trigger. All entries trigger at the **G2 exit**.

## 1. Recreate the local development database

`backend/crates/data/migrations/0001_InitialSchema.sql` changed in place (`gateway_tokens.team_id`, its composite foreign key to `team_members`, and its index). An existing local `development` database has the old schema, so recreate it before restarting the stack.

- **Check:** With explicit user consent, run `./db.sh drop development` (it deletes the local development data), then start the stack with `./compose.sh up development` (or the user's usual development start) and confirm migrations apply and seeding succeeds.
- **Why an agent cannot:** It deletes local data, and the repository rules require explicit consent before `db drop`.
- **Trigger:** G2 exit.

## 2. Live team-token round trip across all three clients (`oidc` mode)

With the recreated development stack running and seeded accounts from the README, sign in and exercise token owners end to end in a browser, on Flutter desktop and Android, and in the CLI.

### Web (`/tokens`)

- **Check:** Create a personal token and a team token; verify the Owner column shows `Personal` and the team name in light and dark themes at 360 px and desktop widths; verify one-time secret reveal, copy, and that the secret is wiped when Done closes the dialog; then leave or remove the member and verify the team token disappears from the list and a `gateway_token_revoked` row appears in `/admin/audit` with the right actor and subject.
- **Why an agent cannot:** It needs the user's sign-in against the live Zitadel stack and a person looking at the rendered page in both themes and widths.
- **Trigger:** G2 exit.

### Flutter (Windows and Android emulator)

- **Check:** Create a personal token and a team token; verify the Owner column on desktop and the Owner metadata row on the phone layout (360 px) in light and dark themes; verify touch targets and screen-reader announcements with Narrator on Windows and TalkBack on Android; verify one-time reveal is wiped on Done.
- **Why an agent cannot:** It needs a real desktop and emulator/device with a person inspecting the layout, touch targets, and screen reader output.
- **Trigger:** G2 exit.

### CLI

- **Check:** Run `axon tokens create ci --team <name>` with different letter casing and with `--team <id>`; verify an ambiguous team name exits `2` and lists the matching team ids; run `axon tokens list` and verify the `OWNER` column shows the team name or `Personal`. Calls to `/v1/*` are not a human check here: the API integration tests cover them, and the front doors arrive with G5.
- **Why an agent cannot:** It needs the user's signed-in session against the development stack and a person confirming the printed owner and exit behavior.
- **Trigger:** G2 exit.

## Partial verification (2026-12-31, 148dbac)

- **Development stack.** Doctor passed 15 of 16 checks. Migration 1 had a different
  checksum and the API refused connections on 44410. The development database was
  left intact pending consent. Recreation, seeding and the live OIDC checks remain open.
- **Backend and CLI.** All 567 tests across axon-api, axon-auth, axon-cli and axon-data
  passed using isolated databases for SQLx tests. Coverage included team selection by
  case-insensitive name and ID, ambiguity with both matching IDs, owner output,
  membership removal, loss of token access and audit attribution.
- **Web.** All 196 Vitest tests passed. With a simulated API and clipboard in Edge,
  Personal and Core platform were readable at 360 and 1280 px in both themes.
  For each owner at each size and theme, the request carried the expected owner,
  Copy received the displayed fixture secret and Done cleared the dialog. The secret
  was absent from the DOM and local and session storage afterward.
- **Flutter.** All 139 regular tests and the separate visual test passed. At 1280 px,
  both themes showed Personal and Core platform team under Owner. At 360 px, the
  initial captures showed Personal. The team row was below the fold. The phone widget
  test checked both values and ran contrast and tap target checks in both themes.
  Native interaction and audible Narrator and TalkBack checks remain open.

## Live verification after reset (2026-12-31, 148dbac)

- **Item 1 passed.** The operator reported that the environment had already been reset.
  All 16 development doctor checks passed, including the migration 1 checksum. The
  native API returned ready on 44410. Both seeded users signed in. The member started
  on Pending and entered Home after admin approval and Check status. No second drop ran.
- **Web passed in Google Chrome.** The member created a team and the admin joined by
  invite. The admin created personal and team tokens. Both owner labels fit at 360 and
  1280 px in light and dark themes. Copy passed each displayed value to a clipboard
  stub. Done removed the dialog and neither secret appeared in the DOM or local or
  session storage afterward. Leaving the team removed the team token. The audit
  response for the new team's `gateway_token_revoked` event matched the signed-in
  admin as both actor and subject. The personal token was revoked and the team deleted.
- **CLI passed.** Chrome approved the development admin device login. Token creation
  with a lowercased team name and with the team UUID returned the same team ID.
  A personal token had no team ID. The list showed OWNER, Personal and the team name.
  With two same-named teams, creation by name exited 2 and listed both IDs. All three
  temporary tokens were revoked, both teams deleted and the CLI logged out.
- **Windows Flutter.** A temporary integration test used the real Rust bridge with
  Chrome handling the desktop loopback sign-in. At 1264 logical pixels the test found
  Personal and the team name in light and dark modes. Both tokens had the expected
  ownership on the server. Each reveal survived an outside tap and Done removed the
  selectable secret from the widget tree. The test restored the theme, revoked its
  tokens, deleted its team and called sign-out. Narrator speech remains open.
- **Android Flutter.** The first run failed to load the server configuration.
  After the regular APK reached Sign in on Retry and the unchanged smoke test passed,
  the temporary integration test passed on API 35 at 360 dp in 4 minutes 50 seconds.
  Chrome Custom Tab sign-in opened the shell. The personal and team tokens matched
  their intended owners on the server. Both owner labels appeared in both themes.
  The create buttons were at least 44 dp high. Each reveal stayed open after an
  outside tap and Done removed the displayed secret. The test revoked both tokens,
  deleted its team, restored the theme and called sign-out.
- **Remaining.** Audible Narrator and TalkBack announcements and a full manual
  touch-target pass remain open. The live checks used widget and DOM assertions.
  They did not test the native clipboard or prove memory erasure.

## Retest (2027-01-02, b82ee01)

The Flutter owner table and phone list test passed as part of the 139 regular
tests. The dark 360 px Tokens capture showed the Personal owner and a wrapped
long token name. The team row was below the fold. This fixture check leaves
the manual touch-target pass and Narrator and TalkBack announcements open.
