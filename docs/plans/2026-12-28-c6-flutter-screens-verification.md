# C6 human verification

These checks need a person, seeded account passwords, one-time secrets, a running development
stack, and real device or screen-reader sessions. They are the human exit checks for C6.

1. **Windows full C3 approval-and-team flow.** Against the development stack, run
   `cd app && flutter run -d windows --dart-define-from-file=config/development.json`.
   - Sign in as `member@axongw.dev` and confirm the Pending screen lists the joined teams.
   - Sign in as `admin@axongw.dev`, confirm the pending count badge in Users, open the pending
     user's detail (joined teams and inviter), and approve them.
   - Switch back to the member and click Check status; confirm they enter Home.
   - In Tokens, create a gateway token: confirm the one-time reveal dialog shows the plain secret
     and "Shown once", cannot be dismissed with Escape, a barrier tap, or the window close
     gesture, copies to the clipboard, and that Done wipes it. Confirm the list shows only
     `<prefix>••••`, expiry, last used, and Revoke with a confirmation and notice.
   - In Teams, create a team and invite the admin. Confirm the reveal shows
     `<web_url>/invite#<code>` (with `web_url` from the server's auth config), cannot be dismissed
     early, and is wiped on Done.
   - As the admin, join by pasting the invite link under Teams "Join with invite"; confirm the
     joined team opens in Team Detail with the member listed. Confirm Rename, role changes,
     member removal, invite revocation, Leave team, and Delete team (typed name) behave and
     refresh the shell user card.
   - Ownerless-team recovery: disable a sole owner and confirm their teams appear under
     "Teams without an active owner". Use Make owner and Remove as owner, and delete a team with
     the typed name; confirm "No owner" and the local-user-owns caption appear as appropriate.
   - On a throwaway account, delete the account from Profile after typing the display name;
     confirm a `sole_team_owner` refusal lists the blocking teams and recovery guidance, and a
     clean deletion signs out.
   - **Why an agent cannot:** it needs the seeded account passwords, a real Zitadel session,
     one-time invite and token secrets, and the running development stack.
   - **Trigger:** the C6 exit.

2. **Android emulator full flow and deep links.** On a Google APIs emulator of API 29-35 started
   with `-writable-system`, run `app/tool/android-dev.ps1` (or `.sh`), then
   `cd app && flutter run -d <emulator> --flavor development --dart-define-from-file=config/development.json`.
   - Walk the same approval, token, team, invite, ownerless-team, and Profile paths at phone
     width: full-width hairline lists (no boxed cards), at least 44 dp touch targets, layouts
     working at 360 px, and live theme switching inside open dialogs, sheets, and the More menu.
   - Cold-start and warm-start invite deep links: create an invite on the web or Windows client,
     then open `io.github.asm2025.axon.dev:/invite/<code>` with
     `adb shell am start -a android.intent.action.VIEW -d "io.github.asm2025.axon.dev:/invite/<code>"`
     and through the web invite page's "Open in the app" button in Chrome. Confirm a signed-out
     new user signs in, lands on the Invite screen naming the team, joins, lands on Pending
     naming the team, and enters the shell after approval; confirm a signed-in warm start opens
     the Invite screen and Join opens Team Detail. Confirm a server URL change clears a held
     code and shows the dropped-invite notice on sign-in.
   - **Why an agent cannot:** it needs an emulator GUI, real invite codes and accounts, and the
     Chrome-to-app handoff.
   - **Trigger:** the C6 exit.

3. **Screen reader pass.** Narrator on Windows (this also closes C5's open Narrator note) and
   TalkBack on the Android emulator read Home, Profile, Tokens, Teams, Team Detail, Invite,
   Pending, and Users in a sensible order. Confirm status glyphs carry their words, selected
   filter and expiry states are announced, buttons announce their labels and disabled/pending
   labels, reveal dialogs trap focus and announce the one-time warning, and copy, revoke, join,
   and dropped-invite notices are announced once through live regions without duplicate names or
   tooltip leakage.
   - **Why an agent cannot:** it needs audible screen-reader output on the real platforms.
   - **Trigger:** the C6 exit.

4. **Opt-in integration smoke test.** Run
   `cd app && flutter test integration_test/smoke_test.dart -d windows --dart-define-from-file=config/development.json --suppress-analytics`
   and the same on the Android emulator, optionally with
   `--dart-define=AXON_TEST_API_KEY=<vault local key>` to sign in end to end in `api_key` mode.
   - **Why an agent cannot:** it needs the running development stack, an emulator, and the vault
     local key.
   - **Trigger:** the C6 exit.

## Verification results (2026-12-28, fdc6023)

- **Item 4 passed.** The Windows and Android development smoke tests passed against the
  running stack without the optional API key. The Android setup script verified the hosts
  entry and development CA on the API 35 `axon-c5` emulator. The smoke test accepts either
  Sign in or the authenticated shell.
- **Supporting checks for items 1–3.** Flutter analysis reported no issues. All 136 regular
  tests passed. The opt-in visual test passed separately and produced 66 captures. At 360 px,
  Tokens, Team Detail and Users showed separated rows and readable actions without horizontal
  clipping. These captures use fixtures. The Windows automation helper failed to start twice
  with OS error 2, leaving audible Narrator verification open for C5 and C6.
- **Item 2, signed-out Android routing.** With the regular development APK, both cold
  launches of synthetic invite links exceeded the ADB launch timeout (about 14 seconds).
  The warm intent went to the running MainActivity and Sign in appeared. Changing the
  server to a temporary loopback relay on 44412 showed the dropped-invite notice.
  After stopping the app and opening a new cold link, Sign in appeared after the timeout
  without a warm intent. Restoring 44410 showed the notice again. The relay exited.
  The initial cold and warm links were sent before the first switch, so that switch alone
  cannot establish which code was held.
- **Still open.** The authenticated Windows and Android flows, including real invite
  redemption, the Chrome handoff, approval, token and team actions, account deletion on
  a throwaway user, live phone dialog and theme checks, and Narrator and TalkBack speech.

## Retest (2026-12-29, a4d5084)

- **Item 4 passed again.** Windows and Android API 35 smoke tests passed on the development
  stack without the optional API key. The emulator setup verified the hosts entry and user CA.
- **Supporting checks.** Flutter analysis found no issues. All 136 regular tests passed.
  The opt-in test produced 66 fixture captures. At 360 px, Invite, Team Detail and Tokens
  showed readable actions without horizontal clipping. Both Windows automation entry points
  failed to start the helper with OS error 2, leaving Narrator open.
- **API coverage.** All 115 axon-api integration tests passed against SQLx test databases.
  These tests do not exercise the native screens.
- **Live Android.** Reinstalled the regular development debug APK after the smoke test.
  Sign in opened the Zitadel email form in a Chrome Custom Tab. The authenticated flows
  on both platforms, real invite handoff and screen reader checks remain open.

## Partial retest (2026-12-31, 148dbac)

All 139 regular Flutter tests passed. The separate visual test produced 66 fixture captures.
At 360 px, Invite, Pending, Team Detail, Users and Tokens showed readable actions without
horizontal clipping. The development API refused connections on 44410 and doctor reported
the G2 migration mismatch. The authenticated Windows and Android flows, live invite handoff,
dialog theme changes and audible screen reader checks remain open.

## Live retest after the reset (2026-12-31, 148dbac)

- **Windows.** The unmodified smoke test passed. Two temporary integration tests
  signed the admin in through Chrome and the real Rust bridge. The first verified
  personal and team token creation, both owner labels in both themes, and that
  tapping outside the reveal kept it open and Done removed the displayed secret.
  The second created and renamed a team, checked the one-time invite URL against
  the development web origin, tried Escape and a barrier tap, closed with Done,
  revoked the invite and deleted the team by typing its name. It also checked
  Escape on a token reveal, the masked prefix after Done, the revoke confirmation
  and the success notice. The temporary teams and tokens were cleaned up.
- **Separate browser coverage.** In Chrome the member reached Pending, the admin
  approved them and Check status opened Home. The admin joined the member's team
  by invite, created a team token and left. The token disappeared and its audit
  event identified the admin as actor and subject. These steps still need native
  coverage. The member is now approved.
- **Still open on Windows.** Native approval and joining, role and membership
  changes, ownerless recovery, throwaway profile deletion, the system clipboard,
  window-close behavior, and audible Narrator output including C5 item 5.
- **Android smoke passed on retry.** On API 35 `axon-c5`, the setup script verified
  the hosts entry and user CA. The first smoke run, the first temporary token test
  and the regular APK all reported a bootstrap network error while Android system
  services repeatedly stopped responding. The emulator could reach TCP 44410 and
  its CA fingerprint matched Windows. Retry in the regular app opened Sign in.
  The unmodified smoke test then passed at 360 dp without an API key in 40 seconds.
  The cause of the intermittent error was not isolated.
- **Authenticated Android.** The temporary Flutter test reached the shell after
  admin sign-in through a Chrome Custom Tab at 360 dp. It created personal and team
  tokens, checked both owners against the API, verified both reveal dialogs stayed
  open after an outside tap and removed their selectable secrets on Done, and found
  both owner labels in light and dark modes. It checked a minimum height of 44 dp
  on the create buttons. The test revoked its tokens, deleted its temporary team,
  restored the theme and called sign-out. The full approval, team and account
  flows, real invite handoff, live theme changes inside dialogs, broader target
  inspection and TalkBack speech remain open.

## Retest (2027-01-02, b82ee01)

The Windows smoke test passed against the isolated G5 server in API key mode.
The Android API 35 smoke test reported a bootstrap network error after 29 seconds.
The emulator setup script confirmed the hosts mapping and installed the development
CA. The unchanged test passed on retry in 46 seconds. The cause of the first
failure remains unknown. Both runs omitted the optional sign-in key.

All 139 regular Flutter tests passed. The separate capture test produced 66 fixture
images. At 360 px, Tokens, Team Detail, Users and Invite showed readable actions
without horizontal clipping. These checks leave the authenticated flows, native
clipboard and window behavior, invite handoff, dialog theme changes and screen
reader checks from the previous entry open.
