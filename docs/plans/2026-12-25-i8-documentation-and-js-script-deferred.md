# I8 deferred (agent work for a later phase)

## Master key rotation text

- **Item:** `docs/deployment.md` and `docs/security.md` say never to remove an old master key version, because the re-wrap task does not exist yet. When the re-wrap task lands, update both to say that older versions can be removed only after the task has re-sealed every stored value and no backup made before that point is kept, because such a backup still needs the older version.
- **Why not now:** this server has no re-wrap task yet.
- **Trigger:** the contract 05 plan that adds the re-wrap task.
- **Resolved (G3, 2026-12-31):** `docs/deployment.md` (`Rotating secrets -> Master key`) and `docs/security.md` (`Credentials -> Master keys`) now document `secrets_rewrap`, waiting for `remaining=0`, and keeping a version available while a backup made before that point is kept.

## Rollback without a restore

- **Item:** after an upgrade that adds a migration, the previous release does not start on the new schema (`VersionMissing`), so a rollback needs the backup. Decide whether `axon-data` sets `ignore_missing`, and update `docs/deployment.md`.
- **Why not now:** there is one migration and no release, and it changes server code.
- **Trigger:** the contract that makes the first release.
