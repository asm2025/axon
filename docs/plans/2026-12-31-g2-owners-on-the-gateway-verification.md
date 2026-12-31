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
