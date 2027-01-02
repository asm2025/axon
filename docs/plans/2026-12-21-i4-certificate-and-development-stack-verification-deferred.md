# I4 verification deferred (human checks waiting on an outside condition)

## Linux first run

**Still deferred (2026-12-26).** Ubuntu 24.04.5 on WSL 2 runs the developer as UID 1000, matching Zitadel. Docker Desktop integration is also unavailable in this distribution. The different-UID bind mount case needs a suitable Linux host.

- **Item:** on a Linux host whose user's UID differs from the Zitadel image's UID 1000, `./compose.sh up` writes `docker/zitadel/machinekey/axon-bootstrap.json` into the developer-owned bind-mounted folder, and `cargo xtask zitadel-bootstrap` reads it. If Zitadel is refused when writing the machine key, the fix (for example running `axon-zitadel` as the developer's UID) goes into the plan that picks this up.
- **Why an agent cannot:** there is no Linux host with a non-1000 developer user in this environment.
- **Trigger:** the first Linux developer machine.

## Linux trust

**Partial (2026-12-26).** Ubuntu WSL curl initially failed with error 60. The Windows checkout had CRLF shell scripts, so the test used temporary LF copies of `cert.sh` and `scripts/lib/common.sh` with only the public CA certificate. Running `cert.sh trust` as root added one CA via `update-ca-certificates`. As the regular user, curl then returned the expected discovery issuer without a CA override. NSS certutil and Linux Chrome were absent. NSS, Chrome and the p11-kit distribution remain open.

- **Item:** `./cert.sh trust` on Debian/Ubuntu (with `update-ca-certificates` and NSS `certutil`) and on a p11-kit distribution (`trust anchor --store`) adds the CA, and Chrome trusts `https://axongw.local:44400`.
- **Why an agent cannot:** there is no Linux machine here to check the OS root stores and NSS databases.
- **Trigger:** the first Linux developer machine.

**Retest (2026-12-26, b6e7706).** Both checked-out shell scripts now pass `bash -n` directly in Ubuntu WSL. Plain curl returned the expected issuer using the installed CA. UID 1000, missing Docker integration and missing Linux Chrome, NSS certutil and p11-kit still limit the remaining checks.

**Retest (2026-12-27).** Ubuntu WSL curl returned the expected issuer over trusted TLS. The developer UID is 1000. Docker was unavailable, and NSS certutil, p11-kit trust and Google Chrome were absent.

**Retest (2027-01-02, b82ee01).** Ubuntu WSL curl returned the expected issuer
without a CA override. The user still has UID 1000. The `trust` command is now
installed, but Google Chrome and NSS certutil were absent. The separate p11-kit
distribution check remains open.

## macOS trust

- **Item:** `./cert.sh trust` on macOS (System keychain) adds the CA, and Chrome trusts `https://axongw.local:44400`.
- **Why an agent cannot:** there is no macOS machine here to check the System keychain.
- **Trigger:** a macOS machine is available.
