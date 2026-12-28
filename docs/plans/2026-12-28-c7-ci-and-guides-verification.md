# C7 human verification

1. **Green CI and CodeQL run, and CI failure proof.** Push work branch `ci/c7-ci-and-guides`
   and open a pull request into `stage`, or push `stage` with C7 merged. Confirm every CI job is
   green (`server`, `server-windows`, `cli-macos`, `contract`, `docker`, `scripts`, `web`, `app`)
   and every CodeQL language (`actions`, `javascript-typescript`, `rust`) is green. Optionally
   push a throwaway draft pull request with three faults: change one word in a `///` comment of
   `app/lib/bridge/api.dart` (`contract` must fail on `cargo xtask bridge --check`), add an extra
   space in a `web/src/` file (`web` must fail on `pnpm run format:check`), and add a nonexistent
   `disallowed-methods` entry `{ path = "axon_core::does_not_exist", reason = "test" }` in
   `app/rust/clippy.toml` (`app` must fail on `scripts/ci/bridge-clippy.sh` naming
   `app/rust/clippy.toml`), then close the draft pull request and delete the throwaway branch.
   - **Why an agent cannot:** it needs the user's approval to push the branch and open the pull
     request.
   - **Trigger:** the user pushes `stage` with C7 merged, or approves the pull request.
