# F7 verification (human checks)

## Device sign-in against the dev stack

- **Item:** against the dev stack of 03 I4, a device flow with the CLI client id completes against Zitadel. The access token is a JWT whose `aud` holds the project id (Zitadel's aud scope in `auth.oidc.scopes`). `GET /api/v1/me` accepts it, and a refresh rotates the refresh token. A small `#[ignore]`d test or a scratch binary that drives `OidcClient::discover(…, ClientKind::Cli)` and `device`, run by hand, is enough. 04 C4's `axon login` repeats the check.
- **Why an agent cannot:** it needs the vault, the certificate, the hosts entry, Zitadel and a person approving the code.
- **Trigger:** 03 I4 done.
