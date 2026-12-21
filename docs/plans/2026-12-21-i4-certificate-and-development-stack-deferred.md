# I4 deferred (agent work for a later phase)

## `docs/scripts.md`: p11-kit anchors and Firefox NSS profiles

- **Item:** `docs/scripts.md` explains that p11-kit's `trust anchor --store` keeps an older Axon CA after `./cert.sh setup --force`, and how to remove it (`trust anchor --remove`), plus how Firefox profiles with their own NSS store trust the CA.
- **Why not now:** `docs/scripts.md` is I8's file.
- **Trigger:** I8.

## `README.md`: seed credentials and hosts entry

- **Item:** `README.md` carries the seed credentials (`admin@axon.local` / `AxonDevAdmin1!`, changed at first sign-in; `member@axon.local` / `AxonDevMember1!`) and the hosts-entry step as recorded in `2026-12-21-i4-certificate-and-development-stack-verification.md`.
- **Why not now:** `README.md` is I8's file.
- **Trigger:** I8.
