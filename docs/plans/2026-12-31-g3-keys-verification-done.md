# G3: Keys — Human Verification

Checks that need a running development stack, seeded accounts, a real device, or a person's consent or senses. Each entry names why an agent cannot do it and its trigger. All entries trigger at the **G3 exit**.

## 1. Recreate the local development database

`backend/crates/data/migrations/0001_InitialSchema.sql` changed in place (`providers`, `provider_credentials`, its partial unique default index and composite unique key, and the five new `audit_log` kinds). An existing local `development` database has the old schema, so recreate it before restarting the stack.

- **Check:** With explicit user consent, run `./db.sh drop development` (it deletes the local development data), then start the stack with `./compose.sh up development` (or the user's usual development start) and confirm that the migration applies and `/ready` answers.
- **Why an agent cannot:** It deletes local data, and the repository rules require explicit consent before `db drop`.
- **Trigger:** G3 exit.
- **Result:** Resolved on 2027-01-01 during the [G4 database verification](2027-01-01-g4-routing-and-catalog-verification-done.md). After the user recreated the development database and started the server, the applied migration checksum matched `0001_InitialSchema.sql`, which includes G3's provider and credential changes. `GET /ready` returned `{"status": "ok"}`.
