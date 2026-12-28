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
