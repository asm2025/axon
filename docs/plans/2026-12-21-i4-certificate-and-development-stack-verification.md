# I4 verification (human checks)

## Dev certificate trust, hosts entry, and trusted Zitadel discovery (I4 exit)

- **Item:** from a fresh Windows machine, following the README yields a trusted `https://axongw.local:44400/.well-known/openid-configuration`, Zitadel sign-in for both seed users, and a populated `local.toml`:
  1. As Administrator, add `127.0.0.1 axongw.local` to the system hosts file (`C:\Windows\System32\drivers\etc\hosts`).
  2. In an elevated terminal, run `./cert.ps1 setup` (or `./cert.sh setup` in Git Bash) so `axon-dev-ca.crt` is in the Windows Root store.
  3. Run `./compose.sh up`, then in `backend/` run `cargo xtask zitadel-bootstrap`.
  4. Open `https://axongw.local:44400/.well-known/openid-configuration` in a browser: TLS is trusted and the JSON has `"issuer":"https://axongw.local:44400"`. Without `--cacert`, the same endpoint answers over trusted TLS with `curl.exe --ssl-revoke-best-effort https://axongw.local:44400/.well-known/openid-configuration` or `Invoke-RestMethod https://axongw.local:44400/.well-known/openid-configuration` on Windows (Schannel `curl.exe` otherwise fails with `CRYPT_E_NO_REVOCATION_CHECK` because the dev CA publishes no CRL), and with bare `curl` on Linux, macOS, or WSL after running `./cert.sh trust` inside WSL.
  5. Check `backend/config/local.toml` has `auth.oidc.issuer = "https://axongw.local:44400"`, `audiences` holding the project id, `web_client_id`, `app_client_id`, `cli_client_id`, and `auth.bootstrap.admin_email = "admin@axongw.dev"`. It has no `scopes` key: Zitadel puts the project id in the access token `aud` by default, so `default.toml`'s scope list applies (Step 0 of the I4 plan).
  6. Sign into `https://axongw.local:44400/ui/console` as `admin@axongw.dev` with the initial password `P@$$w0rd`; Zitadel prompts for a password change at first sign-in. Verify that `member@axongw.dev` can sign in with the same initial password (an instance bootstrapped before 2026-12-27 keeps `AxonDevMember1!`).
  7. Note for device sign-in: Zitadel's `/oauth/v2/device_authorization` returns `verification_uri` `https://axongw.local:44400/device`, which redirects to `/ui/login/device`; the Login V2 device page is at `https://axongw.local:44400/ui/v2/login/device`. Both routes go through `axon-nginx-infra` on 44400.
- **Why an agent cannot:** it needs the elevated hosts-file edit and root-store trust on a developer's Windows machine, and a person signing in through the browser.
- **Trigger:** 03 I4 exit.

- **Partial (2026-12-26).** On the existing Windows install, doctor passed the hosts, certificate, discovery and bootstrap checks. Chrome showed the expected issuer. The existing admin session and a fresh member login both reached the Zitadel console. The admin profile was reselected. The local issuer and admin email matched, all three client IDs and the audience were present, and there was no scopes override. Windows curl 8.22.0 (Schannel) failed with CRYPT_E_NO_REVOCATION_CHECK. The same request with --ssl-revoke-best-effort returned the expected issuer without --cacert. A fresh Windows setup and first password change remain untested.

- **Retest (2026-12-26, b6e7706).** All 15 doctor checks passed. Chrome, Invoke-RestMethod and the revised Windows curl command with `--ssl-revoke-best-effort` returned the expected issuer without a CA override. Plain Schannel curl still reported the documented revocation error. The existing Windows installation has one matching root and the shell is unelevated. Fresh setup, initial password change and elevated CA replacement remain open.

- **Retest (2026-12-27, f5d11f5).** All 15 development doctor checks passed. Chrome, Invoke-RestMethod and Schannel curl with `--ssl-revoke-best-effort` returned the expected issuer. The local issuer, admin email, audience and three clients passed inspection, with no scopes override. LocalMachine Root held one matching CA. A fresh Chrome session signed the member into axon. This existing installation still leaves first setup, password change and elevated trust replacement open.

- **Retest (2026-12-28, 1de6068).** All 16 development doctor checks passed. Invoke-RestMethod
  and Schannel curl with `--ssl-revoke-best-effort` returned the expected issuer without a CA
  override. The local issuer and admin email matched, doctor confirmed the audience and client IDs,
  and there was no scopes override. LocalMachine Root contained one matching CA. This existing,
  unelevated installation leaves fresh setup, first password change and elevated trust replacement
  open. Browser sign-in was not repeated.

- **Retest (2026-12-28, fdc6023).** All 16 development doctor checks passed. Both
  Invoke-RestMethod and Schannel curl with `--ssl-revoke-best-effort` returned the expected
  issuer. LocalMachine Root had one matching CA. The local issuer and admin email matched,
  with no scopes override. This existing Windows session was unelevated. Fresh setup,
  the first password change and elevated trust replacement remain open.

## Unblocked F6 and F7 live checks (triggers: 03 I4 done)

- **Item:** run the checks recorded in [2026-12-13-f6-api-server-and-worker-verification-done.md](2026-12-13-f6-api-server-and-worker-verification-done.md) ("The API and the worker against the dev stack": `axon serve` accepting a Zitadel access token on `https://axongw.local:44410/api/v1/me`, `/docs` OAuth2 sign-in with `axon-web`, and the worker `/health` and `/ready` on 44411) and [2026-12-20-f7-client-verification-done.md](2026-12-20-f7-client-verification-done.md) (device flow with `axon-cli`, JWT `aud` holding the project id, `/api/v1/me` accepting it, and refresh token rotation). For F7, the `aud` holds the project id with the default scopes; `local.toml` sets no `auth.oidc.scopes` key, so the parenthetical "(Zitadel's aud scope in `auth.oidc.scopes`)" in that file is superseded by I4 Step 0.
- **Why an agent cannot:** it needs the vault, the trusted certificate and hosts entry, Zitadel running, and a person approving the device code and signing in.
- **Trigger:** 03 I4 done (dev stack running and `local.toml` written).

- **Resolved (2026-12-26).** F6 and F7 passed. See the linked results above.

## Trust on this Windows machine

The 2026-12-27 retest at `163cf33` found one matching root. The certificate, trust, hosts,
identity and bootstrap doctor checks all passed. The shell was still unelevated.

- **Item:** in an elevated terminal, run `./cert.ps1 trust` twice; `certutil -store Root "Axon Development CA"` shows exactly one `Axon Development CA` entry. Run `./cert.ps1 setup -Force`, then check the Root store again: it still holds exactly one entry, the newly generated CA (not the previous one).
- **Why an agent cannot:** adding a certificate to the machine Root store requires an elevated Windows terminal.
- **Trigger:** 03 I4 exit, on a Windows machine.
- **Partial (2026-12-26).** LocalMachine Root contained exactly one Axon Development CA. This shell was unelevated. Repeated installation and forced replacement remain open.

## Retest (2026-12-29, a4d5084)

All 16 development doctor checks passed. Invoke-RestMethod and Schannel curl with
`--ssl-revoke-best-effort` returned the expected issuer without a CA override. The local
configuration contained the expected issuer and admin email, with no scopes override.
LocalMachine Root held one matching CA. This is an existing, unelevated installation.
Fresh setup, the first password change, repeated trust and elevated CA replacement remain open.

## Retest (2026-12-31, 148dbac)

Development doctor passed 15 of 16 checks. Only the migration checksum differed after G2.
Invoke-RestMethod and Schannel curl with `--ssl-revoke-best-effort` returned the expected
issuer without a CA override. The local issuer and admin email matched, with no scopes
override. LocalMachine Root held one matching CA. This existing, unelevated installation
leaves fresh setup, initial password change, repeated trust and CA replacement open.

## After the development reset (2026-12-31, 148dbac)

All 16 development doctor checks passed, including migration 1. Invoke-RestMethod and
Schannel curl with `--ssl-revoke-best-effort` returned the expected issuer. The local
issuer and admin email matched, with no scopes override. LocalMachine Root contained
one matching CA. Both seeded users signed in through Chrome. This existing Windows
session was unelevated. Fresh setup, the first password change, repeated trust and
forced CA replacement remain open.

## Retest (2027-01-02, b82ee01)

Development doctor passed 15 of 16 checks. Only migration 1 differed after G5.
Chrome, Invoke-RestMethod and Schannel curl with `--ssl-revoke-best-effort` returned the
expected issuer. LocalMachine Root contained one matching CA. The local issuer and
admin email matched, with no scopes override. This existing, unelevated installation
leaves fresh setup, first password change, repeated trust and CA replacement open.

## After the development reset (2027-01-02, b82ee01)

All 16 doctor checks passed after `cargo serve` applied migration 1. The API
returned ready in OIDC mode. Fresh installation, the initial password change
and elevated trust checks remain open.
