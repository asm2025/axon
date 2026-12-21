# I4 verification deferred (human checks waiting on an outside condition)

## Linux first run

- **Item:** on a Linux host whose user's UID differs from the Zitadel image's UID 1000, `./compose.sh up` writes `docker/zitadel/machinekey/axon-bootstrap.json` into the developer-owned bind-mounted folder, and `cargo xtask zitadel-bootstrap` reads it. If Zitadel is refused when writing the machine key, the fix (for example running `axon-zitadel` as the developer's UID) goes into the plan that picks this up.
- **Why an agent cannot:** there is no Linux host with a non-1000 developer user in this environment.
- **Trigger:** the first Linux developer machine, at the latest I8's README walk-through.

## Linux and macOS trust

- **Item:** `./cert.sh trust` on Debian/Ubuntu (with `update-ca-certificates` and NSS `certutil`), on a p11-kit distribution (`trust anchor --store`), and on macOS (System keychain) adds the CA, and Chrome trusts `https://axon.local:44400`.
- **Why an agent cannot:** there is no Linux or macOS machine here to check the OS root stores and NSS databases.
- **Trigger:** I8 (macOS) and the first Linux developer machine.
