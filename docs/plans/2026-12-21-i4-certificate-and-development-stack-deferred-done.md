# I4 deferred (agent work for a later phase)

## `docs/scripts.md`: p11-kit anchors and Firefox NSS profiles

- **Item:** `docs/scripts.md` explains that p11-kit's `trust anchor --store` keeps an older Axon CA after `./cert.sh setup --force`, and how to remove it (`trust anchor --remove`), plus how Firefox profiles with their own NSS store trust the CA.
- **Why not now:** `docs/scripts.md` is I8's file.
- **Trigger:** I8.
- **Resolved:** I8 Task 3 (2026-12-25): `docs/scripts.md` has the p11-kit and Firefox trust-store notes under `cert`.

## `README.md`: seed credentials and hosts entry

- **Item:** `README.md` carries the seed credentials (`admin@axon.local` / `AxonDevAdmin1!`, changed at first sign-in; `member@axon.local` / `AxonDevMember1!`) and the hosts-entry step as recorded in `2026-12-21-i4-certificate-and-development-stack-verification.md`.
- **Why not now:** `README.md` is I8's file.
- **Trigger:** I8.
- **Resolved:** I8 Task 5 (2026-12-25): `README.md` carries both seed accounts and the hosts entry, checked against `2026-12-21-i4-certificate-and-development-stack-verification.md` and `docker/zitadel/steps.yaml`.
