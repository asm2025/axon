# C2a verification (human checks)

The automated tests and the browser checks with mock data are done. These checks need real credentials,
the Zitadel console or a real device, so an agent cannot do them.

First rebuild and start the app, so that the browser gets the C2a client: `./compose.sh build`, then
`./compose.sh up --app`. Then run `./compose.sh restart` once and confirm with `./compose.sh ps` that
`axon-server` becomes healthy again: this also gives the container its new restart policy, which has not
been tried on a real stack.

**Restart passed (2026-12-26, b6e7706).** Ran the PowerShell equivalents of build, up with the app
profile, restart and ps. During startup the proxy returned 502. The server recovered automatically
with the `unless-stopped` policy and a restart count of one. A subsequent `ps` showed a healthy
server and API readiness returned `ok`. The bootstrap reported existing login branding.

## Full sign-in through the branded login

**Partial, with a readability issue (2026-12-26, b6e7706).** Chrome showed the Axon logo. For the
member, both light and dark runs exercised a wrong password, Show and Hide password, successful
sign-in to `/pending` and sign-out to `/sign-in`. For the admin, the existing session reached
`/teams`. After logout the password toggle worked and a wrong password produced the same warning
in both themes. Fresh successful admin password entry and sign-out in both themes remain open.

The 14 px warning “Could not create session for user” was readable in dark mode. In light mode
the amber text on pale yellow was difficult to read. Chrome reported `lab(62.7799 22.4197 86.1544)`
for the text. Its approximate sRGB contrast against even pure white is only 2.93:1.

- **Item:** open `https://axongw.local:44415` and sign in as `admin@axongw.dev`, then as
  `member@axongw.dev`. For each, enter a wrong password first and confirm that the error message is
  readable, use the password toggle, sign in, land in axon, and sign out. Do it once in the light and
  once in the dark theme.
- **Why an agent cannot:** it needs the account passwords and a real session.
- **Trigger:** before 04 C3 starts.

## Zitadel console with the organization's branding

**Partial (2026-12-26, b6e7706).** As admin, inspected Users, Filter, New and the empty create-user
form in light and dark modes. The list and form labels were legible. The organization's Current
Settings preview showed the Axon logo and dark background, but the actual console retained Zitadel
branding. New used a blue background in both modes (`#5469d4` in light and `#2073c4` in dark).
The expected red button was absent. Restored dark mode and created no users.

- **Item:** open the Zitadel console at `https://axongw.local:44400/ui/console` as `admin@axongw.dev`
  and confirm that lists, forms and buttons are readable in the light and dark themes. Zitadel applies
  the login branding to its console too. White text on a red button in the dark theme is a known limit
  (contract 03).
- **Why an agent cannot:** it needs an administrator session in the console.
- **Trigger:** before 04 C3 starts.

## Touch use on a real device

**Still open (2026-12-26).** No connected Android device was available through ADB. A physical
phone or tablet is still needed for the touch and home indicator checks.

- **Item:** on a phone or tablet that can reach the development stack, sign in and use the bottom bar,
  the More sheet, the theme switcher and Sign out. Confirm that every control is easy to hit, that the
  sheet closes by tapping outside it, and that nothing is hidden behind the device's home indicator.
- **Why an agent cannot:** it needs a physical touch device; the agent checked emulated ones only.
- **Trigger:** before 04 C3 starts.

## Admin sign-in follow-up (2026-12-26)

After the user completed sign-in, the tab previously at the branded admin password prompt showed
the Axon Admin home page. The separate Teams tab also showed the admin shell. A full admin login
and sign-out cycle in each theme remains open.

The [C2 follow-up](2026-12-26-c2-web-scaffold-sign-in-and-shell-verification-done.md) confirmed
admin reauthentication to Teams and sign-out through the account menu. The sign-in theme was
not recorded for this run, so the two-theme admin check remains open.
