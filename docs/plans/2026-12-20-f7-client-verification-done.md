# F7 verification (human checks)

## Device sign-in against the dev stack (resolved)

- **Item:** against the dev stack of 03 I4, a device flow with the CLI client id completes against Zitadel. The access token is a JWT whose `aud` holds the project id (Zitadel's aud scope in `auth.oidc.scopes`). `GET /api/v1/me` accepts it, and a refresh rotates the refresh token. A small `#[ignore]`d test or a scratch binary that drives `OidcClient::discover(…, ClientKind::Cli)` and `device`, run by hand, is enough. 04 C4's `axon login` repeats the check.
- **Why an agent cannot:** it needs the vault, the certificate, the hosts entry, Zitadel and a person approving the code.
- **Trigger:** 03 I4 done.

- **Resolved (2026-12-26).** A PowerShell device client used the configured CLI client ID and default scopes. Chrome followed /device to the legacy login. Login V2 at /ui/v2/login/device accepted the same code with the existing admin session. The JWT audience included the project ID, GET /api/v1/me returned 200, and refreshing returned a different refresh token. Revocation of the new refresh token returned 200. This tested the live protocol independently of the Rust client.
