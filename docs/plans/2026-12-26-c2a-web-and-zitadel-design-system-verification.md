# C2a verification (human checks)

The automated tests and the browser checks with mock data are done. These checks need real credentials,
the Zitadel console or a real device, so an agent cannot do them.

First rebuild and start the app, so that the browser gets the C2a client: `./compose.sh build`, then
`./compose.sh up --app`. Then run `./compose.sh restart` once and confirm with `./compose.sh ps` that
`axon-server` becomes healthy again: this also gives the container its new restart policy, which has not
been tried on a real stack.

## Full sign-in through the branded login

- **Item:** open `https://axongw.local:44415` and sign in as `admin@axongw.dev`, then as
  `member@axongw.dev`. For each, enter a wrong password first and confirm that the error message is
  readable, use the password toggle, sign in, land in axon, and sign out. Do it once in the light and
  once in the dark theme.
- **Why an agent cannot:** it needs the account passwords and a real session.
- **Trigger:** before 04 C3 starts.

## Zitadel console with the organization's branding

- **Item:** open the Zitadel console at `https://axongw.local:44400/ui/console` as `admin@axongw.dev`
  and confirm that lists, forms and buttons are readable in the light and dark themes. Zitadel applies
  the login branding to its console too. White text on a red button in the dark theme is a known limit
  (contract 03).
- **Why an agent cannot:** it needs an administrator session in the console.
- **Trigger:** before 04 C3 starts.

## Touch use on a real device

- **Item:** on a phone or tablet that can reach the development stack, sign in and use the bottom bar,
  the More sheet, the theme switcher and Sign out. Confirm that every control is easy to hit, that the
  sheet closes by tapping outside it, and that nothing is hidden behind the device's home indicator.
- **Why an agent cannot:** it needs a physical touch device; the agent checked emulated ones only.
- **Trigger:** before 04 C3 starts.
