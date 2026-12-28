#!/usr/bin/env bash
# Run the bridge crate's clippy passes and fail if any disallowed-methods path in
# app/rust/clippy.toml no longer resolves (clippy only warns for that).
set -euo pipefail

CI_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO=$(cd "$CI_DIR/../.." && pwd)

log=$(mktemp)
cleanup() {
  rm -f "$log"
}
trap cleanup EXIT INT TERM HUP

run_clippy() {
  local rc=0
  (
    cd "$REPO/app/rust"
    cargo clippy "$@" 2>&1
  ) | tee "$log" || rc=$?

  if [ "$rc" -ne 0 ]; then
    printf 'error: cargo clippy failed (exit %s)\n' "$rc" >&2
    exit 1
  fi

  if grep -Fq 'does not refer to a reachable function' "$log"; then
    printf 'error: unresolved disallowed-methods path in app/rust/clippy.toml\n' >&2
    exit 1
  fi
}

run_clippy --all-targets --all-features -- -D warnings
run_clippy --lib -- -D warnings
