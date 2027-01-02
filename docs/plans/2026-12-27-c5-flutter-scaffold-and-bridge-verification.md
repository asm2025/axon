# C5 human verification

These checks need a person, a real browser session, and a running development stack. They are the human exit checks for C5.

1. **Windows OIDC sign-in, shell, and sign-out.** Run `cd app && flutter run -d windows --dart-define-from-file=config/development.json` against the development stack. Sign in as `admin@axongw.dev` through the system browser loopback flow. Confirm the shell, the Admin Users pending badge, sidebar pin/unpin and resize (`200`–`480 px`, double-click resets to `248 px`), the theme switcher (System/Light/Dark and persistence across restart), the window title `axon (dev)`, Cancel during sign-in, and sign-out (refresh token revoked, browser returned to the app).
2. **Windows `api_key` mode and server URL switch.** Confirm changing the server URL rejects insecure and unreachable URLs, clears the session on a valid switch, and signs in with the vault local key in `api_key` mode while rejecting a wrong key cleanly.
3. **Android emulator dev trust, OIDC sign-in, and phone shell.** On a Google APIs emulator of API 29–35 started with `-writable-system`, run `app/tool/android-dev.ps1` (or `.sh`), then `cd app && flutter run -d <emulator> --flavor development --dart-define-from-file=config/development.json`. Sign in as `admin@axongw.dev` through the Custom Tab redirect `io.github.asm2025.axon.dev:/auth/callback`, confirm TLS succeeds via `rustls-platform-verifier` and `network_security_config`, inspect the top bar, bottom bar, More sheet, 44 px touch targets, theme switcher, and sign-out through `:/auth/logout`.
4. **Linux desktop verification.** Run on WSL2 with WSLg (or a Linux desktop) to verify the Linux Cargokit build, `libsecret` secure storage, loopback sign-in, and the shell.
5. **Screen reader pass.** Narrator on Windows and TalkBack on the Android emulator read the sign-in screen, the navigation (including the selected item), and the More sheet in a sensible order.
6. **Opt-in integration smoke run.** Run `cd app && flutter test integration_test/smoke_test.dart -d windows --dart-define-from-file=config/development.json --suppress-analytics` and the same on the Android emulator, optionally with `--dart-define=AXON_TEST_API_KEY=<vault local key>` to sign in end to end in `api_key` mode.

## Partial results (2026-12-28, 1de6068)

- **Windows (items 1, 2 and 6).** The development debug build and integration smoke test
  passed. A temporary integration test using the real Rust bridge reached the OIDC Sign in
  button. In separate Change dialogs it confirmed the HTTPS validation message for
  `http://axongw.local:44410` and the unreachable-server message for `https://127.0.0.1:1`.
  Cancel kept the configured URL in both cases. Reusing the same dialog in the test left
  the first input in the field, so editing after an error still needs a manual check.
  The server was in OIDC mode. Live API key use and a valid authenticated switch remain open.
- **Widget coverage (items 1–3 and 5).** All 65 regular Flutter tests passed, including
  sidebar resizing, theme persistence, phone targets, More, keyboard focus, selected semantics,
  cancellation and API key responses. The opt-in capture test passed separately and produced
  30 images. Spot checks covered the dark desktop shell, light phone shell and tablet sign-in.
  These tests use fixtures. Live admin sign-in, authenticated shell behavior, logout and
  screen reader output remain open. The Windows desktop automation helper failed to start.
- **Linux (item 4).** Ubuntu on WSL2 has WSLg, but only the Windows Flutter installation
  was on PATH. pkg-config could not find GTK 3 or libsecret. The Linux build and session
  checks remain open.
- **Android (items 3 and 6).** The Google APIs API 35 `axon-c5` emulator had repeated
  system service timeouts. After networking recovered, `app/tool/android-dev.ps1` passed,
  confirming the hosts entry and user CA installation. The development smoke APK built,
  installed and launched. The test failed at `app/integration_test/smoke_test.dart:42`
  after 2 minutes 25 seconds. Neither `SignInScreen` nor `AppShell` appeared in 20 polls.
  The emulator could ping axongw.local and the Windows API probe returned OIDC. Neither
  proved Android TLS succeeded. See the retest below for the cause.
- **Android retest (2026-12-28, 1de6068 plus an uncommitted smoke test change).** The smoke test
  passed on `axon-c5` and on Windows. An instrumented run reached the sign-in screen after 24
  polls, but the test allowed only 20. The emulator was overloaded after boot (load average 20 to
  40 on 4 cores, mostly kernel time, with system apps not responding). The app itself was not slow:
  a new client read the auth configuration over TLS in about 0.5 seconds, which also proves the
  user CA and the Rust verifier work on Android. The test now waits up to 90 seconds, fails at once
  on a bootstrap error and names the state it stopped in. This closes the Android run of item 6
  without an API key. The Custom Tab flow and the phone checks (item 3), TalkBack (item 5) and API
  key sign-in remain open.

## Live verification (2026-12-28, 26b9920)

- **Windows and Linux OIDC (items 1 and 4).** Fresh admin sign-in through Zitadel reached
  the authenticated desktop shell on both platforms. Users appeared with zero pending
  accounts, so a nonzero badge remains unverified live. The sidebar clamped at 200 and
  480 px, reset to 248 px on double-click, and unpinned and pinned again. System, Light
  and Dark all worked. On both platforms the bridge reported `revoked` for the refresh
  token, the browser completed logout and axon returned to Sign in.
- **Desktop test scope.** Temporary Flutter integration tests used the real bridge and
  loopback callbacks. The launcher handed the URL to Playwright through a one-use loopback
  redirect. Default browser selection and the visible native window title remain unchecked.
  On Windows a separate run with the normal launcher confirmed Cancel. Dark persisted
  across two Windows processes and System was restored.
- **Windows local key (item 2).** A temporary loopback server on 44412 used the development
  vault key. The Flutter form rejected a mistyped key and accepted the real key, opening the
  admin shell. Switching back to the OIDC server on 44410 cleared the active session and
  showed Sign in. The test invoked the app controller for valid switches. The earlier
  same-dialog editing check remains open.
- **Linux setup (item 4).** Installed the checksum-verified Linux Flutter 3.50.1 SDK in
  `~/development/flutter` on Ubuntu 24.04 under WSL2. GTK 3.24.41 and libsecret 0.21.4
  were available through pkg-config. The Linux debug build including Cargokit passed.
  An isolated GNOME keyring passed store, lookup and clear through libsecret before the
  WSLg app test. The temporary workspace and keyring were removed.
- **Android (item 3).** On Google APIs API 35, Chrome Custom Tab admin sign-in returned
  to Home. The development header and bottom navigation appeared. More showed Users,
  Profile, theme controls and Sign out. The accessibility tree marked Home selected.
  At 420 dpi the bottom targets were 168 physical pixels high (64 dp), menu rows 126
  (48 dp) and theme segments 115 (about 44 dp). Logout returned to axon's sign-in screen.
- **Failed Android theme check.** With More open, switch from light System to Dark.
  Users, Profile and Sign out change to light text while the sheet stays white. Closing
  and reopening fixes contrast. Switching back to Light on the reopened dark sheet
  reproduces the inverse. See `app/lib/ui/shell/mobile_nav.dart` in `_showMore`, which
  captures the sheet background before the theme changes. System was restored.
  **Fixed after 26b9920:** the sheet and the desktop account menu, which kept its old colors in the
  same way, now read their colors from the current theme. Widget tests switch the theme in both
  directions with each one open and check its colors and text contrast. The fix has not been
  rechecked on the emulator.
- **Screen readers (item 5).** Narrator and TalkBack speech and reading order remain open.

## Live follow-up (2026-12-28, 26b9920 with the working-tree theme fixes)

- **Windows title and default browser.** The native window named `axon (dev)` belonged
  to the test process. Sign in used the production launcher. Chrome, the registered HTTPS
  handler, opened the callback page and the existing session signed in. The app's logout
  wait had ended by the time the operator reported selecting the account in Chrome.
- **Server URL editing.** In one Change dialog on Windows, the same text controller accepted
  edits after each error. The form rejected `http://axongw.local:44410` as insecure, reported
  `https://127.0.0.1:1` as unreachable and closed on saving `https://axongw.local:44410`.
- **Pending badge.** With one temporary pending development member, the admin API returned
  one and the live Windows shell displayed 1. The separate Playwright-assisted OIDC run
  completed logout with refresh-token revocation. Removing just the test member left zero
  pending members and no test owner record.
- **Regression suite.** All 30 shell, widget and theme tests passed.

## Live follow-up 2 (2026-12-28, 4b29d18 plus tooltip semantics fix)

- **Android More sheet theme recheck (item 3).** Signed in as `admin@axongw.dev` on the API 35
  `axon-c5` emulator running the updated APK (`4b29d18`). With the More sheet open, switching
  System (light) to Dark and back to Light updated the sheet background, title, dividers and rows
  immediately with clean contrast in both directions. Restored System.
- **TalkBack pass (item 5).** Enabled TalkBack on the emulator with verbose speech logging and
  verified verbatim `SpeechControllerImpl` announcements and keyboard traversal order:
  - Bottom navigation: `selected. Home Button`, `Tokens Button`, `Teams Button`, `More Button`.
  - More sheet: `Dialog`, `Close menu. Button`, `Users`, `Profile Button`, `selected. System`,
    `Light Button`, `Dark Button`, `Sign out Button`.
  - Sign-in screen (after completing Zitadel Custom Tab logout back to Sign in):
    `selected. System Button`, `Light Button`, `Dark Button`, `Change Button`, `Sign in Button`.
  - Restored TalkBack off and reset its developer logging/overlay settings.
- **Windows UIA/MSAA check and Narrator fix (item 5).** Live `IAccessible` inspection on Windows
  (`axon (dev)`) caught duplicate names on `ThemeSwitcher` (`System. System`, `Light. Light`,
  `Dark. Dark`) and tooltip leakage onto sidebar landmarks because `Tooltip` defaults to
  `excludeFromSemantics: false`. Added `excludeFromSemantics: true` in
  `app/lib/ui/widgets/theme_switcher.dart`, `app/lib/ui/shell/sidebar.dart`, and
  `app/lib/ui/widgets/status_badge.dart` (`AxonEnvMark`), extended
  `controls_have_one_semantics_label` in `app/test/shell_test.dart` to reject any node carrying
  both a semantics label and a tooltip, verified all 67 Flutter tests and `flutter analyze` pass,
  rebuilt the Windows debug app, and re-checked the live Windows `IAccessible` tree
  (`development`, `Theme` -> `System` [`Selected=True`], `Light`, `Dark`, `axon`, `Server`,
  `https://axongw.local:44410`, `Change`, `Use your organization account to continue.`, `Sign in`).
  An audible Windows Narrator pass (especially across the authenticated desktop shell and narrow
  More sheet) remains the only open human check in C5.

## Retest (2026-12-29, a4d5084)

Both Windows automation entry points failed to start the helper with OS error 2.
The Windows smoke test passed. Item 5 remains open for audible Narrator output.

## Retest (2027-01-02, b82ee01)

The Windows and Android smoke tests passed against the isolated G5 server.
See the [C6 results](2026-12-28-c6-flutter-screens-verification.md) for the
Android retry. Audible Narrator output remains open for item 5.
