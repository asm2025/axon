# Zitadel v4.23.2 upgrade verification deferred (human checks waiting on an outside condition)

## Forced password change

- **Item:** on a fresh instance, sign in as `admin@axongw.dev` with the initial password. Zitadel asks
  for a new password, and the change completes and signs in. Step 5 already checked the form's eye
  buttons.
- **Why an agent cannot:** it needs a new development volume, which deletes local data, and a person to
  choose the new password.
- **Trigger:** the next time the development volume is reset, or the fresh-machine entry in the
  [I4 verification file](2026-12-21-i4-certificate-and-development-stack-verification.md), whichever
  comes first.

## Device sign-in

- **Item:** approve a device code against `v4.23.2`, whose login changed its device action, and confirm
  that `/api/v1/me` accepts the token.
- **Why an agent cannot:** a person approves the code.
- **Trigger:** the C4 exit. Item 1 of the C4 verification list (`cargo cli login`) settles this entry
  when it runs on `v4.23.2`.

- **Partial (2026-12-27).** The CLI received a code and Chrome reached the User Code form on
  v4.23.2. Device approval and the authenticated request to `/api/v1/me` remain open.

- **Resolved (2026-12-27).** Approved the CLI device code in Chromium on the v4.23.2 Login V2
  device page. The CLI signed in, and `whoami` returned the seeded member from `/api/v1/me`.
  Logout revoked the refresh token. The fresh-instance password change remains open.
