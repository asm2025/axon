# I5 verification deferred

## Disposable Postgres 18 stack checks

- **Item:** The live checks in Task 4 (I3 baseline, `./db.sh test -p axon-data`, `./db.sh prepare`, `cargo sqlx prepare --workspace --check`) and Task 7 (`./db.sh test --workspace --exclude axon-server`, separate `./db.sh test -p axon-server`, doctor online/offline against the disposable stack, the empty-public and untouched-Zitadel reset, and the dump/restore round trip including an interruption rollback).
- **Why an agent cannot do it now:** these checks require an isolated Docker context or a clean Docker engine with no existing `axon-*` containers or volumes, and a scratch checkout of this branch. This host's default Docker Desktop engine already holds the developer's `axon-development-pgdata` and `axon-development-zitadel-login` volumes; Docker was deliberately not pointed at or allowed to reuse them, WSL Docker integration is off, and no second Docker engine/context is available. Creating a disposable stack without replacing or reusing those volumes is outside the agent's authority.
- **Trigger:** a clean Docker engine or isolated Docker context is available (or the operator confirms the existing development volumes may be moved aside and the stack is disposable). Run the Task 4 step 2 setup, then the Task 4 step 7 and Task 7 steps 3–5 checks, and record the evidence in the I5 plan.
- **Resolved:** 2026-12-22: ran in a throwaway `docker:dind` engine with its own volumes, so no existing volume was touched. Evidence is in the I5 plan under "Follow-up review and live gate".
