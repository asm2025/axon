# Zitadel v4.22.1 to v4.23.2 upgrade deferred work

## Login session cookie secret

- **Issue:** `axon-zitadel-login` has no `ZITADEL_SESSION_COOKIE_SECRET`, so it derives its cookie key
  from the login client's token. Zitadel calls this fallback deprecated and will remove it in a future
  release. Without a secret, that login will report not ready.
- **Why not now:** the fallback still works in `v4.23.2`. The secret (at least 32 characters) needs its
  own vault file, because `zitadel.env` also holds the master key and the database passwords, which the
  login must not receive. That changes both twins of `vault` and `doctor`, their tests and Contract 03,
  and the user must repack `!ref/vault.7z` with its password.
- **Trigger:** the next plan that changes the Zitadel or Login V2 image tag.
