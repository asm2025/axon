# G4: Routing and catalog human verification

Checks only a person can run, waiting on outside services, accounts or hardware. None blocks a merge; each names its trigger.

## Recreate the local development database

- **What:** `0001_InitialSchema.sql` gained the `models`, `routes` and `route_steps` tables in place. An existing local `development` database that applied the earlier text fails the migration checksum check and must be recreated.
- **Why a person:** it deletes the local development database, so an agent must not run it without the user's explicit consent.
- **Steps:** with the user's consent, from the repository root run `./db.sh drop development`, then `./compose.sh up development`, which starts only the infrastructure. Run `cargo serve` in `backend/`: the server applies the migration when it starts. Confirm that `GET https://axongw.local:44410/ready` answers ready.
- **Trigger:** the first run of the server of this branch, or after it merges, against an existing local `development` database.
- **Result:** resolved on 2027-01-01. The user ran `./db.ps1 drop development`, started the server, and `GET https://axongw.local:44410/ready` answered `{"status": "ok"}`. The applied migration has the checksum of the current `0001_InitialSchema.sql`, and the startup sync wrote 648 catalog models.
