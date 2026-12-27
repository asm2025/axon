# C4 CLI shell verification complete (2026-12-27)

Human checks for [C4: CLI shell](2026-12-26-c4-cli-shell.md). An agent cannot do them because they need a person to sign in at Zitadel, look at a real console, or confirm entries in Windows Credential Manager. The trigger for every item is the C4 exit.

`cargo cli` works only in `backend/`, so every command below runs there.

1. **OIDC device login and Credential Manager.** Run `cargo cli login --server https://axongw.local:44410` against the development stack, approve the code, and confirm that login succeeds and that two `axon` entries named after the server URL are in Credential Manager. Why an agent cannot do it: it needs a person to sign in at Zitadel, and it proves that Zitadel's real token sizes fit the 2560-byte Credential Manager cap. Run it on Zitadel `v4.23.2`; it then also settles "Device sign-in" in `2026-12-26-zitadel-v4-23-2-upgrade-verification-deferred.md`. Trigger: the C4 exit.

2. **Status, identity and gateway tokens.** With the session from item 1, run `cargo cli status`, `cargo cli whoami`, and `cargo cli tokens create ci > '../!tmp/ci-token.txt'` (quoted, because Bash expands `!`; the path leads to the git-ignored `!tmp/` of the repository root, and the file holds only the token). See the token in `cargo cli tokens list` and in `GET /api/v1/tokens`, revoke it, and delete the file. Why an agent cannot do it: it needs the live session of item 1 and a person to check the real server and token list. Trigger: the C4 exit.

3. **Sign-out.** With the session from item 1, run `cargo cli logout` and confirm that it reports the refresh token as revoked, that `cargo cli whoami` reports not signed in, and that the entries are gone from Credential Manager. Why an agent cannot do it: it needs the live session of item 1 and a person to inspect Credential Manager. Trigger: the C4 exit.

4. **Hidden prompt.** With `auth.mode = "api_key"`, run `cargo cli login` in a real console and confirm that no key is shown while it is typed or pasted. Why an agent cannot do it: it needs a person at a console and the local key. Trigger: the C4 exit.

5. **Colors.** Run `cargo cli status` in Windows Terminal and in a plain `conhost` window, and confirm that the accent and glyphs appear with no raw escape codes, and that `NO_COLOR=1` removes color. Why an agent cannot do it: it needs a person to look at the real console. Trigger: the C4 exit.

## Partial run on 2026-12-27 (f5d11f5)

- **Items 1–3.** Against development Zitadel v4.23.2, `cargo cli login --no-browser` printed a user code and the expected device URL. Chrome followed it to `/ui/login/device` and showed the User Code form. The run stopped before approval. With `AXON_SERVER` set to the development API, status reported healthy, ready, OIDC and signed out. `whoami` reported “not signed in”. Credential storage, authenticated identity, token operations and logout remain open.
- **Item 4.** With a temporary local API in `api_key` mode, the Windows pseudo-terminal echoed no characters when given a dummy value. The server rejected the invalid key as expected. A visual check in a native console remains open.
- **Item 5.** The pseudo-terminal emitted green and dim formatting with `NO_COLOR` unset and `COLORTERM=truecolor`. With `NO_COLOR=1` the status text retained the filled and hollow circles without color sequences. Visual checks in Windows Terminal and plain conhost remain open.

## Items 1–3 passed on 2026-12-27

1. Ran the debug CLI with `login --no-browser` and approved the displayed code as the seeded member
   at `/ui/v2/login/device` on Zitadel v4.23.2. Login succeeded. Windows Credential Manager listed
   two targets for the development server. The advertised `/device` route opened the older login form.
2. Status showed the active member, healthy and ready. `whoami` returned the member identity.
   Created a uniquely named CI token, checked that only the token and newline reached the temporary
   file, then deleted the file. Both the CLI list and the web client's live `GET /api/v1/tokens`
   showed the token. Revocation removed it from the list.
3. Logout reported refresh-token revocation. `whoami` reported “not signed in” and the two targets
   were gone. The native console checks in items 4 and 5 remain open.

## Console retest on 2026-12-27 (163cf33)

The debug CLI in a Windows pseudo-terminal showed green filled circles for both probes and a dim
hollow circle for signed-out status. With `NO_COLOR=1`, the same glyphs appeared without formatting.
A loopback test server advertised `api_key` mode and rejected dummy input with HTTP 401. The prompt
echoed no input. Native console rendering and pasting still need visual confirmation.

## Items 4 and 5 passed on 2026-12-27

4. The user confirmed that the API key prompt hid typed and pasted dummy input in Windows
   Terminal and plain conhost. The loopback test server returned HTTP 401 as expected.
5. In both consoles, the user confirmed green health and readiness indicators in the first run
   and uncolored output with `NO_COLOR=1`. The filled and hollow circles remained visible,
   with no raw escape codes in the output.
