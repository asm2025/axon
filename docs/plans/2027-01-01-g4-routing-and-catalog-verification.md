# G4: Routing and catalog human verification

Checks only a person can run, waiting on outside services, accounts or hardware. None blocks a merge; each names its trigger.

## Recreate the local development database

- **What:** `0001_InitialSchema.sql` gained the `models`, `routes` and `route_steps` tables in place. An existing local `development` database that applied the earlier text fails the migration checksum check and must be recreated.
- **Why a person:** it deletes the local development database, so an agent must not run it without the user's explicit consent.
- **Steps:** with the user's consent, from the repository root run `./db.sh drop development`, then `./compose.sh up development`, and confirm the migration applied and `GET https://axongw.local:44410/ready` answers ready.
- **Trigger:** the first run against an existing local `development` database after this branch merges.
