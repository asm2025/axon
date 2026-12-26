# C2 verification (human checks)

These are the live checks for the C2 exit. They need the development stack, the Zitadel console, the
unpacked development vault and a real browser, so an agent cannot do them.

## Native Vite dev server (`oidc` mode)

- **Item:** with `./compose.sh up`, `cargo serve` in `backend/`, and `pnpm dev` in `web/`, open
  `https://axongw.local:44415` and sign in as `admin@axongw.dev` through Zitadel. Confirm that you land
  in the shell, that reloading the page restores the session through the `prompt=none` redirect
  without returning to `/sign-in`, that DevTools shows `localStorage` holds only `axon.theme` and
  `sessionStorage` holds no access or refresh tokens, and that signing out completes through Zitadel.
  Then click Sign in, press the browser's Back button on the Zitadel login page, and confirm that the
  sign-in button is there again, with no error message.
- **Why an agent cannot:** it needs the running dev stack, Zitadel sign-in credentials and manual
  browser inspection of storage.
- **Trigger:** C2 exit.
- **Resolved:** 2026-12-26: the user confirmed the check is done.

## Refresh-token rotation (`oidc` mode)

- **Item:** in the Zitadel console's default settings, note the OIDC access token lifetime and set it
  to a few minutes, then sign in again as `admin@axongw.dev`. After the token expires, switch to
  another tab and back so the pending count is fetched again. Confirm in DevTools that the API answers
  `401`, that Zitadel's token endpoint receives one `POST` with `grant_type=refresh_token` returning a
  different `refresh_token`, and that the request is retried successfully without returning to
  `/sign-in`. Let the token expire a second time and repeat to prove the rotated token was kept. Then
  restore the original lifetime.
- **Why an agent cannot:** it needs the Zitadel console and a live rotated refresh-token flow
  observed in a real browser.
- **Trigger:** C2 exit (the `oidc-client-ts` risk check of contract 04).
- **Resolved:** 2026-12-26: the user confirmed the check is done.

## Docker build (`oidc` mode)

- **Item:** stop the Vite dev server and `cargo serve` first, because the app profile uses their
  ports. With `./compose.sh build` and `./compose.sh up --app`, open `https://axongw.local:44415`,
  repeat Zitadel sign-in, reload and sign-out, and confirm zero CSP or console errors in DevTools and
  that the self-hosted WOFF2 fonts load from `'self'`.
- **Why an agent cannot:** it needs the built image served behind the development TLS front door with
  a real browser and Zitadel.
- **Trigger:** C2 exit.
- **Resolved:** 2026-12-26: the user confirmed the check is done.

## `api_key` mode

- **Item:** run the server with `AXON__AUTH__MODE=api_key`, confirm a mistyped key shows the wrong-key
  message with `unauthenticated` and a request id, confirm the vault key from
  `!ref/vault/development/axon.env` signs in and lands in the shell, confirm the key is stored in
  `sessionStorage` only (not `localStorage`), survives a tab reload, and clears on sign-out.
- **Why an agent cannot:** it needs the vault's real local key and manual browser storage inspection.
- **Trigger:** C2 exit.
- **Resolved:** 2026-12-26: the user confirmed the check is done.

## Responsive shell and theming

- **Item:** in a browser, verify the desktop 248 px sidebar, the `<960 px` 64 px rail with tooltips,
  and the `<600 px` bottom bar plus More sheet down to 360 px wide; then switch System, Light and Dark
  and confirm there is zero theme flash on reload.
- **Why an agent cannot:** it needs visual inspection at real viewport sizes and pointer types.
- **Trigger:** C2 exit.
- **Resolved:** 2026-12-26: the user confirmed the check is done.

## Expired session and sign-out after the C2 review fixes (`oidc` mode)

**Automated coverage (2026-12-26).** All 16 tests in `web/src/App.test.tsx` passed, including the expired-session alert, return path and sign-out state. The live browser check is tracked separately below.

- **Item:** sign in as `admin@axongw.dev` and open `/teams`. In the Zitadel console, terminate that
  user's session and shorten the access token lifetime, wait for the token to expire, then switch to
  another tab and back. Confirm that the browser stays on axon, that the sign-in screen says "Your
  session is not valid. Sign in again." with `unauthenticated`, and that signing in returns to
  `/teams`. Then click Sign out and confirm that "Signing out…" shows, with no Sign in button, until
  Zitadel's sign-out page takes over. Restore the original lifetime.
- **Why an agent cannot:** it needs the Zitadel console, sign-in credentials and a real browser
  session.
- **Trigger:** before 04 C3 starts.
- **Inconclusive live run (2026-12-26).** Chrome reached `/teams` as Axon Admin with the access lifetime temporarily set to 0.025 hours (90 seconds). The original 12 hours was restored and verified on reload before console logout. After the 60-second JWT allowance elapsed, switching tabs still showed Teams. The app proxy recorded only the original pending-count request, so this did not exercise the rejected refresh. The Docker web image was built at 08:45 UTC, before fix `0f25f48` at 11:37 UTC. Repeat with the rebuilt client and a fresh admin sign-in.
- **Retest (2026-12-26, b6e7706).** All 69 tests across `src/App.test.tsx`, `src/components/shell` and `src/auth` passed. These cover the changed shell and authentication logic independently of the live expiry check.
- **Live retest (2026-12-26, b6e7706).** The rebuilt shell showed the resize handle, account menu and
  one pending user on `/teams`. With a 90-second access lifetime, Chrome obtained a fresh admin session.
  Restored 12 hours, verified it after reload, then signed the admin out of the console. After expiry
  plus the 60-second allowance, switching Chrome tabs under automation left Teams visible. Through
  15:17 UTC the app proxy showed only the initial admin users request at 15:11:38 UTC (200). No
  refetch was observed, so the rejected refresh, alert, return path and transient sign-out state
  remain unverified. Repeat the tab switch with browser automation detached before reloading.
- **After browser handoff (2026-12-26).** At 15:21:25 UTC the pending-count request returned
  401, the token endpoint returned 200 and the retry returned 200. Console logout did not force
  the rejected refresh needed for this check. Chrome later showed the admin on Teams and Home
  in separate tabs. Manual navigation after sign-in makes the automatic return path inconclusive.
- **Isolated expiry attempt (2026-12-26).** To test rejection independently of console logout,
  issued a new admin session on `/teams` at 15:25:01 UTC with a 36-second access token, a 108-second
  maximum refresh lifetime and a 54-second idle lifetime. Restored and rechecked the original
  values (12 hours, 90 days and 30 days) immediately afterward. With automation attached, switching
  tabs produced no second pending-count request through 15:27:13 UTC. The result is still open.
- **Resolved (2026-12-26, b6e7706).** With automation detached at 15:29:05 UTC, the pending-count
  request returned 401 and Zitadel rejected the refresh with 400. The user's screenshots showed
  “Your session is not valid. Sign in again.” with `unauthenticated` in axon, then Teams after
  signing in. At 15:29:39 UTC the token exchange, `/api/v1/me` and pending-count request all
  returned 200. Chrome confirmed the same test tab was back on `/teams` as Axon Admin.
  Signing out from the account menu displayed “Signing out…” with no Sign in button. At 15:30:37 UTC
  revocation returned 200 and Zitadel's end-session endpoint returned 302. Sign in was available
  again on `/sign-in` after the redirect. The original token lifetimes were restored and verified.
