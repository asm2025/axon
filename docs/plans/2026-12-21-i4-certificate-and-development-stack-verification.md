# I4 verification (human checks)

## Dev certificate trust, hosts entry, and trusted Zitadel discovery (I4 exit)

- **Item:** from a fresh Windows machine, following the README yields a trusted `https://axon.local:44400/.well-known/openid-configuration`, Zitadel sign-in for both seed users, and a populated `local.toml`:
  1. As Administrator, add `127.0.0.1 axon.local` and `::1 axon.local` to the system hosts file (`C:\Windows\System32\drivers\etc\hosts`).
  2. In an elevated terminal, run `./cert.ps1 setup` (or `./cert.sh setup` in Git Bash) so `axon-dev-ca.crt` is in the Windows Root store.
  3. Run `./compose.sh up`, then in `backend/` run `cargo xtask zitadel-bootstrap`.
  4. Open `https://axon.local:44400/.well-known/openid-configuration` in a browser: TLS is trusted and the JSON has `"issuer":"https://axon.local:44400"`. `curl https://axon.local:44400/.well-known/openid-configuration` without `--cacert` answers the same after the CA is trusted and the hosts entry exists.
  5. Check `backend/config/local.toml` has `auth.oidc.issuer = "https://axon.local:44400"`, `audiences` holding the project id, `web_client_id`, `app_client_id`, `cli_client_id`, and `auth.bootstrap.admin_email = "admin@axon.local"`. It has no `scopes` key: Zitadel v4.22.1 puts the project id in the access token `aud` by default, so `default.toml`'s scope list applies (Step 0 of the I4 plan).
  6. Sign into `https://axon.local:44400/ui/console` as `admin@axon.local` with the initial password `AxonDevAdmin1!`; Zitadel prompts for a password change at first sign-in. Verify `member@axon.local` with `AxonDevMember1!` can sign in too.
  7. Note for device sign-in: Zitadel's `/oauth/v2/device_authorization` returns `verification_uri` `https://axon.local:44400/device`, which redirects to `/ui/login/device`; the Login V2 device page is at `https://axon.local:44400/ui/v2/login/device`. Both routes go through `axon-nginx-infra` on 44400.
- **Why an agent cannot:** it needs the elevated hosts-file edit and root-store trust on a developer's Windows machine, and a person signing in through the browser.
- **Trigger:** 03 I4 exit.

## Unblocked F6 and F7 live checks (triggers: 03 I4 done)

- **Item:** run the checks recorded in [2026-12-13-f6-api-server-and-worker-verification.md](2026-12-13-f6-api-server-and-worker-verification.md) ("The API and the worker against the dev stack": `axon serve` accepting a Zitadel access token on `https://axon.local:44410/api/v1/me`, `/docs` OAuth2 sign-in with `axon-web`, and the worker `/health` and `/ready` on 44411) and [2026-12-20-f7-client-verification.md](2026-12-20-f7-client-verification.md) (device flow with `axon-cli`, JWT `aud` holding the project id, `/api/v1/me` accepting it, and refresh token rotation). For F7, the `aud` holds the project id with the default scopes; `local.toml` sets no `auth.oidc.scopes` key, so the parenthetical "(Zitadel's aud scope in `auth.oidc.scopes`)" in that file is superseded by I4 Step 0.
- **Why an agent cannot:** it needs the vault, the trusted certificate and hosts entry, Zitadel running, and a person approving the device code and signing in.
- **Trigger:** 03 I4 done (dev stack running and `local.toml` written).

## Trust on this Windows machine

- **Item:** in an elevated terminal, run `./cert.ps1 trust` twice; `certutil -store Root "Axon Development CA"` shows exactly one `Axon Development CA` entry. Run `./cert.ps1 setup -Force`, then check the Root store again: it still holds exactly one entry, the newly generated CA (not the previous one).
- **Why an agent cannot:** adding a certificate to the machine Root store requires an elevated Windows terminal.
- **Trigger:** 03 I4 exit, on a Windows machine.
