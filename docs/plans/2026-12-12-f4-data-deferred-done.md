# F4 deferred work

## Drive `UserChanges::next` from a task of its own

- **Issue:** `UserChanges::next` probes a silent connection and reconnects after a loss inside the future it returns. Dropping that future loses no change and no `Reconnected`, but abandons the probe or the reconnection, which the next call starts over. In a `select!` with a branch that fires often, neither may ever finish, so the principal cache would stop hearing changes.
- **Why not now:** F5 owns the `LISTEN` task and its loop; F4 only documents the requirement on `next`.
- **Trigger:** F5 (`axon-auth`, the principal cache and its `LISTEN` task). Call `next` from its own task, or in a `select!` whose other branches rarely fire, such as shutdown.
- **Resolved:** F5 Task 4 (`docs/plans/2026-12-13-f5-auth.md`): `axon_auth::spawn_listener` runs `next` alone in its own task.

## Bound `PgPool::close` at shutdown

- **Issue:** dropping a `UserChanges` sends `UNLISTEN` and waits for the answer before the listener's connection goes back to the pool (`sqlx` 0.9.1, `PgListener`'s `Drop`). If that connection is half open, `PgPool::close` waits until the operating system gives up on it. That happens when it went half open after the last probe, and also when `next` had already found it unanswering (a probe or `LISTEN` got no answer) but could not open a spare to put in its place, or its future was dropped while it still waited for that answer or for the spare. `listen` leaves its connection in the same state when `LISTEN` gets no answer and no spare opens. A drop cannot wait to find any of this out.
- **Why not now:** the wait is inside `sqlx`, and F4 has no shutdown path to bound it.
- **Trigger:** F6 (`axon-server`, shutdown). Bound `PgPool::close` by `server.shutdown_timeout`, after dropping the `UserChanges`.
- **Resolved:** F6 Task 12 (`docs/plans/2026-12-13-f6-api-server-and-worker.md`): `axon_server::Running::shutdown` stops the user-change listener and then closes the pool, both inside the single `server.shutdown_timeout` deadline; test `shutdown_is_bounded`.

## Answer `DataError::LockContended`

- **Issue:** `teams::lock_for_member` gives up with `DataError::LockContended` after `LOCK_ATTEMPTS` attempts during which the user's team memberships kept changing. `is_unavailable` is false for it, because the database did answer, so without a mapping of its own it would reach the client as a 500, though trying again can succeed.
- **Why not now:** F4 has no HTTP layer, and contract 02's error table has no code for it; choosing the status and the error code belongs to the services and routes that call `lock_for_member`.
- **Trigger:** F5 (`axon-auth`, user deletion) and F6 (`axon-api`, the error table of contract 02): map it to a retryable answer, such as 409 or 503 with `Retry-After`, and add it to the contract's table.
- **F5 part resolved:** F5 Tasks 1 and 7 (`docs/plans/2026-12-13-f5-auth.md`): `ServiceError::Busy`.
- **F6 part resolved:** F6 Task 3 (`docs/plans/2026-12-13-f6-api-server-and-worker.md`): `ServiceError::Busy` is 503 `service_unavailable` with `Retry-After: 1`, and contract 02's 503 row names "a lock kept changing (`Retry-After: 1`)". Every entry of this file is now resolved.
