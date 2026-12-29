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

## Verification (2026-12-29, stage at a4d5084)

- [CodeQL](https://github.com/asm2025/axon/actions/runs/52412478552) passed for Actions,
  JavaScript/TypeScript and Rust.
- [CI](https://github.com/asm2025/axon/actions/runs/52412478549) failed. The server,
  server-windows, contract, docker, web and all six scripts jobs passed. The cli-macos
  job was canceled.
- The [app job](https://github.com/asm2025/axon/actions/runs/52412478549/job/162127675685)
  built the QA APK but failed at **Check QA Android APK**. The manifest check passed.
  The resource dump matched `xml/network_security_config` in
  `app/tool/check-android-release.sh`. This alone does not establish that QA trusts the
  development CA. GitHub skipped the production APK build and check.
- The optional draft PR with deliberate faults was not created.

## Resolved (2026-12-29)

Item 1 is done, including the optional failure proof. Commit `33351f0` fixed the QA APK failure
above: `xml/network_security_config` came from the `rustls-platform-verifier` AAR and holds no
development trust. The run links, job times and failure results are in the
[execution record](2026-12-28-c7-ci-and-guides.md#execution-record).
