# F4 deferred work

## Drive `UserChanges::next` from a task of its own

- **Issue:** `UserChanges::next` probes a silent connection and reconnects after a loss inside the future it returns. Dropping that future loses no change and no `Reconnected`, but abandons the probe or the reconnection, which the next call starts over. In a `select!` with a branch that fires often, neither may ever finish, so the principal cache would stop hearing changes.
- **Why not now:** F5 owns the `LISTEN` task and its loop; F4 only documents the requirement on `next`.
- **Trigger:** F5 (`axon-auth`, the principal cache and its `LISTEN` task). Call `next` from its own task, or in a `select!` whose other branches rarely fire, such as shutdown.

## Bound `PgPool::close` at shutdown

- **Issue:** dropping a `UserChanges` sends `UNLISTEN` and waits for the answer before the listener's connection goes back to the pool (`sqlx` 0.9.1, `PgListener`'s `Drop`). If that connection became half open after the last probe, `PgPool::close` waits until the operating system gives up on it. `next` replaces a connection it finds unanswering, but a drop cannot wait to find out.
- **Why not now:** the wait is inside `sqlx`, and F4 has no shutdown path to bound it.
- **Trigger:** F6 (`axon-server`, shutdown). Bound `PgPool::close` by `server.shutdown_timeout`, after dropping the `UserChanges`.
