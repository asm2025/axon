# F1 deferred work

## Replace `chrono` (RUSTSEC-2026-0543)

- **Issue:** `cargo deny check advisories` reports `chrono` as unmaintained (RUSTSEC-2026-0543, no vulnerability, no upgrade). F1 declares `chrono` and exposes `chrono::DateTime<Utc>` in `Clock`; `backend/deny.toml` ignores the advisory with a reason so the F1 exit gate passes.
- **Why not now:** the F1 plan fixes `chrono` in the `Clock` interface. Switching to `time` or `jiff` changes that public type and should follow the `sqlx` timestamp mapping.
- **Trigger:** F4 (`axon-data`, `sqlx` mappings). Pick the date-time crate there, migrate `axon-core`, and remove the ignore from `deny.toml`.
- **Resolved:** F4 Task 1 (`docs/plans/2026-12-12-f4-data.md`): `time` replaced `chrono`; `Clock::now` returns `time::OffsetDateTime` in UTC, and `backend/deny.toml` no longer ignores RUSTSEC-2026-0543.

## Fail CI on an unresolved `clippy.toml` path

- **Issue:** clippy only warns (`` `<path>` does not refer to a reachable function ``) when a `disallowed-methods` path in `backend/clippy.toml` no longer resolves, and `-D warnings` does not turn that warning into an error. A moved or renamed `Actor::new` or `OwnerScope::team` would then drop its rule silently. `crates/core/tests/constructor_guard.rs` checks the two paths against the sources, but only for the texts it knows.
- **Why not now:** the clippy step that should fail on that output belongs to the CI workflow, which does not exist before contract 03.
- **Trigger:** contract 03, I7 (CI). Make the `server` and `server-windows` clippy steps fail when the output contains `does not refer to a reachable function`, so every `disallowed-methods` path (F2's `reqwest` entries included) is covered.
- **Resolved:** I7 Tasks 1 and 3 (`docs/plans/2026-12-24-i7-ci.md`): `scripts/ci/clippy.sh` fails on any unresolved `disallowed-methods` path, and `server` and `server-windows` in `.github/workflows/ci.yml` run clippy through it.
