# F1 deferred work

## Replace `chrono` (RUSTSEC-2026-0543)

- **Issue:** `cargo deny check advisories` reports `chrono` as unmaintained (RUSTSEC-2026-0543, no vulnerability, no upgrade). F1 declares `chrono` and exposes `chrono::DateTime<Utc>` in `Clock`; `backend/deny.toml` ignores the advisory with a reason so the F1 exit gate passes.
- **Why not now:** the F1 plan fixes `chrono` in the `Clock` interface. Switching to `time` or `jiff` changes that public type and should follow the `sqlx` timestamp mapping.
- **Trigger:** F4 (`axon-data`, `sqlx` mappings). Pick the date-time crate there, migrate `axon-core`, and remove the ignore from `deny.toml`.
